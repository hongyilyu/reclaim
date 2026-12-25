//! Says in words what comparing some work with the default branch showed.

use std::{collections::BTreeSet, path::PathBuf};

use reclaim_core::text;

use super::{landed::Doubts, own::Work, refs::DefaultBranch};

/// What the sentences are about.
pub(super) struct Words<'a> {
    pub(super) default: &'a DefaultBranch,
    pub(super) work: &'a Work,
}

impl Words<'_> {
    pub(super) fn included(&self) -> String {
        let name = &self.default.name;
        match &self.work.merge {
            Some(merge) => format!("{}, and {name} still has everything it changed", self.as_of(merge)),
            None => format!("{name} has everything that its {} changed", self.count()),
        }
    }

    /// The app doesn't know that the same parts changed again (61), only that it doesn't find them.
    pub(super) fn missing(&self) -> String {
        let name = &self.default.name;
        let since = if self.default.remote.is_some() { ", as of the last fetch" } else { "" };
        let missing = format!("app can't find everything from its {} in {name}{since}", self.count());
        let later = "the same parts may have changed again or moved";
        match &self.work.merge {
            Some(merge) => format!("{}, but the {missing}, so {later}", self.as_of(merge)),
            None if self.work.is_in_history() => {
                format!("The history of {name} has its commits, but the {missing}, so {later}")
            }
            None => format!("The {missing}. If it was merged, {later}"),
        }
    }

    /// Names or counts all of it.
    pub(super) fn doubts(&self, doubts: &Doubts) -> String {
        let (name, mut sentences) = (&self.default.name, Vec::new());
        if !doubts.undone.is_empty() {
            let is = if doubts.undone.len() == 1 { "it is" } else { "they are" };
            let files = names(&doubts.undone);
            sentences.push(format!("The work added, changed or removed {files}, and in the end {is} as before"));
        }
        if !doubts.unclear.is_empty() {
            let files = names(&doubts.unclear);
            sentences.push(format!("The app can't tell whether the work took back something in {files}"));
        }
        if !sentences.is_empty() {
            sentences.push(if self.work.is_in_history() {
                format!("The history of {name} still has every step")
            } else {
                "Earlier versions may be nowhere else".to_owned()
            });
        }
        let removed = [("removed, renamed or replaced", &doubts.removed), ("removed text from", &doubts.shortened)];
        let removed = removed.into_iter().filter(|(_, files)| !files.is_empty());
        let removed: Vec<_> = removed.map(|(how, files)| format!("{how} {}", names(files))).collect();
        if !removed.is_empty() {
            let removed = removed.join(" and ");
            sentences
                .push(format!("The work {removed}. The app can't tell whether {name} still has that somewhere else"));
        }
        if let [first, others @ ..] = &doubts.merges[..] {
            let more = if others.is_empty() { String::new() } else { format!(" and {} more", others.len()) };
            let places: BTreeSet<_> = doubts.merges.iter().flat_map(|merge| &merge.places).flatten().cloned().collect();
            let place = if places.is_empty() { String::new() } else { format!(" in {}", names(&places)) };
            let maybe = if !places.is_empty() && doubts.merges.iter().any(|merge| merge.places.is_none()) {
                " and maybe in others"
            } else {
                ""
            };
            sentences.push(format!(
                "Its merge {}{more} may have changed or dropped something{place}{maybe}, and the app can't show that {name} did the same",
                short(&first.commit)
            ));
        }
        sentences.push(format!("Everything else that the work changed is in {name}"));
        sentences.join(". ")
    }

    pub(super) fn empty(&self) -> String {
        format!("Its {} changed no file", self.count())
    }

    fn as_of(&self, merge: &str) -> String {
        format!("It was merged into {} with {}", self.default.name, short(merge))
    }

    fn count(&self) -> String {
        match self.work.commits.len() {
            1 => "commit".to_owned(),
            count => format!("{count} commits"),
        }
    }
}

/// Enough of a commit's name to find it with.
pub(super) fn short(commit: &str) -> &str {
    commit.get(..8).unwrap_or(commit)
}

fn names(files: &BTreeSet<PathBuf>) -> String {
    let first = files.first().map(|file| text(file)).unwrap_or_default();
    match files.len() {
        0 | 1 => first,
        count => format!("{first} and {} more", count - 1),
    }
}
