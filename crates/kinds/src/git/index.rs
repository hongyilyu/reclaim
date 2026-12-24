//! Looks into a checkout's index before Git does.

use std::path::Path;

use reclaim_core::read_file;

/// Whether Git can read an index without changing the repository. It updates the time of a shared index
/// that this one is split from, and it writes the folders that a sparse index leaves out. No setting
/// prevents either.
pub(crate) fn is_safe_to_read(index: &Path, has_long_checksums: bool) -> bool {
    let checksum = if has_long_checksums { 32 } else { 20 };
    let extensions = read_file(index).and_then(|index| extensions(&index, checksum));
    extensions.is_some_and(|names| !names.contains(b"link") && !names.contains(b"sdir"))
}

/// The names of the extensions, which follow the entries. Nothing if this is no index. Git describes the
/// format in `gitformat-index`.
fn extensions(index: &[u8], checksum: usize) -> Option<Vec<[u8; 4]>> {
    let four = |at: usize| index.get(at..at + 4)?.try_into().ok();
    let number = |at| Some(u32::from_be_bytes(four(at)?));
    let version = number(4)?;
    if !index.starts_with(b"DIRC") || !(2..=4).contains(&version) {
        return None;
    }
    let mut at = 12;
    for _ in 0..number(8)? {
        let start = at;
        // Ten numbers about the file, the checksum of its content, and flags. One of those says that there
        // are more of them.
        at += 40 + checksum;
        at += if index.get(at)? & 0x40 == 0 { 2 } else { 4 };
        if version == 4 {
            // How much of the path before this one to drop. All but the last byte have the highest bit.
            at += index.get(at..)?.iter().position(|byte| byte & 0x80 == 0)? + 1;
        }
        at += index.get(at..)?.iter().position(|byte| *byte == 0)? + 1;
        if version < 4 {
            at = start + (at - start).next_multiple_of(8);
        }
    }
    let end = index.len().checked_sub(checksum)?;
    let mut names = Vec::new();
    while at < end {
        names.push(four(at)?);
        at = at.checked_add(8)?.checked_add(usize::try_from(number(at + 4)?).ok()?)?;
    }
    (at == end).then_some(names)
}
