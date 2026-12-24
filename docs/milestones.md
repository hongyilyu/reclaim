# Milestones

Each milestone ends with something the owner can run. The main thread may split or reorder them when the code shows a reason, and records why here.

| # | Milestone | Needs | Status |
|---|---|---|---|
| 1 | Sizes and ownership | nothing | not started |
| 2 | Git projects | 1 | not started |
| 3 | The app, as a list | 1, 2 | not started |
| 4 | Applications | 1 | not started |
| 5 | Cleaning up | 2, 3 | not started |

Decision numbers refer to [decisions.md](decisions.md), and trap numbers to [known-traps.md](known-traps.md).

## 1. Sizes and ownership

The shared core, and the interface every kind implements. It comes with two real kinds, package caches and a first version of Git projects that only finds them, so the interface is shaped by more than one. A small command-line program prints the result.

- **1a.** `reclaim scan` lists units by size, with everything else and free space. The parts add up to the used space of the disk, and anything it couldn't read is named.
- **1b.** Every byte has one owner. A worktree stored in another program's folder counts under its project (11), and a repository a program downloaded for itself isn't a project (13).
- **1c.** Hard-linked files are counted once, and the space clearing one side would free is correct (14, 16, trap 14).
- **1d.** Node, Rust and Python are each defined once, with caches and build output together (15).
- **1e.** Adding a kind means one new file and one line that registers it. A test kind in the test suite proves it.
- **1f.** The interface has a place for actions that return steps (25), even though none exist yet.
- **1g.** Scanning changes nothing on disk (trap 20), and the traps about sizes have tests.

## 2. Git projects

What a project is made of, and what is finished.

- **2a.** A project lists its worktrees, branches and build output, each with its size and when it was last used.
- **2b.** Merged work is recognized after a normal merge, a squash and a rebase, using Git first and `gh` only when Git can't tell (4, 19).
- **2c.** Everything the app can't prove is your call, with the reason in plain words (19, 20).
- **2d.** Traps 1 to 13 each have a test on a temporary repository. None of them ends as suggested.
- **2e.** Without `gh`, or without a network, the scan still works and says what it couldn't check.

## 3. The app, as a list

The first window. It opens with the last scan at once, and refreshes in the background.

- **3a.** Start by proving that a GPUI window opens on this machine and that Laravel Rust runs beside it, before building screens.
- **3b.** The list shows units by size with free space, and opening one shows its parts, with suggested and your call kept apart (6, 8, 19).
- **3c.** Scans are saved in SQLite through migrations. A failed or empty scan never replaces the last good one (trap 18).
- **3d.** The window stays responsive during a scan and shows its progress.
- **3e.** The list can be replaced by the bubble screen without changes outside the view (6).

## 4. Applications

Installed applications with the data that belongs to them, on macOS and Linux.

- **4a.** Each application shows its program, data and caches, and why each folder was matched to it.
- **4b.** Folders that can't be matched with confidence stay in everything else.
- **4c.** T3 Code's unit has no worktrees in it (11).
- **4d.** The interface from milestone 1 needed no special case for applications. If it did, change the interface.

## 5. Cleaning up

Actions, in the app.

- **5a.** Git projects offer: remove worktrees and keep the branches, remove both, delete branches, and clear build output. Package caches can be cleared (21, 22).
- **5b.** Before anything runs, the user sees each step, the space it frees and what can't be undone, and confirms (24, 25).
- **5c.** Everything is checked again just before it is removed. Anything that changed since the scan is skipped and reported.
- **5d.** The recovery file restores the commits, uncommitted changes and `.env` files of a removed worktree. A test restores one (26).
- **5e.** A step that fails or is interrupted leaves a clear state, and running the action again finishes it.
- **5f.** Tests delete only inside temporary folders. No action is ever run on the owner's real data to test it.

## What can't be proven here

This machine runs Linux without a display. GPUI windows are checked on a virtual one. macOS code can be compiled for in part, but running it needs a real Mac, so each milestone lists what is still unchecked there.
