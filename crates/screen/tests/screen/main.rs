//! What a user can see and do, in windows without a display.
#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a failed step must stop the test")]

#[path = "../../examples/sample/disks.rs"]
mod disks;
#[path = "../../examples/sample/pretend.rs"]
#[expect(dead_code, reason = "the tests decide what goes wrong themselves")]
mod pretend;

mod keyboard;
mod moving;
mod news;
mod removing;
mod seeing;

use std::{cell::RefCell, rc::Rc, time::Duration};

use gpui_kit::{
    AnyWindowHandle, AppContext as _, Entity, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput, Point,
    ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, Window,
    base::Root,
    point, px, size,
    test::{ElementSnapshot, TestEventExt as _, TestQueryExt as _, TestWindowExt as _},
};
use reclaim_screen::{
    SMALLEST, Screen,
    data::{Confirmed, Event, News, Progress, Run, View},
};

use crate::{
    disks::{DISKS, MadeUp, Sample, Trouble},
    pretend::Job,
};

/// The screen in a window, with everything it asked for.
struct Test<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    screen: Entity<Screen>,
    made_up: MadeUp,
    sample: Rc<Sample>,
    events: Rc<RefCell<Vec<Event>>>,
}

impl<'a> Test<'a> {
    fn open(cx: &'a mut TestAppContext, disk: &str, view: View) -> Self {
        Self::open_with(cx, disk, view, (900., 680.))
    }

    fn open_with(cx: &'a mut TestAppContext, disk: &str, view: View, (width, height): (f32, f32)) -> Self {
        cx.update(|cx| {
            gpui_kit::init(cx);
            reclaim_screen::init(cx).unwrap();
        });
        let (_, made_up) = DISKS.into_iter().find(|(name, _)| *name == disk).unwrap();
        let sample = Rc::new(made_up(false));
        let events = Rc::new(RefCell::new(Vec::new()));
        let mut opened = None;
        let window = cx.open_window(size(px(width), px(height)), |window, cx| {
            let screen =
                cx.new(|cx| Screen::new(sample.disk.clone(), sample.clone(), News::default(), view, window, cx));
            let seen = events.clone();
            cx.subscribe(&screen, move |_: &mut Root, _, event: &Event, _| seen.borrow_mut().push(event.clone()))
                .detach();
            opened = Some(screen.clone());
            Root::new(screen, window, cx)
        });
        let mut test = Self { cx, window: window.into(), screen: opened.unwrap(), made_up, sample, events };
        VisualTestContext::from_window(test.window, test.cx).simulate_accessibility_activation();
        // Only the window in front is told what has the keyboard.
        test.in_window(|window, _| window.activate_window());
        test.wait();
        test
    }

    fn in_window<R>(&mut self, run: impl FnOnce(&mut Window, &mut gpui_kit::App) -> R) -> R {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let result = run(window, cx);
                window.render_frame(cx);
                result
            })
            .unwrap()
    }

    /// Lets everything come to rest.
    fn wait(&mut self) {
        self.pass(2_000);
    }

    fn pass(&mut self, ms: u64) {
        self.cx.executor().advance_clock(Duration::from_millis(ms));
        self.in_window(|_, _| ());
    }

    fn try_see(&mut self, label: &str) -> Option<ElementSnapshot> {
        self.in_window(|window, _| window.find_all_by_label(label).into_iter().next())
    }

    #[track_caller]
    fn see(&mut self, label: &str) -> ElementSnapshot {
        let seen = self.try_see(label);
        seen.unwrap_or_else(|| panic!("nothing says {label:?}. There is {:#?}", self.labels()))
    }

    /// Everything on the screen by its accessible name.
    fn labels(&mut self) -> Vec<String> {
        self.in_window(|window, _| {
            window.elements().iter().filter_map(|element| element.label().map(ToOwned::to_owned)).collect()
        })
    }

    #[track_caller]
    fn starting(&mut self, start: &str) -> ElementSnapshot {
        let label = self.labels().into_iter().find(|label| label.starts_with(start));
        let label = label.unwrap_or_else(|| panic!("nothing starts with {start:?}. There is {:#?}", self.labels()));
        self.see(&label)
    }

    fn click_at(&mut self, at: Point<Pixels>, count: usize) {
        for nth in 1..=count {
            self.click_nth(at, nth);
        }
    }

    /// Clicks once, as the first, second or later click of a quick series.
    fn click_nth(&mut self, at: Point<Pixels>, nth: usize) {
        self.hold(at, nth);
        self.let_go(at, nth);
    }

    /// Presses the mouse button and keeps it down.
    fn hold(&mut self, at: Point<Pixels>, nth: usize) {
        self.in_window(|window, cx| {
            window.pointer_move(at, None, cx);
            let (button, position, click_count) = (MouseButton::Left, at, nth);
            let down = MouseDownEvent { button, position, click_count, ..MouseDownEvent::default() };
            window.dispatch_event(PlatformInput::MouseDown(down), cx);
        });
    }

    fn let_go(&mut self, at: Point<Pixels>, nth: usize) {
        self.in_window(|window, cx| {
            let (button, position, click_count) = (MouseButton::Left, at, nth);
            let up = MouseUpEvent { button, position, click_count, ..MouseUpEvent::default() };
            window.dispatch_event(PlatformInput::MouseUp(up), cx);
        });
        self.cx.run_until_parked();
    }

    /// Turns the wheel, down for a negative number of pixels.
    fn wheel(&mut self, at: Point<Pixels>, pixels: f32) {
        self.in_window(|window, cx| {
            window.pointer_move(at, None, cx);
            let delta = ScrollDelta::Pixels(point(px(0.), px(pixels)));
            let wheel = ScrollEvent { position: at, delta, ..ScrollEvent::default() };
            window.dispatch_event(PlatformInput::Scroll(wheel), cx);
        });
        self.wait();
    }

    /// Clicks what starts with this, and lets everything come to rest.
    #[track_caller]
    fn click(&mut self, start: &str) {
        self.scroll_to(start);
        let at = self.starting(start).bounds().center();
        self.click_at(at, 1);
        self.wait();
    }

    /// Turns the wheel over the list until this comes into view, if it is further down.
    fn scroll_to(&mut self, start: &str) {
        for _ in 0..30 {
            let Some(list) = self
                .labels()
                .into_iter()
                .find(|label| label.starts_with("Contents of "))
                .and_then(|label| self.try_see(&label))
                .map(|list| list.bounds())
            else {
                return;
            };
            let label = self.labels().into_iter().find(|label| label.starts_with(start));
            let is_there = label.is_some_and(|label| {
                let it = self.see(&label);
                let (top, middle) = (it.bounds().top(), it.bounds().center().y);
                it.visible() && (middle < list.bottom() || top >= list.bottom())
            });
            if is_there {
                return;
            }
            self.wheel(list.center(), -200.);
        }
    }

    fn press(&mut self, keys: &[&str]) {
        for key in keys {
            self.in_window(|window, cx| window.press(key, cx));
            self.cx.run_until_parked();
        }
        self.wait();
    }

    /// Presses an arrow key until something that starts with this has the keyboard.
    #[track_caller]
    fn arrow_to(&mut self, key: &str, start: &str) {
        for _ in 0..200 {
            if self.focused().is_some_and(|name| name.starts_with(start)) {
                return;
            }
            self.press(&[key]);
        }
        panic!("the {key} key never got to {start:?}. There is {:#?}", self.labels());
    }

    /// What a screen reader is told about the window.
    fn tree(&mut self) -> serde_json::Value {
        let tree = self.in_window(|window, _| window.debug_a11y_tree_json());
        serde_json::from_str(&tree.expect("there is no accessibility tree")).unwrap()
    }

    /// Everything a screen reader is told about what has the keyboard.
    fn about_focused(&mut self) -> serde_json::Value {
        let tree = self.tree();
        let focus = tree["active_descendant_focus"].as_str().or(tree["gpui_focus"].as_str()).unwrap();
        tree["nodes"][focus]["aria"].clone()
    }

    /// The name of what has the keyboard.
    fn focused(&mut self) -> Option<String> {
        let tree = self.tree();
        let focus = tree["active_descendant_focus"].as_str().or(tree["gpui_focus"].as_str())?;
        tree["nodes"][focus]["aria"]["label"].as_str().map(ToOwned::to_owned)
    }

    /// Presses the Tab key until something that starts with this has the keyboard.
    #[track_caller]
    fn tab_to(&mut self, start: &str) {
        let mut seen = Vec::new();
        for _ in 0..30 {
            self.press(&["tab"]);
            let focused = self.focused();
            if focused.as_ref().is_some_and(|label| label.starts_with(start)) {
                return;
            }
            seen.push(focused);
        }
        panic!("the Tab key never got to {start:?}, only to {seen:#?}");
    }

    /// Everything that can be used has a name.
    fn check_names(&mut self) {
        let tree = self.tree();
        for (_, node) in tree["nodes"].as_object().unwrap() {
            let label = node["aria"]["label"].as_str().unwrap_or_default();
            assert!(node["aria"]["on_action"].is_null() || !label.trim().is_empty(), "no name for {node:#}");
        }
    }

    fn prepared(&self) -> reclaim_screen::data::Request {
        let events = self.events.borrow();
        let request = events.iter().rev().find_map(|event| match event {
            Event::Prepare(request) => Some(request.clone()),
            _ => None,
        });
        request.expect("nothing was asked for")
    }

    fn runs(&self) -> usize {
        self.events.borrow().iter().filter(|event| matches!(event, Event::Run(_))).count()
    }

    fn confirmed(&self) -> Confirmed {
        let events = self.events.borrow();
        let confirmed = events.iter().rev().find_map(|event| match event {
            Event::Run(confirmed) => Some(confirmed.clone()),
            _ => None,
        });
        confirmed.expect("nothing was confirmed")
    }

    /// Clicks the last button before anything is removed.
    fn confirm(&mut self) {
        let at = self.in_window(|window, _| window.find("confirm").bounds().center());
        self.click_at(at, 1);
    }

    /// Answers the last request with its plan.
    fn show_plan(&mut self) {
        let request = self.prepared();
        let plan = self.sample.plan(&request);
        let screen = self.screen.clone();
        self.in_window(|window, cx| {
            screen.update(cx, |screen, cx| screen.show_plan(request.id, plan, window, cx));
        });
        self.wait();
    }

    /// Finishes the last run. Something goes wrong with these parts. Returns the finished run.
    fn finish(&mut self, troubles: &[(&str, Trouble)]) -> Run {
        let confirmed = self.confirmed();
        let mut after = (*self.sample).clone();
        for ((_, part), facts) in &mut after.facts {
            let trouble = troubles.iter().find(|(name, _)| part.ends_with(name));
            facts.trouble = trouble.map(|(_, trouble)| trouble.clone());
        }
        let mut job = Job::new(&after, &confirmed);
        let mut run = confirmed.start();
        while job.begin(&mut run) {
            job.carry_out(&mut after, &mut run);
        }
        job.finish(&after, &mut run);
        self.show(after);
        self.show_run(run.clone());
        run
    }

    fn show_run(&mut self, run: Run) {
        let screen = self.screen.clone();
        self.in_window(|window, cx| screen.update(cx, |screen, cx| screen.show_run(run, window, cx)));
        self.wait();
    }

    /// Shows the disk as it is a while later.
    fn later(&mut self) {
        self.show((self.made_up)(true));
    }

    fn show(&mut self, sample: Sample) {
        self.sample = Rc::new(sample);
        let (screen, sample) = (self.screen.clone(), self.sample.clone());
        self.in_window(|window, cx| {
            screen.update(cx, |screen, cx| screen.show(sample.disk.clone(), sample, window, cx));
        });
        self.wait();
    }

    fn tell(&mut self, news: News) {
        let screen = self.screen.clone();
        self.in_window(|_, cx| screen.update(cx, |screen, cx| screen.tell(news, cx)));
    }

    fn resize(&mut self, width: f32, height: f32) {
        self.cx.simulate_window_resize(self.window, size(px(width), px(height)));
        self.in_window(|_, _| ());
    }
}

const VIEWS: [View; 2] = [View::Bubbles, View::List];

/// Opens and closes things on a disk at every size, with the keyboard alone.
fn walk(cx: &mut TestAppContext, name: &str, view: View) {
    let mut test = Test::open(cx, name, view);
    for (width, height) in [(560., 600.), (900., 680.), (1_300., 900.)] {
        test.resize(width, height);
        for key in ["home", "end"] {
            test.press(&[key, "enter"]);
            test.check_names();
            test.press(&["down", "end", "tab", "tab"]);
            assert!(test.focused().is_some(), "the keyboard is nowhere");
            test.press(&["escape"]);
        }
        test.check_names();
    }
}

macro_rules! walks {
    ($($test:ident: $disk:literal,)*) => {
        $(mod $test {
            use super::*;

            #[gpui_kit::test]
            fn bubbles(cx: &mut TestAppContext) {
                walk(cx, $disk, View::Bubbles);
            }

            #[gpui_kit::test]
            fn list(cx: &mut TestAppContext) {
                walk(cx, $disk, View::List);
            }
        })*

        #[test]
        fn every_disk_has_a_walk() {
            assert_eq!([$($disk),*], DISKS.map(|(name, _)| name));
        }
    };
}

walks! {
    walk_big: "big",
    walk_full: "full",
    walk_many: "many",
    walk_crowd: "crowd",
    walk_no_space: "no-space",
    walk_one: "one",
    walk_giant: "giant",
    walk_missing_kind: "missing-kind",
    walk_empty: "empty",
    walk_names: "names",
    walk_trouble: "trouble",
    walk_folders: "folders",
    walk_over: "over",
}
