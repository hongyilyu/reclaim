//! What each list says, row by row: all units, an opened unit, a plan, and what became of it.

use gpui_kit::SharedString;

use crate::{
    data::{Action, Confirmed, Contents, Finding, Freed, Part, Progress, Run, RunResult, Step, Target, UnitId},
    shown::{Group, Item, Shown, group_of},
    state::{Open, Place, Stage, State},
    text,
};

/// Which list is on the screen.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Page {
    /// All units, or those of one section.
    Items(Option<SharedString>),
    Unit(UnitId),
}

impl Page {
    pub(crate) fn of(state: &State) -> Self {
        match &state.place {
            Place::Disk => Self::Items(None),
            Place::Section(key) => Self::Items(Some(key.clone())),
            Place::Unit(open) => Self::Unit(open.id.clone()),
        }
    }
}

/// One row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Row {
    Item(UnitId),
    /// The heading of a group, with its size. `None` if nothing in it has one.
    Group(Group, Option<u64>, CanSelect),
    /// The heading of the parts that are in no group, with their size.
    Stays(Option<u64>),
    /// A smaller heading.
    Heading(SharedString),
    /// Text that explains something.
    Note(SharedString),
    /// A part, by its key.
    Part(SharedString, CanSelect),
    /// Something with a line that explains it, such as a folder that couldn't be read.
    Pair(SharedString, SharedString),
    /// The button that shows a file or folder where it is.
    Reveal,
    Title(SharedString),
    /// A size in large letters and what it means.
    Frees(Freed, SharedString),
    /// The switch for the recovery file: whether it is on, and what the file is.
    Recovery(bool, SharedString),
    /// The command that undoes a removal.
    Restore(SharedString),
    Bullet(SharedString),
    /// Something named below a bullet.
    Named(SharedString),
    /// A step with its number.
    Step(usize, Step, Progress),
}

/// Whether anything can be done with a row.
pub(crate) type CanSelect = bool;

/// What the arrow keys stop at, which is every row. A row that only says something is known by its place.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Stop {
    Text(usize),
    Item(UnitId),
    Group(Group),
    Part(SharedString),
    Reveal,
    Recovery,
    Restore,
}

impl Row {
    /// What this row is for the keyboard, at its place in the list.
    pub(crate) fn stop(&self, at: usize) -> Stop {
        match self {
            Self::Item(id) => Stop::Item(id.clone()),
            Self::Group(group, _, true) => Stop::Group(*group),
            Self::Part(key, _) => Stop::Part(key.clone()),
            Self::Reveal => Stop::Reveal,
            Self::Recovery(..) => Stop::Recovery,
            Self::Restore(_) => Stop::Restore,
            _ => Stop::Text(at),
        }
    }

    /// Whether it does something, and doesn't only say something.
    pub(crate) fn can_be_used(&self) -> bool {
        match self {
            Self::Group(_, _, can_select) | Self::Part(_, can_select) => *can_select,
            Self::Item(_) | Self::Reveal | Self::Recovery(..) | Self::Restore(_) => true,
            _ => false,
        }
    }
}

/// The rows of what is open.
pub(crate) fn rows(shown: &Shown, state: &State) -> Vec<Row> {
    let mut items: Vec<_> = match &state.place {
        Place::Disk => shown.items.iter().collect(),
        Place::Section(key) => {
            let section = shown.section(key).map(|section| shown.sections[section].items.clone());
            section.map_or_else(Vec::new, |items| shown.items[items].iter().collect())
        }
        Place::Unit(open) => return unit_rows(shown, open),
    };
    items.retain(|item| item.is_listed);
    items.sort_by_key(|item| std::cmp::Reverse(item.size));
    items.into_iter().map(|item| Row::Item(item.id.clone())).collect()
}

fn unit_rows(shown: &Shown, open: &Open) -> Vec<Row> {
    let Some(item) = shown.item(&open.id) else { return Vec::new() };
    let Some(unit) = &item.unit else { return unread_rows(shown) };
    match &unit.contents {
        Contents::Parts(parts) => part_rows(shown, item, parts, open),
        Contents::File { note, .. } | Contents::Folder { note, .. } => {
            let what = if item.is_folder() { "folder" } else { "file" };
            let mut rows: Vec<_> = note.iter().map(|note| Row::Note(text::message(note))).collect();
            rows.push(Row::Note(format!("No project, application or cache owns this {what}.").into()));
            rows.extend(unit.place.iter().map(|_| Row::Reveal));
            rows
        }
        Contents::SmallFiles { .. } => vec![Row::Note(
            "Files that no project, application or cache owns. None of them is large, so they are counted together."
                .into(),
        )],
    }
}

fn part_rows(shown: &Shown, item: &Item, parts: &[Part], open: &Open) -> Vec<Row> {
    let words = &shown.section_of(item).words;
    let groups = [
        (Group::Suggested, words.suggested.clone().unwrap_or_default()),
        (Group::YourCall, words.your_call.clone()),
        (Group::GrowsBack, words.grows_back_when.clone()),
    ];
    let size = |parts: &[&Part]| parts.iter().filter_map(|part| part.size).reduce(|all, size| all + size);
    let mut rows = Vec::new();
    for (group, why) in groups {
        let of_group: Vec<_> = parts.iter().filter(|part| group_of(part) == Some(group)).collect();
        if of_group.is_empty() {
            if group == Group::Suggested && words.suggested.is_some() {
                rows.push(Row::Group(group, None, false));
                rows.push(Row::Note("Nothing is suggested here.".into()));
            }
            continue;
        }
        // Selecting everything at once is for what comes back or is finished. The rest needs a look at each.
        let can_select_all = group != Group::YourCall && !open.group(shown, group).is_empty();
        rows.push(Row::Group(group, size(&of_group), can_select_all));
        let count = text::counts(of_group.iter().map(|part| &part.what));
        let mut about = vec![format!("{count}.")];
        about.extend((!why.is_empty()).then(|| why.to_string()));
        // They only say why the app doesn't suggest a part, and what it found.
        if of_group.iter().any(|part| matches!(&part.finding, Some(Finding::YourCall(why)) if !why.is_empty())) {
            about.push("The reasons aren't a full list of what you would lose.".to_owned());
        }
        rows.push(Row::Note(about.join(" ").into()));
        let has_headings = of_group.iter().any(|part| part.heading != of_group[0].heading);
        let mut heading = None;
        for part in of_group {
            if has_headings && heading != Some(&part.heading) {
                rows.push(Row::Heading(part.heading.clone()));
                heading = Some(&part.heading);
            }
            rows.push(Row::Part(part.key.clone(), open.selectable.contains(&part.key)));
        }
    }
    let stays: Vec<_> = parts.iter().filter(|part| group_of(part).is_none()).collect();
    if !stays.is_empty() && !rows.is_empty() {
        rows.push(Row::Stays(size(&stays)));
    }
    rows.extend(stays.iter().map(|part| Row::Part(part.key.clone(), false)));
    rows
}

fn unread_rows(shown: &Shown) -> Vec<Row> {
    let mut rows = Vec::new();
    if shown.unread().is_some_and(|unread| unread.is_listed) {
        rows.push(Row::Note(
            "This is what the app couldn't look into, what is on another volume of this disk, and what the file \
             system keeps for itself. It isn't free, and nothing here can be removed with this app."
                .into(),
        ));
    }
    // First what the note on the first screen promises, because there can be very many folders.
    let warnings = &shown.disk.warnings;
    if !warnings.is_empty() {
        rows.push(Row::Heading("About this scan".into()));
        rows.extend(warnings.iter().map(|warning| match &warning.path {
            Some(path) => Row::Pair(shown.path(path), text::message(&warning.message)),
            None => Row::Note(text::message(&warning.message)),
        }));
    }
    let folders = &shown.disk.unreadable;
    if !folders.is_empty() {
        rows.push(Row::Heading("Folders that couldn't be read".into()));
        rows.extend(folders.iter().map(|folder| Row::Pair(shown.path(&folder.path), text::message(&folder.reason))));
    }
    rows
}

/// What a plan is called, or what became of it. `None` while there is none.
pub(crate) fn dialog_title(stage: &Stage) -> Option<SharedString> {
    let question = |action: &Action| format!("{}?", text::name(&action.name)).into();
    Some(match stage {
        Stage::Choosing => return None,
        Stage::Preparing(request) => question(&request.action),
        Stage::Confirming(confirmed) | Stage::Checking(confirmed, _) => question(&confirmed.request.action),
        Stage::Running(confirmed, _) => text::name(&confirmed.request.action.name),
        // A recovery file alone removes nothing, so only the steps of the plan count.
        Stage::Finished(_, run, _) => match undone(run) {
            0 => "Done".into(),
            undone if undone == run.steps.len() => "Nothing was removed".into(),
            1 => "Done, except for 1 step".into(),
            undone => format!("Done, except for {} steps", text::grouped(undone)).into(),
        },
    })
}

fn undone(run: &Run) -> usize {
    run.steps.iter().filter(|progress| **progress != Progress::Done).count()
}

/// The rows of a plan, or of what became of it.
pub(crate) fn dialog_rows(shown: &Shown, state: &State) -> Vec<Row> {
    let Some(stage) = state.open().map(|open| &open.stage) else { return Vec::new() };
    let mut rows: Vec<_> = dialog_title(stage).map(Row::Title).into_iter().collect();
    rows.extend(match stage {
        Stage::Choosing => Vec::new(),
        Stage::Preparing(_) => vec![Row::Note("Working out the exact steps.".into())],
        Stage::Confirming(confirmed) | Stage::Checking(confirmed, _) => plan_rows(shown, confirmed),
        Stage::Running(confirmed, run) => step_rows(confirmed, run),
        Stage::Finished(confirmed, run, result) => result_rows(shown, confirmed, run, result),
    });
    rows
}

fn plan_rows(shown: &Shown, confirmed: &Confirmed) -> Vec<Row> {
    let Confirmed { request, plan, write_recovery } = confirmed;
    let free = shown.disk.free;
    let after = text::free_after(free, plan.frees);
    let about = format!("freed. Free space goes from {} to {after}.", text::size(free));
    let mut rows = vec![Row::Frees(plan.frees, about.into())];
    if plan.frees.at_least < plan.frees.at_most {
        let least = text::size(plan.frees.at_least);
        rows.push(Row::Note(format!("At least {least}. Something else may use the rest too.").into()));
    }
    rows.extend(plan.recovery.as_ref().map(|file| {
        let about = format!("About {}. {}", text::size(file.size), text::message(&file.holds));
        Row::Recovery(*write_recovery, about.into())
    }));

    rows.push(Row::Heading("What can't be undone".into()));
    let losses: Vec<_> = plan.losses.iter().filter(|loss| !(loss.recoverable && *write_recovery)).collect();
    if request.selection.is_whole_folder() {
        let all_of_it = "The folder and everything in it. There is no recovery file for a large folder.";
        rows.push(Row::Bullet(all_of_it.into()));
    } else if losses.is_empty() {
        let nothing = if *write_recovery {
            "Nothing. The recovery file can bring all of it back."
        } else {
            "Nothing here is work that exists only on this disk."
        };
        rows.push(Row::Bullet(nothing.into()));
    }
    for loss in losses {
        rows.push(Row::Bullet(text::message(&loss.what)));
        rows.extend(loss.names.iter().map(|name| Row::Named(text::name(name))));
    }
    rows.extend(step_rows(confirmed, &confirmed.start()));
    rows
}

/// The heading of the steps to come, and the steps.
fn step_rows(confirmed: &Confirmed, run: &Run) -> Vec<Row> {
    let steps = steps(confirmed, run);
    let heading = match steps.len() {
        1 => "The one step".to_owned(),
        count => format!("All {} steps", text::grouped(count)),
    };
    std::iter::once(Row::Heading(heading.into())).chain(steps).collect()
}

/// Every step with its number. Writing the recovery file is the first one if it was asked for.
fn steps(confirmed: &Confirmed, run: &Run) -> Vec<Row> {
    let recovery = confirmed.plan.recovery.as_ref().zip(run.recovery.clone()).map(|(file, progress)| {
        let what = "Write the recovery file".into();
        (Step { what, target: Target::Path(file.path.clone()), frees: None }, progress)
    });
    let steps = confirmed.plan.steps.iter().cloned().zip(run.steps.iter().cloned());
    let steps = recovery.into_iter().chain(steps).enumerate();
    steps.map(|(at, (step, progress))| Row::Step(at + 1, step, progress)).collect()
}

fn result_rows(shown: &Shown, confirmed: &Confirmed, run: &Run, result: &RunResult) -> Vec<Row> {
    let free = text::size(result.free);
    let mut rows = vec![Row::Frees(result.freed, format!("freed. You now have {free} free.").into())];
    if matches!(run.recovery, Some(Progress::Failed(_))) {
        let what_helps = "The recovery file comes first, so no step was started. If there is no space for it, remove \
                          something first that needs none, such as build output. Or turn the recovery file off for \
                          this removal.";
        rows.push(Row::Note(what_helps.into()));
    } else if undone(run) > 0 {
        rows.push(Row::Note("What was left out is still there. You can try it again.".into()));
    }
    if let Some(file) = confirmed.plan.recovery.as_ref().filter(|_| run.recovery == Some(Progress::Done)) {
        rows.push(Row::Heading("To undo this".into()));
        rows.push(Row::Note(format!("Open the recovery file at {}.", shown.path(&file.path)).into()));
        rows.extend(result.restore.clone().map(Row::Restore));
    }
    rows.push(Row::Heading("What happened".into()));
    rows.extend(steps(confirmed, run));
    rows
}

/// What a file manager is called.
pub(crate) const REVEAL: &str = if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in folder" };

/// What is known about a part, and then where it is.
pub(crate) fn what_is_known(shown: &Shown, part: &Part) -> Option<SharedString> {
    let reasons = match &part.finding {
        Some(Finding::Suggested(reasons) | Finding::YourCall(reasons)) => reasons.as_slice(),
        Some(Finding::GrowsBack) | None => &[],
    };
    let mut known: Vec<_> = reasons.iter().chain(&part.note).map(|known| text::message(known).to_string()).collect();
    let places = text::few(part.paths.iter().map(|path| shown.path(path).to_string()).collect());
    known.extend(Some(places).filter(|places| !places.is_empty()));
    (!known.is_empty()).then(|| known.join(". ").into())
}
