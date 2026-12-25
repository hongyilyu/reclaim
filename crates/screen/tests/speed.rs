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

use gpui_kit::{
    AnyWindowHandle, AppContext as _, HeadlessAppContext,
    base::Root,
    px, size,
    test::{TestQueryExt as _, TestWindowExt as _},
};
use reclaim_screen::{
    NamedBubbles, Screen,
    data::{Action, Answers, Freed, News, Selection, View},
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
    // It looks for a bubble by its name to see that something moves. Without a screen reader a frame takes less.
    cx.update(|cx| cx.set_global(NamedBubbles));
    let bubbles = ["big", "names", "crowd"].map(|name| (name, View::Bubbles));
    for (name, view) in bubbles.into_iter().chain([("crowd", View::List)]) {
        let (_, sample) = disks::DISKS.into_iter().find(|(disk, _)| *disk == name).unwrap();
        let sample = sample(false);
        // The first bubble, which is the one that opens below.
        let first = sample.disk.sections[0].units.iter().max_by_key(|unit| unit.size()).unwrap();
        let first = format!("{}, ", first.name);
        let screen = std::cell::RefCell::new(None);
        let start = Instant::now();
        let window: AnyWindowHandle = cx
            .open_window(size(px(900.), px(680.)), |window, cx| {
                let opened =
                    cx.new(|cx| Screen::new(sample.disk.clone(), Rc::new(Nothing), News::default(), view, window, cx));
                *screen.borrow_mut() = Some(opened.clone());
                cx.new(|cx| Root::new(opened, window, cx))
            })
            .unwrap()
            .into();
        println!("\n{name} as {view:?}\nopen: {:.1?}", start.elapsed());
        let screen = screen.into_inner().unwrap();
        // Draws frames for this long. The clock is simulated, so between two frames it has to be moved on by hand.
        let frames = |what: &str, ms, cx: &mut HeadlessAppContext| {
            let mut times = Times::default();
            let mut places = Vec::new();
            for _ in 0..=ms / 8 {
                cx.update_window(window, |_, window, cx| {
                    times.add(|| window.render_frame(cx));
                    let is_it = |label: Option<&str>| label.is_some_and(|label| label.starts_with(&first));
                    places.extend(window.elements().iter().find(|it| is_it(it.label())).map(|it| it.bounds()));
                })
                .unwrap();
                cx.advance_clock(Duration::from_millis(8));
            }
            places.dedup();
            times.say(what);
            places.len()
        };
        // The places of that bubble tell if the frames are really about a movement.
        let has_ring = view == View::Bubbles;
        frames("the first frame", 0, &mut cx);
        assert!(frames("a frame while it appears", 1_200, &mut cx) > 20 || !has_ring);
        assert_eq!(frames("a frame at rest", 300, &mut cx), 1);
        let press = |key: &str, cx: &mut HeadlessAppContext| {
            let start = Instant::now();
            cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
            println!("press {key}: {:.1?}", start.elapsed());
        };
        press("home", &mut cx);
        press("enter", &mut cx);
        assert!(frames("a frame while it opens", 700, &mut cx) > 20 || !has_ring);
        press("escape", &mut cx);
        assert!(frames("a frame while it closes", 700, &mut cx) > 20 || !has_ring);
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
