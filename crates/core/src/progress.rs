use std::{
    io,
    path::PathBuf,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
};

use tempfile::TempDir;

use crate::{Error, grouped};

/// How far a scan is, the way to stop it, and its temporary files. Share it with the thread that scans.
#[derive(Debug, Default)]
pub struct Progress {
    cancelled: AtomicBool,
    found: AtomicU64,
    measured: AtomicU64,
    doing: Mutex<Vec<String>>,
    /// Here and not with the scan, so that it can go while the scan still works.
    temporary: Mutex<Option<TempDir>>,
}

impl Progress {
    /// Asks the scan to stop. It returns [`Error::Cancelled`] shortly after.
    pub fn cancel(&self) {
        self.cancelled.store(true, Relaxed);
    }

    /// Stops the scan too, and removes its temporary files at once. This is for whoever doesn't wait until it has ended,
    /// because a program that it asked something can take a while.
    pub fn abandon(&self) {
        self.cancel();
        self.remove_temporary_folder();
    }

    /// Whether someone asked the scan to stop.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Relaxed)
    }

    /// How many files and folders the first walk has found.
    #[must_use]
    pub fn found(&self) -> u64 {
        self.found.load(Relaxed)
    }

    /// How many of them the second walk has measured. It is 0 until that walk starts.
    #[must_use]
    pub fn measured(&self) -> u64 {
        self.measured.load(Relaxed)
    }

    /// How far the scan is, in a few words for the user who waits.
    #[must_use]
    pub fn text(&self) -> String {
        let measured = self.measured();
        let found = grouped(self.found());
        match self.doing() {
            _ if self.is_cancelled() => "Stopping the scan".to_owned(),
            Some(doing) => format!("Scanning. {found} files and folders found. {doing}"),
            None if measured == 0 => format!("Scanning. {found} files and folders found"),
            None => format!("Scanning. {} of {found} files and folders measured", grouped(measured)),
        }
    }

    /// What happens between the two walks, such as "Looking at: Git projects". Several things can happen at
    /// once, and this is the one that started last.
    #[must_use]
    pub fn doing(&self) -> Option<String> {
        self.all_doing().last().cloned()
    }

    pub(crate) fn during<T>(&self, what: &str, work: impl FnOnce() -> T) -> T {
        self.all_doing().push(what.to_owned());
        let done = work();
        let mut doing = self.all_doing();
        if let Some(at) = doing.iter().rposition(|other| other == what) {
            doing.remove(at);
        }
        done
    }

    /// There is no new one after a stop, because nobody may be there anymore to remove it.
    pub(crate) fn temporary_folder(&self) -> io::Result<PathBuf> {
        let mut temporary = self.temporary.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_cancelled() {
            return Err(io::Error::other("the scan was stopped"));
        }
        let folder = match temporary.take() {
            Some(folder) => folder,
            None => tempfile::Builder::new().prefix("reclaim-").tempdir()?,
        };
        Ok(temporary.insert(folder).path().to_path_buf())
    }

    pub(crate) fn remove_temporary_folder(&self) {
        *self.temporary.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn all_doing(&self) -> MutexGuard<'_, Vec<String>> {
        self.doing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn add_found(&self, entries: usize) {
        self.found.fetch_add(entries as u64, Relaxed);
    }

    pub(crate) fn add_measured(&self, entries: usize) {
        self.measured.fetch_add(entries as u64, Relaxed);
    }

    pub(crate) fn check(&self) -> Result<(), Error> {
        if self.is_cancelled() { Err(Error::Cancelled) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_numbers_can_be_read() {
        let progress = Progress::default();
        progress.add_found(8_053_040);
        assert_eq!(progress.text(), "Scanning. 8,053,040 files and folders found");
        progress.add_measured(999);
        assert_eq!(progress.text(), "Scanning. 999 of 8,053,040 files and folders measured");
        progress.add_measured(1);
        assert_eq!(progress.text(), "Scanning. 1,000 of 8,053,040 files and folders measured");
    }
}
