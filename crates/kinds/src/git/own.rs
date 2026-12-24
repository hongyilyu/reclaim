//! Finds the commits that are a branch's or a worktree's own work.

use std::collections::{HashMap, HashSet};

use super::{
    changes::{Change, Step},
    command::GitError,
    log::Log,
    objects::Objects,
    refs::DefaultBranch,
};

/// One line of work.
pub(super) struct Work {
    /// Its commits, also those that the default branch already got (60). With merges, because those can have
    /// changes of their own.
    pub(super) commits: Vec<String>,
    /// The last commit that comes before all of them.
    pub(super) start: String,
    /// The last commit that the default branch had before it got the work. It is after `start` if the
    /// default branch was merged into the work.
    pub(super) base: String,
    /// The merge that brought it into the default branch, if one did.
    pub(super) merge: Option<String>,
    /// How many of them, from the first one on, aren't in the default branch's history themselves. Only those
    /// can be lost.
    unmerged: usize,
}

impl Work {
    pub(super) fn unmerged(&self) -> &[String] {
        &self.commits[..self.unmerged]
    }

    pub(super) fn merged(&self) -> &[String] {
        &self.commits[self.unmerged..]
    }

    /// Whether clearing the work loses none of its commits.
    pub(super) fn is_in_history(&self) -> bool {
        self.unmerged == 0
    }
}

/// Some commits, from the first to the last, and those right before them.
#[derive(Default)]
struct Range {
    commits: Vec<String>,
    before: Vec<String>,
}

/// The work that led to a commit, or why the app can't tell which that is.
pub(super) enum Found {
    Work(Work),
    Unclear(String),
}

impl Objects<'_> {
    pub(super) fn find_work(&self, default: &DefaultBranch, tip: &str, log: Option<&Log>) -> Result<Found, GitError> {
        let name = &default.name;
        let unclear = |reason: String| Ok(Found::Unclear(reason));
        let made = self.made_here(tip, log)?;
        let bases = self.bases(&default.commit, tip)?;
        let is_in_history = bases == [tip];
        let (base, Range { mut commits, mut before }, merge) = match bases.as_slice() {
            [] => return unclear(format!("It shares no history with {name}")),
            [base] if !is_in_history => (base.clone(), self.range(&default.commit, tip)?, None),
            [_] => match self.where_merged(default, tip)? {
                Some((merge, parent)) => match self.bases(&parent, tip)?.as_slice() {
                    [base] => (base.clone(), self.range(&parent, tip)?, Some(merge)),
                    _ => {
                        let reason = "It was merged more than once, so the app can't tell what was new in it";
                        return unclear(reason.to_owned());
                    }
                },
                // The default branch went through this commit itself. That is so for work which was put on
                // top of it, and also for a branch that only began there or follows it (trap 24). Just the
                // log can tell them apart.
                None if made.iter().any(|(commit, _)| *commit == tip) => (tip.to_owned(), Range::default(), None),
                None => {
                    return unclear(format!(
                        "It is where {name} is or was, and Git's log doesn't show that its last commit was made on it"
                    ));
                }
            },
            _ => {
                let reason = "were merged into each other, so the app can't tell what is new in it";
                return unclear(format!("It and {name} {reason}"));
            }
        };

        let unmerged = if is_in_history { 0 } else { commits.len() };
        let mut known: HashSet<_> = commits.iter().cloned().collect();
        for (commit, onto) in made {
            let earlier = match onto {
                Some(onto) => self.range(onto, commit)?,
                // The question below takes longer for each commit that it gets.
                None if known.contains(commit) => continue,
                None => Range { commits: vec![commit.to_owned()], before: vec![format!("{commit}^")] },
            };
            before.extend(earlier.before);
            commits.extend(earlier.commits.into_iter().filter(|commit| known.insert(commit.clone())));
        }
        before.push(base.clone());
        before.sort_unstable();
        before.dedup();
        let arguments = ["merge-base", "--all", "--octopus"].into_iter().chain(before.iter().map(String::as_str));
        let start = self.ask(&arguments.collect::<Vec<_>>())?;
        let mut starts = start.lines();
        let (Some(start), None) = (starts.next(), starts.next()) else {
            return unclear(format!("Its history and that of {name} cross, so the app can't tell where it began"));
        };
        Ok(Found::Work(Work { commits, start: start.to_owned(), base, merge, unmerged }))
    }

    /// The commits that were made here and that `tip` still builds on. For a rebase it is the last one, with
    /// the commit that it was put on.
    fn made_here<'l>(&self, tip: &str, log: Option<&'l Log>) -> Result<Vec<(&'l str, Option<&'l str>)>, GitError> {
        let mut made: Vec<_> = log.into_iter().flat_map(Log::made).collect();
        if !made.is_empty() {
            let input = made.iter().map(|(commit, _)| format!("{commit}\n")).chain([format!("^{tip}\n")]).collect();
            let dropped = self.ask_about(&["rev-list", "--stdin"], input)?;
            let dropped: HashSet<_> = dropped.lines().collect();
            made.retain(|(commit, _)| !dropped.contains(commit));
        }
        Ok(made)
    }

    /// The merge that brought a commit into the default branch, with the commit that came before it there.
    fn where_merged(&self, default: &DefaultBranch, tip: &str) -> Result<Option<(String, String)>, GitError> {
        // Follow the default branch back to where it got the commit.
        let range = format!("{tip}..{}", default.commit);
        let after = self.ask(&["rev-list", "--topo-order", "--parents", "--ancestry-path", &range])?;
        let first_parents: HashMap<&str, &str> = after
            .lines()
            .filter_map(|line| {
                let mut ids = line.split(' ');
                Some((ids.next()?, ids.next()?))
            })
            .collect();
        let mut at = default.commit.as_str();
        while let Some(parent) = first_parents.get(at) {
            if *parent != tip && !first_parents.contains_key(parent) {
                return Ok(Some((at.to_owned(), (*parent).to_owned())));
            }
            at = parent;
        }
        Ok(None)
    }

    pub(super) fn bases(&self, one: &str, other: &str) -> Result<Vec<String>, GitError> {
        // Git fails without a message if there is none.
        match self.ask(&["merge-base", "--all", one, other]) {
            Ok(bases) => Ok(bases.lines().map(str::to_owned).collect()),
            Err(GitError::Failed(message)) if message.is_empty() => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    /// The commits that lead to `tip` and not to `since`.
    fn range(&self, since: &str, tip: &str) -> Result<Range, GitError> {
        let range = format!("{since}..{tip}");
        let output = self.ask(&["rev-list", "--topo-order", "--reverse", "--boundary", &range])?;
        let mut range = Range::default();
        for line in output.lines() {
            match line.strip_prefix('-') {
                Some(before) => range.before.push(before.to_owned()),
                None => range.commits.push(line.to_owned()),
            }
        }
        Ok(range)
    }

    /// What the work changed in the end, compared with one or two commits that came before it. The last one is
    /// `work.start`. `steps` are what each of its commits did.
    ///
    /// If the default branch was merged into the work, that can have had a part of it already. So then the
    /// files of the work are compared with what they were before that too.
    pub(super) fn result<'w>(
        &self,
        work: &'w Work,
        steps: &[Step],
        tip: &str,
    ) -> Result<Vec<(&'w str, Vec<Change>)>, GitError> {
        if work.start == work.base {
            return Ok(vec![(&work.start, self.difference(&work.start, tip)?)]);
        }
        let own: HashSet<_> = steps.iter().map(|step| &step.change.path).collect();
        let mut since_start = self.difference(&work.start, tip)?;
        since_start.retain(|change| own.contains(&change.path));
        Ok(vec![(&work.base, self.difference(&work.base, tip)?), (&work.start, since_start)])
    }
}
