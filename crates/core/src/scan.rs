use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use crate::{
    Disk, Error, Held, Holder, Kind, Progress, Rank, Unit, Warning,
    measure::{Claims, measure},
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

/// What takes the space on a disk. It is plain data, and everything it can answer comes from its
/// fields, so a saved scan answers the same questions.
#[derive(Clone, Debug)]
pub struct Scan {
    /// The folder that was scanned, without symbolic links in its path.
    pub root: PathBuf,
    /// Whether that was a whole disk.
    pub is_whole_disk: bool,
    /// How big the disk is, read after the scan.
    pub space: Space,
    /// Every unit found, by kind and then by key.
    pub units: Vec<FoundUnit>,
    /// Files of 1 GB or more that no part claims. They are numbered as holders after the last part.
    pub large_files: Vec<PathBuf>,
    /// Who holds which bytes. This is the source of every size.
    pub held: Vec<Held>,
    /// What couldn't be read, so its size is unknown.
    pub unreadable: Vec<Unreadable>,
    /// What else the user should know.
    pub warnings: Vec<Warning>,
}

/// A unit, the kind that found it, and the numbers of its parts.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FoundUnit {
    /// [`Kind::name`] of the kind that found it.
    pub kind: String,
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
}

/// The size of a disk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Space {
    /// All of it.
    pub size: u64,
    /// What the user can still fill.
    pub free: u64,
}

/// A folder the scan couldn't read, or couldn't read all of.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Unreadable {
    /// The folder.
    pub path: PathBuf,
    /// Why not.
    pub reason: String,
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
    /// by [`Rank`] owns them, and then the one with the lowest number.
    #[must_use]
    pub fn sizes(&self) -> Vec<u64> {
        let ranks: Vec<Rank> = self.units.iter().flat_map(|unit| &unit.unit.parts).map(|part| part.rank).collect();
        let mut sizes = vec![0; ranks.len() + self.large_files.len()];
        for held in &self.held {
            // A large file has no rank, because no part claims it. `None` would come first.
            let owner = held.holders.iter().min_by_key(|holder| (ranks.get(**holder).is_none(), ranks.get(**holder)));
            if let Some(owner) = owner {
                sizes[*owner] += held.bytes;
            }
        }
        sizes
    }

    /// The bytes no part claims, without the large files.
    #[must_use]
    pub fn everything_else(&self) -> u64 {
        self.held.iter().filter(|held| held.holders.is_empty()).map(|held| held.bytes).sum()
    }

    /// The rest of the disk: what couldn't be read, what the file system uses itself, and whatever
    /// is outside the scanned folder.
    #[must_use]
    pub fn remainder(&self) -> u64 {
        self.space.size.saturating_sub(self.space.free).saturating_sub(self.counted())
    }

    /// What clearing all of these together frees. This is not the sum of clearing each alone.
    #[must_use]
    pub fn frees(&self, selected: &[Holder]) -> Freed {
        let selected: HashSet<_> = selected.iter().collect();
        let freed = self
            .held
            .iter()
            .filter(|held| !held.elsewhere && held.holders.iter().all(|holder| selected.contains(holder)));
        freed.fold(Freed { at_least: 0, at_most: 0 }, |freed, held| Freed {
            at_least: freed.at_least + if held.certain { held.bytes } else { 0 },
            at_most: freed.at_most + held.bytes,
        })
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
    let disk = Disk { home, named, progress, set_apart: Mutex::default(), warnings: Mutex::default() };
    let mut found = Vec::new();
    for kind in kinds {
        let mut units = kind.find(&disk);
        units.sort_by(|a, b| a.key.cmp(&b.key));
        found.extend(units.into_iter().map(|unit| FoundUnit { kind: kind.name().to_owned(), unit, first: 0 }));
    }
    progress.check()?;

    let set_apart = disk.set_apart.into_inner().unwrap_or_else(PoisonError::into_inner);
    let (units, claims) = claim(found, set_apart, &tree.root);
    let parts = units.last().map_or(0, |unit| unit.holders().end);
    let measured = measure(&tree, claims, parts, options.threads, progress)?;

    let mut scan = Scan {
        root: tree.root.clone(),
        is_whole_disk: options.folder.is_none(),
        space: space_of(&tree.root)?,
        units,
        large_files: measured.large_files,
        held: measured.held,
        unreadable: measured
            .unreadable
            .into_iter()
            .map(|(path, reason)| Unreadable { path, reason: reason.to_string() })
            .collect(),
        warnings: disk.warnings.into_inner().unwrap_or_else(PoisonError::into_inner),
    };
    if measured.unasked > 0 {
        let files = measured.unasked;
        let message = format!("{files} files couldn't be asked which space they share, so they are counted in full.");
        scan.warnings.push(Warning { path: None, message });
    }
    let used = scan.space.size.saturating_sub(scan.space.free);
    if scan.counted() > used {
        let message = "The files add up to more than the disk says is used, so the rows add up to more than its size. \
                       Files changed during the scan, or some of them share space in a way the scan can't see.";
        scan.warnings.push(Warning { path: None, message: message.to_owned() });
    }
    Ok(scan)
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

    let mut claims: Claims = set_apart.iter().filter_map(on_scanned_disk).map(|path| (path, None)).collect();
    let mut next = 0;
    for unit in &mut units {
        unit.first = next;
        for part in &unit.unit.parts {
            claims.extend(part.paths.iter().map(|path| (path.clone(), Some(next))));
            next += 1;
        }
    }
    (units, claims)
}

fn space_of(root: &Path) -> Result<Space, Error> {
    let disk = rustix::fs::statvfs(root)
        .map_err(|source| Error::Unreadable { path: root.to_path_buf(), source: source.into() })?;
    Ok(Space { size: disk.f_blocks * disk.f_frsize, free: disk.f_bavail * disk.f_frsize })
}
