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

/// A folder that gets a row.
#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct Row {
    pub(crate) path: PathBuf,
    pub(crate) folder: usize,
    /// With one inside, it can't be removed as a whole, so its large files have rows of their own.
    pub(crate) parts_inside: Vec<Holder>,
}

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
    pub(crate) fn choose(&self, rule: &Rule, shared: FolderBytes, in_large_files: FolderBytes) -> Vec<Row> {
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
        if sizes.first().is_none_or(|all| *all < LARGE) {
            return Vec::new();
        }
        let mut rows = self.rows_in(0, false, rule, &besides_large_files, &large_inside);
        rows.sort_unstable();
        rows
    }

    /// The rows for a folder of 1 GB or more: either the folder itself, or what opening it shows. The
    /// name should be one the user recognizes, so the folder is opened if that says more.
    fn rows_in(
        &self,
        id: usize,
        is_in_tool_folder: bool,
        rule: &Rule,
        besides_large_files: &[u64],
        large_inside: &HashMap<usize, Vec<usize>>,
    ) -> Vec<Row> {
        let path = self.path(id);
        let parts_inside: Vec<_> = rule
            .claims
            .iter()
            .filter_map(|(claimed, claim)| match claim {
                Claim::Part(part) if claimed.starts_with(&path) => Some(*part),
                _ => None,
            })
            .collect();
        let holds_a_part = !parts_inside.is_empty();
        let is_never_a_row = rule.home.starts_with(&path) || self.0[id].part.is_some();
        // Whoever has a tool's sign in their home folder still knows the names in it.
        let is_in_tool_folder = !is_never_a_row && (is_in_tool_folder || rule.kept_whole.contains(&path));
        if is_in_tool_folder && !holds_a_part {
            return vec![Row { path, folder: id, parts_inside }];
        }

        let inside = large_inside.get(&id).map_or(&[][..], Vec::as_slice);
        let below: Vec<_> = inside
            .iter()
            .flat_map(|id| self.rows_in(*id, is_in_tool_folder, rule, besides_large_files, large_inside))
            .collect();
        let is_about_large_files = besides_large_files[id] < LARGE;
        // What is left of an opened folder has no row, so opening it has to show a large folder.
        let is_split = !below.is_empty() && (holds_a_part || inside.len() > 1);
        if is_never_a_row || is_about_large_files || is_split {
            below
        } else {
            vec![Row { path, folder: id, parts_inside }]
        }
    }

    /// The row each folder is in, as an index into `rows`.
    pub(crate) fn rows_around(&self, rows: &[Row]) -> Vec<Option<usize>> {
        let mut around = vec![None; self.0.len()];
        for (at, row) in rows.iter().enumerate() {
            around[row.folder] = Some(at);
        }
        for id in 1..around.len() {
            around[id] = around[id].or(around[self.0[id].parent]);
        }
        around
    }
}
