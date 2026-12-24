//! Finds out whether someone changed a tracked file.

use std::{ffi::OsStr, io, iter, os::unix::ffi::OsStrExt};

use super::{
    command::{GitError, any, entries, git},
    index::is_safe_to_read,
    repository::{Checkout, Repository},
};

/// Whether a tracked file differs from the last commit in any checkout.
pub(crate) fn has_edits(repository: &Repository) -> Result<bool, GitError> {
    any(repository.checkouts.iter().map(is_edited))
}

fn is_edited(checkout: &Checkout) -> Result<bool, GitError> {
    // Tracked is what the index has. A program can clone a repository without checking anything out.
    let index = checkout.git_folder.join("index");
    if !index.try_exists()? {
        return Ok(false);
    }
    let ask = |settings: &[_], arguments: &[&str]| git(&checkout.path, Some(&checkout.git_folder), settings, arguments);
    let configuration = entries(&ask(&[], &["config", "--list", "-z"])?);
    let has_long_checksums =
        configuration.iter().any(|(key, value)| key == "extensions.objectformat" && value == "sha256");
    if !is_safe_to_read(&index, has_long_checksums) {
        return Err(GitError::UnsafeIndex);
    }
    // A filter is a program that Git would run, and Git LFS writes files when it does.
    let filters = configuration.into_iter().filter(|(key, _)| key.starts_with("filter."));
    let settings: Vec<_> = filters
        .map(|(key, _)| {
            let value = if key.ends_with(".required") { "false" } else { "" };
            (key, value)
        })
        .collect();
    let status = iter::once_with(|| {
        let arguments = ["status", "--porcelain", "--untracked-files=no", "--ignore-submodules=dirty"];
        Ok(!ask(&settings, &arguments)?.is_empty())
    });
    any(status.chain(iter::once_with(|| has_marked_files(checkout))))
}

/// Whether Git was told to ignore changes to a file, with `assume-unchanged` or `skip-worktree`. `git
/// status` says nothing about those (51).
fn has_marked_files(checkout: &Checkout) -> Result<bool, GitError> {
    let ask = |arguments: &[&str]| git(&checkout.path, Some(&checkout.git_folder), &[], arguments);
    let is_missing = |path: &[u8]| {
        let file = checkout.path.join(OsStr::from_bytes(path)).symlink_metadata();
        file.is_err_and(|error| matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory))
    };
    let mut has_missing = false;
    for entry in ask(&["ls-files", "-v", "-z"])?.split(|byte| *byte == 0) {
        match entry {
            [b'S' | b's', b' ', path @ ..] if is_missing(path) => has_missing = true,
            [b'S' | b'a'..=b'z', b' ', ..] => return Ok(true),
            _ => {}
        }
    }
    // A sparse checkout marks the files it leaves out.
    let is_sparse = || ask(&["config", "--type=bool", "--default=false", "--get", "core.sparseCheckout"]);
    Ok(has_missing && !is_sparse()?.starts_with(b"true"))
}
