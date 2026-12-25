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
| 5 | The main screen is a ring with bubbles in it. The ring shows each share of the disk, and the size of a bubble shows what takes the space. Clicking a bubble opens it. [ui.md](ui.md) has every choice about this screen. | Owner |
| 6 | The app started with a simple list. The ring screen has taken its place. For that, the app learned to remember something for its view, to show a file in the file manager, and to say whether it has looked for the last scan. It is a crate of its own, `crates/screen`, that takes plain data and reports what the user wants. | Owner |
| 7 | The app stops at units and large folders. It never lists source files. Large single files, such as videos, are shown normally. | Owner |
| 8 | A unit's detail view lists its parts. For a Git project these are worktrees, branches and build output. | Owner |
| 9 | Bubbles are sized accurately at the level you are on. What is inside them is only hinted at, because packed circles always look bigger than their contents. | Default |
| 10 | Free space is the empty part of the ring, with its number written there. It has no bubble. Small scattered files share one bubble. | Owner |
| 34 | The scan covers the whole disk that holds the home folder. Space the app can't read, or that the file system uses itself, is shown as its own row, so the parts still add up. | Default |
| 35 | A large single file is one of 1 GB or more. A large folder has 1 GB or more that nothing else owns, without counting large files. A large file in it counts for the folder and has no row of its own. If the folder also holds a unit's part, it can't be removed as a whole (48), so there the large files keep their rows. | Default |

## What belongs to what

| # | Decision | By |
|---|---|---|
| 11 | What something is decides who owns it, not where it is stored. A worktree inside `.t3` belongs to its Git project. T3 Code owns only its program, database and own files, and its detail view doesn't mention the worktrees. | Owner |
| 12 | The first kinds are Git projects, applications and package caches. Everything else is still counted, so the total matches the disk. | Owner |
| 13 | A repository that a program downloaded for its own use, such as an editor plugin, isn't a project. It becomes one when it holds the user's own commits or uncommitted changes. | Owner |
| 14 | Package caches are one kind. npm, Yarn, pnpm and Bun are one unit, Node. Only the list of cache locations names each tool. | Owner |
| 15 | Each language is defined once, with its cache locations and what it can recreate inside a project. Package caches use the first and Git projects use the second. | Default |
| 16 | Files shared through links or copy-on-write clones are counted once, under the cache. The app shows what clearing one side would really free. Sharing is detected from the files, not from which tool made them. A file the scan can't check, mostly because it can't open it, counts in full where it is, because nothing can tell whether it is a clone. The scan says how many such files there are and how much they take. At most that much is counted twice, and the space that couldn't be read may be larger than shown by up to as much. On macOS the same can happen to a clone that was partly rewritten, and the scan can't count those. | Default |
| 30 | When shared bytes could belong to several, a package cache comes first, then a Git project, then an application, then a large folder. | Default |
| 31 | A repository is a project unless it is inside a hidden folder or a folder tagged as a cache. There it needs a commit by one of the user's own Git identities, or edits to tracked files and a remote on a network. A copy of another repository on this disk isn't a project there. Files a tool left untracked don't count. This is how the app applies 13. What it leaves out is no project, and still shows up as a large folder when it takes a lot of space. | Owner |
| 32 | Build output that is in no project belongs to nobody. It shows up as a large folder, under the name of the folder the user knows it by. | Owner |
| 33 | A project's Git folder is a part of its own, called history. A branch has no size, because deleting one frees nothing until Git cleans up. | Default |
| 38 | Bytes in a clone are always freed "up to" and never promised. The system says that a clone has other copies, but not how many, and a scan can't open every file on a disk. | Default |
| 39 | A repository inside a package cache belongs to the cache, even with the user's commits in it. Cargo keeps such copies. | Default |
| 40 | A project inside another project's checkout is a project of its own. Any other repository inside a checkout counts for that checkout, with its history, and has no row of its own. This is an exception to 31, which would show it as a large folder. The same goes for a copy of a worktree, and for a worktree whose repository is gone. Build output inside any of these isn't listed as growing back. Nothing with a `.git` entry is part of build output, because clearing that would take it along. Inside a checkout's build output, a project keeps its own parts, and any other repository, worktree or submodule counts for the checkout itself, unless something else claims it there, such as a package cache. | Default |
| 41 | If the home folder is itself a Git checkout, that project owns only its history. | Default |
| 42 | Build output needs proof besides its name: Cargo's own cache tag, a `package.json` next to `node_modules`, `.next` or `.turbo`, or a file next to a Python environment that lists what to install. | Default |
| 43 | Package caches are looked for where the tools put them by default, and so are the user's Git settings. A cache that a setting moved isn't recognized. | Default |
| 44 | On Linux, an application is a program with a desktop entry, or one in the user's own `bin` folder or run as a user service, when it has data folders of its own. | Default |
| 45 | A large folder is shown under a name the user recognizes. The scan starts at the scanned folder, and opens a folder if that shows a large folder inside and one of these is true: it holds a unit's part, or two of its subfolders have 1 GB or more. It also opens the home folder, the folders around that, and a folder that is only large because of large files. Any other folder is the row. A folder is never opened when only a tool knows the names inside, unless it holds a unit's part. Those are folders that a build tool made, Python environments, and repositories that are no project. | Default |
| 50 | In a hidden folder or one tagged as a cache, a repository is a copy of another one (31) if Git cloned it from a path on this disk and none of its remotes is on a network. Git's log starts with where a repository was cloned from, or with its first commit. Without that, its `origin` counts, because Git gives this name to what it cloned. A path that leads nowhere counts as one on this disk. So a clone from another drive has no row while the drive isn't connected. A copy has no row as a project, even with a commit that only it has. Where no unit claims it, its space counts for a large folder or for everything else, and before a large folder is removed, the confirmation names such repositories too (48). | Default |
| 51 | In 31, a tracked file counts as edited if Git was told to ignore changes to it, with `assume-unchanged` or `skip-worktree`. Git says nothing about such a file, so the mark is the only sign of an edit. So a repository without any edit can become a project, but one with an edit is never left out because of a mark. In a sparse checkout, a file with `skip-worktree` that is missing doesn't count, because Git marks everything it leaves out like this. Outside of one it counts. | Default |
| 52 | A submodule is part of the checkout around it, and no project of its own, also with the user's commits. A checkout is a submodule if the one around it lists it in `.gitmodules` and in its index, or if Git keeps its history inside another repository's Git folder. If the index can't be asked, `.gitmodules` is enough. That history belongs to the project whose folder it is in. If a submodule has other worktrees, those are a project of their own, wherever they are. If the checkout that was added is itself a linked worktree of a repository, only that worktree belongs to the checkout around it, and the repository stays what it is. | Default |

## Applications

What an application is on Linux is decided in 44. On macOS it is a bundle in one of the Applications folders: the system's, the user's, or the one in `/System`, and the folders directly in them. A bundle behind a link, or in a checkout, is listed without a size of its own, like such a program on Linux (76).

| # | Decision | By |
|---|---|---|
| 70 | A folder belongs to an application only by the evidence in this section. A wrong match is worse than a missing one, because the user decides from it. So a name has to be exactly the same, also in upper and lower case, and each part says which evidence it has. Everything else stays where it was. | Default |
| 71 | On Linux, the evidence is a name. A folder with the name of the program, or one of the names in its desktop entry, belongs to it in the XDG data, config, state and cache folders. So does a hidden folder with that name directly in the home folder. Everything in there counts for it, also what it installed or runs there itself, as Steam does with games, Wine with programs and a version manager with tools. The cost is that such a game isn't a large folder, so the app can't remove it as long as applications have no actions (46). A folder that several programs write to themselves belongs to none, as the ones for fonts, services and settings that every desktop has. The code lists their names by source, and one that is missing there can still go to a program with its name. | Default |
| 72 | A desktop entry or a user service counts only if it is about the program it starts. Then it is called like the program, or like the file that its command links to. The last part of its name is enough, as in `org.example.Editor.desktop` for `editor`, but only if the command has nothing else than what the user opens and options without a value, and sets nothing before it. Anything more could be a script, as in `backup.bash.desktop`, so some real applications are missed. T3 Code's and Steam's count too (78). Any other says nothing about either, because it can start a web app through a browser, a game through a launcher, or a script through Python. Only `env` is looked through, because it starts the program as without it. The names in an entry are that of its file and its `StartupWMClass`. Its `Name` is only what the user sees, and many applications can have the same one, such as "Code". Of several entries with one id, the user's counts. An entry that starts its program by the name alone says nothing if there are several with it, and neither does a service that starts several programs. | Default |
| 73 | Only services in the user's own folders count (44). Those of the system are parts of it. | Default |
| 74 | On macOS, the evidence is the bundle identifier, in `Application Support`, `Containers`, `Preferences` and `Caches` of the user's library. Folders with only the application's name aren't matched, and an identifier without a dot is only a name. | Default |
| 75 | A program owns the folder it is installed in if that has the program's name, or one from its desktop entry, and is directly in `/opt`, `/usr/lib`, `/usr/lib64`, `/usr/share`, `/usr/local/lib` or `/usr/local/share`, or where npm has its global packages. Here the entry's `Name` counts too, because the program has to be in the folder. Anywhere else someone can have made such a folder, and keep anything in it. | Default |
| 76 | Every program is listed. Its file is claimed only in the user's own `bin` folder, if no link leads there, or in the system's. Any other program is listed with its place and without a size of its own, because it is in a folder that something else owns, on another disk, or in a folder that the application owns anyway. A claim in there would open that folder (45) and show names that only the tool knows that made it. | Default |
| 77 | What is in a checkout belongs to the project, also an application's settings. What is in a package cache belongs to the cache. If a folder with the application's name is the user's own project, the project has it, and the application can be left with only its program. A link isn't followed to find a folder, also not from a folder around it such as `~/.config`, because it can lead to the user's own files. So someone who moved their caches behind a link sees them as a large folder. What several applications could claim counts for none of them, and a name counts only under the conditions below. Nothing shows whose folder it is that a removed program left behind. | Default |
| 78 | The names of two applications don't lead to their folders, so a table in the code has those. T3 Code keeps the user's work in its own folder. It owns only the folders there that its source code names as its own: its program, tools, database, connections and caches. Worktrees belong to their projects (11), and scratch folders are large folders. Its command and its desktop application are one application. Steam keeps its games in a folder that isn't written like its program. Any program with the name of one of them is taken for it. No name leads another application to a folder in the table, or to one around it. | Default |
| 79 | Flatpak and Snap applications and AppImages aren't recognized. The first two start through a shared program. Flatpak's keep their data in places of their own, and so do Snap's unless they are classic ones. The file of an AppImage has its version in the name. None of them could be tried on a real system. | Default |

**A name is evidence and no proof (77).** It counts for a program only if both of these are true:

- **No other program in a `bin` folder has it.** These are the `bin` folders of the user, the system and other package managers. A program there has the name of its file, and of a link to it. Two files with one name are one program only if they are in one installed folder that has the name too.
- **Each launcher that has the name in it means this program.** A launcher is what starts programs: a desktop entry, a service, a drop-in or a D-Bus service. A drop-in counts only if it has a command. One that only changes settings isn't read. The scan reads all of its commands as text, also those of a menu and those that run before or after. It also reads its title or description, the names of its file, its window, its log and on D-Bus, and the folders, files and settings that it gives the program.

In a launcher, a part of a name is enough for this doubt, in upper or lower case. `notes.AppImage`, `transmission-gtk` and `org.example.Notes` have `notes` and `transmission` in them, and nothing shows which name a program uses for its folders. `notes2` is another name.

Each command is judged for itself, because one launcher can start several programs. A command means this program if it starts it, or if it has the name only in an absolute path to it. That path has to be a word of its own, or stand between `:`, `=`, `,` and what ends a command in a shell. So `/bin/editor"$@"` and `-e/bin/editor` don't count, which costs the match. A `TryExec` that leads to this program counts like a command that starts it. In a launcher that starts this program, a path in one of the folders in question is fine too, as in what a service does before and after. Anything else makes the name doubtful: the name alone, a path that starts in a folder only the command knows, or one that leads to nothing.

The scan splits a command into words as the desktop, D-Bus, systemd and a shell do, with their quotes and signs, and looks where each absolute path leads. It doesn't try to follow more than that. There are more ways to start a program than it could ever know, and what it can't follow is no sign that there is no other program.

This costs matches. An application is left without the folders of a name if

- there is a second program with it. Often that is only a newer version, and nothing shows the difference.
- another launcher has the name in it, as `terminal -e monitor` has `monitor`, or a web address after a `&`. A beta version is one too, or a second program of the same application that is titled "Editor (Client)", or a backup of its folder. So this reaches applications that many people have: Nautilus comes with a second entry for `nautilus-autorun-software`, and GNOME Terminal with a service for `gnome-terminal-server`.
- its own launcher has the name in a command that starts something else, as in `pkill editor` or `editor-ctl stop`. A drop-in, or a D-Bus service that only names another service, doesn't count as its own unless it starts the program. Of systemd's `%` signs, only `%h` is read, so `mkdir -p %S/editor` is one too.
- it starts through a path that isn't absolute, or that has a space in it if another program gets that path.
- the name has a letter outside of ASCII, because upper and lower case aren't compared there.

A wrong match stays possible for a second program that isn't named in what the scan reads:

- one that is started by hand, by `cron`, by an alias or by the settings of a window manager.
- one that only a script starts, also if a launcher starts that script.
- one whose folder has a name that its launcher doesn't, as `~/.vscode` of Visual Studio Code, or has only in a line that the scan doesn't read, such as one about the files that a service waits for.
- one whose name or path a command puts together, or gets from another file. That can be with variables, a wildcard, `~name` for the home folder of a user, the number of a character, other `%` signs of systemd than `%h`, or the signs of another language, as `\'` in Python. `$HOME`, `~`, and `\x20` in a service are read.
- one whose launcher can't be read, or is in a folder that isn't in the lists in the code or is behind a link in one of them. The same goes for a `bin` folder, such as one in the user's own `PATH`.
- one behind a link with another name, if a command doesn't have the whole path of the link.
- one whose name is only in the middle of a chain of links.
- one that only a drop-in without a command names.
- one whose entry has a `TryExec` that leads to the first program, because then its title and its window aren't looked at.
- one behind a link with another name, if a command has its path as `file://$HOME/...` or `file://%h/...`.
- one in a folder whose name isn't UTF-8.

**Owner:** a wrong match that needs a rare setup can be a limit that is written down here, and doesn't block. That includes a second program with the same name that is started only by hand or only by a script. This holds as long as applications have no actions (46).

## Extending it

| # | Decision | By |
|---|---|---|
| 17 | A new kind is written in code and the app is recompiled. There are no user-defined kinds, configuration files or in-app editor for them. | Owner |
| 18 | The interface for kinds must make that easy. Scanning, sizes, display, history and running actions are shared, and none of them know what Git is. | Owner |
| 80 | A kind says what one of its units and several are called, what suggested and your call mean for it, and what its parts that grow back are called and when they do. A part says what it is, and has a place of its own for the evidence that it belongs to the unit (70). A kind whose units have no actions says so, and then the list and the table don't say what clearing them would free (46). | Default |

### The interface

Milestone 1 settled it. `crates/core` walks the disk and owns ownership, sizes and freed space. `crates/kinds` has one file per kind. The core doesn't depend on it, so it can't know what Git is.

```rust
trait Kind: Sync {
    fn name(&self) -> &'static str;

    /// How to talk about its units, such as "project" and "projects".
    fn words(&self) -> Words;

    /// Names of files and folders to look for on the whole disk, such as `.git`.
    fn looks_for(&self) -> Vec<&'static str>;

    /// Every unit of this kind, with its parts.
    fn find(&self, disk: &Disk) -> Vec<Unit>;

    /// Whether the user can clear anything of this kind.
    fn can_be_cleared(&self) -> bool;

    /// What the user can do with the selected parts. Doesn't look at the disk.
    fn actions(&self, selected: &[Part]) -> Vec<Action>;

    /// The exact changes, worked out from the disk as it is now.
    fn steps(&self, action: &Action, selected: &[Part]) -> Vec<Step>;
}
```

`looks_for`, `actions` and `steps` return nothing unless a kind says otherwise, and `can_be_cleared` is true. To add a kind, write its file, declare it in `crates/kinds/src/lib.rs`, and add one line to `ALL` there.

1. **A kind claims folders and never reports a size.** A `Part` lists the folders it claims. It can also claim a single file, such as a program, or nothing, as a branch does.
2. **The deepest claim around a file wins.** This is how a worktree inside another program's folder counts under its project.
3. **When two parts claim the same folder, the first by `Rank` gets it** and the other is left out. `Rank` is the order in decision 30. A kind that fits none of its values adds one.
4. **A kind can set a folder apart.** What is around it no longer owns it. It can also keep a folder whole, which says that only a tool knows the names inside (45).
5. **What no part claims becomes large folders, large files and everything else.** The core finds these after the walk, by the rules in 35 and 45. A large folder owns everything in it that no part does, except large files when a part is inside (35).
6. **Everything that can own bytes is a holder with a number**: parts, then large folders, then large files. Sizes come from one table, which says which holders have which bytes together. The first of them by `Rank` and then by number owns those bytes. A saved scan has this table too (82), because freed space can't be worked out from sizes.
7. **Clearing a selection frees the bytes that only the selection holds.** It is always asked for the whole selection, and it has two numbers, what is certain and what is possible (38). A scan also keeps how many files it couldn't ask what they share, and how much they take (16).
8. **Keys stay the same between scans.** A unit's key is unique in its kind, a part's key in its unit, and a large folder's key among large folders. A Git project's key is its Git folder, because that is the same for every checkout.
9. **A kind changes nothing.** `find` and `steps` read the disk. What a kind has to write for itself goes into the temporary folder that the scan gives it, and that goes when the kind is done. Only the kind writes there, and never a program that it starts, because one that still writes could keep the folder. A step is data for the shared runner, which milestone 5 builds. Actions and steps name no kind, so the core can offer an action for large folders.

10. **A kind brings its own words** (80), and a part says what it is, such as "worktree". Whatever shows a scan finds them in it and doesn't have to know any kind.

A scan walks the disk twice. The first walk finds the names that kinds look for, and the second measures what they claimed.

## Cleaning up

| # | Decision | By |
|---|---|---|
| 19 | Merged work is suggested. Old unmerged work is listed separately, for the user to decide. Age alone never makes something suggested. | Owner |
| 20 | A merged worktree with uncommitted changes or its own `.env` is your call, not suggested. | Default |
| 36 | Work that never had a commit of its own isn't merged. A new worktree is your call. | Default |
| 37 | Caches and build output are neither suggested nor your call. They are marked as growing back. The space you can reclaim is suggested work, caches and build output together. | Default |
| 60 | Work is finished when its own commits changed something, and the default branch has all of it as it is now. The app also has to show that the work took back nothing of its own, because that may be nowhere else (trap 11), and that nothing it removed is only somewhere else now. Whatever the app can't show is your call. How it finds out is [below](#how-the-app-finds-out-that-work-is-finished). The most that clearing finished work loses is the order of its commits and their messages, apart from the known limit there. | Default |
| 61 | Work that was merged and whose parts changed again later is your call. Nothing shows for sure whether someone corrected it or took it back, and work that was taken back may be only on the branch. The app only knows that it doesn't find all of the work anymore. So the reason says that the same parts may have changed again or moved, and names the pull request or the commit if one is known. A proof from the default branch's history was built and taken out, because it kept suggesting wrong things. | Default |
| 62 | The default branch is the remote's, whatever the remote is called, as of the last fetch. Git doesn't notice when that branch gets a new name. So work has to be in the one that Git remembers, and in `main` and `master` if the remote has them. With several remotes, it has to be in the default branch of each that has one here. A local branch only counts when there is no remote, because otherwise it can hold what was never published. | Default |
| 63 | Git's log says whether a branch or a detached worktree ever had a commit of its own (36). If Git dropped the start of the log because it is old, commits that aren't the default branch's own are enough. Without any log, or with one that can't be read, it is your call. So is a branch that is where the default branch is or was, unless its last commit was made on it. Going to a commit that was there already doesn't count, as with `git cherry-pick --ff`. | Default |
| 64 | Work is your call if clearing it would lose something that only Git's own records of it name. For a branch, that is its log. For a worktree, it is every file in the Git folder that is only for it: its refs, its logs, and all that Git writes down about something someone did, such as `ORIG_HEAD`, `FETCH_HEAD` or a rebase that isn't finished. A file that the app doesn't know counts too. Only the index, the settings, the paths and the last commit message are left out. A commit is kept only if a branch, a tag or a remote branch leads to it. No other name in `refs/` counts: tools have names of their own there and delete them when they like, and what was put aside goes with `git stash drop`. If one of these files can't be read, is something else than a file, or names something that isn't there, it is your call too. Only a socket doesn't count, because it has no content, and a `.DS_Store`, in which the Finder on macOS keeps how it shows a folder. A commit from before a rebase or a correction doesn't count if everything it changed is in the default branch too. A description that someone gave a branch with `git branch --edit-description` goes with the branch, and the app doesn't look for one. | Default |
| 65 | A finished worktree is suggested only if every file in it is one of these: tracked by Git with the same content and executable or not as Git has it, build output (42), in a folder tagged as a cache, a link, or a file of up to 1 MB that the main checkout has too. That copy has to be a file of its own, and not in something that can be cleared. Everything else is your call: a repository or a submodule inside, a folder that can't be read, a lock, a merge or rebase that isn't finished, and a worktree that was moved without Git. | Default |
| 66 | A worktree whose folder isn't where its repository says is a part without a folder, and your call. It isn't listed when the scan can see that it is somewhere outside of what was scanned. A worktree whose repository is gone, or no longer knows it, is a unit of its own with one part. If it is inside a project's checkout or a package cache, it counts for that (40). | Default |
| 67 | When a part was last used comes from Git's log for a branch, or its last commit if that is newer. For a checkout it is the log or the last time Git's index changed. For build output, and for a worktree without its repository, it is the newest change in the folder, two levels deep. History has the newest of all parts. How old something is never makes it suggested (19). | Default |
| 68 | The app asks GitHub only about work that Git can't show to be in the default branch, once for each project and by exact commit. That sends the repository's name and those commit numbers to GitHub, and changes nothing there. What it says about a pull request is shown next to what Git says, and is never a proof by itself. If a part of the answer is missing, the scan says so and shows the rest. | Default |
| 69 | The main checkout and the history have no finding, because they are the project. The default branch is your call. A branch that a checkout has is only suggested if that checkout is a worktree which is suggested too. | Default |
| 21 | The app offers options and the user decides. Each kind offers actions for whatever is selected, one part or many, such as removing worktrees but keeping their branches, or deleting all selected branches. | Owner |
| 22 | Every action is available on every worktree, whichever tool created it. | Owner |
| 23 | Nothing is preselected. Shortcuts such as "select everything merged" are fine. | Default |
| 24 | The user always confirms last, after seeing exactly what will be removed, how much it frees and what can't be undone. | Owner |
| 25 | An action never changes anything itself. It returns steps, and the shared part of the app shows them, waits for confirmation and runs them. No kind can skip the confirmation. | Default |
| 26 | A recovery file is an option on actions that remove worktrees or branches. It is on by default and can be turned off. Turning it off counts for that one removal. The confirmation then names each commit, uncommitted change and `.env` file that would be lost. | Owner |
| 27 | Caches count toward the space you can reclaim, with a note that they grow back on the next install. | Owner |
| 46 | Applications have no actions in this version. They can only be viewed. | Owner |
| 47 | The app can remove a large folder. It always asks first, and no setting turns that off. A large folder is never suggested or preselected. | Owner |
| 48 | A large folder isn't offered for removal while a project, a worktree or any other unit's part is inside, and the app says which. It has no finding and isn't part of the space the user can reclaim (37). It has no recovery file, so the confirmation says that this can't be undone, and names repositories inside with the user's own commits or uncommitted changes, copies too. | Default |
| 49 | Large single files can only be viewed. | Default |

### How the app finds out that work is finished

This is part of decision 60.

- **What is there.** The app compares files line by line, so it doesn't matter how the work was merged. A change counts as there if the default branch shows the same change since the version before it, and nothing touched it or the lines next to it. Where blocks look alike, the two can disagree, and then it is your call. So is work whose lines were changed again or are next to another change, and work with a file that the default branch renamed or moved, or that isn't text and was changed again.
- **What the work took back.** Everything that each of its commits did to a file has to be there in the end. That includes commits that were merged earlier, as far as the branch's log names them. So work with a correction of its own is your call, whatever the history has.
- **What is gone.** That something is gone is no proof, because the default branch can have moved it, in more ways than its history shows. So a commit that removed or renamed a file, or put another kind of thing in its place such as a link, makes the work your call, and so does a commit that removed text and added none. The app counts words for that, and a word is a run of ASCII letters and digits. A commit added text if one of its files has a word more often than before. It removed text if one has a word or any other sign less often. So signs outside of ASCII never count as added, because many of them aren't text, and that makes work your call which removed something and added only text in another script. Spaces don't count, and neither does moving something within a file. Where a link leads to counts as text. The reason names or counts everything that the app can't show, and says that the rest is there. An empty file, a permission or an empty line is no absence, because the app sees it in the default branch at that place.
- **Merges in the work.** A merge can drop something of either side, and Git doesn't show that. So it only counts as there if each of its files is as one side had made it, and the other side hadn't changed it or had made it the same.
- **In the history.** A commit or a merge that is in the default branch's history itself can't be lost, so the last two points don't apply to it.
- **What the reasons are.** They say why the app can't suggest something and what it found, and each is true by itself. They aren't a list of everything that clearing it would lose. The confirmation has that list, from the disk as it is then (24, 26). Two things are complete. Before the app suggests something, it looks for every loss in 64 and 65, and any loss or missing answer makes it your call. And if a reason says that the default branch has the work, the rest of it or its last commit, the others name every such loss too, or say which question had no answer. There is one exception, because it means reading every file: a change that Git itself doesn't show is only looked for in a worktree that would be suggested otherwise. A worktree also says so if no branch or tag leads to its last commit, unless the default branch has everything that it changed. Whatever else the app finds is shown too, without a promise that it is all.
- **What this costs.** Most finished branches with several commits need the user's own look. This was measured with 160 local branches of seven projects, each put into a default branch as one squashed commit. The app suggests 37 of them: 16 of 17 with one commit, 17 of 63 with two to five, and 4 of 80 with more. In 117 of them a later commit changed what an earlier one had added, and nothing shows whether that was a correction or took something back. In 37 the work removed or renamed a file. The reason names these files and says that the rest is there. The rule about merges also costs work where both sides had changed a file and nothing was dropped. Only one of 394 local branches there had a merge, but where people merge the default branch into their work it costs more.
- **A known limit.** If a commit removed some text and added other text, as in changing `100` to `10`, it counts as there, although the default branch may have moved the removed lines into another file. The app only looks at the files that the work changed. In the same file it sees a line that moved, unless that has only marks in it.

## The app

`crates/app` has the window, the scan in the background and the saved scans. What the window shows is a view, and the ring screen is the one in use.

| # | Decision | By |
|---|---|---|
| 81 | The app shows the last scan at once and starts a new one each time it opens. A scan that finished replaces the last one of the same folder and the same home folder, and nothing else. One that failed or was stopped replaces nothing (trap 18). Neither does one where nothing that a kind knows and nothing large takes space, if the last one had something, because then most likely a drive isn't connected or the folders can't be read. The app says so. A scan with nothing in it is never saved, because the database can have a better one that this window doesn't know. Only the last good scan of each is kept. A folder is the same if its path is the same. The app doesn't follow links or `..` for this, because the folder can be gone while its last scan is still there to show. | Default |
| 82 | A saved scan is one row in the database, as JSON, because it is always read and replaced as a whole. Replacing a row happens as a whole or not at all, so an app that is killed while it saves leaves the last one. The words of the kinds (80) aren't saved, so they are always those of the version that runs. | Default |
| 83 | The database says in its first bytes that it is reclaim's, and how many migrations it had. The app reads that before it opens the file as a database, because opening can change it. A file of another program, one from a newer version and one that SQLite can't read stay exactly as they are (trap 28). The app then says so, and still scans and shows the result. If only the saved scan is damaged, the next one replaces it. | Default |
| 84 | Only the user can read the files with the app's data, and the folder if the app made it, because the names of everything on the disk are in there. | Default |
| 85 | The database is only open while something is read or written, and by one copy of the app at a time. So two copies can start at once (trap 22). One waits up to 3 seconds for the other, and then says so. On a busy disk, that can happen while the other still works. Then the app shows its scan without saving it, and the last saved one stays. If both scan, each shows its own result, and the one that ends last is kept. | Default |
| 86 | The app takes the folder to scan, the home folder and the folder for its own data as options. Without them it scans the disk with the home folder, and keeps its data where the system wants it. With another home folder, its data goes in there. | Default |
| 87 | A view gets the scan itself, which also says when it was made and where the home folder is, what happens in the background and what is wrong with the saved scans. It reports what the user wants, and the app does it. A scan is checked before a view gets it, whether it is new or saved: every number fits, no size is above 2^50 bytes, and keys are different and never empty. To use another view, write its file, declare it in `crates/app/src/lib.rs`, and name it in the line that chooses the view there. A view from another crate also needs that crate in `crates/app/Cargo.toml`. What a kind can do with its parts comes from the kind, and its color from its place in the list of kinds, so a new kind needs no change in a view. | Default |
| 88 | Closing the window stops the scan. The app waits up to 2 seconds for it to end. Then it removes the scan's temporary files itself, because a program that the scan has asked something can take longer. Such a program can go on after the app has ended, and it only reads. After that the app waits until the last good scan is saved. | Default |
| 100 | The ring screen (6) is the view in the app. `crates/app/src/ring.rs` turns a scan into the plain data that it shows, and passes on what the user wants. Nothing can be selected yet, because no kind offers an action. | Default |
| 101 | The color of a kind comes from its place in the list of kinds. Projects come first on the ring, then applications and package caches, then any other kind, and everything else is last and gray. There are five colors, and a sixth kind gets the first one again. A kind that found nothing keeps its color and its name, and says that it found nothing. | Default |
| 102 | The view that was picked last is saved in a table for settings, and is the same for every folder. The app keeps a text for the view and doesn't know what it means, so another view can remember something else. If it can't be saved, the app says so until it can. | Default |
| 103 | The window stays empty until the app has looked for the last scan. Only then does it know whether this is the first start, and the page for that would else be there for a moment each time. | Default |
| 104 | A scan of one folder is shown as that folder, and not as a disk that is mostly unknown. What else is on the disk isn't told. | Default |
| 105 | An opened unit shows what is suggested first, then what is your call, then what grows back, and then what stays, as [ui.md](ui.md) says. Each part says where it is. | Default |
| 106 | If something else uses bytes that a part owns, the part says how many, because clearing only that part doesn't free them (30). | Default |
| 107 | How many files the scan couldn't check for shared space (16) is a note about the scan, with the folders that couldn't be read. | Default |
| 108 | On Linux a scan has a lower priority than the window, and so has everything that it starts. Otherwise a scan on a small computer makes the window stand still for moments. On macOS that needs another call that nobody could try here, so there both have the same priority. | Default |

## How it is built

| # | Decision | By |
|---|---|---|
| 28 | One main thread runs the implementation, with a subthread per milestone. All of it follows hongyi-mode, with a review loop of up to 5 rounds. | Owner |
| 29 | The code is public on GitHub, in `hongyilyu/reclaim` with the default branch `master`. It changes only through a pull request with reviewed and verified work. Nothing about a real disk goes in: no real paths, project names or scan output. | Owner |
