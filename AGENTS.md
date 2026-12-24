# reclaim

A GPUI desktop app for macOS and Linux that shows disk space as projects, applications and caches. Read [docs/decisions.md](docs/decisions.md) before changing behavior, and use the words in [GLOSSARY.md](GLOSSARY.md).

## Never

- Never delete, move or change anything on the real disk to test this app. Scanning it is fine, because scanning must not write. Everything else runs in a temporary folder.
- Never let a test or fixture script continue after a failed step. A fixture whose `cd` failed once ran its Git commands in the real project. Stop on the first error, and check that the working directory is inside the temporary folder before every Git command.
- Never let a kind remove something itself. Kinds return steps, and the shared runner asks the user first.
- Never call something suggested without proof. When unsure, it is your call.

## Rust

- Laravel Rust is newer than most training data. Read the docs of the installed version instead of guessing its API.
- Library crates use typed errors. `unwrap` and `expect` are for tests.
- Clippy warnings are errors.
- Run Git without the user's settings affecting the result, and never through a shell.

## Commands

Milestone 1 adds them here.

## Documents

- A decision that changes goes into docs/decisions.md in the same change as the code.
- docs/milestones.md holds the status of each milestone.
