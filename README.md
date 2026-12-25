# reclaim

A desktop app for macOS and Linux that shows what is taking space on your computer in terms you recognize, such as projects, applications and package caches, and helps you get that space back.

Ordinary disk visualizers show folders. They can't tell you that a project has 12 worktrees, that 9 of them are merged, or that most of the space is build output. reclaim can, and it lets you act on it.

- [GLOSSARY.md](GLOSSARY.md): the words used in the code and the interface.
- [docs/decisions.md](docs/decisions.md): what has been decided.
- [docs/ui.md](docs/ui.md): what the main screen shows and how it behaves.
- [docs/milestones.md](docs/milestones.md): the build, one milestone per section.
- [docs/known-traps.md](docs/known-traps.md): cases that made an earlier prototype offer to delete the wrong thing, or report the wrong size.

Status: `cargo run --release -- scan` prints what takes the space on your disk, and with `--parts` which worktrees and branches are finished. It only reads. There is no window yet, and nothing can be cleared.
