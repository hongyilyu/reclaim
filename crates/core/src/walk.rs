//! Which part of the file system a scan covers, and the walk over it.

use std::{
    collections::{HashMap, HashSet},
    fs::{self, Metadata},
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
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
    /// A folder that shows other parts of the tree a second time.
    left_out: Option<&'static Path>,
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
        if is_online_only(&metadata) || fs::read_dir(&root).map_err(unreadable)?.next().is_none() {
            return Err(Error::Empty(path.to_path_buf()));
        }
        Ok(Self { root, devices: vec![metadata.dev()], left_out: None })
    }

    /// The whole disk that holds `folder`.
    pub(crate) fn disk_of(folder: &Path) -> Result<Self, Error> {
        let device_of = |path: &Path| fs::symlink_metadata(path).map(|metadata| metadata.dev());
        let device = device_of(folder).map_err(|source| Error::Unreadable { path: folder.to_path_buf(), source })?;

        // macOS splits its disk into a system and a data volume, and shows both as one tree from /.
        if cfg!(target_os = "macos") && device_of(Path::new("/System/Volumes/Data")).is_ok_and(|data| data == device) {
            let root = PathBuf::from("/");
            let system = device_of(&root).map_err(|source| Error::Unreadable { path: root.clone(), source })?;
            return Ok(Self { root, devices: vec![system, device], left_out: Some(Path::new("/System/Volumes")) });
        }
        let root = folder.ancestors().take_while(|path| device_of(path).is_ok_and(|other| other == device)).last();
        Ok(Self { root: root.unwrap_or(folder).to_path_buf(), devices: vec![device], left_out: None })
    }

    pub(crate) fn holds(&self, device: u64) -> bool {
        self.devices.contains(&device)
    }

    fn enters(&self, folder: &Path, metadata: &Metadata) -> bool {
        self.holds(metadata.dev()) && !is_online_only(metadata) && self.left_out != Some(folder)
    }
}

/// Reads the first 64 KiB of a file, such as one that marks a folder. Returns nothing for anything
/// else, because reading a pipe never ends, and reading a file that is only in iCloud downloads it.
#[must_use]
pub fn read_start(path: &Path) -> Option<Vec<u8>> {
    let mut start = Vec::new();
    open_file(path)?.take(64 * 1024).read_to_end(&mut start).ok()?;
    Some(start)
}

/// Reads all of a file. Returns nothing for the same things as [`read_start`].
#[must_use]
pub fn read_file(path: &Path) -> Option<Vec<u8>> {
    let mut content = Vec::new();
    open_file(path)?.read_to_end(&mut content).ok()?;
    Some(content)
}

fn open_file(path: &Path) -> Option<fs::File> {
    // Opening a pipe would wait too.
    let flags = rustix::fs::OFlags::NONBLOCK.bits() as i32;
    let file = fs::OpenOptions::new().read(true).custom_flags(flags).open(path).ok()?;
    let metadata = file.metadata().ok()?;
    (metadata.is_file() && !is_online_only(&metadata)).then_some(file)
}

/// Reading something in iCloud that isn't on this Mac can download it.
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
/// each folder that is on the scanned disk. A folder is entered before anything in it is visited.
pub(crate) fn walk(
    tree: &Arc<Tree>,
    options: Options,
    threads: usize,
    progress: &Progress,
    visit: impl Fn(Batch) + Send + Sync + 'static,
    enter: impl Fn(&Entry, &Path, io::Result<&Metadata>) -> bool + Send + Sync + 'static,
) -> Result<(), Error> {
    let descend = {
        let tree = Arc::clone(tree);
        move |_: usize, entry: &Entry| {
            let path = entry.path();
            match fs::symlink_metadata(&path) {
                Ok(metadata) => tree.enters(&path, &metadata) && enter(entry, &path, Ok(&metadata)),
                Err(error) => enter(entry, &path, Err(error)),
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
    let mut found: HashMap<_, _> = names.iter().map(|name| (*name, Vec::new())).collect();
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
    walk(tree, Options::default().skip_metadata(), threads, progress, visit, |_, _, metadata| metadata.is_ok())?;

    let mut found = std::mem::take(&mut *found.lock().unwrap_or_else(PoisonError::into_inner));
    found.values_mut().for_each(|paths| paths.sort_unstable());
    Ok(found)
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a failed step must stop the test")]
mod tests {
    use super::*;

    #[test]
    fn a_whole_disk_starts_at_the_highest_folder_on_the_same_device() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().canonicalize().unwrap();
        let tree = Tree::disk_of(&folder).unwrap();
        let device_of = |path: &Path| fs::metadata(path).unwrap().dev();
        assert!(folder.starts_with(&tree.root) && tree.holds(device_of(&folder)) && tree.holds(device_of(&tree.root)));
        assert!(tree.root.parent().is_none_or(|parent| !tree.holds(device_of(parent))));
    }

    #[test]
    fn only_the_start_of_a_file_is_read() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name);
        fs::write(path("small"), "text").unwrap();
        fs::write(path("large"), vec![7; 1 << 20]).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(path("pipe")).status().unwrap().success());
        assert_eq!(read_start(&path("small")).as_deref(), Some(&b"text"[..]));
        assert_eq!(read_start(&path("large")).map(|start| start.len()), Some(64 * 1024));
        for name in ["pipe", "missing", "."] {
            assert_eq!(read_start(&path(name)), None, "{name}");
        }
    }
}
