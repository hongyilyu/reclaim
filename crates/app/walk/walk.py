#!/usr/bin/env python3
"""Walks through the app in a real window, with real mouse and keyboard events, on made-up disks.

    crates/app/walk/walk.py OUT [PART...]

It builds the app, opens it on a private virtual display for each part, and saves numbered pictures in OUT/PART. OUT
can't exist yet, and has to be outside of the repository. Without PART all of them run, side by side. The last one
measures how long the window ever stands still, so it runs alone.

A part stops at the first step that doesn't lead where it should, and the end says which ones did.

Everything the app scans, reads or writes is in a temporary folder of its own. Input goes through the X server, like a
real mouse and keyboard. Only finding things asks the program, which is `examples/answers.rs`: the app and nothing else,
except that it says what is on the screen.
"""

import json
import os
import queue
import shutil
import signal
import sqlite3
import struct
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
# Not in /tmp, because that is often in memory, and some fixtures reserve gigabytes.
TEMPORARY = Path("/var/tmp")
PREFIX = "reclaim-walk-"


class Wrong(Exception):
    """A step didn't lead where it should."""


class Fixture:
    """A made-up home folder. Nothing here can touch anything outside of its temporary folder."""

    def __init__(self):
        self.root = Path(tempfile.mkdtemp(prefix=PREFIX, dir=TEMPORARY)).resolve(strict=True)
        self.home, self.data = self.root / "home", self.root / "data"
        self.home.mkdir()
        # What `HOME` and `TMPDIR` say. They stay empty, or else something was written or left behind by mistake.
        for name in ("nobody", "temporary"):
            (self.root / name).mkdir()

    def check(self, path):
        """Stops everything unless the path is inside of the temporary folder."""
        is_ours = self.root.parent == TEMPORARY and self.root.name.startswith(PREFIX)
        if not is_ours or self.root not in path.parents or ".." in path.parts:
            raise SystemExit(f"{path} is outside of the temporary folder")
        return path

    def path(self, name):
        """A path in the home folder. The name can be bytes, because not every name is text."""
        return self.check(self.home / os.fsdecode(name))

    def fill(self, name, megabytes, reserve=False):
        path = self.path(name)
        path.parent.mkdir(parents=True, exist_ok=True)
        with open(path, "wb") as file:
            if reserve:
                os.posix_fallocate(file.fileno(), 0, int(megabytes * 1_000_000))
            else:
                file.write(b"7" * int(megabytes * 1_000_000))

    def git(self, folder, *arguments):
        folder = self.check(self.path(folder).resolve(strict=True))
        clean = {name: value for name, value in os.environ.items() if not name.startswith("GIT_")}
        clean |= {"HOME": str(self.root / "nobody"), "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": "/dev/null"}
        who = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com", "-c", "init.defaultBranch=main"]
        subprocess.run(["git", "-C", folder, *who, *arguments], check=True, env=clean, stdout=subprocess.DEVNULL)

    def project(self, name, megabytes):
        """A project with one commit."""
        self.fill(f"{name}/film.bin", megabytes)
        self.path(f"{name}/package.json").write_text("{}")
        self.git(name, "init", "--quiet")
        self.git(name, "add", "package.json")
        self.git(name, "commit", "--quiet", "-m", "Start")

    def busy_project(self, name):
        """A project with work that is merged, work that isn't, and build output."""
        self.path(name).mkdir()
        self.path(f"{name}/package.json").write_text("{}")
        self.path(f"{name}/.gitignore").write_text("node_modules\n")
        self.git(name, "init", "--quiet")
        self.git(name, "add", "--all")
        self.git(name, "commit", "--quiet", "-m", "Start")
        self.fill(f"{name}/node_modules/library/index.js", 20)
        for branch, is_merged in [("dark-mode", True), ("try-something", False)]:
            worktree = f"{name}-{branch}"
            self.git(name, "worktree", "add", "--quiet", "-b", branch, f"../{worktree}")
            self.path(f"{worktree}/{branch}.txt").write_text(f"This is about {branch}.\nIt works.\n")
            self.git(worktree, "add", "--all")
            self.git(worktree, "commit", "--quiet", "-m", f"Add {branch}")
            if is_merged:
                self.git(name, "merge", "--quiet", "--no-ff", "-m", f"Merge {branch}", branch)

    def finished_project(self, name, count):
        """A project with this many worktrees whose work is merged, which takes the scan a while."""
        self.path(name).mkdir()
        for number in range(100):
            self.path(f"{name}/file-{number}").write_text(f"{number}\n")
        self.path(f"{name}/package.json").write_text("{}")
        self.path(f"{name}/.gitignore").write_text("node_modules\n")
        self.git(name, "init", "--quiet")
        self.git(name, "add", "--all")
        self.git(name, "commit", "--quiet", "-m", "Start")
        for number in range(count):
            branch, worktree = f"work-{number}", f"{name}-{number}"
            self.git(name, "worktree", "add", "--quiet", "-b", branch, f"../{worktree}")
            self.path(f"{worktree}/new-{number}").write_text(f"This is {number}\n")
            self.git(worktree, "add", "--all")
            self.git(worktree, "commit", "--quiet", "-m", f"Add {number}")
            self.git(name, "merge", "--quiet", "--no-ff", "-m", f"Merge {number}", branch)
            for package in range(400):
                self.path(f"{worktree}/node_modules/package-{package}/source").mkdir(parents=True)

    def compared_project(self, name, count):
        """A project with this many branches that all changed one large text, which is slow to compare."""
        self.path(name).mkdir()
        text = self.path(f"{name}/words.txt")
        start = [f"line {number} of a long text" for number in range(100_000)]

        def change(message, first):
            lines = text.read_text().split("\n")
            lines[first::5_000] = [f"{message} {line}" for line in lines[first::5_000]]
            text.write_text("\n".join(lines))
            self.git(name, "commit", "--quiet", "-am", message)

        text.write_text("\n".join(start))
        self.git(name, "init", "--quiet")
        self.git(name, "add", "--all")
        self.git(name, "commit", "--quiet", "-m", "Start")
        for number in range(count):
            self.git(name, "switch", "--quiet", "-c", f"work-{number}", "main")
            change(f"Change {number}", 40 * number)
        self.git(name, "switch", "--quiet", "main")
        for number in range(5):
            change(f"Main {number}", 2_500 + 10 * number)

    def small_project(self, name):
        """Looks like a project, and is made without Git because there are many."""
        folder = self.path(name)
        for part in ("objects", "refs"):
            (folder / ".git" / part).mkdir(parents=True)
        (folder / ".git" / "HEAD").write_text("ref: refs/heads/main\n")

    def usual(self):
        """Some of everything."""
        for number in range(3):
            self.fill(f"scratch/render/frames-{number}", 500, reserve=True)
        self.fill("films/holiday.mov", 1100, reserve=True)
        self.fill(".npm/packages", 40)
        self.fill(".cache/pip/wheels", 9)
        self.project("lantern", 12)
        self.fill("lantern/node_modules/library/index.js", 60)
        self.git("lantern", "worktree", "add", "--quiet", "-b", "side", "../lantern-side")
        self.fill("lantern-side/notes.txt", 5)
        self.fill(".local/bin/sketch", 3)
        self.path(".local/bin/sketch").chmod(0o755)
        self.fill(".local/share/sketch/drawings", 25)
        self.fill(".cache/sketch/thumbnails", 14)
        for number in range(60):
            self.small_project(f"attic/project-{number:02}")
        return self

    def state(self):
        """Everything about each file in the home folder that a scan could change."""
        state = {}
        for folder, folders, files in os.walk(os.fsencode(self.home)):
            for name in [b".", *folders, *files]:
                about = os.lstat(os.path.join(folder, name))
                times = (about.st_mtime_ns, about.st_ctime_ns)
                state[os.path.join(folder, name)] = (about.st_ino, about.st_mode, about.st_size, *times)
        return state

    def remove(self):
        self.check(self.home)
        for folder, _, _ in os.walk(self.root):
            os.chmod(folder, 0o700)
        shutil.rmtree(self.root)


class App:
    """The program in its window."""

    def __init__(self, walk, fixture, processors=None):
        self.walk, self.fixture, self.window, self.answers = walk, fixture, None, queue.Queue()
        only = ["taskset", "-c", processors] if processors else []
        self.started = time.monotonic()
        self.process = subprocess.Popen(
            [*only, *command(fixture, "examples/answers")], env=environment(fixture), text=True,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=walk.log,
        )
        walk.running.append(self.process)
        threading.Thread(target=self._listen, daemon=True).start()

    def _listen(self):
        for line in self.process.stdout:
            self.answers.put(json.loads(line))

    def open(self):
        """Waits for the window, so that it can have the mouse and the keyboard."""
        import x11

        self.window = x11.Window("reclaim")
        self.look()
        return self

    def ask(self, question):
        try:
            self.process.stdin.write(question + "\n")
            self.process.stdin.flush()
            return self.answers.get(timeout=20)
        except (BrokenPipeError, queue.Empty):
            raise Wrong(f"the program doesn't answer. It ended with {self.process.poll()}") from None

    def look(self):
        return [element for element in self.ask("look") if element["visible"]]

    def until(self, test, problem, seconds=10):
        """Waits until the test finds something in what is on the screen."""
        end = time.monotonic() + seconds
        while not (found := test(seen := self.look())):
            if time.monotonic() > end:
                labels = "\n  ".join(element["label"][:150] for element in seen)
                raise Wrong(f"{problem}. There is\n  {labels}")
            time.sleep(0.02)
        return found

    def find(self, start, seconds=10):
        """What starts with this, once it is there."""
        def test(seen):
            return next((element for element in seen if element["label"].startswith(start)), None)

        return self.until(test, f"nothing starts with {start!r}", seconds)

    def sees(self, *starts):
        for start in starts:
            self.find(start)

    def misses(self, *starts):
        labels = [element["label"] for element in self.look()]
        for start in starts:
            if any(label.startswith(start) for label in labels):
                raise Wrong(f"{start!r} shouldn't be there")

    def news(self, *words):
        """Waits until the lines at the top say all of this, and returns them."""
        def test(seen):
            said = next(element["label"] for element in seen if element["role"] == "status")
            return said if all(word in said for word in words) else None

        return self.until(test, f"it doesn't say {words!r}")

    def scanned(self):
        self.find("Scan again", seconds=30)
        return self

    def rows(self):
        """The rows that can be seen, from the top."""
        top = self.find("What takes the space")["y"]
        rows = [element for element in self.look() if element["role"] in ("button", "listitem")]
        return sorted((row for row in rows if row["y"] + row["height"] / 2 > top), key=lambda row: row["y"])

    def click(self, start):
        element, area = self.find(start), self.find("What takes the space")
        middle = element["y"] + element["height"] / 2
        if element["y"] + element["height"] > area["y"]:
            # A row can be higher than the list, and then its middle can be out of sight.
            middle = min(max(middle, area["y"] + 4), area["y"] + area["height"] - 4)
        self.window.click(int(element["x"] + element["width"] / 2), int(middle))

    def keys(self, *names):
        for name in names:
            name, _, times = name.partition("*")
            for _ in range(int(times or 1)):
                self.window.key(name)

    def tab_to(self, start):
        """Presses the Tab key until this has the keyboard."""
        for _ in range(6):
            if self.find(start)["focused"]:
                return
            self.keys("tab")
        raise Wrong(f"the Tab key doesn't lead to {start!r}")

    def wheel(self, notches):
        area = self.find("What takes the space")
        self.window.wheel(int(area["x"] + area["width"] / 2), int(area["y"] + area["height"] / 2), notches)

    def shot(self, name):
        """Takes a picture once the window doesn't change anymore, or as it is while it scans."""
        before = self.window.picture()
        for _ in range(8):
            time.sleep(0.06)
            picture = self.window.picture()
            if picture == before:
                break
            before = picture
        self.walk.shots += 1
        self.window.save(self.walk.out / f"{self.walk.shots:02}-{name}.png", before)

    def close(self):
        """Closes the window like a user, and waits until the program has ended by itself. It leaves nothing behind."""
        self.window.close()
        self.ends(0)
        for name in ("nobody", "temporary"):
            if left := os.listdir(self.fixture.root / name):
                raise Wrong(f"it left {left} in the folder {name!r}")

    def ends(self, expected):
        try:
            code = self.process.wait(timeout=15)
        except subprocess.TimeoutExpired:
            raise Wrong("the program doesn't end") from None
        if code != expected:
            raise Wrong(f"the program ended with {code} and not {expected}")

    def kill(self):
        self.process.send_signal(signal.SIGKILL)
        self.ends(-signal.SIGKILL)


def command(fixture, program):
    return [BINARIES / program, fixture.home, "--home", fixture.home, "--data", fixture.data]


def environment(fixture):
    # Mesa, the graphics driver, would keep a folder in the home folder. That isn't something the app writes.
    folders = {"HOME": "nobody", "TMPDIR": "temporary", "MESA_SHADER_CACHE_DIR": "driver"}
    changed = {name: str(fixture.root / folder) for name, folder in folders.items()}
    return {name: value for name, value in os.environ.items() if name != "XDG_DATA_HOME"} | changed


class Walk:
    """One part, with its pictures and everything it started."""

    def __init__(self, out):
        self.out, self.shots, self.running, self.fixtures = out, 0, [], []
        out.mkdir(parents=True)
        self.log = open(out / "log.txt", "w")

    def fixture(self):
        self.fixtures.append(Fixture())
        return self.fixtures[-1]

    def start(self, fixture, **options):
        return App(self, fixture, **options)

    def note(self, text):
        print(text, file=self.log, flush=True)
        print(f"  {self.out.name}: {text}", flush=True)

    def finish(self):
        for process in self.running:
            if process.poll() is None:
                process.kill()
            process.wait()
        for fixture in self.fixtures:
            fixture.remove()


def is_same(what, before, after):
    if before != after:
        changed = [name for name in before.keys() | after.keys() if before.get(name) != after.get(name)]
        raise Wrong(f"{what} changed: {changed[:5]}")


def mouse(walk):
    """The first start with nothing saved, then everything with the mouse, then closing and opening again."""
    fixture = walk.fixture().usual()
    fixture.busy_project("harbor")
    before = fixture.state()
    app = walk.start(fixture).open()
    app.shot("first-start")
    app.scanned()
    app.news(" are free.")
    app.shot("list")
    sizes = [row["label"].split(", ")[1].split(".")[0] for row in app.rows()[:4]]
    if sizes != ["1", "1", "77", "42"]:
        raise Wrong(f"the biggest aren't first: {sizes}")
    app.sees(f"{fixture.home}/scratch, 1.5 GB. Large folder", f"{fixture.home}/films/holiday.mov, 1.1 GB. Large file")
    app.click("lantern, ")
    app.sees("Build output, 60.0 MB. 1 build output. Comes back when you build again.", "Your call, 5.0 MB")
    app.sees("lantern-side, 5.0 MB", "Branch side. It is where main is or was")
    app.shot("open-project")
    app.wheel(40)
    app.sees("The rest, 12.", "Main checkout, 12.")
    app.shot("end-of-the-project")
    app.click("Back to the list")
    app.click("harbor, ")
    app.sees("harbor-dark-mode, ", "Branch dark-mode. ", "Build output, 20.0 MB", "Your call, ")
    groups = [app.find(start) for start in ("Suggested, ", "Build output, ", "Your call, ")]
    if [group["y"] for group in groups] != sorted(group["y"] for group in groups):
        raise Wrong("the groups are in another order")
    if "1 worktree and 1 branch. Already merged, with nothing left behind." not in groups[0]["label"]:
        raise Wrong(f"the finished work isn't what is suggested: {groups[0]['label']}")
    app.shot("suggested-and-build-output")
    app.wheel(40)
    app.sees("harbor-try-something, ", "The rest, ")
    app.shot("build-output-and-your-call")
    app.click("Back to the list")
    app.click("sketch, ")
    app.sees("Caches, 14.0 MB", "Data, named like the program, 25.0 MB", "Program, 3.0 MB")
    app.misses("Suggested")
    app.shot("open-application")
    app.click("Back to the list")
    app.misses("Size of the disk")
    app.wheel(120)
    app.sees("Everything else, ", "Free space, ", "The rest of the disk, ", "Size of the disk, ")
    app.shot("end-of-the-list")
    last = [row for row in app.rows() if row["label"].startswith("project-")][-1]["label"]
    app.click(last)
    app.sees("Main checkout, ")
    app.click("Back to the list")
    # It is back where it was.
    app.sees(last, "Size of the disk, ")
    app.window.resize(560, 600)
    app.shot("smallest-window")

    sockets = subprocess.run(["ss", "-ltnup"], capture_output=True, text=True, check=True).stdout
    if f"pid={app.process.pid}," in sockets:
        raise Wrong(f"it listens on the network:\n{sockets}")
    app.close()
    is_same("the scanned folder", before, fixture.state())
    if sorted(os.listdir(fixture.data)) != ["lock", "reclaim.sqlite"]:
        raise Wrong(f"the data folder has {os.listdir(fixture.data)}")

    # Now the folder can't be scanned, so what is there comes from the database.
    fixture.home.rename(fixture.root / "away")
    app = walk.start(fixture).open()
    app.sees("lantern, ")
    walk.note(f"the last scan is there {time.monotonic() - app.started:.2f} s after the start")
    app.news("The scan didn't work: ", "No such file")
    app.shot("opened-again")
    app.close()


def keyboard(walk):
    """The same way without the mouse."""
    fixture = walk.fixture().usual()
    app = walk.start(fixture).open().scanned()
    app.keys("down*3")
    app.shot("third-row")
    app.keys("enter")
    app.sees("lantern, 77.", "Back to the list")
    app.keys("down*4")
    app.shot("inside")
    app.keys("escape")
    app.sees(f"{fixture.home}/scratch, ")
    app.keys("end")
    app.sees("Size of the disk, ")
    app.shot("end")
    app.keys("up*5", "enter")
    app.sees("Main checkout, ")
    app.tab_to("Back to the list")
    app.shot("back-has-the-keyboard")
    app.keys("enter")
    app.sees("Size of the disk, ")
    app.misses("Back to the list")
    app.keys("pageup*30")
    app.sees(f"{fixture.home}/scratch, ")
    app.tab_to("Scan again")
    app.shot("scan-again-has-the-keyboard")
    fixture.fill(".npm/more", 100)
    app.keys("space")
    app.sees("Node, 140.0 MB")

    # The last row that fits has the keyboard, and then there is less room.
    app.scanned().tab_to("What takes the space")
    app.keys("home", "down*9")
    last = app.rows()[9]["label"]

    def is_in_view(seen):
        area = next(element for element in seen if element["label"] == "What takes the space")
        row = next((element for element in seen if element["label"] == last), None)
        return row and row["y"] >= area["y"] and row["y"] + row["height"] <= area["y"] + area["height"]

    app.window.resize(560, 600)
    app.until(is_in_view, f"{last!r} has the keyboard and isn't in view")
    app.shot("smaller-window")
    app.close()


def changes(walk):
    """The disk changes while the app runs. What was open stays open."""
    fixture = walk.fixture().usual()
    app = walk.start(fixture).open().scanned()
    app.click("lantern, ")
    app.sees("Build output, 60.0 MB")
    fixture.fill("lantern/node_modules/another/index.js", 200)
    app.click("Scan again")
    app.sees("Build output, 260.0 MB", "Back to the list")
    app.shot("open-project-grew")
    shutil.rmtree(fixture.path("lantern"))
    shutil.rmtree(fixture.path("lantern-side"))
    fixture.fill("scratch/render/more", 900, reserve=True)
    app.scanned().click("Scan again")
    app.sees(f"{fixture.home}/scratch, 2.4 GB")
    app.misses("lantern, ", "Back to the list")
    app.shot("open-project-is-gone")
    app.close()


def failures(walk):
    """What goes wrong with the folder and the scan. The last good scan stays each time."""
    fixture = walk.fixture().usual()
    app = walk.start(fixture).open().scanned()
    away = fixture.root / "away"

    def fails(*words):
        app.click("Scan again")
        app.news("The scan didn't work: ", *words)
        app.sees(f"{fixture.home}/scratch, ")

    fixture.home.rename(away)
    fails("No such file")
    app.shot("folder-is-gone")
    fixture.home.mkdir()
    fails("has nothing on this disk")
    app.shot("folder-is-empty")
    fixture.home.chmod(0)
    fails("Permission denied")
    app.shot("folder-is-closed")
    fixture.home.chmod(0o700)
    # As it can be where a drive or a locked home folder belongs.
    (fixture.home / "README.txt").write_text("Nothing to see")
    fails("nothing that reclaim knows is left here")
    app.shot("folder-has-nothing-known")
    (fixture.home / "README.txt").unlink()
    fixture.home.rmdir()
    away.rename(fixture.home)
    app.click("Scan again")
    app.scanned()
    app.close()


def still_there(walk, fixture, picture=None):
    """Whether the last scan is there after a kill. The folder to scan is away meanwhile, so no other one can be shown."""
    away = fixture.check(fixture.root / "away")
    fixture.home.rename(away)
    app = walk.start(fixture).open()
    said = app.news("This is ", "The scan didn't work")
    app.sees("project-")
    if "because" in said:
        raise Wrong(f"after a kill it says {said!r}")
    if picture:
        app.shot(picture)
    app.kill()
    away.rename(fixture.home)


def interrupted(walk):
    """A scan that is stopped, and an app that is killed. The last good scan stays each time."""
    big = walk.fixture()
    for number in range(400):
        big.small_project(f"project-{number:03}")
        for name in range(120):
            big.path(f"project-{number:03}/file-{name}").touch()
    app = walk.start(big).open().scanned()
    app.click("Scan again")
    app.click("Stop")
    app.news("The scan was stopped.")
    app.sees("project-")
    app.shot("stopped")
    app.click("Scan again")
    app.find("Stop")
    app.kill()
    # A kill can leave this behind.
    shutil.rmtree(big.check(big.root / "temporary"))
    (big.root / "temporary").mkdir()
    still_there(walk, big, "after-it-was-killed-while-it-scanned")
    # On one processor, as on a busy machine, so that the window closes while the scan still works.
    slow = str(min(os.sched_getaffinity(0)))
    app = walk.start(big, processors=slow).open()
    app.scanned().click("Scan again")
    app.news("Looking at: Git projects")
    asked = time.monotonic()
    app.close()
    walk.note(f"closing the window among 400 projects took {time.monotonic() - asked:.2f} s")
    worktrees, texts = walk.fixture(), walk.fixture()
    worktrees.finished_project("harbor", 60)
    texts.compared_project("novel", 20)
    for one, what in ((worktrees, "a project with 60 worktrees"), (texts, "a project with a large text")):
        for wait in (0, 0.7, 1.4, 2.1):
            app = walk.start(one, processors=slow).open()
            app.news("Looking at: Git projects")
            time.sleep(wait)
            when = "during" if any("Git projects" in seen["label"] for seen in app.look()) else "after"
            asked = time.monotonic()
            app.close()
            took = time.monotonic() - asked
            walk.note(f"{what}, {wait} s after the start and {when} the look at it, closing took {took:.2f} s")

    # The journal is there while SQLite writes, and an app that is killed then leaves it behind.
    journal, hits = big.data / "reclaim.sqlite-journal", 0
    for _ in range(12):
        app = walk.start(big)
        app.look()
        end = time.monotonic() + 20
        while not journal.exists():
            if time.monotonic() > end:
                raise Wrong("nothing was saved")
        app.kill()
        hits += journal.exists()
        still_there(walk, big)
    walk.note(f"killed while saving 12 times, {hits} with a journal left behind, and the last scan was always there")
    if not hits:
        raise Wrong("it was never killed while it saved")


def database(walk):
    """What goes wrong with the app's own data."""
    fixture = walk.fixture().usual()
    file = fixture.data / "reclaim.sqlite"
    walk.start(fixture).open().scanned().close()
    good = file.read_bytes()
    if (fixture.data.stat().st_mode & 0o777, file.stat().st_mode & 0o777) != (0o700, 0o600):
        raise Wrong("others can read what is saved")

    fixture.data.chmod(0o500)
    app = walk.start(fixture).open()
    app.sees(f"{fixture.home}/scratch, ")
    app.scanned().news("This scan isn't saved, because ")
    app.shot("data-folder-can-not-be-written")
    app.close()
    fixture.data.chmod(0o700)
    if file.read_bytes() != good:
        raise Wrong("the last good scan changed")

    other = fixture.root / "other.sqlite"
    with sqlite3.connect(other) as made:
        made.execute("CREATE TABLE notes (text TEXT)")
    made.close()
    version = struct.unpack(">I", good[60:64])[0]
    for name, content, says in [
        ("a-text", b"My notes\n", "isn't from reclaim, so it stays as it is"),
        ("another-program", other.read_bytes(), "isn't from reclaim, so it stays as it is"),
        ("damaged", good[:100] + b"\xa5" * (len(good) - 100), "is damaged. Remove it to start over"),
        ("newer-version", good[:60] + struct.pack(">I", version + 1) + good[64:], "is from a newer version of reclaim"),
    ]:
        file.write_bytes(content)
        file.chmod(0o640)
        about = file.stat()
        app = walk.start(fixture).open().scanned()
        app.news("This scan isn't saved, because ", says)
        app.sees(f"{fixture.home}/scratch, ")
        app.shot(name)
        app.close()
        now = file.stat()
        if file.read_bytes() != content or any(
            getattr(now, what) != getattr(about, what) for what in ("st_ino", "st_mode", "st_mtime_ns", "st_ctime_ns")
        ):
            raise Wrong(f"{name}: the file changed")

    busy = 0
    for _ in range(8):
        shutil.rmtree(fixture.check(fixture.data))
        apps = [walk.start(fixture) for _ in range(3)]
        for app in apps:
            said = app.scanned().news("This is ")
            app.sees(f"{fixture.home}/scratch, ")
            # On a busy disk a copy can give up on the others, and says so (85).
            is_busy = "because another copy of reclaim has had " in said
            busy += is_busy
            if "because" in said and not is_busy or "didn't work" in said:
                raise Wrong(f"one of three copies says {said!r}")
        for app in apps:
            app.kill()
    walk.note(f"three copies started at once 8 times, all showed their scan, and {busy} said that another had the data")
    app = walk.start(fixture).open()
    app.sees(f"{fixture.home}/scratch, ")
    app.scanned().close()


def names(walk):
    """Names that are hard to show."""
    fixture = walk.fixture()
    hard = [
        ("long-name-" * 25).encode(),
        b"x" * 250,
        "\u6211\u7684\u7b2c\u4e00\u4e2a\u9879\u76ee".encode(),
        "\u0645\u0634\u0631\u0648\u0639\u064a \u0627\u0644\u0623\u0648\u0644".encode(),
        "\U0001f469\u200d\U0001f4bb rocket \U0001f680".encode(),
        b"two\nlines",
        b"caf\xe9-\xff\xfe",
        "gnp\u202eexe.png".encode(),
        b"  spaces  ",
    ]
    for number, name in enumerate(hard):
        fixture.small_project(name)
        fixture.fill(name + b"/file", 10 + number)
    before = fixture.state()
    app = walk.start(fixture).open().scanned()
    app.sees("two\\u{a}lines, 15.0 MB", "caf\\xE9-\\xFF\\xFE, 16.0 MB", "gnp\\u{202e}exe.png, 17.0 MB")
    app.shot("names")
    app.keys("end")
    app.shot("names-end")
    for number, name in enumerate(["caf\\xE9-\\xFF\\xFE", "long-name-", "xxx", "\u0645\u0634"]):
        app.keys("home")
        for _ in range(20):
            if any(row["label"].startswith(name) for row in app.rows()):
                break
            app.keys("down")
        app.click(name)
        app.sees("Main checkout, ")
        app.shot(f"open-{number}")
        app.keys("escape")
    app.close()
    is_same("the scanned folder", before, fixture.state())
    app = walk.start(fixture).open()
    app.sees("caf\\xE9-\\xFF\\xFE, 16.0 MB")
    app.scanned().close()


def display(walk):
    """Without a display the app says so and ends with an error, and doesn't make its data folder."""
    fixture = walk.fixture()
    fixture.fill("file", 1)
    clean = {name: os.environ[name] for name in ("PATH", "LANG") if name in os.environ}
    for name, display, says in [
        ("none", {}, "there is no display"),
        ("empty", {"DISPLAY": ""}, "there is no display"),
        ("dead", {"DISPLAY": ":4242"}, "the display doesn't work"),
        ("dead-wayland", {"WAYLAND_DISPLAY": "no", "XDG_RUNTIME_DIR": str(fixture.root)}, "the display doesn't work"),
    ]:
        program = command(fixture, "reclaim-app")
        ended = subprocess.run(program, env=clean | display, capture_output=True, text=True, timeout=20)
        walk.note(f"{name}: ended with {ended.returncode} and said {ended.stderr.strip()!r}")
        if ended.returncode != 1 or says not in ended.stderr or "panicked" in ended.stderr:
            raise Wrong(f"{name} isn't an error in plain words")
        if fixture.data.exists():
            raise Wrong("it made a data folder")

    # What the user gets can't answer questions, so see that it opens too.
    import x11

    app = subprocess.Popen(command(fixture, "reclaim-app"), env=environment(fixture), stderr=walk.log)
    walk.running.append(app)
    window = x11.Window("reclaim")
    time.sleep(1.5)
    window.save(walk.out / "01-the-program-itself.png", window.picture())
    window.close()
    if app.wait(timeout=15) != 0 or not (fixture.data / "reclaim.sqlite").exists():
        raise Wrong("the program itself doesn't work")


def pauses(walk):
    """How long the main thread ever needs to react while a large fixture is scanned (3d)."""
    fixture = walk.fixture()
    for number in range(1500):
        name = f"group-{number % 30}/project-{number:04}"
        fixture.small_project(name)
        fixture.path(f"{name}/node_modules").mkdir()
        fixture.path(f"{name}/package.json").touch()
        for file in range(100):
            fixture.path(f"{name}/file-{file}").touch()
    walk.note(f"{sum(len(files) for *_, files in os.walk(fixture.home))} files in 1500 projects")
    for processors in (None, "0-3"):
        app = walk.start(fixture, processors=processors).open()
        opening = app.ask("pause")
        app.scanned()
        longest, scans = app.ask("pause"), 0
        end = time.monotonic() + 12
        while time.monotonic() < end:
            app.click("Scan again")
            scans += 1
            while any(element["label"] == "Stop" for element in app.look()):
                app.wheel(15)
                app.keys("down", "enter", "down", "escape", "end", "home")
            longest = max(longest, app.ask("pause"))
        app.shot("after-many-scans")
        load = " ".join(f"{number:.1f}" for number in os.getloadavg())
        where = f"on processors {processors}" if processors else "on all processors"
        walk.note(f"{where}: longest pause {longest:.0f} ms in {scans} scans, {opening:.0f} ms while opening, load {load}")
        if longest > 100:
            raise Wrong(f"the main thread stood still for {longest:.0f} ms")
        app.close()


PARTS = [interrupted, database, mouse, keyboard, changes, failures, names, display]
ALONE = [pauses]


def one(name, out):
    walk = Walk(out)
    try:
        next(part for part in PARTS + ALONE if part.__name__ == name)(walk)
    except Wrong as wrong:
        sys.exit(str(wrong))
    finally:
        walk.finish()


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    out, wanted = Path(sys.argv[1]).resolve(), sys.argv[2:]
    if out.exists() or ROOT in out.parents:
        sys.exit("OUT has to be a new folder outside of the repository")
    known = [part.__name__ for part in PARTS + ALONE]
    if unknown := [name for name in wanted if name not in known]:
        sys.exit(f"there is no {unknown}. The parts are {known}")
    build = ["cargo", "build", "--package", "reclaim-app", "--bins", "--examples"]
    subprocess.run(build, cwd=ROOT, check=True)

    def run(part):
        name = part.__name__
        started = time.monotonic()
        walk = [HERE / "display.sh", sys.executable, "-B", __file__, "--one", name, out / name]
        ended = subprocess.run(walk, stderr=subprocess.PIPE, text=True)
        said = [line for line in ended.stderr.splitlines() if not line.startswith(("libEGL", "MESA"))]
        verdict = "WRONG" if ended.returncode else "ok"
        print(f"{verdict} {name} after {time.monotonic() - started:.0f} s", *said, sep="\n  ", flush=True)
        return ended.returncode == 0

    with ThreadPoolExecutor(4) as pool:
        results = list(pool.map(run, [part for part in PARTS if not wanted or part.__name__ in wanted]))
    results += [run(part) for part in ALONE if not wanted or part.__name__ in wanted]
    print(f"{sum(results)} of {len(results)} parts are right. The pictures are in {out}")
    sys.exit(not all(results))


BINARIES = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "debug"

if __name__ == "__main__":
    if sys.argv[1:2] == ["--one"]:
        one(sys.argv[2], Path(sys.argv[3]))
    else:
        main()
