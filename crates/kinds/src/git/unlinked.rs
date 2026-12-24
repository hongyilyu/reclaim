//! Worktrees and repositories that lost each other.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use reclaim_core::{Disk, Finding, Part, Rank, Unit, text};

use super::{
    WORKTREE,
    command::go_on,
    log::Log,
    repository::{Repository, git_folder_of, read_path},
    used::last_change,
};

/// Worktrees that a repository still lists, but that aren't where it says. They have no folder, because
/// what Git keeps about them is part of the history (trap 6).
pub(crate) fn missing_worktrees(project: &Repository) -> Vec<Part> {
    let Ok(entries) = fs::read_dir(project.git_folder.join("worktrees")) else { return Vec::new() };
    let mut parts = Vec::new();
    for own in entries.flatten().filter_map(|entry| entry.path().canonicalize().ok()) {
        // A worktree that was moved is known from its own side.
        if project.checkouts.iter().any(|checkout| checkout.git_folder == own) {
            continue;
        }
        let Some(link) = read_path(&own.join("gitdir"), b"").map(|link| own.join(link)) else { continue };
        if git_folder_of(&link).as_ref() == Some(&own) {
            // It is there, and only outside of what was scanned.
            continue;
        }
        let place = link.parent().unwrap_or(&link);
        let problem = match place.symlink_metadata() {
            Ok(_) => format!("What is at {} now isn't this worktree", text(place)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => format!(
                "There is nothing at {}. It may have been moved, or be on a drive that isn't connected",
                text(place)
            ),
            Err(error) => format!("{} couldn't be read: {error}", text(place)),
        };
        let effect = "Forgetting it also deletes what was only staged there and the log of its commits. A commit that only that log names can be lost with it".to_owned();
        parts.push(Part {
            key: format!("missing:{}", text(own.file_name().map_or(&own, Path::new))),
            name: format!("{} (missing)", name(place)),
            what: WORKTREE,
            evidence: None,
            rank: Rank::Project,
            paths: Vec::new(),
            last_used: Log::read(&own.join("logs/HEAD")).and_then(|log| log.last_used()),
            finding: Some(Finding::YourCall(vec![problem, effect])),
        });
    }
    parts.sort_by(|a, b| a.key.cmp(&b.key));
    parts
}

/// Worktrees whose repository is gone, each as a unit of its own. `owned` are the folders where whatever
/// is inside belongs to something else (40), such as the checkouts of projects and package caches.
pub(crate) fn lone_worktrees<'a>(disk: &'a Disk, owned: &'a [PathBuf]) -> impl Iterator<Item = Unit> + 'a {
    disk.named(".git").iter().filter_map(move |dot_git| {
        go_on(disk).ok()?;
        let place = dot_git.parent()?;
        if dot_git.is_dir() || git_folder_of(dot_git).is_some() || owned.iter().any(|owner| place.starts_with(owner)) {
            return None;
        }
        let link = place.join(read_path(dot_git, b"gitdir: ")?);
        let worktrees = link.parent().filter(|folder| folder.ends_with("worktrees"))?;
        let repository = worktrees.parent()?;
        let problem = if repository.is_dir() {
            format!("The repository at {} doesn't know it anymore", text(repository))
        } else {
            format!("Its repository isn't at {}", text(repository))
        };
        let effect = "Without it, Git can't tell what was changed here".to_owned();
        let part = Part {
            key: format!("worktree:{}", text(place)),
            name: name(place),
            what: WORKTREE,
            evidence: None,
            rank: Rank::Project,
            paths: vec![place.to_path_buf()],
            last_used: last_change(place),
            finding: Some(Finding::YourCall(vec![problem, effect])),
        };
        Some(Unit { key: text(place), name: name(place), place: Some(place.to_path_buf()), parts: vec![part] })
    })
}

fn name(folder: &Path) -> String {
    text(folder.file_name().map_or(folder, Path::new))
}
