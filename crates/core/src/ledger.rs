//! One table for hard links and clones: bytes by the exact set of parts that hold them.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Mutex, MutexGuard, PoisonError},
};

/// The number of a part, or of a large single file, within one scan.
pub type Holder = usize;

/// Bytes that the same parts hold together. They are freed when all of the holders are cleared.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Held {
    /// In ascending order. Empty for bytes that no part claims.
    pub holders: Vec<Holder>,
    /// Something that can't be selected holds the bytes too, so they stay whatever is cleared. It
    /// can be a file no part claims, or one the scan never saw.
    pub elsewhere: bool,
    /// Whether these are all the holders. A clone could have another copy in a file the scan
    /// couldn't check.
    pub certain: bool,
    /// How many bytes, each counted once.
    pub bytes: u64,
}

/// Device and inode number.
pub(crate) type FileId = (u64, u64);

/// Where a range of bytes is on the disk, and how long it is.
pub(crate) type Range = (u64, u64);

/// A clone alone in its range has a partner somewhere if the system only reports ranges that are
/// shared right now. macOS reports files that may share, so there it proves nothing.
const ALONE_MEANS_ELSEWHERE: bool = cfg!(target_os = "linux");

struct File {
    /// Sorted, and `None` stands for a name that no part claims.
    holders: Vec<Option<Holder>>,
    names: u64,
    links: u64,
    allocated: u64,
    /// `None` if the file couldn't be asked.
    shared: Option<Vec<Range>>,
}

/// Files that share bytes, or may do so. Workers add to it at the same time.
pub(crate) struct Ledger {
    shards: Vec<Mutex<HashMap<FileId, File>>>,
}

impl Ledger {
    pub(crate) fn new() -> Self {
        Self { shards: (0..64).map(|_| Mutex::default()).collect() }
    }

    fn shard(&self, id: FileId) -> MutexGuard<'_, HashMap<FileId, File>> {
        self.shards[id.1 as usize % self.shards.len()].lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds one name of a file. Returns whether it is the first, whose caller then says what the
    /// file shares.
    pub(crate) fn add_name(&self, id: FileId, holder: Option<Holder>, links: u64, allocated: u64) -> bool {
        let mut files = self.shard(id);
        let first = !files.contains_key(&id);
        let file =
            files.entry(id).or_insert(File { holders: Vec::new(), names: 0, links, allocated, shared: Some(vec![]) });
        file.names += 1;
        if let Err(at) = file.holders.binary_search(&holder) {
            file.holders.insert(at, holder);
        }
        first
    }

    /// Sets the ranges a file shares with others, or `None` if it couldn't be asked.
    pub(crate) fn set_shared(&self, id: FileId, shared: Option<Vec<Range>>) {
        if let Some(file) = self.shard(id).get_mut(&id) {
            file.shared = shared;
        }
    }

    /// Splits all bytes by who holds them. `unshared` has the bytes of files that share nothing.
    pub(crate) fn settle(self, unshared: impl IntoIterator<Item = (Option<Holder>, u64)>) -> Vec<Held> {
        let mut table = Table::default();
        for (holder, bytes) in unshared {
            table.add([holder].iter(), false, true, bytes);
        }

        let mut files = Vec::new();
        let mut edges = Vec::new();
        for file in self.shards.into_iter().flat_map(|shard| shard.into_inner().unwrap_or_else(PoisonError::into_inner))
        {
            let file = file.1;
            let unseen_name = file.names < file.links;
            match &file.shared {
                // Its own bytes could be a clone of any other file's.
                None => table.add(file.holders.iter(), unseen_name, false, file.allocated),
                Some(ranges) => {
                    let shared = ranges.iter().map(|range| range.1).sum();
                    table.add(file.holders.iter(), unseen_name, true, file.allocated.saturating_sub(shared));
                    for &(start, length) in ranges {
                        edges.push((start, true, files.len()));
                        edges.push((start + length, false, files.len()));
                    }
                }
            }
            files.push(file);
        }

        edges.sort_unstable();
        let mut active: BTreeMap<Option<Holder>, usize> = BTreeMap::new();
        let (mut copies, mut unseen_names, mut last) = (0_usize, 0_usize, 0);
        for (at, begins, file) in edges {
            if copies > 0 && at > last {
                let elsewhere = unseen_names > 0 || (ALONE_MEANS_ELSEWHERE && copies == 1);
                table.add(active.keys(), elsewhere, false, at - last);
            }
            last = at;
            let file = &files[file];
            let unseen = usize::from(file.names < file.links);
            if begins {
                copies += 1;
                unseen_names += unseen;
                for holder in &file.holders {
                    *active.entry(*holder).or_default() += 1;
                }
            } else {
                copies -= 1;
                unseen_names -= unseen;
                for holder in &file.holders {
                    if let Some(count) = active.get_mut(holder) {
                        *count -= 1;
                        if *count == 0 {
                            active.remove(holder);
                        }
                    }
                }
            }
        }
        table.finish()
    }
}

#[derive(Default)]
struct Table(BTreeMap<(Vec<Holder>, bool, bool), u64>);

impl Table {
    fn add<'a>(
        &mut self,
        holders: impl Iterator<Item = &'a Option<Holder>> + Clone,
        elsewhere: bool,
        certain: bool,
        bytes: u64,
    ) {
        if bytes == 0 {
            return;
        }
        let elsewhere = elsewhere || holders.clone().any(Option::is_none);
        *self.0.entry((holders.flatten().copied().collect(), elsewhere, certain)).or_default() += bytes;
    }

    fn finish(self) -> Vec<Held> {
        self.0
            .into_iter()
            .map(|((holders, elsewhere, certain), bytes)| Held { holders, elsewhere, certain, bytes })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CACHE: Holder = 0;
    const PROJECT: Holder = 1;
    const OTHER: Holder = 2;

    fn held(holders: &[Holder], elsewhere: bool, certain: bool, bytes: u64) -> Held {
        Held { holders: holders.to_vec(), elsewhere, certain, bytes }
    }

    fn ledger(files: &[(u64, Holder, u64, Option<Vec<Range>>)]) -> Ledger {
        let ledger = Ledger::new();
        for (inode, holder, allocated, shared) in files {
            assert!(ledger.add_name((1, *inode), Some(*holder), 1, *allocated));
            ledger.set_shared((1, *inode), shared.clone());
        }
        ledger
    }

    #[test]
    fn ranges_that_overlap_are_split_where_the_holders_change() {
        let ledger = ledger(&[
            (1, CACHE, 100, Some(vec![(0, 100)])),
            (2, PROJECT, 60, Some(vec![(0, 60)])),
            (3, OTHER, 60, Some(vec![(40, 60)])),
        ]);
        assert_eq!(
            ledger.settle([]),
            [
                held(&[CACHE, PROJECT], false, false, 40),
                held(&[CACHE, PROJECT, OTHER], false, false, 20),
                held(&[CACHE, OTHER], false, false, 40),
            ]
        );
    }

    #[test]
    fn a_file_that_maps_the_same_range_twice_holds_it_once() {
        let ledger = ledger(&[(1, PROJECT, 200, Some(vec![(0, 100), (0, 100)]))]);
        assert_eq!(ledger.settle([]), [held(&[PROJECT], false, false, 100)]);
    }

    #[test]
    fn a_file_that_could_not_be_asked_is_never_certain() {
        assert_eq!(ledger(&[(1, PROJECT, 100, None)]).settle([]), [held(&[PROJECT], false, false, 100)]);
    }

    #[test]
    fn a_name_the_scan_did_not_see_keeps_the_bytes() {
        let ledger = Ledger::new();
        assert!(ledger.add_name((1, 1), Some(PROJECT), 3, 100));
        assert!(!ledger.add_name((1, 1), Some(CACHE), 3, 100));
        assert_eq!(ledger.settle([]), [held(&[CACHE, PROJECT], true, true, 100)]);
    }
}
