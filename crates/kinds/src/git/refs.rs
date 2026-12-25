//! Reads a repository's branches and finds the one that finished work goes to.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    str,
};

use reclaim_core::{read_start, text};

use super::{
    command::{GitError, ask},
    log::{Log, id, read_if_there},
    objects::path,
    repository::{Checkout, Repository},
};

/// What a repository's names lead to.
pub(crate) struct Refs {
    pub(crate) branches: Vec<Branch>,
    /// Every commit that a branch, a tag or a remote branch leads to. Nothing else keeps a commit for the user. Git
    /// and other tools write more names into `refs`, for a stash, a bisect or a state of their own, and delete them
    /// when they like (64).
    pub(crate) commits: Vec<String>,
    /// Where finished work goes. With several, the app can't tell which it is, so work has to be in all of
    /// them. Empty if there is none.
    pub(crate) defaults: Vec<DefaultBranch>,
    pub(crate) has_remote: bool,
}

pub(crate) struct Branch {
    /// Without `refs/heads/`.
    pub(crate) name: PathBuf,
    pub(crate) commit: String,
    /// When its last commit was made, in seconds since 1970.
    pub(crate) committed: Option<u64>,
    /// The checkout that has it, also one that is gone.
    pub(crate) checked_out: Option<PathBuf>,
    pub(crate) log: Option<Log>,
}

/// A default branch.
pub(crate) struct DefaultBranch {
    /// As Git shows it, such as `origin/main`.
    pub(crate) name: String,
    /// The remote it is on, if it isn't a local branch.
    pub(crate) remote: Option<OsString>,
    /// Its name there.
    pub(crate) branch: PathBuf,
    pub(crate) commit: String,
}

/// What a checkout has.
pub(crate) enum Head {
    /// By its name without `refs/heads/`. It may not exist yet.
    Branch(PathBuf),
    Commit(String),
}

impl Refs {
    pub(crate) fn read(repository: &Repository) -> Result<Self, GitError> {
        let format = "--format=%(refname)%00%(objectname)%00%(symref)%00%(committerdate:unix)%00%(worktreepath)%00";
        let output = ask(repository, &["for-each-ref", format])?;
        let mut fields = output.split(|byte| *byte == 0);
        let mut found = HashMap::new();
        let mut branches = Vec::new();
        while let (Some(name), Some(commit), Some(leads_to), Some(committed), Some(checked_out)) =
            (fields.next(), fields.next(), fields.next(), fields.next(), fields.next())
        {
            // Each one ends with a new line, which the next name then starts with.
            let name = name.strip_prefix(b"\n").unwrap_or(name);
            let commit = String::from_utf8_lossy(commit).into_owned();
            if let Some(name) = name.strip_prefix(b"refs/heads/") {
                branches.push(Branch {
                    name: path(name).to_path_buf(),
                    commit: commit.clone(),
                    committed: str::from_utf8(committed).ok().and_then(|seconds| seconds.parse().ok()),
                    checked_out: (!checked_out.is_empty()).then(|| path(checked_out).to_path_buf()),
                    log: Log::read(&repository.git_folder.join("logs/refs/heads").join(path(name))),
                });
            }
            found.insert(name.to_vec(), (commit, leads_to.to_vec()));
        }
        let output = ask(repository, &["remote"])?;
        let remotes: Vec<_> = output.split(|byte| *byte == b'\n').filter(|name| !name.is_empty()).collect();
        let (defaults, has_remote) = (defaults(&found, &remotes), !remotes.is_empty());
        let keeps = |name: &[u8]| {
            [&b"refs/heads/"[..], b"refs/tags/", b"refs/remotes/"].iter().any(|folder| name.starts_with(folder))
        };
        let commits = found.into_iter().filter(|(name, _)| keeps(name)).map(|(_, (commit, _))| commit).collect();
        Ok(Self { branches, commits, defaults, has_remote })
    }

    pub(crate) fn is_default(&self, branch: &Branch) -> bool {
        self.defaults.iter().any(|default| default.branch == branch.name)
    }
}

/// Work goes to a remote's default branch, whatever the remote is called. Git remembers which one that
/// is, but doesn't notice when it is renamed (trap 12). So `main` and `master` count too if they are there.
/// The local ones only count without a remote, because otherwise they can have what was never published.
fn defaults(found: &HashMap<Vec<u8>, (String, Vec<u8>)>, remotes: &[&[u8]]) -> Vec<DefaultBranch> {
    let default = |remote: Option<&[u8]>, prefix: &[u8], name: &[u8]| {
        let (commit, _) = found.get([prefix, name].concat().as_slice())?;
        let branch = path(name).to_path_buf();
        let name = remote.map_or_else(|| text(&branch), |remote| text(&path(remote).join(&branch)));
        let remote = remote.map(|remote| path(remote).as_os_str().to_owned());
        Some(DefaultBranch { name, remote, branch, commit: commit.clone() })
    };
    let usual: [&[u8]; 2] = [b"main", b"master"];
    if remotes.is_empty() {
        return usual.into_iter().filter_map(|name| default(None, b"refs/heads/", name)).collect();
    }
    let mut defaults = Vec::new();
    for remote in remotes {
        let prefix = [b"refs/remotes/", *remote, b"/"].concat();
        let remembered = found.get([&prefix, b"HEAD".as_slice()].concat().as_slice());
        let remembered = remembered.and_then(|(_, leads_to)| leads_to.strip_prefix(prefix.as_slice()));
        let others = usual.into_iter().filter(|name| Some(*name) != remembered);
        defaults.extend(remembered.into_iter().chain(others).filter_map(|name| default(Some(remote), &prefix, name)));
    }
    defaults
}

/// Branches that a rebase or a bisect puts back when it ends. No checkout has them meanwhile, and Git refuses to
/// delete them. It keeps their names in the Git folder of the checkout, also of one that wasn't scanned.
pub(crate) fn taken_for_now(git_folder: &Path) -> io::Result<HashSet<PathBuf>> {
    let mut folders = vec![git_folder.to_path_buf()];
    match fs::read_dir(git_folder.join("worktrees")) {
        Ok(entries) => {
            for entry in entries {
                folders.push(entry?.path());
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut names = HashSet::new();
    for folder in folders {
        for file in ["rebase-merge/head-name", "rebase-apply/head-name", "rebase-merge/update-refs", "BISECT_START"] {
            let lines = read_if_there(&folder.join(file))?.unwrap_or_default();
            let lines = lines.split(|byte| *byte == b'\n');
            names.extend(lines.map(|line| path(line.strip_prefix(b"refs/heads/").unwrap_or(line)).to_path_buf()));
        }
    }
    Ok(names)
}

/// What a checkout has, from the file where Git keeps it.
pub(crate) fn head(checkout: &Checkout) -> Option<Head> {
    let head = read_start(&checkout.git_folder.join("HEAD"))?;
    let head = head.strip_suffix(b"\n").unwrap_or(&head);
    Some(match head.strip_prefix(b"ref: refs/heads/") {
        Some(name) => Head::Branch(path(name).to_path_buf()),
        None => Head::Commit(id(head)?),
    })
}
