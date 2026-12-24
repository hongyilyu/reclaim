//! The app in a window without a display. Scanning and saving are real, on a made-up home folder.

use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    thread,
    time::{Duration, Instant},
};

use gpui_kit::{
    AnyWindowHandle, AppContext as _, ScrollDelta, TestAppContext, Window,
    base::Root,
    point, px, size,
    test::{ElementSnapshot, TestQueryExt as _, TestWindowExt as _},
};
use reclaim_app::{App, Setup, View, list::List, store::read};
use reclaim_core::{Disk, Kind, Unit, Words};
use reclaim_kinds::ALL;

use crate::fixture::{Fixture, Waits};

pub struct Test<'a> {
    pub cx: &'a mut TestAppContext,
    pub window: AnyWindowHandle,
}

impl<'a> Test<'a> {
    pub fn open<V: View>(cx: &'a mut TestAppContext, setup: Setup) -> Self {
        // The scan and the database have threads of their own, which GPUI's made-up clock doesn't know.
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(700.), px(600.)), |window, cx| {
            let app = cx.new(|cx| App::<V>::new(setup, window, cx));
            Root::new(app, window, cx)
        });
        let mut test = Self { cx, window: window.into() };
        test.within(|window, _| window.activate_window());
        test
    }

    pub fn within<R>(&mut self, run: impl FnOnce(&mut Window, &mut gpui_kit::App) -> R) -> R {
        let run = |_, window: &mut Window, cx: &mut gpui_kit::App| {
            window.render_frame(cx);
            let result = run(window, cx);
            window.render_frame(cx);
            result
        };
        self.cx.update_window(self.window, run).unwrap()
    }

    pub fn labels(&mut self) -> Vec<String> {
        self.within(|window, _| {
            window.elements().iter().filter_map(|element| element.label().map(str::to_owned)).collect()
        })
    }

    fn look(&mut self, start: &str) -> Option<ElementSnapshot> {
        self.within(|window, _| {
            window
                .elements()
                .iter()
                .find(|element| element.label().is_some_and(|label| label.starts_with(start)))
                .cloned()
        })
    }

    /// Waits until something on the screen starts with this.
    #[track_caller]
    pub fn see(&mut self, start: &str) -> ElementSnapshot {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(seen) = self.look(start) {
                return seen;
            }
            assert!(Instant::now() < until, "nothing starts with {start:?}. There is {:#?}", self.labels());
            thread::sleep(Duration::from_millis(5));
            self.cx.executor().advance_clock(Duration::from_millis(100));
        }
    }

    #[track_caller]
    pub fn misses(&mut self, start: &str) {
        assert!(self.look(start).is_none(), "{start:?} shouldn't be in {:#?}", self.labels());
    }

    #[track_caller]
    pub fn click(&mut self, start: &str) {
        let at = self.see(start).bounds().center();
        self.cx.simulate_click_at(self.window, at);
    }

    pub fn press(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.within(|window, cx| window.press(key, cx));
        }
    }

    /// The labels of the rows, from the top.
    fn rows(&mut self) -> Vec<String> {
        let mut labels = self.labels();
        labels.retain(|label| label.contains(", ") && !label.starts_with("This is"));
        labels
    }
}

trait ClickAt {
    fn simulate_click_at(&mut self, window: AnyWindowHandle, at: gpui_kit::Point<gpui_kit::Pixels>);
}

impl ClickAt for TestAppContext {
    fn simulate_click_at(&mut self, window: AnyWindowHandle, at: gpui_kit::Point<gpui_kit::Pixels>) {
        gpui_kit::VisualTestContext::from_window(window, self).simulate_click(at, gpui_kit::Modifiers::default());
    }
}

#[gpui_kit::test]
fn units_come_by_size_and_open_with_the_mouse_and_with_keys(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<List>(cx, fixture.setup());
    test.see("This is ");
    let rows = test.rows();
    let start = |row: &String| row.split(", ").next().unwrap().to_owned();
    let expected = ["app", "Node", "Everything else", "Free space", "The rest of the disk", "Size of the disk"];
    assert_eq!(rows.iter().map(start).collect::<Vec<_>>(), expected);
    let project = format!("app, 7.0 MB. Project at {}", fixture.path("home/app").display());
    assert_eq!(rows[..2], [project.as_str(), "Node, 2.0 MB. Package caches"]);
    assert!(rows[4].contains("Is outside of the folder that was scanned"), "{rows:?}");

    test.click("app, ");
    test.see("Build output, 4.0 MB. 1 build output. Comes back when you build again.");
    test.see("Main checkout, 3.0 MB");
    test.misses("Node, ");
    test.click("Back to the list");
    test.see("Node, ");
    test.press("down enter");
    test.see("Can be cleared, 2.0 MB. 1 cache");
    test.misses("Suggested");
    test.press("escape up enter");
    test.see("Main checkout, 3.0 MB");
}

#[gpui_kit::test]
fn the_last_scan_is_there_before_a_new_one_ends(cx: &mut TestAppContext) {
    static WAITS: [&dyn Kind; 1] = [&Waits];
    let fixture = Fixture::new();
    let mut test = Test::open::<List>(cx, fixture.setup());
    test.see("app, 7.0 MB");
    test.see("Scan again");
    test.cx.update_window(test.window, |_, window, _| window.remove_window()).unwrap();
    test.cx.run_until_parked();
    // Closing the window has saved it.
    assert!(read(&fixture.place(), ALL).unwrap().is_some());

    // The scan that never ends knows the other kinds too, or it couldn't read what they found.
    static ALL_AND_WAITS: std::sync::LazyLock<Vec<&'static dyn Kind>> =
        std::sync::LazyLock::new(|| ALL.iter().chain(&WAITS).copied().collect());
    let mut test = Test::open::<List>(test.cx, fixture.setup_with(&ALL_AND_WAITS));
    test.see("app, 7.0 MB");
    test.see("Stop");
    assert!(test.see("This is ").label().unwrap().contains("Scanning. "));
    test.see("This is");
    test.click("Stop");
    assert!(test.see("Scan again").visible());
    assert!(test.see("This is ").label().unwrap().ends_with("The scan was stopped."));
    test.see("app, 7.0 MB");
}

#[gpui_kit::test]
fn a_scan_that_fails_says_why_and_keeps_the_last_good_one(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<List>(cx, fixture.setup());
    test.see("Scan again");
    test.see("app, 7.0 MB");
    let (home, away) = (fixture.path("home"), fixture.path("away"));
    fs::rename(&home, &away).unwrap();
    let mut fails = |reason: &str| {
        test.click("Scan again");
        test.see("Stop");
        test.see("Scan again");
        let news = test.see("This is ").label().unwrap().to_owned();
        assert!(news.contains("The scan didn't work: ") && news.contains(reason), "{news}");
        test.see("app, 7.0 MB");
        let saved = read(&fixture.place(), ALL).unwrap().unwrap();
        assert_eq!(saved.scan.units.len(), 2);
    };
    fails("No such file");
    fs::create_dir(&home).unwrap();
    fails("has nothing on this disk");
    fs::remove_dir(&home).unwrap();
    fs::rename(&away, &home).unwrap();
    test.click("Scan again");
    test.see("Stop");
    test.see("Scan again");
    test.misses("The scan didn't work");
}

#[gpui_kit::test]
fn what_is_open_stays_open_when_a_scan_brings_something_new(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<List>(cx, fixture.setup());
    test.see("Scan again");
    test.click("Node, ");
    test.see("npm cache, 2.0 MB");
    fixture.fill("home/.npm/other", 6);
    test.click("Scan again");
    test.see("npm cache, 8.0 MB");
    test.press("escape");
    assert!(test.see("Node, 8.0 MB").bounds().top() < test.see("app, 7.0 MB").bounds().top());

    test.click("Node, ");
    fs::remove_dir_all(fixture.path("home/.npm")).unwrap();
    test.see("Scan again");
    test.click("Scan again");
    test.see("app, 7.0 MB");
    test.misses("Node, ");
}

#[gpui_kit::test]
fn a_long_list_scrolls_to_its_end_with_keys_and_with_the_wheel(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    (0..300).for_each(|number| fixture.project(&format!("project-{number}"), 0));
    let mut test = Test::open::<List>(cx, fixture.setup());
    test.see("app, 7.0 MB");
    test.misses("Size of the disk");
    test.press("end");
    test.see("Size of the disk");
    test.misses("app, ");
    test.press("up up up up up enter");
    test.see("Back to the list");
    test.see("Main checkout, ");
    test.press("escape");
    test.see("Size of the disk");
    test.press("home");
    test.see("app, 7.0 MB");
    test.within(|window, cx| window.scroll("list", ScrollDelta::Pixels(point(px(0.), px(-99_999.))), cx));
    test.see("Size of the disk");
}

/// A database of another program stays, and the app works without one.
#[gpui_kit::test]
fn trouble_with_the_database_is_told_and_the_scan_is_shown(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    fs::create_dir(fixture.path("data")).unwrap();
    fs::write(fixture.path("data/reclaim.sqlite"), "My notes").unwrap();
    let mut test = Test::open::<List>(cx, fixture.setup());
    test.see("app, 7.0 MB");
    let until = Instant::now() + Duration::from_secs(20);
    while !test.see("This is ").label().unwrap().contains("This scan isn't saved, because ") {
        assert!(Instant::now() < until);
        test.cx.executor().advance_clock(Duration::from_millis(100));
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(fs::read_to_string(fixture.path("data/reclaim.sqlite")).unwrap(), "My notes");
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
    let mut test = Test::open::<List>(cx, fixture.setup_with(&STUMBLES));
    test.see("The scan didn't work: something went wrong in the app.");
    assert_eq!(read(&fixture.place(), &STUMBLES).unwrap(), None);
    test.click("Scan again");
    test.see("Everything else, ");
}
