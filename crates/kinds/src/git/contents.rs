//! Finds out what removing a worktree would lose.

use std::{
    collections::HashMap,
    ffi::OsStr,
    fs::{self, Metadata},
    io,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
};

use reclaim_core::{Disk, read_file, read_start, text};

use super::{
    command::{GitError, answer, git, go_on, no_answer, prepare},
    edits::{has_marked_files, shows_changes, without_filters},
    index::has_index,
    objects::{path, quoted},
    repository::{Checkout, is_git_folder},
};
use crate::language::is_tagged_as_cache;

/// What someone began in a checkout and hasn't finished, by the file that Git keeps for it.
const UNFINISHED: [&str; 7] =
    ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "BISECT_LOG", "rebase-merge", "rebase-apply", "sequencer"];

/// Everything that is quick to find out, in words for the user.
pub(crate) fn known_losses(worktree: &Checkout) -> Vec<String> {
    let own = |name: &str| worktree.git_folder.join(name);
    let mut losses = Vec::new();
    if !is_missing(&own("locked")) {
        let reason = read_start(&own("locked")).unwrap_or_default();
        let reason = text(path(reason.trim_ascii()));
        losses.push(if reason.is_empty() { "It is locked".to_owned() } else { format!("It is locked: {reason}") });
    }
    if !is_where_git_expects(worktree) {
        losses.push("It was moved, and Git doesn't know where it is now".to_owned());
    }
    if UNFINISHED.iter().any(|name| !is_missing(&own(name))) {
        losses.push("A merge, a rebase or something similar isn't finished in it".to_owned());
    }
    if !is_missing(&own("modules")) {
        losses.push("The history of a submodule is stored in it".to_owned());
    }
    match shows_changes(worktree).and_then(|has_changes| Ok((has_changes, has_marked_files(worktree)?))) {
        Ok((has_changes, has_marked_files)) => {
            losses.extend(has_changes.then(|| "It has changes that aren't committed".to_owned()));
            losses.extend(has_marked_files.then(|| "Git was told to ignore changes to some of its files".to_owned()));
        }
        Err(error) => losses.push(no_answer("whether it has changes", &error)),
    }
    losses
}

/// Whether there is certainly nothing here. Something that can't be looked at could be anything.
fn is_missing(path: &Path) -> bool {
    path.symlink_metadata().is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
}

/// Whether the worktree and the repository name each other (trap 2).
fn is_where_git_expects(worktree: &Checkout) -> bool {
    let expected = read_file(&worktree.git_folder.join("gitdir"))
        .and_then(|link| worktree.git_folder.join(path(link.strip_suffix(b"\n")?)).canonicalize().ok());
    expected.is_some() && expected == worktree.path.join(".git").canonicalize().ok()
}

/// What Git has of a worktree: each file with its mode and the id of its content.
fn tracked_files(worktree: &Checkout) -> Result<HashMap<PathBuf, String>, GitError> {
    // Git changes the repository when it reads some indexes (trap 20).
    has_index(worktree)?;
    let list = git(&worktree.path, Some(&worktree.git_folder), &[], &["ls-files", "--stage", "-z"])?;
    let mut tracked = HashMap::new();
    for entry in list.split(|byte| *byte == 0) {
        // `100644 <id> 0`, a tab and the path.
        let Some(tab) = entry.iter().position(|byte| *byte == b'\t') else { continue };
        let details = String::from_utf8_lossy(&entry[..tab]).into_owned();
        tracked.insert(path(&entry[tab + 1..]).to_path_buf(), details);
    }
    Ok(tracked)
}

/// Goes through all of a worktree and finds what Git doesn't have. `main` is the main checkout.
///
/// `git status` isn't enough for this. It says nothing about ignored files or about a repository inside a
/// tracked folder, and a folder that it can't read is no error (traps 4 and 5).
pub(crate) fn hidden_losses(
    worktree: &Checkout,
    main: Option<&Checkout>,
    disk: &Disk,
) -> Result<Vec<String>, GitError> {
    go_on(disk)?;
    let tracked = tracked_files(worktree)?;
    let device = fs::symlink_metadata(&worktree.path)?.dev();
    let mut found = Found::default();
    let mut folders = vec![(worktree.path.clone(), false)];
    while let Some((folder, grows_back)) = folders.pop() {
        go_on(disk)?;
        let is_inner = folder != worktree.path;
        if is_inner && (is_git_folder(&folder) || folder.join(".git").symlink_metadata().is_ok()) {
            found.repositories.push(folder);
            continue;
        }
        let grows_back = grows_back || (is_inner && grows_back_in(worktree, &folder));
        let Ok(entries) = fs::read_dir(&folder) else {
            found.unreadable.push(folder);
            continue;
        };
        for entry in entries {
            go_on(disk)?;
            let Ok((path, metadata)) = entry.and_then(|entry| Ok((entry.path(), entry.metadata()?))) else {
                found.unreadable.push(folder.clone());
                continue;
            };
            if metadata.is_dir() {
                if metadata.dev() == device {
                    folders.push((path, grows_back));
                } else {
                    found.unreadable.push(path);
                }
                continue;
            }
            let relative = path.strip_prefix(&worktree.path).unwrap_or(&path);
            let is_its_own = relative == Path::new(".git");
            // Removing a link leaves what it leads to.
            let is_kept = grows_back || is_its_own || metadata.is_symlink() || tracked.contains_key(relative);
            if !is_kept && !main.is_some_and(|main| has_copy(main, relative, &path, &metadata)) {
                found.files.push(path);
            }
        }
    }

    let mut losses = Vec::new();
    let name = |paths: &[PathBuf]| names(paths, &worktree.path);
    if !found.repositories.is_empty() {
        losses.push(format!("Another repository or worktree is inside: {}", name(&found.repositories)));
    }
    if !found.unreadable.is_empty() {
        losses.push(format!("Something inside couldn't be read: {}", name(&found.unreadable)));
    }
    if !found.files.is_empty() {
        losses.push(format!("Git doesn't have these files: {}", name(&found.files)));
    }
    Ok(losses)
}

/// What Git has otherwise although it shows no change, as with a filter that leaves out content (trap 26). This
/// reads every file that Git has, so it is only worth it if nothing else speaks against clearing the worktree.
pub(crate) fn hidden_edits(worktree: &Checkout, disk: &Disk) -> Result<Option<String>, GitError> {
    go_on(disk)?;
    let different = different_files(worktree, &tracked_files(worktree)?)?;
    let names = || names(&different, &worktree.path);
    Ok((!different.is_empty())
        .then(|| format!("Git shows no change here, but these files aren't as Git has them: {}", names())))
}

/// Whether a tool made this folder and makes it again. A name alone proves nothing (trap 5).
fn grows_back_in(checkout: &Checkout, folder: &Path) -> bool {
    is_tagged_as_cache(folder) || checkout.build_output.values().flatten().any(|output| output == folder)
}

#[derive(Default)]
struct Found {
    repositories: Vec<PathBuf>,
    unreadable: Vec<PathBuf>,
    /// Neither tracked, nor something that grows back, nor a copy.
    files: Vec<PathBuf>,
}

/// Whether the main checkout has the same file, as it does when a tool copied an `.env` into the
/// worktree. The copy has to be a file of its own (trap 25), in a place that nothing else would clear.
fn has_copy(main: &Checkout, relative: &Path, file: &Path, metadata: &Metadata) -> bool {
    /// Settings are small, and larger files take a while to compare.
    const LARGEST: u64 = 1 << 20;
    let copy = main.path.join(relative);
    let is_reached_by_a_link =
        || copy.canonicalize().ok() != main.path.canonicalize().ok().map(|main| main.join(relative));
    let mut folders = copy.ancestors().skip(1).take_while(|folder| *folder != main.path);
    let can_be_cleared = |folder: &Path| {
        folder.join(".git").symlink_metadata().is_ok() || is_git_folder(folder) || grows_back_in(main, folder)
    };
    metadata.len() <= LARGEST
        && !is_reached_by_a_link()
        && !folders.any(can_be_cleared)
        && read_file(file).is_some_and(|content| read_file(&copy) == Some(content))
}

/// Tracked files that aren't what Git has, although it shows no change. Git can be told to look away, and
/// then it doesn't say that someone made a file executable either.
fn different_files(worktree: &Checkout, tracked: &HashMap<PathBuf, String>) -> Result<Vec<PathBuf>, GitError> {
    let is_file = |file: &Path| match worktree.path.join(file).symlink_metadata() {
        // A sparse checkout leaves files out. Git reports any other that is missing.
        Err(error) => error.kind() != io::ErrorKind::NotFound,
        Ok(metadata) => !metadata.is_symlink(),
    };
    let files: Vec<_> = tracked.iter().filter(|(file, details)| details.starts_with("100") && is_file(file)).collect();
    let input = files.iter().flat_map(|(file, _)| [quoted(file.as_os_str().as_bytes()), b"\n".to_vec()].concat());
    let mut command = prepare(&worktree.path, Some(&worktree.git_folder), &without_filters(worktree)?);
    let output = answer(command.args(["hash-object", "--stdin-paths"].map(OsStr::new)), input.collect())?;
    let output = String::from_utf8_lossy(&output);
    if output.lines().count() != files.len() {
        return Err(GitError::Failed("it didn't look at every file".to_owned()));
    }
    let mut different = Vec::new();
    for ((file, details), id) in files.iter().zip(output.lines()) {
        let file = worktree.path.join(file);
        let is_executable = file.symlink_metadata()?.mode() & 0o100 != 0;
        if details.split(' ').nth(1) != Some(id) || details.starts_with("100755") != is_executable {
            different.push(file);
        }
    }
    Ok(different)
}

/// Some of these paths, relative to a folder.
fn names(paths: &[PathBuf], folder: &Path) -> String {
    let mut names: Vec<_> = paths.iter().map(|path| text(path.strip_prefix(folder).unwrap_or(path))).collect();
    names.sort_unstable();
    names.dedup();
    match names.len() {
        0..=3 => names.join(", "),
        count => format!("{} and {} more", names[..3].join(", "), count - 3),
    }
}
