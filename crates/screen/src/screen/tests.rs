//! What only the screen itself knows about.
#![expect(clippy::unwrap_used, reason = "a failed step must stop the test")]

use gpui_kit::{MouseMoveEvent, PlatformInput, TestAppContext, VisualTestContext, base::ScrollbarHandle, point, size};

use super::*;
use crate::{
    data::{Contents, Finding, Offer, Part, Selection},
    shown::tests::{disk, part},
};

struct Nothing;

impl Answers for Nothing {
    fn frees(&self, _: &Selection) -> Freed {
        Freed::default()
    }

    fn actions(&self, _: &Selection) -> Vec<Action> {
        Vec::new()
    }
}

#[gpui_kit::test]
fn no_label_waits_once_the_ring_is_at_rest(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx).unwrap());
    // The second one can grow a lot once the first one is gone.
    let sizes = |first| disk(1_000, 0, &[&[first, 200, 35, 15]]);
    let screen = |window: &mut Window, cx: &mut Context<Screen>| {
        Screen::new(sizes(750), Rc::new(Nothing), News::default(), View::Bubbles, window, cx)
    };
    let window = cx.open_window(size(px(900.), px(680.)), screen);
    let screen = window.root(cx).unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let draw = |cx: &mut VisualTestContext| cx.update(|window, cx| window.draw(cx).clear(cx));
    let labels = |cx: &VisualTestContext| screen.read_with(cx, |screen, _| screen.labels.there_and_waiting());
    draw(&mut cx);
    cx.executor().advance_clock(Duration::from_secs(2));
    draw(&mut cx);
    assert_eq!(labels(&cx).0.len(), 3, "the smallest has no room yet");
    // Labels that fit for the first time, because the window got bigger, are there at once too. This draws one
    // frame, and another one would hide that a label waits.
    cx.simulate_resize(size(px(1_300.), px(900.)));
    let (before, waiting) = labels(&cx);
    assert!(before.len() == 4 && waiting.is_empty(), "{before:?} are there, and {waiting:?} wait at rest");

    cx.update(|window, cx| {
        screen.update(cx, |screen, cx| screen.show(sizes(1), Rc::new(Nothing), window, cx));
    });
    cx.executor().advance_clock(Duration::from_millis(100));
    draw(&mut cx);
    screen.read_with(&cx, |screen, cx| {
        assert!(screen.ring.travels(cx.background_executor().now()));
        let (there, waiting) = screen.labels.there_and_waiting();
        assert!(before.iter().any(|unit| there.contains(unit)));
        assert!(before.is_disjoint(&waiting), "{waiting:?} wait, and {before:?} were there");
    });
}

#[gpui_kit::test]
fn a_part_is_lifted_however_the_pointer_gets_to_it(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx).unwrap());
    let mut disk = disk(10_120, 0, &[&[1]]);
    let grows = || Some(Finding::GrowsBack);
    let mut parts = vec![part("a", 6_000, grows()), part("b", 4_000, grows())];
    // Another group above these in the list, so that there is a heading between them, and enough to scroll.
    parts.push(part("c", 40, Some(Finding::YourCall(Vec::new()))));
    parts.extend((0..80).map(|at| {
        let finding = if at < 20 { Some(Finding::YourCall(Vec::new())) } else { grows() };
        Part { key: format!("small {at}").into(), ..part("", 1, finding) }
    }));
    disk.sections[0].units[0].contents = Contents::Parts(parts);
    let window = cx.open_window(size(px(900.), px(680.)), |window, cx| {
        let mut screen = Screen::new(disk, Rc::new(Nothing), News::default(), View::Bubbles, window, cx);
        cx.set_reduce_motion(true);
        screen.go_to_item(&screen.shown.items[0].id.clone(), window, cx);
        screen
    });
    let screen = window.root(cx).unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let lifted = |cx: &mut VisualTestContext, x, y| {
        let to = MouseMoveEvent { position: point(px(x), px(y)), ..MouseMoveEvent::default() };
        cx.update(|window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(to), cx);
            window.draw(cx).clear(cx);
        });
        screen.read_with(cx, |screen, cx| {
            let slices = screen.ring.slices(cx.background_executor().now());
            let parts = slices.into_iter().filter_map(|slice| slice.part);
            parts.filter(|part| part.pop > 0.).map(|part| part.key.to_string()).collect::<Vec<_>>()
        })
    };
    let row = |cx: &VisualTestContext, part: &str| {
        screen.read_with(cx, |screen, _| {
            let is_it = |at: &usize| matches!(screen.page.row(*at), Some(Row::Part(key, _)) if key == part);
            screen.page.list.bounds_for_item((0..99).find(is_it).unwrap()).unwrap().center()
        })
    };
    let scroll = |cx: &mut VisualTestContext, by| {
        screen.read_with(cx, |screen, _| screen.page.list.scroll_by(by));
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
    };
    let c = row(&cx, "c");
    // The rows below have their real height once they were drawn.
    scroll(&mut cx, px(500.));
    let b = row(&cx, "b");
    // The ring has the 500 pixels on the left.
    assert_eq!(lifted(&mut cx, 470., 362.), ["a"]);
    assert_eq!(lifted(&mut cx, b.x.into(), b.y.into()), ["b"]);
    assert_eq!(lifted(&mut cx, 470., 362.), ["a"]);
    assert!(lifted(&mut cx, 10., 60.).is_empty());

    // The wheel takes the row far away, and the next heading comes under the pointer.
    let down = row(&cx, "a").y - c.y - px(40.);
    scroll(&mut cx, px(-500.));
    assert_eq!(lifted(&mut cx, c.x.into(), c.y.into()), ["c"]);
    scroll(&mut cx, px(500.) + down);
    assert_eq!(screen.read_with(&cx, |screen, _| screen.over_row.clone()), None);
}

#[gpui_kit::test]
fn a_plan_lets_go_of_the_row_under_the_pointer(cx: &mut TestAppContext) {
    struct Clears;
    impl Answers for Clears {
        fn frees(&self, _: &Selection) -> Freed {
            Freed::default()
        }

        fn actions(&self, _: &Selection) -> Vec<Action> {
            vec![Action { key: "clear".into(), name: "Clear".into(), offer: Offer::Frees(Freed::default()) }]
        }
    }
    cx.update(|cx| crate::init(cx).unwrap());
    let mut disk = disk(100, 0, &[&[1]]);
    let grows = || Some(Finding::GrowsBack);
    disk.sections[0].units[0].contents = Contents::Parts(vec![part("a", 60, grows()), part("b", 40, grows())]);
    let window = cx.open_window(size(px(900.), px(680.)), |window, cx| {
        let mut screen = Screen::new(disk, Rc::new(Clears), News::default(), View::Bubbles, window, cx);
        cx.set_reduce_motion(true);
        screen.go_to_item(&screen.shown.items[0].id.clone(), window, cx);
        screen
    });
    let screen = window.root(cx).unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let row = screen.read_with(&cx, |screen, _| {
        let is_b = |at: &usize| matches!(screen.page.row(*at), Some(Row::Part(key, _)) if key == "b");
        screen.page.list.bounds_for_item((0..9).find(is_b).unwrap()).unwrap().center()
    });
    let to = MouseMoveEvent { position: row, ..MouseMoveEvent::default() };
    cx.update(|window, cx| {
        window.dispatch_event(PlatformInput::MouseMove(to), cx);
        window.draw(cx).clear(cx);
    });
    assert_eq!(screen.read_with(&cx, |screen, _| screen.over_row.clone()).as_deref(), Some("b"));
    // The keyboard does the rest, and the pointer stays where it is.
    cx.update(|window, cx| {
        screen.update(cx, |screen, cx| {
            screen.toggle_part(&"a".into(), cx);
            let action = screen.offered.as_ref().unwrap().actions[0].0.clone();
            screen.pick(&action, window, cx);
            assert!(screen.has_dialog() && screen.over_row.is_none());
        });
    });
}

#[gpui_kit::test]
fn the_scrollbar_stays_as_it_is_while_nobody_knows_how_long_the_list_is(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx).unwrap());
    let grows = |at: usize| Part { key: format!("part {at}").into(), ..part("", 1, Some(Finding::GrowsBack)) };
    let made = move || {
        let mut disk = disk(1_000, 0, &[&[1]]);
        disk.sections[0].units[0].contents = Contents::Parts((0..400).map(grows).collect());
        disk
    };
    let window = cx.open_window(size(px(900.), px(680.)), |window, cx| {
        let mut screen = Screen::new(made(), Rc::new(Nothing), News::default(), View::List, window, cx);
        screen.go_to_item(&screen.shown.items[0].id.clone(), window, cx);
        screen
    });
    let screen = window.root(cx).unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let settle = |cx: &mut VisualTestContext| {
        (0..3).for_each(|_| cx.update(|window, cx| window.draw(cx).clear(cx)));
    };
    settle(&mut cx);
    screen.read_with(&cx, |screen, _| screen.page.list.scroll_by(px(5_000.)));
    settle(&mut cx);
    // How far it is scrolled and how long it is, as the bar has it and as GPUI has it.
    let both = |screen: &Screen| {
        let of = |of: &dyn ScrollbarHandle| (f32::from(-of.offset().y), f32::from(of.content_size().height));
        (of(&screen.page.bar()), of(&screen.page.list))
    };
    let (before, real) = screen.read_with(&cx, |screen, _| both(screen));
    assert_eq!(before, real);
    assert!(before.0 > 4_000. && before.1 > 12_000., "{before:?}");

    // Each of these draws one frame, and nothing can follow from it before the next one.
    let change = |cx: &mut VisualTestContext, change: &dyn Fn(&mut Screen, &mut Window, &mut Context<Screen>)| {
        let (bar, real) = cx.update(|window, cx| {
            screen.update(cx, |screen, cx| change(screen, window, cx));
            window.draw(cx).clear(cx);
            both(screen.read(cx))
        });
        assert!(real.1 < before.1 / 2., "this isn't the frame in which GPUI has forgotten it: {real:?}");
        settle(cx);
        let (settled, real) = screen.read_with(cx, |screen, _| both(screen));
        assert_eq!(settled, real);
        bar
    };
    assert_eq!(change(&mut cx, &|screen, _, cx| screen.set_view(View::Bubbles, cx)), before, "another width");
    let before = screen.read_with(&cx, |screen, _| both(screen).0);
    assert_eq!(change(&mut cx, &|screen, window, cx| screen.show(made(), Rc::new(Nothing), window, cx)), before);
}

/// GPUI draws a frame that is due right before it passes on a key. So the keyboard can be somewhere else already when that
/// frame is looked at.
#[gpui_kit::test]
fn an_action_keeps_the_keyboard_that_it_got_after_the_last_frame(cx: &mut TestAppContext) {
    struct Many;
    impl Answers for Many {
        fn frees(&self, _: &Selection) -> Freed {
            Freed::default()
        }

        fn actions(&self, _: &Selection) -> Vec<Action> {
            let action = |at: usize| Action {
                key: at.to_string().into(),
                name: format!("Action {at}").into(),
                offer: Offer::Frees(Freed::default()),
            };
            (0..12).map(action).collect()
        }
    }
    cx.update(|cx| crate::init(cx).unwrap());
    let mut disk = disk(100, 0, &[&[1]]);
    disk.sections[0].units[0].contents = Contents::Parts(vec![part("a", 60, Some(Finding::GrowsBack))]);
    let window = cx.open_window(SMALLEST, |window, cx| {
        let mut screen = Screen::new(disk, Rc::new(Many), News::default(), View::Bubbles, window, cx);
        cx.set_reduce_motion(true);
        screen.go_to_item(&screen.shown.items[0].id.clone(), window, cx);
        screen.toggle_part(&"a".into(), cx);
        screen
    });
    let screen = window.root(cx).unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.simulate_keystrokes("tab");
    let has_keyboard = |cx: &mut VisualTestContext, at: usize| {
        let focus = screen.read_with(cx, |screen, _| screen.offered.as_ref().unwrap().actions[at].1.clone());
        cx.update(|window, _| focus.is_focused(window))
    };
    let put = |at: usize, window: &mut Window, cx: &mut gpui_kit::App| {
        let focus = screen.read(cx).offered.as_ref().unwrap().actions[at].1.clone();
        focus.focus(window, cx);
    };
    cx.update(|window, cx| {
        put(6, window, cx);
        window.draw(cx).clear(cx);
        put(9, window, cx);
        // This is what follows from the frame that was just drawn.
        screen.update(cx, |screen, cx| screen.actions_laid_out(window, cx));
    });
    assert!(has_keyboard(&mut cx, 9), "it went to the list");
}
