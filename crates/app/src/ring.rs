//! The ring with bubbles and the list, from `reclaim-screen`. That crate knows nothing about scans, so this turns one
//! into the plain data that it shows, and passes on what the user wants.
//!
//! No action is offered yet, so nothing can be selected and no plan is ever asked for.

use std::rc::Rc;

use gpui_kit::{AppContext as _, Context, Entity, EventEmitter, IntoElement, Render, SharedString, Window};
use reclaim_core::{Finding, FoundUnit, Holder, LargeFile, LargeFolder, Noun, Part, Words, text};
use reclaim_kinds::ALL;
use reclaim_screen::{
    Screen, Start,
    data::{self, Action, Answers, Contents, Disk, Freed, Hue, News, Section, Selection},
    size,
};

use crate::{Checked, Event, Now, Shown, View, view::date};

/// The screen, or what is there until something was scanned.
pub struct Ring {
    shown: Shown,
    content: Content,
}

enum Content {
    Start(Entity<Start>),
    Screen(Entity<Screen>),
}

impl EventEmitter<Event> for Ring {}

impl View for Ring {
    fn init(cx: &mut gpui_kit::App) -> anyhow::Result<()> {
        Ok(reclaim_screen::init(cx)?)
    }

    fn new(shown: Shown, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let start = cx.new(|cx| Start::new(news(&shown), cx));
        cx.subscribe_in(&start, window, |_, _, event, _, cx| Self::pass_on(event, cx)).detach();
        // While a scan runs, the app only says that there is something new to draw.
        cx.observe_self(Self::tell).detach();
        let mut ring = Self { shown: Shown { last: None, ..shown.clone() }, content: Content::Start(start) };
        ring.show(shown, window, cx);
        ring
    }

    fn show(&mut self, shown: Shown, window: &mut Window, cx: &mut Context<Self>) {
        let made = |shown: &Shown| shown.last.as_ref().map(|scan| scan.made);
        let is_newer = made(&self.shown) != made(&shown);
        self.shown = shown;
        if let Some(scan) = self.shown.last.clone().filter(|_| is_newer) {
            let (disk, answers) = (disk(&scan), Rc::new(Known(scan)));
            match &self.content {
                Content::Screen(screen) => screen.update(cx, |screen, cx| screen.show(disk, answers, window, cx)),
                Content::Start(_) => {
                    let view = view_named(self.shown.remembered.as_deref());
                    let news = news(&self.shown).unwrap_or_default();
                    let screen = cx.new(|cx| Screen::new(disk, answers, news, view, window, cx));
                    cx.subscribe_in(&screen, window, |_, _, event, _, cx| Self::pass_on(event, cx)).detach();
                    self.content = Content::Screen(screen);
                }
            }
        }
        cx.notify();
    }
}

impl Ring {
    fn tell(&mut self, cx: &mut Context<Self>) {
        let news = news(&self.shown);
        match &self.content {
            Content::Start(start) => start.update(cx, |start, cx| start.tell(news, cx)),
            Content::Screen(screen) => screen.update(cx, |screen, cx| screen.tell(news.unwrap_or_default(), cx)),
        }
    }

    fn pass_on(event: &data::Event, cx: &mut Context<Self>) {
        cx.emit(match event {
            data::Event::Scan => Event::Scan,
            data::Event::Stop => Event::Stop,
            data::Event::ViewChanged(view) => Event::Remember(name_of(*view).to_owned()),
            data::Event::Reveal(path) => Event::Reveal(path.clone()),
            // Without an action nobody can ask for these.
            data::Event::Prepare(_) | data::Event::Run(_) => return,
        });
    }
}

impl Render for Ring {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        match &self.content {
            Content::Start(start) => start.clone().into_any_element(),
            Content::Screen(screen) => screen.clone().into_any_element(),
        }
    }
}

const LIST: &str = "list";

fn name_of(view: data::View) -> &'static str {
    match view {
        data::View::Bubbles => "bubbles",
        data::View::List => LIST,
    }
}

fn view_named(name: Option<&str>) -> data::View {
    if name == Some(LIST) { data::View::List } else { data::View::Bubbles }
}

/// What to say about the scans. Nothing until it is known whether there is an older one.
fn news(shown: &Shown) -> Option<News> {
    let about = match (&shown.last, &shown.now) {
        (Some(scan), _) => date(scan.made, "%-d %B %Y at %H:%M")
            .map_or_else(|| "An older scan".to_owned(), |when| format!("Scanned on {when}")),
        (None, _) if !shown.has_read => return None,
        (None, Now::Running(_)) => "The first scan".to_owned(),
        (None, Now::Stopped) => "The first scan was stopped".to_owned(),
        (None, _) => "Nothing was scanned yet".to_owned(),
    };
    let (about, scanning, problem) = match &shown.now {
        Now::Running(progress) => (about, Some(progress.text().into()), None),
        Now::Finished => (about, None, None),
        Now::Stopped if shown.last.is_some() => (format!("{about}. The new scan was stopped"), None, None),
        Now::Stopped => (about, None, None),
        Now::Failed(reason) => (about, None, Some(format!("The scan didn't work: {reason}."))),
    };
    let problems = problem.into_iter().chain(shown.trouble.as_ref().map(|trouble| format!("{trouble}.")));
    Some(News { about: about.into(), scanning, problems: problems.map(Into::into).collect() })
}

/// Answers from the scan itself, without the disk.
struct Known(Checked);

impl Answers for Known {
    fn frees(&self, selection: &Selection) -> Freed {
        let freed = self.0.frees(&self.holders(selection));
        Freed { at_least: freed.at_least, at_most: freed.at_most }
    }

    fn actions(&self, _: &Selection) -> Vec<Action> {
        Vec::new()
    }
}

impl Known {
    fn holders(&self, selection: &Selection) -> Vec<Holder> {
        let id = &selection.unit;
        if selection.is_whole_folder() {
            let is_it = |folder: &&LargeFolder| id.section == REST && id.unit == folder.key;
            return self.0.large_folders.iter().filter(is_it).map(|folder| folder.holder).collect();
        }
        let unit = self.0.units.iter().find(|found| id.section == found.kind && id.unit == found.unit.key);
        let parts = unit.into_iter().flat_map(|found| found.holders().zip(&found.unit.parts));
        parts.filter(|(_, part)| selection.parts.iter().any(|key| *key == part.key)).map(|(holder, _)| holder).collect()
    }
}

/// The key of everything that no kind claims, and its name.
const REST: &str = "Everything else";

/// The color of each kind, by its place in the list of kinds. More kinds than this get the same ones again.
const HUES: [Hue; 5] = [Hue::Amber, Hue::Blue, Hue::Pink, Hue::Teal, Hue::Violet];

/// Everything the screen shows about a scan.
fn disk(scan: &Checked) -> Disk {
    let units = Units::new(scan);
    // A kind that found nothing says so, and the others keep their colors.
    let mut kinds: Vec<(&str, Words)> = ALL.iter().map(|kind| (kind.name(), kind.words())).collect();
    for found in &scan.units {
        if kinds.iter().all(|(name, _)| *name != found.kind) {
            kinds.push((&found.kind, found.words.clone()));
        }
    }
    let kind = |(at, (name, of_kind)): (usize, (&str, Words))| {
        let found = scan.units.iter().filter(|found| found.kind == name);
        Section {
            key: name.to_owned().into(),
            name: name.to_owned().into(),
            hue: HUES[at % HUES.len()],
            words: words(&of_kind),
            units: found.map(|found| units.unit(found)).collect(),
        }
    };
    let mut sections: Vec<_> = kinds.into_iter().enumerate().map(kind).collect();
    // What people make themselves comes first.
    sections.sort_by_key(|section| section.hue as usize);
    sections.push(units.rest());

    let unreadable = scan
        .unreadable
        .iter()
        .map(|folder| data::Unreadable { path: folder.path.clone(), reason: capitalized(&folder.reason).into() });
    let warnings = scan
        .warnings
        .iter()
        .map(|warning| data::Warning { path: warning.path.clone(), message: warning.message.clone().into() });
    let name = scan.root.file_name().map_or_else(|| text(&scan.root), |name| text(name.as_ref()));
    Disk {
        name: if scan.is_whole_disk { "This computer".into() } else { name.into() },
        is_whole_disk: scan.is_whole_disk,
        size: scan.space.size,
        free: scan.space.free,
        sections,
        unreadable: unreadable.collect(),
        warnings: unasked(scan).into_iter().chain(warnings).collect(),
        home: scan.home.clone(),
    }
}

/// Files that nothing could tell about whether they share their space.
fn unasked(scan: &Checked) -> Option<data::Warning> {
    let unasked = scan.unasked;
    if unasked.files == 0 {
        return None;
    }
    let files = Noun::new("file", "files").count(unasked.files);
    let mut message = format!(
        "{files} couldn't be checked for space shared with others, so they count in full. Up to about {} may be \
         counted twice",
        size(unasked.bytes)
    );
    if scan.is_whole_disk {
        message += ", and what couldn't be read may be larger than shown by up to as much";
    }
    Some(data::Warning { path: None, message: (message + ".").into() })
}

/// Turns the units of a scan into those of the screen.
struct Units<'a> {
    scan: &'a Checked,
    /// What each holder owns, and how much of that something else holds too.
    sizes: Vec<u64>,
    shared: Vec<u64>,
}

impl<'a> Units<'a> {
    fn new(scan: &'a Checked) -> Self {
        let mut only_shared = (**scan).clone();
        only_shared.held.retain(|held| held.holders.len() > 1);
        Self { scan, sizes: scan.sizes(), shared: only_shared.sizes() }
    }

    fn unit(&self, found: &FoundUnit) -> data::Unit {
        let parts = found.unit.parts.iter().zip(found.holders()).map(|(part, holder)| self.part(part, holder));
        data::Unit {
            key: found.unit.key.clone().into(),
            name: found.unit.name.clone().into(),
            place: found.unit.place.clone(),
            contents: Contents::Parts(parts.collect()),
        }
    }

    fn part(&self, part: &Part, holder: Holder) -> data::Part {
        let texts = |texts: &[String]| texts.iter().map(|text| text.clone().into()).collect();
        let used = part.last_used.and_then(|time| date(time, "%-d %B %Y")).map(|day| format!("Last used on {day}"));
        let shared = Some(self.shared[holder]).filter(|shared| *shared > 0);
        let shared = shared.map(|shared| format!("{} of it is also used elsewhere", size(shared)));
        let known: Vec<_> = used.into_iter().chain(shared).collect();
        data::Part {
            key: part.key.clone().into(),
            name: part.title().into(),
            what: noun(&part.what),
            heading: capitalized(&part.what.many).into(),
            // A branch claims nothing, so it has no size.
            size: (!part.paths.is_empty()).then(|| self.sizes[holder]),
            finding: part.finding.as_ref().map(|finding| match finding {
                Finding::Suggested(reasons) => data::Finding::Suggested(texts(reasons)),
                Finding::YourCall(reasons) => data::Finding::YourCall(texts(reasons)),
                Finding::GrowsBack => data::Finding::GrowsBack,
            }),
            note: (!known.is_empty()).then(|| known.join(". ").into()),
            paths: part.paths.clone(),
        }
    }

    /// What no kind claims.
    fn rest(&self) -> Section {
        let folder = |folder: &LargeFolder| data::Unit {
            key: folder.key.clone().into(),
            name: folder.key.clone().into(),
            place: Some(folder.path.clone()),
            contents: Contents::Folder { size: self.sizes[folder.holder], note: self.inside(folder) },
        };
        let file = |file: &LargeFile| data::Unit {
            key: text(&file.path).into(),
            name: text(&file.path).into(),
            place: Some(file.path.clone()),
            contents: Contents::File { size: self.sizes[file.holder], note: None },
        };
        let mut units: Vec<_> = self.scan.large_folders.iter().map(folder).collect();
        units.extend(self.scan.large_files_by_size(&self.sizes).into_iter().map(file));
        units.extend(Some(self.scan.everything_else()).filter(|size| *size > 0).map(|size| data::Unit {
            // The others have a path, which starts with a slash.
            key: "small files".into(),
            name: "Small files".into(),
            place: None,
            contents: Contents::SmallFiles { size },
        }));
        let unit = data::Noun { one: "entry".into(), many: "entries".into() };
        let words = data::Words { unit, ..data::Words::default() };
        Section { key: REST.into(), name: REST.into(), hue: Hue::Gray, words, units }
    }

    /// Which units have a part inside of a large folder.
    fn inside(&self, folder: &LargeFolder) -> Option<SharedString> {
        const FEW: usize = 3;
        let mut names: Vec<_> =
            folder.units_inside.iter().map(|unit| self.scan.units[*unit].unit.name.clone()).collect();
        let are = if names.len() == 1 { "is" } else { "are" };
        if names.len() > FEW + 1 {
            let more = names.split_off(FEW).len();
            names.push(format!("{more} more"));
        }
        let last = names.pop()?;
        let names = if names.is_empty() { last } else { format!("{} and {last}", names.join(", ")) };
        Some(format!("{names} {are} inside, and not counted here.").into())
    }
}

fn words(words: &Words) -> data::Words {
    data::Words {
        unit: noun(&words.unit),
        share_of: words.share_of.into(),
        suggested: words.suggested.map(Into::into),
        your_call: words.your_call.into(),
        grows_back: words.grows_back.into(),
        grows_back_when: words.grows_back_when.into(),
    }
}

fn noun(noun: &Noun) -> data::Noun {
    data::Noun { one: noun.one.to_string().into(), many: noun.many.to_string().into() }
}

fn capitalized(word: &str) -> String {
    let mut characters = word.chars();
    characters.next().map(|first| first.to_uppercase().chain(characters).collect()).unwrap_or_default()
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a failed step must stop the test")]
mod tests {
    use std::{path::PathBuf, time::SystemTime};

    use reclaim_core::{BIGGEST, Frees, Held, Rank, Scan, Space, Unasked, Unit, Unreadable, Warning};

    use super::*;

    const GB: u64 = 1_000_000_000;

    /// A project whose parts have the numbers 0 to 3, a package cache with number 4, a unit of a kind that isn't in the
    /// list, two large folders and a large file.
    fn scan() -> Scan {
        let part = |key: &str, what: &(&'static str, &'static str), paths: &[&str], finding| Part {
            key: key.to_owned(),
            name: key.to_owned(),
            what: Noun::new(what.0, what.1),
            evidence: None,
            rank: Rank::Project,
            paths: paths.iter().map(PathBuf::from).collect(),
            last_used: None,
            finding,
        };
        let (tree, branch) = (("worktree", "worktrees"), ("branch", "branches"));
        let used = Some(SystemTime::UNIX_EPOCH);
        let project = vec![
            Part { last_used: used, ..part("main", &tree, &["/home/ada/app"], None) },
            part("side", &tree, &["/side"], Some(Finding::Suggested(vec!["It is merged".to_owned()]))),
            part("old", &branch, &[], Some(Finding::YourCall(vec!["It isn't merged".to_owned()]))),
            Part { last_used: used, ..part("build", &("build", "builds"), &["/app/target"], Some(Finding::GrowsBack)) },
        ];
        let cache =
            Part { rank: Rank::Cache, ..part("npm", &("cache", "caches"), &["/npm"], Some(Finding::GrowsBack)) };
        let data = Part {
            evidence: Some("named like the program".to_owned()),
            ..part("Data", &("data folder", "data folders"), &["/data"], None)
        };
        let mut first = 0;
        let mut unit = |kind: &str, name: &str, place: Option<&str>, parts: Vec<Part>| {
            let words = ALL.iter().find(|other| other.name() == kind).map(|kind| kind.words()).unwrap_or_default();
            let unit = Unit { key: name.to_owned(), name: name.to_owned(), place: place.map(Into::into), parts };
            first += unit.parts.len();
            FoundUnit { kind: kind.to_owned(), words, can_be_cleared: true, first: first - unit.parts.len(), unit }
        };
        let units = vec![
            unit("Git projects", "app", Some("/home/ada/app"), project),
            unit("Package caches", "Node", None, vec![cache]),
            unit("Games", "chess", None, vec![data]),
        ];
        let held = |holders: &[Holder], gigabytes| Held {
            holders: holders.to_vec(),
            // What is in everything else is never freed.
            frees: if holders.is_empty() { Frees::Never } else { Frees::Always },
            bytes: gigabytes * GB,
        };
        let folder = |path: &str, holder, units_inside| LargeFolder {
            key: path.to_owned(),
            path: path.into(),
            holder,
            units_inside,
        };
        Scan {
            root: "/".into(),
            home: "/home/ada".into(),
            made: SystemTime::UNIX_EPOCH,
            is_whole_disk: true,
            space: Space { size: 1_000 * GB, free: 300 * GB },
            units,
            large_folders: vec![folder("/a", 6, vec![0]), folder("/b", 7, vec![])],
            large_files: vec![LargeFile { path: "/film".into(), holder: 8 }],
            held: vec![
                held(&[], 5),
                held(&[0], 10),
                held(&[1], 20),
                held(&[3], 30),
                // The cache owns what a project uses too.
                held(&[3, 4], 2),
                held(&[4], 3),
                held(&[5], 40),
                held(&[6], 50),
                held(&[7], 60),
                held(&[8], 70),
            ],
            unreadable: vec![Unreadable { path: "/root".into(), reason: "permission denied".to_owned() }],
            unasked: Unasked { files: 2, bytes: 4 * GB },
            warnings: vec![Warning { path: Some("/a".into()), message: "Look at this".to_owned() }],
        }
    }

    fn checked(scan: Scan) -> Checked {
        Checked::new(scan).unwrap()
    }

    /// Every unit with its section, its size in GB and what is written below its name.
    fn say(disk: &Disk) -> Vec<String> {
        let unit = |section: &Section, unit: &data::Unit| {
            let note = match &unit.contents {
                Contents::Folder { note, .. } | Contents::File { note, .. } => note.clone(),
                _ => None,
            };
            let note = note.map_or_else(String::new, |note| format!(" | {note}"));
            format!("{}: {} {}{note}", section.name, unit.name, unit.size() / GB)
        };
        disk.sections.iter().flat_map(|section| section.units.iter().map(|of| unit(section, of))).collect()
    }

    #[test]
    fn everything_in_a_scan_is_on_the_screen_with_its_size() {
        let scan = checked(scan());
        let disk = disk(&scan);
        let expected = [
            "Git projects: app 60",
            "Package caches: Node 5",
            "Games: chess 40",
            "Everything else: /a 50 | app is inside, and not counted here.",
            "Everything else: /b 60",
            "Everything else: /film 70",
            "Everything else: Small files 5",
        ];
        assert_eq!(say(&disk), expected);
        assert_eq!((disk.size, disk.free, disk.is_whole_disk), (1_000 * GB, 300 * GB, true));
        // The screen shows the rest as what couldn't be read, and that is what the scan says too.
        let known: u64 = disk.sections.iter().flat_map(|section| &section.units).map(data::Unit::size).sum();
        assert_eq!(disk.size - disk.free - known, scan.remainder());
        assert_eq!(disk.unreadable[0].path, PathBuf::from("/root"));
        let warnings: Vec<_> = disk.warnings.iter().map(|warning| warning.message.to_string()).collect();
        let unasked = "2 files couldn't be checked for space shared with others, so they count in full. Up to about \
                       4.0 GB may be counted twice, and what couldn't be read may be larger than shown by up to as much.";
        assert_eq!(warnings, [unasked, "Look at this"]);
    }

    #[test]
    fn a_part_says_what_is_known_about_it() {
        let disk = disk(&checked(scan()));
        let say = |part: &data::Part| {
            let size = part.size.map_or_else(|| "no size".to_owned(), |size| (size / GB).to_string());
            format!("{} | {} {size} | {}", part.heading, part.name, part.note.clone().unwrap_or_default())
        };
        let parts: Vec<_> =
            disk.sections.iter().flat_map(|section| &section.units).flat_map(data::Unit::parts).map(say).collect();
        let expected = [
            "Worktrees | main 10 | Last used on 1 January 1970",
            "Worktrees | side 20 | ",
            "Branches | old no size | ",
            "Builds | build 30 | Last used on 1 January 1970",
            "Caches | npm 5 | 2.0 GB of it is also used elsewhere",
            "Data folders | Data, named like the program 40 | ",
        ];
        assert_eq!(parts, expected);
    }

    #[test]
    fn every_kind_has_a_color_that_stays() {
        let colors = |scan: Scan| -> Vec<(String, Hue)> {
            let of = |section: Section| (section.name.to_string(), section.hue);
            disk(&checked(scan)).sections.into_iter().map(of).collect()
        };
        let known = [("Git projects", Hue::Blue), ("Applications", Hue::Pink), ("Package caches", Hue::Amber)];
        let known = known.map(|(name, hue)| (name.to_owned(), hue));
        let rest = (REST.to_owned(), Hue::Gray);
        assert_eq!(colors(scan()), [&known[..], &[("Games".to_owned(), Hue::Teal), rest.clone()]].concat());
        // Also when nothing of a kind was found.
        let nothing = Scan { units: vec![], large_folders: vec![], large_files: vec![], held: vec![], ..scan() };
        assert_eq!(colors(nothing), [&known[..], &[rest]].concat());
    }

    #[test]
    fn a_folder_has_its_name_and_is_not_compared_with_the_disk() {
        let of = |root: &str, is_whole_disk| disk(&checked(Scan { root: root.into(), is_whole_disk, ..scan() }));
        assert_eq!(of("/", true).name, "This computer");
        let folder = of("/home/ada/two\nlines", false);
        assert_eq!((folder.name.as_ref(), folder.is_whole_disk), (r"two\u{a}lines", false));
        assert!(folder.warnings[0].message.ends_with("Up to about 4.0 GB may be counted twice."));
        assert_eq!(of("/", false).name, "/");
    }

    #[test]
    fn a_selection_frees_what_the_scan_says_and_never_a_sum() {
        let scan = checked(scan());
        let known = Known(scan.clone());
        let freed = |section: &str, unit: &str, parts: &[&str]| {
            let unit = data::UnitId { section: section.to_owned().into(), unit: unit.to_owned().into() };
            let parts = parts.iter().map(|part| (*part).to_owned().into()).collect();
            let selection = Selection { unit, parts };
            assert!(known.actions(&selection).is_empty(), "nothing can be removed yet");
            known.frees(&selection).at_most / GB
        };
        assert_eq!(freed("Git projects", "app", &["main", "side", "old"]), 30);
        // The other 2 GB stay, because the project uses them too.
        assert_eq!(freed("Package caches", "Node", &["npm"]), 3);
        assert_eq!(freed(REST, "/b", &[]), 60);
        assert_eq!(freed("Package caches", "app", &["main"]), 0);
    }

    #[test]
    fn the_names_of_units_inside_a_folder_are_a_sentence() {
        let inside = |count: usize| {
            let mut scan = scan();
            let unit = scan.units.remove(2);
            scan.units.clear();
            scan.held.clear();
            for at in 0..count {
                let mut unit = unit.clone();
                (unit.first, unit.unit.key, unit.unit.name) = (at, at.to_string(), format!("game {at}"));
                scan.units.push(unit);
            }
            scan.large_folders.truncate(1);
            (scan.large_folders[0].holder, scan.large_folders[0].units_inside) = (count, (0..count).collect());
            scan.large_files.clear();
            let disk = disk(&checked(scan));
            say(&disk).pop().unwrap().split_once(" | ").unwrap().1.to_owned()
        };
        assert_eq!(inside(2), "game 0 and game 1 are inside, and not counted here.");
        assert_eq!(inside(4), "game 0, game 1, game 2 and game 3 are inside, and not counted here.");
        assert_eq!(inside(9), "game 0, game 1, game 2 and 6 more are inside, and not counted here.");
    }

    #[test]
    fn both_crates_have_the_same_limit() {
        assert_eq!(BIGGEST, data::BIGGEST);
    }

    #[test]
    fn the_news_say_what_is_there_and_what_went_wrong() {
        let say = |last: bool, now: Now, trouble: Option<&str>| {
            let last = last.then(|| checked(scan()));
            let trouble = trouble.map(str::to_owned);
            let news = news(&Shown { last, has_read: true, remembered: None, now, trouble }).unwrap();
            let all = std::iter::once(news.about).chain(news.scanning).chain(news.problems);
            all.map(|text| text.to_string()).collect::<Vec<_>>()
        };
        let running = || Now::Running(std::sync::Arc::default());
        assert_eq!(say(false, running(), None), ["The first scan", "Scanning. 0 files and folders found"]);
        assert_eq!(say(false, Now::Stopped, None), ["The first scan was stopped"]);
        let failed = say(true, Now::Failed("it is gone".to_owned()), Some("This scan isn't saved"));
        assert!(failed[0].starts_with("Scanned on 1 January 1970 at "), "{failed:?}");
        assert_eq!(failed[1..], ["The scan didn't work: it is gone.", "This scan isn't saved."]);
        // Nobody knows yet whether there is a last scan.
        let shown = Shown { last: None, has_read: false, remembered: None, now: running(), trouble: None };
        assert_eq!(news(&shown), None);
    }
}
