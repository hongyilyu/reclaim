//! Where the user is, what they selected, and how far a removal is.
//!
//! The rules that keep a removal safe are here. A selection belongs to one opened unit and is gone when it is closed.
//! A plan can only run from [`Stage::Confirming`], and confirming leaves that stage at once, so it can't run twice.

use std::collections::HashSet;

use gpui_kit::SharedString;

use crate::{
    data::{Action, Answers, Confirmed, Offer, Part, Plan, Request, RequestId, Run, RunResult, Selection, UnitId},
    ring::Level,
    shown::{Group, Item, Shown, group_of},
};

pub(crate) struct State {
    pub place: Place,
    /// Something that happened by itself and that the user should know.
    pub notice: Option<SharedString>,
    requests: u64,
}

/// What is open.
pub(crate) enum Place {
    Disk,
    /// [`crate::data::Section::key`].
    Section(SharedString),
    Unit(Box<Open>),
}

/// An opened unit.
pub(crate) struct Open {
    pub id: UnitId,
    /// Whether it was opened from its section. Going back leads there.
    pub from_section: bool,
    /// The parts that have an action.
    pub selectable: HashSet<SharedString>,
    pub selected: HashSet<SharedString>,
    pub stage: Stage,
}

/// How far a removal is.
pub(crate) enum Stage {
    /// The user selects parts and picks an action.
    Choosing,
    /// The app works out the exact steps.
    Preparing(Request),
    /// The user looks at the plan.
    Confirming(Confirmed),
    Running(Confirmed, Run),
    Finished(Run, RunResult),
}

/// Where going back led.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Back {
    /// Nowhere.
    Stayed,
    /// From a plan or a result to the parts of the same unit.
    ToTheParts,
    /// Out of what was open. If that was a unit, this is the one.
    Closed(Option<UnitId>),
}

impl State {
    pub(crate) fn new() -> Self {
        Self { place: Place::Disk, notice: None, requests: 0 }
    }

    pub(crate) fn open(&self) -> Option<&Open> {
        match &self.place {
            Place::Unit(open) => Some(open),
            _ => None,
        }
    }

    fn open_mut(&mut self) -> Option<&mut Open> {
        match &mut self.place {
            Place::Unit(open) => Some(open),
            _ => None,
        }
    }

    /// Nothing else can be opened while something is being removed.
    pub(crate) fn is_locked(&self) -> bool {
        self.open().is_some_and(|open| matches!(open.stage, Stage::Running(..)))
    }

    /// What the ring stands for. A unit that is gone leaves the ring at the place it was opened from.
    pub(crate) fn level(&self, shown: &Shown) -> Level {
        let section = |key: &str| shown.section(key).map_or(Level::Disk, Level::Section);
        match &self.place {
            Place::Disk => Level::Disk,
            Place::Section(key) => section(key),
            Place::Unit(open) => match shown.find(&open.id) {
                Some(item) => Level::Item(item),
                None if open.from_section => section(&open.id.section),
                None => Level::Disk,
            },
        }
    }

    pub(crate) fn go_to_disk(&mut self) {
        self.go(Place::Disk);
    }

    pub(crate) fn go_to_section(&mut self, shown: &Shown, section: usize) {
        self.go(Place::Section(shown.sections[section].key.clone()));
    }

    pub(crate) fn go_to_unit(&mut self, shown: &Shown, item: usize, answers: &dyn Answers) {
        let item = &shown.items[item];
        let from_section = matches!(&self.place, Place::Section(key) if *key == item.id.section);
        self.go(Place::Unit(Box::new(Open {
            id: item.id.clone(),
            from_section,
            selectable: selectable(&item.id, item.unit.parts(), answers),
            selected: HashSet::new(),
            stage: Stage::Choosing,
        })));
    }

    fn go(&mut self, place: Place) {
        if !self.is_locked() {
            self.place = place;
            self.notice = None;
        }
    }

    /// Goes back one step. From a plan that leads to the parts, and from a unit to where it was opened.
    pub(crate) fn back(&mut self, shown: &Shown) -> Back {
        let closed = match &mut self.place {
            Place::Disk => return Back::Stayed,
            Place::Section(_) => {
                self.go(Place::Disk);
                return Back::Closed(None);
            }
            Place::Unit(open) => {
                let is_gone = shown.find(&open.id).is_none();
                match open.stage {
                    Stage::Running(..) => return Back::Stayed,
                    Stage::Choosing => {}
                    Stage::Finished(..) if is_gone => {}
                    Stage::Preparing(_) | Stage::Confirming(_) | Stage::Finished(..) => {
                        open.stage = Stage::Choosing;
                        self.notice = None;
                        return Back::ToTheParts;
                    }
                }
                (open.id.clone(), open.from_section)
            }
        };
        let (id, from_section) = closed;
        self.go(if from_section { Place::Section(id.section.clone()) } else { Place::Disk });
        Back::Closed(Some(id))
    }

    /// Selects a part, or takes it out of the selection.
    pub(crate) fn toggle(&mut self, part: &SharedString) {
        let Some(open) = self.choosing() else { return };
        if open.selectable.contains(part) && !open.selected.remove(part) {
            open.selected.insert(part.clone());
        }
    }

    /// Selects everything in a group, or nothing if all of it is selected.
    pub(crate) fn toggle_group(&mut self, shown: &Shown, group: Group) {
        let Some(open) = self.choosing() else { return };
        let parts = open.group(shown, group);
        if parts.iter().all(|part| open.selected.contains(part)) {
            open.selected.retain(|part| !parts.contains(part));
        } else {
            open.selected.extend(parts);
        }
    }

    pub(crate) fn clear_selection(&mut self) {
        if let Some(open) = self.choosing() {
            open.selected.clear();
        }
    }

    fn choosing(&mut self) -> Option<&mut Open> {
        self.notice = None;
        self.open_mut().filter(|open| matches!(open.stage, Stage::Choosing))
    }

    /// Asks for the exact steps of an action. `None` if it isn't possible.
    pub(crate) fn pick(&mut self, shown: &Shown, action: Action) -> Option<Request> {
        let id = RequestId(self.requests + 1);
        let open = self.choosing().filter(|_| matches!(action.offer, Offer::Frees(_)))?;
        let request = Request { id, selection: open.selection(shown)?, action };
        open.stage = Stage::Preparing(request.clone());
        self.requests += 1;
        Some(request)
    }

    /// Shows a plan. Returns whether the user still waited for it.
    pub(crate) fn planned(&mut self, id: RequestId, plan: Result<Plan, SharedString>) -> bool {
        let Some(open) = self.open_mut() else { return false };
        let Stage::Preparing(request) = &open.stage else { return false };
        if request.id != id {
            return false;
        }
        match plan {
            Ok(plan) => {
                let write_recovery = plan.recovery.is_some();
                open.stage = Stage::Confirming(Confirmed { request: request.clone(), plan, write_recovery });
            }
            Err(reason) => {
                open.stage = Stage::Choosing;
                self.notice = Some(reason);
            }
        }
        true
    }

    pub(crate) fn toggle_recovery(&mut self) {
        if let Some(Stage::Confirming(confirmed)) = self.open_mut().map(|open| &mut open.stage) {
            confirmed.write_recovery = !confirmed.write_recovery && confirmed.plan.recovery.is_some();
        }
    }

    /// The last confirmation. Returns what to carry out, and only once.
    pub(crate) fn confirm(&mut self) -> Option<Confirmed> {
        let open = self.open_mut()?;
        let Stage::Confirming(confirmed) = &open.stage else { return None };
        let confirmed = confirmed.clone();
        open.stage = Stage::Running(confirmed.clone(), confirmed.start());
        Some(confirmed)
    }

    /// Follows a run. Returns whether there is one.
    pub(crate) fn ran(&mut self, run: Run) -> bool {
        let Some(open) = self.open_mut() else { return false };
        let Stage::Running(confirmed, _) = &open.stage else { return false };
        if let Some(result) = run.result.clone() {
            open.selected.clear();
            open.stage = Stage::Finished(run, result);
        } else {
            open.stage = Stage::Running(confirmed.clone(), run);
        }
        true
    }

    /// Follows the disk to new data. A plan for parts that changed is dropped, because the user would confirm
    /// something they haven't seen.
    pub(crate) fn follow(&mut self, old: &Shown, new: &Shown, answers: &dyn Answers) {
        let open = match &mut self.place {
            Place::Disk => return,
            Place::Section(key) => {
                if new.section(key).is_none() {
                    self.place = Place::Disk;
                }
                return;
            }
            Place::Unit(open) => open,
        };
        let removing = matches!(open.stage, Stage::Running(..) | Stage::Finished(..));
        let before = old.find(&open.id).map(|item| &old.items[item]);
        let Some(after) = new.find(&open.id).map(|item| &new.items[item]) else {
            if !removing {
                let name = before.map_or(open.id.unit.clone(), |item| item.name.clone());
                let section = open.from_section.then(|| open.id.section.clone());
                let section = section.filter(|key| new.section(key).is_some());
                self.place = section.map_or(Place::Disk, Place::Section);
                self.notice = Some(format!("{name} isn't on the disk anymore.").into());
            }
            return;
        };

        let same = before.is_some_and(|before| {
            let part =
                |item: &Item, key: &SharedString| item.unit.parts().iter().find(|part| part.key == *key).cloned();
            open.selected.iter().all(|key| part(before, key) == part(after, key))
                && (!open.selected.is_empty() || before.unit == after.unit)
        });
        open.selectable = selectable(&open.id, after.unit.parts(), answers);
        if removing {
            return;
        }
        let selectable = &open.selectable;
        open.selected.retain(|part| selectable.contains(part));
        if !same && !matches!(open.stage, Stage::Choosing) {
            open.stage = Stage::Choosing;
            self.notice = Some("This changed on the disk, so nothing was removed. Look at it again first.".into());
        }
    }
}

impl Open {
    /// The parts of a group that can be selected.
    pub(crate) fn group(&self, shown: &Shown, group: Group) -> Vec<SharedString> {
        let parts = self.parts(shown).iter().filter(|part| group_of(part) == group);
        parts.map(|part| part.key.clone()).filter(|part| self.selectable.contains(part)).collect()
    }

    pub(crate) fn parts<'a>(&self, shown: &'a Shown) -> &'a [Part] {
        shown.find(&self.id).map_or(&[], |item| shown.items[item].unit.parts())
    }

    pub(crate) fn selected_parts<'a>(&self, shown: &'a Shown) -> Vec<&'a Part> {
        self.parts(shown).iter().filter(|part| self.selected.contains(&part.key)).collect()
    }

    /// What an action would apply to. A unit without parts is always selected as a whole. `None` if nothing is.
    pub(crate) fn selection(&self, shown: &Shown) -> Option<Selection> {
        let item = &shown.items[shown.find(&self.id)?];
        let parts: Vec<_> = self.selected_parts(shown).into_iter().map(|part| part.key.clone()).collect();
        (item.unit.parts().is_empty() || !parts.is_empty()).then(|| Selection { unit: self.id.clone(), parts })
    }
}

fn selectable(unit: &UnitId, parts: &[Part], answers: &dyn Answers) -> HashSet<SharedString> {
    let has_action = |part: &&Part| {
        part.finding.is_some()
            && !answers.actions(&Selection { unit: unit.clone(), parts: vec![part.key.clone()] }).is_empty()
    };
    parts.iter().filter(has_action).map(|part| part.key.clone()).collect()
}
