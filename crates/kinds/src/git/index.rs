//! Looks into a checkout's index before Git does.

use reclaim_core::read_file;

use super::{command::GitError, repository::Checkout};

/// Whether a checkout has an index, as it does unless nothing was checked out. Fails if Git can't read it
/// without a change to the repository. It updates the time of a shared index that this one is split from,
/// and it writes the folders that a sparse index leaves out. No setting prevents either.
pub(crate) fn has_index(checkout: &Checkout) -> Result<bool, GitError> {
    let index = checkout.git_folder.join("index");
    if !index.try_exists()? {
        return Ok(false);
    }
    let index = read_file(&index).ok_or(GitError::DamagedIndex)?;
    // A repository uses one of two kinds of checksum, and only the right one leads to the end.
    let names = extensions(&index, 20).or_else(|| extensions(&index, 32)).ok_or(GitError::DamagedIndex)?;
    if names.contains(b"link") || names.contains(b"sdir") { Err(GitError::UnsafeIndex) } else { Ok(true) }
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
