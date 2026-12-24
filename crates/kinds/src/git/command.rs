//! Questions only Git can answer. None of them changes a repository or runs a program it names.

use std::{
    collections::BTreeSet,
    env,
    ffi::{OsStr, OsString},
    io,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use reclaim_core::{Disk, read_start, text};

use super::{
    index::has_index,
    process::run,
    repository::{Checkout, Repository},
};

/// Why Git gave no answer.
#[derive(Debug, thiserror::Error)]
pub(crate) enum GitError {
    #[error(transparent)]
    System(#[from] io::Error),
    #[error("{0}")]
    Failed(String),
    /// The app didn't go on asking, and this says why.
    #[error("{0}")]
    Stopped(&'static str),
    #[error("its index can't be read")]
    DamagedIndex,
    #[error("Git would change it by reading its index, which is split or sparse")]
    UnsafeIndex,
}

/// Fails once the scan is stopped. Nobody sees what it finds after that, and the user waits for it to end. So whatever
/// can take long asks this again and again.
pub(crate) fn go_on(disk: &Disk) -> Result<(), GitError> {
    if disk.is_cancelled() { Err(GitError::Stopped("the scan was stopped")) } else { Ok(()) }
}

/// Says that a question has no answer and why, on one line.
pub(crate) fn no_answer(question: &str, error: &GitError) -> String {
    if let GitError::Stopped(reason) = error {
        return format!("The app didn't find out {question}, because {reason}");
    }
    let error = error.to_string();
    // Git repeats names, and those can have anything in them.
    let error = text(Path::new(error.lines().next().unwrap_or("it gave no reason")));
    format!("Git couldn't say {question}: {error}")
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
    answer(prepare(folder, git_folder, settings).args(arguments), Vec::new())
}

/// Runs Git with this input and returns what it printed.
pub(crate) fn answer(command: &mut Command, input: Vec<u8>) -> Result<Vec<u8>, GitError> {
    let output = run(command, input, LIMIT)?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(GitError::Failed(String::from_utf8_lossy(&output.stderr).trim().to_owned()))
    }
}

/// How long Git can take for one question. A large checkout on a slow disk needs a while.
pub(crate) const LIMIT: Duration = Duration::from_secs(120);

/// Git for a folder, as [`git`] runs it, without a question.
pub(crate) fn prepare(folder: &Path, git_folder: Option<&Path>, settings: &[(String, &str)]) -> Command {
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
    command.current_dir(folder);
    command
}

/// Keys and values as `git config --list -z` prints them. A key can be there without a value.
pub(crate) fn entries(output: &[u8]) -> Vec<(String, OsString)> {
    let entry = |entry: &[u8]| {
        let mut fields = entry.splitn(2, |byte| *byte == b'\n').map(OsStr::from_bytes);
        let key = fields.next().unwrap_or_default().to_string_lossy().into_owned();
        (key, fields.next().unwrap_or_default().to_owned())
    };
    output.split(|byte| *byte == 0).map(entry).collect()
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
            if value.is_empty() {
                continue;
            }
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

/// What a repository says about others.
pub(crate) struct Remotes {
    /// The path of the one that Git cloned.
    pub(crate) original: Option<OsString>,
    /// Whether Git fetches from a network or pushes to one.
    pub(crate) are_on_a_network: bool,
}

/// Git's answer has the addresses that it uses, and the configuration can have others for them.
pub(crate) fn remotes(repository: &Repository) -> Result<Remotes, GitError> {
    let output = ask(repository, &["remote", "--verbose"])?;
    let (mut has_origin, mut are_on_a_network) = (false, false);
    // A name, a tab, an address and `(fetch)` or `(push)`. After the tab can also be nothing.
    for line in output.split(|byte| *byte == b'\n') {
        let Some(tab) = line.iter().position(|byte| *byte == b'\t') else { continue };
        has_origin |= line.starts_with(b"origin\t") && line.windows(8).any(|bytes| bytes == b" (fetch)");
        are_on_a_network |= !is_path(&line[tab + 1..]);
    }
    // The log starts with how the repository came to be. A bare one has no log, and an old log can be cut.
    // Git calls what it cloned `origin`, so that is the next best answer.
    let log = read_start(&repository.git_folder.join("logs/HEAD")).unwrap_or_default();
    let first = log.split(|byte| *byte == b'\n').next().unwrap_or_default();
    let message = first.splitn(2, |byte| *byte == b'\t').nth(1).unwrap_or_default();
    let original = if let Some(address) = message.strip_prefix(b"clone: from ") {
        Some(address.to_vec())
    } else if has_origin && !message.starts_with(b"commit (initial)") {
        let address = ask(repository, &["remote", "get-url", "origin"])?;
        Some(address.strip_suffix(b"\n").unwrap_or(&address).to_vec())
    } else {
        None
    };
    let original = original.filter(|address| is_path(address)).map(OsString::from_vec);
    Ok(Remotes { original, are_on_a_network })
}

/// Git reads `host:path` as a place on a network, unless a slash comes before the colon.
fn is_path(address: &[u8]) -> bool {
    address.starts_with(b"file://") || !address.iter().take_while(|byte| **byte != b'/').any(|byte| *byte == b':')
}

/// Where an address that is a path leads from a folder.
pub(crate) fn resolve(address: &OsStr, folder: &Path) -> PathBuf {
    let Some(address) = address.as_bytes().strip_prefix(b"file://") else { return folder.join(address) };
    // The path follows the name of this computer, which is usually left out.
    let start = address.iter().position(|byte| *byte == b'/').unwrap_or_default();
    let mut rest = &address[start..];
    let mut path = Vec::new();
    while let [byte, others @ ..] = rest {
        let escaped = match rest {
            [b'%', code @ ..] => code.get(..2).filter(|code| code.iter().all(u8::is_ascii_hexdigit)),
            _ => None,
        };
        let escaped = escaped.and_then(|code| u8::from_str_radix(str::from_utf8(code).ok()?, 16).ok());
        path.push(escaped.unwrap_or(*byte));
        rest = if escaped.is_some() { &others[2..] } else { others };
    }
    PathBuf::from(OsStr::from_bytes(&path))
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
pub(crate) fn has_submodule(checkout: &Checkout, folder: &Path) -> Result<bool, GitError> {
    let list = checkout.path.join(".gitmodules");
    if !list.symlink_metadata().is_ok_and(|metadata| metadata.is_file()) {
        return Ok(false);
    }
    let arguments = ["config".as_ref(), "--file".as_ref(), list.as_os_str(), "--list".as_ref(), "-z".as_ref()];
    // In the checkout, Git would read the repository's settings first, and those can be broken.
    let names = entries(&git(Path::new("/"), None, &[], &arguments)?);
    let path = folder.strip_prefix(&checkout.path).unwrap_or(folder).as_os_str();
    let is_its_path = |key: &str| key.starts_with("submodule.") && key.ends_with(".path");
    if !names.iter().any(|(key, value)| is_its_path(key) && value == path) {
        return Ok(false);
    }

    // The list can still name one that is gone. If the index can't be asked, the name has to do.
    let arguments = ["--literal-pathspecs", "ls-files", "--stage", "-z", "--"].map(OsStr::new);
    let ask = || git(&checkout.path, Some(&checkout.git_folder), &[], &[&arguments, [path].as_slice()].concat());
    let Ok(output) = has_index(checkout).and_then(|_| ask()) else { return Ok(true) };
    // Git also lists what is inside the folder. A tab comes before the path.
    let is_folder = |entry: &[u8]| entry.splitn(2, |byte| *byte == b'\t').nth(1) == Some(path.as_bytes());
    Ok(output.split(|byte| *byte == 0).any(|entry| entry.starts_with(b"160000 ") && is_folder(entry)))
}

/// Asks a repository and none of its checkouts.
pub(crate) fn ask<S: AsRef<OsStr>>(repository: &Repository, arguments: &[S]) -> Result<Vec<u8>, GitError> {
    git(&repository.git_folder, Some(&repository.git_folder), &[], arguments)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_of_a_file_leads_where_git_goes() {
        let resolve = |address: &str| resolve(address.as_ref(), Path::new("/home/ada/app"));
        assert_eq!(resolve("../library"), Path::new("/home/ada/app/../library"));
        assert_eq!(resolve("/srv/100%25"), Path::new("/srv/100%25"));
        assert_eq!(resolve("file:///srv/a%20b%2"), Path::new("/srv/a b%2"));
        assert_eq!(resolve("file://localhost/srv/%C3%A9%+f"), Path::new("/srv/\u{e9}%+f"));
        assert_eq!(
            ["a:b", "a/b:c", "https://a/b", "file:///a"].map(|address| is_path(address.as_bytes())),
            [false, true, false, true]
        );
    }
}
