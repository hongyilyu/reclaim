//! Made-up disks. Nothing here is real, and nothing here looks at the real disk.

use std::{collections::HashMap, ffi::OsStr, os::unix::ffi::OsStrExt as _, path::PathBuf};

use gpui_kit::SharedString;
use reclaim_screen::data::{
    Contents, Disk, Finding, Freed, Hue, Noun, Part, Section, Unit, UnitId, Unreadable, Warning, Words,
};

/// Makes a disk, now or a while later. Only `big` and `crowd` are different then.
pub type MadeUp = fn(bool) -> Sample;

/// The disks that can be opened by name.
pub const DISKS: [(&str, MadeUp); 13] = [
    ("big", big),
    ("full", |_| full()),
    ("many", |_| many()),
    ("crowd", crowd),
    ("no-space", |_| no_space()),
    ("one", |_| one()),
    ("giant", |_| giant()),
    ("missing-kind", |_| missing_kind()),
    ("empty", |_| empty()),
    ("names", |_| names()),
    ("trouble", |_| trouble()),
    ("folders", |_| folders()),
    ("over", |_| over()),
];

/// A made-up disk, with what the pretend cleanup knows about its parts.
#[derive(Clone, Debug)]
pub struct Sample {
    pub disk: Disk,
    pub facts: HashMap<(UnitId, SharedString), Facts>,
}

/// What the pretend cleanup knows about a part. For a unit without parts, the key is empty.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// What clearing only this part frees, if that isn't its size.
    pub frees: Option<Freed>,
    pub branch: Option<String>,
    /// Commits that are nowhere else.
    pub commits: Vec<String>,
    pub changed: Vec<String>,
    pub env: Option<String>,
    /// Ignored files that the recovery file leaves out.
    pub ignored: Vec<String>,
    /// How much of a worktree is build output.
    pub build: u64,
    /// Why it can't be removed.
    pub blocked: Option<String>,
    /// A worktree inside of it, which is in the way as long as it is there.
    pub holds: Option<(UnitId, SharedString)>,
    /// Why the steps can't be worked out. Unlike what is in the way, that isn't known before.
    pub has_no_plan: Option<String>,
    pub trouble: Option<Trouble>,
}

/// What goes wrong when the pretend cleanup gets to a part.
#[derive(Clone, Debug)]
pub enum Trouble {
    Skip(String),
    Fail(String),
}

const GB: f64 = 1e9;
const HOME: &str = "/home/robin";

/// The same numbers every time.
struct Dice(u32);

impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6D2B_79F5);
        let s = self.0;
        let mut t = (s ^ (s >> 15)).wrapping_mul(1 | s);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        f64::from(t ^ (t >> 14)) / 4_294_967_296.
    }
}

/// Collects the units of a disk.
struct Builder {
    sections: [Section; 4],
    facts: HashMap<(UnitId, SharedString), Facts>,
}

/// Positions in [`Builder::sections`].
const PROJECTS: usize = 0;
const APPS: usize = 1;
const CACHES: usize = 2;
const REST: usize = 3;

fn noun(one: &'static str, many: &'static str) -> Noun {
    Noun { one: one.into(), many: many.into() }
}

fn bytes(gb: f64) -> u64 {
    (gb * GB).round() as u64
}

fn home(path: &str) -> PathBuf {
    path.strip_prefix("~/").map_or_else(|| PathBuf::from(path), |inside| PathBuf::from(HOME).join(inside))
}

impl Builder {
    fn new() -> Self {
        let section = |key: &'static str, name: &'static str, hue, words| Section {
            key: key.into(),
            name: name.into(),
            hue,
            words,
            units: Vec::new(),
        };
        Self {
            sections: [
                section(
                    "projects",
                    "Projects",
                    Hue::Blue,
                    Words {
                        unit: noun("project", "projects"),
                        share_of: "Of project".into(),
                        suggested: Some("Already merged, with nothing left behind.".into()),
                        your_call: "The app can't tell if you're done with these.".into(),
                        grows_back: "Build output".into(),
                        grows_back_when: "Comes back when you build again.".into(),
                    },
                ),
                section(
                    "applications",
                    "Applications",
                    Hue::Pink,
                    Words {
                        unit: noun("application", "applications"),
                        share_of: "Of app".into(),
                        suggested: None,
                        your_call: "Only you know if you still need this.".into(),
                        grows_back: "Caches".into(),
                        grows_back_when: "Comes back as you use the app.".into(),
                    },
                ),
                section(
                    "caches",
                    "Package caches",
                    Hue::Amber,
                    Words {
                        unit: noun("language", "languages"),
                        share_of: "Of cache".into(),
                        suggested: None,
                        your_call: SharedString::default(),
                        grows_back: "Can be cleared".into(),
                        grows_back_when: "Comes back with your next install.".into(),
                    },
                ),
                section(
                    "rest",
                    "Everything else",
                    Hue::Gray,
                    Words { unit: noun("entry", "entries"), share_of: "Of disk".into(), ..Words::default() },
                ),
            ],
            facts: HashMap::new(),
        }
    }

    fn add(&mut self, section: usize, key: &str, name: &str, place: Option<PathBuf>, contents: Contents) -> UnitId {
        let section = &mut self.sections[section];
        let id = UnitId { section: section.key.clone(), unit: key.to_owned().into() };
        section.units.push(Unit { key: id.unit.clone(), name: name.to_owned().into(), place, contents });
        id
    }

    fn parts(&mut self, section: usize, name: &str, place: Option<PathBuf>, parts: Vec<(Part, Facts)>) -> UnitId {
        let (parts, facts): (Vec<_>, Vec<_>) = parts.into_iter().unzip();
        let keys: Vec<_> = parts.iter().map(|part| part.key.clone()).collect();
        let id = self.add(section, name, name, place, Contents::Parts(parts));
        self.facts.extend(keys.into_iter().zip(facts).map(|(key, facts)| ((id.clone(), key), facts)));
        id
    }

    fn app(&mut self, name: &str, program: f64, data: f64, cache: f64) {
        let folder = |name: &str| format!("~/.local/share/{name}");
        let caches = part(
            "caches",
            "Caches",
            &CACHE,
            Some(cache),
            Some(Finding::GrowsBack),
            &[&folder(name).replace("local/share", "cache")],
        );
        let data = part(
            "data",
            "Data",
            &DATA,
            Some(data),
            Some(Finding::YourCall(vec!["Your settings and files in this app".into()])),
            &[&folder(name)],
        );
        let program = part("program", "the application", &DATA, Some(program), None, &[&format!("/opt/{name}")]);
        self.parts(
            APPS,
            name,
            Some(home(&format!("/opt/{name}"))),
            [caches, data, program].map(|part| (part, Facts::default())).into(),
        );
    }

    fn cache(&mut self, language: &str, tools: &[Tool]) -> UnitId {
        let parts = tools.iter().map(|&(name, size, path, frees)| {
            let mut part = part(name, name, &CACHE, Some(size), Some(Finding::GrowsBack), &[path]);
            let frees = frees.map(|(gb, is_certain)| {
                let freed = Freed { at_least: if is_certain { bytes(gb) } else { 0 }, at_most: bytes(gb) };
                part.note = Some("Projects still use some of it, so clearing it frees less than its size".into());
                freed
            });
            (part, Facts { frees, ..Facts::default() })
        });
        let place = (tools.len() == 1).then(|| home(tools[0].2));
        self.parts(CACHES, language, place, parts.collect())
    }

    fn file(&mut self, size: f64, path: &str, note: &str) {
        let place = home(path);
        let name = place.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let contents = Contents::File { size: bytes(size), note: Some(note.to_owned().into()) };
        self.add(REST, path, &name, Some(place), contents);
    }

    fn folder(&mut self, size: f64, path: &str, facts: Facts) {
        let place = home(path);
        let name = place.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let id = self.add(REST, path, &name, Some(place), Contents::Folder { size: bytes(size), note: None });
        self.facts.insert((id, SharedString::default()), facts);
    }

    fn small_files(&mut self, size: f64) {
        self.add(REST, "small files", "Small files", None, Contents::SmallFiles { size: bytes(size) });
    }

    /// Finishes a disk of this size, of which so much couldn't be read. What is left is free.
    fn disk(self, size: f64, unread: f64) -> Sample {
        let sections = Vec::from(self.sections);
        let used: u64 = sections.iter().flat_map(|section| &section.units).map(Unit::size).sum();
        let unreadable = |path: &str| Unreadable { path: path.into(), reason: "Permission denied".into() };
        let disk = Disk {
            name: "This laptop".into(),
            is_whole_disk: true,
            size: bytes(size),
            free: bytes(size).saturating_sub(used).saturating_sub(bytes(unread)),
            sections,
            unreadable: ["/var/lib/containers", "/root", "/lost+found"].map(unreadable).into(),
            warnings: Vec::new(),
            home: HOME.into(),
        };
        Sample { disk, facts: self.facts }
    }
}

/// The name of a tool, the size of its cache in GB and where that is. If clearing it frees something else than its
/// size, how much, and whether that is certain.
type Tool = (&'static str, f64, &'static str, Option<(f64, bool)>);

/// What a part is, and the heading above several of them.
type What = (&'static str, &'static str, &'static str);
const WORKTREE: What = ("worktree", "worktrees", "Worktrees");
const BRANCH: What = ("branch", "branches", "Branches without a worktree");
const BUILD: What = ("build folder", "build folders", "Build folders");
const CACHE: What = ("cache", "caches", "Caches");
const DATA: What = ("data folder", "data folders", "Data");

fn part(key: &str, name: &str, what: &What, gb: Option<f64>, finding: Option<Finding>, paths: &[&str]) -> Part {
    Part {
        key: key.to_owned().into(),
        name: name.to_owned().into(),
        what: noun(what.0, what.1),
        heading: what.2.into(),
        size: gb.map(bytes),
        finding,
        note: None,
        paths: paths.iter().map(|path| home(path)).collect(),
    }
}

fn suggested(why: &str) -> Option<Finding> {
    Some(Finding::Suggested(vec![why.to_owned().into()]))
}

pub fn your_call(why: &str) -> Option<Finding> {
    Some(Finding::YourCall(vec![why.to_owned().into()]))
}

fn worktree(project: &str, branch: &str, gb: f64, finding: Option<Finding>) -> (Part, Facts) {
    let path = format!("~/worktrees/{project}/{branch}");
    let part = part(&path, branch, &WORKTREE, Some(gb), finding, &[&path]);
    (part, Facts { branch: Some(branch.to_owned()), build: bytes(gb * 0.9), ..Facts::default() })
}

pub fn branch(name: &str, finding: Option<Finding>, commits: Vec<String>) -> (Part, Facts) {
    let part = part(&format!("branch {name}"), name, &BRANCH, None, finding, &[]);
    (part, Facts { branch: Some(name.to_owned()), commits, ..Facts::default() })
}

fn commits(count: usize) -> Vec<String> {
    const WORK: [&str; 7] = [
        "Try another way to page through chapters",
        "Fix the margin on small screens",
        "Keep the reading position after a sync",
        "Add a test for empty books",
        "Split the parser",
        "WIP",
        "Remove the old importer",
    ];
    (0..count).map(|at| format!("{:07x} {}", 0x8c1_f20e ^ (at * 0x1f_3a7d), WORK[at % WORK.len()])).collect()
}

fn lantern(b: &mut Builder, k: f64, is_later: bool) {
    let project = "lantern";
    let mut parts = vec![
        worktree(project, "reader-highlights", 17.8 * k, suggested("Merged in #418, 19 days ago")),
        worktree(project, "epub-footnotes", 15.1 * k, suggested("Merged in #402, 6 weeks ago")),
        worktree(
            project,
            "import-reading-notes-with-highlights-and-covers-retry-after-rate-limit",
            14.6 * k,
            suggested("Merged in #431, 4 days ago"),
        ),
        worktree(project, "settings-rewrite", 12.9 * k, suggested("Merged in #396, 2 months ago")),
        worktree(project, "fix-cover-crop", 11.4 * k, suggested("Merged in #421, 16 days ago")),
    ];
    let merged = [
        "dark-mode-covers",
        "toc-sidebar",
        "upgrade-bundler",
        "fix-login-loop",
        "search-ranking",
        "feed-dates",
        "typo-footer",
    ];
    for (at, name) in merged.into_iter().enumerate() {
        parts.push(branch(name, suggested(&format!("Merged in #{}", 388 - at * 7)), Vec::new()));
    }
    let mut call = |branch: &str, gb: f64, why: &str, facts: Facts| {
        let (part, base) = worktree(project, branch, gb * k, your_call(why));
        parts.push((part, Facts { branch: base.branch, build: base.build, ..facts }));
    };
    let with_commits = |count| Facts { commits: commits(count), ..Facts::default() };
    call("sync-engine", 18.2, "9 commits not merged. Last used 4 months ago", with_commits(9));
    call("typography-experiments", 13.7, "3 commits that were never pushed. Last used 7 months ago", with_commits(3));
    let mut changed = vec!["src/billing.rs", "src/webhooks.rs", "tests/webhooks.rs", "README.md"];
    // Later there is more to lose and more build output.
    changed.extend(is_later.then_some("src/invoices.rs"));
    let why = format!("Merged in #410, but {} files have uncommitted changes", changed.len());
    let changed = changed.into_iter().map(str::to_owned).collect();
    let ignored = ["local/customers.csv", "local/notes.txt"].map(str::to_owned).into();
    call("billing-webhooks", 10.3, &why, Facts { changed, ignored, ..Facts::default() });
    let env = Some("local-summaries/.env".to_owned());
    call("local-summaries", 9.1, "Merged in #399, but it has its own .env", Facts { env, ..Facts::default() });
    call("pdf-reflow", 5.0, "Pull request #425 is open. Used today", with_commits(6));
    let (mut detached, facts) =
        worktree(project, "old-lantern", 3.2 * k, your_call("1 commit that is on no branch. Last used 5 months ago"));
    detached.name = "No branch, at 8c1f20e".into();
    parts.push((detached, Facts { branch: None, commits: commits(1), ..facts }));
    for (name, count) in [("collections-v2", 14), ("try-search-index", 5), ("notes-from-train", 2)] {
        parts.push(branch(name, your_call(&format!("{count} commits not merged")), commits(count)));
    }
    for (name, gb) in [("target", if is_later { 43.5 } else { 41.7 }), ("node_modules", 3.9)] {
        let path = format!("~/code/{project}/{name}");
        parts.push((part(&path, name, &BUILD, Some(gb * k), Some(Finding::GrowsBack), &[&path]), Facts::default()));
    }
    parts.push((part("main", "main folder", &WORKTREE, Some(3.4 * k), None, &[]), Facts::default()));
    parts.push((part("history", "Git history", &WORKTREE, Some(6.9 * k), None, &[]), Facts::default()));
    b.parts(PROJECTS, project, Some(home("~/code/lantern")), parts);
}

fn project(b: &mut Builder, name: &str, size: f64, dice: &mut Dice) {
    let folder = format!("~/code/{name}");
    let build = size * (0.3 + dice.roll() * 0.4);
    let mut left = size - build;
    let trees = if size > 3. { 1 + (dice.roll() * 3.) as usize } else { usize::from(size > 0.6 && dice.roll() > 0.5) };
    const WORK: [&str; 8] =
        ["login-page", "new-parser", "ci-cache", "charts", "offline-mode", "csv-export", "rename-api", "dark-mode"];
    let mut parts = Vec::new();
    for at in 0..trees {
        let size = left * (0.28 + dice.roll() * 0.2);
        let mut branch = WORK[(dice.roll() * 8.) as usize].to_owned();
        if at > 0 {
            branch = format!("{branch}-{}", at + 1);
        }
        let is_done = dice.roll() > 0.4;
        left -= size;
        if is_done {
            let weeks = (dice.roll() * 9. + 1.).ceil();
            parts.push(worktree(name, &branch, size, suggested(&format!("Merged {weeks} weeks ago"))));
        } else {
            let count = 2 + (dice.roll() * 6.) as usize;
            let (part, facts) = worktree(name, &branch, size, your_call(&format!("{count} commits not merged")));
            parts.push((part, Facts { commits: commits(count), ..facts }));
        }
    }
    if dice.roll() > 0.4 {
        dice.roll();
        parts.push(branch("try-something", your_call("2 commits not merged"), commits(2)));
    }
    let output = if dice.roll() > 0.5 { "node_modules" } else { "target" };
    let path = format!("{folder}/{output}");
    parts.push((part(&path, output, &BUILD, Some(build), Some(Finding::GrowsBack), &[&path]), Facts::default()));
    parts.push((part("main", "main folder", &WORKTREE, Some(left * 0.6), None, &[]), Facts::default()));
    parts.push((part("history", "Git history", &WORKTREE, Some(left * 0.4), None, &[]), Facts::default()));
    b.parts(PROJECTS, name, Some(home(&folder)), parts);
}

const TINY: [&str; 32] = [
    "advent-puzzles",
    "journal",
    "dotfiles",
    "cover-letter",
    "tax-scripts",
    "bike-routes",
    "garden-sensor",
    "wedding-site",
    "chess-clock",
    "pantry",
    "recipe-box",
    "notes-cli",
    "invoice-maker",
    "rust-exercises",
    "old-portfolio",
    "wifi-map",
    "tiny-synth",
    "moon-phase",
    "book-club",
    "rent-splitter",
    "film-scans",
    "habit-dots",
    "sourdough",
    "morse",
    "photo-frame",
    "trail-log",
    "sudoku",
    "bookkeeper",
    "packing-list",
    "birdsong",
    "standup-bot",
    "seating-plan",
];
const SMALL_APPS: [&str; 22] = [
    "Notes",
    "Calls",
    "Password Safe",
    "Outliner",
    "Launcher",
    "Tickets",
    "SQL Desk",
    "Tables",
    "Browser Two",
    "Browser Three",
    "Player",
    "To-dos",
    "Writer",
    "Pixel Studio",
    "Tunnel",
    "Terminal",
    "Editor",
    "Second Editor",
    "Chat",
    "Messages",
    "Voice Rooms",
    "Paper Planes",
];

fn small_apps(b: &mut Builder, count: usize, dice: &mut Dice, spread: [f64; 3]) {
    for name in &SMALL_APPS[..count] {
        let sizes = [0.1 + dice.roll() * spread[0], dice.roll() * spread[1], dice.roll() * spread[2]];
        b.app(name, sizes[0], sizes[1], sizes[2]);
    }
}

/// The three kinds of large folder: one that can go, one with a worktree in the way, and one with unsaved work inside.
fn large_folders(b: &mut Builder, k: f64) {
    b.folder(38.2 * k, "~/scratch/frames", Facts::default());
    let path = "~/scratch/tests/out/nightly";
    let (mut part, facts) = worktree("test-bench", "nightly", 0.02 * k, your_call("2 commits not merged"));
    (part.key, part.paths) = (path.into(), vec![home(path)]);
    let bench = b.parts(
        PROJECTS,
        "test-bench",
        Some(home("~/code/test-bench")),
        vec![(part, Facts { commits: commits(2), ..facts })],
    );
    let holds = Some((bench, path.into()));
    b.folder(17.4 * k, "~/scratch/tests/out", Facts { holds, ..Facts::default() });
    let unsaved = Facts { commits: commits(2), changed: vec!["experiments/fit.py".to_owned()], ..Facts::default() };
    b.folder(11.9 * k, "~/Downloads/old-laptop/out", unsaved);
}

fn big(is_later: bool) -> Sample {
    let (mut b, mut dice) = (Builder::new(), Dice(7));
    lantern(&mut b, 1., is_later);
    let projects = [
        // Later one project is gone, and a new one is there.
        if is_later {
            ("new-app", 13.9)
        } else {
            ("platform-services-monorepo-with-legacy-billing-and-reporting", 41.2)
        },
        ("atlas-mobile", 28.6),
        ("marginalia", 14.1),
        ("paper-round", 9.8),
        ("field-guide", 6.3),
        ("kettle", 4.9),
        ("tide-tables", 3.1),
        ("ham-radio-logbook", 2.2),
    ];
    for (name, size) in projects {
        project(&mut b, name, size, &mut dice);
    }
    for name in TINY {
        let size = 0.02 + dice.roll().powi(3) * 1.1;
        project(&mut b, name, size, &mut dice);
    }
    let apps = [
        ("Phone Simulator", 12.4, 6.7, 22.2),
        ("Container Desktop", 2.1, 33.6, 1.2),
        ("Photo Darkroom Classic", 3.1, 8.9, 2.2),
        ("Mobile Studio", 2.9, 5.6, 3.1),
        ("Web Browser", 1.3, 2.4, 1.1),
        ("Vector Draw", 0.5, 0.9, 2.),
        ("Team Chat", 0.4, 0.9, 1.6),
        ("Music", 0.4, 0.1, 2.1),
        ("Meetings (work or school)", 0.9, 0.4, 0.6),
        ("Agent Desk", 0.5, 0.7, 0.1),
    ];
    for (name, program, data, cache) in apps {
        b.app(name, program, data, cache);
    }
    small_apps(&mut b, 22, &mut dice, [0.4, 0.2, 0.25]);
    b.cache(
        "Node",
        &[
            ("pnpm", 9.8, "~/.local/share/pnpm/store", Some((6.1, true))),
            ("npm", 6.2, "~/.npm", None),
            ("Bun", 3.8, "~/.bun/install/cache", Some((2.9, false))),
            ("Yarn", 1.9, "~/.cache/yarn", None),
        ],
    );
    b.cache("Rust", &[("Cargo", 16.4, "~/.cargo/registry", None)]);
    b.cache("Python", &[("uv", 6.6, "~/.cache/uv", Some((4.4, true))), ("pip", 2.3, "~/.cache/pip", None)]);
    large_folders(&mut b, 1.);
    b.file(22.4, "~/Videos/Lake trip, full 4K export, colour graded (final) (2).mov", "Last opened 14 months ago.");
    b.file(12.6, "~/Documents/family-archive-2009-2019.zip", "Last opened 3 years ago.");
    b.file(8.7, "~/Desktop/Screen Recording 2026-03-18 at 14.02.11.mov", "Last opened 9 months ago.");
    b.file(5.9, "~/Downloads/linux-26.04-desktop-arm64.iso", "Last opened 5 months ago.");
    b.small_files(34.);
    let mut sample = b.disk(994., 26.4);
    sample.disk.warnings = vec![Warning {
        path: None,
        message: "214 files couldn't be asked which space they share, so they are counted in full.".into(),
    }];
    sample
}

fn full() -> Sample {
    let (mut b, mut dice) = (Builder::new(), Dice(21));
    lantern(&mut b, 0.62, false);
    let projects = [
        ("atlas-mobile", 31.6),
        ("platform-services-monorepo-with-legacy-billing-and-reporting", 22.8),
        ("marginalia", 8.4),
        ("kettle", 4.2),
    ];
    for (name, size) in projects {
        project(&mut b, name, size, &mut dice);
    }
    for name in &TINY[..18] {
        let size = 0.03 + dice.roll().powi(3) * 0.9;
        project(&mut b, name, size, &mut dice);
    }
    let apps = [
        ("Container Desktop", 2.1, 66.4, 1.8),
        ("Phone Simulator", 12.4, 9.1, 31.8),
        ("Photo Darkroom Classic", 3.1, 14.6, 6.2),
        ("Web Browser", 1.3, 3.8, 2.2),
        ("Team Chat", 0.4, 0.9, 2.6),
        ("Agent Desk", 0.5, 0.9, 0.1),
    ];
    for (name, program, data, cache) in apps {
        b.app(name, program, data, cache);
    }
    small_apps(&mut b, 12, &mut dice, [0.4, 0.3, 0.3]);
    b.cache(
        "Node",
        &[
            ("pnpm", 11.8, "~/.local/share/pnpm/store", Some((7.1, true))),
            ("npm", 9.4, "~/.npm", None),
            ("Bun", 4.1, "~/.bun/install/cache", Some((3.2, false))),
        ],
    );
    b.cache("Rust", &[("Cargo", 12.9, "~/.cargo/registry", None)]);
    b.cache("Python", &[("uv", 5.2, "~/.cache/uv", Some((3.8, true)))]);
    b.file(41.7, "~/Pictures/Photo Library.photos", "Last opened today.");
    b.file(16.4, "~/Videos/Lake trip, full 4K export, colour graded (final) (2).mov", "Last opened 14 months ago.");
    b.small_files(17.4);
    b.disk(494., 16.)
}

fn many() -> Sample {
    let (mut b, mut dice) = (Builder::new(), Dice(4));
    let first = [
        "north", "blue", "little", "corner", "river", "paper", "copper", "quiet", "orchard", "harbor", "lamp", "maple",
    ];
    let second = [
        "bakery", "dental", "books", "yoga", "garage", "florist", "cafe", "gallery", "vet", "hostel", "cycles",
        "studio",
    ];
    for name in first.iter().flat_map(|first| second.iter().map(move |second| format!("{first}-{second}"))) {
        let size = 0.15 + dice.roll().powf(2.6) * 7.5;
        project(&mut b, &name, size, &mut dice);
    }
    let apps = [
        ("Phone Simulator", 12.4, 6.7, 22.2),
        ("Container Desktop", 2.1, 19.6, 1.2),
        ("Vector Draw", 0.5, 0.9, 6.),
        ("Web Browser", 1.3, 2.4, 1.1),
        ("Team Chat", 0.4, 0.9, 1.6),
        ("Agent Desk", 0.5, 0.7, 0.1),
    ];
    for (name, program, data, cache) in apps {
        b.app(name, program, data, cache);
    }
    small_apps(&mut b, 16, &mut dice, [0.4, 0.2, 0.25]);
    b.cache("Node", &[("npm", 38.2, "~/.npm", None), ("pnpm", 9.8, "~/.local/share/pnpm/store", Some((6.1, true)))]);
    b.cache("Python", &[("pip", 2.3, "~/.cache/pip", None)]);
    b.file(18.6, "~/Documents/client-photos-2019-2025.zip", "Last opened 2 months ago.");
    b.small_files(61.);
    b.disk(994., 22.)
}

/// 1,500 projects, of which the second one is gone later, and 60 large folders that often share a name.
fn crowd(is_later: bool) -> Sample {
    let (mut b, mut dice) = (Builder::new(), Dice(9));
    for at in 1..=1_500 {
        let size = 60. / f64::from(at).powf(1.15) + 0.02;
        project(&mut b, &format!("project-{at:04}"), size, &mut dice);
    }
    if is_later {
        b.sections[PROJECTS].units.remove(1);
    }
    small_apps(&mut b, 22, &mut dice, [4., 2., 2.5]);
    b.cache("Node", &[("npm", 38.2, "~/.npm", None)]);
    b.cache("Rust", &[("Cargo", 16.4, "~/.cargo/registry", None)]);
    for at in 1..=60 {
        let name = ["out", "tmp", "data", "run"][at % 4];
        b.folder(44. / at as f64 + 1., &format!("~/scratch/experiment-{at:02}/{name}"), Facts::default());
    }
    b.small_files(61.);
    b.disk(1_990., 41.)
}

fn no_space() -> Sample {
    let mut sample = full();
    sample.disk.size -= sample.disk.free;
    sample.disk.free = 0;
    sample
}

fn one() -> Sample {
    let mut b = Builder::new();
    project(&mut b, "only-child", 120., &mut Dice(3));
    let mut sample = b.disk(500., 0.);
    sample.disk.unreadable.clear();
    sample
}

/// One unit takes nearly everything, and there are some that are hardly there.
fn giant() -> Sample {
    let (mut b, mut dice) = (Builder::new(), Dice(5));
    project(&mut b, "film-archive", 960., &mut dice);
    for name in &TINY[..12] {
        let size = 0.001 + dice.roll() * 0.05;
        project(&mut b, name, size, &mut dice);
    }
    b.app("Player", 0.2, 0.1, 0.1);
    b.cache("Rust", &[("Cargo", 0.4, "~/.cargo/registry", None)]);
    b.file(0., "~/Downloads/shares-everything.img", "Another file has the same bytes, and they are counted there.");
    b.small_files(4.);
    b.disk(994., 9.)
}

fn missing_kind() -> Sample {
    let (mut b, mut dice) = (Builder::new(), Dice(11));
    for name in &TINY[..6] {
        let size = 1. + dice.roll() * 20.;
        project(&mut b, name, size, &mut dice);
    }
    b.small_files(40.);
    b.disk(500., 12.)
}

fn empty() -> Sample {
    Builder::new().disk(500., 60.)
}

/// Names and paths that are hard to show.
fn names() -> Sample {
    let (mut b, mut dice) = (Builder::new(), Dice(13));
    let names = [
        "项目文件夹备份二零二六年十二月的最终版本",
        "مشروع إدارة الملفات القديمة",
        "👩‍👩‍👧‍👦 family 🏕️ photos 🇳🇿 2026",
        "ひらがなとカタカナ",
        "two\nlines\tand a tab",
        "photo\u{202e}gnp.exe",
        "עברית and English",
        "e\u{301}cole-de-the\u{301}\u{302}\u{303}\u{304}",
        " ",
        "-",
        "a-name-that-goes-on-and-on-and-never-seems-to-end-because-someone-wrote-a-whole-sentence-into-it-and-then-another-one-2026-12-24-final-final",
        "averylongnamewithoutanyplacetobreakitwhichhappensmoreoftenthanonewouldthinkinpractice",
    ];
    for (at, name) in names.into_iter().enumerate() {
        project(&mut b, name, 60. / (at + 1) as f64, &mut dice);
    }
    // One where everything is long at once, and with a lot to do.
    let name = "a-name-as-long-as-a-file-system-allows-".repeat(6);
    let place = format!("~/{}{name}", "code/for-somebody-else/in-a-folder-of-its-own/".repeat(3));
    let work = |at: usize| {
        let why = if at < 4 { suggested("Merged 3 weeks ago") } else { your_call("2 commits not merged") };
        worktree("the-long-one", &format!("some-of-the-work-{at}"), 0.7, why)
    };
    b.parts(PROJECTS, &name, Some(home(&place)), (1..9).map(work).collect());
    b.app("微信", 0.4, 12.3, 3.2);
    let bytes_name = PathBuf::from(HOME).join("Downloads").join(OsStr::from_bytes(b"caf\xe9-\xff\xfe-backup.tar"));
    let shown = bytes_name.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    b.add(REST, "bytes", &shown, Some(bytes_name), Contents::File { size: bytes(31.), note: None });
    let deep = format!("~/{}/out", (1..60).map(|at| format!("level-{at}")).collect::<Vec<_>>().join("/"));
    b.folder(24., &deep, Facts::default());
    b.small_files(20.);
    b.disk(994., 14.)
}

/// A project where cleaning up runs into problems, and one whose steps can't be worked out.
fn trouble() -> Sample {
    let mut b = Builder::new();
    let name = "leaky-boat";
    let mut parts = Vec::new();
    let mut add = |branch: &str, gb: f64, trouble: Option<Trouble>| {
        let (part, facts) = worktree(name, branch, gb, suggested("Merged 3 weeks ago"));
        parts.push((part, Facts { trouble, ..facts }));
    };
    add("patched", 14., None);
    add("in-use", 11., Some(Trouble::Skip("A server is running in it.".to_owned())));
    add("bailing", 9., None);
    add("owned-by-root", 7., Some(Trouble::Fail("Permission denied for build/cache.".to_owned())));
    add("never-reached", 5., None);
    parts.push((part("main", "main folder", &WORKTREE, Some(2.), None, &[]), Facts::default()));
    b.parts(PROJECTS, name, Some(home("~/code/leaky-boat")), parts);
    let (part, facts) = worktree("unplugged-drive", "on-a-usb-stick", 8., suggested("Merged 5 weeks ago"));
    let facts = Facts { blocked: Some("The drive it is on isn't connected.".to_owned()), ..facts };
    b.parts(PROJECTS, "unplugged-drive", Some(home("~/code/unplugged-drive")), vec![(part, facts)]);
    let (part, facts) = worktree("half-a-copy", "broken-index", 6., suggested("Merged 7 weeks ago"));
    let facts = Facts { has_no_plan: Some("Git can't read the index of broken-index.".to_owned()), ..facts };
    b.parts(PROJECTS, "half-a-copy", Some(home("~/code/half-a-copy")), vec![(part, facts)]);
    b.small_files(20.);
    b.disk(200., 6.)
}

fn folders() -> Sample {
    let mut b = Builder::new();
    large_folders(&mut b, 1.);
    let mount = "/home/robin/scratch/old-backups/copy-of-the-old-laptop-from-before-the-move/pictures-and-videos/\
                 holidays/lake-trip-with-everybody/originals-that-were-never-sorted/external-drive";
    let blocked = Some(format!("Another disk or folder is connected inside, at {mount}"));
    b.folder(6.2, "~/scratch/old-backups", Facts { blocked, ..Facts::default() });
    b.file(9., "~/scratch/crash/core", "Last opened 3 weeks ago.");
    b.small_files(12.);
    b.disk(200., 6.)
}

/// The files add up to more than the disk says is used.
fn over() -> Sample {
    let (mut b, mut dice) = (Builder::new(), Dice(17));
    project(&mut b, "copies-of-copies", 420., &mut dice);
    b.small_files(60.);
    let mut sample = b.disk(500., 0.);
    sample.disk.free = bytes(90.);
    sample.disk.unreadable.clear();
    sample
}
