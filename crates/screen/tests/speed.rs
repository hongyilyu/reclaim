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

#[derive(Default)]
struct Times(Vec<Duration>);

impl Times {
    fn add(&mut self, run: impl FnOnce()) {
        let start = Instant::now();
        run();
        self.0.push(start.elapsed());
    }

    fn say(mut self, what: &str) {
        self.0.sort();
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
    let bubbles = ["big", "names", "crowd"].map(|name| (name, View::Bubbles));
    for (name, view) in bubbles.into_iter().chain([("crowd", View::List)]) {
        let (_, sample) = disks::DISKS.into_iter().find(|(disk, _)| *disk == name).unwrap();
        let sample = sample();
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
        // Draws frames for this long, with a pause between them that isn't measured.
        let frames = |what: &str, ms, cx: &mut HeadlessAppContext| {
            let (start, mut times) = (Instant::now(), Times::default());
            while times.0.is_empty() || start.elapsed() < Duration::from_millis(ms) {
                times.add(|| cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap());
                std::thread::sleep(Duration::from_millis(2));
            }
            times.say(what);
        };
        frames("the first frame", 0, &mut cx);
        frames("a frame while it appears", 1_200, &mut cx);
        frames("a frame at rest", 300, &mut cx);
        let press = |key: &str, cx: &mut HeadlessAppContext| {
            let start = Instant::now();
            cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
            println!("press {key}: {:.1?}", start.elapsed());
        };
        press("home", &mut cx);
        press("enter", &mut cx);
        frames("a frame while it opens", 700, &mut cx);
        press("escape", &mut cx);
        frames("a frame while it closes", 700, &mut cx);
        let (mut newer, mut after) = (Times::default(), Times::default());
        for _ in 0..10 {
            let disk = sample.disk.clone();
            cx.update_window(window, |_, window, cx| {
                newer.add(|| screen.update(cx, |screen, cx| screen.show(disk, Rc::new(Nothing), window, cx)));
                after.add(|| window.render_frame(cx));
            })
            .unwrap();
        }
        newer.say("taking newer data, with a place for every bubble");
        after.say("the frame after it");
    }
}
