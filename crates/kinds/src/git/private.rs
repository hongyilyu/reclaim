//! Reads what Git keeps for one worktree alone. All of it goes away with the worktree (64).

use std::{
    collections::HashSet,
    fs, io,
    os::unix::fs::FileTypeExt,
    path::{Path, PathBuf},
};

use reclaim_core::text;

use super::{
    log::{Log, id, read_if_there},
    repository::Checkout,
};

/// Files in a worktree's Git folder that hold paths, the files it has, or words. What the index has is
/// compared with the files, and a message can have the number of any commit in it.
const OTHERS: [&str; 5] = ["index", "gitdir", "commondir", "config.worktree", "COMMIT_EDITMSG"];

/// Everything that Git's own files for this worktree name: its refs, its logs, and all that Git writes down
/// about something someone did. A newer Git can have more of them, so only the ones above are left out. If
/// one of them can't be read or isn't what it should be, that is the reason why the app doesn't know.
pub(crate) fn named_by(worktree: &Checkout) -> Result<HashSet<String>, String> {
    let mut named = HashSet::new();
    for file in files(&worktree.git_folder).map_err(|error| error.to_string())? {
        let relative = file.strip_prefix(&worktree.git_folder).unwrap_or(&file);
        if relative.starts_with("logs") {
            let log = Log::read(&file).unwrap_or_default();
            named.extend(log.commits().map(str::to_owned));
            if let Some(problem) = log.problem {
                return Err(problem);
            }
            continue;
        }
        let content = read_if_there(&file).map_err(|error| error.to_string())?.unwrap_or_default();
        if relative.starts_with("refs") && id(content.trim_ascii()).is_none() {
            return Err(format!("{} doesn't name a commit", text(&file)));
        }
        named.extend(content.split(|byte| !byte.is_ascii_alphanumeric()).filter_map(id));
    }
    Ok(named)
}

fn files(git_folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut folders = vec![git_folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            // The history of a submodule is known to be a loss (3).
            let is_other = folder == git_folder
                && (entry.file_name() == "modules" || OTHERS.iter().any(|name| entry.file_name() == *name));
            // Git's own watcher for changes keeps a socket here, and that has no content. The Finder writes how it
            // shows a folder.
            if is_other || kind.is_socket() || entry.file_name() == ".DS_Store" {
                continue;
            }
            if kind.is_dir() {
                folders.push(entry.path());
            } else {
                files.push(entry.path());
            }
        }
    }
    Ok(files)
}
