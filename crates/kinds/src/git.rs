//! Git projects. This version finds them and says what belongs to them. It doesn't judge what is
//! merged.

mod command;
mod repository;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use rayon::prelude::*;
use reclaim_core::{Disk, Finding, Kind, Part, Rank, Unit, text};

use crate::language::{TOOL_SIGNS, cache_folders, find_build_output, find_tool_folders, is_tagged_as_cache, signs};
use command::{GitError, has_commit_by, has_edits, identities, remotes};
use repository::{Repository, find_repositories};

pub(crate) struct GitProjects;

impl Kind for GitProjects {
    fn name(&self) -> &'static str {
        "Git projects"
    }

    fn looks_for(&self) -> Vec<&'static str> {
        [&[".git", "HEAD"], signs().as_slice(), TOOL_SIGNS].concat()
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        let identities = identities(disk.home())
            .inspect_err(|error| {
                let effect = "so no repository in a hidden folder is shown as a project";
                disk.warn(None, &format!("Git couldn't say who you are, {effect}: {error}"));
            })
            .ok();
        // Cargo keeps repositories in its cache, and they can hold commits by the user.
        let caches = cache_folders(disk);
        let is_cached = |repository: &Repository| caches.iter().any(|cache| repository.git_folder.starts_with(cache));
        let (mut projects, others): (Vec<_>, Vec<_>) =
            find_repositories(disk).into_par_iter().partition(|repository| {
                !disk.is_cancelled() && !is_cached(repository) && is_project(repository, identities.as_deref(), disk)
            });

        divide_build_output(&mut projects, &others, disk);
        // What is in no project can be a large folder, and its name is the one from outside.
        let repositories = others.iter().flat_map(Repository::folders);
        repositories.chain(find_tool_folders(disk)).for_each(|folder| disk.keep_whole(folder.to_path_buf()));
        projects.into_iter().map(unit).collect()
    }
}

/// Decision 31. A repository in a hidden folder or in a cache is most likely a program's own. Without
/// `identities` nothing can show that it isn't.
fn is_project(repository: &Repository, identities: Option<&[String]>, disk: &Disk) -> bool {
    let place = repository.place();
    let is_hidden =
        place.ancestors().skip(1).filter_map(Path::file_name).any(|name| name.as_encoded_bytes().starts_with(b"."));
    if !is_hidden && !place.ancestors().any(is_tagged_as_cache) {
        return true;
    }
    let Some(identities) = identities else { return false };
    let holds_own_work = || {
        let remotes = remotes(repository)?;
        let on_a_network = remotes.iter().any(|url| !is_on_this_disk(url));
        if !remotes.is_empty() && !on_a_network {
            return Ok(false);
        }
        Ok(has_commit_by(repository, identities)? || (on_a_network && has_edits(repository)?))
    };
    holds_own_work().unwrap_or_else(|error: GitError| {
        disk.warn(
            Some(place),
            &format!("This repository couldn't be checked, so it isn't shown as a project: {error}"),
        );
        false
    })
}

/// Git reads `host:path` as a place on a network, unless a slash comes before the colon.
fn is_on_this_disk(url: &str) -> bool {
    url.starts_with("file://") || url.split_once(':').is_none_or(|(host, _)| host.contains('/'))
}

/// Gives each folder of build output to the checkout directly around it. If there is none, nothing owns
/// it. A repository inside build output isn't part of that output, so one that is no project itself is
/// set apart.
fn divide_build_output(projects: &mut [Repository], others: &[Repository], disk: &Disk) {
    enum Place {
        Checkout(usize, usize),
        /// A Git folder, or a repository that is no project. Build output in it isn't the project's.
        Boundary,
        BuildOutput(&'static str),
    }
    let mut places = Vec::new();
    for (project_at, project) in projects.iter().enumerate() {
        for (checkout_at, checkout) in project.checkouts.iter().enumerate() {
            places.push((checkout.path.clone(), Place::Checkout(project_at, checkout_at)));
        }
    }
    let git_folders = projects.iter().map(|project| project.git_folder.as_path());
    let boundaries = git_folders.chain(others.iter().flat_map(Repository::folders));
    places.extend(boundaries.map(|folder| (folder.to_path_buf(), Place::Boundary)));
    // A repository is never build output, whatever its folder is called.
    let git_folders: HashSet<_> =
        projects.iter().chain(others).map(|repository| repository.git_folder.clone()).collect();
    let is_repository =
        |folder: &PathBuf| git_folders.contains(folder) || folder.join(".git").symlink_metadata().is_ok();
    let build_output = find_build_output(disk).into_iter().filter(|(folder, _)| !is_repository(folder));
    places.extend(build_output.map(|(folder, language)| (folder, Place::BuildOutput(language))));
    // This puts a folder before everything inside it.
    places.sort_by(|a, b| a.0.cmp(&b.0));

    let mut around: HashMap<PathBuf, Place> = HashMap::new();
    for (folder, place) in places {
        let outer = folder.ancestors().skip(1).find_map(|folder| around.get(folder));
        match (&place, outer) {
            (Place::Boundary, Some(Place::BuildOutput(_))) => disk.set_apart(folder.clone()),
            (Place::Checkout(..) | Place::Boundary, _) => {}
            (Place::BuildOutput(language), Some(Place::Checkout(project_at, checkout_at))) => {
                let checkout = &mut projects[*project_at].checkouts[*checkout_at];
                checkout.build_output.entry(language).or_default().push(folder.clone());
            }
            (Place::BuildOutput(_), _) => continue,
        }
        around.insert(folder, place);
    }
}

fn unit(project: Repository) -> Unit {
    let place = project.place().to_path_buf();
    // The place depends on what was scanned, and this doesn't.
    let key = text(&project.git_folder);
    let name = |path: &Path| text(path.file_name().map_or(path, Path::new));
    let part = |key, name, paths, finding| Part { key, name, rank: Rank::Project, paths, finding };

    let mut parts = vec![part("history".to_owned(), "History".to_owned(), vec![project.git_folder], None)];
    for checkout in project.checkouts {
        let path = text(&checkout.path);
        let title = if checkout.is_linked { name(&checkout.path) } else { "Main checkout".to_owned() };
        parts.push(part(format!("worktree:{path}"), title.clone(), vec![checkout.path], None));
        parts.extend(checkout.build_output.into_iter().map(|(language, folders)| {
            let title = format!("{language} build output in {title}");
            part(format!("build:{language}:{path}"), title, folders, Some(Finding::GrowsBack))
        }));
    }
    Unit { key, name: name(&place), place: Some(place), parts }
}
