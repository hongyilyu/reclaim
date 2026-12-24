//! A window without a display, with this view in the app. Scanning and saving are real, on a made-up home folder.

use std::{
    thread,
    time::{Duration, Instant},
};

use gpui_kit::{
    AnyWindowHandle, AppContext as _, Modifiers, TestAppContext, VisualTestContext, Window,
    test::{ElementSnapshot, TestQueryExt as _, TestWindowExt as _},
};
use reclaim_app::{Setup, View, open};

/// Drop it before the fixture, or the app can still save something in a folder that is gone.
pub struct Test {
    pub cx: TestAppContext,
    pub window: AnyWindowHandle,
    is_open: bool,
}

/// Closes the window like a user. The app waits for the scan and the database then.
impl Drop for Test {
    fn drop(&mut self) {
        // After a failed step, a second one would end all tests.
        if self.is_open && !thread::panicking() {
            self.cx.update_window(self.window, |_, window, _| window.remove_window()).unwrap();
            self.cx.run_until_parked();
        }
    }
}

impl Test {
    pub fn open<V: View>(cx: &TestAppContext, setup: Setup) -> Self {
        let cx = cx.clone();
        // The scan and the database have threads of their own, which GPUI's made-up clock doesn't know.
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let window = cx.update(|cx| open::<V>(setup, cx)).unwrap();
        let window = cx.foreground_executor().block_test(window).unwrap().into();
        let mut test = Self { cx, window, is_open: true };
        test.within(|window, _| window.activate_window());
        test
    }

    /// Ends the app while the window is open.
    pub fn quit(mut self) {
        self.is_open = false;
        self.cx.quit();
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

    pub fn look(&mut self, start: &str) -> Option<ElementSnapshot> {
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
        self.see_with(start, "")
    }

    /// Waits until the first thing on the screen that starts with this also has the other text in it.
    #[track_caller]
    pub fn see_with(&mut self, start: &str, text: &str) -> ElementSnapshot {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let seen = self.look(start);
            if let Some(seen) = seen.filter(|seen| seen.label().is_some_and(|label| label.contains(text))) {
                return seen;
            }
            let labels = self.labels();
            assert!(Instant::now() < until, "nothing starts with {start:?} and has {text:?}. There is {labels:#?}");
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
        VisualTestContext::from_window(self.window, &self.cx).simulate_click(at, Modifiers::default());
    }

    pub fn press(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.within(|window, cx| window.press(key, cx));
        }
    }

    /// What screen readers are told has the keyboard.
    pub fn spoken(&mut self) -> String {
        VisualTestContext::from_window(self.window, &self.cx).simulate_accessibility_activation();
        let tree = self.within(|window, _| window.debug_a11y_tree_json()).unwrap();
        let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
        let focus = tree["active_descendant_focus"].as_str().or(tree["gpui_focus"].as_str()).unwrap();
        tree["nodes"][focus]["aria"]["label"].as_str().unwrap().to_owned()
    }
}
