//! A cleanup that only changes the made-up disk in memory. It stands in for the app, and can't touch a file.

use gpui_kit::SharedString;
use reclaim_screen::data::{
    Action, Answers, Confirmed, Contents, Finding, Freed, Loss, Offer, Part, Plan, Progress, Recovery, Request, Run,
    RunResult, Selection, Step, Target, Unit, UnitId,
};

use crate::disks::{Facts, Sample, Trouble, branch, your_call};

const KEEP: &str = "remove, keep branches";
const REMOVE: &str = "remove";
const BUILD: &str = "clear build output";
const BRANCHES: &str = "delete branches";
const CLEAR: &str = "clear";
const EVERYTHING: &str = "everything";
const FOLDER: &str = "remove folder";

impl Answers for Sample {
    fn frees(&self, selection: &Selection) -> Freed {
        match self.unit(&selection.unit) {
            Some(unit) if selection.is_whole_folder() => exactly(unit.size()),
            _ => all(&self.parts(selection)),
        }
    }

    fn actions(&self, selection: &Selection) -> Vec<Action> {
        let action = |key: &'static str, name: String, frees: Freed, blocked: Option<String>| {
            // What is known to be in the way is said before anybody asks for a plan.
            let offer = blocked.map_or(Offer::Frees(frees), |reason| Offer::Blocked(reason.into()));
            Action { key: key.into(), name: name.into(), offer }
        };
        if selection.unit.section == "applications" {
            // Nothing can be done with them yet.
            return Vec::new();
        }
        if selection.is_whole_folder() {
            let facts = self.facts(&selection.unit, "");
            let blocked = facts.blocked.clone().or_else(|| self.is_in_the_way(&facts));
            return vec![action(FOLDER, "Remove the folder".to_owned(), self.frees(selection), blocked)];
        }

        let parts = self.parts(selection);
        let of = |kind: &str| -> Vec<_> { parts.iter().filter(|(part, _)| part.what.one == kind).cloned().collect() };
        let blocked = |parts: &[(Part, Facts)]| parts.iter().find_map(|(_, facts)| facts.blocked.clone());
        let (trees, branches, builds, caches) = (of("worktree"), of("branch"), of("build folder"), of("cache"));
        let mut actions = Vec::new();
        if [&trees, &branches, &builds, &caches].iter().filter(|kind| !kind.is_empty()).count() > 1 {
            actions.push(action(EVERYTHING, "Remove everything selected".to_owned(), all(&parts), blocked(&parts)));
        }
        if !trees.is_empty() {
            let named = count(trees.len(), "worktree", "worktrees");
            let theirs = if trees.len() == 1 { "its branch" } else { "their branches" };
            let mut add = |key, name, frees| actions.push(action(key, name, frees, blocked(&trees)));
            if trees.iter().any(|(_, facts)| facts.branch.is_some()) {
                add(KEEP, format!("Remove {named}, keep {theirs}"), all(&trees));
                add(REMOVE, format!("Remove {named} and {theirs}"), all(&trees));
            } else {
                add(REMOVE, format!("Remove {named}"), all(&trees));
            }
            let build = trees.iter().map(|(_, facts)| facts.build).sum();
            if build > 0 {
                add(BUILD, format!("Clear build output in {named}"), exactly(build));
            }
        }
        if !branches.is_empty() {
            let name = format!("Delete {}", count(branches.len(), "branch", "branches"));
            actions.push(action(BRANCHES, name, Freed::default(), None));
        }
        for (parts, name) in [(builds, "Clear build output"), (caches, "Clear what is selected")] {
            if !parts.is_empty() {
                actions.push(action(CLEAR, name.to_owned(), all(&parts), None));
            }
        }
        actions
    }
}

fn exactly(bytes: u64) -> Freed {
    Freed { at_least: bytes, at_most: bytes }
}

fn add(a: Freed, b: Freed) -> Freed {
    Freed { at_least: a.at_least + b.at_least, at_most: a.at_most + b.at_most }
}

/// What clearing a part frees. Something else can still use some of it.
fn own((part, facts): &(Part, Facts)) -> Freed {
    facts.frees.unwrap_or(exactly(part.size.unwrap_or(0)))
}

fn all(parts: &[(Part, Facts)]) -> Freed {
    parts.iter().map(own).fold(Freed::default(), add)
}

fn count(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// What a step does to a part.
struct Change {
    /// The key of the part. It is empty for a large folder, which goes as a whole.
    part: SharedString,
    step: Step,
    /// What is there afterwards, such as the branch of a worktree.
    leaves: Option<(Part, Facts)>,
    trouble: Option<Trouble>,
}

/// A removal as it was confirmed.
pub struct Job {
    unit: UnitId,
    changes: Vec<Change>,
    recovery: Option<Recovery>,
    freed: Freed,
}

impl Job {
    pub fn new(sample: &Sample, confirmed: &Confirmed) -> Self {
        let Confirmed { request, plan, write_recovery } = confirmed;
        Self {
            unit: request.selection.unit.clone(),
            changes: sample.changes(request).0,
            recovery: plan.recovery.clone().filter(|_| *write_recovery),
            freed: Freed::default(),
        }
    }

    /// Starts what comes next. Returns whether there is anything.
    pub fn begin(&self, run: &mut Run) -> bool {
        let next = run.recovery.iter_mut().chain(&mut run.steps).find(|progress| **progress == Progress::Waiting);
        next.map(|progress| *progress = Progress::Now).is_some()
    }

    /// Does what was started. After something that doesn't work, nothing else is started.
    pub fn carry_out(&mut self, sample: &mut Sample, run: &mut Run) {
        let is_now = |progress: &Progress| *progress == Progress::Now;
        let outcome = if run.recovery.as_ref().is_some_and(is_now) {
            let outcome = self.write_recovery(sample);
            run.recovery = Some(outcome.clone());
            outcome
        } else {
            let Some(at) = run.steps.iter().position(is_now) else { return };
            run.steps[at] = self.step(at, sample);
            run.steps[at].clone()
        };
        if matches!(outcome, Progress::Failed(_)) {
            let waiting = run.steps.iter_mut().filter(|progress| **progress == Progress::Waiting);
            waiting.for_each(|progress| *progress = Progress::NotReached);
        }
    }

    fn write_recovery(&self, sample: &mut Sample) -> Progress {
        let size = self.recovery.as_ref().map_or(0, |file| file.size);
        if size > sample.disk.free {
            return Progress::Failed("There is no space left for it.".into());
        }
        sample.disk.free -= size;
        let units = sample.disk.sections.iter_mut().flat_map(|section| &mut section.units);
        for unit in units {
            if let Contents::SmallFiles { size: small } = &mut unit.contents {
                *small += size;
            }
        }
        Progress::Done
    }

    fn step(&mut self, at: usize, sample: &mut Sample) -> Progress {
        let Change { part, step, leaves, trouble } = &self.changes[at];
        match trouble {
            Some(Trouble::Skip(reason)) => return Progress::Skipped(reason.clone().into()),
            Some(Trouble::Fail(reason)) => return Progress::Failed(reason.clone().into()),
            None => {}
        }
        let freed = step.frees.unwrap_or_default();
        self.freed = add(self.freed, freed);
        sample.disk.free += freed.at_most;
        sample.replace(&self.unit, part, leaves.clone());
        Progress::Done
    }

    /// Says what was achieved.
    pub fn finish(&self, sample: &Sample, run: &mut Run) {
        let written = self.recovery.as_ref().filter(|_| run.recovery == Some(Progress::Done));
        let restore = written.map(|file| format!("reclaim restore {}", file.path.display()).into());
        run.result = Some(RunResult { freed: self.freed, free: sample.disk.free, restore });
    }
}

impl Sample {
    fn unit(&self, id: &UnitId) -> Option<&Unit> {
        let section = self.disk.sections.iter().find(|section| section.key == id.section)?;
        section.units.iter().find(|unit| unit.key == id.unit)
    }

    fn facts(&self, unit: &UnitId, part: &str) -> Facts {
        self.facts.get(&(unit.clone(), part.to_owned().into())).cloned().unwrap_or_default()
    }

    /// The worktree inside a folder, as long as it is there.
    fn is_in_the_way(&self, facts: &Facts) -> Option<String> {
        let (id, key) = facts.holds.as_ref()?;
        let unit = self.unit(id)?;
        let part = unit.parts().iter().find(|part| part.key == *key)?;
        Some(format!("The worktree {} of {} is inside. Remove that first.", part.name, unit.name))
    }

    /// The selected parts with what is known about them.
    fn parts(&self, selection: &Selection) -> Vec<(Part, Facts)> {
        let parts = self.unit(&selection.unit).map_or(&[][..], Unit::parts).iter();
        let selected = parts.filter(|part| selection.parts.contains(&part.key));
        selected.map(|part| (part.clone(), self.facts(&selection.unit, &part.key))).collect()
    }

    /// The exact changes, and what they lose.
    fn changes(&self, request: &Request) -> (Vec<Change>, Vec<Loss>) {
        let (mut changes, mut last, mut losses) = (Vec::new(), Vec::new(), Vec::new());
        let action = request.action.key.as_ref();
        let step = |what: &'static str, target, frees| Step { what: what.into(), target, frees };
        let lose = |what: String, names: &[String], recoverable| {
            let names: Vec<_> = names.iter().map(|name| name.clone().into()).collect();
            (!names.is_empty()).then(|| Loss { what: what.into(), names, recoverable })
        };
        let work = |of: &str, facts: &Facts, commits: &[String], recoverable: bool| {
            let files = |names: &[String], one: &str| count(names.len(), one, &format!("{one}s"));
            let lost = [
                lose(format!("{} in {of}", files(commits, "commit")), commits, recoverable),
                lose(
                    format!("Uncommitted changes in {} in {of}", files(&facts.changed, "file")),
                    &facts.changed,
                    recoverable,
                ),
                lose(format!("The .env of {of}"), facts.env.as_slice(), recoverable),
                lose(
                    format!("{} in {of} that the recovery file leaves out", files(&facts.ignored, "ignored file")),
                    &facts.ignored,
                    false,
                ),
            ];
            lost.into_iter().flatten()
        };
        let note = |what: &'static str| Loss { what: what.into(), names: Vec::new(), recoverable: false };

        if action == FOLDER {
            let facts = self.facts(&request.selection.unit, "");
            let place = self.unit(&request.selection.unit).and_then(|unit| unit.place.clone()).unwrap_or_default();
            let frees = Some(self.frees(&request.selection));
            let step = step("Remove the folder", Target::Path(place), frees);
            losses.extend(work("a repository inside it", &facts, &facts.commits, false));
            changes.push(Change { part: SharedString::default(), step, leaves: None, trouble: facts.trouble });
            return (changes, losses);
        }
        let (mut has_build, mut has_cache) = (false, false);
        for (part, facts) in self.parts(&request.selection) {
            let frees = Some(own(&(part.clone(), facts.clone())));
            let folder = part.paths.first().cloned().unwrap_or_default();
            let trouble = facts.trouble.clone();
            let key = part.key.clone();
            match (part.what.one.as_ref(), action) {
                ("worktree", BUILD) => {
                    has_build = true;
                    let step =
                        step("Clear build output", Target::Path(folder.join("target")), Some(exactly(facts.build)));
                    let left = Part { size: part.size.map(|size| size - facts.build), ..part };
                    let leaves = Some((left, Facts { build: 0, ..facts }));
                    changes.push(Change { part: key, step, leaves, trouble });
                }
                ("worktree", KEEP | REMOVE | EVERYTHING) => {
                    has_build |= facts.build > 0;
                    // A commit is safe as long as its branch stays.
                    let keeps = action == KEEP && facts.branch.is_some();
                    losses.extend(work(&part.name, &facts, if keeps { &[] } else { &facts.commits }, true));
                    let leaves = facts.branch.as_ref().map(|name| {
                        let finding = match facts.commits.len() {
                            0 => Some(Finding::Suggested(vec!["Already merged".into()])),
                            commits => your_call(&format!("{} not merged", count(commits, "commit", "commits"))),
                        };
                        branch(name, finding, facts.commits.clone())
                    });
                    if let Some((left, _)) = leaves.as_ref().filter(|_| !keeps) {
                        let step = step("Delete the branch", Target::Named(left.name.clone()), None);
                        // A branch can't go while its worktree is there.
                        let trouble = trouble.clone().filter(|trouble| matches!(trouble, Trouble::Skip(_)));
                        last.push(Change { part: left.key.clone(), step, leaves: None, trouble });
                    }
                    let step = step("Remove the folder", Target::Path(folder), frees);
                    changes.push(Change { part: key, step, leaves, trouble });
                }
                ("branch", BRANCHES | EVERYTHING) => {
                    losses.extend(work(&part.name, &facts, &facts.commits, true));
                    let step = step("Delete the branch", Target::Named(part.name.clone()), None);
                    changes.push(Change { part: key, step, leaves: None, trouble });
                }
                (kind @ ("build folder" | "cache"), CLEAR | EVERYTHING) => {
                    (has_build, has_cache) = (has_build || kind == "build folder", has_cache || kind == "cache");
                    // What other units still use of a cache stays.
                    let left = part.size.unwrap_or(0) - frees.map_or(0, |frees| frees.at_most);
                    let leaves = (left > 0).then(|| {
                        let note = Some("Projects still use all of it".into());
                        let facts = Facts { frees: Some(Freed::default()), ..facts };
                        (Part { size: Some(left), note, ..part }, facts)
                    });
                    changes.push(Change {
                        part: key,
                        step: step("Clear the folder", Target::Path(folder), frees),
                        leaves,
                        trouble,
                    });
                }
                _ => {}
            }
        }
        changes.append(&mut last);
        losses.extend(has_build.then(|| note("Build output isn't saved. It comes back when you build again.")));
        losses.extend(
            has_cache.then(|| note("The next install downloads these packages again, so this space fills up again.")),
        );
        (changes, losses)
    }

    /// The exact steps, or why they can't be worked out.
    pub fn plan(&self, request: &Request) -> Result<Plan, SharedString> {
        let parts = self.parts(&request.selection);
        if let Some(reason) = parts.iter().find_map(|(_, facts)| facts.has_no_plan.clone()) {
            return Err(format!("The steps couldn't be worked out. {reason}").into());
        }
        let frees = match &request.action.offer {
            Offer::Frees(frees) => *frees,
            Offer::Blocked(reason) => return Err(reason.clone()),
        };
        let (changes, losses) = self.changes(request);
        let is_git = |part: &Part| ["worktree", "branch"].contains(&part.what.one.as_ref());
        let has_file = matches!(request.action.key.as_ref(), KEEP | REMOVE | BRANCHES | EVERYTHING);
        let has_file = has_file && parts.iter().any(|(part, _)| is_git(part));
        let recovery = has_file.then(|| Recovery {
            path: self.disk.home.join(".reclaim/recovery/2026-12-24.tar.zst"),
            size: 6_000_000 + 3_400_000 * changes.len() as u64,
            holds: "Keeps the commits, uncommitted changes and .env files.".into(),
        });
        Ok(Plan { frees, recovery, steps: changes.into_iter().map(|change| change.step).collect(), losses })
    }

    /// Puts something else in the place of a part. Without a part, the unit goes.
    fn replace(&mut self, id: &UnitId, key: &SharedString, new: Option<(Part, Facts)>) {
        let Some(section) = self.disk.sections.iter_mut().find(|section| section.key == id.section) else { return };
        section.units.retain_mut(|unit| {
            if unit.key != id.unit {
                return true;
            }
            let Contents::Parts(parts) = &mut unit.contents else { return false };
            let Some(at) = parts.iter().position(|part| part.key == *key) else { return true };
            match new.clone() {
                Some((part, facts)) => {
                    self.facts.insert((id.clone(), part.key.clone()), facts);
                    parts[at] = part;
                }
                None => {
                    parts.remove(at);
                }
            }
            !parts.is_empty()
        });
    }
}
