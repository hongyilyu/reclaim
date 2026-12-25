//! Finds repositories and their checkouts from the files Git leaves on the disk.

use std::{
    collections::BTreeMap,
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

use reclaim_core::{Disk, read_start};

/// A repository, which is one Git folder and any number of checkouts.
pub(crate) struct Repository {
    /// The folder all checkouts share, usually called `.git`.
    pub(crate) git_folder: PathBuf,
    /// Those on the scanned disk, with the main one first.
    pub(crate) checkouts: Vec<Checkout>,
    /// Checkouts that are submodules. They are part of the checkout around them, and not in the other list.
    pub(crate) submodules: Vec<PathBuf>,
    /// Whether its main checkout is a submodule, also when that is outside the scanned folder.
    pub(crate) is_submodule: bool,
}

pub(crate) struct Checkout {
    pub(crate) path: PathBuf,
    /// Its own Git folder. Only a linked worktree has one that differs from the shared one.
    pub(crate) git_folder: PathBuf,
    pub(crate) is_linked: bool,
    /// Folders inside it that a language can recreate, by the language's name.
    pub(crate) build_output: BTreeMap<&'static str, Vec<PathBuf>>,
    /// Folders inside that build output with a `.git` entry, which are no project. They are part of the
    /// checkout and not of the output.
    pub(crate) inside_build_output: Vec<PathBuf>,
}

impl Repository {
    /// The folder of its main checkout, if that isn't on the scanned disk but known from the Git folder.
    pub(crate) fn unseen_checkout(&self) -> Option<&Path> {
        let is_seen = self.checkouts.iter().any(|checkout| !checkout.is_linked);
        self.git_folder.parent().filter(|_| !is_seen && self.git_folder.ends_with(".git"))
    }

    fn new(git_folder: PathBuf) -> Self {
        // Git keeps the history of a submodule that it cloned in the repository around it.
        let is_submodule = !git_folder.ends_with(".git") && is_inside_git_folder(&git_folder);
        Self { git_folder, checkouts: Vec::new(), submodules: Vec::new(), is_submodule }
    }

    /// Its Git folder and all of its checkouts.
    pub(crate) fn folders(&self) -> impl Iterator<Item = &Path> {
        [self.git_folder.as_path()].into_iter().chain(self.checkouts.iter().map(|checkout| checkout.path.as_path()))
    }

    /// Where a person would say the repository is.
    pub(crate) fn place(&self) -> &Path {
        let main =
            self.checkouts.first().filter(|checkout| !checkout.is_linked).map(|checkout| checkout.path.as_path());
        // Another project can also have a linked worktree as its submodule.
        let submodule = self.submodules.first().filter(|_| self.is_submodule).map(PathBuf::as_path);
        let around = || self.git_folder.parent().filter(|_| self.git_folder.ends_with(".git"));
        main.or(submodule).or_else(around).unwrap_or(&self.git_folder)
    }
}

/// Finds every repository with something on the scanned disk. A submodule with a Git folder of its own
/// still looks like any other repository.
pub(crate) fn find_repositories(disk: &Disk) -> Vec<Repository> {
    let mut found: BTreeMap<PathBuf, Repository> = BTreeMap::new();
    for dot_git in disk.named(".git") {
        let Some((git_folder, checkout)) = read_checkout(dot_git) else { continue };
        let repository = found.entry(git_folder.clone()).or_insert_with(|| Repository::new(git_folder));
        if repository.is_submodule && !checkout.is_linked {
            repository.submodules.push(checkout.path);
        } else if !disk.home().starts_with(&checkout.path) {
            // A home folder can be a checkout, to keep settings in Git. It holds far more than that.
            repository.checkouts.push(checkout);
        }
    }
    // Bare repositories, and Git folders whose checkout is somewhere else.
    for folder in disk.named("HEAD").iter().filter_map(|head| head.parent()) {
        if !folder.ends_with(".git") && is_git_folder(folder) && !is_inside_git_folder(folder) {
            found.entry(folder.to_path_buf()).or_insert_with(|| Repository::new(folder.to_path_buf()));
        }
    }
    let mut repositories: Vec<_> = found.into_values().collect();
    for repository in &mut repositories {
        repository.checkouts.sort_by_key(|checkout| checkout.is_linked);
    }
    repositories
}

/// The checkout around the one in this folder.
pub(crate) fn checkout_around(folder: &Path) -> Option<Checkout> {
    folder.ancestors().skip(1).find_map(|folder| read_checkout(&folder.join(".git"))).map(|(_, checkout)| checkout)
}

/// Follows a `.git` folder, or a `.git` file as worktrees have, to the repository's Git folder.
/// Returns nothing if that is gone, or if this is a copy of a worktree that is still there.
fn read_checkout(dot_git: &Path) -> Option<(PathBuf, Checkout)> {
    let path = dot_git.parent()?;
    let own = git_folder_of(dot_git)?;
    let shared = read_path(&own.join("commondir"), b"");
    let is_linked = shared.is_some();
    let original = read_path(&own.join("gitdir"), b"").and_then(|file| own.join(file).canonicalize().ok());
    let is_another = |original: &PathBuf| dot_git.canonicalize().is_ok_and(|dot_git| dot_git != *original);
    // Something else can be at the old place of a worktree that was moved.
    if original.filter(is_another).is_some_and(|original| git_folder_of(&original).as_ref() == Some(&own)) {
        return None;
    }
    let shared = shared.map_or(Some(own.clone()), |shared| own.join(shared).canonicalize().ok())?;
    let checkout = Checkout {
        path: path.to_path_buf(),
        git_folder: own,
        is_linked,
        build_output: BTreeMap::new(),
        inside_build_output: Vec::new(),
    };
    is_git_folder(&shared).then_some((shared, checkout))
}

pub(crate) fn git_folder_of(dot_git: &Path) -> Option<PathBuf> {
    let folder =
        if dot_git.is_dir() { dot_git.to_path_buf() } else { dot_git.parent()?.join(read_path(dot_git, b"gitdir: ")?) };
    folder.canonicalize().ok()
}

pub(crate) fn read_path(file: &Path, prefix: &[u8]) -> Option<PathBuf> {
    let text = read_start(file)?;
    let path = text.strip_prefix(prefix)?;
    // A name can end in a space, so only the end of the line goes.
    let end = path.iter().rposition(|byte| !b"\r\n".contains(byte))?;
    Some(PathBuf::from(OsStr::from_bytes(&path[..=end])))
}

pub(crate) fn is_git_folder(folder: &Path) -> bool {
    folder.join("HEAD").is_file() && folder.join("objects").is_dir() && folder.join("refs").is_dir()
}

fn is_inside_git_folder(folder: &Path) -> bool {
    folder.ancestors().skip(1).any(is_git_folder)
}
