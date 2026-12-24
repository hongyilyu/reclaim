//! A disk, arranged for the ring and the list.

use std::{cmp::Reverse, collections::HashMap, ops::Range};

use gpui_kit::SharedString;

use crate::{
    data::{Contents, Disk, Finding, Hue, Part, Section, Target, Unit, UnitId, Words},
    text,
};

/// A disk whose sections and units add up to its size, with the biggest unit of each section first.
pub(crate) struct Shown {
    pub disk: Disk,
    pub sections: Vec<Stretch>,
    /// Every unit, in the order of the ring.
    pub items: Vec<Item>,
    /// What the whole ring stands for. It is the size of the disk, unless the files add up to more than that.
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
    /// Identifies its bubble and its row.
    pub element: SharedString,
    pub unit: Unit,
    pub name: SharedString,
    pub section: usize,
    pub size: u64,
    /// A second line for it, such as how much of it is suggested or where it is.
    pub line: Option<SharedString>,
}

/// What couldn't be read is a section of its own, with one unit.
const UNREAD: &str = "unread";

impl Shown {
    pub(crate) fn new(mut disk: Disk) -> Self {
        let mut sections = std::mem::take(&mut disk.sections);
        let known: u64 = sections.iter().flat_map(|section| &section.units).map(Unit::size).sum();
        let unread = disk.size.saturating_sub(disk.free).saturating_sub(known);
        // What the scan has to say is told there, so it is there even if it takes no space.
        if unread > 0 || !disk.unreadable.is_empty() || !disk.warnings.is_empty() {
            sections.push(unread_section(unread));
        }

        let mut shown = Self {
            total: disk.size.max(known + unread + disk.free),
            disk,
            sections: Vec::new(),
            items: Vec::new(),
            index: HashMap::new(),
        };
        for section in sections {
            shown.add(section);
        }
        shown
    }

    fn add(&mut self, section: Section) {
        let start = self.items.len();
        let mut units: Vec<_> = section.units.into_iter().map(|unit| (unit.size(), unit)).collect();
        units.sort_by(|(a_size, a), (b_size, b)| (Reverse(a_size), &a.key).cmp(&(Reverse(b_size), &b.key)));
        let size = units.iter().map(|(size, _)| size).sum();
        for (size, mut unit) in units {
            if let Contents::Parts(parts) = &mut unit.contents {
                arrange(parts);
            }
            let id = UnitId { section: section.key.clone(), unit: unit.key.clone() };
            self.index.insert(id.clone(), self.items.len());
            let (name, line) = (text::name(&unit.name), self.line(&unit));
            let element = format!("{}/{}", id.section, id.unit).into();
            self.items.push(Item { id, element, name, line, unit, section: self.sections.len(), size });
        }
        self.sections.push(Stretch {
            hue: (section.key != UNREAD).then_some(section.hue),
            key: section.key,
            name: section.name,
            words: section.words,
            size,
            items: start..self.items.len(),
        });
    }

    /// Large folders often share a name, so their second line says where they are.
    fn line(&self, unit: &Unit) -> Option<SharedString> {
        match (&unit.contents, &unit.place) {
            (Contents::File { .. } | Contents::Folder { .. }, Some(place)) => Some(self.path(place)),
            _ => match unit.suggested() {
                0 => None,
                suggested => Some(format!("{} suggested", text::size(suggested)).into()),
            },
        }
    }

    pub(crate) fn path(&self, path: &std::path::Path) -> SharedString {
        text::path(path, Some(&self.disk.home))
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

    pub(crate) fn section(&self, key: &str) -> Option<usize> {
        self.sections.iter().position(|section| section.key == key)
    }

    pub(crate) fn section_of(&self, item: usize) -> &Stretch {
        &self.sections[self.items[item].section]
    }

    /// The part of the ring that is free, from 0 to 1.
    pub(crate) fn free_share(&self) -> f32 {
        (self.disk.free as f64 / self.total.max(1) as f64) as f32
    }

    /// What is on the disk, without the free space.
    pub(crate) fn used(&self) -> u64 {
        self.sections.iter().map(|section| section.size).sum()
    }
}

impl Stretch {
    /// Whether there is anything to look inside for. What couldn't be read opens its only unit instead.
    pub(crate) fn is_kind(&self) -> bool {
        self.hue.is_some()
    }
}

/// The groups of an opened unit, in the order they are listed and have on the ring.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) enum Group {
    Suggested,
    YourCall,
    GrowsBack,
    Stays,
}

pub(crate) fn group_of(part: &Part) -> Group {
    match part.finding {
        Some(Finding::Suggested(_)) => Group::Suggested,
        Some(Finding::YourCall(_)) => Group::YourCall,
        Some(Finding::GrowsBack) => Group::GrowsBack,
        None => Group::Stays,
    }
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
    parts.sort_by_key(|part| (group_of(part), headings.iter().position(|heading| *heading == part.heading)));
}

fn unread_section(size: u64) -> Section {
    let name = SharedString::from("Couldn't be read");
    let unit = Unit { key: UNREAD.into(), name: name.clone(), place: None, contents: Contents::Unread { size } };
    Section { key: UNREAD.into(), name, hue: Hue::Gray, words: Words::default(), units: vec![unit] }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a failed step must stop the test")]
pub(crate) mod tests {
    use super::*;

    fn file(name: &str, size: u64) -> Unit {
        let name = SharedString::from(name.to_owned());
        Unit { key: name.clone(), name, place: None, contents: Contents::File { size, note: None } }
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
        assert_eq!(Shown::new(disk(350, 0, &[&[100, 200], &[50]])).sections.len(), 2);
    }

    #[test]
    fn files_that_add_up_to_more_than_the_disk_still_fit_on_the_ring() {
        let shown = Shown::new(disk(1_000, 300, &[&[900]]));
        assert_eq!((shown.total, shown.sections.len()), (1_200, 1));
    }

    #[test]
    fn an_empty_scan_leaves_free_space_and_the_rest() {
        let shown = Shown::new(disk(1_000, 300, &[&[], &[]]));
        assert_eq!(shown.sections.iter().map(|section| section.size).collect::<Vec<_>>(), [0, 0, 700]);
        assert_eq!(shown.items.len(), 1);
    }
}
