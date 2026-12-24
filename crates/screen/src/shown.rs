//! A disk, arranged for the ring and the list.

use std::{
    cmp::Reverse,
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use gpui_kit::SharedString;

use crate::{
    data::{BIGGEST, Contents, Disk, Finding, Hue, Part, Section, Target, Unit, UnitId, Warning, Words},
    text,
};

/// A disk whose sections and units add up to its size, with the biggest unit of each section first.
pub(crate) struct Shown {
    /// Different for each one, to tell newer data from the same.
    pub version: u64,
    pub disk: Disk,
    pub sections: Vec<Stretch>,
    /// Every unit, in the order of the ring.
    pub items: Vec<Item>,
    /// What the whole ring stands for. It is the size of the disk, unless the files add up to more than that. For one
    /// folder it is what that has.
    pub total: u64,
    index: HashMap<UnitId, usize>,
}

/// One section of the ring.
pub(crate) struct Stretch {
    pub key: SharedString,
    pub name: SharedString,
    /// `None` for what couldn't be read. It isn't a kind of anything, so it has no color.
    pub hue: Option<Hue>,
    pub words: Words,
    pub size: u64,
    /// Its units in [`Shown::items`].
    pub items: Range<usize>,
}

/// One unit, with what every place that shows it needs.
pub(crate) struct Item {
    pub id: UnitId,
    /// `None` for what couldn't be read.
    pub unit: Option<Unit>,
    pub name: SharedString,
    pub section: usize,
    pub size: u64,
    /// The third line of its bubble: how much of it is suggested, or where a large file or folder is.
    pub line: Option<SharedString>,
    /// How much of it is suggested, such as "3.6 GB suggested".
    pub suggested: Option<SharedString>,
    /// What it is and where, such as "project at ~/code/atlas". A color alone doesn't tell everybody, and names repeat.
    /// `None` for what couldn't be read.
    pub what: Option<SharedString>,
    /// Whether it has a bubble and a row. Notes about a scan can be opened without taking any space.
    pub is_listed: bool,
}

impl Item {
    pub(crate) fn parts(&self) -> &[Part] {
        self.unit.as_ref().map_or(&[], Unit::parts)
    }

    pub(crate) fn place(&self) -> Option<&Path> {
        self.unit.as_ref()?.place.as_deref()
    }

    /// Identifies its bubble and its row. No key has this character, so no two of them make the same name.
    pub(crate) fn element(&self) -> SharedString {
        format!("{}\0{}", self.id.section, self.id.unit).into()
    }

    /// Everything about it in a few words, such as "atlas, 28.6 GB, 3.6 GB suggested, project at ~/code/atlas".
    pub(crate) fn says(&self) -> String {
        let about = self.about().map_or_else(String::new, |about| format!(", {about}"));
        format!("{}, {}{about}", self.name, text::size(self.size))
    }

    /// The line below its name in a list.
    pub(crate) fn about(&self) -> Option<String> {
        let about: Vec<_> = self.suggested.iter().chain(&self.what).map(ToString::to_string).collect();
        (!about.is_empty()).then(|| about.join(", "))
    }

    /// Whether an action can be for all of it at once.
    pub(crate) fn is_folder(&self) -> bool {
        matches!(self.unit, Some(Unit { contents: Contents::Folder { .. }, .. }))
    }
}

/// The key of what couldn't be read. Keys of the app don't have this character.
const UNREAD: &str = "\0unread";

impl Shown {
    pub(crate) fn new(mut disk: Disk) -> Self {
        let has_true_size = disk.size <= BIGGEST;
        limit(&mut disk);
        let sections = std::mem::take(&mut disk.sections);
        let known: u64 = sections.iter().flat_map(|section| &section.units).map(Unit::size).sum();
        let unread = disk.size.saturating_sub(disk.free).saturating_sub(known);
        let total = known + unread + disk.free;
        // Nobody knows how big a folder should be, so what is found in it can't be too little or too much.
        let (unread, total) = if disk.is_whole_disk { (unread, total) } else { (0, known) };
        if disk.is_whole_disk && total > disk.size && has_true_size {
            let more = text::size(total - disk.size);
            let message = format!(
                "The files and the free space add up to {more} more than the size of the disk. Something was counted \
                 twice, or changed during the scan. Percentages are still shares of the disk, but the slices of the \
                 ring are a bit too small."
            );
            disk.warnings.push(Warning { path: None, message: message.into() });
        }

        let names = names(&disk.home, &sections);
        static VERSIONS: AtomicU64 = AtomicU64::new(0);
        let version = VERSIONS.fetch_add(1, Ordering::Relaxed);
        let mut shown = Self { version, disk, sections: Vec::new(), items: Vec::new(), total, index: HashMap::new() };
        for section in sections {
            shown.add(section, &names);
        }
        // What the scan has to say is told there too.
        if unread > 0 || !shown.disk.unreadable.is_empty() || !shown.disk.warnings.is_empty() {
            shown.add_unread(unread);
        }
        shown
    }

    fn add(&mut self, section: Section, names: &HashMap<PathBuf, SharedString>) {
        let start = self.items.len();
        let mut units: Vec<_> = section.units.into_iter().map(|unit| (unit.size(), unit)).collect();
        units.sort_by(|(a_size, a), (b_size, b)| (Reverse(a_size), &a.key).cmp(&(Reverse(b_size), &b.key)));
        let size = units.iter().map(|(size, _)| *size).sum();
        for (size, mut unit) in units {
            if let Contents::Parts(parts) = &mut unit.contents {
                arrange(parts);
            }
            let place = unit.place.as_ref().map(|place| self.path(place));
            let what = match (&unit.contents, &place) {
                (Contents::File { .. }, Some(place)) => format!("large file at {place}"),
                (Contents::Folder { .. }, Some(place)) => format!("large folder at {place}"),
                (Contents::Parts(_), Some(place)) => format!("{} at {place}", section.words.unit.one),
                _ => section.name.to_string(),
            };
            let suggested = Some(unit.suggested()).filter(|suggested| *suggested > 0);
            let suggested =
                suggested.map(|suggested| SharedString::from(format!("{} suggested", text::size(suggested))));
            let line = if is_loose(&unit) { place } else { suggested.clone() };
            let name = unit.place.as_ref().filter(|_| is_loose(&unit)).and_then(|place| names.get(place).cloned());
            self.push(Item {
                id: UnitId { section: section.key.clone(), unit: unit.key.clone() },
                name: name.unwrap_or_else(|| text::name(&unit.name)),
                unit: Some(unit),
                section: self.sections.len(),
                size,
                line,
                suggested,
                what: Some(what.into()),
                is_listed: true,
            });
        }
        self.sections.push(Stretch {
            key: section.key,
            name: section.name,
            hue: Some(section.hue),
            words: section.words,
            size,
            items: start..self.items.len(),
        });
    }

    fn add_unread(&mut self, size: u64) {
        let is_listed = size > 0;
        let name: SharedString = if is_listed { "Couldn't be read" } else { "About this scan" }.into();
        let start = self.items.len();
        self.push(Item {
            id: UnitId { section: UNREAD.into(), unit: UNREAD.into() },
            name: name.clone(),
            unit: None,
            section: self.sections.len(),
            size,
            line: None,
            suggested: None,
            what: None,
            is_listed,
        });
        let items = start..self.items.len();
        self.sections.push(Stretch { key: UNREAD.into(), name, hue: None, words: Words::default(), size, items });
    }

    fn push(&mut self, item: Item) {
        self.index.insert(item.id.clone(), self.items.len());
        self.items.push(item);
    }

    pub(crate) fn path(&self, path: &Path) -> SharedString {
        text::path(path, &self.disk.home)
    }

    pub(crate) fn target(&self, target: &Target) -> SharedString {
        match target {
            Target::Path(path) => self.path(path),
            Target::Named(name) => text::name(name),
        }
    }

    pub(crate) fn find(&self, id: &UnitId) -> Option<usize> {
        self.index.get(id).copied()
    }

    pub(crate) fn item(&self, id: &UnitId) -> Option<&Item> {
        self.find(id).map(|item| &self.items[item])
    }

    pub(crate) fn section(&self, key: &str) -> Option<usize> {
        self.sections.iter().position(|section| section.key == key)
    }

    pub(crate) fn section_of(&self, item: &Item) -> &Stretch {
        &self.sections[item.section]
    }

    /// How many things there are to know about the scan that nothing else on the first screen leads to.
    pub(crate) fn notes(&self) -> usize {
        let has_folders = !self.disk.unreadable.is_empty() && self.unread().is_some_and(|unread| !unread.is_listed);
        self.disk.warnings.len() + usize::from(has_folders)
    }

    /// What couldn't be read, or what the scan has to say.
    pub(crate) fn unread(&self) -> Option<&Item> {
        self.items.last().filter(|item| item.unit.is_none())
    }

    /// A share of the disk, or of the folder.
    pub(crate) fn share(&self, bytes: u64) -> String {
        text::share(bytes, if self.disk.is_whole_disk { self.disk.size } else { self.total })
    }

    /// What shares are of.
    pub(crate) fn whole(&self) -> &'static str {
        if self.disk.is_whole_disk { "disk" } else { "folder" }
    }

    /// The part of the ring that is free, from 0 to 1. `None` for one folder, because no part of the disk is its own.
    pub(crate) fn free_share(&self) -> Option<f32> {
        self.disk.is_whole_disk.then(|| (self.disk.free as f64 / self.total.max(1) as f64) as f32)
    }

    /// What is on the disk, without the free space.
    pub(crate) fn used(&self) -> u64 {
        self.sections.iter().map(|section| section.size).sum()
    }
}

/// Makes sizes that can't be true small enough to add up, see [`crate::data`]. After this, no sum of them is too big.
fn limit(disk: &mut Disk) {
    let mut left = u64::MAX;
    let mut cut = |size: &mut u64| {
        *size = (*size).min(BIGGEST).min(left);
        left -= *size;
    };
    cut(&mut disk.size);
    cut(&mut disk.free);
    for unit in disk.sections.iter_mut().flat_map(|section| &mut section.units) {
        match &mut unit.contents {
            Contents::Parts(parts) => parts.iter_mut().filter_map(|part| part.size.as_mut()).for_each(&mut cut),
            Contents::File { size, .. } | Contents::Folder { size, .. } | Contents::SmallFiles { size } => cut(size),
        }
    }
}

/// Whether it is a large file or folder that no kind claims.
fn is_loose(unit: &Unit) -> bool {
    matches!(unit.contents, Contents::File { .. } | Contents::Folder { .. })
}

/// The names of large files and folders. A name that is short, or that another one has too, says little. It then
/// starts with the folder it is in, such as `tests/out`, and with more of them until no two are the same.
fn names(home: &Path, sections: &[Section]) -> HashMap<PathBuf, SharedString> {
    let units = sections.iter().flat_map(|section| &section.units).filter(|unit| is_loose(unit));
    let places = units.filter_map(|unit| unit.place.clone());
    let mut left: Vec<_> = places.map(|place| (text::path(&place, home), place)).collect();
    let mut names = HashMap::new();
    for folders in 0.. {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for (path, _) in &left {
            *counts.entry(end(path, folders)).or_default() += 1;
        }
        let says_enough = |path: &SharedString| {
            let name = end(path, folders);
            let is_whole = name.len() == path.len();
            is_whole || (counts[name] == 1 && (folders > 0 || !says_little(name)))
        };
        let (done, rest): (Vec<_>, Vec<_>) = left.iter().cloned().partition(|(path, _)| says_enough(path));
        names.extend(done.into_iter().map(|(path, place)| (place, text::from_the_left(end(&path, folders)))));
        left = rest;
        if left.is_empty() {
            break;
        }
    }
    names
}

/// The last name of a path with this many of the folders around it.
fn end(path: &str, folders: usize) -> &str {
    let start = path.rmatch_indices('/').nth(folders).map_or(0, |(at, _)| at + 1);
    &path[start..]
}

/// Whether a name alone doesn't tell what something is, such as `out` or `20261224`.
fn says_little(name: &str) -> bool {
    name.chars().count() < 5 || name.chars().all(char::is_numeric)
}

impl Stretch {
    /// Whether there is anything to look inside for. What couldn't be read opens its only unit instead.
    pub(crate) fn is_kind(&self) -> bool {
        self.hue.is_some()
    }
}

/// The groups of an opened unit, in the order they are listed and have on the ring. What is in none of them stays.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) enum Group {
    Suggested,
    YourCall,
    GrowsBack,
}

pub(crate) fn group_of(part: &Part) -> Option<Group> {
    Some(match part.finding.as_ref()? {
        Finding::Suggested(_) => Group::Suggested,
        Finding::YourCall(_) => Group::YourCall,
        Finding::GrowsBack => Group::GrowsBack,
    })
}

/// Sorts parts by group, then puts those with the same heading together, then the biggest first.
fn arrange(parts: &mut [Part]) {
    parts.sort_by_key(|part| Reverse(part.size));
    let mut headings: Vec<SharedString> = Vec::new();
    for part in parts.iter() {
        if !headings.contains(&part.heading) {
            headings.push(part.heading.clone());
        }
    }
    parts.sort_by_key(|part| {
        let group = group_of(part);
        (group.is_none(), group, headings.iter().position(|heading| *heading == part.heading))
    });
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a failed step must stop the test")]
pub(crate) mod tests {
    use super::*;
    use crate::data::Noun;

    fn file(name: &str, size: u64) -> Unit {
        let name = SharedString::from(name.to_owned());
        Unit { key: name.clone(), name, place: None, contents: Contents::File { size, note: None } }
    }

    /// A part that only has a size and maybe a finding.
    pub(crate) fn part(key: &'static str, size: u64, finding: Option<Finding>) -> Part {
        Part {
            key: key.into(),
            name: key.into(),
            what: Noun::default(),
            heading: SharedString::default(),
            size: Some(size),
            finding,
            note: None,
            paths: Vec::new(),
        }
    }

    pub(crate) fn disk(size: u64, free: u64, sections: &[&[u64]]) -> Disk {
        let section = |(at, sizes): (usize, &&[u64])| Section {
            key: format!("section {at}").into(),
            name: format!("Section {at}").into(),
            hue: Hue::Blue,
            words: Words::default(),
            units: sizes.iter().enumerate().map(|(at, size)| file(&format!("unit {at}"), *size)).collect(),
        };
        Disk {
            name: "This laptop".into(),
            is_whole_disk: true,
            size,
            free,
            sections: sections.iter().enumerate().map(section).collect(),
            unreadable: Vec::new(),
            warnings: Vec::new(),
            home: "/home/me".into(),
        }
    }

    #[test]
    fn everything_adds_up_to_the_disk() {
        let shown = Shown::new(disk(1_000, 300, &[&[100, 200], &[50]]));
        assert_eq!(shown.used() + shown.disk.free, 1_000);
        assert_eq!(shown.total, 1_000);
        let unread = shown.sections.last().unwrap();
        assert_eq!((unread.size, unread.is_kind()), (350, false));
        assert_eq!(shown.items[0].size, 200, "the biggest comes first");
    }

    #[test]
    fn nothing_is_unread_when_the_files_fill_the_disk() {
        assert!(Shown::new(disk(350, 0, &[&[100, 200], &[50]])).unread().is_none());
    }

    #[test]
    fn files_that_add_up_to_more_than_the_disk_keep_their_share_and_say_so() {
        let shown = Shown::new(disk(1_000, 300, &[&[900]]));
        assert_eq!(shown.total, 1_200, "the ring has room for all of it");
        assert_eq!(shown.share(900), "90%");
        assert!(shown.disk.warnings[0].message.contains(" add up to 200 B more than "), "{:?}", shown.disk.warnings);
        let about = shown.unread().unwrap();
        assert_eq!((about.name.as_ref(), about.is_listed), ("About this scan", false));
    }

    #[test]
    fn a_folder_is_the_whole_ring_and_nothing_is_said_about_the_rest_of_the_disk() {
        let shown = Shown::new(Disk { is_whole_disk: false, ..disk(1_000, 300, &[&[100, 200], &[50]]) });
        assert_eq!((shown.used(), shown.total, shown.free_share()), (350, 350, None));
        assert_eq!((shown.share(200), shown.whole()), ("57%".to_owned(), "folder"));
        assert!(shown.unread().is_none());
        // It can have more than fits on the disk, when copies share their space and nothing says so.
        let shown = Shown::new(Disk { is_whole_disk: false, ..disk(1_000, 300, &[&[900]]) });
        assert!(shown.disk.warnings.is_empty() && shown.unread().is_none());
    }

    #[test]
    fn numbers_that_make_no_sense_are_cut_and_told() {
        let shown = Shown::new(disk(1_000, u64::MAX, &[&[u64::MAX, u64::MAX, 1]]));
        assert_eq!((shown.used(), shown.total), (2 * BIGGEST + 1, 3 * BIGGEST + 1));
        assert_eq!(shown.disk.warnings.len(), 1);
    }

    #[test]
    fn no_sum_is_too_big_however_many_sizes_there_are() {
        // Each size is allowed, and together they need 65 bits.
        let units = [BIGGEST; 1 << 14];
        let shown = Shown::new(disk(BIGGEST, 0, &[&units]));
        assert_eq!((shown.used(), shown.total), (u64::MAX - BIGGEST, u64::MAX - BIGGEST));
        assert_eq!(shown.disk.warnings.len(), 1);
        let mut parts = disk(BIGGEST, 0, &[&[0]]);
        parts.sections[0].units[0].contents = Contents::Parts(vec![part("", BIGGEST, None); units.len()]);
        assert_eq!(Shown::new(parts).used(), u64::MAX - BIGGEST);
    }

    #[test]
    fn a_network_disk_without_a_true_size_is_not_too_full() {
        // Some say that they have this much, and that all of it is free.
        let shown = Shown::new(disk(1 << 63, 1 << 63, &[&[5_000]]));
        assert!(shown.disk.warnings.is_empty() && shown.unread().is_none());
        assert_eq!(shown.disk.free, BIGGEST);
    }

    #[test]
    fn an_empty_scan_leaves_free_space_and_the_rest() {
        let shown = Shown::new(disk(1_000, 300, &[&[], &[]]));
        assert_eq!(shown.sections.iter().map(|section| section.size).collect::<Vec<_>>(), [0, 0, 700]);
        assert_eq!(shown.items.len(), 1);
    }

    #[test]
    fn large_folders_are_told_apart_by_the_folders_around_them() {
        let names = |paths: &[&str]| {
            let mut disk = disk(1_000, 0, &[&[]]);
            disk.sections[0].units = paths
                .iter()
                .map(|path| {
                    let contents = Contents::Folder { size: 1, note: None };
                    Unit { key: (*path).to_owned().into(), name: "unused".into(), place: Some(path.into()), contents }
                })
                .collect();
            let shown = Shown::new(disk);
            let name = |path: &&str| {
                let id = UnitId { section: "section 0".into(), unit: (*path).to_owned().into() };
                shown.item(&id).unwrap().name.to_string()
            };
            paths.iter().map(name).collect::<Vec<_>>()
        };
        assert_eq!(names(&["/home/me/scratch/render-frames"]), ["render-frames"]);
        assert_eq!(names(&["/home/me/a/frames", "/home/me/b/frames"]), ["a/frames", "b/frames"]);
        assert_eq!(
            names(&["/home/me/tests/out", "/data/20261224", "/data/١٢٣٤٥٦", "/home/me/core"]),
            ["tests/out", "data/20261224", "data/١٢٣٤٥٦", "~/core"]
        );
        assert_eq!(
            names(&["/x/tests/out", "/y/tests/out", "/z/bench/out"]),
            ["x/tests/out", "y/tests/out", "bench/out"]
        );
        assert_eq!(names(&["/out", "/home/me/out"]), ["/out", "~/out"]);
        assert_eq!(names(&["/home/me/مشروع/out", "/home/me/مشروع"]), ["\u{200e}مشروع/out", "\u{200e}مشروع"]);
        // A folder, and a large file directly in it.
        assert_eq!(names(&["/home/me/tests/out", "/home/me/tests/out/core"]), ["tests/out", "out/core"]);
    }
}
