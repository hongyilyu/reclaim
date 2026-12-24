//! Scans real folders with a kind that claims whatever the test says.
#![expect(clippy::unwrap_used, reason = "a failed step must stop the test")]

use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Write,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    sync::Arc,
};

use reclaim_core::{Disk, Error, Freed, Kind, Options, Part, Progress, Rank, Scan, Unit, scan};
use tempfile::TempDir;

const MIB: u64 = 1 << 20;

/// On the disk that holds the build, because /tmp often can't make clones.
fn folder() -> TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
}

/// Claims folders for one unit whose parts are named after them.
#[derive(Default)]
struct Claims {
    parts: Vec<(&'static str, Rank, Vec<PathBuf>)>,
    set_apart: Vec<PathBuf>,
}

impl Kind for Claims {
    fn name(&self) -> &'static str {
        "Claims"
    }

    fn looks_for(&self) -> Vec<&'static str> {
        vec!["wanted"]
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        self.set_apart.iter().for_each(|folder| disk.set_apart(folder.clone()));
        let part = |(key, rank, paths): &(&str, Rank, Vec<PathBuf>)| Part {
            key: (*key).to_owned(),
            name: (*key).to_owned(),
            rank: *rank,
            paths: paths.clone(),
            finding: None,
        };
        let found = disk.named("wanted").iter().map(|path| path.display().to_string()).collect::<Vec<_>>().join(" ");
        vec![Unit { key: "unit".to_owned(), name: found, place: None, parts: self.parts.iter().map(part).collect() }]
    }
}

fn try_scan(folder: &Path, kind: &Claims) -> Result<Scan, Error> {
    let home = folder.parent().unwrap().to_path_buf();
    scan(&[kind], &Options { folder: Some(folder.to_path_buf()), home, threads: 4 }, &Arc::default())
}

fn scan_with(folder: &Path, parts: Vec<(&'static str, Rank, Vec<PathBuf>)>) -> Scan {
    try_scan(folder, &Claims { parts, set_apart: Vec::new() }).unwrap()
}

fn size(scan: &Scan, key: &str) -> u64 {
    scan.sizes()[holder(scan, key)]
}

fn holder(scan: &Scan, key: &str) -> usize {
    scan.units[0].unit.parts.iter().position(|part| part.key == key).unwrap()
}

fn frees(scan: &Scan, keys: &[&str]) -> Freed {
    scan.frees(&keys.iter().map(|key| holder(scan, key)).collect::<Vec<_>>())
}

fn exactly(bytes: u64) -> Freed {
    Freed { at_least: bytes, at_most: bytes }
}

fn write(path: &Path, bytes: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut file = File::create(path).unwrap();
    file.write_all(&vec![7; usize::try_from(bytes).unwrap()]).unwrap();
    // Until it is written, the file system can hold more space than the file needs.
    file.sync_all().unwrap();
}

/// Makes a copy that shares its bytes with the original, or fails the test.
fn clone(from: &Path, to: &Path) {
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    #[cfg(target_os = "linux")]
    if let Err(error) = rustix::fs::ioctl_ficlone(File::create(to).unwrap(), File::open(from).unwrap()) {
        panic!("this test needs a target folder on a disk that can clone files, such as XFS or btrfs: {error}");
    }
    #[cfg(target_os = "macos")]
    fs::copy(from, to).unwrap();
}

/// What `du` counts: every inode once.
fn disk_usage(folder: &Path) -> u64 {
    fn add(path: &Path, seen: &mut BTreeSet<u64>) -> u64 {
        let metadata = fs::symlink_metadata(path).unwrap();
        let own = if seen.insert(metadata.ino()) { metadata.blocks() * 512 } else { 0 };
        let inside = |entry: std::io::Result<fs::DirEntry>| add(&entry.unwrap().path(), seen);
        own + if metadata.is_dir() { fs::read_dir(path).unwrap().map(inside).sum() } else { 0 }
    }
    add(folder, &mut BTreeSet::new())
}

#[test]
fn the_rows_add_up_to_the_disk_and_count_a_hard_link_once() {
    let root = folder();
    let root = root.path();
    write(&root.join("project/file"), 3 * MIB);
    write(&root.join("cache/package"), 2 * MIB);
    write(&root.join("loose"), MIB);
    fs::hard_link(root.join("cache/package"), root.join("project/package")).unwrap();
    symlink("loose", root.join("link")).unwrap();

    let scan = scan_with(
        root,
        vec![("project", Rank::Project, vec![root.join("project")]), ("cache", Rank::Cache, vec![root.join("cache")])],
    );
    let counted = scan.sizes().iter().sum::<u64>() + scan.everything_else();
    assert_eq!(counted, disk_usage(root));
    assert_eq!(counted + scan.space.free + scan.remainder(), scan.space.size);
}

#[test]
fn a_linked_file_counts_under_the_cache_and_is_freed_only_with_both() {
    let root = folder();
    let root = root.path();
    write(&root.join("cache/package"), 2 * MIB);
    fs::create_dir(root.join("project")).unwrap();
    fs::hard_link(root.join("cache/package"), root.join("project/package")).unwrap();

    let parts =
        vec![("project", Rank::Project, vec![root.join("project")]), ("cache", Rank::Cache, vec![root.join("cache")])];
    let scan = scan_with(root, parts);
    assert_eq!((size(&scan, "cache") / MIB, size(&scan, "project") / MIB), (2, 0));
    assert_eq!((frees(&scan, &["cache"]).at_most / MIB, frees(&scan, &["project"]).at_most / MIB), (0, 0));
    assert_eq!(frees(&scan, &["cache", "project"]), exactly(size(&scan, "cache") + size(&scan, "project")));
}

#[test]
fn a_clone_counts_once_and_what_it_frees_is_at_most() {
    let root = folder();
    let root = root.path();
    write(&root.join("a/file"), 4 * MIB);
    clone(&root.join("a/file"), &root.join("b/file"));

    let parts = vec![("b", Rank::Application, vec![root.join("b")]), ("a", Rank::Project, vec![root.join("a")])];
    let scan = scan_with(root, parts);
    assert_eq!((size(&scan, "a") / MIB, size(&scan, "b") / MIB), (4, 0));
    assert_eq!((frees(&scan, &["a"]).at_most / MIB, frees(&scan, &["b"]).at_most / MIB), (0, 0));
    let both = frees(&scan, &["a", "b"]);
    assert_eq!((both.at_least / MIB, both.at_most / MIB), (0, 4));
}

/// The kernel says that a range is shared, but not by how many files.
#[test]
fn a_third_copy_that_can_not_be_opened_is_never_ignored() {
    let root = folder();
    let root = root.path();
    write(&root.join("a/file"), 4 * MIB);
    clone(&root.join("a/file"), &root.join("b/file"));
    clone(&root.join("a/file"), &root.join("c/file"));
    fs::set_permissions(root.join("c/file"), fs::Permissions::from_mode(0o000)).unwrap();
    assert!(File::open(root.join("c/file")).is_err(), "this test can't run as root");

    let parts = ["a", "b", "c"].map(|name| (name, Rank::Project, vec![root.join(name)])).to_vec();
    let scan = scan_with(root, parts);
    let without_the_third = frees(&scan, &["a", "b"]);
    assert_eq!((without_the_third.at_least / MIB, without_the_third.at_most / MIB), (0, 4));
    assert_eq!(frees(&scan, &["c"]).at_least / MIB, 0);
    assert!(scan.warnings.iter().any(|warning| warning.message.starts_with("1 files couldn't be asked")));
}

#[test]
fn copies_outside_the_scanned_folder_are_never_ignored() {
    let root = folder();
    let root = root.path();
    write(&root.join("outside/file"), 4 * MIB);
    clone(&root.join("outside/file"), &root.join("scanned/a/file"));
    let scanned = root.join("scanned");
    let parts = |names: &[&'static str]| {
        names.iter().map(|name| (*name, Rank::Project, vec![scanned.join(name)])).collect::<Vec<_>>()
    };

    // The kernel says the one copy in the folder is shared, so another holder must exist.
    let one = scan_with(&scanned, parts(&["a"]));
    assert_eq!((size(&one, "a") / MIB, frees(&one, &["a"]).at_most / MIB), (4, 0));

    // With two copies in the folder, nothing says there is a third.
    clone(&root.join("outside/file"), &root.join("scanned/b/file"));
    let two = scan_with(&scanned, parts(&["a", "b"]));
    let both = frees(&two, &["a", "b"]);
    assert_eq!((both.at_least / MIB, both.at_most / MIB), (0, 4));
}

#[test]
fn a_clone_that_was_partly_rewritten_shares_the_rest() {
    let root = folder();
    let root = root.path();
    write(&root.join("a/file"), 4 * MIB);
    clone(&root.join("a/file"), &root.join("b/file"));
    let mut rewritten = File::options().write(true).open(root.join("b/file")).unwrap();
    rewritten.write_all(&vec![9; MIB as usize]).unwrap();
    rewritten.sync_all().unwrap();

    let parts = ["a", "b"].map(|name| (name, Rank::Project, vec![root.join(name)])).to_vec();
    let scan = scan_with(root, parts);
    assert_eq!((size(&scan, "a") / MIB, size(&scan, "b") / MIB), (4, 1));
    let both = frees(&scan, &["a", "b"]);
    assert_eq!((both.at_least / MIB, both.at_most / MIB), (2, 5));
}

#[test]
fn the_deepest_claim_wins_and_a_claim_can_be_a_single_file() {
    let root = folder();
    let root = root.path();
    write(&root.join("app/data"), MIB);
    write(&root.join("app/projects/one/file"), 2 * MIB);
    write(&root.join("app/projects/one/plugin/file"), 4 * MIB);
    write(&root.join("bin/app"), 8 * MIB);
    write(&root.join("bin/other"), 16 * MIB);

    let kind = Claims {
        parts: vec![
            ("app", Rank::Application, vec![root.join("app"), root.join("bin/app")]),
            ("project", Rank::Project, vec![root.join("app/projects/one")]),
        ],
        set_apart: vec![root.join("app/projects/one/plugin")],
    };
    let scan = try_scan(root, &kind).unwrap();
    assert_eq!((size(&scan, "app") / MIB, size(&scan, "project") / MIB), (9, 2));
    assert_eq!(scan.everything_else() / MIB, 20);
}

#[test]
fn parts_that_claim_nothing_here_are_left_out_and_a_branch_stays() {
    let root = folder();
    let root = root.path();
    write(&root.join("scanned/project/file"), MIB);
    write(&root.join("outside/file"), MIB);
    let project = root.join("scanned/project");
    let parts = vec![
        ("loser", Rank::LooseBuildOutput, vec![project.clone()]),
        ("winner", Rank::Project, vec![project]),
        ("missing", Rank::Project, vec![root.join("scanned/missing")]),
        ("outside", Rank::Project, vec![root.join("outside")]),
        ("branch", Rank::Project, vec![]),
    ];
    let scan = scan_with(&root.join("scanned"), parts);
    let keys: Vec<_> = scan.units[0].unit.parts.iter().map(|part| part.key.as_str()).collect();
    assert_eq!(keys, ["winner", "branch"]);
    assert_eq!((size(&scan, "winner") / MIB, size(&scan, "branch")), (1, 0));

    let nothing_here = scan_with(&root.join("scanned"), vec![("outside", Rank::Project, vec![root.join("outside")])]);
    assert_eq!(nothing_here.units, []);
}

#[test]
fn a_root_or_a_claim_can_be_a_symbolic_link() {
    let root = folder();
    let root = root.path();
    write(&root.join("real/project/file"), MIB);
    write(&root.join("real/wanted"), 1);
    symlink(root.join("real"), root.join("link")).unwrap();

    let scan = scan_with(&root.join("link"), vec![("project", Rank::Project, vec![root.join("link/project")])]);
    assert_eq!(size(&scan, "project") / MIB, 1);
    let real = root.join("real").canonicalize().unwrap();
    assert_eq!(scan.units[0].unit.name, real.join("wanted").display().to_string());
}

#[test]
fn a_root_with_nothing_to_scan_is_an_error() {
    let root = folder();
    let root = root.path();
    write(&root.join("file"), 1);
    fs::create_dir(root.join("empty")).unwrap();
    let error = |path: PathBuf| try_scan(&path, &Claims::default()).unwrap_err();

    assert!(matches!(error(root.join("mistyped")), Error::Unreadable { .. }));
    assert!(matches!(error(root.join("empty")), Error::Empty(_)));
    assert!(matches!(error(root.join("file")), Error::NotAFolder(_)));
}

#[test]
fn folders_that_can_not_be_read_are_named() {
    let root = folder();
    let root = root.path();
    write(&root.join("file"), MIB);
    let (closed, listed) = (root.join("closed"), root.join("listed"));
    write(&closed.join("file"), MIB);
    write(&listed.join("file"), MIB);
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
    // This one shows its names, but not what they are.
    fs::set_permissions(&listed, fs::Permissions::from_mode(0o444)).unwrap();

    let scan = scan_with(root, vec![]);
    for folder in [&closed, &listed] {
        fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let named: Vec<_> = scan.unreadable.iter().map(|folder| (&folder.path, folder.reason.as_str())).collect();
    assert_eq!(named, [(&closed, "permission denied"), (&listed, "permission denied")]);
    assert_eq!(scan.everything_else() / MIB, 1);
}

#[test]
fn a_path_that_is_too_long_is_named_and_does_not_stop_the_scan() {
    use rustix::fs::{CWD, Mode, OFlags, mkdirat, openat};

    let root = folder();
    let root = root.path();
    write(&root.join("file"), MIB);
    let name = "n".repeat(250);
    let mut folder = openat(CWD, root, OFlags::RDONLY | OFlags::DIRECTORY, Mode::empty()).unwrap();
    for _ in 0..20 {
        mkdirat(&folder, &name, Mode::RWXU).unwrap();
        folder = openat(&folder, &name, OFlags::RDONLY | OFlags::DIRECTORY, Mode::empty()).unwrap();
    }

    let scan = scan_with(root, vec![]);
    assert_eq!(scan.unreadable.len(), 1, "{:?}", scan.unreadable);
    assert!(scan.unreadable[0].path.as_os_str().len() > 4000);
    assert_eq!(scan.everything_else() / MIB, 1);
}

#[test]
fn a_large_file_that_no_part_claims_is_shown_on_its_own() {
    let root = folder();
    let root = root.path();
    write(&root.join("small"), MIB);
    let video = File::create(root.join("video")).unwrap();
    rustix::fs::fallocate(&video, rustix::fs::FallocateFlags::empty(), 0, 1_000_000_000).unwrap();

    let scan = scan_with(root, vec![]);
    assert_eq!(scan.large_files, [root.join("video").canonicalize().unwrap()]);
    assert!(scan.sizes()[0] >= 1_000_000_000);
    assert_eq!(scan.everything_else() / MIB, 1);
    assert_eq!(scan.frees(&[0]), exactly(scan.sizes()[0]));
}

/// Cancels the scan before the first walk, and must not be asked for units after that.
struct Canceller(Arc<Progress>);

impl Kind for Canceller {
    fn name(&self) -> &'static str {
        "Canceller"
    }

    fn looks_for(&self) -> Vec<&'static str> {
        self.0.cancel();
        Vec::new()
    }

    fn find(&self, _: &Disk) -> Vec<Unit> {
        panic!("the walk went on after the scan was cancelled")
    }
}

#[test]
fn a_cancelled_scan_stops_and_has_no_result() {
    let root = folder();
    write(&root.path().join("file"), 1);
    let progress = Arc::new(Progress::default());
    let options = Options { folder: Some(root.path().to_path_buf()), home: root.path().to_path_buf(), threads: 1 };
    assert!(scan(&[], &options, &progress).is_ok());
    assert!(progress.found() > 0 && progress.measured() > 0);
    assert!(matches!(scan(&[&Canceller(Arc::clone(&progress))], &options, &progress), Err(Error::Cancelled)));
}
