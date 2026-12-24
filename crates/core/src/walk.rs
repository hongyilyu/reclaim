//! Which part of the file system a scan covers, and the walk over it.

use std::{
    collections::{HashMap, HashSet},
    fs::{self, Metadata},
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError, mpsc::RecvTimeoutError},
    time::Duration,
};

use dua_core::{Entry, MultiWalk, Options, Order, RootEvent};

use crate::{Error, Progress};

/// How long it can take until a cancelled scan stops.
const PATIENCE: Duration = Duration::from_millis(100);

/// The folder a scan covers, without anything mounted inside it.
pub(crate) struct Tree {
    pub(crate) root: PathBuf,
    devices: Vec<u64>,
}

impl Tree {
    pub(crate) fn folder(path: &Path) -> Result<Self, Error> {
        let unreadable = |source| Error::Unreadable { path: path.to_path_buf(), source };
        // The walk doesn't follow a root that is a symbolic link.
        let root = path.canonicalize().map_err(unreadable)?;
        let metadata = fs::metadata(&root).map_err(unreadable)?;
        if !metadata.is_dir() {
            return Err(Error::NotAFolder(path.to_path_buf()));
        }
        if fs::read_dir(&root).map_err(unreadable)?.next().is_none() {
            return Err(Error::Empty(path.to_path_buf()));
        }
        Ok(Self { root, devices: vec![metadata.dev()] })
    }

    /// The whole disk that holds `folder`.
    pub(crate) fn disk_of(folder: &Path) -> Result<Self, Error> {
        let device_of = |path: &Path| fs::symlink_metadata(path).map(|metadata| metadata.dev());
        let device = device_of(folder).map_err(|source| Error::Unreadable { path: folder.to_path_buf(), source })?;

        // macOS splits its disk into a system and a data volume, and shows both as one tree from /.
        if cfg!(target_os = "macos") && device_of(Path::new(DATA_VOLUME)).is_ok_and(|data| data == device) {
            let root = PathBuf::from("/");
            let system = device_of(&root).map_err(|source| Error::Unreadable { path: root.clone(), source })?;
            return Ok(Self { root, devices: vec![system, device] });
        }
        let root = folder.ancestors().take_while(|path| device_of(path).is_ok_and(|other| other == device)).last();
        Ok(Self { root: root.unwrap_or(folder).to_path_buf(), devices: vec![device] })
    }

    pub(crate) fn holds(&self, device: u64) -> bool {
        self.devices.contains(&device)
    }

    fn enters(&self, folder: &Path, metadata: &Metadata) -> bool {
        self.holds(metadata.dev())
            && !is_online_only(metadata)
            && !(self.devices.len() > 1 && folder == Path::new(VOLUMES))
    }
}

/// Where macOS shows the volumes of its disk a second time.
const VOLUMES: &str = "/System/Volumes";
const DATA_VOLUME: &str = "/System/Volumes/Data";

/// Listing an iCloud folder whose contents aren't on this Mac can download them.
#[cfg(target_os = "macos")]
fn is_online_only(metadata: &Metadata) -> bool {
    const SF_DATALESS: u32 = 0x4000_0000;
    std::os::macos::fs::MetadataExt::st_flags(metadata) & SF_DATALESS != 0
}

#[cfg(not(target_os = "macos"))]
fn is_online_only(_: &Metadata) -> bool {
    false
}

type Batch = Vec<Result<Entry, dua_core::Error>>;

/// Walks the tree with several threads. `visit` gets everything in it, and `enter` decides about
/// each folder that is on the scanned disk.
pub(crate) fn walk(
    tree: &Arc<Tree>,
    options: Options,
    threads: usize,
    progress: &Progress,
    visit: impl Fn(Batch) + Send + Sync + 'static,
    enter: impl Fn(&Path, io::Result<&Metadata>) -> bool + Send + Sync + 'static,
) -> Result<(), Error> {
    let descend = {
        let tree = Arc::clone(tree);
        move |_: usize, entry: &Entry| {
            let path = entry.path();
            match fs::symlink_metadata(&path) {
                Ok(metadata) => tree.enters(&path, &metadata) && enter(&path, Ok(&metadata)),
                Err(error) => enter(&path, Err(error)),
            }
        }
    };
    let mut walk = MultiWalk::prepare(threads, Order::Completion, options)
        .visit_batches(move |_, _, batch| visit(batch))
        .start_paths([(0, tree.root.clone())], descend);
    loop {
        progress.check()?;
        match walk.recv(Some(PATIENCE)) {
            Ok(None) => return Ok(()),
            Ok(Some((_, RootEvent::WorkerFailed(error)))) => return Err(Error::Walk(error.into())),
            Ok(Some(_)) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(Error::Walk(io::Error::other("a worker stopped"))),
        }
    }
}

/// Finds every file and folder with one of these names, in the tree and directly inside the folders
/// around it. A scan of one folder in a project still has to find the project.
pub(crate) fn find_names(
    tree: &Arc<Tree>,
    names: HashSet<&'static str>,
    threads: usize,
    progress: &Arc<Progress>,
) -> Result<HashMap<&'static str, Vec<PathBuf>>, Error> {
    let mut found: HashMap<&'static str, Vec<PathBuf>> = HashMap::new();
    for folder in tree.root.ancestors().skip(1) {
        for name in &names {
            let path = folder.join(name);
            if fs::symlink_metadata(&path).is_ok() {
                found.entry(name).or_default().push(path);
            }
        }
    }
    let found = Arc::new(Mutex::new(found));
    let visit = {
        let (found, progress) = (Arc::clone(&found), Arc::clone(progress));
        move |batch: Batch| {
            progress.add_found(batch.len());
            // The second walk reports what can't be read.
            for entry in batch.into_iter().flatten() {
                if let Some(name) = entry.file_name.to_str().and_then(|name| names.get(name)) {
                    let mut found = found.lock().unwrap_or_else(PoisonError::into_inner);
                    found.entry(name).or_default().push(entry.path());
                }
            }
        }
    };
    walk(tree, Options::default().skip_metadata(), threads, progress, visit, |_, metadata| metadata.is_ok())?;

    let mut found = std::mem::take(&mut *found.lock().unwrap_or_else(PoisonError::into_inner));
    found.values_mut().for_each(|paths| paths.sort_unstable());
    Ok(found)
}
