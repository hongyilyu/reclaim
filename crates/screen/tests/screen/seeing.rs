//! What is on the screen, and whether it adds up.

use reclaim_screen::data::{Action, Answers, Contents, Finding, Freed, Offer, Selection, Unit, Unreadable};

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
    test.see("lantern, 187 GB, 71.8 GB suggested, project at ~/code/lantern, 19%");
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
    test.click("Clear what is selected, frees up to 2.9 GB");
    test.show_plan();
    test.see("up to 2.9 GB freed. Free space goes from 329 GB to up to 332 GB.");
    test.starting("At least 0 B.");
}

#[gpui_kit::test]
fn what_something_frees_is_what_the_app_says_and_never_a_sum(cx: &mut TestAppContext) {
    /// Clearing two things frees something else than both alone, because they share some of it.
    struct Shared;
    impl Answers for Shared {
        fn frees(&self, selection: &Selection) -> Freed {
            let bytes = if selection.parts.len() == 1 { 1_000_000_000 } else { 7_000_000_000 };
            Freed { at_least: bytes, at_most: bytes }
        }

        fn actions(&self, selection: &Selection) -> Vec<Action> {
            let offer = Offer::Frees(self.frees(selection));
            vec![Action { key: "clear".into(), name: "Clear".into(), offer }]
        }
    }
    let mut test = Test::open(cx, "big", View::List);
    let (disk, screen) = (test.sample.disk.clone(), test.screen.clone());
    test.in_window(|window, cx| screen.update(cx, |screen, cx| screen.show(disk, Rc::new(Shared), window, cx)));
    test.click("Node, 21.7 GB");
    test.click("npm, 6.2 GB");
    test.see("Clear, frees 1.0 GB");
    test.click("Yarn, 1.9 GB");
    test.see("Clear, frees 7.0 GB");
    test.see("329 GB free, 336 GB after this");
}

#[gpui_kit::test]
fn an_empty_kind_says_so(cx: &mut TestAppContext) {
    // On the ring an empty kind has no slice and no name, but the list can lead there.
    let mut test = Test::open(cx, "one", View::List);
    test.click("Applications, 0%");
    test.see("Nothing was found here.");
    test.click("Bubbles");
    test.see("Nothing was found here.");
}

#[gpui_kit::test]
fn a_page_about_the_scan_says_no_size(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "over", View::List);
    test.click("There is something to know about this scan");
    test.see("About this scan");
    assert!(test.labels().iter().all(|label| !label.contains("0 B")), "{:#?}", test.labels());
}

#[gpui_kit::test]
fn percentages_are_of_the_disk_even_if_the_files_add_up_to_more(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "over", View::List);
    // 420 of 500 GB, although everything together is 570.
    test.see("copies-of-copies, 420 GB, project at ~/code/copies-of-copies, 84%");
}

#[gpui_kit::test]
fn names_that_try_to_hide_something_are_written_out(cx: &mut TestAppContext) {
    let mut test = Test::open_with(cx, "names", View::List, (900., 1_600.));
    test.starting("two\\u{a}lines\\u{9}and a tab, ");
    test.starting("photo\\u{202e}gnp.exe, ");
    test.starting("level-59/out, 24.0 GB, large folder at ~/level-1/");
}

#[gpui_kit::test]
fn what_stays_has_its_share_in_the_list(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::List);
    test.click("Phone Simulator, 41.3 GB");
    test.see("The rest stays, 12.4 GB, 30%");
    test.see("the application, 12.4 GB, 30%, /opt/Phone Simulator");
    test.click("Bubbles");
    test.see("The rest stays, 12.4 GB");
    test.see("the application, 12.4 GB, /opt/Phone Simulator");
}

#[gpui_kit::test]
fn one_folder_is_not_compared_with_the_disk(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::List);
    let mut sample = (*test.sample).clone();
    sample.disk.is_whole_disk = false;
    test.show(sample);
    test.see("638 GB in this folder");
    test.see("lantern, 187 GB, 71.8 GB suggested, project at ~/code/lantern, 29%");
    // How much is free is true all the same.
    test.see("329 GB free of 994 GB");
    // Nobody knows how big the folders are that couldn't be read, so they have no row.
    assert!(!test.labels().iter().any(|label| label.starts_with("Couldn't be read")));
    test.click("There are 2 things to know about this scan");
    test.see("About this scan");
    test.starting("/var/lib/containers. Permission denied");
    test.press(&["escape"]);
    test.click("Bubbles");
    test.see("Projects, 308 GB");
}

/// Every Linux disk has many folders that only the system can read.
#[gpui_kit::test]
fn the_note_about_a_scan_leads_to_what_it_promises(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::List);
    let mut sample = (*test.sample).clone();
    let closed = |at| Unreadable { path: format!("/etc/closed-{at}").into(), reason: "Permission denied".into() };
    sample.disk.unreadable = (0..100).map(closed).collect();
    test.show(sample);
    test.click("There is something to know about this scan");
    assert!(test.starting("214 files couldn't be asked").visible());
    assert!(test.starting("/etc/closed-0. Permission denied").visible());
}

#[gpui_kit::test]
fn everything_says_what_it_is_and_names_that_repeat_say_where(cx: &mut TestAppContext) {
    for view in VIEWS {
        let mut test = Test::open(&mut *cx, "folders", view);
        let mut sample = (*test.sample).clone();
        let projects = &mut sample.disk.sections[0].units;
        let copy = Unit { key: "copy".into(), place: Some("/home/robin/old/test-bench".into()), ..projects[0].clone() };
        projects.push(copy);
        test.show(sample);
        test.starting("test-bench, 20 MB, project at ~/code/test-bench");
        test.starting("test-bench, 20 MB, project at ~/old/test-bench");
        test.starting("crash/core, 9.0 GB, large file at ~/scratch/crash/core");
        let mut test = Test::open(&mut *cx, "big", view);
        test.scroll_to("Node, 21.7 GB");
        test.starting("Node, 21.7 GB, Package caches");
        test.press(&["home"]);
        test.click("lantern, 187 GB");
        test.starting("5 worktrees and 7 branches. Already merged, with nothing left behind.");
    }
}

#[gpui_kit::test]
fn the_reasons_for_a_users_call_are_not_everything_that_would_be_lost(cx: &mut TestAppContext) {
    const NOT_ALL: &str =
        "The app can't tell if you're done with these. The reasons aren't a full list of what you would lose.";
    for view in VIEWS {
        let mut test = Test::open(&mut *cx, "big", view);
        test.click("lantern, 187 GB");
        test.scroll_to("Your call");
        let says = |test: &mut Test, what: &str| test.labels().iter().filter(|label| label.contains(what)).count();
        assert_eq!(says(&mut test, NOT_ALL), 1);
        let mut sample = (*test.sample).clone();
        let Contents::Parts(parts) = &mut sample.disk.sections[0].units[0].contents else { panic!() };
        for part in parts {
            if let Some(Finding::YourCall(reasons)) = &mut part.finding {
                reasons.clear();
            }
        }
        test.show(sample);
        test.scroll_to("Your call");
        assert_eq!((says(&mut test, "a full list"), says(&mut test, "The app can't tell")), (0, 1));
    }
}

#[gpui_kit::test]
fn the_note_next_to_the_pointer_says_the_same_as_a_row(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    let tip = |test: &mut Test, at| {
        test.in_window(|window, cx| window.pointer_move(at, None, cx));
        let tip = test.in_window(|window, _| window.find_all_by_role(gpui_kit::Role::Tooltip).pop());
        tip.unwrap().label().unwrap().to_owned()
    };
    let bubble = test.starting("lantern, 187 GB").bounds().center();
    let project = "lantern, 187 GB, 71.8 GB suggested, project at ~/code/lantern";
    assert_eq!(tip(&mut test, bubble), project);
    let ring = test.see("What takes the space on This laptop").bounds();
    let slice = point(ring.center().x + px(120.), ring.top() + px(76.));
    assert_eq!(tip(&mut test, slice), format!("{project}. Click to look inside Projects"));
    let folder = test.starting("frames, 38.2 GB").bounds().center();
    assert_eq!(tip(&mut test, folder), "frames, 38.2 GB, large folder at ~/scratch/frames");
    let cache = test.starting("Node, 21.7 GB").bounds().center();
    assert_eq!(tip(&mut test, cache), "Node, 21.7 GB, Package caches");

    test.click("lantern, 187 GB");
    let part = tip(&mut test, point(px(470.), px(345.)));
    let row = test.labels().into_iter().filter(|label| *label == part).count();
    assert_eq!(row, 2, "{part:?} is the note and a row");
}

#[gpui_kit::test]
fn the_parts_have_room_below_long_names_and_above_the_actions(cx: &mut TestAppContext) {
    let smallest = (f32::from(SMALLEST.width), f32::from(SMALLEST.height));
    for view in VIEWS {
        for size in [smallest, (560., 900.), (640., 600.), (900., 680.)] {
            let mut test = Test::open_with(&mut *cx, "big", view, size);
            let mut sample = (*test.sample).clone();
            let units = &mut sample.disk.sections[0].units;
            let lantern = units.iter_mut().find(|unit| unit.name == "lantern").unwrap();
            lantern.name = "lantern-and-so-on-".repeat(14).into();
            lantern.place = Some(["deep-in-a-folder"; 30].iter().collect());
            test.show(sample.clone());
            let problem = "This scan isn't saved, because there is no space left on the disk that it would go to";
            test.tell(News { problems: vec![problem.into()], ..News::default() });
            test.click("lantern-and-so-on-");
            test.click("Select all");
            test.click("Remove everything selected");
            // The app has a lot to say too.
            sample.facts.values_mut().for_each(|facts| facts.has_no_plan = Some("Git can't read this. ".repeat(20)));
            test.show(sample);
            test.show_plan();
            test.starting("The steps couldn't be worked out. Git can't read this.");

            let bar = test.starting(problem).bounds();
            let list = test.starting("Contents of ").bounds();
            assert!(list.size.height >= px(96.), "{view:?} at {size:?} leaves the list {:?}", list.size);
            for name in ["Remove everything selected", "Delete 7 branches"] {
                test.tab_to(name);
                let action = test.starting(name).bounds();
                let is_inside = action.top() >= list.bottom() && action.bottom() <= bar.top();
                assert!(is_inside, "{view:?} at {size:?}: {name} is at {action:?}");
            }
            test.tab_to("Select none");
            // The last part can be reached and used.
            test.press(&["end"]);
            test.arrow_to("up", "node_modules, 3.9 GB");
            test.press(&["space"]);
            // The message is gone after that, so the list is somewhere else now.
            let list = test.starting("Contents of ").bounds();
            let part = test.starting("node_modules, 3.9 GB");
            assert_eq!(part.checked(), Some(true));
            let is_inside = part.bounds().top() >= list.top() && part.bounds().bottom() <= list.bottom();
            assert!(is_inside, "{view:?} at {size:?}: {:?} is outside of {list:?}", part.bounds());
        }
    }
}

#[gpui_kit::test]
fn a_list_knows_how_long_it_is_before_all_of_it_was_drawn(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "many", View::List);
    let list = test.starting("Contents of ").bounds();
    let smallest = {
        let units = test.sample.disk.sections.iter().flat_map(|section| &section.units);
        units.min_by_key(|unit| unit.size()).unwrap().name.to_string()
    };
    for width in [900., 700.] {
        test.resize(width, 680.);
        test.wait();
        test.wheel(list.center(), 1_000_000.);
        assert!(!test.labels().iter().any(|label| label.starts_with(&smallest)));
        // The rest of the way is the difference between a guess and the real height.
        test.wheel(list.center(), -1_000_000.);
        test.wheel(list.center(), -1_000_000.);
        test.starting(&smallest);
    }
}
