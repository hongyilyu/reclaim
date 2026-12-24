//! When something was last used, from what is on the disk. Finding out changes nothing.

use std::{fs, path::Path, time::SystemTime};

use super::{log::Log, repository::Checkout};

/// The last commit, checkout or similar in a checkout, or the last time that Git noticed an edit. Reading
/// the log is better than its time, because Git rewrites all logs when it cleans up.
pub(crate) fn last_use(checkout: &Checkout) -> Option<SystemTime> {
    let logged = Log::read(&checkout.git_folder.join("logs/HEAD")).and_then(|log| log.last_used());
    logged.max(changed(&checkout.git_folder.join("index")))
}

/// When something was last added, removed or changed in a folder. It looks two levels deep, which is where
/// tools leave what they do.
pub(crate) fn last_change(folder: &Path) -> Option<SystemTime> {
    let entries = |folder: &Path| fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let inside = entries(folder).flat_map(|path| {
        let inside = if path.is_symlink() { None } else { Some(entries(&path)) };
        inside.into_iter().flatten().chain([path])
    });
    inside.map(|path| changed(&path)).max().flatten().max(changed(folder))
}

fn changed(path: &Path) -> Option<SystemTime> {
    path.symlink_metadata().ok()?.modified().ok()
}
