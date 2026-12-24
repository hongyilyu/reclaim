//! Asks the system which bytes of a file other files hold too.

use std::path::Path;

use dua_core::Metadata;

use crate::ledger::Range;

#[cfg(target_os = "linux")]
pub(crate) struct Sharing {
    is_possible: bool,
}

#[cfg(target_os = "linux")]
impl Sharing {
    /// For files on the disk that holds this folder.
    pub(crate) fn new(root: &Path) -> Self {
        // ext2 to ext4, and tmpfs. Where files can be written, each has its bytes for itself.
        let never_share = [0xef53, 0x0102_1994];
        let is_possible = rustix::fs::statfs(root).map_or(true, |disk| !never_share.contains(&disk.f_type));
        Self { is_possible }
    }

    /// `None` if the file can't be opened, or its file system can't answer.
    pub(crate) fn of(&self, path: &Path, _: &Metadata) -> Option<Vec<Range>> {
        use std::{fs::OpenOptions, io, os::unix::fs::OpenOptionsExt};

        use fiemap::{Fiemap, FiemapExtentFlags};
        use rustix::fs::OFlags;

        if !self.is_possible {
            return Some(Vec::new());
        }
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
    of_clones: std::collections::HashMap<(u64, std::num::NonZeroU64), Range>,
}

#[cfg(target_os = "macos")]
impl Sharing {
    pub(crate) fn new(_: &Path) -> Self {
        Self { addresses: std::sync::Mutex::default() }
    }

    pub(crate) fn of(&self, _: &Path, metadata: &Metadata) -> Option<Vec<Range>> {
        let Some(clone) = metadata.clone_id() else { return Some(Vec::new()) };
        let mut addresses = self.addresses.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let new = (addresses.next, metadata.data_allocated_size());
        let range = *addresses.of_clones.entry((metadata.dev(), clone)).or_insert(new);
        if range == new {
            addresses.next += range.1;
        }
        Some(vec![range])
    }
}
