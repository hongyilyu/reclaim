//! A home folder of its own for each test, and Git commands that can't leave it.

use std::{
    collections::HashSet,
    env, fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

use reclaim_core::{FoundUnit, Kind, Options, Part, Scan, Unit, scan};
use reclaim_kinds::applications::{OnLinux, OnMacos};
use tempfile::TempDir;

pub const MIB: u64 = 1 << 20;
/// Set in the home folder's Git configuration.
pub const OWNER: &str = "owner@example.com";
/// Set by nobody, as in a repository that a program or a test made.
pub const STRANGER: &str = "stranger@example.com";

pub struct Fixture {
    /// Holds everything the test makes.
    pub root: PathBuf,
    pub home: PathBuf,
    _folder: TempDir,
}

impl Fixture {
    pub fn new() -> Self {
        // The usual names start with a dot, and repositories in hidden folders follow other rules.
        let folder = tempfile::Builder::new().prefix("reclaim-").tempdir().unwrap();
        assert!(!folder.path().display().to_string().contains("/."), "set TMPDIR to a folder that isn't hidden");
        Self::in_folder(folder)
    }

    /// Below the target folder, for what is too large for /tmp. Cargo tags that folder as a cache, so
    /// a repository here needs the user's own work to be a project.
    pub fn on_disk() -> Self {
        Self::in_folder(tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap())
    }

    fn in_folder(folder: TempDir) -> Self {
        let root = folder.path().canonicalize().unwrap();
        let fixture = Self { home: root.join("home"), root, _folder: folder };
        fixture.write("home/.gitconfig", &format!("[user]\n\temail = {OWNER}\n"));
        fixture
    }

    pub fn path(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    pub fn write(&self, path: &str, text: &str) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Writes a file of so many MiB, to recognize it by its size.
    pub fn fill(&self, path: &str, mib: u64) {
        self.write(path, &"x".repeat(usize::try_from(mib * MIB).unwrap()));
    }

    /// Makes files that take 1.2 GB together without being written.
    pub fn fill_large(&self, folder: &str) {
        for number in 0..2 {
            let file = format!("{folder}/file-{number}");
            self.write(&file, "");
            self.allocate(&file, 600_000_000);
        }
    }

    pub fn allocate(&self, file: &str, bytes: u64) {
        let file = fs::File::create(self.path(file)).unwrap();
        rustix::fs::fallocate(&file, rustix::fs::FallocateFlags::empty(), 0, bytes).unwrap();
    }

    /// Runs Git in a folder of the fixture, and stops the test if it fails. Returns what it printed.
    pub fn git(&self, folder: &str, arguments: &[&str]) -> String {
        let folder = self.path(folder).canonicalize().unwrap();
        assert!(folder.starts_with(&self.root), "{} is outside the fixture", folder.display());
        let mut command = Command::new("git");
        for (name, _) in env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("GIT_")) {
            command.env_remove(name);
        }
        command.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").env("HOME", &self.home);
        // A folder without a repository must not lead to the one that this code is in.
        command.env("GIT_CEILING_DIRECTORIES", self.root.parent().unwrap());
        let output = command.arg("-C").arg(&folder).args(arguments).output().unwrap();
        assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim_end().to_owned()
    }

    /// Makes a repository with one commit by `author`, who is also set in its own configuration.
    pub fn repository(&self, folder: &str, author: &str) {
        self.write(&format!("{folder}/tracked"), "first\n");
        self.git(folder, &["init", "--quiet", "--initial-branch=main"]);
        self.git(folder, &["config", "user.name", "Someone"]);
        self.git(folder, &["config", "user.email", author]);
        self.git(folder, &["add", "tracked"]);
        self.git(folder, &["commit", "--quiet", "--message=first"]);
    }

    /// The same, as a program downloads it. An edit makes it the user's project, wherever it is.
    pub fn downloaded_repository(&self, folder: &str) {
        self.repository(folder, STRANGER);
        self.git(folder, &["remote", "add", "origin", "https://example.com/one.git"]);
    }

    /// Adds a repository inside another one as its submodule. The history stays where it is.
    pub fn submodule(&self, folder: &str, path: &str) {
        self.git(folder, &["-c", "advice.addEmbeddedRepo=false", "add", path]);
        self.git(folder, &["config", "--file", ".gitmodules", &format!("submodule.{path}.path"), path]);
        self.git(folder, &["config", "--file", ".gitmodules", &format!("submodule.{path}.url"), "../library"]);
    }

    /// Makes what Cargo leaves in a target folder.
    pub fn cargo_target(&self, folder: &str, mib: u64) {
        let tag =
            "Signature: 8a477f597d28d172789f06886806bc55\n# This file is a cache directory tag created by cargo.\n";
        self.write(&format!("{folder}/CACHEDIR.TAG"), tag);
        self.fill(&format!("{folder}/debug/program"), mib);
    }

    /// Scans with the kinds of this system. What is installed on this machine doesn't count.
    pub fn scan(&self) -> Found {
        if cfg!(target_os = "macos") { self.on_macos() } else { self.on_linux() }
    }

    pub fn on_linux(&self) -> Found {
        self.scan_with(&OnLinux { root: self.root.to_str().unwrap() })
    }

    pub fn on_macos(&self) -> Found {
        self.scan_with(&OnMacos { root: self.root.to_str().unwrap() })
    }

    /// Scans with this kind in place of the one that finds applications of the real system.
    pub fn scan_with(&self, applications: &dyn Kind) -> Found {
        let others = reclaim_kinds::ALL.iter().filter(|kind| kind.name() != applications.name()).copied();
        self.scan_folder("", &others.chain([applications]).collect::<Vec<_>>())
    }

    pub fn scan_folder(&self, folder: &str, kinds: &[&dyn Kind]) -> Found {
        let options = Options { folder: Some(self.path(folder)), home: self.home.clone(), threads: 4 };
        let scan = scan(kinds, &options, &Arc::default()).unwrap();
        let mut keys = HashSet::new();
        assert!(scan.units.iter().all(|unit| keys.insert((&unit.kind, &unit.unit.key))), "a key is there twice");
        Found { root: self.root.clone(), scan }
    }

    /// Everything about each file and folder that a scan could change. Reading may change when a
    /// file was last read, so that is left out.
    pub fn state(&self) -> Vec<String> {
        fn add(path: &Path, state: &mut Vec<String>) {
            let metadata = fs::symlink_metadata(path).unwrap();
            let (inode, links, blocks) = (metadata.ino(), metadata.nlink(), metadata.blocks());
            let modified = (metadata.mtime(), metadata.mtime_nsec());
            let changed = (metadata.ctime(), metadata.ctime_nsec());
            let size = metadata.size();
            state.push(format!("{} {inode} {links} {blocks} {size} {modified:?} {changed:?}", path.display()));
            if metadata.is_dir() {
                fs::read_dir(path).unwrap().for_each(|entry| add(&entry.unwrap().path(), state));
            }
        }
        let mut state = Vec::new();
        add(&self.root, &mut state);
        state.sort();
        state
    }
}

pub struct Found {
    root: PathBuf,
    pub scan: Scan,
}

impl Found {
    /// The units of one kind by where they are, relative to the fixture, or by key if they are spread.
    pub fn units(&self, kind: &str) -> Vec<String> {
        let mut units: Vec<_> =
            self.scan.units.iter().filter(|unit| unit.kind == kind).map(|unit| self.place(&unit.unit)).collect();
        units.sort();
        units
    }

    pub fn large_folders(&self) -> Vec<String> {
        self.scan.large_folders.iter().map(|folder| self.relative(&folder.key)).collect()
    }

    pub fn projects(&self) -> Vec<String> {
        self.units("Git projects")
    }

    /// A unit by where it is, relative to the fixture, or by key if it is spread.
    pub fn unit(&self, unit: &str) -> &FoundUnit {
        self.scan.units.iter().find(|found| self.place(&found.unit) == unit).unwrap()
    }

    /// The parts of a unit that own at least one MiB, as `key: MiB`, relative to the fixture.
    pub fn sizes(&self, unit: &str) -> Vec<String> {
        let sizes = self.scan.sizes();
        let unit = self.unit(unit);
        let parts = unit.holders().zip(&unit.unit.parts).filter(|(holder, _)| sizes[*holder] >= MIB);
        parts.map(|(holder, part)| format!("{}: {}", self.relative(&part.key), sizes[holder] / MIB)).collect()
    }

    pub fn part(&self, unit: &str, key: &str) -> &Part {
        let unit = self.unit(unit);
        unit.unit.parts.iter().find(|part| self.relative(&part.key) == key).unwrap()
    }

    pub fn everything_else(&self) -> u64 {
        self.scan.everything_else() / MIB
    }

    fn place(&self, unit: &Unit) -> String {
        unit.place.as_ref().map_or_else(|| unit.key.clone(), |place| self.relative(&place.display().to_string()))
    }

    fn relative(&self, key: &str) -> String {
        key.replace(&format!("{}/", self.root.display()), "")
    }
}
