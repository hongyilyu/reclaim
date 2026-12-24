//! Applications, with the data and caches that belong to them.
//!
//! The user decides from what is shown here, so a wrong match is worse than a missing one. A folder
//! belongs to an application only by one of the reasons in [`Evidence`].

mod linux;
mod macos;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::{Component, Path, PathBuf},
};

use reclaim_core::{Disk, Finding, Kind, Part, Rank, Unit, text};

use crate::language::cache_folders;

pub use linux::OnLinux;
pub use macos::OnMacos;

/// The kind for the system this runs on. Both work on either, so both can be tested on fixtures.
pub(crate) const HERE: &dyn Kind = if cfg!(target_os = "macos") { &OnMacos } else { &OnLinux };

const NAME: &str = "Applications";

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Role {
    Program,
    Data,
    Cache,
}

/// Why something belongs to an application. This is the whole list, and each has a test.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Evidence {
    /// It is the program: a bundle, or the file that is started.
    Itself,
    /// The folder around the program has the program's name.
    AroundProgram,
    ProgramName,
    EntryName,
    Identifier,
    /// It is in [`KNOWN`].
    Known,
}

/// An application whose folder also holds the user's work, so that only some of it is its own.
struct Known {
    /// The program's name on Linux, and the bundle identifier on macOS.
    names: [&'static str; 2],
    title: &'static str,
    /// Below the home folder.
    own: &'static [(Role, &'static str)],
}

const KNOWN: &[Known] = &[Known {
    names: ["t3", "com.t3tools.t3code"],
    title: "T3 Code",
    // Next to these are the worktrees of projects, and a scratch folder for each conversation.
    own: &[
        (Role::Program, ".t3/runtime"),
        (Role::Program, ".t3/tools"),
        (Role::Data, ".t3/userdata"),
        (Role::Data, ".t3/ssh-launch"),
        (Role::Cache, ".t3/caches"),
        (Role::Cache, ".cache/t3code"),
    ],
}];

fn known(name: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|known| known.names.contains(&name))
}

struct Application {
    key: String,
    title: String,
    place: Option<PathBuf>,
    /// Each path once, with the first evidence for it.
    owns: Vec<(Role, Evidence, PathBuf)>,
    /// Programs in a folder that is another's. They are listed, and their space stays with that folder.
    elsewhere: BTreeSet<PathBuf>,
}

impl Application {
    fn new(key: String, title: String, place: Option<PathBuf>) -> Self {
        Self { key, title, place, owns: Vec::new(), elsewhere: BTreeSet::new() }
    }

    fn add(&mut self, role: Role, evidence: Evidence, path: Option<PathBuf>) {
        if let Some(path) = path.filter(|path| self.owns.iter().all(|(_, _, owned)| owned != path)) {
            self.owns.push((role, evidence, path));
        }
    }

    fn add_known(&mut self, known: &Known, places: &Places) {
        known.title.clone_into(&mut self.title);
        for (role, folder) in known.own {
            self.add(*role, Evidence::Known, places.find(folder));
        }
    }

    fn has_data(&self) -> bool {
        self.owns.iter().any(|(role, ..)| *role != Role::Program)
    }

    /// One part for each role and evidence, so that every path says why it is here.
    fn into_unit(self) -> Unit {
        let mut parts: BTreeMap<(Role, Evidence), Vec<PathBuf>> = BTreeMap::new();
        for (role, evidence, path) in self.owns {
            parts.entry((role, evidence)).or_default().push(path);
        }
        let part = |((role, evidence), paths)| {
            let (role_key, role_name) = match role {
                Role::Program => ("program", "Program"),
                Role::Data => ("data", "Data"),
                Role::Cache => ("cache", "Cache"),
            };
            let (key, reason) = match evidence {
                Evidence::Itself => ("itself", ""),
                Evidence::AroundProgram => ("around-program", ", in a folder named like the program"),
                Evidence::ProgramName => ("program-name", ", named like the program"),
                Evidence::EntryName => ("entry-name", ", named like its desktop entry"),
                Evidence::Identifier => ("identifier", ", named by its bundle identifier"),
                Evidence::Known => ("known", ", in a place known for this application"),
            };
            Part {
                key: format!("{role_key}:{key}"),
                name: format!("{role_name}{reason}"),
                rank: Rank::Application,
                paths,
                finding: (role == Role::Cache).then_some(Finding::GrowsBack),
            }
        };
        let elsewhere = self.elsewhere.iter().map(|program| Part {
            key: format!("program:elsewhere:{}", text(program)),
            name: format!("Program, counted with the folder it is in: {}", text(program)),
            rank: Rank::Application,
            paths: Vec::new(),
            finding: None,
        });
        let parts = elsewhere.chain(parts.into_iter().map(part)).collect();
        Unit { key: self.key, name: self.title, place: self.place, parts }
    }
}

/// Takes away every path that several applications could claim. It stays with none of them.
fn drop_disputed(applications: &mut [Application]) {
    let mut claims: HashMap<PathBuf, usize> = HashMap::new();
    for (.., path) in applications.iter().flat_map(|application| &application.owns) {
        *claims.entry(path.clone()).or_default() += 1;
    }
    for application in applications {
        application.owns.retain(|(.., path)| claims[path] == 1);
    }
}

/// Says which files and folders can be an application's at all.
struct Places<'a> {
    home: &'a Path,
    caches: Vec<PathBuf>,
}

/// Folders below the home folder that hold something of every application, starting with itself.
const SHARED: [&str; 5] = ["", ".local/share", ".local/state", ".config", ".cache"];

impl<'a> Places<'a> {
    fn new(disk: &'a Disk) -> Self {
        Self { home: disk.home(), caches: cache_folders(disk) }
    }

    /// Finds something an application would keep under this path, which is below the home folder unless
    /// it is absolute. A link isn't followed, because it can lead to the user's own files.
    fn find(&self, path: impl AsRef<Path>) -> Option<PathBuf> {
        let path = self.home.join(path);
        fs::symlink_metadata(&path).ok().filter(|metadata| !metadata.is_symlink())?;
        self.resolve(&path)
    }

    /// The path without links in it. Returns nothing for what is in a checkout, because that belongs to
    /// the project, for what is in a package cache, and for folders that hold more than one application.
    fn resolve(&self, path: &Path) -> Option<PathBuf> {
        let path = path.canonicalize().ok()?;
        let is_shared = SHARED.iter().any(|shared| self.home.join(shared).starts_with(&path));
        // A home folder that is a checkout owns only its history (41).
        let mut around = path.ancestors().skip(1).take_while(|folder| !self.home.starts_with(folder));
        let is_in_checkout = around.any(|folder| folder.join(".git").exists());
        let is_cached = self.caches.iter().any(|cache| path.starts_with(cache));
        (!is_shared && !is_in_checkout && !is_cached).then_some(path)
    }
}

/// Whether this can be the name of one folder. Names come from files that anyone can write.
fn is_name(name: &str) -> bool {
    Path::new(name).components().eq([Component::Normal(name.as_ref())])
}

/// What is in a folder, in order. Nothing if it can't be read.
fn list(folder: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    paths.sort_unstable();
    paths
}
