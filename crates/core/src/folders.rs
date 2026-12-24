//! The folders a scan walked, and which of them get a row because they hold a lot that no part claims.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    path::{Path, PathBuf},
};

use crate::{
    ledger::Holder,
    measure::{Claim, Claims, LARGE},
};

/// Every folder by the number the walk gave it. The scanned folder is number 0, and a folder has a
/// higher number than the one around it.
#[derive(Default)]
pub(crate) struct Folders(Vec<Folder>);

struct Folder {
    parent: usize,
    /// The scanned folder has its whole path here.
    name: Box<OsStr>,
    /// The part that claims it.
    part: Option<Holder>,
    /// Bytes directly in it that nothing else holds, if no part claims it. Large files aren't in this.
    unclaimed: u64,
}

/// Bytes, and the number of the folder they count for.
pub(crate) type FolderBytes = Vec<(usize, u64)>;

/// What decides which folders get a row.
pub(crate) struct Rule<'a> {
    pub(crate) home: &'a Path,
    pub(crate) claims: &'a Claims,
    pub(crate) kept_whole: &'a HashSet<PathBuf>,
}

impl Folders {
    /// Adds a folder and returns the part it belongs to. Without a claim of its own it belongs to
    /// whatever the folder around it does.
    pub(crate) fn add(
        &mut self,
        id: usize,
        parent: Option<usize>,
        name: &OsStr,
        claim: Option<Claim>,
    ) -> Option<Holder> {
        let part = match claim {
            Some(Claim::Part(part)) => Some(part),
            Some(Claim::SetApart) => None,
            None => parent.and_then(|parent| self.0[parent].part),
        };
        // Folders arrive out of order, and those on another disk never do. An empty one holds nothing.
        while self.0.len() <= id {
            self.0.push(Folder { parent: 0, name: OsStr::new("").into(), part: None, unclaimed: 0 });
        }
        self.0[id] = Folder { parent: parent.unwrap_or(0), name: name.into(), part, unclaimed: 0 };
        part
    }

    /// The part that files directly in a folder belong to.
    pub(crate) fn part(&self, id: usize) -> Option<Holder> {
        self.0[id].part
    }

    pub(crate) fn add_bytes(&mut self, id: usize, bytes: u64) {
        self.0[id].unclaimed += bytes;
    }

    pub(crate) fn unclaimed(&self) -> impl Iterator<Item = (usize, u64)> {
        self.0.iter().map(|folder| folder.unclaimed).enumerate()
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
    /// that several places hold, and `in_large_files` those of large files, each counted for one folder.
    ///
    /// The row should have a name the user recognizes. So this starts at the scanned folder, and opens
    /// a folder that only holds what the rows are about. A folder that a tool made is never opened,
    /// because only the tool knows the names inside.
    pub(crate) fn choose(
        &self,
        rule: &Rule,
        shared: FolderBytes,
        in_large_files: FolderBytes,
    ) -> Vec<(PathBuf, usize)> {
        let mut besides_large_files: Vec<_> = self.0.iter().map(|folder| folder.unclaimed).collect();
        shared.into_iter().for_each(|(id, bytes)| besides_large_files[id] += bytes);
        let mut sizes = besides_large_files.clone();
        in_large_files.into_iter().for_each(|(id, bytes)| sizes[id] += bytes);

        let mut large_inside: HashMap<usize, Vec<usize>> = HashMap::new();
        for id in (1..sizes.len()).rev() {
            let parent = self.0[id].parent;
            sizes[parent] += sizes[id];
            besides_large_files[parent] += besides_large_files[id];
            if sizes[id] >= LARGE {
                large_inside.entry(parent).or_default().push(id);
            }
        }

        let mut rows = Vec::new();
        let mut candidates = Vec::new();
        if sizes.first().is_some_and(|all| *all >= LARGE) {
            candidates.push((0, false));
        }
        while let Some((id, is_in_tool_folder)) = candidates.pop() {
            let path = self.path(id);
            let inside = large_inside.remove(&id).unwrap_or_default();
            let is_tool_folder = is_in_tool_folder || rule.kept_whole.contains(&path);
            let is_part = |claim: &Claim| matches!(claim, Claim::Part(_));
            let holds_a_part = rule.claims.iter().any(|(claimed, claim)| is_part(claim) && claimed.starts_with(&path));

            let is_never_a_row = rule.home.starts_with(&path) || self.0[id].part.is_some();
            let is_kept_whole = is_tool_folder && !holds_a_part;
            let is_split = inside.len() >= if holds_a_part { 1 } else { 2 };
            let is_about_large_files = besides_large_files[id] < LARGE;
            if is_never_a_row || (!is_kept_whole && (is_split || is_about_large_files)) {
                candidates.extend(inside.into_iter().map(|inside| (inside, is_tool_folder)));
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
