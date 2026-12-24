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

- `cargo test` runs all tests. Tests for clones need the `target` folder on a file system that can clone, such as XFS, and fail elsewhere. They can't run as root. Tests for large folders reserve space there, so keep 40 GB free. Some need a `/dev/shm` in memory, as Linux has it, and `TMPDIR` somewhere else. Some tests only exist on Linux, and none has run on a Mac.
- `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` must pass.
- `cargo clippy --workspace --exclude reclaim-screen --all-targets --target aarch64-apple-darwin -- -D warnings` type-checks everything but the screen for macOS. GPUI only builds for macOS on a Mac.
- `cargo run --release -- scan` scans the disk that holds the home folder. Add a folder to scan only that, `--parts` to list parts, `--json` for everything, and `--select KEY` to ask what clearing something frees.
- `cargo run --example sample` opens the screen on a made-up disk. It can't remove a real file.
- `cargo test -p reclaim-screen` tests the screen without a display.
- `crates/screen/walk/walk.py OUT` walks through it in a real window with real mouse and keyboard events. Run it after every change to the screen, and look at the pictures.
- `cargo test --release -p reclaim-screen --test speed -- --ignored --nocapture` measures how long frames take. Run it alone.

## Documents

- A decision that changes goes into docs/decisions.md in the same change as the code.
- docs/milestones.md holds the status of each milestone.
