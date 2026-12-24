//! Applications, with the data and caches that belong to them.
//!
//! The user decides from what is shown here, so a wrong match is worse than a missing one. A folder
//! belongs to an application only by one of the reasons in [`Evidence`].

mod linux;
mod macos;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::{self, Metadata},
    mem,
    path::{Component, Path, PathBuf},
};

use reclaim_core::{Disk, Finding, Kind, Noun, Part, Rank, Unit, Words, text};

use crate::{git::checkout_around, language::cache_folders};

pub use linux::OnLinux;
pub use macos::OnMacos;

/// The kind for the system this runs on. Both work on either, so both can be tested on fixtures.
pub(crate) const HERE: &dyn Kind =
    if cfg!(target_os = "macos") { &OnMacos { root: "/" } } else { &OnLinux { root: "/" } };

const NAME: &str = "Applications";

fn words() -> Words {
    Words {
        unit: Noun::new("application", "applications"),
        share_of: "Of app",
        suggested: None,
        your_call: "Only you know if you still need this.",
        grows_back: "Caches",
        grows_back_when: "Comes back as you use the application.",
    }
}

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
    /// The program is installed in this folder, and the folder has its name.
    Installed,
    ProgramName,
    EntryName,
    Identifier,
    /// It is in [`KNOWN`].
    Known,
}

/// An application that its names don't describe well enough.
#[derive(Eq, Ord, PartialEq, PartialOrd)]
struct Known {
    /// What its programs are called on Linux, and its bundle identifier on macOS.
    names: &'static [&'static str],
    title: &'static str,
    /// Below the home folder.
    own: &'static [(Role, &'static str)],
}

const KNOWN: &[Known] = &[
    Known {
        names: &["t3", "t3code", "com.t3tools.t3code"],
        title: "T3 Code",
        // Next to those in `.t3` are the worktrees of projects, and a scratch folder for each conversation.
        own: &[
            (Role::Program, ".t3/runtime"),
            (Role::Program, ".t3/tools"),
            (Role::Data, ".t3/userdata"),
            (Role::Data, ".t3/ssh-launch"),
            (Role::Data, ".config/t3code-v2"),
            (Role::Data, "Library/Application Support/t3code-v2"),
            (Role::Cache, ".t3/caches"),
            (Role::Cache, ".cache/t3code"),
        ],
    },
    Known {
        names: &["steam", "com.valvesoftware.steam"],
        title: "Steam",
        // The games are in the first on Linux and in the last on macOS. Neither has a name of the program.
        own: &[
            (Role::Data, ".local/share/Steam"),
            (Role::Data, ".steam"),
            (Role::Data, "Library/Application Support/Steam"),
        ],
    },
];

fn known(name: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|known| known.names.contains(&name))
}

const PROGRAM: Noun = Noun::new("program", "programs");

struct Application {
    key: String,
    title: String,
    place: Option<PathBuf>,
    /// Each path once, with the first evidence for it.
    owns: Vec<(Role, Evidence, PathBuf)>,
    /// Programs that need no claim, because a folder of the application has them, or that can't have one.
    /// They are listed all the same.
    unclaimed: BTreeSet<PathBuf>,
}

impl Application {
    fn new(key: String, title: String, place: Option<PathBuf>) -> Self {
        Self { key, title, place, owns: Vec::new(), unclaimed: BTreeSet::new() }
    }

    fn add(&mut self, role: Role, evidence: Evidence, path: Option<PathBuf>) {
        if let Some(path) = path.filter(|path| self.owns.iter().all(|(_, _, owned)| owned != path)) {
            self.owns.push((role, evidence, path));
        }
    }

    fn add_known(&mut self, known: &Known, places: &Places) {
        for (role, folder) in known.own {
            self.add(*role, Evidence::Known, places.find_known(folder, Metadata::is_dir));
        }
    }

    /// Claims a program where it is the application's own, and only lists it anywhere else. There a claim
    /// would take apart a folder of the user, or of the tool that installed the program (76).
    fn add_program(&mut self, program: PathBuf, is_own: bool, places: &Places) {
        match places.resolve(&program).filter(|_| is_own) {
            Some(program) => self.add(Role::Program, Evidence::Itself, Some(program)),
            None => drop(self.unclaimed.insert(program)),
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
            let (role_key, name, what) = match role {
                Role::Program => ("program", "Program", PROGRAM),
                Role::Data => ("data", "Data", Noun::new("data folder", "data folders")),
                Role::Cache => ("cache", "Cache", Noun::new("cache", "caches")),
            };
            let (key, evidence) = match evidence {
                Evidence::Itself => ("itself", None),
                Evidence::Installed => ("installed", Some("installed in a folder named like it")),
                Evidence::ProgramName => ("program-name", Some("named like the program")),
                Evidence::EntryName => ("entry-name", Some("named in its desktop entry")),
                Evidence::Identifier => ("identifier", Some("named by its bundle identifier")),
                Evidence::Known => ("known", Some("in a place known for this application")),
            };
            Part {
                key: format!("{role_key}:{key}"),
                name: name.to_owned(),
                what,
                evidence: evidence.map(str::to_owned),
                rank: Rank::Application,
                paths,
                last_used: None,
                finding: (role == Role::Cache).then_some(Finding::GrowsBack),
            }
        };
        // Who owns the folder a program is in is settled later, so this says nothing about it.
        let programs: Vec<_> = self.unclaimed.iter().map(|program| text(program)).collect();
        let unclaimed = (!programs.is_empty()).then(|| Part {
            key: "program:unclaimed".to_owned(),
            name: format!("Program, without a size of its own: {}", programs.join(", ")),
            what: PROGRAM,
            evidence: None,
            rank: Rank::Application,
            paths: Vec::new(),
            last_used: None,
            finding: None,
        });
        let parts = unclaimed.into_iter().chain(parts.into_iter().map(part)).collect();
        Unit { key: self.key, name: self.title, place: self.place, parts }
    }
}

/// Takes away every path that several applications could claim. It stays with none of them, and a
/// program is still listed.
fn drop_disputed(applications: &mut [Application]) {
    let mut claims: HashMap<PathBuf, usize> = HashMap::new();
    for (.., path) in applications.iter().flat_map(|application| &application.owns) {
        *claims.entry(path.clone()).or_default() += 1;
    }
    for application in applications {
        let owns = mem::take(&mut application.owns);
        let (owns, disputed): (Vec<_>, Vec<_>) = owns.into_iter().partition(|(.., path)| claims[path] == 1);
        application.owns = owns;
        let programs = disputed.into_iter().filter(|(_, evidence, _)| *evidence == Evidence::Itself);
        application.unclaimed.extend(programs.map(|(.., path)| path));
    }
}

/// Where the XDG base directory specification puts an application's folders, below the home folder.
const XDG: [(Role, &str); 4] =
    [(Role::Data, ".local/share"), (Role::Data, ".config"), (Role::Data, ".local/state"), (Role::Cache, ".cache")];

/// Names of folders that several programs write to themselves, so none of them owns one (71). This is what
/// the sources list, and not every such folder there is.
#[rustfmt::skip]
const SHARED: &[&str] = &[
    // The file system standard, below `share`.
    "color", "dict", "doc", "games", "info", "locale", "man", "misc", "nls", "ppd", "sgml", "terminfo", "tmac",
    "xml", "zoneinfo",
    // The desktop specifications, and services that every desktop has.
    "Trash", "applications", "autostart", "backgrounds", "dbus-1", "dconf", "desktop-directories", "evolution", "fonts", "icons",
    "keyrings", "mail", "menus", "mime", "pulse", "nv", "session", "sounds", "systemd", "themes", "thumbnails", "wallpapers",
    // What applications are made with, when they have no folder of their own. `var` is Flatpak's.
    "Electron", "electron", "com.github.Electron", "android", "containers", "java", "love", "renpy", "unity3d", "var",
];

/// Whether this can be the name of an application's own folder. Names come from files that anyone can
/// write, so it can also be a path.
fn is_name(name: &str) -> bool {
    Path::new(name).components().eq([Component::Normal(name.as_ref())]) && !SHARED.contains(&name)
}

/// Says which files and folders can be an application's at all.
struct Places<'a> {
    home: &'a Path,
    caches: Vec<PathBuf>,
    /// Folders that no application owns, and neither what is around them.
    shared: Vec<PathBuf>,
}

impl<'a> Places<'a> {
    fn new(disk: &'a Disk) -> Self {
        let home = disk.home();
        let mut shared = folders(home, &XDG.map(|(_, folder)| folder));
        // Games made with Godot keep their data in the folder of its editor.
        let godot = [".godot/app_userdata", ".local/share/godot/app_userdata"];
        shared.extend(folders(home, &["", ".local", godot[0], godot[1]]));
        Self { home, caches: cache_folders(disk), shared }
    }

    /// Finds something by its name. A folder in the table, or around one, is no other application's, whether
    /// the one in the table is here or not. It can hold the user's work.
    fn find(&self, path: impl AsRef<Path>, is_right: fn(&Metadata) -> bool) -> Option<PathBuf> {
        let mut known = KNOWN.iter().flat_map(|known| known.own);
        let is_known = known.any(|(_, folder)| Path::new(folder).starts_with(&path));
        (!is_known).then(|| self.find_known(path, is_right)).flatten()
    }

    /// Finds something of the right type below the home folder. If a link leads there, also from a folder
    /// around it, it isn't the application's, because it can be the user's own files.
    fn find_known(&self, path: impl AsRef<Path>, is_right: fn(&Metadata) -> bool) -> Option<PathBuf> {
        let path = self.home.join(path);
        let is_right = fs::metadata(&path).is_ok_and(|metadata| is_right(&metadata));
        self.resolve(&path).filter(|target| is_right && *target == path)
    }

    /// The path without links in it. Returns nothing for what is in a checkout, because that belongs to
    /// the project, for what is in a package cache, and for folders that hold more than one application.
    fn resolve(&self, path: &Path) -> Option<PathBuf> {
        let path = path.canonicalize().ok()?;
        let is_shared = self.shared.iter().any(|folder| folder.starts_with(&path));
        // A home folder that is a checkout owns only its history (41).
        let is_in_checkout = checkout_around(&path).is_some_and(|checkout| !self.home.starts_with(&checkout.path));
        let is_cached = self.caches.iter().any(|cache| path.starts_with(cache));
        (!is_shared && !is_in_checkout && !is_cached).then_some(path)
    }
}

/// Those of some folders that exist, without links in their paths.
fn folders(around: &Path, folders: &[&str]) -> Vec<PathBuf> {
    folders.iter().filter_map(|folder| around.join(folder).canonicalize().ok()).collect()
}

/// What is in a folder, in order. Nothing if it can't be read.
fn list(folder: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    paths.sort_unstable();
    paths
}
