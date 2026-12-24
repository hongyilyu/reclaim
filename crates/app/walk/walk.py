#!/usr/bin/env python3
"""Walks through the app in a real window, with real mouse and keyboard events, on made-up disks.

    crates/app/walk/walk.py OUT [PART...]
    crates/app/walk/walk.py --disk OUT

It builds the app, opens it on a private virtual display for each part, and saves numbered pictures in OUT/PART. OUT
can't exist yet, and has to be outside of the repository. Without PART all of them run, side by side. The last one
measures how long the window ever stands still, so it runs alone.

With --disk it looks at the disk of this computer instead. Scanning only reads, and the app's data goes into a temporary
folder. The pictures have real names in them, so they stay on this computer.

A part stops at the first step that doesn't lead where it should, and the end says which ones did.

Everything the app scans, reads or writes is in a temporary folder of its own. Input goes through the X server, like a
real mouse and keyboard. Only finding things asks the program, which is `examples/answers.rs`: the app and nothing else,
except that it says what is on the screen.
"""

import datetime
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

ROOT = Path(__file__).resolve().parents[3]
# Both walks use the same one.
DISPLAY = ROOT / "crates/screen/walk/display.sh"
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
        # Stands in for the file manager, and writes down what it was asked to show.
        self.programs, self.shown = self.root / "programs", self.root / "shown"
        self.programs.mkdir()
        (self.programs / "xdg-open").write_text(f'#!/bin/sh\nprintf %s "$1" >"{self.shown}"\n')
        # Nothing here asks anybody on the network.
        (self.programs / "gh").write_text("#!/bin/sh\nexit 1\n")
        for program in self.programs.iterdir():
            program.chmod(0o755)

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

    def usual(self, small_projects=60):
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
        # The cache has this too, so clearing only that frees less.
        self.fill(".npm/shared", 7)
        os.link(self.path(".npm/shared"), self.path("lantern/node_modules/library/shared.js"))
        self.fill(".local/share/sketch/drawings", 25)
        self.fill(".cache/sketch/thumbnails", 14)
        for number in range(small_projects):
            self.small_project(f"attic/project-{number:02}")
        return self

    def everything(self, small_projects=60):
        """Some of everything that a scan can find."""
        self.usual(small_projects)
        self.busy_project("harbor")
        self.small_project("scratch/render/player")
        self.fill("scratch/render/player/clip.bin", 6)
        return self

    def scan(self, *folder):
        """What the program without a window says. It has the numbers in bytes."""
        run = [BINARIES / "reclaim", "scan", *folder, "--json"]
        ended = subprocess.run(run, env=environment(self) | {"HOME": str(self.home)}, capture_output=True, text=True)
        if ended.returncode:
            raise Wrong(f"reclaim scan says {ended.stderr.strip()!r}")
        return json.loads(ended.stdout)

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
        for folder, folders, _ in os.walk(self.root):
            for inside in folders:
                # A link can lead out of here.
                if not os.path.islink(path := os.path.join(folder, inside)):
                    os.chmod(path, 0o700)
        shutil.rmtree(self.root)


class App:
    """The program in its window."""

    def __init__(self, walk, fixture, processors=None, program=None):
        self.walk, self.fixture, self.window, self.answers = walk, fixture, None, queue.Queue()
        only = ["taskset", "-c", processors] if processors else []
        self.clicked = (-100, -100), 0
        self.started = time.monotonic()
        self.process = subprocess.Popen(
            [*only, *(program or command(fixture, "examples/answers"))], env=environment(fixture), text=True,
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

    def sees_at_once(self, *starts):
        """The same, for what is only there together for a short time."""
        def test(seen):
            return all(any(element["label"].startswith(start) for element in seen) for start in starts)

        self.until(test, f"{starts} aren't there at once")

    def misses(self, *starts):
        labels = [element["label"] for element in self.look()]
        for start in starts:
            if any(label.startswith(start) for label in labels):
                raise Wrong(f"{start!r} shouldn't be there")

    def news(self, *words):
        """Waits until the bar at the bottom, or the page for the first start, says all of this. Returns what it says."""
        def test(seen):
            said = next((element["label"] for element in seen if element["id"] == "news"), "")
            return said if all(word in said for word in words) else None

        return self.until(test, f"it doesn't say {words!r}")

    def scanned(self):
        self.find("Scan again", seconds=30)
        return self

    def rows(self):
        """The rows of the list that can be seen, from the top."""
        area = self.find("Contents")
        rows = [element for element in self.look() if element["role"] in ("button", "listitem", "checkbox", "heading")]
        middle = lambda row: row["y"] + row["height"] / 2
        inside = [row for row in rows if row["x"] >= area["x"] and area["y"] < middle(row) < area["y"] + area["height"]]
        return sorted(inside, key=lambda row: row["y"])

    def first_row(self):
        self.keys("home")
        self.settle()

    def every_row(self):
        """What all rows of the list say, from the first to the last."""
        labels = []
        self.first_row()
        while True:
            seen = [row["label"] for row in self.rows()]
            labels += [label for label in seen if label not in labels]
            self.wheel(4)
            if [row["label"] for row in self.rows()] == seen:
                return labels

    def view(self, name):
        self.click(name)
        self.until(lambda _: self.find(name)["checked"], f"the view didn't change to {name}")
        self.settle()

    def settle(self):
        """Waits until nothing moves anymore. What an event does can take a frame to begin."""
        before, end = None, time.monotonic() + 10
        while before != (before := self.look()):
            if time.monotonic() > end:
                raise Wrong("it never stops moving")
            time.sleep(0.1)

    def reach(self, start):
        """What starts with this. If it is a row further down in the list, that is scrolled first."""
        for _ in range(60):
            seen = self.look()
            area = next((element for element in seen if element["label"] == "Contents"), None)
            it = next((element for element in seen if element["label"].startswith(start)), None)
            if it is None and area is None:
                return self.find(start)
            if it and not (area and self.is_cut(it, area)):
                return it
            self.wheel(2)
            time.sleep(0.05)
        raise Wrong(f"no row starts with {start!r}")

    @staticmethod
    def is_cut(it, area):
        """Whether the middle of a row is too close to the end of the list, or below it."""
        end = area["y"] + area["height"]
        return it["x"] >= area["x"] and it["y"] < end < it["y"] + it["height"] / 2 + 6

    def click(self, start):
        it = self.reach(start)
        at = int(it["x"] + it["width"] / 2), int(it["y"] + it["height"] / 2)
        # The second click of a double click does nothing. This one is meant to do something.
        near, when = self.clicked
        if max(abs(at[0] - near[0]), abs(at[1] - near[1])) < 10:
            time.sleep(max(0, when + 0.6 - time.monotonic()))
        self.window.click(*at)
        self.clicked = at, time.monotonic()

    def list(self):
        """Switches to the list, and gives it the keyboard."""
        self.view("List")
        self.tab_to("Contents")

    def opens(self, start, *starts):
        """Clicks a unit, and sees that it is open and has all of this."""
        self.click(start)
        self.sees(*starts)
        self.settle()

    def keys(self, *names):
        for name in names:
            name, _, times = name.partition("*")
            for _ in range(int(times or 1)):
                self.window.key(name)

    def tab_to(self, start):
        """Presses the Tab key until this has the keyboard."""
        for _ in range(12):
            if self.find(start)["focused"]:
                return
            self.keys("tab")
            time.sleep(0.05)
        raise Wrong(f"the Tab key doesn't lead to {start!r}")

    def wheel(self, notches):
        area = self.find("Contents")
        self.window.wheel(int(area["x"] + area["width"] / 2), int(area["y"] + area["height"] / 2), notches)

    def shot(self, name, scans=False):
        """Takes a picture once nothing moves in the window anymore. While it scans, the numbers change all the time."""
        before = self.window.picture()
        for _ in range(0 if scans else 30):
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
    # The file manager of this computer has nothing to do with this.
    changed |= {"PATH": f"{fixture.programs}:{os.environ['PATH']}", "DBUS_SESSION_BUS_ADDRESS": "unix:path=/nowhere"}
    return {name: value for name, value in os.environ.items() if name != "XDG_DATA_HOME"} | changed


class Walk:
    """One part, with its pictures and everything it started."""

    def __init__(self, out):
        self.out, self.shots, self.running, self.fixtures, self.mounts = out, 0, [], [], []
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
        for mount in self.mounts:
            subprocess.run(["umount", mount], check=True)
        for fixture in self.fixtures:
            fixture.remove()


def is_same(what, before, after):
    if before != after:
        changed = [name for name in before.keys() | after.keys() if before.get(name) != after.get(name)]
        raise Wrong(f"{what} changed: {changed[:5]}")


def size(bytes):
    """A size as the screen writes it. Python rounds a half to the even digit like Rust does."""
    value, unit = float(bytes), "B"
    for following in ("kB", "MB", "GB", "TB", "PB"):
        if value < 999.5:
            break
        value, unit = value / 1000, following
    decimals = {"B": 0, "kB": 0, "MB": int(value < 9.5)}.get(unit, int(value < 99.5))
    return f"{value:.{decimals}f} {unit}"


def share(bytes, of):
    percent = bytes / of * 100 if of else 0
    if percent == 0:
        return "0%"
    return "<0.1%" if percent < 0.05 else f"{percent:.1f}%" if percent < 9.95 else f"{percent:.0f}%"


def numbers(walk):
    """Everything on the screen has the number that `reclaim scan --json` has, for a scan of one folder."""
    fixture = walk.fixture().everything(small_projects=12)
    fixture.path("closed").mkdir(mode=0)
    app = walk.start(fixture).open().scanned()
    compare(walk, app, fixture.scan(fixture.home))
    app.close()


def whole_disk(walk):
    """The same for a whole disk, which is in memory and only there for this part."""
    fixture = walk.fixture()
    subprocess.run(["mount", "-t", "tmpfs", "-o", "size=6g", "tmpfs", fixture.home], check=True)
    walk.mounts.append(fixture.home)
    fixture.everything(small_projects=12)
    program = [BINARIES / "examples/answers", "--home", fixture.home, "--data", fixture.data]
    app = walk.start(fixture, program=program).open().scanned()
    app.sees("What takes the space on This computer")
    compare(walk, app, fixture.scan())
    app.close()


def compare(walk, app, scan):
    """Goes through the whole list, opens every unit, and compares each number and name with the scan."""
    checked = 0

    def same(what, seen, expected):
        nonlocal checked
        if seen != expected:
            different = [f"- {row}" for row in expected if row not in seen] + [f"+ {row}" for row in seen if row not in expected]
            raise Wrong(f"{what} isn't what the scan says:\n  " + "\n  ".join(different or ["another order"]))
        checked += len(expected)

    units, folders, files = scan["units"], scan["large_folders"], scan["large_files"]
    parts = [part for unit in units for part in unit["parts"]]
    has = lambda test: any(test(part["finding"]) for part in parts)
    kinds = {unit["kind"] for unit in units}
    if not (
        has(lambda finding: "suggested" in (finding or ())) and has(lambda finding: "your_call" in (finding or ()))
        and has(lambda finding: finding == "grows_back") and "Applications" in kinds and files
        and any(folder["units_inside"] for folder in folders)
    ):
        raise Wrong("the made-up disk doesn't have one of everything")

    home = str(app.fixture.home)
    short = lambda path: path.replace(home, "~", 1)
    disk, used = scan["disk"], sum(part["size"] for part in parts) + scan["everything_else"]
    used += sum(entry["size"] for entry in folders + files)
    whole = disk["size"] if scan["is_whole_disk"] else used

    app.list()
    app.shot("list")
    # Others can write to this disk between both scans, so the free space is only compared for one that is made up.
    app.sees(f"{size(disk['free'])} free of {size(disk['size'])}" if scan["is_whole_disk"] else "")
    suggested = lambda unit: sum(part["size"] for part in unit["parts"] if "suggested" in (part["finding"] or ()))
    rows = []
    for unit in units:
        line = f", {size(suggested(unit))} suggested" if suggested(unit) else ""
        rows.append((unit["size"], f"{unit['name']}, {size(unit['size'])}{line}"))
    for entry in folders + files:
        rows.append((entry["size"], f"{Path(entry['path']).name}, {size(entry['size'])}, {short(entry['path'])}"))
    rows += [(scan["everything_else"], f"Small files, {size(scan['everything_else'])}")] if scan["everything_else"] else []
    if scan["is_whole_disk"]:
        app.sees(f"{size(disk['size'] - disk['free'])} used, {share(disk['size'] - disk['free'], whole)} of the disk")
        rows += [(scan["remainder"], f"Couldn't be read, {size(scan['remainder'])}")] if scan["remainder"] else []
    else:
        app.sees(f"{size(used)} in this folder")
    by_size = lambda rows: sorted(rows, key=lambda row: (-row[0], row[1]))
    expected = [f"{says}, {share(bytes, whole)}" for bytes, says in by_size(rows)]
    seen = app.every_row()
    # Those with the same size are next to each other, in any order.
    same("the list", sorted(seen), sorted(expected))
    same("the order", [label.split(", ")[1] for label in seen], [label.split(", ")[1] for label in expected])

    of_kind = lambda name: sum(unit["size"] for unit in units if unit["kind"] == name)
    loose = scan["everything_else"] + sum(entry["size"] for entry in folders + files)
    for name, bytes in [(name, of_kind(name)) for name in sorted(kinds)] + [("Everything else", loose)]:
        app.sees(f"{name}, {share(bytes, whole)}")
        checked += 1

    grows_back = {"Git projects": "Build output", "Applications": "Caches", "Package caches": "Can be cleared"}
    for unit in units:
        app.first_row()
        app.click(f"{unit['name']}, ")
        app.sees(f"{size(unit['size'])}, {share(unit['size'], whole)} of the ")
        groups = {"Suggested": [], "Your call": [], grows_back[unit["kind"]]: [], "The rest stays": []}
        for part in unit["parts"]:
            finding, known = part["finding"], []
            if isinstance(finding, dict):
                (group, known), = finding.items()
                group, known = {"suggested": "Suggested", "your_call": "Your call"}[group], list(known)
            else:
                group = grows_back[unit["kind"]] if finding else "The rest stays"
            if part["last_used"] is not None:
                day = datetime.datetime.fromtimestamp(part["last_used"])
                known.append(f"Last used on {day.day} {day:%B %Y}")
            if (kept := part["size"] - part["frees"]["at_most"]) > 0:
                known.append(f"{size(kept)} of it is also used elsewhere")
            paths = [short(path) for path in part["paths"]]
            paths = paths[:3] + [f"{len(paths) - 3} more"] if len(paths) > 4 else paths
            known += [" and ".join(filter(None, [", ".join(paths[:-1]), paths[-1]]))] if paths else []
            title = f"{part['name']}, {part['evidence']}" if part["evidence"] else part["name"]
            numbers = [size(part["size"]), share(part["size"], unit["size"])] if part["paths"] else []
            groups[group].append((part["size"] if part["paths"] else None, ", ".join([title, *numbers, ". ".join(known)]).removesuffix(", ")))
        expected = []
        has_groups = any(parts for group, parts in groups.items() if group != "The rest stays") or unit["kind"] == "Git projects"
        for group, of_group in groups.items():
            known = [bytes for bytes, _ in of_group if bytes is not None]
            if of_group and (group != "The rest stays" or has_groups):
                expected.append(", ".join([group] + ([size(sum(known)), share(sum(known), unit["size"])] if known else [])))
            expected += [says for _, says in of_group]
        texts = ("Already merged", "The app can't tell", "Comes back", "Only you know", "Nothing is suggested here", "Worktrees", "Branches")
        seen = [label for label in app.every_row() if not label.startswith(texts)]
        expected = [label for label in expected if not label.startswith("Suggested") or groups["Suggested"]]
        seen = [label for label in seen if label != "Suggested" or groups["Suggested"]]
        same(unit["name"], sorted(seen), sorted(expected))
        if unit["name"] in ("lantern", "harbor", "sketch", "Node"):
            app.shot(f"open-{unit['name']}")
        app.keys("escape")
        app.sees("Everything else, ")
    for folder in folders:
        app.first_row()
        app.click(f"{Path(folder['path']).name}, ")
        inside = [next(unit["name"] for unit in units if unit["key"] == key) for key in folder["units_inside"]]
        app.sees("Show in folder", *(f"{name} is inside, and not counted here." for name in inside))
        app.shot("open-large-folder")
        app.keys("escape")
        app.sees("Everything else, ")
        checked += 1

    if notes := scan["unreadable"] or scan["warnings"] or scan["unasked"]["files"]:
        app.click("There ")
        app.sees(*(f"{short(folder['path'])}. {folder['reason'][0].upper()}{folder['reason'][1:]}" for folder in scan["unreadable"]))
        if scan["unasked"]["files"]:
            app.sees(f"{scan['unasked']['files']} file")
        app.shot("about-the-scan")
        app.keys("escape")
        app.sees("Everything else, ")
    walk.note(f"{checked} rows have the same names and numbers as `reclaim scan --json`")


def mouse(walk):
    """The first start with nothing saved, then everything with the mouse, then closing and opening again."""
    fixture = walk.fixture().everything()
    before = fixture.state()
    app = walk.start(fixture).open().scanned()
    app.news("Scanned on ")
    app.shot("ring")
    app.sees("Git projects, ", "Package caches, ", "Applications, 42 MB", "Everything else, 2.6 GB")
    app.click("Git projects, ")
    app.settle()
    app.shot("inside-projects")
    app.opens("lantern, ", "Your call, 5.0 MB", "Nothing is suggested here.")
    app.sees("lantern-side, 5.0 MB", "Branch side, ")
    app.shot("open-project")
    app.reach("Build output, 60 MB")
    app.reach("The rest stays, 12 MB")
    app.reach("Main checkout, 12 MB")
    # A click on a row does nothing, because nothing can be removed yet.
    if any(element["role"] == "checkbox" or element["label"] == "Select all" for element in app.look()):
        raise Wrong("something can be selected")
    app.shot("end-of-the-project")
    app.click("home")
    app.settle()
    app.opens("harbor, ", "Suggested", "harbor-dark-mode, ", "Already merged, with nothing left behind.")
    app.shot("suggested")
    app.reach("Build output, 20 MB")
    app.shot("your-call-and-build-output")
    app.click("home")
    app.settle()
    app.opens("sketch, ", "Caches, 14 MB", "Data, named like the program, 25 MB", "Program, 3.0 MB")
    app.misses("Suggested")
    app.shot("open-application")
    app.click("home")
    app.settle()
    app.opens("render, ", "player is inside, and not counted here.", "Show in folder")
    app.click("Show in folder")
    app.until(lambda _: fixture.shown.exists(), "no file manager was asked for the folder")
    if (shown := fixture.shown.read_text()) != str(fixture.home / "scratch/render"):
        raise Wrong(f"the file manager was asked for {shown!r}")
    app.shot("open-large-folder")

    app.view("List")
    app.click("home")
    app.settle()
    app.sees("render, 1.5 GB, ~/scratch/render", "holiday.mov, 1.1 GB, ~/films/holiday.mov")
    app.shot("list")
    # It comes back where it was.
    app.wheel(60)
    last = app.rows()[-1]["label"]
    app.shot("end-of-the-list")
    app.opens(last, "The rest stays, ")
    app.click("home")
    app.sees(last)
    app.window.resize(560, 600)
    app.shot("smallest-window")
    app.view("Bubbles")
    app.shot("smallest-window-ring")
    app.view("List")

    sockets = subprocess.run(["ss", "-ltnup"], capture_output=True, text=True, check=True).stdout
    if f"pid={app.process.pid}," in sockets:
        raise Wrong(f"it listens on the network:\n{sockets}")
    app.close()
    is_same("the scanned folder", before, fixture.state())
    if sorted(os.listdir(fixture.data)) != ["lock", "reclaim.sqlite"]:
        raise Wrong(f"the data folder has {os.listdir(fixture.data)}")

    # Now the folder can't be scanned, so what is there comes from the database, and so does the view.
    fixture.home.rename(fixture.root / "away")
    app = walk.start(fixture).open()
    app.sees("lantern, ", "Contents")
    walk.note(f"the last scan is there {time.monotonic() - app.started:.2f} s after the start")
    app.news("The scan didn't work: ", "No such file")
    app.shot("opened-again")
    app.close()


def keyboard(walk):
    """The same way without the mouse."""
    fixture = walk.fixture().usual()
    app = walk.start(fixture).open().scanned()
    app.settle()
    app.keys("right*2")
    app.shot("second-bubble")
    app.keys("enter")
    app.settle()
    app.shot("opened-with-a-key")
    app.keys("escape")
    app.settle()
    # The keys for this are in the walk of the screen.
    app.list()
    app.keys("home")
    app.keys("down*2")
    app.shot("third-row")
    app.keys("enter")
    app.sees("The rest stays, ")
    app.shot("inside")
    app.keys("escape")
    app.sees("scratch, ")
    app.keys("end")
    app.shot("end")
    app.keys("up*5", "enter")
    app.sees("The rest stays, ")
    app.keys("escape", "home")
    app.sees("scratch, ")
    app.tab_to("Scan again")
    app.shot("scan-again-has-the-keyboard")
    fixture.fill(".npm/more", 100)
    app.keys("space")
    app.sees("Node, 147 MB")
    app.scanned()
    if not app.find("Scan again")["focused"]:
        raise Wrong("the button lost the keyboard")
    app.close()


def changes(walk):
    """The disk changes while the app runs. What was open stays open."""
    fixture = walk.fixture().usual()
    app = walk.start(fixture).open().scanned()
    app.settle()
    app.opens("lantern, ", "Build output, 60 MB")
    fixture.fill("lantern/node_modules/another/index.js", 200)
    app.click("Scan again")
    app.sees("Build output, 260 MB")
    app.shot("open-project-grew")
    shutil.rmtree(fixture.path("lantern"))
    shutil.rmtree(fixture.path("lantern-side"))
    fixture.fill("scratch/render/more", 900, reserve=True)
    app.scanned().click("Scan again")
    app.sees("lantern isn't on the disk anymore.", "scratch, 2.4 GB")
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
        app.sees("scratch, ")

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
    said = app.news("Scanned on ", "The scan didn't work")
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
    # With a single processor there is time for a picture.
    app = walk.start(big, processors="0").open()
    app.news("The first scan. Scanning. ")
    app.shot("first-start", scans=True)
    app.click("Stop")
    app.news("The first scan was stopped")
    app.shot("first-start-was-stopped")
    app.close()
    app = walk.start(big).open().scanned()
    app.click("Scan again")
    app.click("Stop")
    app.news("The new scan was stopped")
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
            when = "during" if any("Looking at: Git projects" in seen["label"] for seen in app.look()) else "after"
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
    app.sees("scratch, ")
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
        app.sees("scratch, ")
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
            said = app.scanned().news("Scanned on ")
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
    app.sees("scratch, ")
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
    app.settle()
    app.shot("ring")
    app.list()
    app.sees("two\\u{a}lines, 15 MB", "caf\\xE9-\\xFF\\xFE, 16 MB", "gnp\\u{202e}exe.png, 17 MB")
    app.shot("names")
    for number, name in enumerate(["caf\\xE9-\\xFF\\xFE", "long-name-", "xxx", "\u0645\u0634", "\u6211"]):
        app.keys("home")
        app.click(name)
        app.sees("Main checkout, ")
        app.shot(f"open-{number}")
        app.keys("escape")
    app.close()
    is_same("the scanned folder", before, fixture.state())
    app = walk.start(fixture).open()
    app.sees("caf\\xE9-\\xFF\\xFE, 16 MB")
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
    # What the user gets is optimized too.
    program = [RELEASE / "examples/answers", *command(fixture, "examples/answers")[1:]]
    for processors, view in ((None, "Bubbles"), (None, "List"), ("0-3", "Bubbles"), ("0-3", "List")):
        app = walk.start(fixture, processors=processors, program=program).open()
        app.scanned()
        # It opens with the view of the last time.
        app.list() if view == "List" else app.view("Bubbles")
        # The software driver compiles something for each new kind of shape, and a real one would have done that before.
        opening = app.ask("pause")
        longest, scans, end = 0, 0, time.monotonic() + 9
        while time.monotonic() < end:
            app.click("Scan again")
            scans += 1
            app.tab_to("Contents" if view == "List" else "What takes the space on home")
            while any(element["label"] == "Stop" for element in app.look()):
                if view == "List":
                    app.wheel(15)
                app.keys("down", "enter", "down", "escape", "end", "home")
            longest = max(longest, app.ask("pause"))
        app.shot(f"{view}-{processors}")
        load = " ".join(f"{number:.1f}" for number in os.getloadavg())
        where = f"{view} on processors {processors}" if processors else f"{view} on all processors"
        walk.note(f"{where}: longest pause {longest:.0f} ms in {scans} scans, {opening:.0f} ms while opening, load {load}")
        # On four processors, the software driver that draws 1,500 bubbles and the scan are in each other's way.
        if longest > (200 if processors and view == "Bubbles" else 100):
            raise Wrong(f"the main thread stood still for {longest:.0f} ms")
        app.close()


def real_disk(walk):
    """The disk of this computer. This only looks, and writes nothing outside of its temporary folder."""
    fixture = walk.fixture()
    program = [RELEASE / "examples/answers", "--home", os.path.expanduser("~"), "--data", fixture.data]

    def memory(app):
        lines = dict(line.split(":", 1) for line in Path(f"/proc/{app.process.pid}/status").read_text().splitlines())
        return ", ".join(f"{what} {int(lines[name].split()[0]) / 1000:.0f} MB" for what, name in [("now", "VmRSS"), ("at most", "VmHWM")])

    app = walk.start(fixture, program=program).open()
    app.news("The first scan. Scanning. ")
    app.shot("first-start", scans=True)
    for number in range(3):
        time.sleep(4)
        if any(element["label"] == "Stop" for element in app.look()):
            app.shot(f"first-start-{number}", scans=True)
    app.ask("pause")
    app.find("Scan again", seconds=600)
    walk.note(f"the first scan took {time.monotonic() - app.started:.0f} s, and the longest pause at its end was {app.ask('pause'):.0f} ms. Memory: {memory(app)}")
    app.shot("ring")
    app.click("Git projects, ")
    app.settle()
    app.shot("projects")
    app.list()
    app.click("This computer")
    app.sees("Everything else, ")
    app.shot("list")
    for number in range(3):
        app.first_row()
        row = app.rows()[number]["label"]
        app.click(row)
        app.until(lambda _: not any(row["label"].startswith("Everything else, ") for row in app.look()), "nothing opened")
        app.shot(f"open-{number}")
        app.keys("escape")
        app.sees("Everything else, ")
    app.click("There ")
    app.shot("about-the-scan")
    app.keys("escape")
    walk.note(f"the longest pause while looking around was {app.ask('pause'):.0f} ms")
    app.close()

    app = walk.start(fixture, program=program).open()
    app.sees("Contents", "Stop")
    walk.note(f"after a restart, the last scan and the list are there after {time.monotonic() - app.started:.2f} s")
    app.shot("opened-again", scans=True)
    app.ask("pause")
    app.view("Bubbles")
    while any(element["label"] == "Stop" for element in app.look()):
        app.tab_to("What takes the space on This computer")
        app.keys("right", "enter", "down", "escape", "pagedown", "home")
    walk.note(f"the longest pause during another scan and at its end was {app.ask('pause'):.0f} ms. Memory: {memory(app)}")
    app.shot("ring-again")
    app.close()


PARTS = [interrupted, database, mouse, whole_disk, numbers, keyboard, changes, failures, names, display]
ALONE = [pauses]


def one(name, out):
    walk = Walk(out)
    try:
        next(part for part in [*PARTS, *ALONE, real_disk] if part.__name__ == name)(walk)
    except Wrong as wrong:
        sys.exit(str(wrong))
    finally:
        walk.finish()


def main():
    if sys.argv[1:] in ([], ["--disk"]):
        sys.exit(__doc__)
    out, *wanted = [argument for argument in sys.argv[1:] if argument != "--disk"]
    out = Path(out).resolve()
    looks_at_the_disk = "--disk" in sys.argv
    if out.exists() or ROOT in out.parents:
        sys.exit("OUT has to be a new folder outside of the repository")
    known = [part.__name__ for part in PARTS + ALONE]
    if unknown := [name for name in wanted if name not in known]:
        sys.exit(f"there is no {unknown}. The parts are {known}")
    build = ["cargo", "build", "--package", "reclaim-app", "--package", "reclaim-cli", "--bins", "--example", "answers"]
    subprocess.run(build, cwd=ROOT, check=True)
    if not wanted or looks_at_the_disk or "pauses" in wanted:
        subprocess.run([*build, "--release"], cwd=ROOT, check=True)

    def run(part):
        name = part.__name__
        started = time.monotonic()
        # A disk of its own needs a mount that nothing else on this computer sees.
        alone = ["unshare", "--user", "--map-root-user", "--mount"] if part is whole_disk else []
        walk = [*alone, DISPLAY, sys.executable, "-B", __file__, "--one", name, out / name]
        ended = subprocess.run(walk, stderr=subprocess.PIPE, text=True)
        said = [line for line in ended.stderr.splitlines() if not line.startswith(("libEGL", "MESA"))]
        verdict = "WRONG" if ended.returncode else "ok"
        print(f"{verdict} {name} after {time.monotonic() - started:.0f} s", *said, sep="\n  ", flush=True)
        return ended.returncode == 0

    if looks_at_the_disk:
        sys.exit(not run(real_disk))
    with ThreadPoolExecutor(4) as pool:
        results = list(pool.map(run, [part for part in PARTS if not wanted or part.__name__ in wanted]))
    results += [run(part) for part in ALONE if not wanted or part.__name__ in wanted]
    print(f"{sum(results)} of {len(results)} parts are right. The pictures are in {out}")
    sys.exit(not all(results))


TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
BINARIES, RELEASE = TARGET / "debug", TARGET / "release"

if __name__ == "__main__":
    if sys.argv[1:2] == ["--one"]:
        one(sys.argv[2], Path(sys.argv[3]))
    else:
        main()
