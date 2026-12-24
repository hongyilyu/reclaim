//! The second walk: gives every byte to whoever claims the place where it is.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};

use dua_core::{Entry, Metadata, Options};

use crate::{
    Error, Progress,
    folders::{Folders, Rule},
    ledger::{FileId, Frees, Held, Holder, Ledger, Place, Table},
    sharing::Sharing,
    walk::{Tree, walk},
};

/// A file or folder of this size gets a row of its own when no part claims it.
pub(crate) const LARGE: u64 = 1_000_000_000;

/// Who claims which folders and files. `None` stands for a folder that was set apart.
pub(crate) type Claims = HashMap<PathBuf, Option<Holder>>;

/// What the walk has to know before it starts.
pub(crate) struct Plan {
    pub(crate) home: PathBuf,
    pub(crate) claims: Claims,
    /// How many parts there are.
    pub(crate) parts: usize,
    /// Folders a tool made, so that no row is about something inside them.
    pub(crate) kept_whole: HashSet<PathBuf>,
    pub(crate) threads: usize,
}

pub(crate) struct Measured {
    pub(crate) held: Vec<Held>,
    /// Numbered from the last part on.
    pub(crate) large_folders: Vec<PathBuf>,
    /// Numbered from the last large folder on.
    pub(crate) large_files: Vec<PathBuf>,
    pub(crate) unreadable: BTreeMap<PathBuf, io::ErrorKind>,
    /// How many files couldn't be asked what they share.
    pub(crate) unasked: u64,
}

struct Meter {
    tree: Arc<Tree>,
    plan: Plan,
    progress: Arc<Progress>,
    sharing: Sharing,
    ledger: Ledger,
    folders: Mutex<Folders>,
    /// Bytes that only this part holds, for each part.
    unshared: Vec<AtomicU64>,
    entered: Mutex<HashSet<FileId>>,
    /// The number of each large file, and the first of its names by path.
    large_files: Mutex<HashMap<FileId, (usize, PathBuf)>>,
    unreadable: Mutex<BTreeMap<PathBuf, io::ErrorKind>>,
    unasked: AtomicU64,
}

pub(crate) fn measure(tree: &Arc<Tree>, plan: Plan, progress: &Arc<Progress>) -> Result<Measured, Error> {
    let threads = plan.threads;
    let meter = Arc::new(Meter {
        tree: Arc::clone(tree),
        unshared: (0..plan.parts).map(|_| AtomicU64::new(0)).collect(),
        plan,
        progress: Arc::clone(progress),
        sharing: Sharing::new(),
        ledger: Ledger::new(),
        folders: Mutex::default(),
        entered: Mutex::default(),
        large_files: Mutex::default(),
        unreadable: Mutex::default(),
        unasked: AtomicU64::new(0),
    });
    #[cfg_attr(not(target_os = "macos"), expect(unused_mut))]
    let mut options = Options::default();
    #[cfg(target_os = "macos")]
    {
        options.apfs_clone_metadata = true;
    }
    let (visitor, doorman) = (Arc::clone(&meter), Arc::clone(&meter));
    walk(
        tree,
        options,
        threads,
        progress,
        move |batch| visitor.visit(batch),
        move |entry, path, metadata| doorman.enter(entry, path, metadata),
    )?;

    // The walk has ended and dropped its two copies.
    let meter = Arc::into_inner(meter).ok_or_else(|| Error::Walk(io::Error::other("a worker is still running")))?;
    Ok(meter.finish())
}

impl Meter {
    fn visit(&self, batch: Vec<Result<Entry, dua_core::Error>>) {
        self.progress.add_measured(batch.len());
        let mut entries = Vec::with_capacity(batch.len());
        for entry in batch {
            match entry {
                Ok(entry) => entries.push(entry),
                Err(error) => self.could_not_read(error.path().unwrap_or(&self.tree.root), error.io_error()),
            }
        }
        for entries in entries.chunk_by(|a, b| a.parent_directory_id == b.parent_directory_id) {
            // Only the scanned folder itself has none.
            let Some(folder) = entries[0].parent_directory_id else { continue };
            let (place, is_kept_whole) = lock(&self.folders).place(folder.index());
            let mut unshared = 0;
            for entry in entries.iter().filter(|entry| !entry.file_type.is_dir()) {
                match &entry.metadata {
                    Some(Ok(metadata)) => unshared += self.count_file(entry, metadata, place, is_kept_whole),
                    Some(Err(error)) => self.could_not_read(&entry.parent_path, error),
                    None => {}
                }
            }
            self.add_unshared(place, unshared);
        }
    }

    /// Counts a file for whoever holds it. Bytes that only the `folder` it is in holds are left to
    /// the caller, who adds them up for all files in that folder.
    fn count_file(&self, entry: &Entry, metadata: &Metadata, folder: Place, is_kept_whole: bool) -> u64 {
        let allocated = metadata.blocks() * 512;
        if allocated == 0 || !self.tree.holds(metadata.dev()) {
            return 0;
        }
        let path = entry.path();
        let id = (metadata.dev(), metadata.ino());
        let mut place = self.plan.claims.get(&path).copied().flatten().map_or(folder, Place::Part);
        if allocated >= LARGE && !is_kept_whole && matches!(place, Place::Folder(_)) {
            place = self.add_large_file(id, &path);
        }

        let links = metadata.nlink();
        if links > 1 && !self.ledger.add_name(id, place, links, allocated) {
            return 0;
        }
        let shared = if entry.file_type.is_file() { self.sharing.of(&path, metadata) } else { Some(Vec::new()) };
        if shared.is_none() {
            self.unasked.fetch_add(1, Relaxed);
        }
        if links == 1 {
            if place == folder && shared.as_ref().is_some_and(Vec::is_empty) {
                return allocated;
            }
            self.ledger.add_name(id, place, links, allocated);
        }
        self.ledger.set_shared(id, shared);
        0
    }

    /// All names of a large file are one row.
    fn add_large_file(&self, id: FileId, path: &Path) -> Place {
        let mut files = lock(&self.large_files);
        let next = files.len();
        let (number, first) = files.entry(id).or_insert_with(|| (next, path.to_path_buf()));
        if path < first.as_path() {
            *first = path.to_path_buf();
        }
        Place::LargeFile(*number)
    }

    fn enter(&self, entry: &Entry, path: &Path, metadata: io::Result<&std::fs::Metadata>) -> bool {
        let metadata = match metadata {
            Ok(metadata) => metadata,
            Err(error) => {
                self.could_not_read(path, &error);
                return false;
            }
        };
        let Some(id) = entry.directory_id else { return false };
        // A bind mount shows the same folder under two paths.
        if !lock(&self.entered).insert((metadata.dev(), metadata.ino())) {
            return false;
        }
        let parent = entry.parent_directory_id.map(|parent| parent.index());
        // The scanned folder can be inside a claim. Any other folder learns that from the one around it.
        let claims = path.ancestors().take(if parent.is_some() { 1 } else { usize::MAX });
        let claim = claims.clone().find_map(|folder| self.plan.claims.get(folder)).copied();
        let is_kept_whole = claims.into_iter().any(|folder| self.plan.kept_whole.contains(folder));
        let name = if parent.is_some() { &entry.file_name } else { path.as_os_str() };
        let place = lock(&self.folders).add(id.index(), parent, name, claim, is_kept_whole);
        self.add_unshared(place, metadata.blocks() * 512);
        true
    }

    /// Adds bytes that only this part or folder holds.
    fn add_unshared(&self, place: Place, bytes: u64) {
        match place {
            Place::Part(part) => drop(self.unshared[part].fetch_add(bytes, Relaxed)),
            Place::Folder(folder) => lock(&self.folders).add_bytes(folder, bytes),
            Place::LargeFile(_) => unreachable!("large files are in the ledger"),
        }
    }

    fn could_not_read(&self, folder: &Path, error: &io::Error) {
        // Something that disappeared during the walk takes no space.
        if error.kind() != io::ErrorKind::NotFound {
            lock(&self.unreadable).entry(folder.to_path_buf()).or_insert(error.kind());
        }
    }

    /// Picks the large folders and gives everything its final number: parts, then large folders,
    /// then large files, each in the same order for every scan of the same disk.
    fn finish(self) -> Measured {
        let folders = into_inner(self.folders);
        let places = self.ledger.settle();
        // Bytes that a part holds are its own. Any others count for the first folder that holds them.
        let shared = places.iter().filter_map(|(places, _, bytes)| {
            let in_folders = places.iter().map_while(|place| match place {
                Place::Folder(folder) => Some(*folder),
                Place::Part(_) | Place::LargeFile(_) => None,
            });
            in_folders.min_by_key(|folder| folders.path(*folder)).map(|folder| (folder, bytes))
        });
        let rule = Rule { home: &self.plan.home, claims: &self.plan.claims, kept_whole: &self.plan.kept_whole };
        let rows = folders.choose(&rule, shared);
        let rows_around = folders.rows_around(&rows);

        let mut large_files: Vec<_> = into_inner(self.large_files).into_values().map(|(at, path)| (path, at)).collect();
        large_files.sort_unstable();
        let mut order = vec![0; large_files.len()];
        for (sorted, (_, at)) in large_files.iter().enumerate() {
            order[*at] = sorted;
        }

        let holder = |place| match place {
            Place::Part(part) => Some(part),
            Place::Folder(folder) => rows_around[folder].map(|row| self.plan.parts + row),
            Place::LargeFile(file) => Some(self.plan.parts + rows.len() + order[file]),
        };
        let mut held = Table::default();
        let mut add = |places: &[Place], frees, bytes| {
            let mut holders: Vec<_> = places.iter().filter_map(|place| holder(*place)).collect();
            holders.sort_unstable();
            holders.dedup();
            // Nobody can select what is in everything else, so it keeps the bytes.
            let frees = if places.iter().any(|place| holder(*place).is_none()) { Frees::Never } else { frees };
            held.add(holders, frees, bytes);
        };
        for (part, bytes) in self.unshared.into_iter().enumerate() {
            add(&[Place::Part(part)], Frees::Always, bytes.into_inner());
        }
        folders.unclaimed().for_each(|(folder, bytes)| add(&[folder], Frees::Always, bytes));
        places.iter().for_each(|(places, frees, bytes)| add(places, frees, bytes));

        Measured {
            held: held.into_held(),
            large_folders: rows.into_iter().map(|(path, _)| path).collect(),
            large_files: large_files.into_iter().map(|(path, _)| path).collect(),
            unreadable: into_inner(self.unreadable),
            unasked: self.unasked.into_inner(),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn into_inner<T>(mutex: Mutex<T>) -> T {
    mutex.into_inner().unwrap_or_else(PoisonError::into_inner)
}
