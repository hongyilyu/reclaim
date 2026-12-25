# Milestones

Each milestone ends with something the owner can run. The main thread may split or reorder them when the code shows a reason, and records why here.

| # | Milestone | Needs | Status |
|---|---|---|---|
| 1 | Sizes and ownership | nothing | done |
| 2 | Git projects | 1 | done |
| 3 | The app, as a list | 1, 2 | done |
| 4 | Applications | 1 | done |
| 5 | Cleaning up | 2, 3 | not started |

The order is 1, then 2 and 4, then 3, then the ring screen, then 5. Milestones 2 and 4 can be built beside each other, because they are separate kinds. The ring screen was built on its own, and it replaces the plain list.

Decision numbers refer to [decisions.md](decisions.md), and trap numbers to [known-traps.md](known-traps.md).

## 1. Sizes and ownership

The shared core, and the interface every kind implements. It comes with two real kinds, package caches and a first version of Git projects that only finds them, so the interface is shaped by more than one. A small command-line program prints the result.

- **1a.** `reclaim scan` lists units, large folders and large files by size, with everything else, free space, and a row for what couldn't be read or is used by the file system (34, 35). Together they are the size of the disk. That row is a remainder, is never negative, and names the unreadable folders. If the others add up to more than the disk has, a row of its own says by how much. Exact totals are checked on fixtures, because a live disk changes during a scan.
- **1b.** Every byte has one owner. A worktree stored in another program's folder counts under its project (11), and a repository a program downloaded for itself isn't a project (13, 31). Inside a unit's folder, such as a project's checkout (40), a package cache (39) or an application's, such a repository counts for that unit. Where no unit claims it, it counts as a large folder, or as everything else when it is small (31), and so does build output outside a project (32). What no unit claims never counts under a language.
- **1c.** Files shared through hard links or clones are counted once (16, 30, trap 14). The space a selection frees is worked out for the whole selection. It is never promised when a file the scan couldn't check may hold the same bytes (trap 23). Such a file counts in full where it is, and the scan says how many there are and how much may be counted twice (16).
- **1d.** Node, Rust and Python are each defined once, with caches and build output together (15).
- **1e.** Adding a kind means one new file and one line that registers it. A test kind in the test suite proves it. It is shaped like an application, with folders in three places, another kind's folder inside one of them, and a part without a folder.
- **1f.** The interface has a place for actions that return steps (25), even though none exist yet.
- **1g.** Scanning changes nothing on disk (trap 20), and the traps about sizes have tests.
- **1h.** A large folder has a name the user recognizes (45). The home folder and those around it are never a row, and neither is a folder that holds projects and a large folder beside them. Tests cover a single large subfolder, two large subfolders, a tagged folder, a worktree inside, a large file inside, and bytes shared with a project.

Unchecked, because it needs a Mac or a disk this machine doesn't have:

- Everything on macOS. The code and its tests are only type-checked for it: clones, the system and data volume as one disk, and leaving iCloud folders alone. Git opens files itself, so a repository in iCloud is a case of its own.
- On macOS only full clones can be matched. A clone that was partly rewritten is counted in full, and what it frees is "up to". The row for the remainder includes the other volumes of the disk.
- Subvolumes on btrfs. A scan covers the subvolume with the home folder, and the others are in the remainder.
- An ext4 volume whose files share blocks. It can only be read, so no home folder is on one, and Linux doesn't say what is shared.

## 2. Git projects

What a project is made of, and what is finished.

- **2a.** A project lists its history, worktrees, branches and build output, and when each was last used. All but branches have a size (33). A worktree whose repository is gone is listed on its own, as your call.
- **2b.** Merged work is recognized after a normal merge, a squash and a rebase, using Git first and `gh` only when Git can't tell (4, 19).
- **2c.** Everything the app can't prove is your call, with the reason in plain words (19, 20).
- **2d.** Traps 1 to 13 and 24 to 26 each have a test on a temporary repository. None of them ends as suggested.
- **2e.** Without `gh`, or without a network, the scan still works and says what it couldn't check.

Unchecked, because it needs a Mac or something this machine doesn't have:

- Everything on macOS. The code is only type-checked for it. Reading a worktree in iCloud can download files.
- Repositories that keep their refs in Git's newer `reftable` format. There the app finds no logs, so everything is your call.
- A Git older than 2.50.

## 3. The app, as a list

The first window. It opens with the last scan at once, and refreshes in the background.

- **3a.** A GPUI window opens on this machine with Laravel Rust running beside it. The plan check of 2026-12-24 proved this on a virtual display, so start from its findings. Without a display the app says so, because GPUI reports success and shows nothing.
- **3b.** The list shows units by size with free space, and opening one shows its parts, with suggested, your call and what grows back kept apart (6, 8, 19, 37).
- **3c.** Scans are saved in SQLite through migrations. A failed or empty scan never replaces the last good one (trap 18).
- **3d.** The window stays responsive during a scan and shows its progress. The main thread never pauses for more than 100 ms while a large fixture is scanned. With the ring in place of the list, this isn't always so on a computer without a graphics card, and [ui.md](ui.md) says under "Known limits" how long it was.
- **3e.** The list can be replaced by the bubble screen without changes outside the view (6). A second, trivial view compiled in its place proves it.

`crates/app/walk/walk.py` goes through all of this in a real window, with real mouse and keyboard events. It also measures 3d, by asking the main thread for a sign of life every 5 milliseconds while it scrolls and opens units during scans.

Unchecked, because it needs a Mac or a real display:

- Everything on macOS. GPUI and a cryptography library only build there with Apple's tools, so the app isn't even type-checked for it. Look at whether closing the window saves the last scan, and where the data goes.
- A real graphics card. Everything here ran with a software driver, on X11 and once on Wayland.
- Emoji, because no font here has them. Other scripts look right.
- A real screen reader. The names, the places and what has the keyboard are tested in what GPUI tells it. GPUI has no way to announce a change, so nobody hears that a scan ended or failed.

## 4. Applications

Installed applications with the data that belongs to them, on macOS and Linux.

- **4a.** Each application shows its program, data and caches, and why each folder was matched to it.
- **4b.** The accepted evidence for matching a folder is a short list with a test for each entry. Any other folder stays in everything else.
- **4c.** T3 Code's unit has no worktrees in it (11).
- **4d.** The interface from milestone 1 needed no special case for applications. If it did, change the interface.

Unchecked, because it needs a Mac or programs this machine doesn't have:

- Everything about real applications on macOS. The same code is tested on made-up bundles with text and binary property lists, and it runs on Linux too.
- iPad applications on a Mac. Their bundles have no `Contents/Info.plist`, so they show only the program.
- Whether macOS asks the user before the app may look into the containers of other applications.
- T3 Code's desktop application. Its names and folders are from its source code, and only its command runs here.
- Steam. Its folders are from memory, because it isn't installed here.
- Applications on Linux whose folders have the name of the desktop entry and not of the program (72). None is installed here, so only made-up ones are tested.

## 5. Cleaning up

Actions, in the app.

- **5a.** Git projects offer: remove worktrees and keep the branches, remove both, delete branches, forget a worktree whose folder is gone, and clear build output. Package caches can be cleared (21, 22). Applications have no actions yet.
- **5b.** Before anything runs, the user sees each step, the space it frees and what can't be undone, and confirms (24, 25). Sharing is worked out again for this, not taken from the last scan (trap 23). Ignored files the recovery file won't hold are listed.
- **5c.** Everything is checked again just before it is removed. Anything that changed since the scan is skipped and reported.
- **5d.** The recovery file restores the commits, uncommitted changes and `.env` files of a removed worktree. A test restores one (26).
- **5e.** A step that fails or is interrupted leaves a clear state, and running the action again finishes it.
- **5f.** Tests delete only inside temporary folders. No action is ever run on the owner's real data to test it.

## What can't be proven here

This machine runs Linux without a display. GPUI windows are checked on a virtual one. The core and the kinds can be type-checked for macOS. The app can't, because GPUI and a cryptography library it needs only build there with Apple's tools. Running anything needs a real Mac, so each milestone lists what is still unchecked there.
