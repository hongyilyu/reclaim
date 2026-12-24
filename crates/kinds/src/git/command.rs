//! Questions only Git can answer. None of them changes a repository or runs a program it names.

use std::{
    collections::BTreeSet,
    env,
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use super::repository::{Checkout, Repository};

/// Why Git gave no answer.
#[derive(Debug, thiserror::Error)]
pub(crate) enum GitError {
    #[error(transparent)]
    System(#[from] io::Error),
    #[error("{0}")]
    Failed(String),
    /// Git updates the time of a shared index each time it reads one, and has no setting against it.
    #[error("its index is split, and Git would change it")]
    SplitIndex,
}

/// Runs Git in a folder and returns what it printed. With a `git_folder` it asks that repository, as
/// if `folder` was its checkout. `settings` override the repository's own.
fn git<S: AsRef<OsStr>>(
    folder: &Path,
    git_folder: Option<&Path>,
    settings: &[(String, &str)],
    arguments: &[S],
) -> Result<String, GitError> {
    let mut command = Command::new("git");
    // Neither the user's settings nor a variable such as GIT_DIR may change the answer.
    for (name, _) in env::vars_os().filter(|(name, _)| name.as_encoded_bytes().starts_with(b"GIT_")) {
        command.env_remove(name);
    }
    command.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").env("LC_ALL", "C");
    // Reading must not write the index.
    command.env("GIT_OPTIONAL_LOCKS", "0");
    // It must not download what a partial clone left out either. Git before 2.45 ignores the first of
    // these and tries, and then it finds no protocol in the list of those it may use.
    command.env("GIT_NO_LAZY_FETCH", "1").env("GIT_ALLOW_PROTOCOL", "");
    command.env("GIT_CONFIG_COUNT", settings.len().to_string());
    for (at, (key, value)) in settings.iter().enumerate() {
        command.env(format!("GIT_CONFIG_KEY_{at}"), key).env(format!("GIT_CONFIG_VALUE_{at}"), value);
    }

    if let Some(git_folder) = git_folder {
        // A repository can name a checkout of its own that is gone. Git refuses to run without it.
        command.env("GIT_DIR", git_folder).env("GIT_WORK_TREE", folder);
    }

    let output = command.args(arguments).current_dir(folder).output()?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(GitError::Failed(String::from_utf8_lossy(&output.stderr).trim().to_owned()))
    }
}

/// Keys and values as `git config --list -z` prints them.
fn entries(output: &str) -> impl Iterator<Item = (&str, &str)> {
    output.split('\0').filter_map(|entry| entry.split_once('\n'))
}

/// Every email address the user has set for themselves. A repository can set its own, and a test
/// repository often does, so only the user's configuration counts. Files it includes under a
/// condition count whatever the condition is.
pub(crate) fn identities(home: &Path) -> Result<Vec<String>, GitError> {
    // Without Git this fails once, and not again for each repository.
    git(home, None, &[], &["version"])?;
    let mut files = vec![home.join(".gitconfig"), home.join(".config/git/config")];
    let mut read = BTreeSet::new();
    let mut emails = Vec::new();
    while let Some(file) = files.pop() {
        if !file.is_file() || !read.insert(file.clone()) {
            continue;
        }
        let arguments = ["config".as_ref(), "--file".as_ref(), file.as_os_str(), "--list".as_ref(), "-z".as_ref()];
        let output = git(home, None, &[], &arguments)?;
        for (key, value) in entries(&output) {
            if matches!(key, "user.email" | "author.email" | "committer.email") {
                emails.push(value.to_owned());
            } else if key == "include.path" || (key.starts_with("includeif.") && key.ends_with(".path")) {
                let path = value.strip_prefix("~/").map_or_else(|| PathBuf::from(value), |path| home.join(path));
                files.push(file.parent().unwrap_or(home).join(path));
            }
        }
    }
    Ok(emails)
}

/// The addresses of a repository's remotes.
pub(crate) fn remotes(repository: &Repository) -> Result<Vec<String>, GitError> {
    let output = ask(repository, &["config", "--list", "-z"])?;
    let urls = entries(&output).filter(|(key, _)| key.starts_with("remote.") && key.ends_with(".url"));
    Ok(urls.map(|(_, url)| url.to_owned()).collect())
}

/// Whether anything in the repository was written or committed by one of these people.
pub(crate) fn has_commit_by(repository: &Repository, emails: &[String]) -> Result<bool, GitError> {
    if emails.is_empty() {
        return Ok(false);
    }
    for role in ["author", "committer"] {
        let mut arguments: Vec<_> = ["rev-list", "--all", "--max-count=1", "--fixed-strings", "--regexp-ignore-case"]
            .map(str::to_owned)
            .to_vec();
        arguments.extend(emails.iter().map(|email| format!("--{role}=<{email}>")));
        if !ask(repository, &arguments)?.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether a tracked file differs from the last commit in any checkout. An edit in one of them is
/// enough, also when another can't be read.
pub(crate) fn has_edits(repository: &Repository) -> Result<bool, GitError> {
    let answers: Vec<_> = repository.checkouts.iter().map(is_edited).collect();
    if answers.iter().any(|answer| matches!(answer, Ok(true))) {
        return Ok(true);
    }
    answers.into_iter().find(Result::is_err).unwrap_or(Ok(false))
}

fn is_edited(checkout: &Checkout) -> Result<bool, GitError> {
    if has_split_index(&checkout.git_folder)? {
        return Err(GitError::SplitIndex);
    }
    let ask = |settings: &[_], arguments: &[_]| git(&checkout.path, Some(&checkout.git_folder), settings, arguments);
    let output = ask(&[], &["config", "--list", "-z"])?;
    // A filter is a program that `git status` would run, and Git LFS writes files when it does.
    let filters = entries(&output).filter(|(key, _)| key.starts_with("filter."));
    let mut settings: Vec<_> =
        filters.map(|(key, _)| (key.to_owned(), if key.ends_with(".required") { "false" } else { "" })).collect();
    settings.push(("core.fsmonitor".to_owned(), "false"));
    settings.push(("core.hooksPath".to_owned(), "/dev/null"));

    let status = ["status", "--porcelain", "--untracked-files=no", "--ignore-submodules=dirty"];
    Ok(!ask(&settings, &status)?.is_empty())
}

/// Whether the index only has changes to a shared one. Git leaves old shared files behind for a while,
/// so having such a file says nothing. A split index names its file in an extension called `link`.
fn has_split_index(git_folder: &Path) -> io::Result<bool> {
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

fn ask<S: AsRef<OsStr>>(repository: &Repository, arguments: &[S]) -> Result<String, GitError> {
    git(&repository.git_folder, Some(&repository.git_folder), &[], arguments)
}
