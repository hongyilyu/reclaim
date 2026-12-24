//! Finds out whether someone changed a tracked file.

use std::{
    ffi::OsStr,
    fs, io, iter,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::Path,
};

use reclaim_core::text;

use super::{
    command::{GitError, any, entries, git},
    repository::{Checkout, Repository},
};

/// Settings for one command. They override the repository's own.
type Settings<'a> = [(String, &'a str)];

/// Whether a tracked file differs from the last commit in any checkout.
pub(crate) fn has_edits(repository: &Repository) -> Result<bool, GitError> {
    any(repository.checkouts.iter().map(is_edited))
}

fn is_edited(checkout: &Checkout) -> Result<bool, GitError> {
    // Tracked is what the index has. A program can clone a repository without checking anything out.
    if !has_index(checkout)? {
        return Ok(false);
    }
    let output = git(&checkout.path, Some(&checkout.git_folder), &[], &["config", "--list", "-z"])?;
    // A filter is a program that Git would run, and Git LFS writes files when it does.
    let filters = entries(&output).into_iter().filter(|(key, _)| key.starts_with("filter."));
    let settings: Vec<_> = filters
        .map(|(key, _)| {
            let value = if key.ends_with(".required") { "false" } else { "" };
            (key, value)
        })
        .collect();
    let status = iter::once_with(|| {
        let arguments = ["status", "--porcelain", "--untracked-files=no", "--ignore-submodules=dirty"];
        Ok(!git(&checkout.path, Some(&checkout.git_folder), &settings, &arguments)?.is_empty())
    });
    any(status.chain(iter::once_with(|| has_ignored_edits(checkout, &settings))))
}

/// A file that Git was told to ignore changes to, with `assume-unchanged` or `skip-worktree`.
struct Marked<'a> {
    path: &'a OsStr,
    /// A sparse checkout leaves out the files it skips.
    may_be_missing: bool,
    /// As in the index, where it says whether this is a link and whether it is executable.
    mode: &'a [u8],
    checksum: &'a [u8],
}

impl<'a> Marked<'a> {
    /// Reads `<mark> <mode> <checksum> <stage>`, a tab and the path. Nothing if there is no such mark.
    fn read(entry: &'a [u8]) -> Option<Self> {
        let tab = entry.iter().position(|byte| *byte == b'\t')?;
        let mut fields = entry[..tab].split(|byte| *byte == b' ');
        let (mark, mode, checksum) = (*fields.next()?.first()?, fields.next()?, fields.next()?);
        let may_be_missing = mark.eq_ignore_ascii_case(&b'S');
        let path = OsStr::from_bytes(&entry[tab + 1..]);
        (may_be_missing || mark.is_ascii_lowercase()).then_some(Self { path, may_be_missing, mode, checksum })
    }

    fn unknown<T>(&self) -> Result<T, GitError> {
        Err(GitError::Ignored(text(Path::new(self.path))))
    }
}

/// Whether a file differs from the index although Git was told to ignore changes to it. `git status`
/// says nothing about those.
fn has_ignored_edits(checkout: &Checkout, settings: &Settings) -> Result<bool, GitError> {
    let index = git(&checkout.path, Some(&checkout.git_folder), settings, &["ls-files", "-v", "--stage", "-z"])?;
    let mut answers = Vec::new();
    let mut files = Vec::new();
    for file in index.split(|byte| *byte == 0).filter_map(Marked::read) {
        match is_another_file(checkout, settings, &file) {
            Ok(None) => files.push(file),
            Ok(Some(answer)) => answers.push(Ok(answer)),
            Err(error) => answers.push(Err(error)),
        }
    }
    // A command line has a limit.
    let mut batches: Vec<_> = files.chunks(500).collect();
    while let Some(batch) = batches.pop() {
        match have_other_content(checkout, settings, batch) {
            // One file that can't be read says nothing about the others.
            Err(GitError::Failed(_)) if batch.len() > 1 => batches.extend(batch.chunks(batch.len().div_ceil(2))),
            answer => answers.push(answer),
        }
    }
    any(answers)
}

/// Whether a marked file is gone, or is something else than in the index. Nothing if only its content
/// can tell.
fn is_another_file(checkout: &Checkout, settings: &Settings, file: &Marked) -> Result<Option<bool>, GitError> {
    let ask = |arguments: &[&OsStr]| git(&checkout.path, Some(&checkout.git_folder), settings, arguments);
    let is_on = |setting: &str| {
        let answer = ask(&["config", "--type=bool", "--default=true", "--get", setting].map(OsStr::new))?;
        Ok::<_, GitError>(answer.starts_with(b"true"))
    };
    let path = checkout.path.join(file.path);
    let metadata = match path.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => {
            return Ok(Some(!file.may_be_missing));
        }
        Err(_) => return file.unknown(),
    };
    match file.mode {
        b"120000" if metadata.is_symlink() => {
            let indexed = ask(&["cat-file".as_ref(), "blob".as_ref(), OsStr::from_bytes(file.checksum)])?;
            Ok(Some(indexed != path.read_link()?.as_os_str().as_bytes()))
        }
        // Without symlinks, Git writes a file with the target in it.
        b"120000" if metadata.is_file() && !is_on("core.symlinks")? => file.unknown(),
        b"100644" | b"100755" if metadata.is_file() => {
            let is_executable = metadata.mode() & 0o100 != 0;
            let has_mode = is_executable == (file.mode == b"100755") || !is_on("core.fileMode")?;
            Ok((!has_mode).then_some(true))
        }
        // A submodule.
        b"160000" => file.unknown(),
        _ => Ok(Some(true)),
    }
}

/// Whether one of these files has other content than in the index. A file looks changed too when its
/// line endings are in the index in a way that Git's settings would change.
fn have_other_content(checkout: &Checkout, settings: &Settings, files: &[Marked]) -> Result<bool, GitError> {
    let ask = |command: &[&str], files: &[&Marked]| {
        let paths = files.iter().map(|file| file.path);
        let arguments: Vec<_> = command.iter().map(OsStr::new).chain(paths).collect();
        git(&checkout.path, Some(&checkout.git_folder), settings, &arguments)
    };
    let checksums = ask(&["hash-object", "--"], &files.iter().collect::<Vec<_>>())?;
    let pairs = files.iter().zip(checksums.split(|byte| *byte == b'\n'));
    let different: Vec<_> = pairs.filter(|(file, checksum)| file.checksum != *checksum).map(|(file, _)| file).collect();
    let Some(first) = different.first() else { return Ok(false) };

    // The index has what a filter made of the content, and a filter is a program.
    let attributes = ask(&["check-attr", "-z", "filter", "--"], &different)?;
    // For each file its path, the name of the attribute, and the value.
    let mut values = attributes.split(|byte| *byte == 0).skip(2).step_by(3);
    if values.any(|value| matches!(value, b"unspecified" | b"unset")) { Ok(true) } else { first.unknown() }
}

/// Whether a checkout has an index, as it does unless nothing was checked out. Fails if Git would
/// change it by reading it, because it only has the changes to a shared one.
pub(crate) fn has_index(checkout: &Checkout) -> Result<bool, GitError> {
    if !checkout.git_folder.join("index").try_exists()? {
        return Ok(false);
    }
    if is_index_split(&checkout.git_folder)? { Err(GitError::SplitIndex) } else { Ok(true) }
}

/// Git leaves old shared files behind for a while, so having such a file says nothing. A split index
/// names its file in an extension called `link`.
fn is_index_split(git_folder: &Path) -> io::Result<bool> {
    let checksums = fs::read_dir(git_folder)?.flatten().filter_map(|file| {
        let name = file.file_name();
        let checksum = name.to_str()?.strip_prefix("sharedindex.").filter(|checksum| !checksum.is_empty())?;
        let byte = |at| u8::from_str_radix(checksum.get(at..at + 2)?, 16).ok();
        (0..checksum.len()).step_by(2).map(byte).collect::<Option<Vec<_>>>()
    });
    let checksums: Vec<_> = checksums.collect();
    if checksums.is_empty() {
        return Ok(false);
    }
    let index = fs::read(git_folder.join("index"))?;
    // Between the name and the checksum are four bytes with the length.
    let is_named = |checksum: &Vec<u8>| {
        index.windows(8 + checksum.len()).any(|bytes| bytes.starts_with(b"link") && bytes[8..] == checksum[..])
    };
    Ok(checksums.iter().any(is_named))
}
