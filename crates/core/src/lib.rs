//! Walks a disk, decides who owns each byte, and works out what clearing something frees.
//!
//! [`scan`] does the work. What can be found on a disk is up to the [`Kind`]s it is given. This crate
//! doesn't know how to recognize anything. It only knows in which order things come, which is [`Rank`].

mod amount;
mod folders;
mod kind;
mod ledger;
mod measure;
mod progress;
pub mod saved;
mod scan;
mod sharing;
mod walk;

use std::{io, os::unix::ffi::OsStrExt, path::Path, path::PathBuf};

pub use amount::{Round, amount, grouped};
pub use kind::{Action, Disk, Finding, Kind, Noun, Part, Rank, Step, Unit, Warning, Words};
pub use ledger::{Frees, Held, Holder};
pub use progress::Progress;
pub use scan::{
    BIGGEST, FoundUnit, Freed, LargeFile, LargeFolder, Options, Scan, Space, Unasked, Unreadable, scan, threads,
};
pub use walk::{read_file, read_start};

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

/// A path as text that is always valid, stays on one line and is different for every path.
///
/// Bytes that aren't UTF-8 are written as `\xFF`. Characters that could change what a terminal shows
/// are written as `\u{a}`, and so is a backslash.
#[must_use]
pub fn text(path: &Path) -> String {
    let mut text = String::new();
    for chunk in path.as_os_str().as_bytes().utf8_chunks() {
        for character in chunk.valid().chars() {
            if character == '\\' || changes_terminal(character) {
                text.extend(character.escape_unicode());
            } else {
                text.push(character);
            }
        }
        text.extend(chunk.invalid().iter().map(|byte| format!("\\x{byte:02X}")));
    }
    text
}

/// Whether a terminal does something else than show this character. The ranges change the direction of
/// the text after them.
pub(crate) fn changes_terminal(character: char) -> bool {
    character.is_control()
        || matches!(character, '\u{61c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}
