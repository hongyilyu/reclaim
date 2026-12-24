//! What the app does for whatever view it has: scans, keeps the last good one and says what goes on.
//!
//! The view here is another one than the ring (3e). It only needs what the app gives to every view.

use std::{
    fs::{self, File},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

use gpui_kit::{
    Context, EventEmitter, Global, IntoElement, Render, Role, TestAppContext, TestSupportExt as _, Window,
    base::Button, div, prelude::*,
};
use reclaim_app::{
    Checked, Event, Now, Setup, Shown, View,
    store::{read, save},
};
use reclaim_core::{Disk, Finding, Holder, Kind, Unit, Words};
use reclaim_kinds::ALL;

use crate::{
    fixture::{Fixture, Waits},
    window::Test,
};

/// Says everything in a few lines, with a button for each thing that the user can want.
struct Plain(Option<Shown>);

impl EventEmitter<Event> for Plain {}

/// Says that a view was prepared, as fonts would be.
struct Prepared;

impl Global for Prepared {}

impl View for Plain {
    fn init(cx: &mut gpui_kit::App) -> anyhow::Result<()> {
        cx.set_global(Prepared);
        Ok(())
    }

    fn new(kinds: &'static [&'static dyn Kind], _: &mut Window, cx: &mut Context<Self>) -> Self {
        assert!(cx.has_global::<Prepared>() && !kinds.is_empty());
        Self(None)
    }

    fn show(&mut self, shown: Shown, _: &mut Window, cx: &mut Context<Self>) {
        self.0 = Some(shown);
        cx.notify();
    }

    fn progressed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }
}

impl Render for Plain {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.0.as_ref().unwrap();
        let mut lines = vec![match &shown.now {
            Now::Running(progress) => format!("now: {}", progress.text()),
            Now::Finished => "now: finished".to_owned(),
            Now::Stopped => "now: stopped".to_owned(),
            Now::Failed(reason) => format!("now: {reason}"),
        }];
        lines.push(format!("trouble: {:?}", shown.trouble));
        lines.push(format!("forgets: {:?}", shown.forgets));
        lines.push(format!("remembered: {:?}, has read: {}", shown.remembered, shown.has_read));
        lines.push(shown.last.as_ref().map_or_else(|| "last: none".to_owned(), describe));
        let line = |line: String| div().id(line.clone()).role(Role::Label).aria_label(line).test_support().h_4();
        let button = |name: &'static str, event: Event| {
            let press = cx.listener(move |_, _, _, cx| cx.emit(event.clone()));
            Button::new(name).accessibility_label(name).h_4().w_16().on_click(press)
        };
        let remember = |what: &str| Event::Remember(what.to_owned());
        let buttons = [button("Scan", Event::Scan), button("Stop", Event::Stop)];
        let buttons = buttons.into_iter().chain([button("One", remember("one")), button("Two", remember("two"))]);
        div().size_full().children(lines.into_iter().map(line)).children(buttons)
    }
}

/// Each unit with its size, and what clearing everything frees that grows back.
fn describe(scan: &Checked) -> String {
    let sizes = scan.sizes();
    let megabytes = |bytes: u64| bytes / 1_000_000;
    let units = scan.units.iter().map(|found| {
        let place =
            found.unit.place.as_ref().map(|place| place.strip_prefix(&scan.home).unwrap().display().to_string());
        format!("{} {} {}", found.words.unit.one, place.unwrap_or_default(), megabytes(found.size(&sizes)))
    });
    let parts = scan.units.iter().filter(|found| found.can_be_cleared);
    let parts = parts.flat_map(|found| found.holders().zip(&found.unit.parts));
    let grows_back = parts.filter(|(_, part)| part.finding == Some(Finding::GrowsBack));
    let selected: Vec<Holder> = grows_back.map(|(holder, _)| holder).collect();
    format!("last: {:?} frees {}", units.collect::<Vec<_>>(), megabytes(scan.frees(&selected).at_most))
}

/// The same with 3 MB more in the npm cache.
const NOW_FOUND: &str = "last: [\"language  5\", \"project app 7\"] frees 9";
/// What the fixture has.
const FOUND: &str = "last: [\"language  2\", \"project app 7\"] frees 6";

fn saved(setup: &Setup) -> Option<Checked> {
    read(setup).unwrap().last.unwrap()
}

/// Waits for the first scan that is saved. The window shows a scan before it is.
fn first_saved(setup: &Setup) -> Checked {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(scan) = saved(setup) {
            return scan;
        }
        assert!(Instant::now() < until, "nothing was saved");
        // Longer than the app waits before it tries again, or it might never get the database.
        thread::sleep(Duration::from_millis(50));
    }
}

/// 3e, and trap 16: the home folder is a link here, and a view can tell what is in it all the same.
#[gpui_kit::test]
fn another_view_takes_the_place_of_the_ring(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let link = fixture.path("link");
    std::os::unix::fs::symlink(fixture.path("home"), &link).unwrap();
    let setup = Setup { folder: Some(link.clone()), home: link, ..fixture.setup() };
    let mut test = Test::open::<Plain>(cx, setup);
    test.see(FOUND);
    test.see("now: finished");
    fixture.fill("home/.npm/other", 3);
    test.click("Scan");
    test.see(NOW_FOUND);
}

#[gpui_kit::test]
fn the_last_scan_is_there_before_a_new_one_ends(cx: &mut TestAppContext) {
    // Finds what the others find, and never ends by itself.
    static WAITS: Waits = Waits::new();
    static KINDS: LazyLock<Vec<&'static dyn Kind>> =
        LazyLock::new(|| ALL.iter().copied().chain([&WAITS as &dyn Kind]).collect());
    let fixture = Fixture::new();
    let mut test = Test::open::<Plain>(cx, fixture.setup());
    test.see(FOUND);
    drop(test);
    let before = saved(&fixture.setup());
    assert!(before.is_some(), "closing the window has saved it");

    let mut test = Test::open::<Plain>(cx, fixture.setup_with(&KINDS));
    test.see(FOUND);
    test.see("now: Scanning. 12 files and folders found. Looking at: Waits");
    // Another one can't start now, so stopping this one stops everything.
    test.click("Scan");
    test.see("now: Scanning. ");
    test.click("Stop");
    test.see("now: stopped");
    assert_eq!(WAITS.here.load(Relaxed), 0);
    test.see(FOUND);
    test.click("Stop");
    test.see("now: stopped");
    test.click("Scan");
    test.see("now: Scanning. 12 files and folders found. Looking at: Waits");
    drop(test);
    assert_eq!(WAITS.here.load(Relaxed), 0, "closing the window ends the scan");
    assert_eq!(saved(&fixture.setup()), before);
}

#[gpui_kit::test]
fn a_scan_that_fails_or_finds_nothing_keeps_the_last_good_one(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<Plain>(cx, fixture.setup());
    test.see(FOUND);
    first_saved(&fixture.setup());
    let (home, away) = (fixture.path("home"), fixture.path("away"));
    fs::rename(&home, &away).unwrap();
    let mut fails = |reason: &str| {
        test.click("Scan");
        test.see(&format!("now: {reason}"));
        test.see(FOUND);
        assert_eq!(saved(&fixture.setup()).unwrap().units.len(), 2, "{reason}");
    };
    fails(&format!("{}: No such file", home.display()));
    fs::create_dir(&home).unwrap();
    fails(&format!("{} has nothing on this disk", home.display()));
    // As where a drive or a locked home folder belongs.
    fs::write(home.join("README.txt"), "Nothing to see").unwrap();
    fails("nothing that reclaim knows is left here. Check that every drive is connected");
    fs::remove_dir_all(&home).unwrap();
    fs::rename(&away, &home).unwrap();
    let close = |mode| {
        for folder in ["home/.npm", "home/app"] {
            fs::set_permissions(fixture.path(folder), fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    close(0);
    test.click("Scan");
    test.see("now: nothing that reclaim knows is left here");
    close(0o700);
    test.see(FOUND);
    test.click("Scan");
    test.see("now: finished");
}

/// Without a last scan, a folder with small files is worth showing. It is never saved, because another copy of the app
/// can have found something since.
#[gpui_kit::test]
fn a_scan_that_finds_nothing_is_shown_if_nothing_better_is_known_and_never_saved(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    fs::rename(fixture.path("home"), fixture.path("away")).unwrap();
    fixture.fill("home/notes", 1);
    let mut test = Test::open::<Plain>(cx, fixture.setup());
    test.see("last: [] frees 0");
    assert_eq!(saved(&fixture.setup()), None);

    let better = Checked::new(crate::fixture::scan()).unwrap();
    save(&fixture.setup(), &better).unwrap();
    test.click("Scan");
    test.see("now: Scanning. ");
    test.see("now: finished");
    drop(test);
    assert_eq!(saved(&fixture.setup()), Some(better));
}

/// As if another copy was stopped in the middle of its work.
#[gpui_kit::test]
fn a_last_scan_that_can_not_be_read_is_not_replaced_by_one_with_nothing(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let better = Checked::new(crate::fixture::scan()).unwrap();
    save(&fixture.setup(), &better).unwrap();
    fs::rename(fixture.path("home"), fixture.path("away")).unwrap();
    fixture.fill("home/notes", 1);
    let lock = File::open(fixture.path("data/lock")).unwrap();
    lock.lock().unwrap();
    let mut test = Test::open::<Plain>(cx, fixture.setup());
    test.see("last: [] frees 0");
    test.see("trouble: Some(\"The last scan can't be shown, because another copy of reclaim has had ");
    drop(lock);
    drop(test);
    assert_eq!(saved(&fixture.setup()), Some(better));
}

/// A scan can end before the database could be read, and may only replace what is known.
#[gpui_kit::test]
fn a_new_scan_waits_for_the_last_one(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<Plain>(cx, fixture.setup());
    test.see(FOUND);
    drop(test);
    let lock = File::open(fixture.path("data/lock")).unwrap();
    lock.lock().unwrap();
    fs::rename(fixture.path("home"), fixture.path("away")).unwrap();
    fixture.fill("home/notes", 1);
    let mut test = Test::open::<Plain>(cx, fixture.setup());
    test.see("now: Scanning. 2 of 2");
    test.see("last: none");
    drop(lock);
    test.see(FOUND);
    test.see("now: nothing that reclaim knows is left here");
}

/// Another copy has the database for too long. What was found is shown, and what was saved before stays.
#[gpui_kit::test]
fn a_scan_that_can_not_be_saved_is_shown_and_loses_nothing(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<Plain>(cx, fixture.setup());
    test.see("now: finished");
    let before = Some(first_saved(&fixture.setup()));
    let lock = File::open(fixture.path("data/lock")).unwrap();
    lock.lock().unwrap();
    fixture.fill("home/.npm/other", 3);
    test.click("Scan");
    test.see("trouble: Some(\"This scan isn't saved, because another copy of reclaim has had ");
    test.see("now: finished");
    test.see(NOW_FOUND);
    drop(lock);
    assert_eq!(saved(&fixture.setup()), before);
    test.click("Scan");
    test.see("trouble: None");
    assert_ne!(saved(&fixture.setup()), before);
}

/// As when the user quits on macOS. Nothing closes the window first there.
#[gpui_kit::test]
fn quitting_with_the_window_open_stops_the_scan_and_waits_for_the_last_one_to_be_saved(cx: &mut TestAppContext) {
    static WAITS: Waits = Waits::new();
    static KINDS: LazyLock<Vec<&'static dyn Kind>> =
        LazyLock::new(|| ALL.iter().copied().chain([&WAITS as &dyn Kind]).collect());
    let fixture = Fixture::new();
    let old = Checked::new(crate::fixture::scan()).unwrap();
    save(&fixture.setup(), &old).unwrap();
    let mut test = Test::open::<Plain>(cx, fixture.setup_with(&KINDS));
    // Once the old scan is shown, only a new one needs the database.
    test.see("last: [\"language  0");
    let lock = File::open(fixture.path("data/lock")).unwrap();
    lock.lock().unwrap();
    // The app waits 3 seconds for the lock from here on, and gets it 0.3 seconds after it has to quit.
    WAITS.may_go_on.store(true, Relaxed);
    test.see(FOUND);
    WAITS.may_go_on.store(false, Relaxed);
    test.click("Scan");
    test.see("now: Scanning. 12 files and folders found. Looking at: Waits");

    let is_free = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(300));
            is_free.store(true, Relaxed);
            drop(lock);
        });
        test.quit();
        assert!(is_free.load(Relaxed), "it didn't wait");
    });
    assert_eq!(WAITS.here.load(Relaxed), 0);
    assert_ne!(saved(&fixture.setup()), Some(old));
}

/// Goes on for a while after the scan was stopped, like a program that a kind waits for.
struct Slow {
    /// How often it started.
    started: AtomicUsize,
    has_ended: AtomicBool,
    folder: Mutex<PathBuf>,
}

impl Kind for Slow {
    fn name(&self) -> &'static str {
        "Slow"
    }

    fn words(&self) -> Words {
        Words::default()
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        let folder = disk.temporary_folder().unwrap();
        fs::write(folder.join("file"), "text").unwrap();
        *self.folder.lock().unwrap() = folder;
        self.started.fetch_add(1, Relaxed);
        thread::sleep(Duration::from_secs(10));
        self.has_ended.store(true, Relaxed);
        Vec::new()
    }
}

/// No other one starts meanwhile, or its result could be taken for that of the new one. Quitting doesn't wait for it
/// longer than decision 88 says, and its temporary files don't stay.
#[gpui_kit::test]
fn a_stopped_scan_that_does_not_end_yet_is_still_the_only_one(cx: &mut TestAppContext) {
    static SLOW: Slow =
        Slow { started: AtomicUsize::new(0), has_ended: AtomicBool::new(false), folder: Mutex::new(PathBuf::new()) };
    static KINDS: [&dyn Kind; 1] = [&SLOW];
    let fixture = Fixture::new();
    // Making a database can take a while on a busy disk, and quitting would wait for that too.
    assert_eq!(saved(&fixture.setup()), None);
    let mut test = Test::open::<Plain>(cx, fixture.setup_with(&KINDS));
    test.see("now: Scanning. 12 files and folders found. Looking at: Slow");
    let until = Instant::now() + Duration::from_secs(20);
    while SLOW.started.load(Relaxed) == 0 {
        assert!(Instant::now() < until, "it can't write into its temporary folder");
        thread::sleep(Duration::from_millis(1));
    }
    test.click("Stop");
    test.click("Scan");
    test.see("now: Stopping the scan");
    let asked = Instant::now();
    test.quit();
    let took = asked.elapsed();
    assert!((2..4).contains(&took.as_secs()), "{took:?}");
    assert_eq!(SLOW.started.load(Relaxed), 1);
    let folder = SLOW.folder.lock().unwrap().clone();
    assert!(folder.is_absolute() && !folder.exists(), "{}", folder.display());
    assert!(!SLOW.has_ended.load(Relaxed), "this has to be while it still works");
}

/// A database of another program stays, and the app works without one.
#[gpui_kit::test]
fn trouble_with_the_database_is_told_until_it_is_over(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let file = fixture.path("data/reclaim.sqlite");
    fs::create_dir(fixture.path("data")).unwrap();
    fs::write(&file, "My notes").unwrap();
    let mut test = Test::open::<Plain>(cx, fixture.setup());
    test.see(FOUND);
    test.see("trouble: Some(\"This scan isn't saved, because ");
    assert_eq!(fs::read_to_string(&file).unwrap(), "My notes");
    fs::remove_file(&file).unwrap();
    test.click("Scan");
    test.see("trouble: None");
    assert!(saved(&fixture.setup()).is_some());
}

/// The scan in the database is of a kind that this version doesn't have.
#[gpui_kit::test]
fn a_damaged_scan_is_told_until_the_next_one_is_saved(cx: &mut TestAppContext) {
    static WAITS: Waits = Waits::new();
    static KINDS: [&dyn Kind; 1] = [&WAITS];
    let fixture = Fixture::new();
    save(&fixture.setup(), &Checked::new(crate::fixture::scan()).unwrap()).unwrap();
    let mut test = Test::open::<Plain>(cx, fixture.setup_with(&KINDS));
    test.see("trouble: Some(\"The last scan can't be shown, because the saved scan is damaged: there is no kind");
    test.see("last: none");
    test.click("Stop");
    test.see("now: stopped");
    drop(test);
    let mut test = Test::open::<Plain>(cx, fixture.setup());
    test.see(FOUND);
    test.see("trouble: None");
}

/// Finds nothing, and can't say what the units in a saved scan are called.
struct Speechless;

impl Kind for Speechless {
    fn name(&self) -> &'static str {
        "Package caches"
    }

    fn words(&self) -> Words {
        panic!("this is part of the test")
    }

    fn find(&self, _: &Disk) -> Vec<Unit> {
        Vec::new()
    }
}

#[gpui_kit::test]
fn a_mistake_while_the_last_scan_is_read_is_told_and_new_ones_are_shown(cx: &mut TestAppContext) {
    static KINDS: [&dyn Kind; 1] = [&Speechless];
    let fixture = Fixture::new();
    let better = Checked::new(crate::fixture::scan()).unwrap();
    save(&fixture.setup(), &better).unwrap();
    let mut test = Test::open::<Plain>(cx, fixture.setup_with(&KINDS));
    test.see("last: [] frees 0");
    test.see("trouble: Some(\"Scans aren't saved anymore, because something went wrong in the app\")");
    drop(test);
    assert_eq!(saved(&fixture.setup()), Some(better));
}

/// Fails the first time, as if there was a mistake in a kind.
struct Stumbles(AtomicUsize);

impl Kind for Stumbles {
    fn name(&self) -> &'static str {
        "Stumbles"
    }

    fn words(&self) -> Words {
        Words::default()
    }

    fn find(&self, _: &Disk) -> Vec<Unit> {
        assert!(self.0.fetch_add(1, Relaxed) > 0, "this is part of the test");
        Vec::new()
    }
}

#[gpui_kit::test]
fn a_mistake_in_a_kind_is_a_scan_that_did_not_work(cx: &mut TestAppContext) {
    static STUMBLE: Stumbles = Stumbles(AtomicUsize::new(0));
    static STUMBLES: [&dyn Kind; 1] = [&STUMBLE];
    let fixture = Fixture::new();
    let setup = fixture.setup_with(&STUMBLES);
    let mut test = Test::open::<Plain>(cx, setup.clone());
    test.see("now: something went wrong in the app");
    assert_eq!(saved(&setup), None);
    test.click("Scan");
    test.see("now: finished");
}

#[gpui_kit::test]
fn what_a_view_remembers_is_there_the_next_time(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<Plain>(cx, fixture.setup());
    test.see("remembered: None, has read: true");
    test.click("One");
    test.click("Two");
    drop(test);
    let mut test = Test::open::<Plain>(cx, fixture.setup());
    test.see("remembered: Some(\"two\"), has read: true");
}

/// What is wrong with the scans has nothing to do with what the view remembers, and each is told until it is over.
#[gpui_kit::test]
fn a_view_that_can_not_remember_says_so_until_it_can(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<Plain>(cx, fixture.setup());
    test.see("now: finished");
    while saved(&fixture.setup()).is_none() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let file = fixture.path("data/reclaim.sqlite");
    let allow = |mode| fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
    let (forgets, unsaved) = (
        "forgets: Some(\"What you picked is forgotten once the window is closed, because ",
        "trouble: Some(\"This scan",
    );
    allow(0o400);
    test.click("One");
    test.see(forgets);
    test.see("trouble: None");
    test.click("Scan");
    test.see(unsaved);
    test.see(forgets);
    allow(0o600);
    test.click("Two");
    test.see("forgets: None");
    test.see(unsaved);
    allow(0o400);
    test.click("One");
    test.see(forgets);
    allow(0o600);
    test.click("Scan");
    test.see("trouble: None");
    test.see(forgets);
}
