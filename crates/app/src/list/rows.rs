//! What the list says, row by row.

use std::{cmp::Reverse, time::SystemTime};

use jiff::{Timestamp, tz::TimeZone};
use reclaim_core::{Finding, FoundUnit, Noun, Part, Round, Scan, amount, text};

/// One row. Its size is on the left, and the lines are below its title.
pub(super) struct Row {
    pub(super) key: Key,
    pub(super) size: Option<u64>,
    pub(super) title: String,
    pub(super) lines: Vec<String>,
    pub(super) is_heading: bool,
}

/// Says which row it is, in every scan.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Key {
    /// The name of the kind, and the key of the unit. This row opens it.
    Unit(String, String),
    LargeFolder(String),
    LargeFile(String),
    Part(String),
    /// A row about the disk or the scan.
    About(String),
}

impl Row {
    fn new(key: Key, size: Option<u64>, title: String, lines: Vec<String>) -> Self {
        Self { key, size, title, lines, is_heading: false }
    }

    fn about(size: Option<u64>, title: &str, line: &str) -> Self {
        let lines = [line].into_iter().filter(|line| !line.is_empty()).map(str::to_owned).collect();
        Self::new(Key::About(title.to_owned()), size, title.to_owned(), lines)
    }

    fn heading(size: Option<u64>, title: &str, lines: Vec<String>) -> Self {
        Self { is_heading: true, ..Self::new(Key::About(title.to_owned()), size, title.to_owned(), lines) }
    }

    pub(super) fn opens(&self) -> bool {
        matches!(self.key, Key::Unit(..))
    }
}

pub(super) fn of_disk(scan: &Scan) -> Vec<Row> {
    let sizes = scan.sizes();
    let unit = |found: &FoundUnit| {
        let at = |place| format!("{} at {}", capitalized(&found.words.unit.one), text(place));
        let line = found.unit.place.as_deref().map_or_else(|| found.kind.clone(), at);
        let key = Key::Unit(found.kind.clone(), found.unit.key.clone());
        Row::new(key, Some(found.size(&sizes)), found.unit.name.clone(), vec![line])
    };
    let mut rows: Vec<_> = scan.units.iter().map(unit).collect();
    rows.extend(scan.large_folders.iter().map(|folder| {
        let inside = folder.units_inside.iter().map(|unit| scan.units[*unit].unit.name.clone());
        let inside = Some(some(inside.collect())).filter(|names| !names.is_empty());
        let line = inside.map_or_else(|| "Large folder".to_owned(), |names| format!("Large folder around {names}"));
        let key = Key::LargeFolder(folder.key.clone());
        Row::new(key, Some(sizes[folder.holder]), text(&folder.path), vec![line])
    }));
    rows.extend(scan.large_files_by_size(&sizes).into_iter().map(|file| {
        let path = text(&file.path);
        Row::new(Key::LargeFile(path.clone()), Some(sizes[file.holder]), path, vec!["Large file".to_owned()])
    }));
    rows.sort_by_key(|row| Reverse(row.size));

    let rest = if scan.is_whole_disk {
        "Couldn't be read, is on another volume, or is used by the file system"
    } else {
        "Is outside of the folder that was scanned, couldn't be read, or is used by the file system"
    };
    rows.push(Row::about(Some(scan.everything_else()), "Everything else", "Files that nothing above owns"));
    rows.push(Row::about(Some(scan.space.free), "Free space", ""));
    rows.push(Row::about(Some(scan.remainder()), "The rest of the disk", rest));
    if scan.excess() > 0 {
        let why = "The rows above add up to so much more than the disk has. Something was counted twice or changed";
        rows.push(Row::about(Some(scan.excess()), "Too much", why));
    }
    rows.push(Row::about(Some(scan.space.size), "Size of the disk", ""));
    rows.extend(about_scan(scan));
    rows
}

/// What the user should know about a scan that did finish.
fn about_scan(scan: &Scan) -> Vec<Row> {
    let mut rows = Vec::new();
    if scan.unasked.files > 0 {
        let files = Noun::new("file", "files").count(usize::try_from(scan.unasked.files).unwrap_or(usize::MAX));
        let bytes = amount(scan.unasked.bytes, Round::Up);
        let effect = format!(
            "Counted in full. Up to {bytes} may be counted twice, and what couldn't be read may be larger than shown by up to as much"
        );
        rows.push(Row::about(None, &format!("{files} couldn't be checked for space shared with others"), &effect));
    }
    let mut add = |title: &str, about: Vec<Row>| {
        if !about.is_empty() {
            rows.push(Row::heading(None, title, Vec::new()));
            rows.extend(about);
        }
    };
    let unreadable = scan.unreadable.iter().map(|folder| {
        let path = text(&folder.path);
        Row::new(Key::About(format!("unreadable {path}")), None, path, vec![folder.reason.clone()])
    });
    add("Couldn't be read", unreadable.collect());
    let warnings = scan.warnings.iter().enumerate().map(|(at, warning)| {
        let place = warning.path.iter().map(|path| text(path)).collect();
        Row::new(Key::About(format!("warning {at}")), None, warning.message.clone(), place)
    });
    add("Warnings", warnings.collect());
    rows
}

pub(super) fn of_unit(found: &FoundUnit, scan: &Scan) -> Vec<Row> {
    let sizes = scan.sizes();
    let mut parts: Vec<_> = found.unit.parts.iter().zip(found.holders()).collect();
    // A branch claims nothing, so it has no size.
    let size = |part: &Part, holder: usize| (!part.paths.is_empty()).then(|| sizes[holder]);
    parts.sort_by_key(|(part, holder)| Reverse(size(part, *holder)));

    let place = found.unit.place.iter().map(|place| text(place));
    let mut rows = vec![Row::heading(Some(found.size(&sizes)), &found.unit.name, place.collect())];
    let words = &found.words;
    type Is = fn(&Option<Finding>) -> bool;
    let groups: [(&str, Option<&str>, Is); 4] = [
        ("Suggested", words.suggested, |finding| matches!(finding, Some(Finding::Suggested(_)))),
        (words.grows_back, Some(words.grows_back_when), |finding| matches!(finding, Some(Finding::GrowsBack))),
        ("Your call", Some(words.your_call), |finding| matches!(finding, Some(Finding::YourCall(_)))),
        ("The rest", None, Option::is_none),
    ];
    for (title, meaning, is_in) in groups {
        let of_group: Vec<_> = parts.iter().filter(|(part, _)| is_in(&part.finding)).collect();
        if of_group.is_empty() {
            continue;
        }
        let known = of_group.iter().filter_map(|(part, holder)| size(part, *holder));
        let lines = [count(of_group.iter().map(|(part, _)| &part.what))].into_iter().chain(meaning.map(str::to_owned));
        rows.push(Row::heading(known.reduce(|a, b| a + b), title, lines.collect()));
        rows.extend(of_group.into_iter().map(|(part, holder)| part_row(part, size(part, *holder))));
    }
    // A unit can be called like one of its groups.
    rows[0].key = Key::About(String::new());
    rows
}

fn part_row(part: &Part, size: Option<u64>) -> Row {
    let paths = Some(some(part.paths.iter().map(|path| text(path)).collect())).filter(|paths| !paths.is_empty());
    let reasons = match &part.finding {
        Some(Finding::Suggested(reasons) | Finding::YourCall(reasons)) => reasons.as_slice(),
        _ => &[],
    };
    let used = part.last_used.and_then(|time| date(time, "%-d %B %Y")).map(|day| format!("Last used on {day}"));
    let lines = paths.into_iter().chain(reasons.iter().cloned()).chain(used).collect();
    Row::new(Key::Part(part.key.clone()), size, part.title(), lines)
}

/// How many there are of each, such as "3 worktrees and 1 branch".
fn count<'a>(all: impl Iterator<Item = &'a Noun>) -> String {
    let mut counts: Vec<(&Noun, usize)> = Vec::new();
    for noun in all {
        match counts.iter_mut().find(|(other, _)| *other == noun) {
            Some((_, count)) => *count += 1,
            None => counts.push((noun, 1)),
        }
    }
    join(counts.into_iter().map(|(noun, count)| noun.count(count)).collect())
}

/// The first few, and how many more there are.
fn some(mut all: Vec<String>) -> String {
    const FEW: usize = 3;
    if all.len() > FEW + 1 {
        let left = all.split_off(FEW).len();
        all.push(format!("{left} more"));
    }
    join(all)
}

/// "a", "a and b", or "a, b and c".
fn join(mut words: Vec<String>) -> String {
    let last = words.pop().unwrap_or_default();
    if words.is_empty() { last } else { format!("{} and {last}", words.join(", ")) }
}

fn capitalized(word: &str) -> String {
    let mut characters = word.chars();
    characters.next().map(|first| first.to_uppercase().chain(characters).collect()).unwrap_or_default()
}

/// A time where the user is. A file can say that it is from a time that no calendar has, and then this says nothing.
pub(super) fn date(time: SystemTime, format: &str) -> Option<String> {
    Timestamp::try_from(time).ok()?.to_zoned_datetime(TimeZone::system()).strftime(format).to_string().into()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use reclaim_core::{Frees, Held, LargeFile, LargeFolder, Rank, Space, Unasked, Unit, Unreadable, Warning, Words};

    use super::*;

    const MB: u64 = 1_000_000;

    /// A project whose parts have the numbers 0 to 5, a large folder around it, and a large file.
    fn scan() -> Scan {
        let part = |key: &str, what, paths: &[&str], finding| Part {
            key: key.to_owned(),
            name: key.to_owned(),
            what,
            evidence: None,
            rank: Rank::Project,
            paths: paths.iter().map(PathBuf::from).collect(),
            last_used: None,
            finding,
        };
        let (tree, branch) = (Noun::new("tree", "trees"), Noun::new("branch", "branches"));
        let suggested = || Some(Finding::Suggested(vec!["It is merged".to_owned()]));
        let parts = vec![
            part("main", tree.clone(), &["/a"], None),
            part("small", tree.clone(), &["/s"], suggested()),
            part("old", branch.clone(), &[], suggested()),
            part("large", tree, &["/l"], suggested()),
            part("build", Noun::new("build", "builds"), &["/1", "/2", "/3", "/4", "/5"], Some(Finding::GrowsBack)),
            part("new", branch, &[], Some(Finding::YourCall(vec!["It isn't merged".to_owned()]))),
        ];
        let words = Words {
            unit: Noun::new("project", "projects"),
            suggested: Some("Done."),
            your_call: "Not sure.",
            grows_back: "Made",
            grows_back_when: "Later.",
            ..Words::default()
        };
        let unit = Unit { key: "app".to_owned(), name: "app".to_owned(), place: Some("/a".into()), parts };
        let held = |holder, megabytes| Held { holders: vec![holder], frees: Frees::Always, bytes: megabytes * MB };
        Scan {
            root: "/".into(),
            is_whole_disk: true,
            space: Space { size: 9_000 * MB, free: 1_000 * MB },
            units: vec![FoundUnit { kind: "Projects".to_owned(), words, can_be_cleared: true, unit, first: 0 }],
            large_folders: vec![LargeFolder {
                key: "/a/b".to_owned(),
                path: "/a/b".into(),
                holder: 6,
                units_inside: vec![0],
            }],
            large_files: vec![LargeFile { path: "/film".into(), holder: 7 }],
            held: [(0, 10), (1, 20), (3, 30), (4, 40), (6, 2_000), (7, 1_500)].map(|(at, size)| held(at, size)).into(),
            unreadable: vec![Unreadable { path: "/root".into(), reason: "permission denied".to_owned() }],
            unasked: Unasked { files: 1, bytes: 1_010_000 },
            warnings: vec![Warning { path: Some("/a".into()), message: "Look at this".to_owned() }],
        }
    }

    fn say(rows: &[Row]) -> Vec<String> {
        let size = |row: &Row| row.size.map(|size| format!("{} ", size / MB)).unwrap_or_default();
        rows.iter().map(|row| [vec![size(row) + &row.title], row.lines.clone()].concat().join(" | ")).collect()
    }

    #[test]
    fn the_disk_has_everything_by_size_and_then_the_rest() {
        let expected = [
            "2000 /a/b | Large folder around app",
            "1500 /film | Large file",
            "100 app | Project at /a",
            "0 Everything else | Files that nothing above owns",
            "1000 Free space",
            "4400 The rest of the disk | Couldn't be read, is on another volume, or is used by the file system",
            "9000 Size of the disk",
            "1 file couldn't be checked for space shared with others | Counted in full. Up to 1.1 MB may be counted \
             twice, and what couldn't be read may be larger than shown by up to as much",
            "Couldn't be read",
            "/root | permission denied",
            "Warnings",
            "Look at this | /a",
        ];
        assert_eq!(say(&of_disk(&scan())), expected);
    }

    #[test]
    fn a_folder_is_not_a_disk_that_could_not_be_read() {
        let mut scan = scan();
        scan.is_whole_disk = false;
        assert!(say(&of_disk(&scan))[5].starts_with("4400 The rest of the disk | Is outside of the folder"));
    }

    #[test]
    fn rows_that_add_up_to_too_much_say_by_how_much() {
        let mut scan = scan();
        scan.space.free = 6_000 * MB;
        let rows = say(&of_disk(&scan));
        assert!(rows[5].starts_with("0 The rest of the disk") && rows[6].starts_with("600 Too much | "), "{rows:?}");
    }

    #[test]
    fn a_unit_keeps_apart_what_is_suggested_what_grows_back_and_what_is_your_call() {
        let scan = scan();
        let expected = [
            "100 app | /a",
            "50 Suggested | 2 trees and 1 branch | Done.",
            "30 large | /l | It is merged",
            "20 small | /s | It is merged",
            "old | It is merged",
            "40 Made | 1 build | Later.",
            "40 build | /1, /2, /3 and 2 more",
            "Your call | 1 branch | Not sure.",
            "new | It isn't merged",
            "10 The rest | 1 tree",
            "10 main | /a",
        ];
        assert_eq!(say(&of_unit(&scan.units[0], &scan)), expected);
    }

    #[test]
    fn each_row_has_a_key_of_its_own() {
        let mut scan = scan();
        // The names of a unit and its parts come from the disk.
        "Suggested".clone_into(&mut scan.units[0].unit.name);
        for rows in [of_disk(&scan), of_unit(&scan.units[0], &scan)] {
            assert!((0..rows.len()).all(|at| rows[..at].iter().all(|row| row.key != rows[at].key)));
        }
    }

    #[test]
    fn a_time_without_a_date_is_left_out() {
        let day = |seconds| std::time::Duration::from_secs(seconds);
        assert!(date(SystemTime::UNIX_EPOCH - day(400 * 86_400), "%Y").is_some_and(|year| year == "1968"));
        assert_eq!(SystemTime::UNIX_EPOCH.checked_add(day(1 << 60)).and_then(|time| date(time, "%Y")), None);
    }
}
