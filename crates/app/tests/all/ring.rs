//! The ring and the list, on a made-up home folder. How they work is tested in `reclaim-screen`, on made-up disks.

use std::{
    fs::{self, File},
    os::unix::fs::PermissionsExt,
    sync::{LazyLock, atomic::Ordering::Relaxed},
};

use gpui_kit::{Role, TestAppContext, test::TestQueryExt as _};
use reclaim_app::Ring;
use reclaim_core::Kind;
use reclaim_kinds::ALL;

use crate::{
    fixture::{Fixture, Same, Waits},
    window::Test,
};

impl Test {
    /// How many boxes there are to select something.
    fn checkboxes(&mut self) -> usize {
        self.within(|window, _| window.find_all_by_role(Role::CheckBox).len())
    }
}

#[gpui_kit::test]
fn everything_that_was_found_can_be_opened_and_nothing_can_be_selected(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<Ring>(cx, fixture.setup());
    test.see("Git projects, 7.0 MB");
    test.see("Package caches, 2.0 MB");
    test.click("List");
    test.see("9.0 MB in this folder");
    let rows: Vec<_> = test.labels().into_iter().filter(|label| label.ends_with('%')).collect();
    let expected = [
        "Git projects, 78%",
        "Applications, 0%",
        "Package caches, 22%",
        "Everything else, 0%",
        "app, 7.0 MB, project at ~/app, 78%",
        "Node, 2.0 MB, Package caches, 22%",
    ];
    assert_eq!(rows, expected);

    test.click("app, ");
    test.see("Nothing is suggested here.");
    test.see("Build output, 4.0 MB, 57%");
    test.see("The rest stays, 3.0 MB, 43%");
    test.see("Main checkout, 3.0 MB, 43%, ~/app");
    let built = test.see("Node build output in Main checkout, 4.0 MB, 57%, Last used on ").label().unwrap().to_owned();
    assert!(built.ends_with(". ~/app/node_modules"), "{built}");
    assert_eq!(test.checkboxes(), 0);
    test.misses("Select all");
    test.press("escape");
    test.click("Node, ");
    test.see("Can be cleared, 2.0 MB");
    test.see("npm cache, 2.0 MB, 100%, ~/.npm");
    assert_eq!(test.checkboxes(), 0);
    test.misses("Select all");
}

#[gpui_kit::test]
fn the_first_start_says_what_happens_until_there_is_something_to_show(cx: &mut TestAppContext) {
    static WAITS: Waits = Waits::new();
    static KINDS: LazyLock<Vec<&'static dyn Kind>> =
        LazyLock::new(|| ALL.iter().copied().chain([&WAITS as &dyn Kind]).collect());
    let fixture = Fixture::new();
    let mut test = Test::open::<Ring>(cx, fixture.setup_with(&KINDS));
    test.see("The first scan. Scanning. 12 files and folders found. Looking at: Waits.");
    test.misses("Bubbles");
    test.click("Stop");
    test.see("The scan was stopped");
    test.click("Scan again");
    // The numbers come from the scan itself, and the app only says that they changed.
    test.see("The first scan. Scanning. 12 files and folders found. Looking at: Waits.");
    WAITS.may_go_on.store(true, Relaxed);
    test.see("Git projects, 7.0 MB");
    test.see("Scanned on ");
    test.misses("The first scan");
}

/// Otherwise the page for the first start would be there for a moment each time.
#[gpui_kit::test]
fn nothing_is_said_until_it_is_known_whether_there_is_an_older_scan(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<Ring>(cx, fixture.setup());
    test.see("Scan again");
    drop(test);
    let lock = File::open(fixture.path("data/lock")).unwrap();
    lock.lock().unwrap();
    let mut test = Test::open::<Ring>(cx, fixture.setup());
    assert!(test.labels().is_empty(), "{:?}", test.labels());
    drop(lock);
    test.see("Git projects, 7.0 MB");
}

#[gpui_kit::test]
fn the_last_scan_and_the_last_view_are_there_before_a_new_scan_ends(cx: &mut TestAppContext) {
    static WAITS: Waits = Waits::new();
    static KINDS: LazyLock<Vec<&'static dyn Kind>> =
        LazyLock::new(|| ALL.iter().copied().chain([&WAITS as &dyn Kind]).collect());
    let fixture = Fixture::new();
    let mut test = Test::open::<Ring>(cx, fixture.setup());
    test.see("What takes the space on home");
    test.see("Scan again");
    test.click("List");
    test.see("app, 7.0 MB, ");
    drop(test);

    let mut test = Test::open::<Ring>(cx, fixture.setup_with(&KINDS));
    test.see("app, 7.0 MB, ");
    test.misses("What takes the space on home");
    let news = test.see("Scanned on ").label().unwrap().to_owned();
    assert!(news.contains(". Scanning. "), "{news}");
    // The list works all the same, and so does the button.
    test.press("enter");
    test.see("Main checkout, 3.0 MB");
    test.click("Stop");
    test.see("Scan again");
    assert_eq!(test.spoken(), "Scan again", "it is still the same button");
    assert!(test.see("Scanned on ").label().unwrap().ends_with(". The new scan was stopped."));
    test.click("Bubbles");
    drop(test);
    let mut test = Test::open::<Ring>(cx, fixture.setup());
    test.see("What takes the space on home");
}

#[gpui_kit::test]
fn what_is_open_stays_open_when_a_scan_brings_something_new(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<Ring>(cx, fixture.setup());
    test.see("Scan again");
    test.click("List");
    test.click("Node, ");
    test.see("npm cache, 2.0 MB");
    fixture.fill("home/.npm/other", 6);
    test.click("Scan again");
    test.see("npm cache, 8.0 MB");
    fs::remove_dir_all(fixture.path("home/.npm")).unwrap();
    test.see("Scan again");
    test.click("Scan again");
    test.see("No longer on the disk: Node");
    test.see("app, 7.0 MB, project at ~/app, 100%");
}

/// Nothing in the app can be selected yet, and the arrow keys are how a screen reader gets to what is there.
#[gpui_kit::test]
fn a_screen_reader_reads_every_row(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let closed = fixture.path("home/closed");
    fs::create_dir(&closed).unwrap();
    let close = |mode| fs::set_permissions(&closed, fs::Permissions::from_mode(mode)).unwrap();
    close(0);
    let mut test = Test::open::<Ring>(cx, fixture.setup());
    test.click("List");
    test.see("app, 7.0 MB");
    close(0o700);
    let hears = |test: &mut Test, opens: &str, all: &[&str]| {
        test.click(opens);
        let mut said = vec![test.spoken()];
        for _ in 0..20 {
            test.press("down");
            said.push(test.spoken());
        }
        let mut said = said.into_iter();
        for start in all {
            assert!(said.any(|says| says.starts_with(start)), "nothing said {start:?} after the one before it");
        }
        test.press("escape");
    };
    hears(&mut test, "app, 7.0 MB", &["Suggested", "Build output", "Node build output", "The rest stays"]);
    hears(&mut test, "There is something to know", &["Folders that couldn't be read", "~/closed. Permission denied"]);
}

#[gpui_kit::test]
fn what_goes_wrong_is_told_and_the_last_scan_stays(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<Ring>(cx, fixture.setup());
    test.see("Scan again");
    let (home, away) = (fixture.path("home"), fixture.path("away"));
    fs::rename(&home, &away).unwrap();
    test.click("Scan again");
    // The scan is saved after it has ended, so what went wrong with that comes a moment later.
    let news = |test: &mut Test, says: &str| {
        test.see("Scan again");
        test.see_with("Scanned on ", says);
    };
    news(&mut test, &format!("The scan didn't work: {}: No such file", home.display()));
    test.see("Git projects, 7.0 MB");
    fs::rename(&away, &home).unwrap();

    let data = fixture.path("data/reclaim.sqlite");
    fs::write(&data, "My notes").unwrap();
    test.click("Scan again");
    test.see("Stop");
    test.see("Scan again");
    test.click("Scan again");
    test.see("Stop");
    news(&mut test, "This scan isn't saved, because ");
}

/// Trap 19.
#[gpui_kit::test]
fn what_could_not_be_read_is_named(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let closed = fixture.path("home/closed");
    fs::create_dir(&closed).unwrap();
    let close = |mode| fs::set_permissions(&closed, fs::Permissions::from_mode(mode)).unwrap();
    close(0);
    let mut test = Test::open::<Ring>(cx, fixture.setup());
    test.see("There is something to know about this scan");
    close(0o700);
    test.click("There is something to know about this scan");
    test.see("Folders that couldn't be read");
    test.see("~/closed. Permission denied");
}

/// Two kinds can have units with the same key, and nobody has thought of these kinds before.
#[gpui_kit::test]
fn a_kind_that_nobody_knows_has_a_place_of_its_own(cx: &mut TestAppContext) {
    static BOTH: [&dyn Kind; 2] = [&Same("First"), &Same("Second")];
    let fixture = Fixture::new();
    let mut test = Test::open::<Ring>(cx, fixture.setup_with(&BOTH));
    test.see("First, 2.0 MB");
    // Nobody looked for these.
    test.misses("Git projects");
    test.see("Second, 7.0 MB");
    for (unit, part) in [("First unit", "First part"), ("Second unit", "Second part")] {
        test.click("List");
        test.click(unit);
        test.see(part);
        test.press("escape");
    }
}
