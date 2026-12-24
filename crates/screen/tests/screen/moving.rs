//! Clicks, movements and newer data.

use super::*;
use crate::removing::plan_for_your_call;

#[gpui_kit::test]
fn newer_data_keeps_what_is_open_and_selected(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    test.click("lantern, 187 GB");
    test.click("reader-highlights");
    test.later();
    test.see("1 worktree selected");
    test.starting("lantern");
}

#[gpui_kit::test]
fn a_unit_that_disappears_says_so(cx: &mut TestAppContext) {
    for view in VIEWS {
        let mut test = Test::open(&mut *cx, "big", view);
        test.click("platform-services-monorepo");
        test.later();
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
    // While the button is down, the bubble moves away.
    test.hold(lantern, 1);
    test.press(&["end", "enter"]);
    let opened = test.labels();
    test.let_go(lantern, 1);
    test.wait();
    assert_eq!(test.labels(), opened);

    // Down on the bubble of an opened unit and up next to it isn't a click on anything.
    test.press(&["escape"]);
    test.click("lantern");
    let bubble = test.starting("lantern, 187 GB").bounds();
    test.hold(bubble.center(), 1);
    test.let_go(point(bubble.left() - px(10.), bubble.center().y), 1);
    test.wait();
    test.see("Select all");
    test.click_at(bubble.center(), 1);
    test.wait();
    test.see("Projects, 308 GB");
}

#[gpui_kit::test]
fn a_press_never_counts_for_what_took_the_place(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::List);
    let projects = test.starting("Projects, 31%").bounds();
    let at = projects.center();
    test.hold(at, 1);
    let mut newer = (*test.sample).clone();
    newer.disk.sections.swap(0, 1);
    test.show(newer);
    assert!(test.starting("Applications, 13%").bounds().contains(&at), "another kind is there now");
    test.let_go(at, 1);
    test.wait();
    test.starting("665 GB used");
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
fn the_ring_glides_when_only_the_list_beside_it_goes(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "folders", View::Bubbles);
    test.click("frames, 38.2 GB");
    test.click("Remove the folder");
    test.show_plan();
    test.confirm();
    test.finish(&[]);
    // The folder is gone, so the ring stands for the whole disk already, in the space next to the result.
    let ring = test.see("What takes the space on This laptop").bounds();
    let back = test.starting("Back to This laptop").bounds().center();
    test.click_at(back, 1);
    let first = test.starting("tests/out").bounds().center();
    test.pass(200);
    let then = test.starting("tests/out").bounds().center();
    test.wait();
    let last = test.starting("tests/out").bounds().center();
    assert!(first.x < then.x && then.x < last.x, "{first:?}, {then:?}, {last:?}");
    assert!(first.x < ring.left() + px(500.), "it starts in the space it had");

    // A window that changes its size takes the ring along at once.
    test.resize(1_300., 900.);
    let now = test.starting("tests/out").bounds();
    test.wait();
    assert_eq!(test.starting("tests/out").bounds(), now);
}

#[gpui_kit::test]
fn going_somewhere_else_ends_a_press(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    test.click("lantern");
    let middle = test.starting("lantern, 187 GB").bounds().center();
    test.hold(middle, 1);
    test.press(&["escape", "end", "enter"]);
    let opened = test.labels();
    test.let_go(middle, 1);
    test.wait();
    assert_eq!(test.labels(), opened, "the press began on another project");
}
