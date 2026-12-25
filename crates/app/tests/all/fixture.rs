//! A home folder and a data folder for each test, and a scan with everything a scan can have.

use std::{
    ffi::OsStr,
    fs,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    time::{Duration, SystemTime},
};

use reclaim_app::Setup;
use reclaim_core::{
    Disk, Finding, FoundUnit, Frees, Held, Kind, LargeFile, LargeFolder, Noun, Part, Rank, Scan, Space, Unasked, Unit,
    Unreadable, Warning,
};
use reclaim_kinds::ALL;
use tempfile::TempDir;

pub struct Fixture {
    root: PathBuf,
    _folder: TempDir,
}

impl Fixture {
    /// With 2 MB in the npm cache, and a project with 3 MB in its checkout and 4 MB of build output.
    pub fn new() -> Self {
        // The usual names start with a dot, and repositories in hidden folders follow other rules.
        let folder = tempfile::Builder::new().prefix("reclaim-").tempdir().unwrap();
        let fixture = Self { root: folder.path().canonicalize().unwrap(), _folder: folder };
        fixture.fill("home/.npm/package", 2);
        fixture.project("app", 3);
        fixture.fill("home/app/node_modules/library", 4);
        fs::write(fixture.path("home/app/package.json"), "{}").unwrap();
        fixture
    }

    pub fn path(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    /// Makes a file with this many MB.
    pub fn fill(&self, path: &str, megabytes: usize) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![7; megabytes * 1_000_000]).unwrap();
    }

    /// Makes a project in the home folder without running Git.
    pub fn project(&self, name: &str, megabytes: usize) {
        self.fill(&format!("home/{name}/file"), megabytes);
        for folder in ["objects", "refs"] {
            fs::create_dir_all(self.path(&format!("home/{name}/.git/{folder}"))).unwrap();
        }
        fs::write(self.path(&format!("home/{name}/.git/HEAD")), "ref: refs/heads/main\n").unwrap();
    }

    pub fn setup(&self) -> Setup {
        self.setup_with(ALL)
    }

    pub fn setup_with(&self, kinds: &'static [&'static dyn Kind]) -> Setup {
        let home = self.path("home");
        Setup { kinds, folder: Some(home.clone()), home, data: self.path("data") }
    }
}

/// A scan with one of everything, and with names and times that are hard to write down.
pub fn scan() -> Scan {
    let odd = |name: &[u8]| Path::new("/home/ada").join(OsStr::from_bytes(name));
    let part = |key: &str, rank, paths, last_used, finding| Part {
        key: key.to_owned(),
        name: format!("The {key}\nof \u{202e}Ada \u{1f389}"),
        what: Noun::new("thing", "things"),
        evidence: (rank == Rank::Application).then(|| "named like it".to_owned()),
        rank,
        paths,
        last_used,
        finding,
    };
    let day = Duration::new(24 * 60 * 60, 123_456_789);
    let future = SystemTime::UNIX_EPOCH + Duration::from_secs(9_000_000_000);
    let unit = |kind: &str, key: &str, place, first, parts| {
        let unit = Unit { key: key.to_owned(), name: format!("{key} \u{4f60}\u{597d}"), place, parts };
        let kind = ALL.iter().find(|other| other.name() == kind).unwrap();
        let (words, can_be_cleared) = (kind.words(), kind.can_be_cleared());
        FoundUnit { kind: kind.name().to_owned(), words, can_be_cleared, unit, first }
    };
    let suggested = Some(Finding::Suggested(vec!["Merged".to_owned(), "\"quoted\" \\ and \0".to_owned()]));
    let project = vec![
        part("history", Rank::Project, vec![odd(b"app/.git")], Some(future), None),
        part("worktree", Rank::Project, vec![odd(b"side-\xff\xfe"), odd(b"more")], None, suggested),
        part("branch", Rank::Project, vec![], Some(SystemTime::UNIX_EPOCH - day), Some(Finding::YourCall(vec![]))),
    ];
    let caches =
        vec![part("npm", Rank::Cache, vec![odd(b".npm")], Some(SystemTime::UNIX_EPOCH), Some(Finding::GrowsBack))];
    let editor =
        vec![part("data", Rank::Application, vec![odd("\u{645}\u{62d}\u{631}\u{631}".as_bytes())], None, None)];
    let held = |holders: &[usize], frees, bytes| Held { holders: holders.to_vec(), frees, bytes };
    Scan {
        root: odd(b"line\nbreak-\xff"),
        home: "/home/ada".into(),
        made: SystemTime::UNIX_EPOCH + Duration::new(1_800_000_000, 7),
        is_whole_disk: false,
        space: Space { size: 1 << 50, free: 12_345 },
        units: vec![
            unit("Package caches", "Node", None, 0, caches),
            unit("Git projects", "app", Some(odd(b"app-\xf0")), 1, project),
            unit("Applications", "editor", None, 4, editor),
        ],
        large_folders: vec![LargeFolder {
            key: "/home/ada/a".to_owned(),
            path: odd(b"a"),
            holder: 5,
            units_inside: vec![0, 1],
        }],
        large_files: vec![LargeFile { path: odd(b"film-\xff"), holder: 6 }],
        held: vec![
            held(&[], Frees::Never, 1),
            held(&[0], Frees::Always, 10),
            held(&[0, 2], Frees::Always, 100),
            held(&[1], Frees::Maybe, 1_000),
            held(&[2, 5], Frees::Always, 10_000),
            held(&[4], Frees::Always, 100_000),
            held(&[5], Frees::Always, 1_000_000),
            held(&[6], Frees::Never, 10_000_000),
        ],
        unreadable: vec![Unreadable { path: odd(b"closed-\xff"), reason: "permission denied".to_owned() }],
        unasked: Unasked { files: 3, bytes: 4_000 },
        warnings: vec![
            Warning { path: None, message: "Something".to_owned() },
            Warning { path: Some(odd(b"w\xff")), message: "Something else".to_owned() },
        ],
    }
}

/// Never finds anything, and only ends when the scan is stopped or may go on.
pub struct Waits {
    /// How many scans are here.
    pub here: AtomicUsize,
    pub may_go_on: AtomicBool,
}

impl Waits {
    pub const fn new() -> Self {
        Self { here: AtomicUsize::new(0), may_go_on: AtomicBool::new(false) }
    }
}

impl Kind for Waits {
    fn name(&self) -> &'static str {
        "Waits"
    }

    fn words(&self) -> reclaim_core::Words {
        reclaim_core::Words::default()
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        self.here.fetch_add(1, Relaxed);
        while !disk.is_cancelled() && !self.may_go_on.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.here.fetch_sub(1, Relaxed);
        Vec::new()
    }
}

/// Finds the home folder, always under the same key.
pub struct Same(pub &'static str);

impl Kind for Same {
    fn name(&self) -> &'static str {
        self.0
    }

    fn words(&self) -> reclaim_core::Words {
        reclaim_core::Words::default()
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        let folder = if self.0 == "First" { ".npm" } else { "app" };
        let part = Part {
            key: "part".to_owned(),
            name: format!("{} part", self.0),
            what: Noun::new("part", "parts"),
            evidence: None,
            rank: Rank::Project,
            paths: vec![disk.home().join(folder)],
            last_used: None,
            finding: None,
        };
        vec![Unit { key: "same".to_owned(), name: format!("{} unit", self.0), place: None, parts: vec![part] }]
    }
}
