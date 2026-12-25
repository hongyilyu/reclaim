# reclaim

The words for what is on a disk, who it belongs to, and what a person can do about it.

## What is on the disk

**Unit**:
The smallest thing a user should have to care about, such as one Git project, one application or one language's package caches. A unit can own several folders in different places.
_Avoid_: item, node, entry

**Kind**:
A type of unit, written in code. It knows how to find its units, what their parts are and which actions they offer. Git project, application and package cache are kinds.
_Avoid_: plugin, category, provider

**Part**:
Something inside a unit that is listed in its detail view, such as a worktree, a branch, build output or an application's data.
_Avoid_: child, component

**Application**:
An installed program with what it keeps on the disk: its program, data and caches. A small command-line tool that keeps nothing isn't one.
_Avoid_: app (that is reclaim itself), software, package

**Evidence**:
What shows that a folder belongs to an application, such as a name that is exactly the same. The accepted evidence is a short list, and a part says which one it has.
_Avoid_: guess, heuristic

**Launcher**:
A file that says how to start a program: a desktop entry, a service, a drop-in that changes one, or a D-Bus service.
_Avoid_: shortcut, starter

**Large folder**:
A folder with a lot of space that no unit owns, such as a scratch folder or what a build left behind. It has a name the user recognizes, and counts everything in it that no unit owns. When a unit's part is inside, large single files in it are shown on their own.
_Avoid_: junk, leftovers

**Everything else**:
The space no unit claims, without the large folders and large single files, which have rows of their own.
_Avoid_: other, misc, unknown

**Language**:
One programming ecosystem, defined once: where its tools keep their caches, and which folders inside a project it can recreate. Node covers npm, Yarn, pnpm and Bun.
_Avoid_: toolchain, package manager

**Build output**:
A folder inside a project that its language can recreate, such as `node_modules` or `target`. Outside a project nothing owns it, and it can be a large folder.
_Avoid_: artifact, junk

**Own**:
A unit owns the bytes that are counted in its size. Every byte has exactly one owner, chosen by what the data is and not by where it is stored.

**Claim**:
What a part says about the folders that belong to it. The deepest claim around a file decides who gets it.

**Hold**:
A part holds every byte its files use, including bytes it shares with other parts. Bytes are freed when everything that holds them is cleared.

**View**:
Everything in the window, which is the ring screen now. It shows a scan and says what the user wants. The app around it scans, saves and does what was asked. The ring screen itself has two ways to show a disk, bubbles and a list, and those are its views. So the code has a trait `View` in `crates/app` and an enum `View` in `crates/screen`.
_Avoid_: screen (that is the one with the ring), page

## Cleaning up

**Finished**:
Said of the work on a branch or in a worktree, when the app has proof that all of it reached the default branch.
_Avoid_: done, safe, stale

**Default branch**:
The branch that finished work goes to, usually `main` on the project's remote.
_Avoid_: trunk, master branch

**Suggested**:
Work the app has proof is finished, such as a merged branch. It is offered, never selected for you.
_Avoid_: safe

**Your call**:
Anything the app can't prove is finished, such as old unmerged work. It is listed with what is known about it, and left to the user.
_Avoid_: unsafe, risky

**Action**:
Something a user can do with the parts they selected, such as "remove the worktree and keep the branch". Not every action deletes.
_Avoid_: cleanup, operation

**Step**:
One exact change an action would make, such as removing one folder. Steps are shown before anything runs.

**Recovery file**:
A small archive written before worktrees or branches are removed. It holds their commits, uncommitted changes and `.env` files, so the removal can be undone.
_Avoid_: backup, trash
