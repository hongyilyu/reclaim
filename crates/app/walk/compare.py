"""Compares everything on the screen with what `reclaim scan --json` says. This works out the names and numbers again
by itself, so that a mistake in one of them can be seen."""

import datetime
import re
from pathlib import Path

from fixture import Wrong

# What each kind calls the parts that grow back.
GROWS_BACK = {"Git projects": "Build output", "Applications": "Caches", "Package caches": "Can be cleared"}
UNITS = {"Git projects": "project", "Applications": "application", "Package caches": "language"}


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


def finding(part):
    """The kind of finding, and the reasons."""
    if isinstance(part["finding"], dict):
        (kind, reasons), = part["finding"].items()
        return kind, list(reasons)
    return part["finding"], []


class Expected:
    """What the screen has to say about a scan."""

    def __init__(self, scan, home):
        self.scan, self.home, self.units = scan, str(home), scan["units"]
        self.loose = [("folder", folder) for folder in scan["large_folders"]] + [("file", file) for file in scan["large_files"]]
        self.rest = scan["everything_else"] + sum(entry["size"] for _, entry in self.loose)
        self.all = self.rest + sum(unit["size"] for unit in self.units)
        self.whole = scan["disk"]["size"] if scan["is_whole_disk"] else self.all

    def short(self, path):
        return path.replace(self.home, "~", 1)

    def has_everything(self):
        """Whether the made-up disk is worth looking at."""
        findings = {finding(part)[0] for unit in self.units for part in unit["parts"]}
        inside = any(folder["units_inside"] for folder in self.scan["large_folders"])
        return {"suggested", "your_call", "grows_back"} <= findings and inside and self.scan["large_files"] and "Applications" in self.kinds()

    def kinds(self):
        return {unit["kind"] for unit in self.units}

    def shares(self):
        """The name of each kind with its share."""
        sizes = {kind: sum(unit["size"] for unit in self.units if unit["kind"] == kind) for kind in self.kinds()}
        return [f"{name}, {share(bytes, self.whole)}" for name, bytes in (sizes | {"Everything else": self.rest}).items()]

    def rows(self):
        """Every row of the first list, the biggest first."""
        rows = [(unit["size"], unit["name"], [*self.suggested(unit), self.what(unit)]) for unit in self.units]
        for what, entry in self.loose:
            rows.append((entry["size"], Path(entry["path"]).name, [f"large {what} at {self.short(entry['path'])}"]))
        if self.scan["everything_else"]:
            rows.append((self.scan["everything_else"], "Small files", ["Everything else"]))
        if self.scan["is_whole_disk"] and self.scan["remainder"]:
            rows.append((self.scan["remainder"], "Couldn't be read", []))
        rows.sort(key=lambda row: (-row[0], row[1]))
        return [", ".join([name, size(bytes), *about, share(bytes, self.whole)]) for bytes, name, about in rows]

    def suggested(self, unit):
        bytes = sum(part["size"] for part in unit["parts"] if finding(part)[0] == "suggested")
        return [f"{size(bytes)} suggested"] if bytes else []

    def what(self, unit):
        return f"{UNITS[unit['kind']]} at {self.short(unit['place'])}" if unit["place"] else unit["kind"]

    def parts(self, unit):
        """The rows of an opened unit: its groups with how many parts they have, and its parts."""
        groups = {"suggested": ("Suggested", []), "your_call": ("Your call", []), "grows_back": (GROWS_BACK[unit["kind"]], []), None: ("The rest stays", [])}
        for part in unit["parts"]:
            groups[finding(part)[0]][1].append(part)
        rows, counts = [], []
        for kind, (name, parts) in groups.items():
            if parts and (kind or rows or unit["kind"] == "Git projects"):
                bytes = [part["size"] for part in parts if part["paths"]]
                numbers = [size(sum(bytes)), share(sum(bytes), unit["size"])] if bytes else []
                rows.append(", ".join([name, *numbers]))
            if parts and kind:
                counts.append(len(parts))
            rows += [self.part(part, unit) for part in parts]
        return rows, counts

    def part(self, part, unit):
        known = finding(part)[1]
        if part["last_used"] is not None:
            day = datetime.datetime.fromtimestamp(part["last_used"])
            known.append(f"Last used on {day.day} {day:%B %Y}")
        if (kept := part["size"] - part["frees"]["at_most"]) > 0:
            known.append(f"{size(kept)} of it is also used elsewhere")
        paths = [self.short(path) for path in part["paths"]]
        paths = paths[:3] + [f"{len(paths) - 3} more"] if len(paths) > 4 else paths
        known += [" and ".join(filter(None, [", ".join(paths[:-1]), paths[-1]]))] if paths else []
        title = f"{part['name']}, {part['evidence']}" if part["evidence"] else part["name"]
        numbers = [size(part["size"]), share(part["size"], unit["size"])] if part["paths"] else []
        return ", ".join(filter(None, [title, *numbers, ". ".join(known)]))


def compare(walk, app, scan):
    """Goes through the whole list, opens everything in it, and compares each name and number with the scan."""
    expected, checked = Expected(scan, app.fixture.home), 0
    if not expected.has_everything():
        raise Wrong("the made-up disk doesn't have one of everything")

    def same(what, seen, right):
        nonlocal checked
        if seen != right:
            missing = [f"- {row}" for row in right if row not in seen]
            different = missing + [f"+ {row}" for row in seen if row not in right]
            raise Wrong(f"{what} isn't what the scan says:\n  " + "\n  ".join(different or ["another order"]))
        checked += len(right)

    app.list()
    app.shot("list")
    if scan["is_whole_disk"]:
        used = scan["disk"]["size"] - scan["disk"]["free"]
        app.sees(f"{size(scan['disk']['free'])} free of {size(scan['disk']['size'])}")
        app.sees(f"{size(used)} used, {share(used, expected.whole)} of the disk")
    else:
        # Others can write to this disk between both scans, so the free space isn't compared.
        app.sees(f"{size(expected.all)} in this folder")
    app.sees(*expected.shares())
    seen, right = app.every_row(), expected.rows()
    # Those with the same size are next to each other, in any order.
    same("the list", sorted(seen), sorted(right))
    same("the order", [label.split(", ")[1] for label in seen], [label.split(", ")[1] for label in right])

    def opened(name):
        app.first_row()
        app.click(f"{name}, ")

    def back():
        app.keys("escape")
        app.sees("Everything else, ")

    for unit in expected.units:
        opened(unit["name"])
        app.sees(f"{size(unit['size'])}, {share(unit['size'], expected.whole)} of the ")
        rows, counts = expected.parts(unit)
        seen = app.every_row()
        # The line below the name of a group says how many parts it has. Headings above some of them have no number.
        about = [re.match(r"((?:\d+ [^.\d]+)+)\. [A-Z]", label) for label in seen]
        same(f"how many parts {unit['name']} has", [sum(map(int, re.findall(r"\d+", line[1]))) for line in about if line], counts)
        texts = ("Suggested", "Nothing is suggested here.", "Worktrees", "Branches")
        seen = [label for label, line in zip(seen, about) if not line and label not in texts]
        same(unit["name"], sorted(seen), sorted(rows))
        if unit["name"] in ("lantern", "harbor", "sketch", "Node"):
            app.shot(f"open-{unit['name']}")
        back()
    for folder in scan["large_folders"]:
        opened(Path(folder["path"]).name)
        inside = [next(unit["name"] for unit in expected.units if unit["key"] == key) for key in folder["units_inside"]]
        app.sees("Show in folder", *(f"{name} is inside, and not counted here." for name in inside))
        app.shot("open-large-folder")
        checked += 1
        back()

    unreadable, unasked = scan["unreadable"], scan["unasked"]["files"]
    if unreadable or unasked:
        app.click("There ")
        app.sees(*(f"{expected.short(folder['path'])}. {folder['reason'].capitalize()}" for folder in unreadable))
        app.sees(f"{unasked:,} file" if unasked else "About this scan")
        app.shot("about-the-scan")
        back()
    walk.note(f"{checked} rows have the same names and numbers as `reclaim scan --json`")
