use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::SystemTime,
};

use serde::{Deserialize, Serialize, de::Error as _};

use crate::{
    Disk, Error, Frees, Held, Holder, Kind, Noun, Progress, Rank, Unit, Warning, Words,
    measure::{Claim, Claims, Plan, measure},
    text,
    walk::{Tree, find_names},
};

/// What to scan.
#[derive(Clone, Debug)]
pub struct Options {
    /// The folder to scan, or `None` for the whole disk that holds the home folder.
    pub folder: Option<PathBuf>,
    /// The user's home folder.
    pub home: PathBuf,
    /// How many threads read the disk.
    pub threads: usize,
}

/// As many threads as a scan can make use of here.
#[must_use]
pub fn threads() -> usize {
    thread::available_parallelism().map_or(8, usize::from).min(16)
}

/// What takes the space on a disk. It is plain data, and everything it can answer comes from its
/// fields, so a saved scan answers the same questions. Read one with [`Scan::from_json`].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Scan {
    /// The folder that was scanned, without symbolic links in its path.
    #[serde(with = "crate::saved")]
    pub root: PathBuf,
    /// The user's home folder, without symbolic links in its path.
    #[serde(with = "crate::saved")]
    pub home: PathBuf,
    /// When the scan ended.
    #[serde(with = "crate::saved")]
    pub made: SystemTime,
    /// Whether that was a whole disk.
    pub is_whole_disk: bool,
    /// How big the disk is, read after the scan.
    pub space: Space,
    /// Every unit found, by kind and then by key.
    pub units: Vec<FoundUnit>,
    /// Folders with 1 GB or more that no part claims, by path.
    pub large_folders: Vec<LargeFolder>,
    /// Files of 1 GB or more that no part claims, by path. One in a large folder counts for that folder
    /// and isn't here, unless the folder also holds a part.
    pub large_files: Vec<LargeFile>,
    /// Who holds which bytes. This is the source of every size.
    pub held: Vec<Held>,
    /// What couldn't be read, so its size is unknown.
    pub unreadable: Vec<Unreadable>,
    /// Files that may share bytes with others, and nothing could tell. They count in full.
    pub unasked: Unasked,
    /// What the kinds couldn't find out.
    pub warnings: Vec<Warning>,
}

/// A unit, the kind that found it, and the numbers of its parts.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct FoundUnit {
    /// [`Kind::name`] of the kind that found it.
    pub kind: String,
    /// [`Kind::words`] of that kind. They belong to the program and aren't saved, like the next one.
    #[serde(skip)]
    pub words: Words,
    /// [`Kind::can_be_cleared`] of that kind.
    #[serde(skip)]
    pub can_be_cleared: bool,
    /// The unit as its kind described it, without parts that claim nothing on the scanned disk.
    pub unit: Unit,
    /// The number of its first part.
    pub first: Holder,
}

impl FoundUnit {
    /// The numbers of its parts, in order.
    #[must_use]
    pub fn holders(&self) -> Range<Holder> {
        self.first..self.first + self.unit.parts.len()
    }

    /// The bytes all its parts own. `sizes` comes from [`Scan::sizes`].
    #[must_use]
    pub fn size(&self, sizes: &[u64]) -> u64 {
        sizes[self.holders()].iter().sum()
    }
}

/// A folder that no part claims and that is large. It owns everything in it that nothing else does. A
/// project inside it isn't part of it, and with one inside, large files aren't either.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct LargeFolder {
    /// Identifies it, and stays the same between scans.
    pub key: String,
    /// Where it is.
    #[serde(with = "crate::saved")]
    pub path: PathBuf,
    /// Its number.
    pub holder: Holder,
    /// Units with a part inside it, by their place in [`Scan::units`]. Removing the folder would take
    /// those parts along.
    pub units_inside: Vec<usize>,
}

/// A large single file, such as a video.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct LargeFile {
    /// Where it is. A file with several names has the first by path here.
    #[serde(with = "crate::saved")]
    pub path: PathBuf,
    /// Its number.
    pub holder: Holder,
}

/// The biggest size there can be, in bytes. It is about a million GB, more than anybody's own disk has.
pub const BIGGEST: u64 = 1 << 50;

/// The size of a disk. Neither number is bigger than [`BIGGEST`].
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Space {
    /// All of it.
    pub size: u64,
    /// What the user can still fill.
    pub free: u64,
}

impl Space {
    /// Some network file systems say that they are bigger than anything can be. What is used is right all
    /// the same, so the rest is cut down.
    fn new(size: u64, free: u64) -> Self {
        let used = size.saturating_sub(free);
        let size = size.min(BIGGEST);
        Self { size, free: size.saturating_sub(used) }
    }
}

/// A folder the scan couldn't read, or couldn't read all of.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Unreadable {
    /// The folder.
    #[serde(with = "crate::saved")]
    pub path: PathBuf,
    /// Why not.
    pub reason: String,
}

/// Files the scan couldn't check for bytes they share, mostly because it couldn't open them.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Unasked {
    /// How many there are.
    pub files: u64,
    /// What they take together. At most this much is counted twice, and [`Scan::remainder`] is too small
    /// by at most as much.
    pub bytes: u64,
}

impl Unasked {
    /// What there is to know about them, if there are any, with [`Unasked::bytes`] as it is written there. For one folder,
    /// nothing says what couldn't be read.
    #[must_use]
    pub fn text(&self, is_whole_disk: bool, twice: &str) -> Option<String> {
        let files = Noun::new("file", "files").count(self.files);
        let text = format!(
            "{files} couldn't be checked for space shared with others, so they count in full. Up to {twice} may be \
             counted twice"
        );
        let rest = ", and what couldn't be read may be larger than shown by up to as much";
        (self.files > 0).then(|| format!("{text}{}.", if is_whole_disk { rest } else { "" }))
    }
}

/// What clearing a selection frees.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Freed {
    /// Only the selection holds these bytes.
    pub at_least: u64,
    /// The same, with bytes that a file the scan couldn't check may hold too.
    pub at_most: u64,
}

impl Scan {
    /// How many bytes each holder owns, by its number. When several hold the same bytes, the first
    /// owns them: a part before a large folder or file, parts by [`Rank`], and then by number.
    #[must_use]
    pub fn sizes(&self) -> Vec<u64> {
        self.sizes_of(|_| true)
    }

    /// The same, but only for bytes that something else holds too, also something that has no row of its own. Clearing
    /// one holder alone doesn't free these.
    #[must_use]
    pub fn shared_sizes(&self) -> Vec<u64> {
        self.sizes_of(|held| held.holders.len() > 1 || held.frees == Frees::Never)
    }

    fn sizes_of(&self, counts: impl Fn(&Held) -> bool) -> Vec<u64> {
        let ranks: Vec<Rank> = self.units.iter().flat_map(|unit| &unit.unit.parts).map(|part| part.rank).collect();
        let mut sizes = vec![0; ranks.len() + self.large_folders.len() + self.large_files.len()];
        for held in self.held.iter().filter(|held| counts(held)) {
            let (parts, others) = held.holders.split_at(held.holders.partition_point(|holder| *holder < ranks.len()));
            if let Some(owner) = parts.iter().min_by_key(|part| ranks[**part]).or(others.first()) {
                sizes[*owner] += held.bytes;
            }
        }
        sizes
    }

    /// What is left of the scanned folder: bytes no part claims, outside large folders and files.
    #[must_use]
    pub fn everything_else(&self) -> u64 {
        self.held.iter().filter(|held| held.holders.is_empty()).map(|held| held.bytes).sum()
    }

    /// The large files that own something, the largest first. Any other is a copy of something that is
    /// counted elsewhere. `sizes` comes from [`Scan::sizes`].
    #[must_use]
    pub fn large_files_by_size(&self, sizes: &[u64]) -> Vec<&LargeFile> {
        let mut files: Vec<_> = self.large_files.iter().filter(|file| sizes[file.holder] > 0).collect();
        files.sort_by_key(|file| Reverse(sizes[file.holder]));
        files
    }

    /// The rest of the disk: what couldn't be read, what the file system uses itself, and whatever
    /// is outside the scanned folder.
    #[must_use]
    pub fn remainder(&self) -> u64 {
        self.used().saturating_sub(self.counted())
    }

    /// How much more the rows add up to than the disk has. It is nothing unless bytes were counted
    /// twice, or files changed during the scan.
    #[must_use]
    pub fn excess(&self) -> u64 {
        self.counted().saturating_sub(self.used())
    }

    /// What clearing all of these together frees. This is not the sum of clearing each alone.
    #[must_use]
    pub fn frees(&self, selected: &[Holder]) -> Freed {
        let selected: HashSet<_> = selected.iter().collect();
        let mut freed = Freed { at_least: 0, at_most: 0 };
        for held in self.held.iter().filter(|held| held.holders.iter().all(|holder| selected.contains(holder))) {
            match held.frees {
                Frees::Always => {
                    freed.at_least += held.bytes;
                    freed.at_most += held.bytes;
                }
                Frees::Maybe => freed.at_most += held.bytes,
                Frees::Never => {}
            }
        }
        freed
    }

    /// Reads a scan that serde wrote as JSON. Each unit gets the words of its kind again, which aren't written.
    ///
    /// # Errors
    ///
    /// Fails if this isn't a scan, or if it has a kind that isn't in `kinds`.
    pub fn from_json(json: &str, kinds: &[&dyn Kind]) -> Result<Self, serde_json::Error> {
        let mut scan: Self = serde_json::from_str(json)?;
        for found in &mut scan.units {
            let kind = kinds.iter().find(|kind| kind.name() == found.kind);
            let kind = kind.ok_or_else(|| serde_json::Error::custom(format!("there is no kind {:?}", found.kind)))?;
            (found.words, found.can_be_cleared) = (kind.words(), kind.can_be_cleared());
        }
        Ok(scan)
    }

    fn used(&self) -> u64 {
        self.space.size.saturating_sub(self.space.free)
    }

    fn counted(&self) -> u64 {
        self.held.iter().map(|held| held.bytes).sum()
    }
}

/// Scans a disk or a folder. This reads and never writes.
///
/// # Errors
///
/// Fails if there is nothing to scan, and if it is cancelled. Folders that can't be read don't make
/// it fail. They are in the result.
pub fn scan(kinds: &[&dyn Kind], options: &Options, progress: &Arc<Progress>) -> Result<Scan, Error> {
    let home = &options.home;
    let home = home.canonicalize().map_err(|source| Error::Unreadable { path: home.clone(), source })?;
    let tree = Arc::new(match &options.folder {
        Some(folder) => Tree::folder(folder)?,
        None => Tree::disk_of(&home)?,
    });

    let names = kinds.iter().flat_map(|kind| kind.looks_for()).collect();
    let named = find_names(&tree, names, options.threads, progress)?;
    let disk = Disk {
        home,
        named,
        progress,
        set_apart: Mutex::default(),
        kept_whole: Mutex::default(),
        warnings: Mutex::default(),
        threads: options.threads,
    };
    let mut found = Vec::new();
    for kind in kinds {
        progress.check()?;
        let mut units = disk.doing(&format!("Looking at: {}", kind.name()), || kind.find(&disk));
        progress.remove_temporary_folder();
        units.sort_by(|a, b| a.key.cmp(&b.key));
        found.extend(units.into_iter().map(|unit| FoundUnit {
            kind: kind.name().to_owned(),
            words: kind.words(),
            can_be_cleared: kind.can_be_cleared(),
            unit,
            first: 0,
        }));
    }
    progress.check()?;

    let set_apart = disk.set_apart.into_inner().unwrap_or_else(PoisonError::into_inner);
    let kept_whole = disk.kept_whole.into_inner().unwrap_or_else(PoisonError::into_inner);
    let kept_whole = kept_whole.iter().filter_map(|folder| folder.canonicalize().ok()).collect();
    let (units, claims) = claim(found, set_apart, &tree.root);
    let parts = units.last().map_or(0, |unit| unit.holders().end);
    let plan = Plan { home: disk.home.clone(), claims, parts, kept_whole, threads: options.threads };
    let measured = measure(&tree, plan, progress)?;

    let large_folder = |(at, (path, parts_inside)): (usize, (PathBuf, Vec<Holder>))| {
        let is_inside = |unit: &FoundUnit| parts_inside.iter().any(|part| unit.holders().contains(part));
        let units_inside = (0..units.len()).filter(|unit| is_inside(&units[*unit])).collect();
        LargeFolder { key: text(&path), holder: parts + at, units_inside, path }
    };
    let large_folders: Vec<_> = measured.large_folders.into_iter().enumerate().map(large_folder).collect();
    let first_file = parts + large_folders.len();
    let large_file = |(at, path)| LargeFile { path, holder: first_file + at };
    Ok(Scan {
        root: tree.root.clone(),
        home: disk.home,
        made: SystemTime::now(),
        is_whole_disk: options.folder.is_none(),
        space: space_of(&tree.root)?,
        units,
        large_folders,
        large_files: measured.large_files.into_iter().enumerate().map(large_file).collect(),
        held: measured.held,
        unreadable: measured
            .unreadable
            .into_iter()
            .map(|(path, reason)| Unreadable { path, reason: reason.to_string() })
            .collect(),
        unasked: measured.unasked,
        warnings: disk.warnings.into_inner().unwrap_or_else(PoisonError::into_inner),
    })
}

/// Settles who gets each folder and numbers the parts. When several parts claim the same folder, the
/// first by rank gets it. A part that named folders and got none is left out.
fn claim(mut units: Vec<FoundUnit>, set_apart: Vec<PathBuf>, root: &Path) -> (Vec<FoundUnit>, Claims) {
    // A kind can name a folder that doesn't exist here, such as the usual place of a cache.
    let on_scanned_disk =
        |path: &PathBuf| path.canonicalize().ok().filter(|path| path.starts_with(root) || root.starts_with(path));
    let mut best: HashMap<PathBuf, (Rank, usize, usize)> = HashMap::new();
    for (unit_at, unit) in units.iter().enumerate() {
        for (part_at, part) in unit.unit.parts.iter().enumerate() {
            let bid = (part.rank, unit_at, part_at);
            for path in part.paths.iter().filter_map(on_scanned_disk) {
                best.entry(path).and_modify(|best| *best = bid.min(*best)).or_insert(bid);
            }
        }
    }
    let mut won: HashMap<(usize, usize), Vec<PathBuf>> = HashMap::new();
    for (path, (_, unit_at, part_at)) in best {
        won.entry((unit_at, part_at)).or_default().push(path);
    }

    for (unit_at, unit) in units.iter_mut().enumerate() {
        let mut part_at = 0;
        unit.unit.parts.retain_mut(|part| {
            let named_none = part.paths.is_empty();
            part.paths = won.remove(&(unit_at, part_at)).unwrap_or_default();
            part.paths.sort_unstable();
            part_at += 1;
            named_none || !part.paths.is_empty()
        });
    }
    units.retain(|unit| unit.unit.parts.iter().any(|part| !part.paths.is_empty()));

    let mut claims: Claims = set_apart.iter().filter_map(on_scanned_disk).map(|path| (path, Claim::SetApart)).collect();
    let mut next = 0;
    for unit in &mut units {
        unit.first = next;
        for part in &unit.unit.parts {
            claims.extend(part.paths.iter().map(|path| (path.clone(), Claim::Part(next))));
            next += 1;
        }
    }
    (units, claims)
}

fn space_of(root: &Path) -> Result<Space, Error> {
    let disk = rustix::fs::statvfs(root)
        .map_err(|source| Error::Unreadable { path: root.to_path_buf(), source: source.into() })?;
    let bytes = |blocks: u64| blocks.saturating_mul(disk.f_frsize);
    Ok(Space::new(bytes(disk.f_blocks), bytes(disk.f_bavail)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_network_disk_that_claims_too_much_keeps_what_is_used() {
        assert_eq!(Space::new(1_000, 300), Space { size: 1_000, free: 300 });
        assert_eq!(Space::new(1 << 63, (1 << 63) - 5_000), Space { size: BIGGEST, free: BIGGEST - 5_000 });
        assert_eq!(Space::new(u64::MAX, 0), Space { size: BIGGEST, free: 0 });
    }
}
