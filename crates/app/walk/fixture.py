"""Made-up home folders for `walk.py`, and how a program runs on them."""

import json
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
BINARIES, RELEASE = TARGET / "debug", TARGET / "release"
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
        self.programs, self.shown, self.bus = self.root / "programs", self.root / "shown", self.root / "bus"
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
        # Git never looks for a repository above the temporary folder.
        clean["GIT_CEILING_DIRECTORIES"] = str(self.root)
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
        # And this is in a folder that nothing claims, which has no row that could say so.
        self.fill(".npm/kept", 4)
        self.fill("notes/list.txt", 1)
        os.link(self.path(".npm/kept"), self.path("notes/kept.js"))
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


def command(fixture, program):
    return [BINARIES / program, fixture.home, "--home", fixture.home, "--data", fixture.data]


def environment(fixture):
    # Mesa, the graphics driver, would keep a folder in the home folder. That isn't something the app writes.
    folders = {"HOME": "nobody", "TMPDIR": "temporary", "MESA_SHADER_CACHE_DIR": "driver"}
    changed = {name: str(fixture.root / folder) for name, folder in folders.items()}
    # The file manager and the settings of this computer have nothing to do with this. The bus is only there if a part
    # has a desktop.
    changed |= {"PATH": f"{fixture.programs}:{os.environ['PATH']}", "DBUS_SESSION_BUS_ADDRESS": f"unix:path={fixture.bus}"}
    # A made-up disk has nobody's login for GitHub.
    is_theirs = lambda name: name in ("XDG_DATA_HOME", "XDG_CONFIG_HOME") or name.startswith(("GH_", "GITHUB_"))
    return {name: value for name, value in os.environ.items() if not is_theirs(name)} | changed
