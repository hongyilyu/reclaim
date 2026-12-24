//! Git projects. This version finds them and says what belongs to them. It doesn't judge what is
//! merged.

mod command;
mod repository;

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

use rayon::prelude::*;
use reclaim_core::{Disk, Finding, Kind, Part, Rank, Unit, text};

use crate::language::{TOOL_SIGNS, cache_folders, find_build_output, find_tool_folders, is_tagged_as_cache, signs};
use command::{GitError, check_git, has_commit_by, has_edits, identities, remotes};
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
        // Without Git this fails once, and not again for each repository.
        let identities = match check_git(disk.home()) {
            Ok(()) => Some(identities(disk)),
            Err(error) => {
                let effect = "so no repository in a hidden folder is shown as a project";
                disk.warn(None, &format!("Git doesn't run, {effect}: {error}"));
                None
            }
        };
        // Cargo keeps repositories in its cache, and they can hold commits by the user.
        let caches = cache_folders(disk);
        let is_cached = |repository: &Repository| caches.iter().any(|cache| repository.git_folder.starts_with(cache));
        let (mut projects, others): (Vec<_>, Vec<_>) =
            find_repositories(disk).into_par_iter().partition(|repository| {
                !disk.is_cancelled() && !is_cached(repository) && is_project(repository, identities.as_deref(), disk)
            });

        divide_checkouts(&mut projects, &others, disk);
        // What is in no project can be a large folder, and its name is the one from outside.
        let repositories = others.iter().flat_map(Repository::folders);
        repositories.chain(find_tool_folders(disk)).for_each(|folder| disk.keep_whole(folder.to_path_buf()));
        projects.into_iter().map(unit).collect()
    }
}

/// Decision 31. A repository in a hidden folder or in a cache is most likely a program's own. Without
/// `identities` nothing can show that it isn't, because Git doesn't run.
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
        // One proof is enough, and what Git can't say about the other doesn't change that.
        let committed = has_commit_by(repository, identities);
        if matches!(committed, Ok(true)) || !on_a_network {
            return committed;
        }
        let edited = has_edits(repository);
        if matches!(edited, Ok(true)) { edited } else { committed.and(edited) }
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

/// Decides what the projects' checkouts own, and what of that is build output. A repository that is no
/// project claims nothing, so it belongs to the checkout around it (40). Build output is a part of its
/// own, but nothing with a `.git` entry is, because clearing the output would take it along.
///
/// If such repositories should be nobody's instead, as 31 alone would have it, this is the place: set
/// apart what is [`Place::Foreign`] with a checkout around it.
fn divide_checkouts(projects: &mut [Repository], others: &[Repository], disk: &Disk) {
    enum Place {
        BuildOutput(&'static str),
        /// A submodule, or a worktree whose repository is gone or in a cache.
        DotGit,
        /// A repository that is no project.
        Foreign,
        /// Of a project.
        GitFolder,
        /// By the numbers of the project and the checkout.
        Checkout(usize, usize),
    }
    // Later ones replace earlier ones, so a repository is never build output, whatever it is called.
    let mut places: BTreeMap<PathBuf, Place> = BTreeMap::new();
    places.extend(find_build_output(disk).into_iter().map(|(folder, language)| (folder, Place::BuildOutput(language))));
    let dot_gits = disk.named(".git").iter().filter_map(|dot_git| dot_git.parent());
    places.extend(dot_gits.map(|folder| (folder.to_path_buf(), Place::DotGit)));
    places.extend(others.iter().flat_map(Repository::folders).map(|folder| (folder.to_path_buf(), Place::Foreign)));
    places.extend(projects.iter().map(|project| (project.git_folder.clone(), Place::GitFolder)));
    for (project_at, project) in projects.iter().enumerate() {
        for (checkout_at, checkout) in project.checkouts.iter().enumerate() {
            places.insert(checkout.path.clone(), Place::Checkout(project_at, checkout_at));
        }
    }

    #[derive(Clone, Copy)]
    enum Around {
        Checkout(usize, usize),
        /// Of this checkout.
        BuildOutput(usize, usize),
        /// Build output in here isn't the project's.
        Boundary,
    }
    let mut known: HashMap<PathBuf, Around> = HashMap::new();
    // A folder comes before everything inside it.
    for (folder, place) in places {
        let around = folder.ancestors().skip(1).find_map(|folder| known.get(folder)).copied();
        let place = match (place, around) {
            (Place::Checkout(project, checkout), _) => Around::Checkout(project, checkout),
            (Place::Foreign | Place::DotGit, Some(Around::BuildOutput(project, checkout))) => {
                projects[project].checkouts[checkout].inside_build_output.push(folder.clone());
                Around::Boundary
            }
            (Place::GitFolder | Place::Foreign, _) => Around::Boundary,
            (Place::BuildOutput(language), Some(Around::Checkout(project, checkout))) => {
                let build_output = &mut projects[project].checkouts[checkout].build_output;
                build_output.entry(language).or_default().push(folder.clone());
                Around::BuildOutput(project, checkout)
            }
            (Place::BuildOutput(_) | Place::DotGit, _) => continue,
        };
        known.insert(folder, place);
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
        let paths = [vec![checkout.path], checkout.inside_build_output].concat();
        parts.push(part(format!("worktree:{path}"), title.clone(), paths, None));
        parts.extend(checkout.build_output.into_iter().map(|(language, folders)| {
            let title = format!("{language} build output in {title}");
            part(format!("build:{language}:{path}"), title, folders, Some(Finding::GrowsBack))
        }));
    }
    Unit { key, name: name(&place), place: Some(place), parts }
}
