//! What a view can rely on, whatever a scan or a saved file says.

use std::{collections::HashSet, ops::Deref, sync::Arc};

use reclaim_core::{BIGGEST, Scan, text};

/// A scan that keeps these limits. A scan that was just made always does, unless a kind is wrong. A saved one can
/// have been changed.
///
/// - No size is bigger than [`BIGGEST`], also not that of everything together.
/// - Every number of a part, a large folder or a large file is right, so none of the questions a [`Scan`] answers can
///   fail.
/// - No key is empty or has the character with the number 0. The keys of the units of a kind are different, those of
///   the parts of a unit, and those of large folders together with the paths of large files.
///
/// It is shared, so a copy costs nothing.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Checked(Arc<Scan>);

/// Which limit a scan doesn't keep.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Broken(&'static str);

impl Deref for Checked {
    type Target = Scan;

    fn deref(&self) -> &Scan {
        &self.0
    }
}

impl Checked {
    /// Whether anything takes space that a kind knows or that is large. If nothing does although something did before,
    /// a drive isn't connected, or a folder can't be read.
    #[must_use]
    pub fn has_something(&self) -> bool {
        self.sizes().iter().any(|size| *size > 0)
    }

    /// Whether this is the same scan, and not only one that found the same.
    #[must_use]
    pub fn is_same_as(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Checks a scan.
    ///
    /// # Errors
    ///
    /// Fails if the scan doesn't keep a limit.
    pub fn new(scan: Scan) -> Result<Self, Broken> {
        let check = |is_right: bool, problem| if is_right { Ok(()) } else { Err(Broken(problem)) };

        let mut next = 0;
        for unit in &scan.units {
            check(unit.first == next, "the parts aren't numbered in order")?;
            next += unit.unit.parts.len();
        }
        let loose = scan.large_folders.iter().map(|folder| folder.holder);
        for holder in loose.chain(scan.large_files.iter().map(|file| file.holder)) {
            check(holder == next, "the large folders and files aren't numbered in order")?;
            next += 1;
        }
        let mut inside = scan.large_folders.iter().flat_map(|folder| &folder.units_inside);
        check(inside.all(|unit| *unit < scan.units.len()), "a large folder holds a unit that isn't there")?;
        for held in &scan.held {
            check(held.holders.is_sorted_by(|a, b| a < b), "what holds some bytes isn't in order")?;
            check(held.holders.last().is_none_or(|last| *last < next), "something holds bytes that isn't there")?;
        }

        let all = scan.held.iter().try_fold(0_u64, |all, held| all.checked_add(held.bytes));
        let sizes = [all.unwrap_or(u64::MAX), scan.space.size, scan.space.free, scan.unasked.bytes];
        check(sizes.iter().all(|size| *size <= BIGGEST), "a size is bigger than any disk")?;

        const KEYS: &str = "two things have the same key, or a key can't be one";
        let units = scan.units.iter().map(|unit| (unit.kind.as_str(), unit.unit.key.as_str()));
        check(units.clone().all(|(kind, key)| is_key(kind) && is_key(key)) && are_different(units), KEYS)?;
        for unit in &scan.units {
            let parts = unit.unit.parts.iter().map(|part| part.key.as_str());
            check(parts.clone().all(is_key) && are_different(parts), KEYS)?;
        }
        let files: Vec<_> = scan.large_files.iter().map(|file| text(&file.path)).collect();
        let loose = scan.large_folders.iter().map(|folder| &folder.key).chain(&files);
        check(loose.clone().all(|key| is_key(key)) && are_different(loose), KEYS)?;
        Ok(Self(Arc::new(scan)))
    }
}

fn is_key(key: &str) -> bool {
    !key.is_empty() && !key.contains('\0')
}

fn are_different<T: Eq + std::hash::Hash>(mut keys: impl Iterator<Item = T>) -> bool {
    let mut seen = HashSet::new();
    keys.all(|key| seen.insert(key))
}
