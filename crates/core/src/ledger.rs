//! One table for hard links and clones: bytes by the exact set of holders.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Mutex, MutexGuard, PoisonError},
};

use serde::{Deserialize, Serialize};

/// The number of a part, a large folder or a large file within one scan.
pub type Holder = usize;

/// Bytes that the same holders hold together.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Held {
    /// In ascending order. Empty for bytes in everything else.
    pub holders: Vec<Holder>,
    /// What happens to the bytes when all of the holders are cleared.
    pub frees: Frees,
    /// How many bytes, each counted once.
    pub bytes: u64,
}

/// Whether clearing everything that is known to hold some bytes frees them.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Frees {
    /// Yes. Nothing else holds them.
    Always,
    /// Only if a file the scan couldn't check doesn't hold them too. This is so for every clone,
    /// because the system doesn't say how many copies there are.
    Maybe,
    /// No. Something in everything else holds them too, or a file the scan never saw.
    Never,
}

/// Who holds a file during the walk, before large folders are known.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Place {
    Part(Holder),
    /// The folder it is in, which no part claims, by its number in [`crate::folders::Folders`].
    Folder(usize),
    /// The file itself, because it is large and may get a row, numbered as the walk found them.
    LargeFile(usize),
}

/// Device and inode number.
pub(crate) type FileId = (u64, u64);

/// Where a range of bytes is on the disk, and how long it is.
pub(crate) type Range = (u64, u64);

/// A clone alone in its range has a partner somewhere if the system only reports ranges that are
/// shared right now. macOS reports files that may share, so there it proves nothing.
const ALONE_MEANS_ELSEWHERE: bool = cfg!(target_os = "linux");

struct File {
    /// Sorted.
    places: Vec<Place>,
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
    pub(crate) fn add_name(&self, id: FileId, place: Place, links: u64, allocated: u64) -> bool {
        let mut files = self.shard(id);
        let first = !files.contains_key(&id);
        let file =
            files.entry(id).or_insert(File { places: Vec::new(), names: 0, links, allocated, shared: Some(vec![]) });
        file.names += 1;
        if let Err(at) = file.places.binary_search(&place) {
            file.places.insert(at, place);
        }
        first
    }

    /// Sets the ranges a file shares with others, or `None` if it couldn't be asked.
    pub(crate) fn set_shared(&self, id: FileId, shared: Option<Vec<Range>>) {
        if let Some(file) = self.shard(id).get_mut(&id) {
            file.shared = shared;
        }
    }

    /// Splits the bytes of all its files by who holds them.
    pub(crate) fn settle(self) -> Table<Place> {
        let mut table = Table::default();
        let mut files = Vec::new();
        let mut edges = Vec::new();
        let shards = self.shards.into_iter().map(|shard| shard.into_inner().unwrap_or_else(PoisonError::into_inner));
        for file in shards.flat_map(HashMap::into_values) {
            let unless_unseen = |frees| if file.names < file.links { Frees::Never } else { frees };
            match &file.shared {
                // Its own bytes could be a clone of any other file's.
                None => table.add(file.places.clone(), unless_unseen(Frees::Maybe), file.allocated),
                Some(ranges) => {
                    let shared = ranges.iter().map(|range| range.1).sum();
                    let own = file.allocated.saturating_sub(shared);
                    table.add(file.places.clone(), unless_unseen(Frees::Always), own);
                    // macOS can report a clone without any data.
                    for &(start, length) in ranges.iter().filter(|range| range.1 > 0) {
                        edges.push((start, true, files.len()));
                        edges.push((start + length, false, files.len()));
                    }
                }
            }
            files.push(file);
        }

        edges.sort_unstable();
        let mut active: BTreeMap<Place, usize> = BTreeMap::new();
        let (mut copies, mut unseen_names, mut last) = (0_usize, 0_usize, 0);
        for (at, begins, file) in edges {
            if copies > 0 && at > last {
                let is_elsewhere = unseen_names > 0 || (ALONE_MEANS_ELSEWHERE && copies == 1);
                let frees = if is_elsewhere { Frees::Never } else { Frees::Maybe };
                table.add(active.keys().copied().collect(), frees, at - last);
            }
            last = at;
            let file = &files[file];
            let unseen = usize::from(file.names < file.links);
            if begins {
                copies += 1;
                unseen_names += unseen;
                for place in &file.places {
                    *active.entry(*place).or_default() += 1;
                }
            } else {
                copies -= 1;
                unseen_names -= unseen;
                for place in &file.places {
                    if let Some(count) = active.get_mut(place) {
                        *count -= 1;
                        if *count == 0 {
                            active.remove(place);
                        }
                    }
                }
            }
        }
        table
    }
}

/// Bytes by the exact set that holds them, and by whether clearing that set frees them.
pub(crate) struct Table<T>(BTreeMap<(Vec<T>, Frees), u64>);

impl<T> Default for Table<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T: Copy + Ord> Table<T> {
    /// `holders` is sorted and names each once.
    pub(crate) fn add(&mut self, holders: Vec<T>, frees: Frees, bytes: u64) {
        if bytes > 0 {
            *self.0.entry((holders, frees)).or_default() += bytes;
        }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&[T], Frees, u64)> {
        self.0.iter().map(|((holders, frees), bytes)| (holders.as_slice(), *frees, *bytes))
    }
}

impl Table<Holder> {
    pub(crate) fn into_held(self) -> Vec<Held> {
        self.0.into_iter().map(|((holders, frees), bytes)| Held { holders, frees, bytes }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CACHE: Place = Place::Part(0);
    const PROJECT: Place = Place::Part(1);
    const OTHER: Place = Place::Folder(2);

    fn ledger(files: &[(u64, Place, u64, Option<Vec<Range>>)]) -> Ledger {
        let ledger = Ledger::new();
        for (inode, place, allocated, shared) in files {
            assert!(ledger.add_name((1, *inode), *place, 1, *allocated));
            ledger.set_shared((1, *inode), shared.clone());
        }
        ledger
    }

    fn settle(ledger: Ledger) -> Vec<(Vec<Place>, Frees, u64)> {
        ledger.settle().iter().map(|(places, frees, bytes)| (places.to_vec(), frees, bytes)).collect()
    }

    #[test]
    fn ranges_that_overlap_are_split_where_the_holders_change() {
        let ledger = ledger(&[
            (1, CACHE, 100, Some(vec![(0, 100)])),
            (2, PROJECT, 60, Some(vec![(0, 60)])),
            (3, OTHER, 60, Some(vec![(40, 60)])),
        ]);
        assert_eq!(
            settle(ledger),
            [
                (vec![CACHE, PROJECT], Frees::Maybe, 40),
                (vec![CACHE, PROJECT, OTHER], Frees::Maybe, 20),
                (vec![CACHE, OTHER], Frees::Maybe, 40),
            ]
        );
    }

    #[test]
    fn a_file_that_maps_the_same_range_twice_holds_it_once() {
        let ledger = ledger(&[(1, PROJECT, 200, Some(vec![(0, 100), (0, 100)]))]);
        assert_eq!(settle(ledger), [(vec![PROJECT], Frees::Maybe, 100)]);
    }

    #[test]
    fn a_range_without_bytes_holds_nothing() {
        let ledger = ledger(&[(1, CACHE, 10, Some(vec![(0, 0)])), (2, PROJECT, 50, Some(vec![(0, 50), (90, 0)]))]);
        let places: Vec<_> = settle(ledger).into_iter().map(|(places, _, bytes)| (places, bytes)).collect();
        assert_eq!(places, [(vec![CACHE], 10), (vec![PROJECT], 50)]);
    }

    #[test]
    fn a_file_that_could_not_be_asked_is_never_certain() {
        assert_eq!(settle(ledger(&[(1, PROJECT, 100, None)])), [(vec![PROJECT], Frees::Maybe, 100)]);
    }

    #[test]
    fn a_name_the_scan_did_not_see_keeps_the_bytes() {
        let ledger = Ledger::new();
        assert!(ledger.add_name((1, 1), PROJECT, 3, 100));
        assert!(!ledger.add_name((1, 1), CACHE, 3, 100));
        assert_eq!(settle(ledger), [(vec![CACHE, PROJECT], Frees::Never, 100)]);
    }
}
