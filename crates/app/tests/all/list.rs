//! The plain list, on a made-up home folder.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    sync::{LazyLock, atomic::Ordering::Relaxed},
};

use gpui_kit::{ScrollDelta, TestAppContext, point, px, size, test::TestWindowExt as _};
use reclaim_app::List;
use reclaim_core::Kind;
use reclaim_kinds::ALL;

use crate::{
    fixture::{Fixture, Same, Waits},
    window::Test,
};

#[gpui_kit::test]
fn units_come_by_size_and_open_with_the_mouse_and_with_keys(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<List>(cx, fixture.setup());
    test.see("This is ");
    let mut rows = test.labels();
    rows.retain(|label| label.contains(", ") && !label.starts_with("This is"));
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
    test.press("escape up space");
    test.see("Main checkout, 3.0 MB");
}

/// Screen readers follow what has the keyboard, and that is the list as a whole. So it has to say which row is meant.
#[gpui_kit::test]
fn the_row_that_keys_lead_to_is_told_to_screen_readers(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<List>(cx, fixture.setup());
    test.see("app, ");
    assert_eq!(test.spoken(), "What takes the space");
    test.press("down down");
    assert!(test.spoken().starts_with("Node, 2.0 MB"), "{}", test.spoken());
    test.press("end");
    assert!(test.spoken().starts_with("Size of the disk, "), "{}", test.spoken());
    test.press("home enter down");
    assert!(test.spoken().starts_with("app, 7.0 MB"), "{}", test.spoken());
}

#[gpui_kit::test]
fn what_is_open_stays_open_when_a_scan_brings_something_new(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<List>(cx, fixture.setup());
    test.see("app, ");
    test.click("Node, ");
    test.see("npm cache, 2.0 MB");
    fixture.fill("home/.npm/other", 6);
    test.click("Scan again");
    test.see("npm cache, 8.0 MB");
    test.press("escape");
    assert!(test.see("Node, 8.0 MB").bounds().top() < test.see("app, 7.0 MB").bounds().top());
}

/// The button for going back has the keyboard, and goes with the unit.
#[gpui_kit::test]
fn when_the_open_unit_is_gone_the_list_has_the_keyboard(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<List>(cx, fixture.setup());
    test.see("app, ");
    test.click("Node, ");
    test.see("npm cache, ");
    test.see("Scan again");
    fs::remove_dir_all(fixture.path("home/.npm")).unwrap();
    test.click("Scan again");
    test.see("Stop");
    test.tab_to("Back to the list");
    test.see("app, ");
    test.misses("Back to the list");
    test.press("down enter");
    test.see("Main checkout, 3.0 MB");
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

/// The list has to stay where the user looks, also when what is above gets longer.
#[gpui_kit::test]
fn a_new_scan_moves_neither_the_list_nor_the_way_back(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    (0..300).for_each(|number| fixture.project(&format!("project-{number:03}"), 0));
    let mut test = Test::open::<List>(cx, fixture.setup());
    test.see("app, ");
    test.see("Scan again");
    // At the start, something bigger comes into view.
    fixture.fill("home/.npm/other", 6);
    test.click("Scan again");
    let node = test.see("Node, 8.0 MB").bounds();
    assert!(node.top() < test.see("app, ").bounds().top());

    test.press("home");
    test.within(|window, cx| window.scroll("list", ScrollDelta::Pixels(point(px(0.), px(-6_000.))), cx));
    let top = |test: &mut Test| {
        let list = test.see("What takes the space").bounds();
        test.labels()
            .into_iter()
            .find(|label| label.starts_with("project-") && test.see(label).bounds().top() >= list.top())
    };
    let before = top(&mut test).unwrap();
    (0..5).for_each(|number| fixture.project(&format!("new-{number}"), 9));
    test.click("Scan again");
    test.see("Stop");
    test.see("Scan again");
    assert_eq!(top(&mut test), Some(before.clone()));

    // What was opened is somewhere else after the next scan, and going back leads there.
    test.click(&before);
    test.see("Main checkout, ");
    let name = before.split(", ").next().unwrap();
    fixture.fill(&format!("home/{name}/file"), 50);
    test.click("Scan again");
    test.see("Main checkout, 50.0 MB");
    test.press("escape");
    test.see(&format!("{name}, 50.0 MB"));
}

/// Keys go on from what took the place of a row that is gone.
#[gpui_kit::test]
fn the_keyboard_goes_on_from_the_same_place_when_its_row_is_gone(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    (0..40).for_each(|number| fixture.project(&format!("project-{number:03}"), 0));
    let mut test = Test::open::<List>(cx, fixture.setup());
    test.see("app, ");
    test.press("home pagedown pagedown down");
    let place = |test: &mut Test| test.spoken().split(", ").next().unwrap().to_owned();
    let gone = place(&mut test);
    test.press("down");
    let next = place(&mut test);
    test.press("up");
    fs::remove_dir_all(fixture.path("home").join(&gone)).unwrap();
    test.tab_to("Scan again");
    test.press("space");
    test.see("Stop");
    test.tab_to("What takes the space");
    test.see("Scan again");
    assert_eq!(place(&mut test), next);
}

#[gpui_kit::test]
fn a_button_that_is_still_there_keeps_the_keyboard(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<List>(cx, fixture.setup());
    test.click("Node, ");
    test.see("npm cache, ");
    fs::remove_dir_all(fixture.path("home/.npm")).unwrap();
    test.tab_to("Scan again");
    test.press("space");
    test.see("app, ");
    assert_eq!(test.see("Scan again").focused(), Some(true));
}

/// Every start ends with this: the text at the top gets shorter, and the list gets more room.
#[gpui_kit::test]
fn the_end_of_a_scan_does_not_take_the_user_back_to_the_row_with_the_keyboard(cx: &mut TestAppContext) {
    static WAITS: Waits = Waits::new();
    static KINDS: LazyLock<Vec<&'static dyn Kind>> =
        LazyLock::new(|| ALL.iter().copied().chain([&WAITS as &dyn Kind]).collect());
    let fixture = Fixture::new();
    (0..40).for_each(|number| fixture.project(&format!("project-{number:03}"), 0));
    let mut test = Test::open::<List>(cx, fixture.setup());
    test.see("Scan again");
    drop(test);
    let mut test = Test::open::<List>(cx, fixture.setup_with(&KINDS));
    test.see("app, ");
    test.press("down");
    test.within(|window, cx| window.scroll("list", ScrollDelta::Pixels(point(px(0.), px(-1_500.))), cx));
    test.misses("app, ");
    let room = test.see("What takes the space").bounds().size.height;
    WAITS.may_go_on.store(true, Relaxed);
    test.see("Scan again");
    assert!(test.see("What takes the space").bounds().size.height > room);
    test.misses("app, ");
}

/// Rows can get higher in a smaller window, and there is less room for them.
#[gpui_kit::test]
fn the_row_with_the_keyboard_stays_in_view_in_a_smaller_window(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    (0..40).for_each(|number| fixture.project(&format!("project-{number:03}"), 0));
    let mut test = Test::open::<List>(cx, fixture.setup());
    test.see("app, ");
    test.press("home down down down down down down down down down");
    let row = test.spoken();
    let is_in_view = |test: &mut Test| {
        let (row, list) = (test.see(&row).bounds(), test.see("What takes the space").bounds());
        row.top() >= list.top() && row.bottom() <= list.bottom()
    };
    assert!(is_in_view(&mut test));
    for (width, height) in [(560., 600.), (900., 680.), (560., 600.)] {
        test.cx.simulate_window_resize(test.window, size(px(width), px(height)));
        test.cx.run_until_parked();
        assert!(is_in_view(&mut test), "{width} by {height}");
    }
}

/// Two kinds can have units with the same key.
#[gpui_kit::test]
fn a_click_opens_the_unit_of_the_right_kind(cx: &mut TestAppContext) {
    static BOTH: [&dyn Kind; 2] = [&Same("First"), &Same("Second")];
    let fixture = Fixture::new();
    let mut test = Test::open::<List>(cx, fixture.setup_with(&BOTH));
    for (unit, part) in [("First unit", "First part"), ("Second unit", "Second part")] {
        test.click(unit);
        test.see(part);
        test.press("escape");
    }
}

/// Trap 19.
#[gpui_kit::test]
fn warnings_are_told_at_the_top_and_listed_at_the_end(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let closed = fixture.path("home/closed");
    fs::create_dir(&closed).unwrap();
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
    let mut test = Test::open::<List>(cx, fixture.setup());
    let news = test.see("This is ").label().unwrap().to_owned();
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(news.contains("The end of the list has 1 folder that couldn't be read."), "{news}");
    assert!(news.contains(" are free. "), "{news}");
    test.press("end");
    test.see(&closed.display().to_string());
    // An opened unit has another end.
    test.press("home enter");
    test.see("Main checkout, ");
    assert!(!test.see("This is ").label().unwrap().contains("The end of the list"));
}
