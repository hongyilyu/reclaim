//! Walks a disk, decides who owns each byte, and works out what clearing something frees.
//!
//! [`scan`] does the work. What can be found on a disk is up to the [`Kind`]s it is given, and
//! nothing in this crate knows what a Git project or a package cache is.

mod kind;
mod ledger;
mod measure;
mod progress;
mod scan;
mod sharing;
mod walk;

use std::{io, os::unix::ffi::OsStrExt, path::Path, path::PathBuf};

pub use kind::{Action, Disk, Finding, Kind, Part, Rank, Step, Unit, Warning};
pub use ledger::{Held, Holder};
pub use progress::Progress;
pub use scan::{FoundUnit, Freed, Options, Scan, Space, Unreadable, scan};

/// Why a scan has no result.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The folder to scan is missing or can't be read.
    #[error("{}: {source}", text(path))]
    Unreadable {
        /// The folder that was asked for.
        path: PathBuf,
        /// What the system said.
        source: io::Error,
    },
    /// The path to scan leads to something else.
    #[error("{} is not a folder", text(.0))]
    NotAFolder(PathBuf),
    /// The folder has nothing in it, which is also what a drive that isn't mounted looks like.
    #[error("{} is empty. If a drive belongs there, check that it is mounted", text(.0))]
    Empty(PathBuf),
    /// The walk stopped before the end.
    #[error("the scan stopped before the end: {0}")]
    Walk(io::Error),
    /// Someone called [`Progress::cancel`].
    #[error("the scan was cancelled")]
    Cancelled,
}

/// A path as text that is always valid. Bytes that aren't UTF-8 are written as `\xFF`.
#[must_use]
pub fn text(path: &Path) -> String {
    let mut text = String::new();
    for chunk in path.as_os_str().as_bytes().utf8_chunks() {
        text.push_str(chunk.valid());
        text.extend(chunk.invalid().iter().map(|byte| format!("\\x{byte:02X}")));
    }
    text
}
