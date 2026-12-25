//! Scans real folders with a kind that claims whatever the test says.
#![expect(clippy::unwrap_used, reason = "a failed step must stop the test")]

use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Write,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::SystemTime,
};

use reclaim_core::{
    Disk, Error, Freed, Kind, LargeFolder, Noun, Options, Part, Progress, Rank, Scan, Unit, Words, scan,
};
use tempfile::TempDir;

const MIB: u64 = 1 << 20;
const WORDS: Words = Words {
    unit: Noun::new("unit", "units"),
    share_of: "",
    suggested: None,
    your_call: "",
    grows_back: "",
    grows_back_when: "",
};

/// On the disk that holds the build, because /tmp often can't make clones.
fn folder() -> TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
}

/// Claims folders for one unit whose parts are named after them.
#[derive(Default)]
struct Claims {
    parts: Vec<(&'static str, Rank, Vec<PathBuf>)>,
    set_apart: Vec<PathBuf>,
    kept_whole: Vec<PathBuf>,
}

impl Kind for Claims {
    fn name(&self) -> &'static str {
        "Claims"
    }

    fn words(&self) -> Words {
        WORDS
    }

    fn looks_for(&self) -> Vec<&'static str> {
        vec!["wanted"]
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        self.set_apart.iter().for_each(|folder| disk.set_apart(folder.clone()));
        self.kept_whole.iter().for_each(|folder| disk.keep_whole(folder.clone()));
        let part = |(key, rank, paths): &(&str, Rank, Vec<PathBuf>)| Part {
            key: (*key).to_owned(),
            name: (*key).to_owned(),
            what: Noun::new("claim", "claims"),
            evidence: None,
            rank: *rank,
            paths: paths.clone(),
            last_used: None,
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
    try_scan(folder, &Claims { parts, ..Claims::default() }).unwrap()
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

/// The kernel says that a range is shared, but not by how many files. macOS says what is a clone
/// without opening the file.
#[cfg(target_os = "linux")]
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

    // It may as well hold bytes of its own, so it counts in full, and the scan says how far it can be off.
    let bytes = fs::symlink_metadata(root.join("c/file")).unwrap().blocks() * 512;
    assert_eq!((size(&scan, "a") / MIB, size(&scan, "b"), size(&scan, "c")), (4, 0, bytes));
    assert_eq!(scan.unasked, reclaim_core::Unasked { files: 1, bytes });
}

/// No file shares bytes in memory, so nothing has to be asked.
#[cfg(target_os = "linux")]
#[test]
fn a_disk_that_can_not_share_bytes_leaves_no_doubt() {
    let root = tempfile::tempdir_in("/dev/shm").unwrap();
    let root = root.path();
    write(&root.join("a/file"), MIB);
    fs::set_permissions(root.join("a/file"), fs::Permissions::from_mode(0o000)).unwrap();
    let scan = scan_with(root, vec![("a", Rank::Project, vec![root.join("a")])]);
    assert_eq!(frees(&scan, &["a"]), exactly(size(&scan, "a")));
    assert_eq!(scan.unasked, reclaim_core::Unasked::default());
}

/// macOS doesn't say whether a clone still has a partner, so there the first answer is "up to".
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
    let possible = if cfg!(target_os = "linux") { 0 } else { 4 };
    let freed = frees(&one, &["a"]);
    assert_eq!((size(&one, "a") / MIB, freed.at_least / MIB, freed.at_most / MIB), (4, 0, possible));

    // With two copies in the folder, nothing says there is a third.
    clone(&root.join("outside/file"), &root.join("scanned/b/file"));
    let two = scan_with(&scanned, parts(&["a", "b"]));
    let both = frees(&two, &["a", "b"]);
    assert_eq!((both.at_least / MIB, both.at_most / MIB), (0, 4));
}

/// macOS only says which files are full clones.
#[cfg(target_os = "linux")]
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
        kept_whole: Vec::new(),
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
        ("loser", Rank::Application, vec![project.clone()]),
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

#[cfg(target_os = "linux")]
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

/// Makes files that take space without being written. Each is too small to be a row of its own.
fn fill(folder: &Path, megabytes: u64) {
    fs::create_dir_all(folder).unwrap();
    for number in 0..megabytes.div_ceil(600) {
        allocate(&folder.join(format!("file-{number}")), megabytes.min(600));
    }
}

fn allocate(path: &Path, megabytes: u64) {
    let file = File::create(path).unwrap();
    rustix::fs::fallocate(&file, rustix::fs::FallocateFlags::empty(), 0, megabytes * 1_000_000).unwrap();
}

/// Scans `root` with the home folder inside it, and returns the paths of its large folders.
fn large_folders(root: &Path, kind: &Claims) -> (Scan, Vec<PathBuf>) {
    fs::create_dir_all(root.join("home")).unwrap();
    let options = Options { folder: Some(root.to_path_buf()), home: root.join("home"), threads: 4 };
    let scan = scan(&[kind], &options, &Arc::default()).unwrap();
    let counted = scan.sizes().iter().sum::<u64>() + scan.everything_else();
    assert_eq!(counted, disk_usage(root), "every byte has one owner");
    let root = root.canonicalize().unwrap();
    let paths = scan.large_folders.iter().map(|folder| folder.path.strip_prefix(&root).unwrap().to_path_buf());
    let paths = paths.collect();
    (scan, paths)
}

#[test]
fn a_folder_is_opened_when_it_has_two_large_ones_inside() {
    let root = folder();
    let root = root.path();
    fill(&root.join("home/trips/2026-01-05-photo-import/raw/one"), 1200);
    let (_, paths) = large_folders(root, &Claims::default());
    assert_eq!(paths, [Path::new("home/trips")]);

    fill(&root.join("home/trips/2026-02-11-video"), 1200);
    let (scan, paths) = large_folders(root, &Claims::default());
    assert_eq!(paths, [Path::new("home/trips/2026-01-05-photo-import"), Path::new("home/trips/2026-02-11-video")]);
    let LargeFolder { key, path, holder, units_inside } = &scan.large_folders[0];
    assert_eq!((key.as_str(), units_inside.len()), (path.to_str().unwrap(), 0));
    assert_eq!(scan.frees(&[*holder]), exactly(scan.sizes()[*holder]));
}

#[test]
fn the_home_folder_and_those_around_it_are_never_a_row() {
    let root = folder();
    let root = root.path();
    fill(&root.join("home"), 1200);
    let (scan, paths) = large_folders(root, &Claims::default());
    assert_eq!(paths, [""; 0].map(PathBuf::from));
    assert!(scan.everything_else() >= 1_200_000_000);
}

fn gigabytes(bytes: u64) -> f64 {
    (bytes as f64 / 1e8).round() / 10.0
}

/// The large files, relative to `root`.
fn large_files(root: &Path, scan: &Scan) -> Vec<PathBuf> {
    let root = root.canonicalize().unwrap();
    scan.large_files.iter().map(|file| file.path.strip_prefix(&root).unwrap().to_path_buf()).collect()
}

#[test]
fn a_folder_that_a_tool_made_is_one_row() {
    let root = folder();
    let root = root.path();
    let output = root.join("home/output");
    fill(&output.join("debug/deps"), 1200);
    fill(&output.join("release/deps"), 1200);
    allocate(&output.join("release/library"), 1000);
    symlink(&output, root.join("link")).unwrap();
    let (scan, paths) = large_folders(root, &Claims { kept_whole: vec![root.join("link")], ..Claims::default() });
    assert_eq!(paths, [Path::new("home/output")]);
    assert_eq!((gigabytes(scan.sizes()[0]), scan.large_files.len()), (3.4, 0));

    let (_, paths) = large_folders(root, &Claims::default());
    assert_eq!(paths, [Path::new("home/output/debug"), Path::new("home/output/release")]);
}

/// The project makes the scan look inside, and what it finds there still has names only a tool knows.
#[test]
fn a_folder_that_a_tool_made_is_opened_only_as_far_as_a_part_needs() {
    let root = folder();
    let root = root.path();
    let output = root.join("home/output");
    for folder in ["debug/deps", "debug/incremental", "release/deps"] {
        fill(&output.join(folder), 1200);
    }
    allocate(&output.join("dump"), 1500);
    fill(&output.join("project"), 100);
    let kind = Claims {
        parts: vec![("project", Rank::Project, vec![output.join("project")])],
        kept_whole: vec![output],
        ..Claims::default()
    };
    let (scan, paths) = large_folders(root, &kind);
    assert_eq!(paths, [Path::new("home/output/debug"), Path::new("home/output/release")]);
    assert_eq!(large_files(root, &scan), [Path::new("home/output/dump")]);
}

#[test]
fn a_large_file_counts_for_the_large_folder_it_is_in() {
    let root = folder();
    let root = root.path();
    let scratch = root.join("home/scratch");
    fill(&scratch.join("2026-01-05-photo-import/raw"), 1200);
    allocate(&scratch.join("2026-01-05-photo-import/archive"), 1500);
    // Less than 1 GB besides the file, so there the file is what matters.
    fill(&scratch.join("2026-02-11-video/clips"), 300);
    allocate(&scratch.join("2026-02-11-video/film"), 1300);

    let (scan, paths) = large_folders(root, &Claims::default());
    assert_eq!(paths, [Path::new("home/scratch/2026-01-05-photo-import")]);
    assert_eq!(large_files(root, &scan), [Path::new("home/scratch/2026-02-11-video/film")]);
    assert_eq!(scan.sizes().into_iter().map(gigabytes).collect::<Vec<_>>(), [2.7, 1.3]);
    assert_eq!(scan.frees(&[0]), exactly(scan.sizes()[0]));
}

/// Opening the folder would only show the films, and nothing would show the pictures.
#[test]
fn a_folder_stays_a_row_when_only_large_files_are_large_inside() {
    let root = folder();
    let root = root.path();
    let trip = root.join("home/trip");
    fill(&trip, 1200);
    for name in ["clips", "drone"] {
        fs::create_dir(trip.join(name)).unwrap();
        allocate(&trip.join(name).join("film"), 1100);
    }
    let (scan, paths) = large_folders(root, &Claims::default());
    assert_eq!(paths, [Path::new("home/trip")]);
    assert_eq!((gigabytes(scan.sizes()[0]), scan.large_files.len()), (3.4, 0));
}

/// The folder can't be removed as a whole, so its row can't stand for the large files.
#[test]
fn a_large_file_beside_a_project_has_its_own_row() {
    let root = folder();
    let root = root.path();
    let work = root.join("home/work");
    fill(&work, 1200);
    fill(&work.join("project"), 100);
    fs::create_dir(work.join("clips")).unwrap();
    allocate(&work.join("clips/film"), 1100);
    allocate(&work.join("dump"), 2000);
    let kind = Claims { parts: vec![("project", Rank::Project, vec![work.join("project")])], ..Claims::default() };
    let (scan, paths) = large_folders(root, &kind);
    assert_eq!(paths, [Path::new("home/work")]);
    assert_eq!(large_files(root, &scan), [Path::new("home/work/clips/film"), Path::new("home/work/dump")]);
    assert_eq!(scan.sizes().into_iter().map(gigabytes).collect::<Vec<_>>(), [0.1, 1.2, 1.1, 2.0]);
}

#[test]
fn a_folder_of_large_files_shows_the_files() {
    let root = folder();
    let root = root.path();
    fs::create_dir_all(root.join("home/media/films")).unwrap();
    for name in ["one", "two"] {
        allocate(&root.join("home/media/films").join(name), 1000);
    }
    let (scan, paths) = large_folders(root, &Claims::default());
    assert_eq!(paths, [""; 0].map(PathBuf::from));
    assert_eq!(large_files(root, &scan), [Path::new("home/media/films/one"), Path::new("home/media/films/two")]);
}

#[test]
fn a_large_file_with_a_name_outside_the_folder_is_not_freed_with_it() {
    let root = folder();
    let root = root.path();
    fill(&root.join("home/scratch"), 1200);
    allocate(&root.join("home/scratch/film"), 1000);
    fs::hard_link(root.join("home/scratch/film"), root.join("home/film")).unwrap();
    let (scan, paths) = large_folders(root, &Claims::default());
    assert_eq!(paths, [Path::new("home/scratch")]);
    assert_eq!((gigabytes(scan.sizes()[0]), gigabytes(scan.frees(&[0]).at_most)), (2.2, 1.2));
}

#[test]
fn a_part_inside_a_large_folder_is_not_part_of_it() {
    let root = folder();
    let root = root.path();
    // One holds a project beside a large folder, and the other beside large files.
    for scratch in ["home/one", "home/two"] {
        fill(&root.join(scratch).join("worktree"), 600);
    }
    fill(&root.join("home/one/output/deps"), 1200);
    fill(&root.join("home/two"), 1200);

    let project = ["one", "two"].map(|scratch| root.join("home").join(scratch).join("worktree")).to_vec();
    let kind = Claims { parts: vec![("project", Rank::Project, project)], ..Claims::default() };
    let (scan, paths) = large_folders(root, &kind);
    assert_eq!(paths, [Path::new("home/one/output"), Path::new("home/two")]);
    assert_eq!(
        scan.large_folders.iter().map(|folder| folder.units_inside.clone()).collect::<Vec<_>>(),
        [vec![], vec![0]]
    );
    let sizes = scan.sizes();
    assert!((1_200_000_000..1_201_000_000).contains(&sizes[scan.large_folders[1].holder]));
    assert!((1_200_000_000..1_201_000_000).contains(&size(&scan, "project")));
}

#[test]
fn a_repository_set_apart_from_a_project_can_be_a_large_folder() {
    let root = folder();
    let root = root.path();
    let project = root.join("home/project");
    fill(&project.join("output"), 600);
    fill(&project.join("output/other"), 1200);
    let kind = Claims {
        parts: vec![("project", Rank::Project, vec![project.clone()])],
        set_apart: vec![project.join("output/other")],
        kept_whole: vec![project.join("output")],
    };
    let (scan, paths) = large_folders(root, &kind);
    assert_eq!(paths, [Path::new("home/project/output/other")]);
    assert!((600_000_000..601_000_000).contains(&size(&scan, "project")));
}

#[test]
fn bytes_shared_with_a_project_do_not_count_for_a_large_folder() {
    let root = folder();
    let root = root.path();
    let (project, scratch) = (root.join("home/project"), root.join("home/scratch"));
    fill(&project, 600);
    fill(&scratch, 600);
    fs::hard_link(project.join("file-0"), scratch.join("shared")).unwrap();
    let kind = Claims { parts: vec![("project", Rank::Project, vec![project])], ..Claims::default() };
    assert_eq!(large_folders(root, &kind).1, [""; 0].map(PathBuf::from));

    allocate(&scratch.join("more"), 600);
    let (scan, paths) = large_folders(root, &kind);
    assert_eq!(paths, [Path::new("home/scratch")]);
    let folder = scan.large_folders[0].holder;
    let project = holder(&scan, "project");
    let in_units_of_600 = |freed: Freed| freed.at_least / 600_000_000;
    assert_eq!(scan.sizes()[folder] / 600_000_000, 2);
    assert_eq!((in_units_of_600(scan.frees(&[folder])), in_units_of_600(scan.frees(&[project]))), (2, 0));
    assert_eq!(in_units_of_600(scan.frees(&[folder, project])), 3);
}

#[test]
fn a_large_file_is_one_row_whatever_it_is_called() {
    let root = folder();
    let root = root.path();
    write(&root.join("small"), MIB);
    allocate(&root.join("video"), 1000);
    fs::hard_link(root.join("video"), root.join("another-name")).unwrap();

    let scan = scan_with(root, vec![]);
    let [file] = scan.large_files.as_slice() else { panic!("{:?}", scan.large_files) };
    assert_eq!(file.path, root.join("another-name").canonicalize().unwrap());
    assert!(scan.sizes()[file.holder] >= 1_000_000_000);
    assert_eq!(scan.everything_else() / MIB, 1);
    assert_eq!(scan.frees(&[file.holder]), exactly(scan.sizes()[file.holder]));
}

#[test]
fn clones_of_a_large_file_have_the_same_owner_in_every_scan() {
    let root = folder();
    let root = root.path();
    // Clones share nothing unless something was written.
    let mut file = File::create(root.join("e")).unwrap();
    let block = vec![7; 10_000_000];
    (0..100).for_each(|_| file.write_all(&block).unwrap());
    for name in ["d", "c", "b", "a"] {
        clone(&root.join("e"), &root.join(name));
    }
    for _ in 0..5 {
        let scan = scan_with(root, vec![]);
        let names: Vec<_> = scan.large_files.iter().filter_map(|file| file.path.file_name()?.to_str()).collect();
        assert_eq!(names, ["a", "b", "c", "d", "e"]);
        let sizes: Vec<_> = scan.sizes().iter().map(|size| size / 1_000_000_000).collect();
        assert_eq!(sizes, [1, 0, 0, 0, 0]);
    }
}

/// Cancels the scan before the first walk.
struct Canceller(Arc<Progress>);

impl Kind for Canceller {
    fn name(&self) -> &'static str {
        "Canceller"
    }

    fn words(&self) -> Words {
        WORDS
    }

    fn looks_for(&self) -> Vec<&'static str> {
        self.0.cancel();
        Vec::new()
    }

    fn find(&self, _: &Disk) -> Vec<Unit> {
        Vec::new()
    }
}

#[test]
fn a_cancelled_scan_stops_and_has_no_result() {
    let root = folder();
    let folders = 1000;
    (0..folders).for_each(|number| fs::create_dir(root.path().join(number.to_string())).unwrap());
    let options = Options { folder: Some(root.path().to_path_buf()), home: root.path().to_path_buf(), threads: 1 };
    let progress = Arc::new(Progress::default());
    assert!(scan(&[], &options, &progress).is_ok());
    assert!(progress.found() > folders && progress.measured() > folders);

    let progress = Arc::new(Progress::default());
    let canceller = Canceller(Arc::clone(&progress));
    assert!(matches!(scan(&[&canceller], &options, &progress), Err(Error::Cancelled)));
    assert!(progress.found() < folders, "the walk went on");
}

/// Writes into its temporary folder, and maybe learns while it works that nobody waits for it.
struct Writer {
    progress: Arc<Progress>,
    is_abandoned: bool,
    folder: Mutex<PathBuf>,
}

impl Kind for Writer {
    fn name(&self) -> &'static str {
        "Writer"
    }

    fn words(&self) -> Words {
        WORDS
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        let folder = disk.temporary_folder().unwrap();
        fs::create_dir(folder.join("inside")).unwrap();
        fs::write(folder.join("inside/file"), "text").unwrap();
        assert_eq!(disk.temporary_folder().unwrap(), folder);
        if self.is_abandoned {
            self.progress.abandon();
            assert!(!folder.exists());
            assert!(disk.temporary_folder().is_err());
        }
        *self.folder.lock().unwrap() = folder;
        Vec::new()
    }
}

#[test]
fn temporary_files_go_with_the_kind_or_when_nobody_waits_for_it() {
    let root = folder();
    write(&root.path().join("file"), MIB);
    let options = Options { folder: Some(root.path().to_path_buf()), home: root.path().to_path_buf(), threads: 1 };
    for is_abandoned in [false, true] {
        let writer = Writer { progress: Arc::default(), is_abandoned, folder: Mutex::default() };
        let scan = scan(&[&writer], &options, &writer.progress);
        assert_eq!(scan.is_ok(), !is_abandoned);
        let folder = writer.folder.into_inner().unwrap();
        assert!(folder.is_absolute() && !folder.exists(), "{}", folder.display());
    }
}

/// Notes what a scan says it is doing, before, during and after it waits for something.
struct Waiter {
    progress: Arc<Progress>,
    said: Mutex<Vec<Option<String>>>,
}

impl Kind for Waiter {
    fn name(&self) -> &'static str {
        "Waiters"
    }

    fn words(&self) -> Words {
        WORDS
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        let note = || self.said.lock().unwrap().push(self.progress.doing());
        note();
        disk.doing("Asking someone", note);
        note();
        Vec::new()
    }
}

#[test]
fn a_scan_says_which_kind_is_at_work_and_what_it_waits_for() {
    let root = folder();
    write(&root.path().join("file"), MIB);
    let waiter = Waiter { progress: Arc::default(), said: Mutex::default() };
    let options = Options { folder: Some(root.path().to_path_buf()), home: root.path().to_path_buf(), threads: 1 };
    scan(&[&waiter], &options, &waiter.progress).unwrap();
    let said: Vec<_> = waiter.said.lock().unwrap().iter().flatten().cloned().collect();
    assert_eq!(said, ["Looking at: Waiters", "Asking someone", "Looking at: Waiters"]);
    assert_eq!(waiter.progress.doing(), None);
    assert_eq!(waiter.progress.text(), "Scanning. 2 of 2 files and folders measured");
}

/// Trap 16. What a scan says about places can be compared, although the home folder is a link here.
#[test]
fn a_scan_knows_the_home_folder_without_links_and_when_it_was_made() {
    let root = folder();
    let real = root.path().canonicalize().unwrap().join("real");
    write(&real.join("file"), MIB);
    let link = root.path().join("link");
    symlink(&real, &link).unwrap();
    let before = SystemTime::now();
    let options = Options { folder: Some(link.clone()), home: link, threads: 1 };
    let scan = scan(&[], &options, &Arc::default()).unwrap();
    assert_eq!((&scan.root, &scan.home), (&real, &real));
    assert!(before <= scan.made && scan.made <= SystemTime::now());
}
