use std::sync::{
    Mutex, MutexGuard, PoisonError,
    atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
};

use crate::Error;

/// How far a scan is, and the way to stop it. Share it with the thread that scans.
#[derive(Debug, Default)]
pub struct Progress {
    cancelled: AtomicBool,
    found: AtomicU64,
    measured: AtomicU64,
    doing: Mutex<Vec<String>>,
}

impl Progress {
    /// Asks the scan to stop. It returns [`Error::Cancelled`] shortly after.
    pub fn cancel(&self) {
        self.cancelled.store(true, Relaxed);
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
        let (found, measured) = (self.found(), self.measured());
        match self.doing() {
            _ if self.is_cancelled() => "Stopping the scan".to_owned(),
            Some(doing) => format!("Scanning. {found} files and folders found. {doing}"),
            None if measured == 0 => format!("Scanning. {found} files and folders found"),
            None => format!("Scanning. {measured} of {found} files and folders measured"),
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
