//! What each list says, row by row: all units, an opened unit, a plan, and what became of it.

use std::path::Path;

use gpui_kit::SharedString;

use crate::{
    data::{Confirmed, Contents, Finding, Freed, Part, Progress, Run, RunResult, Step, UnitId},
    shown::{Group, Shown, group_of},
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
    /// A unit, by its position in [`Shown::items`].
    Item(usize, UnitId),
    /// The heading of a group, with its size. `None` if nothing in it has one.
    Group(Group, Option<u64>, CanSelect),
    /// A smaller heading.
    Heading(SharedString),
    /// Text that explains something.
    Note(SharedString),
    /// A part, by its position in the unit.
    Part(usize, SharedString, CanSelect),
    /// Something with a line that explains it, such as a folder that couldn't be read.
    Pair(SharedString, SharedString),
    /// The button that shows a file or folder where it is.
    Reveal,
    Title(SharedString),
    /// A size in large letters and what it means.
    Frees(Freed, SharedString),
    /// The switch for the recovery file.
    Recovery,
    Bullet(SharedString),
    /// Something named below a bullet.
    Named(SharedString),
    Step(usize, Step, Progress),
}

/// Whether anything can be done with a row.
pub(crate) type CanSelect = bool;

/// A row that can be used.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Stop {
    Item(UnitId),
    Group(Group),
    Part(SharedString),
    Reveal,
    Recovery,
}

impl Row {
    pub(crate) fn stop(&self) -> Option<Stop> {
        match self {
            Self::Item(_, id) => Some(Stop::Item(id.clone())),
            Self::Group(group, _, true) => Some(Stop::Group(*group)),
            Self::Part(_, key, true) => Some(Stop::Part(key.clone())),
            Self::Reveal => Some(Stop::Reveal),
            Self::Recovery => Some(Stop::Recovery),
            _ => None,
        }
    }
}

/// The rows of what is open.
pub(crate) fn rows(shown: &Shown, state: &State) -> Vec<Row> {
    let mut items: Vec<usize> = match &state.place {
        Place::Disk => (0..shown.items.len()).collect(),
        Place::Section(key) => {
            shown.section(key).map_or_else(Vec::new, |section| shown.sections[section].items.clone().collect())
        }
        Place::Unit(open) => return unit_rows(shown, open),
    };
    items.sort_by_key(|&item| std::cmp::Reverse(shown.items[item].size));
    items.into_iter().map(|item| Row::Item(item, shown.items[item].id.clone())).collect()
}

fn unit_rows(shown: &Shown, open: &Open) -> Vec<Row> {
    let Some(item) = shown.find(&open.id) else { return Vec::new() };
    let unit = &shown.items[item].unit;
    match &unit.contents {
        Contents::Parts(parts) => part_rows(shown, item, parts, open),
        Contents::File { note, .. } | Contents::Folder { note, .. } => {
            let what = if matches!(unit.contents, Contents::File { .. }) { "file" } else { "folder" };
            let mut rows: Vec<_> = note.iter().cloned().map(Row::Note).collect();
            rows.push(Row::Note(format!("No project, application or cache owns this {what}.").into()));
            rows.extend(unit.place.iter().map(|_| Row::Reveal));
            rows
        }
        Contents::SmallFiles { .. } => vec![Row::Note(
            "Files that no project, application or cache owns. None of them is large, so they are counted together."
                .into(),
        )],
        Contents::Unread { .. } => unread_rows(shown),
    }
}

fn part_rows(shown: &Shown, item: usize, parts: &[Part], open: &Open) -> Vec<Row> {
    let words = &shown.section_of(item).words;
    let groups = [
        (Group::Suggested, words.suggested.clone().unwrap_or_default()),
        (Group::YourCall, words.your_call.clone()),
        (Group::GrowsBack, words.grows_back_when.clone()),
    ];
    let mut rows = Vec::new();
    for (group, why) in groups {
        let of_group: Vec<_> = parts.iter().enumerate().filter(|(_, part)| group_of(part) == group).collect();
        if of_group.is_empty() {
            if group == Group::Suggested && words.suggested.is_some() {
                rows.push(Row::Group(group, None, false));
                rows.push(Row::Note("Nothing is suggested here.".into()));
            }
            continue;
        }
        let sizes: Vec<u64> = of_group.iter().filter_map(|(_, part)| part.size).collect();
        // Selecting everything at once is for what comes back or is finished. The rest needs a look at each.
        let can_select_all = group != Group::YourCall && !open.group(shown, group).is_empty();
        rows.push(Row::Group(group, (!sizes.is_empty()).then(|| sizes.iter().sum()), can_select_all));
        rows.push(Row::Note(why));
        let has_headings = of_group.iter().any(|(_, part)| part.heading != of_group[0].1.heading);
        let mut heading = None;
        for (at, part) in of_group {
            if has_headings && heading != Some(&part.heading) {
                rows.push(Row::Heading(part.heading.clone()));
                heading = Some(&part.heading);
            }
            rows.push(Row::Part(at, part.key.clone(), open.selectable.contains(&part.key)));
        }
    }
    let stays: Vec<String> = parts
        .iter()
        .filter(|part| group_of(part) == Group::Stays)
        .map(|part| {
            format!(
                "{}{}",
                text::name(&part.name),
                part.size.map_or(String::new(), |size| format!(" {}", text::size(size)))
            )
        })
        .collect();
    if !stays.is_empty() {
        rows.push(Row::Note(format!("The rest stays: {}.", text::join(stays)).into()));
    }
    rows
}

fn unread_rows(shown: &Shown) -> Vec<Row> {
    let mut rows = vec![Row::Note(
        "This is what the app couldn't look into, together with what the file system keeps for itself. It isn't free, \
         and nothing here can be removed with this app."
            .into(),
    )];
    let folders = &shown.disk.unreadable;
    if !folders.is_empty() {
        rows.push(Row::Heading("Folders".into()));
        rows.extend(folders.iter().map(|folder| Row::Pair(shown.path(&folder.path), text::name(&folder.reason))));
    }
    let warnings = &shown.disk.warnings;
    if !warnings.is_empty() {
        rows.push(Row::Heading("About this scan".into()));
        rows.extend(warnings.iter().map(|warning| match &warning.path {
            Some(path) => Row::Pair(shown.path(path), text::name(&warning.message)),
            None => Row::Note(text::name(&warning.message)),
        }));
    }
    rows
}

/// The rows of a plan, or of what became of it.
pub(crate) fn dialog_rows(shown: &Shown, state: &State) -> Vec<Row> {
    let Some(open) = state.open() else { return Vec::new() };
    match &open.stage {
        Stage::Choosing => Vec::new(),
        Stage::Preparing(request) => {
            vec![
                Row::Title(format!("{}?", request.action.name).into()),
                Row::Note("Working out the exact steps.".into()),
            ]
        }
        Stage::Confirming(confirmed) => plan_rows(shown, confirmed),
        Stage::Running(confirmed, run) => {
            let mut rows = vec![Row::Title(confirmed.request.action.name.clone())];
            rows.extend(step_rows(run));
            rows
        }
        Stage::Finished(run, result) => result_rows(shown, run, result),
    }
}

fn plan_rows(shown: &Shown, confirmed: &Confirmed) -> Vec<Row> {
    let Confirmed { request, plan, write_recovery } = confirmed;
    let free = shown.disk.free;
    let up_to = if plan.frees.at_least < plan.frees.at_most { "up to " } else { "" };
    let after = text::size(free + plan.frees.at_most);
    let mut rows = vec![
        Row::Title(format!("{}?", request.action.name).into()),
        Row::Frees(plan.frees, format!("freed. Free space goes from {} to {up_to}{after}.", text::size(free)).into()),
    ];
    if plan.frees.at_least < plan.frees.at_most {
        let least = text::size(plan.frees.at_least);
        rows.push(Row::Note(format!("At least {least}. Something else may use the rest too.").into()));
    }
    rows.extend(plan.recovery.iter().map(|_| Row::Recovery));

    rows.push(Row::Heading("What can't be undone".into()));
    let losses: Vec<_> = plan.losses.iter().filter(|loss| !(loss.recoverable && *write_recovery)).collect();
    if losses.is_empty() {
        let nothing = if *write_recovery {
            "Nothing. The recovery file can bring all of it back."
        } else {
            "Nothing here is work that exists only on this disk."
        };
        rows.push(Row::Bullet(nothing.into()));
    }
    for loss in losses {
        rows.push(Row::Bullet(text::name(&loss.what)));
        rows.extend(loss.names.iter().map(|name| Row::Named(text::name(name))));
    }
    rows.extend(step_rows(&confirmed.start()));
    rows
}

/// The heading of the steps to come, and the steps.
fn step_rows(run: &Run) -> Vec<Row> {
    let heading = match run.steps.len() {
        1 => "The one step".to_owned(),
        count => format!("All {} steps", text::grouped(count)),
    };
    std::iter::once(Row::Heading(heading.into())).chain(steps(run)).collect()
}

fn steps(run: &Run) -> impl Iterator<Item = Row> {
    let steps = run.steps.iter().enumerate();
    steps.map(|(at, (step, progress))| Row::Step(at, step.clone(), progress.clone()))
}

fn result_rows(shown: &Shown, run: &Run, result: &RunResult) -> Vec<Row> {
    let undone = run.steps.iter().filter(|(_, progress)| *progress != Progress::Done).count();
    let title = match undone {
        0 => "Done".to_owned(),
        _ if undone == run.steps.len() => "Nothing was removed".to_owned(),
        1 => "Done, except for 1 step".to_owned(),
        _ => format!("Done, except for {} steps", text::grouped(undone)),
    };
    let free = text::size(shown.disk.free);
    let mut rows =
        vec![Row::Title(title.into()), Row::Frees(result.freed, format!("freed. You now have {free} free.").into())];
    if undone > 0 {
        rows.push(Row::Note("What was left out is still there. You can try it again.".into()));
    }
    if let Some(recovery) = &result.recovery {
        rows.push(Row::Heading("To undo this".into()));
        rows.push(Row::Note(format!("Open the recovery file at {}.", shown.path(recovery)).into()));
    }
    rows.push(Row::Heading("What happened".into()));
    rows.extend(steps(run));
    rows
}

/// What a file manager is called.
pub(crate) const REVEAL: &str = if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in folder" };

/// Where the opened unit is, and what the user would go to look at.
pub(crate) fn place<'a>(shown: &'a Shown, open: &Open) -> Option<&'a Path> {
    shown.items[shown.find(&open.id)?].unit.place.as_deref()
}

/// What is known about a part, on one line.
pub(crate) fn what_is_known(shown: &Shown, part: &Part) -> Option<SharedString> {
    let mut known: Vec<String> = match &part.finding {
        Some(Finding::Suggested(reasons) | Finding::YourCall(reasons)) => {
            reasons.iter().map(|reason| text::name(reason).to_string()).collect()
        }
        Some(Finding::GrowsBack) | None => match part.paths.as_slice() {
            [] => Vec::new(),
            [path] => vec![format!("In {}", shown.path(path))],
            [path, more @ ..] => vec![format!("In {} and {} more", shown.path(path), more.len())],
        },
    };
    known.extend(part.note.iter().map(ToString::to_string));
    (!known.is_empty()).then(|| known.join(". ").into())
}
