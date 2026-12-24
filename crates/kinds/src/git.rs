//! Git projects: what belongs to them, and which of their worktrees and branches are finished.

mod changes;
mod command;
mod contents;
mod edits;
mod github;
mod index;
mod landed;
mod log;
mod objects;
mod own;
mod private;
mod process;
mod reasons;
mod refs;
mod repository;
mod unlinked;
mod used;
mod work;

use std::{
    collections::{BTreeMap, HashMap},
    ffi::OsStr,
    io, iter,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use rayon::{ThreadPoolBuilder, prelude::*};
use reclaim_core::{Disk, Finding, Kind, Noun, Part, Rank, Unit, Words, text};

use crate::language::{TOOL_SIGNS, cache_folders, find_build_output, find_tool_folders, is_tagged_as_cache, signs};
use command::{GitError, any, check_git, go_on, has_commit_by, has_submodule, identities, remotes, resolve};
use edits::has_edits;
pub(crate) use repository::checkout_around;
use repository::{Repository, find_repositories};
use unlinked::{lone_worktrees, missing_worktrees};
use used::{last_change, last_use};
use work::{Tools, examine};

pub(crate) struct GitProjects;

const WORKTREE: Noun = Noun::new("worktree", "worktrees");

impl Kind for GitProjects {
    fn name(&self) -> &'static str {
        "Git projects"
    }

    fn words(&self) -> Words {
        Words {
            unit: Noun::new("project", "projects"),
            share_of: "Of project",
            suggested: Some("Already merged, with nothing left behind."),
            your_call: "The app can't tell if you're done with these.",
            grows_back: "Build output",
            grows_back_when: "Comes back when you build again.",
        }
    }

    fn looks_for(&self) -> Vec<&'static str> {
        [&[".git", "HEAD"], signs().as_slice(), TOOL_SIGNS].concat()
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        // Each thread keeps the memory that it needed to compare large files until it ends, and the app stays
        // open. So these end with the search, and there are no more of them than the scan has.
        let threads = ThreadPoolBuilder::new().num_threads(disk.threads()).thread_name(|at| format!("git-{at}"));
        let threads = threads.build();
        threads.map_or_else(|_| Self::find_all(disk), |threads| threads.install(|| Self::find_all(disk)))
    }
}

impl GitProjects {
    fn find_all(disk: &Disk) -> Vec<Unit> {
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
        let mut repositories = find_repositories(disk);
        if identities.is_some() {
            let not_cancelled = repositories.par_iter_mut().filter(|_| !disk.is_cancelled());
            not_cancelled.for_each(|repository| find_submodules(repository, disk));
        }
        let submodules = repositories.iter().flat_map(|repository| repository.submodules.clone()).collect();
        // Only one with worktrees elsewhere is more than a part of the checkout around it.
        repositories.retain(|repository| !repository.is_submodule || !repository.checkouts.is_empty());
        let (mut projects, others): (Vec<_>, Vec<_>) = repositories.into_par_iter().partition(|repository| {
            !disk.is_cancelled() && !is_cached(repository) && is_project(repository, identities.as_deref(), disk)
        });

        divide_checkouts(&mut projects, &others, submodules, disk);
        // What is in no project can be a large folder, and its name is the one from outside.
        let repositories = others.iter().flat_map(Repository::folders);
        repositories.chain(find_tool_folders(disk)).for_each(|folder| disk.keep_whole(folder.to_path_buf()));
        let owned: Vec<_> =
            projects.iter().flat_map(Repository::folders).map(Path::to_path_buf).chain(caches).collect();
        let tools = Tools::new(disk);
        let not_cancelled = projects.into_par_iter().filter(|_| !disk.is_cancelled());
        let units = not_cancelled.map(|project| unit(project, &tools, disk));
        units.collect::<Vec<_>>().into_iter().chain(lone_worktrees(disk, &owned)).collect()
    }
}

/// Finds out which checkouts of a repository are submodules although it has a Git folder of its own.
fn find_submodules(repository: &mut Repository, disk: &Disk) {
    repository.is_submodule |= repository.unseen_checkout().is_some_and(|folder| is_submodule(folder, disk));
    for checkout in repository.checkouts.extract_if(.., |checkout| is_submodule(&checkout.path, disk)) {
        repository.is_submodule |= !checkout.is_linked;
        repository.submodules.push(checkout.path);
    }
}

/// Whether the checkout around the one in this folder has it as a submodule.
fn is_submodule(checkout: &Path, disk: &Disk) -> bool {
    // This asks Git for each checkout, and there can be many.
    let Some(around) = checkout_around(checkout).filter(|_| !disk.is_cancelled()) else { return false };
    has_submodule(&around, checkout).unwrap_or_else(|error| {
        let effect = "so submodules may count as repositories of their own";
        disk.warn(Some(&around.path.join(".gitmodules")), &format!("Git can't read this file, {effect}: {error}"));
        false
    })
}

/// Decision 31. A repository in a hidden folder or in a cache is most likely a program's own. Without
/// `identities` nothing can show that it isn't, because Git doesn't run.
fn is_project(repository: &Repository, identities: Option<&[String]>, disk: &Disk) -> bool {
    // What is left of a submodule are the worktrees that someone added to it (52).
    if repository.is_submodule {
        return true;
    }
    let place = repository.place();
    let is_hidden =
        place.ancestors().skip(1).filter_map(Path::file_name).any(|name| name.as_encoded_bytes().starts_with(b"."));
    if !is_hidden && !place.ancestors().any(is_tagged_as_cache) {
        return true;
    }
    let Some(identities) = identities else { return false };
    let holds_own_work = || {
        let remotes = remotes(repository)?;
        if !remotes.are_on_a_network && remotes.original.is_some_and(|original| is_here(&original, repository)) {
            return Ok(false);
        }
        let committed = iter::once_with(|| has_commit_by(repository, identities));
        any(committed.chain(iter::once_with(|| Ok(remotes.are_on_a_network && has_edits(repository, disk)?))))
    };
    holds_own_work().unwrap_or_else(|error: GitError| {
        disk.warn(
            Some(place),
            &format!("This repository couldn't be checked, so it isn't shown as a project: {error}"),
        );
        false
    })
}

/// Whether the repository that this one was cloned from is on the same disk (50).
fn is_here(original: &OsStr, repository: &Repository) -> bool {
    match resolve(original, repository.place()).metadata() {
        Ok(original) => repository.place().metadata().is_ok_and(|place| place.dev() == original.dev()),
        // Most likely it was on this disk before it was removed.
        Err(error) => matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory),
    }
}

/// Decides what the projects' checkouts own, and what of that is build output. A repository that is no
/// project claims nothing, so it belongs to the checkout around it (40). Build output is a part of its
/// own, but nothing with a `.git` entry is, because clearing the output would take it along. A submodule
/// is like any other folder of its checkout, so it can have build output.
///
/// If such repositories should be nobody's instead, as 31 alone would have it, this is the place: set
/// apart what is [`Place::Foreign`] with a checkout around it.
fn divide_checkouts(projects: &mut [Repository], others: &[Repository], submodules: Vec<PathBuf>, disk: &Disk) {
    enum Place {
        BuildOutput(&'static str),
        /// A repository that is no project, a copy of a worktree, or a worktree whose repository is gone.
        Foreign,
        Submodule,
        /// Of a project.
        GitFolder,
        Cache,
        /// By the numbers of the project and the checkout.
        Checkout(usize, usize),
    }
    // Later ones replace earlier ones, so a repository is never build output, whatever it is called.
    let mut places: BTreeMap<PathBuf, Place> = BTreeMap::new();
    places.extend(find_build_output(disk).into_iter().map(|(folder, language)| (folder, Place::BuildOutput(language))));
    let dot_gits = disk.named(".git").iter().filter_map(|dot_git| dot_git.parent());
    let foreign = dot_gits.chain(others.iter().flat_map(Repository::folders));
    places.extend(foreign.map(|folder| (folder.to_path_buf(), Place::Foreign)));
    places.extend(submodules.into_iter().map(|folder| (folder, Place::Submodule)));
    places.extend(projects.iter().map(|project| (project.git_folder.clone(), Place::GitFolder)));
    places.extend(cache_folders(disk).into_iter().map(|folder| (folder, Place::Cache)));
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
        /// Nothing in here is the project's build output, or needs a claim of its own.
        Boundary,
    }
    let mut known: HashMap<PathBuf, Around> = HashMap::new();
    // A folder comes before everything inside it.
    for (folder, place) in places {
        let around = folder.ancestors().skip(1).find_map(|folder| known.get(folder)).copied();
        let place = match (place, around) {
            (Place::Checkout(project, checkout), _) => Around::Checkout(project, checkout),
            (Place::Foreign | Place::Submodule, Some(Around::BuildOutput(project, checkout))) => {
                projects[project].checkouts[checkout].inside_build_output.push(folder.clone());
                Around::Boundary
            }
            (Place::Foreign | Place::GitFolder | Place::Cache, _) => Around::Boundary,
            (Place::BuildOutput(language), Some(Around::Checkout(project, checkout))) => {
                let build_output = &mut projects[project].checkouts[checkout].build_output;
                build_output.entry(language).or_default().push(folder.clone());
                Around::BuildOutput(project, checkout)
            }
            (Place::BuildOutput(_) | Place::Submodule, _) => continue,
        };
        known.insert(folder, place);
    }
}

fn unit(project: Repository, tools: &Tools, disk: &Disk) -> Unit {
    let known = examine(&project, tools, disk);
    let missing = missing_worktrees(&project);
    let place = project.place().to_path_buf();
    // The place depends on what was scanned, and this doesn't.
    let key = text(&project.git_folder);
    let name = |path: &Path| text(path.file_name().map_or(path, Path::new));
    let part = |key, name, what, paths, last_used, finding| Part {
        key,
        name,
        what,
        evidence: None,
        rank: Rank::Project,
        paths,
        last_used,
        finding,
    };

    // This reads thousands of entries for each, and there can be one in every worktree.
    let changed = |folder: &PathBuf| go_on(disk).ok().and_then(|()| last_change(folder));

    let mut parts = Vec::new();
    for (checkout, finding) in project.checkouts.into_iter().zip(known.checkouts) {
        let last_used = last_use(&checkout);
        let path = text(&checkout.path);
        let (title, what) = match checkout.is_linked {
            true => (name(&checkout.path), WORKTREE),
            false => ("Main checkout".to_owned(), Noun::new("main checkout", "main checkouts")),
        };
        let paths = [vec![checkout.path], checkout.inside_build_output].concat();
        parts.push(part(format!("worktree:{path}"), title.clone(), what, paths, last_used, finding));
        parts.extend(checkout.build_output.into_iter().map(|(language, folders)| {
            let title = format!("{language} build output in {title}");
            let last_used = folders.iter().filter_map(changed).max();
            let what = Noun::new("build output", "build outputs");
            part(format!("build:{language}:{path}"), title, what, folders, last_used, Some(Finding::GrowsBack))
        }));
    }
    parts.extend(missing);
    parts.extend(known.branches);
    // That of a submodule stays with the project around it, whether it has other worktrees or not (52).
    if !project.is_submodule {
        // Everything that happens in a project leaves something here.
        let last_used = parts.iter().filter_map(|part| part.last_used).max();
        let what = Noun::new("history", "histories");
        let history = part("history".to_owned(), "History".to_owned(), what, vec![project.git_folder], last_used, None);
        parts.insert(0, history);
    }
    Unit { key, name: name(&place), place: Some(place), parts }
}
