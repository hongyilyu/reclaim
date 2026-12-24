//! Asks the system which bytes of a file other files hold too.

use std::path::Path;

use dua_core::Metadata;

use crate::ledger::Range;

#[cfg(target_os = "linux")]
pub(crate) struct Sharing;

#[cfg(target_os = "linux")]
impl Sharing {
    pub(crate) fn new() -> Self {
        Self
    }

    /// `None` if the file can't be opened, or its file system can't answer.
    pub(crate) fn of(&self, path: &Path, _: &Metadata) -> Option<Vec<Range>> {
        use std::{fs::OpenOptions, io, os::unix::fs::OpenOptionsExt};

        use fiemap::{Fiemap, FiemapExtentFlags};
        use rustix::fs::OFlags;

        // The path may lead to a link or a pipe by now, and opening those must not follow or wait.
        let flags = OFlags::NOFOLLOW | OFlags::NONBLOCK;
        let file = OpenOptions::new().read(true).custom_flags(flags.bits() as i32).open(path).ok()?;
        Fiemap::new(&file)
            .filter(|extent| extent.as_ref().map_or(true, |extent| extent.fe_flags.contains(FiemapExtentFlags::SHARED)))
            .map(|extent| extent.map(|extent| (extent.fe_physical, extent.fe_length)))
            .collect::<io::Result<_>>()
            .ok()
    }
}

/// macOS names full clones by an identifier instead of saying where the bytes are. Each identifier
/// gets a made-up address, so both systems use the same table.
#[cfg(target_os = "macos")]
pub(crate) struct Sharing {
    addresses: std::sync::Mutex<Addresses>,
}

#[cfg(target_os = "macos")]
#[derive(Default)]
struct Addresses {
    next: u64,
    of_clones: std::collections::HashMap<(u64, std::num::NonZeroU64), u64>,
}

#[cfg(target_os = "macos")]
impl Sharing {
    pub(crate) fn new() -> Self {
        Self { addresses: std::sync::Mutex::default() }
    }

    pub(crate) fn of(&self, _: &Path, metadata: &Metadata) -> Option<Vec<Range>> {
        let Some(clone) = metadata.clone_id() else { return Some(Vec::new()) };
        let length = metadata.data_allocated_size();
        let mut addresses = self.addresses.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let next = addresses.next;
        let start = *addresses.of_clones.entry((metadata.dev(), clone)).or_insert(next);
        addresses.next = next.max(start + length);
        Some(vec![(start, length)])
    }
}
