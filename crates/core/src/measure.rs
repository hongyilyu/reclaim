//! The second walk: gives every byte to whoever claims the place where it is.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};

use dua_core::{Entry, Options};

use crate::{
    Error, Progress,
    ledger::{Held, Holder, Ledger},
    sharing::Sharing,
    walk::{Tree, walk},
};

/// A single file of this size is shown on its own when no part claims it.
const LARGE: u64 = 1_000_000_000;

/// Who claims which folders and files. `None` stands for a folder that was set apart.
pub(crate) type Claims = HashMap<PathBuf, Option<Holder>>;

pub(crate) struct Measured {
    pub(crate) held: Vec<Held>,
    /// Numbered from the last part on.
    pub(crate) large_files: Vec<PathBuf>,
    pub(crate) unreadable: BTreeMap<PathBuf, io::ErrorKind>,
    /// How many files couldn't be asked what they share.
    pub(crate) unasked: u64,
}

struct Meter {
    tree: Arc<Tree>,
    claims: Claims,
    parts: usize,
    progress: Arc<Progress>,
    sharing: Sharing,
    ledger: Ledger,
    /// Bytes of files that share nothing, for each part. The last one is for everything else.
    unshared: Vec<AtomicU64>,
    entered: Mutex<HashSet<(u64, u64)>>,
    large_files: Mutex<Vec<PathBuf>>,
    unreadable: Mutex<BTreeMap<PathBuf, io::ErrorKind>>,
    unasked: AtomicU64,
}

pub(crate) fn measure(
    tree: &Arc<Tree>,
    claims: Claims,
    parts: usize,
    threads: usize,
    progress: &Arc<Progress>,
) -> Result<Measured, Error> {
    let meter = Arc::new(Meter {
        tree: Arc::clone(tree),
        claims,
        parts,
        progress: Arc::clone(progress),
        sharing: Sharing::new(),
        ledger: Ledger::new(),
        unshared: (0..=parts).map(|_| AtomicU64::new(0)).collect(),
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
        move |path, metadata| doorman.enter(path, metadata),
    )?;

    // The walk has ended and dropped its two copies.
    let meter = Arc::into_inner(meter).ok_or_else(|| Error::Walk(io::Error::other("a worker is still running")))?;
    let unshared = meter.unshared.into_iter().enumerate();
    let unshared = unshared.map(|(holder, bytes)| ((holder < parts).then_some(holder), bytes.into_inner()));
    Ok(Measured {
        held: meter.ledger.settle(unshared),
        large_files: meter.large_files.into_inner().unwrap_or_else(PoisonError::into_inner),
        unreadable: meter.unreadable.into_inner().unwrap_or_else(PoisonError::into_inner),
        unasked: meter.unasked.into_inner(),
    })
}

impl Meter {
    fn visit(&self, batch: Vec<Result<Entry, dua_core::Error>>) {
        self.progress.add_measured(batch.len());
        let mut folder: Option<(Arc<Path>, Option<Holder>)> = None;
        for entry in batch {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    self.could_not_read(error.path().unwrap_or(&self.tree.root), error.io_error());
                    continue;
                }
            };
            if entry.file_type.is_dir() {
                continue;
            }
            let holder = match &folder {
                Some((path, holder)) if Arc::ptr_eq(path, &entry.parent_path) => *holder,
                _ => {
                    let holder = self.claimed_by(&entry.parent_path);
                    folder = Some((Arc::clone(&entry.parent_path), holder));
                    holder
                }
            };
            match &entry.metadata {
                Some(Ok(metadata)) => self.count_file(&entry, metadata, holder),
                Some(Err(error)) => self.could_not_read(&entry.parent_path, error),
                None => {}
            }
        }
    }

    /// The deepest claim around a path decides.
    fn claimed_by(&self, path: &Path) -> Option<Holder> {
        path.ancestors().find_map(|folder| self.claims.get(folder)).copied().flatten()
    }

    fn count_file(&self, entry: &Entry, metadata: &dua_core::Metadata, folder: Option<Holder>) {
        let allocated = metadata.blocks() * 512;
        if allocated == 0 || !self.tree.holds(metadata.dev()) {
            return;
        }
        let path = entry.path();
        let mut holder = self.claims.get(&path).copied().unwrap_or(folder);
        let is_large = holder.is_none() && allocated >= LARGE;
        if is_large {
            let mut files = self.large_files.lock().unwrap_or_else(PoisonError::into_inner);
            holder = Some(self.parts + files.len());
            files.push(path.clone());
        }

        let id = (metadata.dev(), metadata.ino());
        let links = metadata.nlink();
        if links > 1 && !self.ledger.add_name(id, holder, links, allocated) {
            return;
        }
        let shared = if entry.file_type.is_file() { self.sharing.of(&path, metadata) } else { Some(Vec::new()) };
        if shared.is_none() {
            self.unasked.fetch_add(1, Relaxed);
        }
        if links == 1 {
            if !is_large && shared.as_ref().is_some_and(Vec::is_empty) {
                self.add_unshared(holder, allocated);
                return;
            }
            self.ledger.add_name(id, holder, links, allocated);
        }
        self.ledger.set_shared(id, shared);
    }

    fn enter(&self, path: &Path, metadata: io::Result<&std::fs::Metadata>) -> bool {
        let metadata = match metadata {
            Ok(metadata) => metadata,
            Err(error) => {
                self.could_not_read(path, &error);
                return false;
            }
        };
        // A bind mount shows the same folder under two paths.
        let id = (metadata.dev(), metadata.ino());
        if !self.entered.lock().unwrap_or_else(PoisonError::into_inner).insert(id) {
            return false;
        }
        self.add_unshared(self.claimed_by(path), metadata.blocks() * 512);
        true
    }

    fn add_unshared(&self, holder: Option<Holder>, bytes: u64) {
        self.unshared[holder.unwrap_or(self.parts)].fetch_add(bytes, Relaxed);
    }

    fn could_not_read(&self, folder: &Path, error: &io::Error) {
        // Something that disappeared during the walk takes no space.
        if error.kind() != io::ErrorKind::NotFound {
            let mut unreadable = self.unreadable.lock().unwrap_or_else(PoisonError::into_inner);
            unreadable.entry(folder.to_path_buf()).or_insert(error.kind());
        }
    }
}
