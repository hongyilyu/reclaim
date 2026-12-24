//! Where the user is, what they selected, and how far a removal is.
//!
//! The rules that keep a removal safe are here. A selection belongs to one opened unit and is gone when it is closed.
//! A plan can only run from [`Stage::Confirming`], and confirming leaves that stage at once, so it can't run twice. A
//! plan that is confirmed was always made from the newest data.

use std::collections::HashSet;

use gpui_kit::SharedString;

use crate::{
    data::{Action, Answers, Confirmed, Offer, Part, Plan, Request, RequestId, Run, RunResult, Selection, UnitId},
    ring::Level,
    shown::{Group, Item, Shown, group_of},
    text,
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
    /// Newer data arrived while the user looks at the plan, so the app makes it again. Nothing can be confirmed until
    /// it turns out to be the same.
    Checking(Confirmed, Request),
    Running(Confirmed, Run),
    Finished(Confirmed, Run, RunResult),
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

    pub(crate) fn is_open(&self, unit: &UnitId) -> bool {
        self.open().is_some_and(|open| open.id == *unit)
    }

    /// Nothing else can be opened while something is being removed.
    pub(crate) fn is_locked(&self) -> bool {
        self.open().is_some_and(|open| matches!(open.stage, Stage::Running(..)))
    }

    /// What the ring stands for. A unit that is gone or has no bubble leaves the ring at the place it was opened from.
    pub(crate) fn level(&self, shown: &Shown) -> Level {
        let section = |key: &str| shown.section(key).map_or(Level::Disk, Level::Section);
        match &self.place {
            Place::Disk => Level::Disk,
            Place::Section(key) => section(key),
            Place::Unit(open) => match shown.find(&open.id).filter(|&item| shown.items[item].is_listed) {
                Some(item) => Level::Item(item),
                None if open.from_section => section(&open.id.section),
                None => Level::Disk,
            },
        }
    }

    pub(crate) fn go_to_disk(&mut self) {
        self.go(Place::Disk);
    }

    pub(crate) fn go_to_section(&mut self, key: &SharedString) {
        self.go(Place::Section(key.clone()));
    }

    /// Opens a unit.
    pub(crate) fn go_to_unit(&mut self, item: &Item, answers: &dyn Answers) {
        let from_section = matches!(&self.place, Place::Section(key) if *key == item.id.section);
        self.go(Place::Unit(Box::new(Open {
            id: item.id.clone(),
            from_section,
            selectable: selectable(item, answers),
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
                let is_gone = shown.item(&open.id).is_none();
                match open.stage {
                    Stage::Running(..) => return Back::Stayed,
                    Stage::Choosing => {}
                    Stage::Finished(..) if is_gone => {}
                    Stage::Preparing(_) | Stage::Confirming(_) | Stage::Checking(..) | Stage::Finished(..) => {
                        open.stage = Stage::Choosing;
                        self.notice = None;
                        return Back::ToTheParts;
                    }
                }
                (open.id.clone(), open.from_section)
            }
        };
        let (id, from_section) = closed;
        self.go(behind(shown, &id, from_section));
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

    /// Asks for the exact steps of an action. `None` if it isn't offered, or not anymore.
    pub(crate) fn pick(&mut self, shown: &Shown, action: &Action, answers: &dyn Answers) -> Option<Request> {
        let selection = self.choosing()?.selection(shown)?;
        let request = self.request(selection, &action.key, answers).filter(|request| request.action == *action)?;
        self.open_mut()?.stage = Stage::Preparing(request.clone());
        Some(request)
    }

    /// A new request for an action, if the app offers it for this selection.
    fn request(&mut self, selection: Selection, action: &str, answers: &dyn Answers) -> Option<Request> {
        let actions = answers.actions(&selection).into_iter();
        let action =
            actions.filter(|action| matches!(action.offer, Offer::Frees(_))).find(|other| other.key == action)?;
        self.requests += 1;
        Some(Request { id: RequestId(self.requests), selection, action })
    }

    /// Shows a plan. Returns whether the user still waited for it.
    pub(crate) fn planned(&mut self, id: RequestId, plan: Result<Plan, SharedString>) -> bool {
        let Some(open) = self.open_mut() else { return false };
        let (next, notice) = match (&open.stage, plan) {
            (Stage::Preparing(request) | Stage::Checking(_, request), _) if request.id != id => return false,
            (Stage::Preparing(request), Ok(plan)) => {
                let write_recovery = plan.recovery.is_some();
                (Stage::Confirming(Confirmed { request: request.clone(), plan, write_recovery }), None)
            }
            (Stage::Checking(confirmed, request), Ok(plan)) if plan == confirmed.plan => {
                (Stage::Confirming(Confirmed { request: request.clone(), ..confirmed.clone() }), None)
            }
            (Stage::Checking(..), Ok(_)) => (Stage::Choosing, Some(CHANGED.into())),
            (Stage::Preparing(_) | Stage::Checking(..), Err(reason)) => (Stage::Choosing, Some(text::name(&reason))),
            _ => return false,
        };
        open.stage = next;
        self.notice = notice;
        true
    }

    pub(crate) fn toggle_recovery(&mut self) {
        let stage = self.open_mut().map(|open| &mut open.stage);
        if let Some(Stage::Confirming(confirmed) | Stage::Checking(confirmed, _)) = stage {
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

    /// Follows a run. Returns whether it is the one that was confirmed last.
    pub(crate) fn ran(&mut self, mut run: Run) -> bool {
        let Some(open) = self.open_mut() else { return false };
        match std::mem::replace(&mut open.stage, Stage::Choosing) {
            Stage::Running(confirmed, _) if confirmed.request.id == run.request => {
                open.stage = match run.result.take() {
                    Some(result) => Stage::Finished(confirmed, run, result),
                    None => Stage::Running(confirmed, run),
                };
                if matches!(open.stage, Stage::Finished(..)) {
                    open.selected.clear();
                }
                true
            }
            other => {
                open.stage = other;
                false
            }
        }
    }

    /// Follows the disk to newer data. The user must never confirm something they haven't seen, so a plan is dropped
    /// if what it is for got less or isn't offered anymore. Otherwise it has to be made again, and this returns the
    /// request for that. What changed inside a part can't be told from the data on the screen.
    pub(crate) fn follow(&mut self, old: &Shown, new: &Shown, answers: &dyn Answers) -> Option<Request> {
        let open = match &mut self.place {
            Place::Disk => return None,
            Place::Section(key) => {
                if new.section(key).is_none() {
                    self.place = Place::Disk;
                }
                return None;
            }
            Place::Unit(open) => open,
        };
        let is_removing = matches!(open.stage, Stage::Running(..) | Stage::Finished(..));
        let Some(item) = new.item(&open.id) else {
            if !is_removing && let Some(before) = old.item(&open.id) {
                self.notice = Some(format!("{} isn't on the disk anymore.", before.name).into());
                self.place = behind(new, &open.id, open.from_section);
            }
            return None;
        };

        open.selectable = selectable(item, answers);
        if is_removing {
            return None;
        }
        let selected = open.selected.len();
        let selectable = &open.selectable;
        open.selected.retain(|part| selectable.contains(part));
        let is_all_there = open.selected.len() == selected;
        let (Stage::Preparing(request) | Stage::Confirming(Confirmed { request, .. }) | Stage::Checking(_, request)) =
            &open.stage
        else {
            return None;
        };
        let action = request.action.key.clone();
        let selection = open.selection(new).filter(|_| is_all_there);
        let request = selection.and_then(|selection| self.request(selection, &action, answers));
        let open = self.open_mut()?;
        let stage = std::mem::replace(&mut open.stage, Stage::Choosing);
        match (stage, &request) {
            (Stage::Confirming(confirmed) | Stage::Checking(confirmed, _), Some(request)) => {
                open.stage = Stage::Checking(confirmed, request.clone());
            }
            (_, Some(request)) => open.stage = Stage::Preparing(request.clone()),
            (_, None) => self.notice = Some(CHANGED.into()),
        }
        request
    }
}

/// Why a plan went away.
const CHANGED: &str = "This changed on the disk, so nothing was removed. Look at it again first.";

/// Where closing a unit leads.
fn behind(shown: &Shown, unit: &UnitId, from_section: bool) -> Place {
    if from_section && shown.section(&unit.section).is_some() {
        Place::Section(unit.section.clone())
    } else {
        Place::Disk
    }
}

impl Open {
    /// The parts of a group that can be selected.
    pub(crate) fn group(&self, shown: &Shown, group: Group) -> Vec<SharedString> {
        let parts = shown.item(&self.id).map_or(&[][..], Item::parts);
        let parts = parts.iter().filter(|part| group_of(part) == Some(group));
        parts.map(|part| part.key.clone()).filter(|part| self.selectable.contains(part)).collect()
    }

    pub(crate) fn selected_parts<'a>(&self, item: &'a Item) -> impl Iterator<Item = &'a Part> {
        item.parts().iter().filter(|part| self.selected.contains(&part.key))
    }

    /// What an action would be for. `None` if nothing is selected, or if this can only be viewed.
    pub(crate) fn selection(&self, shown: &Shown) -> Option<Selection> {
        let item = shown.item(&self.id)?;
        let parts: Vec<_> = self.selected_parts(item).map(|part| part.key.clone()).collect();
        (item.is_folder() || !parts.is_empty()).then(|| Selection { unit: self.id.clone(), parts })
    }
}

/// The parts that have an action.
fn selectable(item: &Item, answers: &dyn Answers) -> HashSet<SharedString> {
    let has_action = |part: &&Part| {
        part.finding.is_some()
            && !answers.actions(&Selection { unit: item.id.clone(), parts: vec![part.key.clone()] }).is_empty()
    };
    item.parts().iter().filter(has_action).map(|part| part.key.clone()).collect()
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a failed step must stop the test")]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::{
        data::{Contents, Disk, Finding, Freed, Loss, Noun, Progress, Recovery, Unit},
        shown::tests::disk,
    };

    /// Offers one action for everything, unless it is blocked.
    #[derive(Default)]
    struct App {
        blocked: Option<SharedString>,
        asked: RefCell<Vec<Selection>>,
    }

    impl Answers for App {
        fn frees(&self, _: &Selection) -> Freed {
            Freed::default()
        }

        fn actions(&self, selection: &Selection) -> Vec<Action> {
            self.asked.borrow_mut().push(selection.clone());
            let offer = self.blocked.clone().map_or(Offer::Frees(Freed::default()), Offer::Blocked);
            vec![Action { key: "remove".into(), name: "Remove".into(), offer }]
        }
    }

    fn part(key: &'static str, size: u64) -> Part {
        Part {
            key: key.into(),
            name: key.into(),
            what: Noun::default(),
            heading: SharedString::default(),
            size: Some(size),
            finding: Some(Finding::GrowsBack),
            note: None,
            paths: Vec::new(),
        }
    }

    fn unit(key: &'static str, contents: Contents) -> Unit {
        Unit { key: key.into(), name: key.into(), place: None, contents }
    }

    /// A project with two parts, a large folder and a large file.
    fn made_up() -> Disk {
        let mut disk = disk(1_000, 100, &[&[], &[]]);
        disk.sections[0].units = vec![unit("project", Contents::Parts(vec![part("a", 200), part("b", 100)]))];
        disk.sections[1].units = vec![
            unit("folder", Contents::Folder { size: 50, note: None }),
            unit("file", Contents::File { size: 40, note: None }),
        ];
        disk
    }

    fn id(section: &'static str, unit: &'static str) -> UnitId {
        UnitId { section: section.into(), unit: unit.into() }
    }

    fn plan() -> Plan {
        let recovery = Recovery { path: "/r".into(), size: 1, holds: "Everything".into() };
        Plan { frees: Freed::default(), steps: Vec::new(), recovery: Some(recovery), losses: Vec::new() }
    }

    fn done(request: RequestId) -> Run {
        let result = RunResult { freed: Freed::default(), free: 0, recovery: None };
        Run { request, recovery: Some(Progress::Done), steps: Vec::new(), result: Some(result) }
    }

    /// Opens a unit, selects these parts and asks for a plan.
    fn picked(state: &mut State, shown: &Shown, unit: &UnitId, parts: &[&'static str], app: &App) -> RequestId {
        state.go_to_unit(shown.item(unit).unwrap(), app);
        for part in parts {
            state.toggle(&SharedString::from(*part));
        }
        let action = app.actions(&state.open().unwrap().selection(shown).unwrap()).remove(0);
        state.pick(shown, &action, app).unwrap().id
    }

    /// The same up to the plan on the screen.
    fn planned(shown: &Shown, unit: &UnitId, parts: &[&'static str]) -> State {
        let mut state = State::new();
        let request = picked(&mut state, shown, unit, parts, &App::default());
        assert!(state.planned(request, Ok(plan())));
        state
    }

    #[test]
    fn newer_data_has_the_plan_made_again_before_it_can_be_confirmed() {
        let shown = Shown::new(made_up());
        for (unit, parts) in [(id("section 0", "project"), vec!["a"]), (id("section 1", "folder"), vec![])] {
            let mut state = planned(&shown, &unit, &parts);
            let Stage::Confirming(before) = &state.open().unwrap().stage else { panic!("there is no plan") };
            let first = before.request.id;
            state.toggle_recovery();
            // It can arrive again before the app has answered.
            let second = state.follow(&shown, &shown, &App::default()).unwrap().id;
            let third = state.follow(&shown, &shown, &App::default()).unwrap().id;
            assert!(state.confirm().is_none());
            for late in [first, second] {
                assert!(!state.planned(late, Ok(plan())));
                assert!(state.confirm().is_none());
            }
            assert!(state.planned(third, Ok(plan())));
            let confirmed = state.confirm().unwrap();
            assert_eq!((confirmed.request.id, confirmed.write_recovery), (third, false));
        }
    }

    #[test]
    fn a_plan_that_comes_out_differently_has_to_be_looked_at_again() {
        let shown = Shown::new(made_up());
        let lost = Loss { what: "The .env of a".into(), names: vec![".env".into()], recoverable: true };
        let frees = Freed { at_least: 1, at_most: 1 };
        for other in [
            Ok(Plan { losses: vec![lost], ..plan() }),
            Ok(Plan { frees, ..plan() }),
            Ok(Plan { recovery: None, ..plan() }),
            Err("The drive isn't connected.".into()),
        ] {
            let mut state = planned(&shown, &id("section 0", "project"), &["a"]);
            let again = state.follow(&shown, &shown, &App::default()).unwrap().id;
            assert!(state.planned(again, other));
            assert!(state.confirm().is_none() && state.notice.is_some());
            assert!(matches!(state.open().unwrap().stage, Stage::Choosing));
        }
    }

    #[test]
    fn a_plan_is_dropped_at_once_when_it_is_not_possible_anymore() {
        let project = id("section 0", "project");
        let mut without_a = made_up();
        without_a.sections[0].units[0].contents = Contents::Parts(vec![part("b", 100)]);
        let blocked = App { blocked: Some("A worktree is inside.".into()), ..App::default() };
        for (newer, app) in [(without_a, App::default()), (made_up(), blocked)] {
            let (old, new) = (Shown::new(made_up()), Shown::new(newer));
            let confirming = planned(&old, &project, &["a", "b"]);
            // The same while the plan is still being worked out.
            let mut preparing = State::new();
            picked(&mut preparing, &old, &project, &["a", "b"], &App::default());
            for mut state in [confirming, preparing] {
                assert!(state.follow(&old, &new, &app).is_none());
                assert!(state.confirm().is_none() && state.notice.is_some());
                assert!(matches!(state.open().unwrap().stage, Stage::Choosing));
            }
        }
    }

    #[test]
    fn a_run_only_ends_by_its_own_result() {
        let shown = Shown::new(made_up());
        let project = id("section 0", "project");
        let mut state = State::new();
        let first = picked(&mut state, &shown, &project, &["a"], &App::default());
        state.planned(first, Ok(plan()));
        state.confirm().unwrap();
        assert!(state.ran(done(first)));
        assert_eq!(state.back(&shown), Back::ToTheParts);

        let second = picked(&mut state, &shown, &project, &["b"], &App::default());
        state.planned(second, Ok(plan()));
        state.confirm().unwrap();
        assert!(!state.ran(done(first)), "a late result of the first removal");
        assert!(state.is_locked());
        assert!(state.ran(done(second)));
    }

    #[test]
    fn nothing_else_opens_during_a_run_and_newer_data_does_not_end_it() {
        let shown = Shown::new(made_up());
        let mut state = planned(&shown, &id("section 0", "project"), &["a"]);
        let request = state.confirm().unwrap().request.id;
        assert!(state.confirm().is_none(), "it can't run twice");
        state.go_to_disk();
        assert_eq!(state.back(&shown), Back::Stayed);
        // The unit disappears with its last part.
        let mut gone = made_up();
        gone.sections.remove(0);
        let gone = Shown::new(gone);
        state.follow(&shown, &gone, &App::default());
        assert!(state.is_locked());
        assert!(state.ran(done(request)));
        assert_eq!(state.back(&gone), Back::Closed(Some(id("section 0", "project"))));
        assert!(matches!(state.place, Place::Disk));
    }

    #[test]
    fn going_back_never_leads_to_a_kind_that_is_gone() {
        let (shown, app) = (Shown::new(made_up()), App::default());
        let mut state = State::new();
        state.go_to_section(&"section 0".into());
        let request = picked(&mut state, &shown, &id("section 0", "project"), &["a"], &app);
        state.planned(request, Ok(plan()));
        state.confirm().unwrap();
        let mut gone = made_up();
        gone.sections.remove(0);
        let gone = Shown::new(gone);
        state.follow(&shown, &gone, &app);
        state.ran(done(request));
        state.back(&gone);
        assert!(matches!(state.place, Place::Disk));
    }

    #[test]
    fn what_can_only_be_viewed_is_never_asked_about() {
        let mut disk = made_up();
        disk.warnings.push(crate::data::Warning { path: None, message: "Something".into() });
        let shown = Shown::new(disk);
        let app = App::default();
        for unit in [&id("section 1", "file"), &shown.unread().unwrap().id] {
            let mut state = State::new();
            state.go_to_unit(shown.item(unit).unwrap(), &app);
            assert_eq!(state.open().unwrap().selection(&shown), None);
        }
        assert!(app.asked.borrow().is_empty());
    }

    #[test]
    fn an_action_that_is_not_offered_anymore_cannot_be_picked() {
        let shown = Shown::new(made_up());
        let mut state = State::new();
        state.go_to_unit(shown.item(&id("section 1", "folder")).unwrap(), &App::default());
        let action = App::default().actions(&state.open().unwrap().selection(&shown).unwrap()).remove(0);
        let blocked = App { blocked: Some("A worktree is inside.".into()), ..App::default() };
        assert!(state.pick(&shown, &action, &blocked).is_none());
    }
}
