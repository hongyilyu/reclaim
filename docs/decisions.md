# Decisions

Made in the design discussion of 2026-12-24. **Owner** means the project's owner decided it or agreed to it. **Default** means it was proposed and nobody objected, so it stands until the owner says otherwise.

## Purpose and platform

| # | Decision | By |
|---|---|---|
| 1 | Show disk space as projects, applications and caches, because file systems don't know what a project is. The user reclaims space in the app, without needing an agent, and stays in control. | Owner |
| 2 | macOS and Linux are both supported from the start. | Owner |
| 3 | The interface is GPUI. Laravel Rust is the backend: a SQL database with migrations, so the app doesn't rescan everything each time it opens. | Owner |
| 4 | The app may use the local `gh` command to read pull request status. | Owner |

## What you see

| # | Decision | By |
|---|---|---|
| 5 | The main screen is bubbles. The computer is the big one, kinds and units are inside it, and size shows what takes the space and how much is left. Clicking a bubble opens smaller bubbles, or the detail view of a unit. | Owner |
| 6 | The first implementation uses a simple list view instead. The bubble screen is designed separately, so the list must be replaceable without touching the rest. | Owner |
| 7 | The app stops at units. It never lists source files. Large single files, such as videos, are shown normally. | Owner |
| 8 | A unit's detail view lists its parts. For a Git project these are worktrees, branches and build output. | Owner |
| 9 | Bubbles are sized accurately at the level you are on. What is inside them is only hinted at, because packed circles always look bigger than their contents. | Default |
| 10 | Free space gets its own bubble with its number. Small scattered files share one "everything else" bubble. | Default |
| 34 | The scan covers the whole disk that holds the home folder. Space the app can't read, or that the file system uses itself, is shown as its own row, so the parts still add up. | Default |
| 35 | A large single file is one of 1 GB or more. | Default |

## What belongs to what

| # | Decision | By |
|---|---|---|
| 11 | What something is decides who owns it, not where it is stored. A worktree inside `.t3` belongs to its Git project. T3 Code owns only its program, database and own files, and its detail view doesn't mention the worktrees. | Owner |
| 12 | The first kinds are Git projects, applications and package caches. Everything else is still counted, so the total matches the disk. | Owner |
| 13 | A repository that a program downloaded for its own use, such as an editor plugin, isn't a project. It becomes one when it holds the user's own commits or uncommitted changes. | Owner |
| 14 | Package caches are one kind. npm, Yarn, pnpm and Bun are one unit, Node. Only the list of cache locations names each tool. | Owner |
| 15 | Each language is defined once, with its cache locations and what it can recreate inside a project. Package caches use the first and Git projects use the second. | Default |
| 16 | Files shared through links or copy-on-write clones are counted once, under the cache. The app shows what clearing one side would really free. Sharing is detected from the files, not from which tool made them. | Default |
| 30 | When shared bytes could belong to several units, a package cache comes first, then a Git project, then an application, then build output outside a project. | Default |
| 31 | A repository is a project unless it is inside a hidden folder or a folder tagged as a cache. There it needs a commit by one of the user's own Git identities, or edits to tracked files and a remote on a network. A copy of another repository on this disk isn't a project there. Files a tool left untracked don't count. This is how the app applies 13. | Default |
| 32 | Build output that is in no project belongs to its language's unit, listed as build output outside a project. | Default |
| 33 | A project's Git folder is a part of its own, called history. A branch has no size, because deleting one frees nothing until Git cleans up. | Default |

## Extending it

| # | Decision | By |
|---|---|---|
| 17 | A new kind is written in code and the app is recompiled. There are no user-defined kinds, configuration files or in-app editor for them. | Owner |
| 18 | The interface for kinds must make that easy. Scanning, sizes, display, history and running actions are shared, and none of them know what Git is. | Owner |

This is the shape that was discussed. Milestone 1 settles the details.

```rust
trait Kind {
    /// Find every unit of this kind. A unit can own several folders.
    fn find(&self, disk: &Disk) -> Vec<Unit>;

    /// The parts to list in the detail view, such as worktrees or caches.
    fn parts(&self, unit: &Unit) -> Vec<Part>;

    /// What the user can do with the selected parts.
    fn actions(&self, selected: &[Part]) -> Vec<Action>;
}
```

Git projects and applications are deliberately both in the first version. A project is found by its folder, and an application's data is spread over several places. An interface that fits both is probably right.

## Cleaning up

| # | Decision | By |
|---|---|---|
| 19 | Merged work is suggested. Old unmerged work is listed separately, for the user to decide. Age alone never makes something suggested. | Owner |
| 20 | A merged worktree with uncommitted changes or its own `.env` is your call, not suggested. | Default |
| 36 | Work that never had a commit of its own isn't merged. A new worktree is your call. | Default |
| 37 | Caches and build output are neither suggested nor your call. They are marked as growing back. The space you can reclaim is suggested work, caches and build output together. | Default |
| 21 | The app offers options and the user decides. Each kind offers actions for whatever is selected, one part or many, such as removing worktrees but keeping their branches, or deleting all selected branches. | Owner |
| 22 | Every action is available on every worktree, whichever tool created it. | Owner |
| 23 | Nothing is preselected. Shortcuts such as "select everything merged" are fine. | Default |
| 24 | The user always confirms last, after seeing exactly what will be removed, how much it frees and what can't be undone. | Owner |
| 25 | An action never changes anything itself. It returns steps, and the shared part of the app shows them, waits for confirmation and runs them. No kind can skip the confirmation. | Default |
| 26 | A recovery file is an option on actions that remove worktrees or branches. It is on by default and can be turned off. | Default |
| 27 | Caches count toward the space you can reclaim, with a note that they grow back on the next install. | Owner |

## How it is built

| # | Decision | By |
|---|---|---|
| 28 | One main thread runs the implementation, with a subthread per milestone. All of it follows hongyi-mode, with a review loop of up to 5 rounds. | Owner |
| 29 | The work stays on this machine. No GitHub repository exists, and nothing is pushed until the owner asks. | Default |

## Still open

- How the bubble screen looks and moves. A separate thread is mocking it up with the owner.
- Whether removing an application itself is ever an action, or only clearing its data and caches. Until the owner decides, applications can be viewed and have no actions.
- What counts as an application on Linux, where many programs have no desktop entry. T3 Code has none on the owner's machine. Until the owner decides, milestone 4 also counts programs in the user's own `bin` folder or run as a user service, when they have data folders of their own.
