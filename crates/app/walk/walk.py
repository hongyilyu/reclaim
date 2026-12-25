#!/usr/bin/env python3
"""Walks through the app in a real window, with real mouse and keyboard events, on made-up disks.

    crates/app/walk/walk.py OUT [PART...]
    crates/app/walk/walk.py --disk OUT

It builds the app, opens it on a private virtual display for each part, and saves numbered pictures in OUT/PART. OUT
can't exist yet, and has to be outside of the repository. Without PART all of them run, side by side. The last one
measures how long the window ever stands still, so it runs alone. With `taskset -c 24-31` in front of it, it measures on
those processors, which helps where others work on the rest.

With --disk it looks at the disk of this computer instead. Scanning only reads, and the app's data goes into a temporary
folder. The pictures have real names in them, so they stay on this computer. It can ask GitHub with the login of `gh`, like
the app does for its user, and fails at its end if that didn't work.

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
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import NamedTuple

# These would leave compiled files in the repository.
sys.dont_write_bytecode = True
from compare import compare
from desktop import Desktop
from fixture import BINARIES, RELEASE, ROOT, Fixture, Wrong, command, environment

# Both walks use the same one.
DISPLAY = ROOT / "crates/screen/walk/display.sh"


def processors(count):
    """The first ones of those that this walk may use, for `taskset`."""
    return ",".join(map(str, sorted(os.sched_getaffinity(0))[:count]))


class Pause(NamedTuple):
    """How long the main thread needed to react, and what it did in that time, in milliseconds. This tells a slow app from a
    busy computer. It also waits for the disk when a piece of the program isn't in memory, and then `reads` says how often."""

    took: float
    ran: float
    ready: float
    reads: int

    def __str__(self):
        rest = max(self.took - self.ran - self.ready, 0)
        return (
            f"{self.took:.0f} ms (it ran for {self.ran:.0f}, was ready without a processor for {self.ready:.0f}, and waited "
            f"for something else for {rest:.0f}, with {self.reads} major page faults)"
        )


class App:
    """The program in its window."""

    def __init__(self, walk, fixture, processors=None, program=None, more=None):
        self.walk, self.fixture, self.window, self.answers = walk, fixture, None, queue.Queue()
        only = ["taskset", "-c", processors] if processors else []
        self.clicked = (-100, -100), 0
        self.started = time.monotonic()
        self.process = subprocess.Popen(
            [*only, *(program or command(fixture, "examples/answers"))], env=environment(fixture) | (more or {}), text=True,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=walk.log,
        )
        walk.running.append(self.process)
        threading.Thread(target=self._listen, daemon=True).start()

    def _listen(self):
        for line in self.process.stdout:
            self.answers.put(json.loads(line))

    def open(self, has_names=True):
        """Waits for the window, so that it can have the mouse and the keyboard."""
        import x11

        self.window = x11.Window("reclaim")
        if has_names:
            self.ask("name")
        self.look()
        return self

    def ask(self, question):
        try:
            self.process.stdin.write(question + "\n")
            self.process.stdin.flush()
            return self.answers.get(timeout=20)
        except (BrokenPipeError, queue.Empty):
            raise Wrong(f"the program doesn't answer. It ended with {self.process.poll()}") from None

    def pause(self):
        """The longest one since this was asked the last time."""
        return Pause(*self.ask("pause"))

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
        """Waits until nothing moves anymore, except for how far a scan is. What an event does can take a frame to begin."""
        still = lambda: [element for element in self.look() if "Scanning. " not in element["label"]]
        before, end = None, time.monotonic() + 10
        while before != (before := still()):
            if time.monotonic() > end:
                raise Wrong("it never stops moving")
            time.sleep(0.1)

    def reach(self, start):
        """What starts with this. If it is a row further down in the list, that is scrolled first."""
        for _ in range(60):
            seen = self.look()
            area = next((element for element in seen if element["label"].startswith("Contents of ")), None)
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

    def point(self, start, *says):
        """Moves the pointer to this, and sees that the note next to it says all of this."""
        it = self.reach(start)
        self.window.move(int(it["x"] + it["width"] / 2), int(it["y"] + it["height"] / 2))
        self.until(lambda seen: any(it["role"] == "tooltip" and it["label"] in says for it in seen), f"no note says {says}")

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
        # What it says can be there a moment before the picture of it is.
        time.sleep(0.1)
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


class Walk:
    """One part, with its pictures and everything it started."""

    def __init__(self, out):
        self.out, self.shots, self.running, self.fixtures, self.mounts, self.desktops = out, 0, [], [], [], []
        out.mkdir(parents=True)
        self.log = open(out / "log.txt", "w")

    def fixture(self):
        self.fixtures.append(Fixture())
        return self.fixtures[-1]

    def start(self, fixture, **options):
        return App(self, fixture, **options)

    def desktop(self, fixture, color):
        self.desktops.append(Desktop(fixture.bus, color))
        return self.desktops[-1]

    def note(self, text):
        print(text, file=self.log, flush=True)
        print(f"  {self.out.name}: {text}", flush=True)

    def finish(self):
        for process in self.running:
            if process.poll() is None:
                process.kill()
            process.wait()
        for desktop in self.desktops:
            desktop.close()
        for mount in self.mounts:
            subprocess.run(["umount", mount], check=True)
        for fixture in self.fixtures:
            fixture.remove()


def is_same(what, before, after):
    if before != after:
        changed = [name for name in before.keys() | after.keys() if before.get(name) != after.get(name)]
        raise Wrong(f"{what} changed: {changed[:5]}")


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


def mouse(walk):
    """The first start with nothing saved, then everything with the mouse, then closing and opening again."""
    fixture = walk.fixture().everything()
    before = fixture.state()
    app = walk.start(fixture).open().scanned()
    app.news("Scanned on ")
    app.shot("ring")
    app.sees("Git projects, ", "Package caches, ", "Applications, 42 MB", "Everything else, 2.6 GB")
    app.point("harbor, ", "harbor, 20 MB, 16 kB suggested, project at ~/harbor")
    app.shot("note-next-to-the-pointer")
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
    app.opens("harbor, ", "Suggested", "harbor-dark-mode, ", "1 worktree and 1 branch. Already merged, with nothing left behind.")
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
    app.sees("render, 1.5 GB, large folder at ~/scratch/render", "holiday.mov, 1.1 GB, large file at ~/films/holiday.mov")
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
    # Nothing here can be used, and the keys get to every row all the same.
    app.keys("down*2")
    app.shot("inside-third-row")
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
    app.sees("Node, 151 MB")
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
    app.sees("No longer on the disk: lantern", "scratch, 2.4 GB")
    app.shot("open-project-is-gone")
    app.close()


def colors(walk):
    """Light and dark come from the desktop, also when that changes while the window is open."""

    def is_dark(app):
        """What color the corner at the top right has. Nothing else is ever there."""
        width, _, pixels = app.window.picture()
        return max(pixels[(width - 2) * 4:(width - 2) * 4 + 3]) < 100

    def becomes(app, dark):
        app.until(lambda _: is_dark(app) == dark, f"it isn't {'dark' if dark else 'light'}")

    fixture = walk.fixture().everything(small_projects=12)
    desktop = walk.desktop(fixture, "dark")
    # Without the folder, the page for the first start stays, and nothing draws it again by itself.
    away = fixture.root / "away"
    fixture.home.rename(away)
    app = walk.start(fixture).open()
    app.news("There is nothing to show yet. The scan didn't work: ")
    becomes(app, dark=True)
    app.shot("first-page-dark")
    if not desktop.ready.wait(10):
        raise Wrong("the app doesn't listen to changes")
    desktop.turn("light")
    becomes(app, dark=False)
    app.shot("first-page-light")
    desktop.turn("dark")
    becomes(app, dark=True)
    away.rename(fixture.home)
    app.click("Scan again")
    app.sees("Git projects, ")
    app.scanned().settle()
    app.shot("ring-dark")
    app.point("render, ", "render, 1.5 GB, large folder at ~/scratch/render")
    app.shot("note-dark")
    app.opens("lantern, ", "Your call, 5.0 MB")
    app.shot("open-project-dark")
    desktop.turn("light")
    becomes(app, dark=False)
    app.shot("open-project-light")
    app.list()
    desktop.turn("dark")
    becomes(app, dark=True)
    app.shot("project-in-the-list-dark")
    app.keys("escape")
    app.sees("Everything else, ")
    app.shot("list-dark")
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
    app = walk.start(big, processors=processors(1)).open()
    app.news("The first scan. Scanning. ")
    app.shot("first-start", scans=True)
    app.click("Stop")
    app.news("The scan was stopped")
    app.shot("first-start-was-stopped")
    app.close()
    app = walk.start(big).open().scanned()
    app.click("Scan again")
    app.click("Stop")
    app.news("The new scan was stopped")
    app.sees("project-")
    app.shot("stopped")
    app.window.resize(560, 600)
    app.shot("stopped-in-the-smallest-window")
    app.click("Scan again")
    app.find("Stop")
    app.kill()
    # A kill can leave this behind.
    shutil.rmtree(big.check(big.root / "temporary"))
    (big.root / "temporary").mkdir()
    still_there(walk, big, "after-it-was-killed-while-it-scanned")
    # On one processor, as on a busy machine, so that the window closes while the scan still works.
    slow = processors(1)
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
            app.ask("name")
            said = app.scanned().news("Scanned on ")
            app.sees("scratch, ")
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
        app.first_row()
        app.click(name)
        app.sees("Main checkout, ")
        app.shot(f"open-{number}")
        app.keys("escape")
        app.sees("Everything else, ")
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
    """How long the main thread ever needs to react while a large fixture is scanned (3d). Each scan finds other sizes."""
    fixture = walk.fixture()

    def fill(number, size):
        fixture.fill(f"group-{number % 30}/project-{number:04}/film.bin", size / 1000)

    for number in range(1500):
        name = f"group-{number % 30}/project-{number:04}"
        fixture.small_project(name)
        fixture.path(f"{name}/node_modules").mkdir()
        fixture.path(f"{name}/package.json").touch()
        for file in range(100):
            fixture.path(f"{name}/file-{file}").touch()
        fill(number, number * 37 % 200)
    walk.note(f"{sum(len(files) for *_, files in os.walk(fixture.home))} files in 1500 projects")
    # What the user gets is optimized too.
    program = [RELEASE / "examples/answers", *command(fixture, "examples/answers")[1:]]
    # The software driver compiles something for each new kind of shape, and keeps it for this number of processors. A
    # real one doesn't draw with the processors at all, so that isn't measured.
    most = len(os.sched_getaffinity(0))
    for count in (most, 4):
        app = walk.start(fixture, processors=processors(count), program=program).open(has_names=False).scanned()
        app.settle()
        walk.note(f"processors {processors(count)}, with a driver that has never drawn a ring")
        walk.note(f"  the longest pause until the first one was there: {app.pause()}")
        for view in ("List", "Bubbles"):
            app.view(view)
        app.close()
    worst = 0
    for count, view in ((most, "Bubbles"), (most, "List"), (4, "Bubbles"), (4, "List")):
        app = walk.start(fixture, processors=processors(count), program=program).open(has_names=False).scanned()
        starting = app.pause()
        # It opens with the view of the last time.
        app.list() if view == "List" else app.view("Bubbles")
        longest, scans, end = app.pause(), 0, time.monotonic() + 9
        while time.monotonic() < end:
            for number in range(scans, 1500, 50):
                fill(number, (number + scans) * 53 % 200)
            app.click("Scan again")
            scans += 1
            app.tab_to("Contents" if view == "List" else "What takes the space on home")
            while any(element["label"] == "Stop" for element in app.look()):
                if view == "List":
                    app.wheel(15)
                app.keys("down", "enter", "down", "escape", "end", "home")
            longest = max(longest, app.pause())
        app.shot(f"{view}-{count}")
        load = " ".join(f"{number:.1f}" for number in os.getloadavg())
        walk.note(f"{view} on processors {processors(count)}, load {load}")
        walk.note(f"  the longest pause in {scans} scans: {longest}")
        walk.note(f"  the longest pause while it started: {starting}")
        worst = max(worst, longest.took, starting.took)
        app.close()
    # All four are measured first, so that they can be compared.
    if worst > 100:
        raise Wrong(f"the main thread stood still for {worst:.0f} ms")


def of_the_user():
    """Where the home folder and the login of `gh` are. This works only before a display starts, because there `HOME` is a
    temporary folder."""
    home = os.path.expanduser("~")
    settings = os.environ.get("XDG_CONFIG_HOME") or f"{home}/.config"
    return {"WALK_HOME": home, "WALK_GH": os.environ.get("GH_CONFIG_DIR") or f"{settings}/gh"}


def real_disk(walk):
    """The disk of this computer. This only looks, and writes nothing outside of its temporary folder."""
    fixture = walk.fixture()
    program = [RELEASE / "examples/answers", "--home", os.environ["WALK_HOME"], "--data", fixture.data]
    login = {"GH_CONFIG_DIR": os.environ["WALK_GH"]}
    # The one that stands in for it on a made-up disk never answers. This has to be the real one.
    (fixture.programs / "gh").unlink()

    def memory(app):
        lines = dict(line.split(":", 1) for line in Path(f"/proc/{app.process.pid}/status").read_text().splitlines())
        return ", ".join(f"{what} {int(lines[name].split()[0]) / 1000:.0f} MB" for what, name in [("now", "VmRSS"), ("at most", "VmHWM")])

    app = walk.start(fixture, program=program, more=login).open(has_names=False)
    app.news("The first scan. Scanning. ")
    app.shot("first-start", scans=True)
    for number in range(3):
        time.sleep(4)
        if any(element["label"] == "Stop" for element in app.look()):
            app.shot(f"first-start-{number}", scans=True)
    app.pause()
    # A disk with many repositories takes minutes, and longer when it isn't in memory.
    app.find("Scan again", seconds=1800)
    took = time.monotonic() - app.started
    app.shot("ring")
    walk.note(f"the first scan took {took:.0f} s. Memory: {memory(app)}")
    walk.note(f"the longest pause until its ring was there, with a driver that has never drawn one: {app.pause()}")
    pauses = []

    def did(step):
        app.shot(step)
        pauses.append(f"{step} {app.pause().took:.0f}")

    app.click("Git projects, ")
    did("projects")
    app.list()
    did("list-of-projects")
    app.click("This computer")
    app.sees("Everything else, ")
    did("list")
    for number in range(3):
        app.first_row()
        app.click(app.rows()[number]["label"])
        app.until(lambda seen: not any(row["label"].startswith("Everything else, ") for row in seen), "nothing opened")
        did(f"open-{number}")
        app.keys("escape")
        app.sees("Everything else, ")
        did(f"back-{number}")
    app.click("There ")
    did("about-the-scan")
    app.keys("escape")
    walk.note(f"the longest pause of each step in ms: {', '.join(pauses)}")
    app.close()

    app = walk.start(fixture, program=program, more=login).open(has_names=False)
    app.sees("Contents", "Stop")
    walk.note(f"after a restart, the last scan and the list are there after {time.monotonic() - app.started:.2f} s")
    app.shot("opened-again", scans=True)
    app.pause()
    app.view("Bubbles")
    while any(element["label"] == "Stop" for element in app.look()):
        app.tab_to("What takes the space on This computer")
        app.keys("right", "enter", "down", "escape", "pagedown", "home")
    walk.note(f"the longest pause during another scan and at its end: {app.pause()}. Memory: {memory(app)}")
    app.shot("ring-again")
    app.close()
    # A scan that can't ask knows of fewer finished branches, and nothing else would show that.
    with sqlite3.connect(f"file:{fixture.data}/reclaim.sqlite?mode=ro", uri=True) as saved:
        (scan,), = saved.execute("SELECT scan FROM scans")
    saved.close()
    failed = [warning["message"] for warning in json.loads(scan)["warnings"] if "GitHub couldn't be asked" in warning["message"]]
    if failed:
        raise Wrong(f"this scan knows less than it should. {failed[0]}")
    walk.note("GitHub answered, or there was nothing to ask")


PARTS = [interrupted, database, mouse, whole_disk, numbers, keyboard, colors, changes, failures, names, display]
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
        os.environ |= of_the_user()
        sys.exit(not run(real_disk))
    with ThreadPoolExecutor(4) as pool:
        results = list(pool.map(run, [part for part in PARTS if not wanted or part.__name__ in wanted]))
    results += [run(part) for part in ALONE if not wanted or part.__name__ in wanted]
    print(f"{sum(results)} of {len(results)} parts are right. The pictures are in {out}")
    sys.exit(not all(results))


if __name__ == "__main__":
    if sys.argv[1:2] == ["--one"]:
        one(sys.argv[2], Path(sys.argv[3]))
    else:
        main()
