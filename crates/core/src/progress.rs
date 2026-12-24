use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use crate::Error;

/// How far a scan is, and the way to stop it. Share it with the thread that scans.
#[derive(Debug, Default)]
pub struct Progress {
    cancelled: AtomicBool,
    found: AtomicU64,
    measured: AtomicU64,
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
