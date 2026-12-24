//! What is on the screen, and whether it adds up.

use super::*;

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
fn a_branch_has_no_size_and_promises_no_space(cx: &mut TestAppContext) {
    let mut test = Test::open_with(cx, "big", View::List, (900., 900.));
    test.click("lantern, 187 GB");
    test.see("dark-mode-covers, Merged in #388");
    test.click("dark-mode-covers");
    test.see("329 GB free of 994 GB");
    test.see("Delete 1 branch, frees no space yet");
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
