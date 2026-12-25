"""How long the window ever stands still, and the disk of this computer, for `walk.py`."""

import json
import os
import sqlite3
import time
from pathlib import Path
from typing import NamedTuple

from fixture import RELEASE, Wrong, command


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


def pauses(walk):
    """How long the main thread ever needs to react while a large fixture is scanned. 3d says that it should be 100 ms at most,
    and docs/ui.md what it really is. Each scan finds other sizes."""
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
