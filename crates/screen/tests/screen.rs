//! What a user can see and do, in windows without a display.
#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a failed step must stop the test")]

#[path = "../examples/sample/disks.rs"]
#[expect(dead_code, reason = "the tests decide what goes wrong themselves")]
mod disks;
#[path = "../examples/sample/pretend.rs"]
#[expect(dead_code, reason = "the tests decide what goes wrong themselves")]
mod pretend;

use std::{cell::RefCell, rc::Rc, time::Duration};

use gpui_kit::{
    AnyWindowHandle, AppContext as _, Entity, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, Window,
    base::Root,
    point, px, size,
    test::{ElementSnapshot, TestEventExt as _, TestQueryExt as _, TestWindowExt as _},
};
use reclaim_screen::{
    SMALLEST, Screen,
    data::{Confirmed, Event, Progress, Run, View},
};

use crate::{
    disks::{DISKS, Sample},
    pretend::Job,
};

/// The screen in a window, with everything it asked for.
struct Test<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    screen: Entity<Screen>,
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
        let (_, sample) = DISKS.into_iter().find(|(name, _)| *name == disk).unwrap();
        let sample = Rc::new(sample());
        let events = Rc::new(RefCell::new(Vec::new()));
        let mut opened = None;
        let window = cx.open_window(size(px(width), px(height)), |window, cx| {
            let screen = cx.new(|cx| Screen::new(sample.disk.clone(), sample.clone(), view, window, cx));
            let seen = events.clone();
            cx.subscribe(&screen, move |_: &mut Root, _, event: &Event, _| seen.borrow_mut().push(event.clone()))
                .detach();
            opened = Some(screen.clone());
            Root::new(screen, window, cx)
        });
        let mut test = Self { cx, window: window.into(), screen: opened.unwrap(), sample, events };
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
        self.in_window(|window, cx| {
            window.pointer_move(at, None, cx);
            {
                let (down, up) = (
                    gpui_kit::MouseDownEvent {
                        button: MouseButton::Left,
                        position: at,
                        click_count: nth,
                        ..Default::default()
                    },
                    gpui_kit::MouseUpEvent {
                        button: MouseButton::Left,
                        position: at,
                        click_count: nth,
                        ..Default::default()
                    },
                );
                window.dispatch_event(gpui_kit::PlatformInput::MouseDown(down), cx);
                window.render_frame(cx);
                window.dispatch_event(gpui_kit::PlatformInput::MouseUp(up), cx);
                window.render_frame(cx);
            }
        });
        self.cx.run_until_parked();
    }

    /// Clicks what starts with this, and lets everything come to rest.
    #[track_caller]
    fn click(&mut self, start: &str) {
        let at = self.starting(start).bounds().center();
        self.click_at(at, 1);
        self.wait();
    }

    fn press(&mut self, keys: &[&str]) {
        for key in keys {
            self.in_window(|window, cx| window.press(key, cx));
            self.cx.run_until_parked();
        }
        self.wait();
    }

    /// What a screen reader is told about the window.
    fn tree(&mut self) -> serde_json::Value {
        let tree = self.in_window(|window, _| window.debug_a11y_tree_json());
        serde_json::from_str(&tree.expect("there is no accessibility tree")).unwrap()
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

    /// Finishes the last run, with these steps of the plan not done. Returns the finished run.
    fn finish(&mut self, not_done: &[(usize, Progress)]) -> Run {
        let confirmed = self.confirmed();
        let job = Job::new(&self.sample, &confirmed);
        let mut run = confirmed.start();
        run.recovery = run.recovery.map(|_| Progress::Done);
        for (at, step) in run.steps.iter_mut().enumerate() {
            let other = not_done.iter().find(|(other, _)| *other == at);
            step.1 = other.map_or(Progress::Done, |(_, progress)| progress.clone());
        }
        let after = job.finish(&self.sample, &mut run);
        self.show(after);
        self.show_run(run.clone());
        run
    }

    fn show_run(&mut self, run: Run) {
        let screen = self.screen.clone();
        self.in_window(|window, cx| screen.update(cx, |screen, cx| screen.show_run(run, window, cx)));
        self.wait();
    }

    fn show(&mut self, sample: Sample) {
        self.sample = Rc::new(sample);
        let (screen, sample) = (self.screen.clone(), self.sample.clone());
        self.in_window(|window, cx| {
            screen.update(cx, |screen, cx| screen.show(sample.disk.clone(), sample, window, cx));
        });
        self.wait();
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

#[gpui_kit::test]
fn free_space_and_every_section_add_up(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    test.see("329 GB free of 994 GB");
    for section in ["Projects, 308 GB", "Applications, 133 GB", "Package caches, 47.0 GB", "Everything else, 151 GB"] {
        test.see(section);
    }
    // 994 is 329 free, 639 in these sections, and 26 that couldn't be read.
    test.see("Couldn't be read, 26.4 GB");
    test.click("List");
    test.see("Projects, 31%");
    test.see("lantern, 187 GB, 71.8 GB suggested, 19%");
}

#[gpui_kit::test]
fn space_that_could_not_be_read_explains_itself_and_offers_nothing(cx: &mut TestAppContext) {
    for view in VIEWS {
        let mut test = Test::open(&mut *cx, "big", view);
        test.click("Couldn't be read, 26.4 GB");
        test.starting("/var/lib/containers. Permission denied");
        test.starting("214 files couldn't be asked");
        let checkboxes = test.in_window(|window, _| window.find_all_by_role(gpui_kit::Role::CheckBox).len());
        assert_eq!(checkboxes, 0);
        assert!(test.try_see("Remove the folder").is_none());
    }
}

#[gpui_kit::test]
fn opening_a_unit_selects_nothing_and_applications_offer_nothing(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::List);
    test.click("lantern, 187 GB");
    let checked = test.in_window(|window, _| {
        let boxes = window.find_all_by_role(gpui_kit::Role::CheckBox);
        assert!(!boxes.is_empty());
        boxes.iter().filter(|element| element.checked() == Some(true)).count()
    });
    assert_eq!(checked, 0);
    test.see("329 GB free of 994 GB");

    test.press(&["escape"]);
    test.click("Phone Simulator, 41.3 GB");
    test.starting("Data, 6.7 GB");
    let checkboxes = test.in_window(|window, _| window.find_all_by_role(gpui_kit::Role::CheckBox).len());
    assert_eq!(checkboxes, 0);
}

#[gpui_kit::test]
fn a_branch_has_no_size_and_promises_no_space(cx: &mut TestAppContext) {
    let mut test = Test::open_with(cx, "big", View::List, (900., 900.));
    test.click("lantern, 187 GB");
    test.see("dark-mode-covers, Merged in #388");
    test.click("dark-mode-covers");
    test.see("329 GB free of 994 GB");
    test.see("Delete 1 branch, frees no space yet");
}

#[gpui_kit::test]
fn a_selection_survives_switching_views_but_not_another_unit(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    test.click("lantern, 187 GB");
    test.click("Select all");
    test.see("5 worktrees and 7 branches selected");
    test.see("329 GB free, 401 GB after this");
    test.click("List");
    test.see("5 worktrees and 7 branches selected");
    test.click("Bubbles");
    test.see("5 worktrees and 7 branches selected");

    test.press(&["escape"]);
    test.click("atlas-mobile, 28.6 GB");
    test.see("329 GB free of 994 GB");
    test.press(&["escape"]);
    test.click("lantern, 187 GB");
    assert!(test.try_see("5 worktrees and 7 branches selected").is_none());
}

#[gpui_kit::test]
fn what_is_not_certain_says_up_to_everywhere(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::List);
    test.click("Node, 21.7 GB");
    test.click("Bun, 3.8 GB");
    test.see("329 GB free, up to 332 GB after this");
    test.click("Clear this cache, frees up to 2.9 GB");
    test.show_plan();
    test.see("up to 2.9 GB freed. Free space goes from 329 GB to up to 332 GB.");
    test.starting("At least 0 B.");
}

#[gpui_kit::test]
fn clearing_two_together_can_free_more_than_each_alone(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::List);
    test.click("Node, 21.7 GB");
    test.click("pnpm, 9.8 GB");
    test.see("Clear this cache, frees 6.1 GB");
    test.click("Bun, 3.8 GB");
    test.see("Clear these caches, frees up to 9.9 GB");
}

/// Opens the big project and asks to remove what is the user's call.
fn plan_for_your_call(test: &mut Test, action: &str) {
    test.resize(900., 1_600.);
    test.click("lantern, 187 GB");
    for part in ["sync-engine", "billing-webhooks", "local-summaries"] {
        test.click(part);
    }
    test.click(action);
    test.show_plan();
    test.resize(900., 2_400.);
    test.wait();
}

#[gpui_kit::test]
fn without_a_recovery_file_everything_that_would_be_lost_is_named(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    plan_for_your_call(&mut test, "Remove 3 worktrees and their branches");
    let ignored = "2 ignored files in billing-webhooks that the recovery file leaves out";
    // With a recovery file only what it doesn't hold is lost.
    test.see(ignored);
    test.see("local/customers.csv");
    assert!(test.try_see("9 commits in sync-engine").is_none());

    test.click("Save a recovery file first");
    for lost in [
        "9 commits in sync-engine",
        "8c1f20e Try another way to page through chapters",
        "Uncommitted changes in 4 files in billing-webhooks",
        "src/billing.rs",
        "The .env of local-summaries",
        "local-summaries/.env",
        ignored,
    ] {
        test.see(lost);
    }
}

#[gpui_kit::test]
fn the_recovery_file_is_on_again_for_the_next_removal(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    plan_for_your_call(&mut test, "Remove 3 worktrees and their branches");
    assert_eq!(test.see("Save a recovery file first").checked(), Some(true));
    test.click("Save a recovery file first");
    assert_eq!(test.see("Save a recovery file first").checked(), Some(false));
    test.click("Go back");
    test.click("Remove 3 worktrees and their branches");
    test.show_plan();
    assert_eq!(test.see("Save a recovery file first").checked(), Some(true));
}

#[gpui_kit::test]
fn nothing_runs_without_the_last_confirmation_and_nothing_runs_twice(cx: &mut TestAppContext) {
    for view in VIEWS {
        let mut test = Test::open_with(&mut *cx, "big", view, (900., 1_000.));
        test.click("lantern, 187 GB");
        test.click("Select all");
        // The second half of a double click lands where the button of the plan appears.
        let at = test.starting("Delete 7 branches").bounds().center();
        test.click_nth(at, 1);
        test.show_plan();
        if view == View::Bubbles {
            let confirm = test.in_window(|window, _| window.find("confirm").bounds());
            assert!(confirm.contains(&at), "{confirm:?} isn't under the pointer at {at:?}");
        }
        test.click_nth(at, 2);
        assert_eq!(test.runs(), 0);
        // A key on the plan itself does nothing either.
        test.press(&["enter", "space"]);
        assert_eq!(test.runs(), 0);
        let at = test.in_window(|window, _| window.find("confirm").bounds().center());
        test.click_at(at, 3);
        assert_eq!(test.runs(), 1);
        test.click_at(at, 1);
        test.press(&["enter", "escape"]);
        assert_eq!(test.runs(), 1);
        // Nothing else can be opened while it runs.
        test.click("This laptop");
        test.see("Delete 7 branches");
    }
}

#[gpui_kit::test]
fn the_plan_that_runs_is_the_plan_that_was_shown(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    plan_for_your_call(&mut test, "Remove 3 worktrees, keep their branches");
    test.click("Save a recovery file first");
    test.confirm();
    let events = test.events.borrow();
    let Some(Event::Run(confirmed)) = events.last() else { panic!("nothing runs") };
    assert_eq!(confirmed.request, test.prepared());
    assert_eq!(confirmed.plan, test.sample.plan(&confirmed.request).unwrap());
    assert!(!confirmed.write_recovery);
}

#[gpui_kit::test]
fn a_result_says_what_was_left_out(cx: &mut TestAppContext) {
    let mut test = Test::open_with(cx, "big", View::Bubbles, (900., 1_600.));
    test.click("lantern, 187 GB");
    test.click("Select all");
    test.click("Remove 5 worktrees, keep their branches");
    test.show_plan();
    test.confirm();
    test.finish(&[
        (1, Progress::Skipped("A server is running in it.".into())),
        (3, Progress::Failed("Permission denied.".into())),
        (4, Progress::NotReached),
    ]);
    test.see("Done, except for 3 steps");
    test.see("Open the recovery file at ~/.reclaim/recovery/2026-12-24.tar.zst.");
    test.see("Step 1, Write the recovery file, ~/.reclaim/recovery/2026-12-24.tar.zst, Done");
    test.see("Step 2, Remove the folder, ~/worktrees/lantern/reader-highlights, 17.8 GB, Done");
    test.see(
        "Step 3, Remove the folder, ~/worktrees/lantern/epub-footnotes, 15.1 GB, Left out. A server is running in it.",
    );
    test.starting("Step 5, Remove the folder, ~/worktrees/lantern/settings-rewrite, 12.9 GB, Didn't work.");
    test.starting("Step 6, Remove the folder, ~/worktrees/lantern/fix-cover-crop, 11.4 GB, Not started");
    // Two of five worktrees went, with 17.8 and 14.6 GB.
    test.see("32.4 GB freed. You now have 362 GB free.");
    test.click("Back to lantern");
    test.see("362 GB free of 994 GB");
    test.see("epub-footnotes, 15.1 GB, Merged in #402, 6 weeks ago");
}

#[gpui_kit::test]
fn a_unit_that_is_gone_leads_back_to_where_it_was(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "folders", View::List);
    test.click("frames, 38.2 GB");
    test.see("38.2 GB, 19% of the disk, ~/scratch/frames");
    test.click("Remove the folder, frees 38.2 GB");
    test.show_plan();
    test.see("The folder and everything in it. There is no recovery file for a large folder.");
    assert!(test.try_see("Save a recovery file first").is_none());
    test.confirm();
    test.finish(&[]);
    test.see("Done");
    test.click("Back to This laptop");
    test.starting("Small files, 12.0 GB");
}

#[gpui_kit::test]
fn a_large_folder_says_what_is_in_the_way_and_what_would_be_lost(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "folders", View::List);
    test.click("tests/out, 17.4 GB, ~/scratch/tests/out");
    test.see("tests/out");
    test.starting("Remove the folder isn't possible. The worktree reader-highlights of lantern is inside.");
    test.press(&["escape"]);
    test.click("old-laptop/out, 11.9 GB, ~/Downloads/old-laptop/out");
    test.click("Remove the folder");
    test.show_plan();
    test.see("2 commits in a repository inside it");
    test.see("experiments/fit.py");
}

#[gpui_kit::test]
fn what_cannot_be_done_says_why(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "trouble", View::Bubbles);
    test.click("unplugged-drive");
    test.click("on-a-usb-stick");
    test.see("Remove 1 worktree, keep its branch isn't possible. The drive it is on isn't connected.");
    test.press(&["escape"]);

    test.click("half-a-copy");
    test.click("broken-index");
    test.click("Remove 1 worktree, keep its branch");
    test.show_plan();
    test.see("The steps couldn't be worked out. Git can't read the index of broken-index.");
    test.see("1 worktree selected");
}

#[gpui_kit::test]
fn an_answer_nobody_waits_for_is_ignored(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::List);
    test.click("lantern, 187 GB");
    test.click("reader-highlights");
    test.click("Remove 1 worktree, keep its branch");
    let old = test.prepared();
    test.press(&["escape"]);
    test.click("Remove 1 worktree and its branch");
    let plan = test.sample.plan(&old);
    let screen = test.screen.clone();
    test.in_window(|window, cx| screen.update(cx, |screen, cx| screen.show_plan(old.id, plan, window, cx)));
    test.see("Working out the exact steps.");
}

#[gpui_kit::test]
fn everything_works_with_the_keyboard_alone(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "crowd", View::Bubbles);
    // The keyboard starts on the first bubble.
    test.press(&["tab", "shift-tab"]);
    let first = test.focused().unwrap();
    assert!(first.starts_with("project-0001"), "{first}");
    // The smallest project: into the first section by its name, then to the last bubble.
    test.tab_to("Projects");
    test.press(&["enter", "end"]);
    let smallest = test.focused().unwrap();
    assert!(smallest.starts_with("project-1500, 33 MB"), "{smallest}");
    test.press(&["enter"]);
    test.see("project-1500");
    assert!(test.focused().is_some());
    test.press(&["escape"]);
    assert_eq!(test.focused(), Some(smallest));

    // The same in the list, down to a removal.
    let mut test = Test::open(cx, "big", View::List);
    test.press(&["home", "enter"]);
    test.press(&["space"]);
    test.see("5 worktrees and 7 branches selected");
    test.tab_to("Remove everything selected");
    test.press(&["enter"]);
    test.show_plan();
    assert_eq!(test.focused().as_deref(), Some("What will happen"));
    test.tab_to("Save a recovery file first");
    test.press(&["space"]);
    assert_eq!(test.see("Save a recovery file first").checked(), Some(false));
    test.tab_to("Remove everything selected");
    test.press(&["enter"]);
    assert_eq!(test.runs(), 1);
}

#[gpui_kit::test]
fn going_back_returns_to_the_same_place(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "crowd", View::List);
    test.press(&["end"]);
    let last = test.focused().unwrap();
    test.press(&["enter"]);
    assert_ne!(test.focused().as_ref(), Some(&last));
    test.press(&["escape"]);
    assert_eq!(test.focused().as_ref(), Some(&last), "the last row has the keyboard again");
    assert!(test.see(&last).visible());

    // A row in the middle of the list doesn't move.
    test.press(&["home", "pagedown", "pagedown", "pagedown", "up", "up", "up", "up"]);
    let row = test.focused().unwrap();
    let before = test.see(&row).bounds();
    test.press(&["enter", "escape"]);
    assert_eq!(test.see(&row).bounds(), before);
}

#[gpui_kit::test]
fn newer_data_does_not_move_the_list(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "crowd", View::List);
    test.press(&["pagedown", "pagedown", "pagedown", "pagedown"]);
    let row = test.focused().unwrap();
    let name = row.split(',').next().unwrap().to_owned() + ",";
    let before = test.starting(&name).bounds().top();
    // The second project is gone and comes back under another name at the end.
    test.show(test.sample.later());
    assert_eq!(test.starting(&name).bounds().top(), before);
    assert!(test.focused().unwrap().starts_with(&name));
}

#[gpui_kit::test]
fn the_keyboard_goes_to_the_neighbor_of_a_row_that_is_gone(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "crowd", View::List);
    test.press(&["pagedown", "pagedown", "pagedown", "pagedown"]);
    let gone = test.focused().unwrap();
    test.press(&["down"]);
    let neighbor = test.focused().unwrap();
    test.press(&["up"]);
    let place = test.see(&gone).bounds();
    let mut newer = (*test.sample).clone();
    for section in &mut newer.disk.sections {
        section.units.retain(|unit| !gone.starts_with(&format!("{},", unit.name)));
    }
    test.show(newer);
    assert!(test.try_see(&gone).is_none());
    assert_eq!(test.focused().as_ref(), Some(&neighbor));
    assert_eq!(test.see(&neighbor).bounds().top(), place.top(), "the list doesn't move");
}

#[gpui_kit::test]
fn newer_data_keeps_what_is_open_and_selected(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    test.click("lantern, 187 GB");
    test.click("reader-highlights");
    test.show(test.sample.later());
    test.see("1 worktree selected");
    test.starting("lantern");
}

#[gpui_kit::test]
fn a_plan_is_dropped_when_its_parts_change(cx: &mut TestAppContext) {
    let mut test = Test::open_with(cx, "big", View::List, (900., 1_600.));
    test.click("lantern, 187 GB");
    test.click("target, 41.7 GB");
    test.click("Clear build output");
    test.show_plan();
    // Build output grows in newer data.
    test.show(test.sample.later());
    test.starting("This changed on the disk, so nothing was removed.");
    assert_eq!(test.runs(), 0);
    test.see("1 build folder selected");
}

#[gpui_kit::test]
fn a_unit_that_disappears_says_so(cx: &mut TestAppContext) {
    for view in VIEWS {
        let mut test = Test::open(&mut *cx, "big", view);
        test.click("platform-services-monorepo");
        test.show(test.sample.later());
        test.starting("platform-services-monorepo-with-legacy-billing-and-reporting isn't on the disk anymore.");
        // The 45.6 GB of build output in the biggest project grew by 5%.
        test.starting("lantern, 189 GB, 71.8 GB suggested");
        test.click("There is something to know about this scan");
        assert!(test.labels().iter().all(|label| !label.contains("isn't on the disk anymore")));
    }
}

#[gpui_kit::test]
fn clicks_during_a_movement_go_where_things_are(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    let lantern = test.starting("lantern").bounds().center();
    for pause in [0, 40, 150, 310, 450, 600] {
        test.click_at(lantern, 1);
        test.pass(pause);
        test.in_window(|window, cx| window.press("escape", cx));
        test.pass(pause / 2);
        test.click_at(lantern, 2);
        test.pass(pause);
        test.press(&["escape", "escape", "escape"]);
        test.see("Projects, 308 GB");
        assert_eq!(test.starting("lantern").bounds().center(), lantern, "the bubble is back where it was");
    }
}

#[gpui_kit::test]
fn a_movement_starts_where_things_are(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    let before = test.starting("lantern").bounds();
    let at = test.starting("Projects").bounds().center();
    test.click_at(at, 1);
    assert_eq!(test.starting("lantern, 187 GB").bounds(), before);
    test.press(&["escape"]);

    // An opened unit has 500 of the 900 pixels for its ring, and 636 below the title.
    test.click("lantern");
    test.in_window(|window, cx| window.press("escape", cx));
    let middle = test.starting("lantern, 187 GB").bounds().center();
    assert_eq!(middle, point(px(250.), px(44. + 318.)));
}

#[gpui_kit::test]
fn with_reduced_motion_everything_is_there_at_once(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    test.cx.update(|cx| cx.set_reduce_motion(true));
    for name in ["Projects, 308 GB", "There is something to know about this scan"] {
        let at = test.see(name).bounds().center();
        test.click_at(at, 1);
        assert!(test.try_see("Applications, 133 GB").is_none(), "{name} doesn't stay open");
        let opened = test.labels();
        test.pass(700);
        assert_eq!(test.labels(), opened);
        test.press(&["escape"]);
        test.see(name);
    }
}

#[gpui_kit::test]
fn a_click_next_to_a_small_bubble_still_opens_it(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "giant", View::Bubbles);
    let tiny = test.starting("shares-everything.img, 0 B").bounds();
    test.click_at(tiny.center() + point(px(1.), px(1.)), 1);
    test.wait();
    test.see("shares-everything.img");
    test.starting("Another file has the same bytes");
}

#[gpui_kit::test]
fn a_late_answer_about_an_old_run_changes_nothing(cx: &mut TestAppContext) {
    let mut test = Test::open_with(cx, "big", View::List, (900., 1_600.));
    test.click("lantern, 187 GB");
    let mut runs = ["reader-highlights", "epub-footnotes"].map(|part| {
        test.click(part);
        test.click("Remove 1 worktree, keep its branch");
        test.show_plan();
        test.confirm();
        let run = test.finish(&[]);
        test.click("Back to lantern");
        run
    });
    test.show_run(runs[1].clone());
    test.see("Select all");

    test.click("settings-rewrite");
    test.click("Remove 1 worktree, keep its branch");
    test.show_plan();
    test.confirm();
    test.show_run(runs[0].clone());
    test.see("Working");
    // Its own result counts.
    runs[0].request = test.confirmed().request.id;
    test.show_run(runs[0].clone());
    test.see("Back to lantern");
    test.see("Select all");
}

#[gpui_kit::test]
fn a_double_click_counts_once(cx: &mut TestAppContext) {
    let mut test = Test::open_with(cx, "big", View::List, (900., 1_600.));
    // The second click of the one that opens a project is on a part by then.
    let row = test.starting("atlas-mobile, 28.6 GB").bounds().center();
    test.click_at(row, 2);
    assert!(test.labels().iter().all(|label| !label.ends_with(" selected")), "{:#?}", test.labels());
    test.press(&["escape"]);

    test.click("lantern, 187 GB");
    let part = test.starting("reader-highlights").bounds().center();
    test.click_at(part, 2);
    test.see("1 worktree selected");
    test.press(&["escape"]);
    let kind = test.starting("Applications, 13%").bounds().center();
    test.click_at(kind, 2);
    test.starting("133 GB in 32 applications");

    let mut test = Test::open_with(cx, "big", View::Bubbles, (900., 1_600.));
    plan_for_your_call(&mut test, "Remove 3 worktrees and their branches");
    let recovery = test.see("Save a recovery file first").bounds().center();
    test.click_at(recovery, 2);
    assert_eq!(test.see("Save a recovery file first").checked(), Some(false));
}

#[gpui_kit::test]
fn a_click_counts_for_what_was_there_when_it_began(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    let lantern = test.starting("lantern").bounds().center();
    let button = |test: &mut Test, is_down: bool| {
        test.in_window(|window, cx| {
            let (button, position, click_count) = (MouseButton::Left, lantern, 1);
            let event = if is_down {
                let down = gpui_kit::MouseDownEvent { button, position, click_count, ..Default::default() };
                gpui_kit::PlatformInput::MouseDown(down)
            } else {
                let up = gpui_kit::MouseUpEvent { button, position, click_count, ..Default::default() };
                gpui_kit::PlatformInput::MouseUp(up)
            };
            window.dispatch_event(event, cx);
        });
    };
    // While the button is down, the bubble moves away.
    button(&mut test, true);
    test.press(&["end", "enter"]);
    let opened = test.labels();
    button(&mut test, false);
    test.wait();
    assert_eq!(test.labels(), opened);
}

#[gpui_kit::test]
fn the_ring_of_a_folder_does_not_open_it_again(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "folders", View::Bubbles);
    test.click("Everything else");
    test.click("frames, 38.2 GB");
    let ring = test.see("What takes the space on This laptop").bounds();
    // The ring of an opened unit has 500 of the 900 pixels, and 14 around it.
    test.click_at(point(px(24.), ring.center().y), 1);
    test.wait();
    test.see("Remove the folder, frees 38.2 GB");
    // It was opened from its kind, so going back leads there.
    test.press(&["escape"]);
    assert!(test.try_see("Everything else, 88.5 GB").is_none());
    test.starting("tests/out, 17.4 GB");
}

#[gpui_kit::test]
fn the_keyboard_can_always_be_seen(cx: &mut TestAppContext) {
    let smallest = (f32::from(SMALLEST.width), f32::from(SMALLEST.height));
    for view in VIEWS {
        let mut test = Test::open_with(&mut *cx, "big", view, smallest);
        test.click("lantern, 187 GB");
        test.click("Select all");
        for action in ["Remove everything selected", "Delete 7 branches", "Clear build output in 5 worktrees"] {
            test.tab_to(action);
            let button = test.starting(action).bounds();
            let link = test.see("Clear selection").bounds();
            assert!(button.top() >= link.bottom() && button.bottom() <= px(600.), "{action} is at {button:?}");
        }
    }
}

#[gpui_kit::test]
fn a_plan_is_dropped_when_something_gets_in_its_way(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "folders", View::List);
    test.click("frames, 38.2 GB");
    test.click("Remove the folder");
    test.show_plan();
    let mut newer = (*test.sample).clone();
    for facts in newer.facts.values_mut() {
        facts.blocked = Some("The worktree new-parser of kettle is inside.".to_owned());
    }
    test.show(newer);
    test.see("This changed on the disk, so nothing was removed. Look at it again first.");
    test.see("Remove the folder isn't possible. The worktree new-parser of kettle is inside.");
    assert_eq!(test.runs(), 0);
}

#[gpui_kit::test]
fn a_recovery_file_alone_is_not_a_removal(cx: &mut TestAppContext) {
    let mut test = Test::open_with(cx, "trouble", View::List, (900., 1_600.));
    test.click("leaky-boat");
    test.click("owned-by-root");
    test.click("Remove 1 worktree and its branch");
    test.show_plan();
    test.confirm();
    test.finish(&[(0, Progress::Failed("Permission denied.".into())), (1, Progress::NotReached)]);
    test.see("Nothing was removed");
    test.see("0 B freed. You now have 112 GB free.");
    // The branch stays when its worktree does.
    test.click("Back to leaky-boat");
    test.starting("owned-by-root, 7.0 GB");
}

#[gpui_kit::test]
fn screen_readers_find_the_plan_and_not_what_it_covers(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::List);
    test.click("lantern, 187 GB");
    test.click("reader-highlights");
    let labels = |test: &mut Test, role: &str| -> Vec<String> {
        let tree = test.tree();
        let nodes = tree["nodes"].as_object().unwrap().values();
        let nodes = nodes.filter(|node| node["aria"]["role"] == role);
        nodes.map(|node| node["aria"]["label"].as_str().unwrap_or_default().to_owned()).collect()
    };
    assert!(!labels(&mut test, "CheckBox").is_empty());
    test.click("Remove 1 worktree, keep its branch");
    test.show_plan();
    assert_eq!(labels(&mut test, "AlertDialog"), ["Remove 1 worktree, keep its branch?"]);
    assert_eq!(labels(&mut test, "List"), ["What will happen"]);
    assert_eq!(labels(&mut test, "CheckBox"), Vec::<String>::new());
    let headings = labels(&mut test, "Heading");
    assert!(headings.iter().all(|heading| !heading.starts_with("lantern")), "{headings:#?}");
}

#[gpui_kit::test]
fn an_empty_kind_says_so(cx: &mut TestAppContext) {
    for view in VIEWS {
        let mut test = Test::open(&mut *cx, "one", view);
        let name = if view == View::List { "Applications, 0%" } else { "only-child" };
        if view == View::List {
            test.click(name);
            test.see("Nothing was found here.");
        } else {
            // On the ring an empty kind has no slice and no name, but the list can lead there.
            test.click("List");
            test.click("Applications, 0%");
            test.click("Bubbles");
            test.see("Nothing was found here.");
        }
    }
}

#[gpui_kit::test]
fn percentages_are_of_the_disk_even_if_the_files_add_up_to_more(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "over", View::List);
    // 420 of 500 GB, although everything together is 570.
    test.see("copies-of-copies, 420 GB, 84%");
}

#[gpui_kit::test]
fn names_that_try_to_hide_something_are_written_out(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "names", View::List);
    test.starting("two\\u{a}lines\\u{9}and a tab, ");
    test.starting("photo\\u{202e}gnp.exe, ");
    test.starting("level-59/out, 24.0 GB, ~/level-1/");
}
