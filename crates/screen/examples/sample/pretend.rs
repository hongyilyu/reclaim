//! A cleanup that only changes the made-up disk in memory. It stands in for the app, and can't touch a file.

use gpui_kit::SharedString;
use reclaim_screen::data::{
    Action, Answers, Confirmed, Contents, Finding, Freed, Loss, Noun, Offer, Part, Plan, Progress, Recovery, Request,
    Run, RunResult, Selection, Step, Target, UnitId,
};

use crate::disks::{Facts, Sample, Together, Trouble};

const KEEP: &str = "remove, keep branches";
const REMOVE: &str = "remove";
const BUILD: &str = "clear build output";
const BRANCHES: &str = "delete branches";
const CLEAR: &str = "clear";
const EVERYTHING: &str = "everything";
const FOLDER: &str = "remove folder";

/// What the actions are for.
const TREE: [&str; 1] = ["worktree"];
const ALL: [&str; 4] = ["worktree", "branch", "build folder", "cache"];

impl Answers for Sample {
    fn frees(&self, selection: &Selection) -> Freed {
        let parts = self.parts(selection);
        let mut freed = Freed::default();
        for (part, facts) in &parts {
            let size = part.map_or_else(|| self.size(&selection.unit), |part| part.size.unwrap_or(0));
            let own = facts.frees.unwrap_or(Freed { at_least: size, at_most: size });
            freed = add(freed, own);
        }
        for Together { unit, parts, bytes, is_certain } in &self.together {
            if *unit == selection.unit && parts.iter().all(|part| selection.parts.contains(part)) {
                freed = add(freed, Freed { at_least: if *is_certain { *bytes } else { 0 }, at_most: *bytes });
            }
        }
        freed
    }

    fn actions(&self, selection: &Selection) -> Vec<Action> {
        // Nothing can be done with applications yet.
        if selection.unit.section == "applications" {
            return Vec::new();
        }
        let parts = self.parts(selection);
        let action = |key: &'static str, name: String, kinds: &[&str], frees: Freed| {
            // What is known to be in the way is said before anybody asks for a plan.
            let is_for = |part: Option<&Part>| part.is_none_or(|part| kinds.contains(&part.what.one.as_ref()));
            let blocked = parts.iter().filter(|(part, _)| is_for(*part)).find_map(|(_, facts)| facts.blocked.clone());
            let offer = blocked.map_or(Offer::Frees(frees), |reason| Offer::Blocked(reason.into()));
            Action { key: key.into(), name: name.into(), offer }
        };
        if selection.parts.is_empty() {
            let is_folder = self.unit(&selection.unit).is_some_and(|unit| matches!(unit, Contents::Folder { .. }));
            let remove = action(FOLDER, "Remove the folder".to_owned(), &[], self.frees(selection));
            return if is_folder { vec![remove] } else { Vec::new() };
        }

        let of = |kind: &str| -> Vec<_> {
            parts.iter().filter(|(part, _)| part.is_some_and(|part| part.what.one == kind)).collect()
        };
        let frees = |kinds: &[&str]| {
            let is_one = |part: &Part| kinds.contains(&part.what.one.as_ref());
            let parts = parts.iter().filter_map(|(part, _)| *part).filter(|part| is_one(part));
            self.frees(&Selection { unit: selection.unit.clone(), parts: parts.map(|part| part.key.clone()).collect() })
        };
        let (trees, branches) = (of("worktree"), of("branch"));
        let mut actions = Vec::new();
        if [&trees, &branches, &of("build folder"), &of("cache")].iter().filter(|kind| !kind.is_empty()).count() > 1 {
            let all = self.frees(selection);
            actions.push(action(EVERYTHING, "Remove everything selected".to_owned(), &ALL, all));
        }
        if !trees.is_empty() {
            let (trees_named, theirs) = match trees.len() {
                1 => ("1 worktree".to_owned(), "its branch"),
                count => (format!("{count} worktrees"), "their branches"),
            };
            let all = frees(&TREE);
            if trees.iter().any(|(_, facts)| facts.branch.is_some()) {
                actions.push(action(KEEP, format!("Remove {trees_named}, keep {theirs}"), &TREE, all));
                actions.push(action(REMOVE, format!("Remove {trees_named} and {theirs}"), &TREE, all));
            } else {
                actions.push(action(REMOVE, format!("Remove {trees_named}"), &TREE, all));
            }
            let build = trees.iter().map(|(_, facts)| facts.build).sum();
            if build > 0 {
                let build = Freed { at_least: build, at_most: build };
                actions.push(action(BUILD, format!("Clear build output in {trees_named}"), &TREE, build));
            }
        }
        if !branches.is_empty() {
            let name = if branches.len() == 1 { "1 branch".to_owned() } else { format!("{} branches", branches.len()) };
            actions.push(action(BRANCHES, format!("Delete {name}"), &["branch"], Freed::default()));
        }
        for (kind, name) in [("build folder", "Clear build output"), ("cache", "Clear this cache")] {
            let name = if of(kind).len() > 1 && kind == "cache" { "Clear these caches" } else { name };
            if !of(kind).is_empty() {
                actions.push(action(CLEAR, name.to_owned(), &[kind], frees(&[kind])));
            }
        }
        actions
    }
}

fn branch_key(name: &str) -> SharedString {
    format!("branch {name}").into()
}

fn add(a: Freed, b: Freed) -> Freed {
    Freed { at_least: a.at_least + b.at_least, at_most: a.at_most + b.at_most }
}

/// What a step does to a part.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Change {
    /// The part goes.
    Gone,
    /// The folder of a worktree goes. Its branch stays, at least until its own step.
    BranchStays,
    /// The branch that a worktree left behind goes too.
    BranchToo,
    /// The part stays and loses its build output.
    Smaller,
}

/// A removal as it was confirmed. Newer data that comes in the meantime changes nothing about it.
pub struct Job {
    confirmed: Confirmed,
    /// For each step the part it is about, what it does to it, and what goes wrong.
    changes: Vec<(SharedString, Change, Option<Trouble>)>,
    freed: Freed,
}

impl Job {
    pub fn new(sample: &Sample, confirmed: &Confirmed) -> Self {
        let unit = &confirmed.request.selection.unit;
        let changes = sample.changes(&confirmed.request).into_iter().map(|(part, change, _)| {
            let facts = sample.facts.get(&(unit.clone(), part.clone()));
            let trouble = facts.and_then(|facts| facts.trouble.clone());
            (part, change, trouble)
        });
        Self { confirmed: confirmed.clone(), changes: changes.collect(), freed: Freed::default() }
    }

    /// Carries out a step of the plan on the disk as it is now, and says what became of it.
    pub fn carry_out(&mut self, sample: &mut Sample, step: usize) -> Progress {
        let (part, change, trouble) = &self.changes[step];
        match trouble {
            Some(Trouble::Skip(reason)) => return Progress::Skipped(reason.clone().into()),
            Some(Trouble::Fail(reason)) => return Progress::Failed(reason.clone().into()),
            None => {}
        }
        let Some(freed) = sample.change(&self.confirmed.request.selection.unit, part, *change) else {
            return Progress::Skipped("It isn't there anymore.".into());
        };
        self.freed = add(self.freed, freed);
        sample.disk.free = (sample.disk.free + freed.at_most).min(sample.disk.size);
        Progress::Done
    }

    /// What the steps so far achieved.
    pub fn result(&self, sample: &Sample, run: &Run) -> RunResult {
        let recovery = self.confirmed.plan.recovery.as_ref().filter(|_| run.recovery == Some(Progress::Done));
        RunResult { freed: self.freed, free: sample.disk.free, recovery: recovery.map(|file| file.path.clone()) }
    }
}

impl Sample {
    fn unit(&self, id: &UnitId) -> Option<&Contents> {
        let section = self.disk.sections.iter().find(|section| section.key == id.section)?;
        section.units.iter().find(|unit| unit.key == id.unit).map(|unit| &unit.contents)
    }

    fn place(&self, id: &UnitId) -> Target {
        let units =
            self.disk.sections.iter().filter(|section| section.key == id.section).flat_map(|section| &section.units);
        let place = units.into_iter().find(|unit| unit.key == id.unit).and_then(|unit| unit.place.clone());
        Target::Path(place.unwrap_or_default())
    }

    fn size(&self, id: &UnitId) -> u64 {
        match self.unit(id) {
            Some(Contents::Folder { size, .. }) => *size,
            _ => 0,
        }
    }

    /// Why a unit or a part can't be removed.
    fn blocker(&self, facts: &Facts) -> Option<String> {
        let (unit, part) = facts.holds.as_ref()?;
        let units = self.disk.sections.iter().filter(|section| section.key == unit.section);
        let unit = units.flat_map(|section| &section.units).find(|other| other.key == unit.unit)?;
        let part = unit.parts().iter().find(|other| other.key == *part)?;
        Some(format!("The worktree {} of {} is inside. Remove that first.", part.name, unit.name))
    }

    /// The selected parts with what is known about them. For a unit without parts that is the unit itself.
    fn parts(&self, selection: &Selection) -> Vec<(Option<&Part>, Facts)> {
        let facts = |key: &SharedString| {
            let mut facts = self.facts.get(&(selection.unit.clone(), key.clone())).cloned().unwrap_or_default();
            facts.blocked = facts.blocked.take().or_else(|| self.blocker(&facts));
            facts
        };
        if selection.parts.is_empty() {
            return vec![(None, facts(&SharedString::default()))];
        }
        let Some(Contents::Parts(parts)) = self.unit(&selection.unit) else { return Vec::new() };
        let selected = parts.iter().filter(|part| selection.parts.contains(&part.key));
        selected.map(|part| (Some(part), facts(&part.key))).collect()
    }

    /// The exact changes, with the key of the part that each one is about.
    fn changes(&self, request: &Request) -> Vec<(SharedString, Change, Step)> {
        let mut changes = Vec::new();
        let mut later = Vec::new();
        for (part, facts) in self.parts(&request.selection) {
            let Some(part) = part else {
                let target = self.place(&request.selection.unit);
                let frees = Some(self.frees(&request.selection));
                changes.push((
                    SharedString::default(),
                    Change::Gone,
                    Step { what: "Remove the folder".into(), target, frees },
                ));
                continue;
            };
            let kind = part.what.one.as_ref();
            let action = request.action.key.as_ref();
            let applies = match action {
                KEEP | REMOVE | BUILD => kind == "worktree",
                BRANCHES => kind == "branch",
                CLEAR => kind != "worktree" && kind != "branch",
                _ => true,
            };
            if !applies {
                continue;
            }
            let key = part.key.clone();
            let alone = Selection { unit: request.selection.unit.clone(), parts: vec![key.clone()] };
            let mut step = |change, what: &'static str, target: Target, frees| {
                changes.push((key.clone(), change, Step { what: what.into(), target, frees }));
            };
            let path = |inside: Option<&str>| {
                let folder = part.paths.first().cloned().unwrap_or_default();
                Target::Path(inside.map_or_else(|| folder.clone(), |inside| folder.join(inside)))
            };
            let size = facts.build;
            match (kind, action) {
                ("worktree", BUILD) if size > 0 => {
                    let frees = Some(Freed { at_least: size, at_most: size });
                    step(Change::Smaller, "Clear build output", path(Some("target")), frees);
                }
                ("worktree", BUILD) => {}
                ("worktree", _) => {
                    let change = if facts.branch.is_some() { Change::BranchStays } else { Change::Gone };
                    step(change, "Remove the folder", path(None), Some(self.frees(&alone)));
                    if let Some(branch) = facts.branch.filter(|_| action != KEEP) {
                        let target = Target::Named(branch.into());
                        let step = Step { what: "Delete the branch".into(), target, frees: None };
                        later.push((key.clone(), Change::BranchToo, step));
                    }
                }
                ("branch", _) => step(Change::Gone, "Delete the branch", Target::Named(part.name.clone()), None),
                _ => step(Change::Gone, "Clear the folder", path(None), Some(self.frees(&alone))),
            }
        }
        changes.extend(later);
        changes
    }

    /// The exact steps, or why they can't be worked out.
    pub fn plan(&self, request: &Request) -> Result<Plan, SharedString> {
        let parts = self.parts(&request.selection);
        if let Some(reason) = parts.iter().find_map(|(_, facts)| facts.has_no_plan.clone()) {
            return Err(format!("The steps couldn't be worked out. {reason}").into());
        }
        let changes = self.changes(request);
        // What happens to a part, and whether its branch goes with it.
        let change = |part: Option<&Part>| {
            let key = part.map_or_else(SharedString::default, |part| part.key.clone());
            let changes = || changes.iter().filter(|(changed, ..)| *changed == key).map(|(_, change, _)| *change);
            changes().next().map(|first| (first, changes().any(|change| change == Change::BranchToo)))
        };
        let is_folder = request.action.key == FOLDER;
        let mut losses = Vec::new();
        let mut lose = |what: String, names: Vec<String>, recoverable: bool| {
            if !names.is_empty() {
                let names = names.into_iter().map(SharedString::from).collect();
                losses.push(Loss { what: what.into(), names, recoverable });
            }
        };
        for (part, facts) in &parts {
            let Some((change, takes_branch)) = change(*part).filter(|(change, _)| *change != Change::Smaller) else {
                continue;
            };
            let name = part.map_or("a repository inside it", |part| part.name.as_ref());
            let count = |count: usize, one: &str| format!("{count} {one}{}", if count == 1 { "" } else { "s" });
            // A commit is safe as long as its branch stays.
            if change == Change::Gone || takes_branch {
                let what = format!("{} in {name}", count(facts.commits.len(), "commit"));
                lose(what, facts.commits.clone(), !is_folder);
            }
            let changed = facts.changed.clone();
            lose(format!("Uncommitted changes in {} in {name}", count(changed.len(), "file")), changed, !is_folder);
            lose(format!("The .env of {name}"), facts.env.clone().into_iter().collect(), !is_folder);
            let what =
                format!("{} in {name} that the recovery file leaves out", count(facts.ignored.len(), "ignored file"));
            lose(what, facts.ignored.clone(), false);
        }
        let mut note =
            |what: &'static str| losses.push(Loss { what: what.into(), names: Vec::new(), recoverable: false });
        if is_folder {
            note("The folder and everything in it. There is no recovery file for a large folder.");
        }
        let has = |test: &dyn Fn(&Part, &Facts) -> bool| {
            parts.iter().any(|(part, facts)| part.is_some_and(|part| change(Some(part)).is_some() && test(part, facts)))
        };
        if has(&|part, facts| facts.build > 0 || part.what.one == "build folder") {
            note("Build output isn't saved. It comes back when you build again.");
        }
        if has(&|part, _| part.what.one == "cache") {
            note("The next install downloads these packages again, so this space fills up again.");
        }

        let frees = match &request.action.offer {
            Offer::Frees(frees) => *frees,
            Offer::Blocked(reason) => return Err(reason.clone()),
        };
        let is_git = matches!(request.action.key.as_ref(), KEEP | REMOVE | BRANCHES)
            || (request.action.key == EVERYTHING
                && has(&|part, _| ["worktree", "branch"].contains(&part.what.one.as_ref())));
        Ok(Plan {
            frees,
            recovery: is_git.then(|| Recovery {
                path: self.disk.home.join(".reclaim/recovery/2026-12-24.tar.zst"),
                size: 6_000_000 + 3_400_000 * changes.len() as u64,
                holds: "Keeps the commits, uncommitted changes and .env files.".into(),
            }),
            steps: changes.into_iter().map(|(_, _, step)| step).collect(),
            losses,
        })
    }

    /// Changes a part. Returns what that frees, or `None` if the part isn't there.
    fn change(&mut self, id: &UnitId, key: &SharedString, change: Change) -> Option<Freed> {
        let sections = &mut self.disk.sections;
        let section = sections.iter_mut().find(|section| section.key == id.section)?;
        let at = section.units.iter().position(|unit| unit.key == id.unit)?;
        if key.is_empty() {
            let size = section.units.remove(at).size();
            return Some(Freed { at_least: size, at_most: size });
        }
        let Contents::Parts(parts) = &mut section.units[at].contents else { return None };
        // By now, the branch of a worktree is a part of its own.
        let branch = self.facts.get(&(id.clone(), key.clone())).and_then(|facts| facts.branch.clone());
        let (key, change) = match (change, branch) {
            (Change::BranchToo, Some(branch)) => (&branch_key(&branch), Change::Gone),
            _ => (key, change),
        };
        let part = parts.iter().position(|part| part.key == *key)?;
        let size = parts[part].size.unwrap_or(0);
        let facts = self.facts.entry((id.clone(), key.clone())).or_default();
        let all = Freed { at_least: size, at_most: size };
        let freed = match change {
            Change::Gone => {
                // What other units still use of a cache stays.
                let freed = facts.frees.replace(Freed::default()).unwrap_or(all);
                let left = size.saturating_sub(freed.at_most);
                if left > 0 {
                    parts[part].size = Some(left);
                    parts[part].note = Some("Projects still use all of it".into());
                } else {
                    parts.remove(part);
                }
                // What it shared with another part is now only used there.
                let shared = self.together.iter().position(|both| both.unit == *id && both.parts.contains(key));
                if let Some(Together { parts: both, bytes, is_certain, .. }) = shared.map(|at| self.together.remove(at))
                {
                    let other = both.into_iter().find(|part| part != key).unwrap_or_default();
                    let more = Freed { at_least: if is_certain { bytes } else { 0 }, at_most: bytes };
                    let facts = self.facts.entry((id.clone(), other)).or_default();
                    facts.frees = facts.frees.map(|frees| add(frees, more));
                }
                freed
            }
            Change::Smaller => {
                let build = std::mem::take(&mut facts.build);
                parts[part].size = Some(size.saturating_sub(build));
                Freed { at_least: build, at_most: build }
            }
            Change::BranchStays | Change::BranchToo => {
                let name = facts.branch.clone().unwrap_or_default();
                // What was said about its folder doesn't count for the branch.
                let kept = Facts { branch: facts.branch.clone(), commits: facts.commits.clone(), ..Facts::default() };
                let finding = match kept.commits.len() {
                    0 => Finding::Suggested(vec!["Already merged".into()]),
                    1 => Finding::YourCall(vec!["1 commit not merged".into()]),
                    count => Finding::YourCall(vec![format!("{count} commits not merged").into()]),
                };
                parts[part] = Part {
                    key: branch_key(&name),
                    name: name.into(),
                    what: Noun { one: "branch".into(), many: "branches".into() },
                    heading: "Branches without a worktree".into(),
                    size: None,
                    finding: Some(finding),
                    note: None,
                    paths: Vec::new(),
                };
                self.facts.insert((id.clone(), parts[part].key.clone()), kept);
                all
            }
        };
        if parts.is_empty() {
            section.units.remove(at);
        }
        Some(freed)
    }

    /// The same disk a while later: some things grew, one project is gone, and one is new.
    pub fn later(&self) -> Self {
        let mut later = self.clone();
        let used = |sample: &Self| -> u64 {
            sample.disk.sections.iter().flat_map(|section| &section.units).map(|unit| unit.size()).sum()
        };
        for section in &mut later.disk.sections {
            if section.key == "projects" && section.units.len() > 2 {
                let mut new = section.units.remove(1);
                let old = UnitId { section: section.key.clone(), unit: new.key.clone() };
                new.key = format!("{} again", new.key).into();
                new.name = format!("new-{}", new.name).into();
                let id = UnitId { section: section.key.clone(), unit: new.key.clone() };
                if let Contents::Parts(parts) = &mut new.contents {
                    for part in parts {
                        part.size = part.size.map(|size| size / 3);
                        if let Some(mut facts) = later.facts.remove(&(old.clone(), part.key.clone())) {
                            facts.build /= 3;
                            later.facts.insert((id.clone(), part.key.clone()), facts);
                        }
                    }
                }
                section.units.push(new);
            }
            let parts = section.units.iter_mut().filter_map(|unit| match &mut unit.contents {
                Contents::Parts(parts) => Some(parts),
                _ => None,
            });
            for part in parts.flatten().filter(|part| matches!(part.finding, Some(Finding::GrowsBack))) {
                part.size = part.size.map(|size| size + size / 20);
            }
        }
        // Someone also went on working. That changes nothing in the list of parts, only what a removal would lose.
        for facts in later.facts.values_mut().filter(|facts| !facts.changed.is_empty()) {
            facts.changed.push(format!("src/work-{}.rs", facts.changed.len()));
        }
        // What couldn't be read stays the same.
        later.disk.free = (self.disk.free + used(self)).saturating_sub(used(&later));
        later
    }
}
