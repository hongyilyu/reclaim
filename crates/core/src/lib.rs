//! Walks a disk, decides who owns each byte, and works out what clearing something frees.
//!
//! [`scan`] does the work. What can be found on a disk is up to the [`Kind`]s it is given. This crate
//! doesn't know how to recognize anything. It only knows in which order things come, which is [`Rank`].

mod folders;
mod kind;
mod ledger;
mod measure;
mod progress;
mod scan;
mod sharing;
mod walk;

use std::{io, os::unix::ffi::OsStrExt, path::Path, path::PathBuf};

pub use kind::{Action, Disk, Finding, Kind, Part, Rank, Step, Unit, Warning};
pub use ledger::{Frees, Held, Holder};
pub use progress::Progress;
pub use scan::{FoundUnit, Freed, LargeFile, LargeFolder, Options, Scan, Space, Unreadable, scan};
pub use walk::read_small_file;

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
    #[error("{} has nothing on this disk. If a drive belongs there, check that it is mounted", text(.0))]
    Empty(PathBuf),
    /// The walk stopped before the end.
    #[error("the scan stopped before the end: {0}")]
    Walk(io::Error),
    /// Someone called [`Progress::cancel`].
    #[error("the scan was cancelled")]
    Cancelled,
}

/// A path as text that is always valid and stays on one line. Bytes that aren't UTF-8 and control
/// characters are written as `\xFF`, so a name can't change what a terminal shows.
#[must_use]
pub fn text(path: &Path) -> String {
    let mut text = String::new();
    for chunk in path.as_os_str().as_bytes().utf8_chunks() {
        for character in chunk.valid().chars() {
            if character.is_control() {
                text.push_str(&format!("\\x{:02X}", u32::from(character)));
            } else {
                text.push(character);
            }
        }
        text.extend(chunk.invalid().iter().map(|byte| format!("\\x{byte:02X}")));
    }
    text
}
