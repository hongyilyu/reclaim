#!/usr/bin/env python3
"""Walks through the screen in a real window, with real mouse and keyboard events.

    crates/screen/walk/walk.py OUT [PART...]

It builds the sample program, opens it on a private virtual display for each part, and saves numbered pictures in
OUT/PART. OUT can't exist yet. Without PART all of them run, side by side.

A part stops at the first step that doesn't lead where it should. The others go on, because no part needs another one,
and the end says which ones went wrong.

Input goes through the X server, like a real mouse and keyboard. Only finding things asks the program: it says what is
on the screen by accessible name, so a control without a name can't be found.
"""

import json
import os
import queue
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]


class Wrong(Exception):
    """A step didn't lead where it should."""


class App:
    """The sample program in its window."""

    def __init__(self, out, disk, *args):
        self.shots, self.lines, self.answers = 0, [], queue.Queue()
        out.mkdir()
        binaries = Path(os.environ["WALK_BINARIES"])
        pipes = {"stdin": subprocess.PIPE, "stdout": subprocess.PIPE, "text": True}
        self.log = open(out / "log.txt", "w")
        self.app = subprocess.Popen([binaries / "sample", disk, "--answer", *args], stderr=self.log, **pipes)
        threading.Thread(target=self.listen, daemon=True).start()
        self.x11 = subprocess.Popen([binaries / "x11-drive", "reclaim sample", out], **pipes)

    def listen(self):
        """The program answers questions with a list, and also prints what the screen asks it for."""
        for line in self.app.stdout:
            if line.startswith("["):
                self.answers.put(json.loads(line))
            else:
                self.lines.append(line.rstrip("\n"))
                self.log.write(line)
                self.log.flush()

    def start(self):
        """Waits for the window."""
        self.answer()
        self.find("This laptop", "label", seconds=20)
        self.settle()

    def close(self):
        for process in (self.x11, self.app):
            process.terminate()
            process.wait()

    def until(self, what, test, seconds=5):
        """Waits until the test gives something, and returns that."""
        end = time.monotonic() + seconds
        while not (found := test()):
            if time.monotonic() > end:
                raise Wrong(what)
            self.rest(0.1)
        return found

    # Input

    def answer(self):
        line = self.x11.stdout.readline().strip()
        if line != "ok":
            raise Wrong(f"x11-drive says {line!r}")

    def x(self, *words):
        self.x11.stdin.write(" ".join(map(str, words)) + "\n")
        self.x11.stdin.flush()
        self.answer()

    def rest(self, seconds):
        time.sleep(seconds)
        if self.app.poll() is not None:
            raise Wrong(f"the program ended with {self.app.returncode}")

    def settle(self):
        """Waits until nothing moves or changes anymore."""
        before = [None]

        def is_same():
            now, before[0] = before[0], self.all()
            return now == before[0]

        self.until("it never stops moving", is_same, seconds=10)

    def click(self, start, role=None, times=1, rest=None):
        self.x("click", *self.middle(self.find(start, role)), times)
        self.settle() if rest is None else self.rest(rest)

    def open(self, start, times=1):
        """Clicks a unit and makes sure that it is the one that opens."""
        self.open_this(self.find(start, "button"), times)

    def open_this(self, unit, times=1):
        self.x("click", *self.middle(unit), times)

        def is_open():
            heading = self.look("", "heading")
            return heading and unit["label"].startswith(heading["label"] + ", ")

        self.until(f"{unit['label']!r} didn't open", is_open)
        self.settle()

    def view(self, name):
        """Switches the view, and waits until it did."""
        self.x("click", *self.middle(self.find(name, "button")))
        self.until(f"the view didn't change to {name}", lambda: self.find(name, "button")["checked"])
        self.settle()

    def hover(self, start):
        self.x("move", *self.middle(self.find(start)))
        self.settle()

    def key(self, *names, rest=None):
        """Presses keys. Without a time to rest, it waits until nothing moves after the last one."""
        for name in names:
            name, _, times = name.partition("*")
            self.x("key", name, times or 1)
            self.rest(0.1 if rest is None else rest)
        if rest is None:
            self.settle()

    def wheel(self, element, notches):
        self.x("wheel", *self.middle(element), notches)
        self.settle()

    def resize(self, width, height):
        self.x("resize", width, height)
        self.rest(0.2)
        self.settle()

    def shot(self, name, moves=False):
        """Takes a picture. Unless it is about a movement, it waits until nothing in the window changes anymore."""
        self.shots += 1
        self.x("shot" if moves else "still", f"{self.shots:02}-{name}")

    # What is there

    def all(self):
        self.app.stdin.write("\n")
        self.app.stdin.flush()
        try:
            return self.answers.get(timeout=20)
        except queue.Empty:
            raise Wrong("the program doesn't answer") from None

    def look(self, start, role=None):
        for element in self.all():
            if (element["label"] or "").startswith(start) and element["visible"] and role in (None, element["role"]):
                return element
        return None

    def find(self, start, role=None, seconds=3):
        try:
            return self.until("", lambda: self.look(start, role), seconds)
        except Wrong:
            labels = "\n  ".join(e["label"] for e in self.all() if e["label"])
            raise Wrong(f"nothing starts with {start!r}. There is\n  {labels}") from None

    @staticmethod
    def middle(element):
        return int(element["x"] + element["width"] / 2), int(element["y"] + element["height"] / 2)

    def rows(self):
        """The rows of the list that can be seen as a whole, from the top."""
        contents = self.find("Contents", "list")
        rows = [e for e in self.all() if (e["id"] or "").startswith("row ") and self.is_in(e, contents)]
        return sorted(rows, key=lambda row: row["y"])

    @staticmethod
    def is_in(element, area):
        return area["y"] <= element["y"] and element["y"] + element["height"] <= area["y"] + area["height"] + 1

    def sees(self, *starts, role=None):
        for start in starts:
            self.find(start, role)

    def misses(self, *starts):
        for start in starts:
            if self.look(start):
                raise Wrong(f"{start!r} shouldn't be there")

    def said(self, start):
        """How often the program printed this, such as what the screen asked it for."""
        self.rest(0.1)
        return sum(line.startswith(start) for line in self.lines)

    def expect(self, what, value, expected):
        if value != expected:
            raise Wrong(f"{what} is {value!r} and not {expected!r}")

    def is_still(self, seconds=2):
        """At rest nothing is drawn."""

        def frames():
            known = self.said("frames: ")
            self.x("key", "f8")
            self.until("it doesn't say how many frames it drew", lambda: self.said("frames: ") > known)
            return int([line for line in self.lines if line.startswith("frames: ")][-1].removeprefix("frames: "))

        self.rest(1)
        before = frames()
        time.sleep(seconds)
        drawn = frames() - before
        if drawn > 1:
            raise Wrong(f"at rest it drew {drawn} frames in {seconds} seconds")


def pointer(app):
    """Everything the mouse can do, in both views."""
    app.sees("329 GB free of 994 GB", "Projects, 308 GB", "Couldn't be read, 26.4 GB")
    app.shot("first-screen")
    app.is_still()
    app.hover("lantern, 187 GB")
    app.sees("lantern, 187 GB, 71.8 GB suggested, project at ~/code/lantern", role="tooltip")
    app.shot("point-at-bubble")
    # The slice of the biggest project is on the right of the top.
    ring = app.find("What takes the space on")
    app.x("move", int(ring["x"] + ring["width"] / 2 + 120), int(ring["y"] + 76))
    app.sees("lantern, 187 GB, 71.8 GB suggested, project at ~/code/lantern. Click to look inside Projects")
    app.shot("point-at-slice")
    app.click("Projects, 308 GB", rest=0.25)
    app.shot("opening-projects", moves=True)
    app.shot("inside-projects")
    app.click("lantern, 187 GB", rest=0.3)
    app.shot("opening-lantern", moves=True)
    app.sees("Suggested, 71.8 GB", "Select all", "reader-highlights, 17.8 GB")
    app.shot("open-project")
    app.wheel(app.find("Contents", "list"), 60)
    app.sees("Build output, 45.6 GB", "The rest stays, 10.3 GB", "Git history, 6.9 GB")
    app.shot("scrolled")
    app.wheel(app.find("Contents", "list"), -80)
    app.click("reader-highlights")
    app.sees("1 worktree selected", "329 GB free, 347 GB after this")
    app.shot("one-selected")
    app.click("Select all")
    app.sees("5 worktrees and 7 branches selected", "329 GB free, 401 GB after this")
    app.shot("all-selected")
    app.click("Clear selection")
    app.misses("5 worktrees and 7 branches selected")
    app.click("Select all")
    app.view("List")
    app.expect("the view was reported", app.said("view: List"), 1)
    app.sees("5 worktrees and 7 branches selected", "Suggested, 71.8 GB, 38%")
    app.shot("list-with-selection")
    app.view("Bubbles")
    app.sees("5 worktrees and 7 branches selected")
    # A double click picks the action and must not confirm it.
    app.click("Remove 5 worktrees and their branches", times=2)
    app.sees("Remove 5 worktrees and their branches?", "Save a recovery file first", "What can't be undone")
    app.expect("runs", app.said("run:"), 0)
    app.shot("plan")
    app.click("Save a recovery file first")
    app.shot("plan-without-recovery-file")
    app.click("Save a recovery file first")
    app.click("Go back")
    app.sees("5 worktrees and 7 branches selected")
    app.click("Remove 5 worktrees and their branches")
    app.click("Remove 5 worktrees and their branches", times=3, rest=0.5, role="button")
    app.shot("running", moves=True)
    app.find("Back to lantern", seconds=8)
    app.expect("runs", app.said("run:"), 1)
    app.sees("Done", "71.8 GB freed. You now have 401 GB free.", "Open the recovery file at ~/.reclaim")
    app.shot("result")
    app.click("Back to lantern")
    # The branches that never had a worktree are still there.
    app.sees("Suggested", "dark-mode-covers", "401 GB free of 994 GB")
    app.misses("reader-highlights")
    app.shot("after")
    app.click("Projects")
    app.sees("atlas-mobile, 28.6 GB")
    app.key("escape")
    app.sees("Projects, 236 GB")
    app.shot("back-at-the-start")

    app.click("Couldn't be read", role="button")
    app.sees("/var/lib/containers. Permission denied", "214 files couldn't be asked")
    app.shot("could-not-be-read")
    app.click("This laptop")
    # Pressing the button on one bubble and letting go on another one opens nothing.
    there = app.find("Projects, 236 GB")
    app.x("press", *app.middle(app.find("Web Browser", "button")))
    app.x("release", *app.middle(app.find("Phone Simulator", "button")))
    app.settle()
    app.expect("the first screen", app.find("Projects, 236 GB"), there)
    # A bit later, so that it isn't the second half of a double click.
    app.rest(0.5)
    app.open("Web Browser")
    app.sees("Data, 2.4 GB")
    app.misses("Select all")
    app.shot("open-application")
    app.key("escape")

    app.view("List")
    app.sees("lantern, 115 GB, project at ~/code/lantern, 12%")
    app.shot("list")
    for kind in ("Applications, 13%", "Package caches, 4.7%", "Everything else, 15%", "Projects, 24%"):
        app.click(kind)
        app.shot("list-" + kind.split(",")[0].lower().replace(" ", "-"))
    app.wheel(app.find("Contents", "list"), 80)
    last = app.rows()[-1]
    app.shot("list-end")
    app.open_this(last)
    app.shot("last-row-open")
    app.click("Projects")
    app.expect("the place of the last row", app.find(last["label"])["y"], last["y"])
    app.shot("list-end-again")


def keyboard(app):
    """The same way without the mouse."""
    app.key("right", "right", "right")
    app.sees("atlas-mobile, 28.6 GB", role="tooltip")
    app.shot("bubble-with-keyboard")
    app.key("pagedown")
    app.sees("Phone Simulator, 41.3 GB", role="tooltip")
    app.key("home")
    app.key("enter")
    app.sees("Suggested, 71.8 GB")
    app.shot("opened-with-enter")
    app.key("down", "down")
    app.shot("keyboard-on-a-heading")
    app.key("down", "space", "down", "space")
    app.sees("2 worktrees selected")
    app.key("home", "space")
    app.sees("5 worktrees and 7 branches selected")
    app.shot("selected-with-space")
    app.key("home", "tab", "tab", "tab")
    app.shot("keyboard-on-an-action")
    app.key("enter")
    app.sees("Remove 5 worktrees, keep their branches?")
    app.key("enter", "space")
    app.expect("runs", app.said("run:"), 0)
    app.key("tab", "space")
    app.expect("the recovery file", app.find("Save a recovery file first")["checked"], False)
    app.shot("plan-with-keyboard")
    app.key("escape")
    app.sees("5 worktrees and 7 branches selected")
    app.key("home", "tab", "tab", "tab", "enter")
    app.expect("the recovery file", app.find("Save a recovery file first")["checked"], True)
    app.key("tab", "tab", "tab")
    app.shot("keyboard-on-confirm")
    app.key("enter")
    app.key("escape", "enter", rest=0.1)
    app.find("Back to lantern", seconds=8)
    app.expect("runs", app.said("run:"), 1)
    app.sees("Done")
    app.shot("result")
    app.key("escape")
    app.sees("lantern")
    app.key("escape")
    app.sees("Projects, 236 GB")
    app.sees("lantern, 115 GB", role="tooltip")
    app.shot("back-on-the-same-bubble")

    app.key("shift-tab")
    app.key("enter")
    app.expect("the view was reported", app.said("view: List"), 1)
    app.key("tab")
    app.key("tab", "tab", "tab", "tab", "tab", rest=0.1)
    app.shot("keyboard-in-the-list")
    app.key("end")
    app.shot("last-row")
    app.key("enter")
    app.shot("last-row-open")
    app.key("escape")
    app.shot("last-row-again")


def hurry(app):
    """Clicks and keys in the middle of movements, and a window that changes its size."""
    lantern, projects = app.middle(app.find("lantern, 187 GB")), app.middle(app.find("Projects, 308 GB"))
    steps = (("click", *lantern), ("key", "escape"), ("click", *projects), ("click", *lantern), ("key", "escape", 3))
    for pause in (0.02, 0.1, 0.2, 0.3, 0.45):
        for step in steps:
            app.x(*step)
            app.rest(pause)
    app.shot("in-a-hurry")
    app.key("escape*3")
    app.settle()
    app.sees("Projects, 308 GB", "lantern, 187 GB")
    app.expect("the bubble is", app.middle(app.find("lantern, 187 GB")), lantern)
    for _ in range(6):
        app.x("click", *app.middle(app.find("List")))
        app.x("click", *app.middle(app.find("Bubbles")))
    app.settle()
    app.open("lantern, 187 GB", times=2)
    app.misses("1 worktree selected")
    app.sees("Suggested, 71.8 GB")
    app.key("f5", rest=0.2)
    app.click("reader-highlights", times=3)
    app.sees("1 worktree selected")
    app.key("f5")
    app.sees("1 worktree selected")
    app.shot("newer-data-with-a-selection")
    narrow, wide = ((560, 600), (561, 900), (620, 700)), ((621, 700), (999, 700), (1000, 700), (1300, 900), (900, 680))
    for width, height in narrow + wide:
        app.resize(width, height)
        app.sees("1 worktree selected", "Remove 1 worktree")
        app.shot(f"open-at-{width}x{height}")
    app.key("escape")
    for width, height in ((560, 600), (560, 900), (1300, 600), (1300, 900)):
        app.resize(width, height)
        app.shot(f"start-at-{width}x{height}")
    for width in range(1300, 560, -40):
        app.x("resize", width, 700)
    app.rest(0.3)
    app.shot("after-dragging-the-edge")
    app.is_still()


def narrow(app):
    """A narrow window, where an opened unit is below the ring."""
    app.resize(560, 680)
    app.shot("first-screen")
    app.click("lantern")
    app.click("Select all")
    app.shot("selected")
    # The last action is out of view. The Tab key brings it into view, and the wheel takes the keyboard away from it.
    app.key("home", "tab*6")
    app.expect("the last action is in view", app.find("Delete 7 branches")["visible"], True)
    app.shot("keyboard-on-the-last-action")
    app.wheel(app.find("Clear build output in 5 worktrees"), -20)
    app.key("enter")
    app.expect("plans", app.said("prepare:"), 0)
    app.shot("last-action-out-of-view")
    app.click("Remove everything selected")
    app.shot("plan")
    app.click("Go back")
    app.view("List")
    app.shot("list-selected")
    app.click("Remove everything selected")
    app.shot("list-plan")
    app.key("escape")
    app.key("escape")
    app.shot("list")


def cramped(app):
    """The smallest window, with a unit whose name and path are as long as they get."""
    app.resize(560, 600)
    app.click("a-name-as-long-as")
    app.click("Select all")
    for view, part, count in (("Bubbles", "some-of-the-work-8", 4), ("List", "some-of-the-work-7", 5)):
        app.view(view)
        app.shot(f"{view}-selected".lower())
        contents = app.find("Contents", "list")
        app.expect("the list has room for two rows", contents["height"] >= 96, True)
        for _ in range(20):
            app.wheel(contents, 5)
            row = app.look(part, "checkbox")
            if row and app.is_in(row, contents):
                break
        app.click(part)
        app.expect("the part is selected", app.find(part)["checked"], True)
        app.shot(f"{view}-end".lower())
        app.click(f"Remove {count} worktrees and their branches")
        app.shot(f"{view}-plan".lower())
        app.key("escape")


def losses(app):
    """What a removal without a recovery file names."""
    app.click("lantern, 187 GB")
    for part in ("sync-engine", "billing-webhooks", "local-summaries"):
        for _ in range(40):
            row = app.look(part, "checkbox")
            if row and app.is_in(row, app.find("Contents", "list")):
                break
            app.wheel(app.find("Contents", "list"), 2)
        app.click(part)
        in_view = app.is_in(app.find(part, "checkbox"), app.find("Contents", "list"))
        app.expect("the clicked row is in view", in_view, True)
    app.click("Remove 3 worktrees and their branches")
    app.sees("2 ignored files in billing-webhooks", "local/customers.csv")
    app.misses("9 commits in sync-engine")
    app.shot("with-recovery-file")
    app.click("Save a recovery file first")
    app.sees("9 commits in sync-engine", "8c1f20e Try another way")
    app.shot("without-recovery-file")
    app.wheel(app.find("What will happen", "list"), 6)
    app.sees("Uncommitted changes in 4 files in billing-webhooks", "src/billing.rs")
    app.shot("without-recovery-file-more")
    # In newer data one more file has changes. The plan didn't name it, so it can't be confirmed.
    app.key("f5")
    app.sees("This changed on the disk, so nothing was removed. Look at it again first.")
    app.misses("Remove 3 worktrees and their branches?")
    app.shot("something-else-would-be-lost")
    app.click("Remove 3 worktrees and their branches")
    app.click("Save a recovery file first")
    app.sees("Uncommitted changes in 5 files in billing-webhooks")
    # The same data once more changes nothing, so the plan is still there and can be confirmed.
    app.key("f5")
    app.expect("plans", app.said("prepare:"), 4)
    app.sees("Remove 3 worktrees and their branches", role="button")
    app.sees("Uncommitted changes in 5 files in billing-webhooks")
    app.shot("the-plan-is-the-same")
    app.expect("runs", app.said("run:"), 0)


def folders(app):
    """Large folders: one that can go, one with a worktree in the way, and one with unsaved work."""
    app.shot("first-screen")
    app.sees("crash/core, 9.0 GB")
    app.open("tests/out, 17.4 GB")
    app.sees("Remove the folder isn't possible. The worktree nightly of test-bench is inside.")
    app.shot("something-is-in-the-way")
    app.key("escape")
    app.open("old-backups, 6.2 GB")
    app.sees("Remove the folder isn't possible. Another disk or folder is connected inside, at /home/robin/scratch/")
    app.shot("a-long-path-is-in-the-way")
    app.key("escape")
    # Once the worktree is gone, nothing is in the way anymore.
    app.open("test-bench, 20 MB")
    app.click("nightly")
    app.click("Remove 1 worktree, keep its branch")
    app.click("Remove 1 worktree, keep its branch", role="button")
    app.click("Back to test-bench")
    app.sees("nightly, 2 commits not merged")
    app.key("escape")
    app.open("tests/out, 17.4 GB")
    app.sees("Remove the folder, frees 17.4 GB")
    app.key("escape")
    app.open("old-laptop/out, 11.9 GB")
    app.click("Remove the folder")
    app.sees("2 commits in a repository inside it", "The folder and everything in it.")
    app.misses("Save a recovery file first")
    app.shot("unsaved-work-inside")
    app.key("escape", "escape")
    app.open("frames, 38.2 GB")
    app.click("Show in folder")
    app.expect("the folder was shown", app.said("reveal: /home/robin/scratch/frames"), 1)
    app.click("Remove the folder", role="button")
    app.click("Remove the folder", role="button")
    app.find("Done", seconds=8)
    app.shot("folder-is-gone")
    app.click("Back to This laptop")
    app.misses("frames")
    app.shot("start-without-it")


def trouble(app):
    """A removal where steps are left out, fail and are never reached."""
    app.click("leaky-boat, 48.0 GB")
    app.click("Select all")
    app.click("Remove 5 worktrees, keep their branches")
    app.click("Remove 5 worktrees, keep their branches", role="button")
    app.find("Back to leaky-boat", seconds=8)
    app.sees("Done, except for 3 steps", "23.0 GB freed.")
    app.shot("result")
    app.wheel(app.find("What happened", "list"), 10)
    app.shot("result-end")
    app.click("Back to leaky-boat")
    app.sees("in-use, 11.0 GB")
    app.shot("what-is-left")
    app.key("escape")
    app.open("unplugged-drive, 8.0 GB")
    app.click("Select all")
    app.sees("Remove 1 worktree, keep its branch isn't possible. The drive it is on isn't connected.")
    app.shot("not-possible")
    app.key("escape")
    app.open("half-a-copy, 6.0 GB")
    app.click("Select all")
    app.click("Remove 1 worktree, keep its branch")
    app.sees("The steps couldn't be worked out. Git can't read the index of broken-index.")
    app.shot("no-plan")


def long_run(app):
    """A removal with more steps than there is room for. The list goes along with them."""
    app.open("lantern, 187 GB")
    app.click("Select all")
    app.click("Remove everything selected")
    app.click("Remove everything selected", role="button", rest=0)

    def is_at_the_end():
        seen = {e["label"] for e in app.all() if e["visible"] and e["label"]}
        # The first view never has these.
        late = tuple(f"Step {step}, " for step in range(13, 19))
        return "Working" in seen and any(label.startswith(late) for label in seen)

    app.until("the list doesn't go along with the steps", is_at_the_end, seconds=8)
    app.shot("near-the-end", moves=True)
    app.find("Back to lantern", seconds=8)
    app.sees("Done")
    app.shot("result")


def full_disk(app):
    """A disk without any space left, where not even the recovery file fits."""
    app.sees("0 B free of 491 GB")
    app.open("lantern, 116 GB")
    app.click("Select all")
    app.click("Delete 7 branches")
    app.click("Delete 7 branches", role="button")
    app.find("Nothing was removed", seconds=8)
    app.sees("Step 1, Write the recovery file", "0 B freed. You now have 0 B free.", "The recovery file comes first")
    app.shot("no-space-for-a-recovery-file")
    app.click("Back to lantern")
    app.wheel(app.find("Contents", "list"), 4)
    app.sees("dark-mode-covers")


def crowd(app):
    """1,500 projects and 60 large folders."""
    app.shot("first-screen")
    app.is_still()
    app.click("Projects, 332 GB")
    app.shot("inside-projects")
    app.key("end")
    app.sees("project-1500, 33 MB", role="tooltip")
    app.shot("smallest-bubble")
    app.key("enter")
    app.sees("project-1500", role="heading")
    app.shot("smallest-open")
    app.key("escape")
    app.sees("project-1500, 33 MB", role="tooltip")
    app.key("escape")
    app.click("Everything else, 327 GB", role="button")
    app.sees("experiment-01/tmp, 45.0 GB, large folder at ~/scratch/experiment-01/tmp", role="button")
    app.shot("large-folders")
    app.view("List")
    app.shot("list-of-large-folders")
    app.click("Projects, 17%", role="button")
    app.wheel(app.find("Contents", "list"), 1200)
    app.sees("project-1500, 33 MB", role="button")
    app.shot("end-of-the-list")
    app.open("project-1500, 33 MB")
    app.key("escape")
    app.sees("project-1500, 33 MB", role="button")


def hard(app):
    """Opens the biggest and the smallest unit, in both views."""
    app.shot("bubbles")
    app.view("List")
    app.shot("list")
    units = []
    for which, key, at in (("biggest", "home", 0), ("smallest", "end", -1)):
        app.key(key)
        row = app.rows()[at]
        app.open_this(row)
        app.shot(f"list-{which}")
        app.key("escape")
        # A bubble has the same name, without the share.
        units.append((which, row["label"].rpartition(", ")[0]))
    app.view("Bubbles")
    for which, name in units:
        app.open(name)
        app.shot(which)
        app.key("escape")


def hard_and_wide(app):
    app.resize(1300, 860)
    hard(app)


DISKS = "big full many crowd no-space one giant missing-kind empty names trouble folders over".split()
PARTS = {
    "pointer-light": (pointer, ["big", "--light"]),
    "pointer-dark": (pointer, ["big", "--dark"]),
    "keyboard-light": (keyboard, ["big", "--light"]),
    "keyboard-dark": (keyboard, ["big", "--dark"]),
    "hurry": (hurry, ["big", "--light"]),
    "narrow-light": (narrow, ["big", "--light"]),
    "narrow-dark": (narrow, ["full", "--dark"]),
    "cramped": (cramped, ["names", "--light"]),
    "losses": (losses, ["big", "--dark"]),
    "folders": (folders, ["folders", "--light"]),
    "trouble": (trouble, ["trouble", "--light"]),
    "crowd": (crowd, ["crowd", "--light"]),
    "long-run": (long_run, ["big", "--light"]),
    "full-disk": (full_disk, ["no-space", "--light"]),
    **{f"hard-light-{disk}": (hard, [disk, "--light"]) for disk in DISKS},
    **{f"hard-dark-wide-{disk}": (hard_and_wide, [disk, "--dark"]) for disk in DISKS},
    "still": (pointer, ["big", "--light", "--still"]),
}


def walk(part, out):
    """Runs one part on the display of this process."""
    run, args = PARTS[part]
    app = App(out, *args)
    try:
        app.start()
        run(app)
    except Wrong as error:
        print(f"{part}: WRONG after picture {app.shots}. {error}")
        if app.app.poll() is None and app.x11.poll() is None:
            app.shot("wrong", moves=True)
        return 1
    finally:
        app.close()
    print(f"{part}: fine, {app.shots} pictures")
    return 0


def main():
    if sys.argv[1:2] == ["--here"]:
        return walk(sys.argv[2], Path(sys.argv[3]))
    if len(sys.argv) < 2 or not set(sys.argv[2:]) <= set(PARTS):
        print(__doc__, "\nParts:", *PARTS)
        return 2
    out, parts = Path(sys.argv[1]).resolve(), sys.argv[2:] or list(PARTS)
    if out.is_relative_to(ROOT):
        print("Save the pictures outside the repository.")
        return 2
    try:
        out.mkdir(parents=True)
    except FileExistsError:
        print(f"{out} exists already. Pick a new folder, so that no older picture is in it.")
        return 2
    # It needs no display, but this keeps what it writes away from the home folder.
    if not subprocess.run([HERE / "display.sh", "fc-list", ":charset=1f3d5"], capture_output=True).stdout:
        print("This system has no emoji font, so emoji show as boxes in the pictures.")
    build = ["cargo", "build", "-p", "reclaim-screen", "--examples"]
    subprocess.run(build, cwd=ROOT, check=True)
    target = os.environ.get("CARGO_TARGET_DIR", ROOT / "target")
    env = {**os.environ, "WALK_BINARIES": str(Path(target) / "debug" / "examples")}

    def on_display(part):
        command = [HERE / "display.sh", sys.executable, __file__, "--here", part, out / part]
        return subprocess.run(command, env=env).returncode

    with ThreadPoolExecutor(max_workers=max(1, (os.cpu_count() or 4) // 2)) as pool:
        results = list(pool.map(on_display, parts))
    wrong = [part for part, result in zip(parts, results) if result]
    print("Everything leads where it should." if not wrong else f"Something is wrong in {', '.join(wrong)}.")
    print("The pictures are in", out)
    return int(any(results))


if __name__ == "__main__":
    sys.exit(main())
