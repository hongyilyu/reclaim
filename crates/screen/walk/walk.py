#!/usr/bin/env python3
"""Walks through the screen in a real window, with real mouse and keyboard events.

    crates/screen/walk/walk.py OUT [PART...]

It builds the sample program, opens it on a private virtual display for each part, and saves numbered pictures in
OUT/PART. A part stops at the first step that doesn't lead where it should. Without PART all of them run, side by side.

Input goes through the X server, like a real mouse and keyboard. Only finding things uses gpui-kit's driver: it says
what is on the screen by accessible name, so a control without a name can't be found.
"""

import json
import os
import re
import socket
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
ROLES = "button checkbox switch listitem heading status note alert group label tooltip list".split()
ARROWS = ("up", "down", "left", "right")


class Wrong(Exception):
    """A step didn't lead where it should."""


class App:
    """The sample program in its window."""

    # A bubble is called after its section and its unit.
    SECTIONS = ("projects/", "applications/", "caches/", "rest/", "unread/")

    def __init__(self, out, disk, *args):
        self.out, self.shots, self.disk = Path(out), 0, disk
        args = [disk, *args]
        self.out.mkdir(parents=True, exist_ok=True)
        self.folder = tempfile.TemporaryDirectory()
        path = os.path.join(self.folder.name, "driver")
        binaries = Path(os.environ["WALK_BINARIES"])
        self.log = open(self.out / "log.txt", "w+")
        self.app = subprocess.Popen(
            [binaries / "sample", *args], stdout=self.log, stderr=self.log, env={**os.environ, "GPUI_KIT_DRIVER": f"socket:{path}"}
        )
        self.x11 = subprocess.Popen(
            [binaries / "x11-drive", "reclaim sample"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
        )
        self.answer()
        self.driver = socket.socket(socket.AF_UNIX)
        for _ in range(100):
            try:
                self.driver.connect(path)
                break
            except OSError:
                time.sleep(0.05)
        self.replies = self.driver.makefile("r")
        self.rest(1.4)

    def close(self):
        for process in (self.x11, self.app):
            process.terminate()
            process.wait()
        self.folder.cleanup()

    # Input

    def answer(self):
        line = self.x11.stdout.readline().strip()
        if line != "ok":
            raise Wrong(f"x11-drive says {line!r}")

    def x(self, *words):
        self.x11.stdin.write(" ".join(map(str, words)) + "\n")
        self.x11.stdin.flush()
        self.answer()

    def rest(self, seconds=0.8):
        time.sleep(seconds)
        if self.app.poll() is not None:
            raise Wrong(f"the program ended with {self.app.returncode}")

    def click(self, start, times=1, rest=0.8, role=None):
        self.x("click", *self.middle(self.find(start, role)), times)
        self.rest(rest)

    def hover(self, start):
        self.x("move", *self.middle(self.find(start)))
        self.rest(0.3)

    def key(self, *names, rest=0.15):
        for name in names:
            name, _, times = name.partition("*")
            self.x("key", name, times or 1)
            self.rest(rest)

    def resize(self, width, height):
        self.x("resize", width, height)
        self.rest(0.4)

    def shot(self, name):
        self.shots += 1
        self.x("shot", self.out / f"{self.shots:02}-{name}.png")

    # What is there

    def ask(self, command):
        self.driver.sendall((command + "\n").encode())
        return json.loads(self.replies.readline())

    def all(self, role=None):
        found = []
        for role in [role] if role else ROLES:
            found += self.ask(f"find role:{role}").get("elements", [])
        return found

    def look(self, start, role=None):
        fits = [e for e in self.all(role) if (e["label"] or "").startswith(start) and e["visible"]]
        return fits[0] if fits else None

    def wait_for(self, start, role=None, seconds=3):
        """The software graphics driver can be slow, so what isn't there yet gets some time."""
        end = time.time() + seconds
        while True:
            found = self.look(start, role)
            if found or time.time() > end:
                return found
            self.rest(0.1)

    def find(self, start, role=None):
        found = self.wait_for(start, role)
        if not found:
            labels = "\n  ".join(e["label"] or "-" for e in self.all())
            raise Wrong(f"nothing starts with {start!r}. There is\n  {labels}")
        return found

    @staticmethod
    def middle(element):
        box = element["bounds"]
        return int(box["x"] + box["width"] / 2), int(box["y"] + box["height"] / 2)

    def sees(self, *starts):
        for start in starts:
            self.find(start)

    def misses(self, *starts):
        for start in starts:
            if self.look(start):
                raise Wrong(f"{start!r} shouldn't be there")

    def said(self, line):
        """How often the program was asked for this."""
        self.log.flush()
        return len(re.findall(f"^{re.escape(line)}", (self.out / "log.txt").read_text(), re.M))

    def expect(self, what, value, expected):
        if value != expected:
            raise Wrong(f"{what} is {value!r} and not {expected!r}")

    def is_still(self, seconds=2):
        """At rest nothing is drawn."""

        def frames():
            self.key("f8")
            self.log.flush()
            return int(re.findall(r"^frames: (\d+)", (self.out / "log.txt").read_text(), re.M)[-1])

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
    app.sees("lantern. 187 GB. 71.8 GB suggested")
    app.shot("point-at-bubble")
    # The slice of the biggest project is on the right of the top.
    ring = app.find("What takes the space on")["bounds"]
    app.x("move", int(ring["x"] + ring["width"] / 2 + 120), int(ring["y"] + 76))
    app.rest(0.3)
    app.sees("lantern. 187 GB. 71.8 GB suggested. Click to look inside Projects")
    app.shot("point-at-slice")
    app.click("Projects, 308 GB", rest=0.25)
    app.shot("opening-projects")
    app.rest()
    app.shot("inside-projects")
    app.click("lantern, 187 GB", rest=0.3)
    app.shot("opening-lantern")
    app.rest()
    app.sees("Suggested, 71.8 GB", "Select all", "reader-highlights, 17.8 GB")
    app.shot("open-project")
    app.x("wheel", 700, 400, 60)
    app.rest(0.3)
    app.sees("Build output, 45.6 GB", "The rest stays: Git history 6.9 GB and main folder 3.4 GB.")
    app.shot("scrolled")
    app.x("wheel", 700, 400, -80)
    app.rest(0.3)
    app.click("reader-highlights")
    app.sees("1 worktree selected", "329 GB free, 347 GB after this")
    app.shot("one-selected")
    app.click("Select all")
    app.sees("5 worktrees and 7 branches selected", "329 GB free, 401 GB after this")
    app.shot("all-selected")
    app.click("Clear selection")
    app.misses("5 worktrees and 7 branches selected")
    app.click("Select all")
    app.click("List")
    app.expect("the view was reported", app.said("view: List"), 1)
    app.sees("5 worktrees and 7 branches selected", "Suggested, 71.8 GB, 38%")
    app.shot("list-with-selection")
    app.click("Bubbles")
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
    app.shot("running")
    app.rest(3)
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
    app.key("escape", rest=0.8)
    app.sees("Projects, 236 GB")
    app.shot("back-at-the-start")

    app.click("Couldn't be read", role="button")
    app.sees("/var/lib/containers. Permission denied", "214 files couldn't be asked")
    app.shot("could-not-be-read")
    app.click("This laptop")
    app.click("Web Browser", role="button")
    app.sees("Data, 2.4 GB")
    app.misses("Select all")
    app.shot("open-application")
    app.key("escape", rest=0.8)

    app.click("List")
    app.sees("lantern, 115 GB, 12%")
    app.shot("list")
    for kind in ("Applications, 13%", "Package caches, 4.7%", "Everything else, 15%", "Projects, 24%"):
        app.click(kind)
        app.shot("list-" + kind.split(",")[0].lower().replace(" ", "-"))
    app.x("wheel", 450, 500, 80)
    app.rest(0.3)
    last = [e for e in app.all("button") if re.search(r"%$", e["label"] or "") and e["visible"] and e["bounds"]["y"] > 150]
    last = max(last, key=lambda e: e["bounds"]["y"])
    app.shot("list-end")
    app.x("click", *app.middle(last))
    app.rest()
    app.sees(last["label"].split(",")[0])
    app.shot("last-row-open")
    app.click("Projects")
    app.expect("the place of the last row", app.find(last["label"])["bounds"]["y"], last["bounds"]["y"])
    app.shot("list-end-again")


def keyboard(app):
    """The same way without the mouse."""
    app.key("right", "right", "right", rest=0.2)
    app.sees("atlas-mobile. 28.6 GB")
    app.shot("bubble-with-keyboard")
    app.key("pagedown", rest=0.3)
    app.sees("Phone Simulator. 41.3 GB")
    app.key("home", rest=0.2)
    app.key("enter", rest=0.9)
    app.sees("Suggested, 71.8 GB")
    app.shot("opened-with-enter")
    app.key("down", "space", "down", "space", rest=0.2)
    app.sees("2 worktrees selected")
    app.key("home", "space", rest=0.3)
    app.sees("5 worktrees and 7 branches selected")
    app.shot("selected-with-space")
    app.key("home", "tab", "tab", "tab", rest=0.2)
    app.shot("keyboard-on-an-action")
    app.key("enter", rest=0.8)
    app.sees("Remove 5 worktrees, keep their branches?")
    app.key("enter", "space", rest=0.3)
    app.expect("runs", app.said("run:"), 0)
    app.key("tab", "space", rest=0.3)
    app.expect("the recovery file", app.find("Save a recovery file first")["checked"], False)
    app.shot("plan-with-keyboard")
    app.key("escape", rest=0.4)
    app.sees("5 worktrees and 7 branches selected")
    app.key("home", "tab", "tab", "tab", "enter", rest=0.4)
    app.rest(0.4)
    app.expect("the recovery file", app.find("Save a recovery file first")["checked"], True)
    app.key("tab", "tab", "tab", rest=0.2)
    app.shot("keyboard-on-confirm")
    app.key("enter", rest=0.4)
    app.key("escape", "enter", rest=0.1)
    app.rest(3)
    app.expect("runs", app.said("run:"), 1)
    app.sees("Done")
    app.shot("result")
    app.key("escape", rest=0.5)
    app.sees("lantern")
    app.key("escape", rest=0.9)
    app.sees("Projects, 236 GB", "lantern. 115 GB")
    app.shot("back-on-the-same-bubble")

    app.key("shift-tab", rest=0.2)
    app.key("enter", rest=0.6)
    app.expect("the view was reported", app.said("view: List"), 1)
    app.key("tab", rest=0.2)
    app.key("tab", "tab", "tab", "tab", "tab", rest=0.1)
    app.shot("keyboard-in-the-list")
    app.key("end", rest=0.3)
    app.shot("last-row")
    app.key("enter", rest=0.6)
    app.shot("last-row-open")
    app.key("escape", rest=0.6)
    app.shot("last-row-again")


def hurry(app):
    """Clicks and keys in the middle of movements, and a window that changes its size."""
    lantern, projects = app.middle(app.find("lantern, 187 GB")), app.middle(app.find("Projects, 308 GB"))
    for pause in (0.02, 0.1, 0.2, 0.3, 0.45):
        for step in (("click", *lantern), ("key", "escape"), ("click", *projects), ("click", *lantern), ("key", "escape", 3)):
            app.x(*step)
            app.rest(pause)
    app.shot("in-a-hurry")
    app.key("escape*3")
    app.rest(1)
    app.sees("Projects, 308 GB", "lantern, 187 GB")
    app.expect("the bubble is", app.middle(app.find("lantern, 187 GB")), lantern)
    for _ in range(6):
        app.x("click", *app.middle(app.find("List")))
        app.x("click", *app.middle(app.find("Bubbles")))
    app.click("lantern, 187 GB", times=2)
    app.sees("Suggested, 71.8 GB")
    app.key("f5", rest=0.2)
    app.click("reader-highlights", times=3)
    app.sees("1 worktree selected")
    app.key("f5", rest=0.8)
    app.sees("1 worktree selected")
    app.shot("newer-data-with-a-selection")
    for width, height in ((560, 480), (561, 900), (620, 700), (621, 700), (999, 700), (1000, 700), (1300, 900), (900, 680)):
        app.resize(width, height)
        app.sees("1 worktree selected", "Remove 1 worktree")
        app.shot(f"open-at-{width}x{height}")
    app.key("escape", rest=0.9)
    for width, height in ((560, 480), (560, 900), (1300, 480), (1300, 900)):
        app.resize(width, height)
        app.shot(f"start-at-{width}x{height}")
    for width in range(1300, 560, -40):
        app.x("resize", width, 700)
    app.rest(0.3)
    app.shot("after-dragging-the-edge")
    app.is_still()


def narrow(app):
    """A narrow window, where an opened unit is below the ring."""
    app.shot("first-screen")
    app.click("lantern")
    app.click("Select all")
    app.shot("selected")
    app.click("Remove everything selected")
    app.shot("plan")
    app.click("Go back")
    app.click("List")
    app.shot("list-selected")
    app.click("Remove everything selected")
    app.shot("list-plan")
    app.key("escape", rest=0.4)
    app.key("escape", rest=0.6)
    app.shot("list")


def losses(app):
    """What a removal without a recovery file names."""
    app.click("lantern, 187 GB")
    for part in ("sync-engine", "billing-webhooks", "local-summaries"):
        for _ in range(40):
            row, rows = app.look(part, "checkbox"), app.find("Contents")["bounds"]
            if row and row["bounds"]["y"] + row["bounds"]["height"] < rows["y"] + rows["height"]:
                break
            app.x("wheel", 700, 300, 2)
            app.rest(0.1)
        app.click(part, rest=0.3)
        row, rows = app.find(part, "checkbox")["bounds"], app.find("Contents")["bounds"]
        app.expect("the clicked row is in view", row["y"] + row["height"] <= rows["y"] + rows["height"] + 1, True)
    app.click("Remove 3 worktrees and their branches")
    app.sees("2 ignored files in billing-webhooks", "local/customers.csv")
    app.misses("9 commits in sync-engine")
    app.shot("with-recovery-file")
    app.click("Save a recovery file first")
    app.sees("9 commits in sync-engine", "8c1f20e Try another way")
    app.shot("without-recovery-file")
    app.x("wheel", 700, 300, 6)
    app.rest(0.2)
    app.sees("Uncommitted changes in 4 files in billing-webhooks", "src/billing.rs")
    app.shot("without-recovery-file-more")


def folders(app):
    """Large folders: one that can go, one with a worktree in the way, and one with unsaved work."""
    app.shot("first-screen")
    app.click("out, 17.4 GB")
    app.sees("Remove the folder isn't possible. The worktree reader-highlights of lantern is inside.")
    app.shot("something-is-in-the-way")
    app.key("escape", rest=0.9)
    app.click("out, 11.9 GB")
    app.click("Remove the folder")
    app.sees("2 commits in a repository inside it", "The folder and everything in it.")
    app.misses("Save a recovery file first")
    app.shot("unsaved-work-inside")
    app.key("escape", "escape", rest=0.8)
    app.click("frames, 38.2 GB")
    app.click("Show in folder")
    app.expect("the folder was shown", app.said("reveal: /home/robin/scratch/frames"), 1)
    app.click("Remove the folder", role="button")
    app.click("Remove the folder", role="button")
    app.rest(0.6)
    app.sees("Done")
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
    app.rest(2)
    app.sees("Done, except for 3 steps", "23.0 GB freed.")
    app.shot("result")
    app.x("wheel", 700, 400, 10)
    app.rest(0.3)
    app.shot("result-end")
    app.click("Back to leaky-boat")
    app.sees("in-use, 11.0 GB")
    app.shot("what-is-left")
    app.key("escape", rest=0.9)
    app.click("unplugged-drive, 8.0 GB")
    app.click("Select all")
    app.click("Remove 1 worktree, keep its branch")
    app.sees("The steps couldn't be worked out. The drive it is on isn't connected.")
    app.shot("no-plan")


def crowd(app):
    """1,500 projects and 60 large folders."""
    app.shot("first-screen")
    app.is_still()
    app.click("Projects, 332 GB")
    app.shot("inside-projects")
    app.key("end", rest=0.3)
    app.sees("project-1500. 33 MB")
    app.shot("smallest-bubble")
    app.key("enter", rest=0.9)
    app.sees("project-1500")
    app.shot("smallest-open")
    app.key("escape", rest=0.9)
    app.sees("project-1500. 33 MB")
    app.key("escape", rest=0.9)
    app.click("Everything else, 327 GB")
    app.sees("tmp, 45.0 GB, ~/scratch/experiment-01/tmp")
    app.shot("large-folders")
    app.click("List")
    app.shot("list-of-large-folders")
    app.click("Projects, 17%")
    app.x("wheel", 450, 500, 1200)
    app.rest(0.5)
    app.sees("project-1500, 33 MB")
    app.shot("end-of-the-list")
    app.click("project-1500, 33 MB")
    app.key("escape", rest=0.6)
    app.sees("project-1500, 33 MB")


def hard(app):
    """Opens the biggest and the last unit of four sample disks, in both views."""
    for nth in range(4):
        if nth:
            app.key("f6", rest=1.1)
        name = (re.findall(r"^disk: (.*)", (app.out / "log.txt").read_text(), re.M) or [app.disk])[-1]
        app.shot(name)
        for view in ("", "-list"):
            if view:
                app.click("List", rest=0.4)
                app.shot(name + view)
            sized = [e for e in app.all("button") if re.search(r", [\d.]+ (B|KB|MB|GB|TB)\b", e["label"] or "")]
            sized = [e for e in sized if e["path"][-1].startswith(("row ", *app.SECTIONS)) and e["visible"]]
            order = (lambda e: -e["bounds"]["width"]) if not view else (lambda e: e["bounds"]["y"])
            if view:
                rows = app.find("Contents")["bounds"]
                bottom = rows["y"] + rows["height"]
                sized = [
                    e
                    for e in sized
                    if e["bounds"]["y"] >= rows["y"] and e["bounds"]["y"] + e["bounds"]["height"] <= bottom
                ]
            sized.sort(key=order)
            for which, unit in (("biggest", sized[0]), ("last", sized[-1])):
                app.x("click", *app.middle(unit))
                app.rest(0.8)
                # In an opened unit the name of the computer leads back.
                if not app.wait_for("This laptop", "button"):
                    raise Wrong(f"{unit['label']} didn't open on {name}")
                app.shot(f"{name}{view}-{which}")
                app.key("escape", rest=0.8)
        app.click("Bubbles", rest=0.4)


PARTS = {
    "pointer-light": (pointer, ["big", "--light"]),
    "pointer-dark": (pointer, ["big", "--dark"]),
    "keyboard-light": (keyboard, ["big", "--light"]),
    "keyboard-dark": (keyboard, ["big", "--dark"]),
    "hurry": (hurry, ["big", "--light"]),
    "narrow-light": (narrow, ["big", "--light", "--size", "560x680"]),
    "narrow-dark": (narrow, ["full", "--dark", "--size", "560x680"]),
    "losses": (losses, ["big", "--dark"]),
    "folders": (folders, ["folders", "--light"]),
    "trouble": (trouble, ["trouble", "--light"]),
    "crowd": (crowd, ["crowd", "--light"]),
    # Each goes through four of the 13 disks.
    **{f"hard-light-{disk}": (hard, [disk, "--light"]) for disk in ("big", "no-space", "empty", "over")},
    **{f"hard-dark-wide-{disk}": (hard, [disk, "--dark", "--size", "1300x860"]) for disk in ("big", "no-space", "empty")},
    "still": (pointer, ["big", "--light", "--still"]),
}


def walk(part, out):
    """Runs one part on the display of this process."""
    run, args = PARTS[part]
    app = App(out, *args)
    try:
        run(app)
    except Wrong as error:
        app.shot("wrong") if app.app.poll() is None else None
        print(f"{part}: WRONG after picture {app.shots - 1}. {error}")
        return 1
    finally:
        app.close()
    print(f"{part}: fine, {app.shots} pictures")
    return 0


def main():
    if sys.argv[1:2] == ["--here"]:
        return walk(sys.argv[2], sys.argv[3])
    if len(sys.argv) < 2 or not set(sys.argv[2:]) <= set(PARTS):
        print(__doc__, "\nParts:", *PARTS)
        return 2
    out, parts = Path(sys.argv[1]).resolve(), sys.argv[2:] or list(PARTS)
    if out.is_relative_to(ROOT):
        print("Save the pictures outside the repository.")
        return 2
    subprocess.run(["cargo", "build", "-p", "reclaim-screen", "--examples"], cwd=ROOT, check=True)
    target = os.environ.get("CARGO_TARGET_DIR", ROOT / "target")
    env = {**os.environ, "WALK_BINARIES": str(Path(target) / "debug" / "examples")}

    def on_display(part):
        command = [HERE / "display.sh", sys.executable, __file__, "--here", part, out / part]
        return subprocess.run(command, env=env).returncode

    with ThreadPoolExecutor(max_workers=max(1, (os.cpu_count() or 4) // 2)) as pool:
        results = list(pool.map(on_display, parts))
    print("Everything leads where it should." if not any(results) else "Something is wrong.", "The pictures are in", out)
    return int(any(results))


if __name__ == "__main__":
    sys.exit(main())
