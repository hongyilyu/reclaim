//! The folders a scan walked, and which of them get a row because they hold a lot that no part claims.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    path::{Path, PathBuf},
};

use crate::{
    ledger::{Holder, Place},
    measure::{Claims, LARGE},
};

/// Every folder by the number the walk gave it. The scanned folder is number 0, and a folder has a
/// higher number than the one around it.
#[derive(Default)]
pub(crate) struct Folders(Vec<Folder>);

struct Folder {
    parent: usize,
    /// The scanned folder has its whole path here.
    name: Box<OsStr>,
    place: Place,
    is_kept_whole: bool,
    /// Bytes directly in it that nothing else holds, if no part claims it.
    unclaimed: u64,
}

/// What decides which folders get a row.
pub(crate) struct Rule<'a> {
    pub(crate) home: &'a Path,
    pub(crate) claims: &'a Claims,
    pub(crate) kept_whole: &'a HashSet<PathBuf>,
}

impl Folders {
    /// Adds a folder. Without a claim of its own it belongs to whatever the folder around it does.
    pub(crate) fn add(
        &mut self,
        id: usize,
        parent: Option<usize>,
        name: &OsStr,
        claim: Option<Option<Holder>>,
        is_kept_whole: bool,
    ) -> Place {
        let around = parent.map(|parent| &self.0[parent]);
        let place = match (claim, around.map(|around| around.place)) {
            (Some(Some(part)), _) | (None, Some(Place::Part(part))) => Place::Part(part),
            _ => Place::Folder(id),
        };
        let is_kept_whole = is_kept_whole || around.is_some_and(|around| around.is_kept_whole);
        // Numbers of folders on another disk are skipped, and hold nothing.
        while self.0.len() <= id {
            let place = Place::Folder(self.0.len());
            self.0.push(Folder { parent: 0, name: OsStr::new("").into(), place, is_kept_whole: false, unclaimed: 0 });
        }
        self.0[id] = Folder { parent: parent.unwrap_or(0), name: name.into(), place, is_kept_whole, unclaimed: 0 };
        place
    }

    /// Whom the files directly in a folder belong to, and whether a tool made the folder.
    pub(crate) fn place(&self, id: usize) -> (Place, bool) {
        (self.0[id].place, self.0[id].is_kept_whole)
    }

    pub(crate) fn add_bytes(&mut self, id: usize, bytes: u64) {
        self.0[id].unclaimed += bytes;
    }

    pub(crate) fn unclaimed(&self) -> impl Iterator<Item = (Place, u64)> {
        self.0.iter().enumerate().map(|(id, folder)| (Place::Folder(id), folder.unclaimed))
    }

    pub(crate) fn path(&self, id: usize) -> PathBuf {
        let mut names = vec![&self.0[id].name];
        let mut id = id;
        while id != 0 {
            id = self.0[id].parent;
            names.push(&self.0[id].name);
        }
        names.into_iter().rev().map(Path::new).collect()
    }

    /// Picks the folders that get a row, in order of their paths. `shared` has the unclaimed bytes
    /// that several places hold, each counted for one folder.
    ///
    /// The row should have a name the user recognizes. So this starts at the scanned folder and
    /// opens a folder that only holds what the rows are about: the home folder and those around it,
    /// one with a part and something large, and one with two large folders.
    pub(crate) fn choose(&self, rule: &Rule, shared: impl IntoIterator<Item = (usize, u64)>) -> Vec<(PathBuf, usize)> {
        let mut sizes: Vec<_> = self.0.iter().map(|folder| folder.unclaimed).collect();
        for (id, bytes) in shared {
            sizes[id] += bytes;
        }
        let mut large_inside: HashMap<usize, Vec<usize>> = HashMap::new();
        for id in (1..sizes.len()).rev() {
            let parent = self.0[id].parent;
            sizes[parent] += sizes[id];
            if sizes[id] >= LARGE {
                large_inside.entry(parent).or_default().push(id);
            }
        }

        let mut rows = Vec::new();
        let mut candidates = if sizes.first().is_some_and(|all| *all >= LARGE) { vec![0] } else { Vec::new() };
        while let Some(id) = candidates.pop() {
            let path = self.path(id);
            let inside = large_inside.remove(&id).unwrap_or_default();
            let holds_a_part = rule.claims.iter().any(|(claim, part)| part.is_some() && claim.starts_with(&path));
            let is_opened = if rule.home.starts_with(&path) || matches!(self.0[id].place, Place::Part(_)) {
                true
            } else if holds_a_part {
                !inside.is_empty()
            } else {
                inside.len() > 1 && !rule.kept_whole.contains(&path)
            };
            if is_opened {
                candidates.extend(inside);
            } else {
                rows.push((path, id));
            }
        }
        rows.sort_unstable();
        rows
    }

    /// The row each folder is in, as an index into `rows`.
    pub(crate) fn rows_around(&self, rows: &[(PathBuf, usize)]) -> Vec<Option<usize>> {
        let mut around = vec![None; self.0.len()];
        for (row, (_, id)) in rows.iter().enumerate() {
            around[*id] = Some(row);
        }
        for id in 1..around.len() {
            around[id] = around[id].or(around[self.0[id].parent]);
        }
        around
    }
}
