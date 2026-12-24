//! How long the slowest things take with 1,500 projects. Run it alone and in a release build:
//!
//! `cargo test --release -p reclaim-screen --test speed -- --ignored --nocapture`
#![expect(clippy::unwrap_used, reason = "a failed step must stop the test")]

#[path = "../examples/sample/disks.rs"]
#[expect(dead_code, reason = "only the disk is needed")]
mod disks;

use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{AnyWindowHandle, AppContext as _, HeadlessAppContext, base::Root, px, size, test::TestWindowExt as _};
use reclaim_screen::{
    Screen,
    data::{Action, Answers, Freed, Selection, View},
};

/// Nothing can be done with anything, so only the screen itself is measured.
struct Nothing;

impl Answers for Nothing {
    fn frees(&self, _: &Selection) -> Freed {
        Freed::default()
    }

    fn actions(&self, _: &Selection) -> Vec<Action> {
        Vec::new()
    }
}

struct Times(Vec<Duration>);

impl Times {
    fn of(count: usize, mut run: impl FnMut()) -> Self {
        let mut times: Vec<_> = (0..count)
            .map(|_| {
                let start = Instant::now();
                run();
                start.elapsed()
            })
            .collect();
        times.sort();
        Self(times)
    }

    fn say(&self, what: &str) {
        let (middle, worst) = (self.0[self.0.len() / 2], self.0[self.0.len() - 1]);
        println!("{what}: {middle:.1?} (worst of {} {worst:.1?})", self.0.len());
    }
}

#[test]
#[ignore = "it measures time, so it needs the machine for itself"]
fn speed() {
    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        std::sync::Arc::new(()),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(gpui_kit::init);
    cx.update(|cx| reclaim_screen::init(cx)).unwrap();
    for (name, view) in [("big", View::Bubbles), ("crowd", View::Bubbles), ("crowd", View::List)] {
        let sample = disks::sample(name).unwrap();
        let screen = std::cell::RefCell::new(None);
        let start = Instant::now();
        let window: AnyWindowHandle = cx
            .open_window(size(px(900.), px(680.)), |window, cx| {
                let opened = cx.new(|cx| Screen::new(sample.disk.clone(), Rc::new(Nothing), view, window, cx));
                *screen.borrow_mut() = Some(opened.clone());
                cx.new(|cx| Root::new(opened, window, cx))
            })
            .unwrap()
            .into();
        println!("\n{name} as {view:?}\nopen: {:.1?}", start.elapsed());
        let screen = screen.into_inner().unwrap();
        let frame = |what: &str, cx: &mut HeadlessAppContext| {
            let times = Times::of(60, || {
                std::thread::sleep(Duration::from_millis(1));
                cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
            });
            times.say(what);
        };
        frame("a frame while it appears", &mut cx);
        std::thread::sleep(Duration::from_millis(1_200));
        frame("a frame at rest", &mut cx);
        let press = |key: &str, cx: &mut HeadlessAppContext| {
            let start = Instant::now();
            cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
            println!("press {key}: {:.1?}", start.elapsed());
        };
        press("home", &mut cx);
        press("enter", &mut cx);
        frame("a frame while it opens", &mut cx);
        press("escape", &mut cx);
        frame("a frame while it closes", &mut cx);
        let newer = Times::of(10, || {
            let disk = sample.disk.clone();
            cx.update_window(window, |_, window, cx| {
                screen.update(cx, |screen, cx| screen.show(disk, Rc::new(Nothing), window, cx));
                window.render_frame(cx);
            })
            .unwrap();
        });
        newer.say("newer data");
    }
}
