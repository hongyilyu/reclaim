//! Questions only Git can answer. None of them changes a repository or runs a program it names.

use std::{
    collections::BTreeSet,
    env,
    ffi::{OsStr, OsString},
    io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
};

use reclaim_core::Disk;

use super::repository::Repository;

/// Why Git gave no answer.
#[derive(Debug, thiserror::Error)]
pub(crate) enum GitError {
    #[error(transparent)]
    System(#[from] io::Error),
    #[error("{0}")]
    Failed(String),
    /// See [`super::index::is_safe_to_read`].
    #[error("its index can't be read, or not without a change to the repository")]
    UnsafeIndex,
}

/// Whether one of the answers is yes. One is enough, so a question without an answer only counts when
/// no other answer is yes.
pub(crate) fn any(answers: impl IntoIterator<Item = Result<bool, GitError>>) -> Result<bool, GitError> {
    let mut problem = None;
    for answer in answers {
        match answer {
            Ok(true) => return Ok(true),
            Ok(false) => {}
            Err(error) => problem = problem.or(Some(error)),
        }
    }
    problem.map_or(Ok(false), Err)
}

/// Runs Git in a folder and returns what it printed. With a `git_folder` it asks that repository, as
/// if `folder` was its checkout. `settings` override the repository's own.
pub(crate) fn git<S: AsRef<OsStr>>(
    folder: &Path,
    git_folder: Option<&Path>,
    settings: &[(String, &str)],
    arguments: &[S],
) -> Result<Vec<u8>, GitError> {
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
    // The first two name programs that Git would run. With the third it writes what a sparse index needs.
    let never = [("core.fsmonitor", "false"), ("core.hooksPath", "/dev/null"), ("index.sparse", "false")];
    let settings: Vec<_> = settings.iter().map(|(key, value)| (key.as_str(), *value)).chain(never).collect();
    command.env("GIT_CONFIG_COUNT", settings.len().to_string());
    for (at, (key, value)) in settings.into_iter().enumerate() {
        command.env(format!("GIT_CONFIG_KEY_{at}"), key).env(format!("GIT_CONFIG_VALUE_{at}"), value);
    }

    if let Some(git_folder) = git_folder {
        // A repository can name a checkout of its own that is gone. Git refuses to run without it.
        command.env("GIT_DIR", git_folder).env("GIT_WORK_TREE", folder);
    }

    let output = command.args(arguments).current_dir(folder).output()?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(GitError::Failed(String::from_utf8_lossy(&output.stderr).trim().to_owned()))
    }
}

/// Keys and values as `git config --list -z` prints them.
pub(crate) fn entries(output: &[u8]) -> Vec<(String, OsString)> {
    let entry = |entry: &[u8]| {
        let end = entry.iter().position(|byte| *byte == b'\n')?;
        Some((String::from_utf8_lossy(&entry[..end]).into_owned(), OsStr::from_bytes(&entry[end + 1..]).to_owned()))
    };
    output.split(|byte| *byte == 0).filter_map(entry).collect()
}

pub(crate) fn check_git(folder: &Path) -> Result<(), GitError> {
    git(folder, None, &[], &["version"]).map(drop)
}

/// Every email address the user has set for themselves. A repository can set its own, and a test
/// repository often does, so only the user's configuration counts. Files it includes under a
/// condition count whatever the condition is.
pub(crate) fn identities(disk: &Disk) -> Vec<String> {
    let home = disk.home();
    let mut files = vec![home.join(".gitconfig"), home.join(".config/git/config")];
    let mut read = BTreeSet::new();
    let mut emails = Vec::new();
    while let Some(file) = files.pop() {
        if !file.is_file() || !read.insert(file.clone()) {
            continue;
        }
        let arguments = ["config".as_ref(), "--file".as_ref(), file.as_os_str(), "--list".as_ref(), "-z".as_ref()];
        let output = match git(home, None, &[], &arguments) {
            Ok(output) => output,
            Err(error) => {
                let effect = "so your commits in hidden folders may not be recognized";
                disk.warn(Some(&file), &format!("Git can't read this file, {effect}: {error}"));
                continue;
            }
        };
        for (key, value) in entries(&output) {
            if matches!(key.as_str(), "user.email" | "author.email" | "committer.email") {
                emails.push(value.to_string_lossy().into_owned());
            } else if key == "include.path" || (key.starts_with("includeif.") && key.ends_with(".path")) {
                let path =
                    Path::new(&value).strip_prefix("~").map_or_else(|_| PathBuf::from(&value), |path| home.join(path));
                files.push(file.parent().unwrap_or(home).join(path));
            }
        }
    }
    emails
}

/// The names of a repository's remotes, and where Git fetches from.
pub(crate) fn remotes(repository: &Repository) -> Result<Vec<(String, String)>, GitError> {
    let output = ask(repository, &["remote", "--verbose"])?;
    let remote = |line: &str| {
        let (name, url) = line.split_once('\t')?;
        Some((name.to_owned(), url.rsplit_once(" (fetch)")?.0.to_owned()))
    };
    Ok(String::from_utf8_lossy(&output).lines().filter_map(remote).collect())
}

/// Whether anything in the repository was written or committed by one of these people.
pub(crate) fn has_commit_by(repository: &Repository, emails: &[String]) -> Result<bool, GitError> {
    if emails.is_empty() {
        return Ok(false);
    }
    any(["author", "committer"].into_iter().map(|role| {
        let mut arguments: Vec<_> = ["rev-list", "--all", "--max-count=1", "--fixed-strings", "--regexp-ignore-case"]
            .map(str::to_owned)
            .to_vec();
        arguments.extend(emails.iter().map(|email| format!("--{role}=<{email}>")));
        Ok(!ask(repository, &arguments)?.is_empty())
    }))
}

/// Whether a checkout has the repository in this folder as a submodule. That one can have its own `.git`
/// folder, as it does if it was cloned before it was added.
pub(crate) fn has_submodule(checkout: &Path, folder: &Path) -> Result<bool, GitError> {
    let list = checkout.join(".gitmodules");
    if !list.symlink_metadata().is_ok_and(|metadata| metadata.is_file()) {
        return Ok(false);
    }
    let arguments = ["config".as_ref(), "--file".as_ref(), list.as_os_str(), "--list".as_ref(), "-z".as_ref()];
    let output = git(checkout, None, &[], &arguments)?;
    let is_path = |key: &str| key.starts_with("submodule.") && key.ends_with(".path");
    let is_folder = |path: &OsStr| folder.strip_prefix(checkout).is_ok_and(|folder| folder == path);
    Ok(entries(&output).iter().any(|(key, value)| is_path(key) && is_folder(value)))
}

fn ask<S: AsRef<OsStr>>(repository: &Repository, arguments: &[S]) -> Result<Vec<u8>, GitError> {
    git(&repository.git_folder, Some(&repository.git_folder), &[], arguments)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two names can look the same as text.
    #[test]
    fn a_submodule_is_known_by_the_bytes_of_its_name() -> Result<(), GitError> {
        let folder = tempfile::tempdir()?;
        std::fs::write(folder.path().join(".gitmodules"), "[submodule \"one\"]\n\tpath = name-\u{fffd}\n")?;
        let is_submodule = |name: &[u8]| has_submodule(folder.path(), &folder.path().join(OsStr::from_bytes(name)));
        assert!(is_submodule("name-\u{fffd}".as_bytes())?);
        assert!(!is_submodule(b"name-\xff")?);
        Ok(())
    }
}
