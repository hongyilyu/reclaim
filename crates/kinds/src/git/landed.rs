//! Finds out whether work reached the default branch, by comparing what is in the files.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::PathBuf,
};

use reclaim_core::Disk;

use super::{
    changes::{Change, Step, Version},
    command::{GitError, no_answer},
    log::Log,
    objects::Objects,
    own::{Found, Work},
    reasons::Words,
    refs::DefaultBranch,
};

/// Whether some work is finished, in words for the user.
#[derive(Clone, Debug)]
pub(crate) enum Verdict {
    /// The default branch has all of it, and this says how.
    Finished(String),
    /// The app can't show that the default branch has all of it. GitHub may know more.
    Open(String),
    /// Something about the work itself keeps the app from telling, or there is none.
    Unclear(String),
}

/// What comparing the files of some work with those of the default branch showed.
enum Comparison {
    Included,
    Missing,
    /// It changes no file.
    Empty,
    /// The default branch has all that is left of it, and the app can't show the rest.
    Doubtful(Doubts),
}

/// Everything about some work that the app can't show. The user looks at what a reason names, so none of it may
/// be missing here.
#[derive(Default)]
pub(super) struct Doubts {
    /// The work did something to these files, and in the end they are what they were before.
    pub(super) undone: BTreeSet<PathBuf>,
    /// It may have taken back something in these.
    pub(super) unclear: BTreeSet<PathBuf>,
    /// It removed, renamed or replaced these.
    pub(super) removed: BTreeSet<PathBuf>,
    /// It removed text from these.
    pub(super) shortened: BTreeSet<PathBuf>,
    /// These merges in it may have changed or dropped something themselves.
    pub(super) merges: Vec<UnclearMerge>,
}

pub(super) struct UnclearMerge {
    pub(super) commit: String,
    /// Where it may have, if the app can tell.
    pub(super) places: Option<BTreeSet<PathBuf>>,
}

impl Doubts {
    fn is_empty(&self) -> bool {
        let files = [&self.undone, &self.unclear, &self.removed, &self.shortened];
        files.iter().all(|files| files.is_empty()) && self.merges.is_empty()
    }
}

/// Compares commits of one repository.
pub(crate) struct Judge<'a> {
    pub(crate) objects: Objects,
    /// At least one, or why there is none to compare with.
    pub(crate) defaults: Result<&'a [DefaultBranch], &'static str>,
    pub(crate) disk: &'a Disk<'a>,
}

impl Judge<'_> {
    /// Whether everything that led to `tip` is in the default branch. `log` is that of the branch or the
    /// checkout. If Git gives no answer, that is the reason.
    pub(crate) fn judge(&self, tip: &str, log: Option<&Log>) -> Verdict {
        let defaults = match self.defaults {
            Ok(defaults) => defaults,
            Err(reason) => return Verdict::Unclear(reason.to_owned()),
        };
        let (mut finished, mut problems, mut is_open) = (None, Vec::new(), false);
        for default in defaults {
            let no_answer = |error| Verdict::Unclear(no_answer("whether it is finished", &error));
            match self.judge_for(default, tip, log).unwrap_or_else(no_answer) {
                Verdict::Finished(proof) => drop(finished.get_or_insert((proof, &default.name))),
                Verdict::Open(problem) => {
                    is_open = true;
                    problems.push(problem);
                }
                Verdict::Unclear(problem) => problems.push(problem),
            }
        }
        match finished {
            Some((proof, _)) if problems.is_empty() => return Verdict::Finished(proof),
            Some((_, name)) => {
                problems.push(format!("{name} has all of the work, and it can be the default branch too"));
            }
            None => {}
        }
        problems.dedup();
        let problems = problems.join(". ");
        if is_open { Verdict::Open(problems) } else { Verdict::Unclear(problems) }
    }

    fn judge_for(&self, default: &DefaultBranch, tip: &str, log: Option<&Log>) -> Result<Verdict, GitError> {
        let work = match self.objects.find_work(default, tip, log)? {
            Found::Work(work) => work,
            Found::Unclear(reason) => return Ok(Verdict::Unclear(reason)),
        };
        let words = Words { default, work: &work };
        Ok(match self.compare(&default.commit, &work, tip)? {
            Comparison::Included if !shows_own_commits(log, &work) => Verdict::Unclear(format!(
                "{}, but Git's log doesn't show that any of its commits was made on it",
                words.included()
            )),
            Comparison::Included => Verdict::Finished(words.included()),
            Comparison::Missing => Verdict::Open(words.missing()),
            Comparison::Empty => Verdict::Unclear(words.empty()),
            Comparison::Doubtful(doubts) => Verdict::Open(words.doubts(&doubts)),
        })
    }

    /// One of these that would be lost if only `kept` stays, because what it changed isn't in the default
    /// branch either. After a rebase, the changes of the old commits usually are. The set is sorted, so that the
    /// same one is named each time.
    pub(crate) fn would_lose(&self, named: &BTreeSet<&str>, kept: &HashSet<&str>) -> Result<Option<String>, GitError> {
        if named.is_empty() {
            return Ok(None);
        }
        self.go_on()?;
        let types_of =
            |names: String| self.objects.ask_about(&["cat-file", "--batch-check=%(objectname) %(objecttype)"], names);
        let types = types_of(named.iter().map(|id| format!("{id}\n")).collect())?;
        let (mut commits, mut others) = (Vec::new(), Vec::new());
        for line in types.lines() {
            match line.split_once(' ') {
                Some((id, "commit")) => commits.push(id),
                Some((id, "tag" | "tree" | "blob")) => others.push(id),
                _ => return Err(GitError::Failed("one of them isn't on this disk".to_owned())),
            }
        }
        if others.iter().any(|id| !kept.contains(id)) {
            // After a rebase, Git still names the folder of the last commit. Nothing says where any other
            // folder or file would have to be.
            let folders = types_of(kept.iter().chain(&commits).map(|id| format!("{id}^{{tree}}\n")).collect())?;
            let folders: HashSet<_> = folders.lines().filter_map(|line| line.strip_suffix(" tree")).collect();
            others.retain(|id| !kept.contains(id) && !folders.contains(id));
            if let Some(lost) = others.iter().min() {
                return Ok(Some((*lost).to_owned()));
            }
        }
        if commits.is_empty() {
            return Ok(None);
        }
        let kept: String = kept.iter().map(|id| format!("^{id}\n")).collect();
        let unkept = self.objects.ask_about(&["rev-list", "--stdin"], commits.join("\n") + "\n" + &kept)?;
        let unkept: Vec<_> = unkept.lines().filter(|commit| named.contains(commit)).collect();
        // Without a default branch, nothing shows that something else has it.
        let defaults = self.defaults.unwrap_or_default();
        if defaults.is_empty() || unkept.len() > MOST_COMPARED {
            return Ok(unkept.first().map(|commit| (*commit).to_owned()));
        }
        for commit in unkept {
            for default in defaults {
                let comparison = match self.objects.find_work(default, commit, None)? {
                    Found::Work(work) => Some(self.compare(&default.commit, &work, commit)?),
                    Found::Unclear(_) => None,
                };
                if !matches!(comparison, Some(Comparison::Included | Comparison::Empty)) {
                    return Ok(Some(commit.to_owned()));
                }
            }
        }
        Ok(None)
    }

    /// Whether `target`, which is a commit of the default branch, has everything that the work changed.
    fn compare(&self, target: &str, work: &Work, tip: &str) -> Result<Comparison, GitError> {
        let steps = self.objects.steps(&work.commits)?;
        let result = self.objects.result(work, &steps, tip)?;
        if steps.is_empty() && result.iter().all(|(_, changes)| changes.is_empty()) {
            return Ok(Comparison::Empty);
        }
        for (before, changes) in &result {
            if !self.has_all(target, changes, before)? {
                return Ok(Comparison::Missing);
            }
        }
        // What each file is in the end, if it isn't what it was before the work.
        let end = result.iter().flat_map(|(_, changes)| changes).map(|change| (&change.path, &change.new));
        let end: HashMap<_, _> = end.collect();
        let mut doubts = self.taken_back(&steps, &end)?;
        doubts.merges = self.unclear_merges(work.unmerged())?;
        // That something is gone doesn't show that it was removed and not moved (60). Another commit that is
        // there doesn't show it either.
        let known: HashSet<_> = work.merged().iter().chain(doubts.merges.iter().map(|merge| &merge.commit)).collect();
        for step in steps.chunk_by(|one, other| one.commit == other.commit) {
            if known.contains(&step[0].commit) {
                continue;
            }
            self.go_on()?;
            let gone = step.iter().map(|step| &step.change).filter(|change| change.old.is_gone(&change.new));
            doubts.removed.extend(gone.map(|change| change.path.clone()));
            doubts.shortened.extend(self.objects.only_removed_text(step)?);
        }
        // What the work took back is one doubt and not two. But a file can be gone in the end that it had changed.
        doubts.removed.retain(|file| !doubts.undone.contains(file));
        doubts.shortened.retain(|file| !doubts.undone.contains(file) && !doubts.unclear.contains(file));
        Ok(if doubts.is_empty() { Comparison::Included } else { Comparison::Doubtful(doubts) })
    }

    /// The merges among these commits that may have changed or dropped something themselves. One didn't if each
    /// of its files is as one side had made it, and the other side hadn't touched it or had made it the same.
    /// What a merge drops by taking one side for everything isn't there to be seen in it alone.
    fn unclear_merges(&self, commits: &[String]) -> Result<Vec<UnclearMerge>, GitError> {
        let mut found = Vec::new();
        if commits.is_empty() {
            return Ok(found);
        }
        let merges = ["rev-list", "--stdin", "--no-walk=unsorted", "--merges", "--parents"];
        for line in self.objects.ask_about(&merges, commits.join("\n") + "\n")?.lines() {
            self.go_on()?;
            let ids: Vec<_> = line.split(' ').collect();
            let places = match ids[..] {
                [merge, one, other] => match &self.objects.bases(one, other)?[..] {
                    [base] => Some(self.own_places(base, [one, other], merge)?),
                    _ => None,
                },
                _ => None,
            };
            if places.as_ref().is_none_or(|places| !places.is_empty()) {
                found.push(UnclearMerge { commit: ids[0].to_owned(), places });
            }
        }
        Ok(found)
    }

    /// Where a merge isn't only what its two sides had done since `base`.
    fn own_places(&self, base: &str, sides: [&str; 2], merge: &str) -> Result<BTreeSet<PathBuf>, GitError> {
        let (mut expected, mut places) = (HashMap::new(), BTreeSet::new());
        for side in sides {
            for Change { path, new, .. } in self.objects.difference(base, side)? {
                if expected.insert(path.clone(), new.clone()).is_some_and(|known| known != new) {
                    places.insert(path);
                }
            }
        }
        for Change { path, new, .. } in self.objects.difference(base, merge)? {
            if expected.remove(&path) != Some(new) {
                places.insert(path);
            }
        }
        places.extend(expected.into_keys());
        Ok(places)
    }

    fn go_on(&self) -> Result<(), GitError> {
        if self.disk.is_cancelled() { Err(GitError::Stopped("the scan was stopped")) } else { Ok(()) }
    }

    /// Whether `target` has all of these changes. `before` is the commit that they start from.
    fn has_all(&self, target: &str, changes: &[Change], before: &str) -> Result<bool, GitError> {
        let others = self.objects.difference(before, target)?;
        let others: HashMap<_, _> = others.iter().map(|change| (&change.path, &change.new)).collect();
        for change in changes {
            self.go_on()?;
            if !self.objects.has(others.get(&change.path).copied().unwrap_or(&change.old), change)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// What the work took back of its own, or may have (trap 11). Everything that each of its `steps` did has to be
    /// there in the `end`, which has the files that aren't what they were before.
    fn taken_back(&self, steps: &[Step], end: &HashMap<&PathBuf, &Version>) -> Result<Doubts, GitError> {
        let mut doubts = Doubts::default();
        for Step { change, .. } in steps {
            let Some(end) = end.get(&change.path) else {
                doubts.undone.insert(change.path.clone());
                continue;
            };
            self.go_on()?;
            // The second question starts Git, and a file can have thousands of steps.
            if !doubts.unclear.contains(&change.path) && !self.objects.has(end, change)? {
                doubts.unclear.insert(change.path.clone());
            }
        }
        Ok(doubts)
    }
}

/// How many old commits are worth comparing. Each takes several questions to Git.
const MOST_COMPARED: usize = 50;

/// Work without any commit of its own isn't finished (36). Someone may have just begun. The log says who made
/// one only for what happened in this repository, so a no says nothing.
fn shows_own_commits(log: Option<&Log>, work: &Work) -> bool {
    let is_own = |commit: &str| work.commits.iter().any(|own| own == commit);
    // If the start of the log is gone, it has been there for a while.
    log.is_some_and(|log| {
        (!log.is_complete() && !work.commits.is_empty()) || log.made().any(|(commit, _)| is_own(commit))
    })
}
