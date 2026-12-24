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
    Error, Progress, Unasked,
    folders::{FolderBytes, Folders, Rule},
    ledger::{FileId, Frees, Held, Holder, Ledger, Place, Table},
    sharing::Sharing,
    walk::{Tree, walk},
};

/// A file or folder of this size gets a row of its own when no part claims it.
pub(crate) const LARGE: u64 = 1_000_000_000;

/// Who claims which folders and files.
pub(crate) type Claims = HashMap<PathBuf, Claim>;

#[derive(Clone, Copy)]
pub(crate) enum Claim {
    Part(Holder),
    /// Nobody, whatever the folders around it say.
    SetApart,
}

/// What the walk has to know before it starts.
pub(crate) struct Plan {
    pub(crate) home: PathBuf,
    pub(crate) claims: Claims,
    /// How many parts there are.
    pub(crate) parts: usize,
    /// Folders with names inside that only a tool knows, such as build output or a repository that is
    /// no project.
    pub(crate) kept_whole: HashSet<PathBuf>,
    pub(crate) threads: usize,
}

pub(crate) struct Measured {
    pub(crate) held: Vec<Held>,
    /// Numbered from the last part on, each with the parts inside it.
    pub(crate) large_folders: Vec<(PathBuf, Vec<Holder>)>,
    /// Those that don't count for a large folder, numbered from the last large folder on.
    pub(crate) large_files: Vec<PathBuf>,
    pub(crate) unreadable: BTreeMap<PathBuf, io::ErrorKind>,
    pub(crate) unasked: Unasked,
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
    large_files: Mutex<HashMap<FileId, LargeFile>>,
    unreadable: Mutex<BTreeMap<PathBuf, io::ErrorKind>>,
    unasked: Mutex<Unasked>,
}

/// A file of 1 GB or more that no part claims.
struct LargeFile {
    /// Counts up as the walk finds them.
    number: usize,
    /// Its names, each with the number of the folder it is in.
    names: BTreeMap<PathBuf, usize>,
}

pub(crate) fn measure(tree: &Arc<Tree>, plan: Plan, progress: &Arc<Progress>) -> Result<Measured, Error> {
    let threads = plan.threads;
    let meter = Arc::new(Meter {
        sharing: Sharing::new(&tree.root),
        tree: Arc::clone(tree),
        unshared: (0..plan.parts).map(|_| AtomicU64::new(0)).collect(),
        plan,
        progress: Arc::clone(progress),
        ledger: Ledger::new(),
        folders: Mutex::default(),
        entered: Mutex::default(),
        large_files: Mutex::default(),
        unreadable: Mutex::default(),
        unasked: Mutex::default(),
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
            let folder = folder.index();
            let part = lock(&self.folders).part(folder);
            let mut unshared = 0;
            for entry in entries.iter().filter(|entry| !entry.file_type.is_dir()) {
                match &entry.metadata {
                    Some(Ok(metadata)) => unshared += self.count_file(entry, metadata, folder, part),
                    Some(Err(error)) => self.could_not_read(&entry.parent_path, error),
                    None => {}
                }
            }
            self.add_unshared(folder, part, unshared);
        }
    }

    /// Counts a file for whoever holds it. Bytes that only its `folder` holds, or the `part` that
    /// claims that folder, are left to the caller, who adds them up for all files in the folder.
    fn count_file(&self, entry: &Entry, metadata: &Metadata, folder: usize, part: Option<Holder>) -> u64 {
        let allocated = metadata.blocks() * 512;
        if allocated == 0 || !self.tree.holds(metadata.dev()) {
            return 0;
        }
        let path = entry.path();
        let id = (metadata.dev(), metadata.ino());
        let around = part.map_or(Place::Folder(folder), Place::Part);
        let place = match (self.plan.claims.get(&path), around) {
            (Some(Claim::Part(part)), _) => Place::Part(*part),
            (_, Place::Folder(_)) if allocated >= LARGE => self.add_large_file(id, path.clone(), folder),
            _ => around,
        };

        let links = metadata.nlink();
        if links > 1 && !self.ledger.add_name(id, place, links, allocated) {
            return 0;
        }
        let shared = if entry.file_type.is_file() { self.sharing.of(&path, metadata) } else { Some(Vec::new()) };
        if shared.is_none() {
            let mut unasked = lock(&self.unasked);
            unasked.files += 1;
            unasked.bytes += allocated;
        }
        if links == 1 {
            if place == around && shared.as_ref().is_some_and(Vec::is_empty) {
                return allocated;
            }
            self.ledger.add_name(id, place, links, allocated);
        }
        self.ledger.set_shared(id, shared);
        0
    }

    fn add_large_file(&self, id: FileId, path: PathBuf, folder: usize) -> Place {
        let mut files = lock(&self.large_files);
        let number = files.len();
        let file = files.entry(id).or_insert_with(|| LargeFile { number, names: BTreeMap::new() });
        file.names.insert(path, folder);
        Place::LargeFile(file.number)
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
        let around = path.ancestors().take(if parent.is_some() { 1 } else { usize::MAX });
        let claim = around.into_iter().find_map(|folder| self.plan.claims.get(folder)).copied();
        let name = if parent.is_some() { &entry.file_name } else { path.as_os_str() };
        let part = lock(&self.folders).add(id.index(), parent, name, claim);
        self.add_unshared(id.index(), part, metadata.blocks() * 512);
        true
    }

    /// Adds bytes that only this folder holds, or the part that claims it.
    fn add_unshared(&self, folder: usize, part: Option<Holder>, bytes: u64) {
        match part {
            Some(part) => drop(self.unshared[part].fetch_add(bytes, Relaxed)),
            None => lock(&self.folders).add_bytes(folder, bytes),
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
        let mut files: Vec<_> = into_inner(self.large_files).into_values().collect();
        files.sort_unstable_by_key(|file| file.number);
        let places = self.ledger.settle();

        let (shared, in_large_files) = unclaimed_bytes(&places, &files, &folders);
        let rule = Rule { home: &self.plan.home, claims: &self.plan.claims, kept_whole: &self.plan.kept_whole };
        let rows = folders.choose(&rule, shared, in_large_files);
        let rows_around = folders.rows_around(&rows);
        let row_around = |folder: usize| rows_around[folder].map(|row| self.plan.parts + row);

        // A large file in a large folder that can be removed as a whole counts for that folder. `None`
        // is a name anywhere else.
        let removable_row = |folder: usize| {
            rows_around[folder].filter(|row| rows[*row].parts_inside.is_empty()).map(|row| self.plan.parts + row)
        };
        let mut file_holders: Vec<Vec<Option<Holder>>> =
            files.iter().map(|file| file.names.values().map(|folder| removable_row(*folder)).collect()).collect();
        let is_alone = |file: &LargeFile| file_holders[file.number].iter().all(Option::is_none);
        let mut large_files: Vec<_> = files.iter().filter(|file| is_alone(file)).collect();
        large_files.sort_unstable_by_key(|file| file.names.first_key_value());
        for (at, file) in large_files.iter().enumerate() {
            file_holders[file.number] = vec![Some(self.plan.parts + rows.len() + at)];
        }

        let mut held = Table::default();
        let mut add = |holders: Vec<Option<Holder>>, frees, bytes| {
            // Nobody can select what is in everything else, so it keeps the bytes.
            let frees = if holders.contains(&None) { Frees::Never } else { frees };
            let mut holders: Vec<_> = holders.into_iter().flatten().collect();
            holders.sort_unstable();
            holders.dedup();
            held.add(holders, frees, bytes);
        };
        for (part, bytes) in self.unshared.into_iter().enumerate() {
            add(vec![Some(part)], Frees::Always, bytes.into_inner());
        }
        for (folder, bytes) in folders.unclaimed() {
            add(vec![row_around(folder)], Frees::Always, bytes);
        }
        for (places, frees, bytes) in places.iter() {
            let holders = places.iter().flat_map(|place| match place {
                Place::Part(part) => vec![Some(*part)],
                Place::Folder(folder) => vec![row_around(*folder)],
                Place::LargeFile(file) => file_holders[*file].clone(),
            });
            add(holders.collect(), frees, bytes);
        }

        let first_name = |file: &LargeFile| file.names.first_key_value().map(|(path, _)| path.clone());
        Measured {
            held: held.into_held(),
            large_files: large_files.into_iter().filter_map(first_name).collect(),
            large_folders: rows.into_iter().map(|row| (row.path, row.parts_inside)).collect(),
            unreadable: into_inner(self.unreadable),
            unasked: into_inner(self.unasked),
        }
    }
}

/// The bytes in the ledger that no part holds, each counted for the first folder that has them. The
/// second list has those that count as part of a large file.
fn unclaimed_bytes(places: &Table<Place>, files: &[LargeFile], folders: &Folders) -> (FolderBytes, FolderBytes) {
    let (mut besides, mut in_large_files) = (Vec::new(), Vec::new());
    for (places, _, bytes) in places.iter() {
        if places.iter().any(|place| matches!(place, Place::Part(_))) {
            continue;
        }
        // Large folders are numbered by path, so this is the order in which they own bytes too.
        let holding = places.iter().filter_map(|place| match place {
            Place::Part(_) => None,
            Place::Folder(folder) => Some((folders.path(*folder), *folder, false)),
            Place::LargeFile(file) => {
                let folder = *files[*file].names.values().next()?;
                Some((folders.path(folder), folder, true))
            }
        });
        if let Some((_, folder, is_large_file)) = holding.min() {
            if is_large_file { &mut in_large_files } else { &mut besides }.push((folder, bytes));
        }
    }
    (besides, in_large_files)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn into_inner<T>(mutex: Mutex<T>) -> T {
    mutex.into_inner().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    /// A row must not be chosen for bytes that another row then owns.
    #[test]
    fn shared_bytes_count_for_the_first_folder_whether_a_large_file_has_them_or_not() {
        let mut folders = Folders::default();
        folders.add(0, None, OsStr::new("/scratch"), None);
        folders.add(2, Some(0), OsStr::new("a"), None);
        folders.add(1, Some(0), OsStr::new("b"), None);
        let file = |number, name: &str, folder| LargeFile { number, names: BTreeMap::from([(name.into(), folder)]) };
        let files = [file(0, "/scratch/a/archive", 2), file(1, "/scratch/b/archive", 1)];

        let mut places = Table::default();
        places.add(vec![Place::Folder(1), Place::LargeFile(0)], Frees::Maybe, 10);
        places.add(vec![Place::Folder(2), Place::LargeFile(1)], Frees::Maybe, 20);
        places.add(vec![Place::Part(0), Place::Folder(2)], Frees::Maybe, 40);
        assert_eq!(unclaimed_bytes(&places, &files, &folders), (vec![(2, 20)], vec![(2, 10)]));
    }
}
