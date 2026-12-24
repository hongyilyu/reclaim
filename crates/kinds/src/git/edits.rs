//! Finds out whether someone changed a tracked file.

use std::{ffi::OsStr, io, os::unix::ffi::OsStrExt};

use reclaim_core::Disk;

use super::{
    command::{GitError, any, entries, git, go_on},
    index::has_index,
    repository::{Checkout, Repository},
};

/// Whether a tracked file differs from the last commit in any checkout.
pub(crate) fn has_edits(repository: &Repository, disk: &Disk) -> Result<bool, GitError> {
    any(repository.checkouts.iter().map(|checkout| go_on(disk).and_then(|()| is_edited(checkout))))
}

fn is_edited(checkout: &Checkout) -> Result<bool, GitError> {
    any([shows_changes, has_marked_files].into_iter().map(|question| question(checkout)))
}

/// Whether Git shows that a tracked file differs from the last commit.
pub(crate) fn shows_changes(checkout: &Checkout) -> Result<bool, GitError> {
    // Tracked is what the index has. A program can clone a repository without checking anything out.
    if !has_index(checkout)? {
        return Ok(false);
    }
    let settings = without_filters(checkout)?;
    let arguments = ["status", "--porcelain", "--untracked-files=no", "--ignore-submodules=dirty"];
    Ok(!git(&checkout.path, Some(&checkout.git_folder), &settings, &arguments)?.is_empty())
}

/// Settings that turn off every filter. A filter is a program that Git would run, and Git LFS writes files
/// when it does.
pub(crate) fn without_filters(checkout: &Checkout) -> Result<Vec<(String, &'static str)>, GitError> {
    let configuration = entries(&git(&checkout.path, Some(&checkout.git_folder), &[], &["config", "--list", "-z"])?);
    let filters = configuration.into_iter().filter(|(key, _)| key.starts_with("filter."));
    let settings = filters.map(|(key, _)| {
        let value = if key.ends_with(".required") { "false" } else { "" };
        (key, value)
    });
    Ok(settings.collect())
}

/// Whether Git was told to ignore changes to a file, with `assume-unchanged` or `skip-worktree`. `git
/// status` says nothing about those (51).
pub(crate) fn has_marked_files(checkout: &Checkout) -> Result<bool, GitError> {
    if !has_index(checkout)? {
        return Ok(false);
    }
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
    // A sparse checkout marks the files it leaves out, and nothing tells them from others that are missing.
    let is_sparse = || ask(&["config", "--type=bool", "--default=false", "--get", "core.sparseCheckout"]);
    Ok(has_missing && !is_sparse()?.starts_with(b"true"))
}
