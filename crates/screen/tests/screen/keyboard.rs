//! What the keyboard and screen readers can reach.

use reclaim_screen::data::{Action, Answers, Contents, Freed, Offer, Selection};

use super::{removing::plan_for_your_call, *};

#[gpui_kit::test]
fn everything_works_with_the_keyboard_alone(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "crowd", View::Bubbles);
    // The keyboard starts on the first bubble.
    test.press(&["tab", "shift-tab"]);
    let first = test.focused().unwrap();
    assert!(first.starts_with("project-0001"), "{first}");
    // The smallest project: into the first section by its name, then to the last bubble.
    test.tab_to("Projects");
    test.press(&["enter", "end"]);
    let smallest = test.focused().unwrap();
    assert!(smallest.starts_with("project-1500, 33 MB"), "{smallest}");
    test.press(&["enter"]);
    test.see("project-1500");
    assert!(test.focused().is_some());
    test.press(&["escape"]);
    assert_eq!(test.focused(), Some(smallest));

    // The same in the list, down to a removal.
    let mut test = Test::open(cx, "big", View::List);
    test.press(&["home", "enter"]);
    test.press(&["space"]);
    test.see("5 worktrees and 7 branches selected");
    test.tab_to("Remove everything selected");
    test.press(&["enter"]);
    test.show_plan();
    assert_eq!(test.focused().as_deref(), Some("What will happen"));
    test.tab_to("Save a recovery file first");
    test.press(&["space"]);
    assert_eq!(test.see("Save a recovery file first").checked(), Some(false));
    test.tab_to("Remove everything selected");
    test.press(&["enter"]);
    assert_eq!(test.runs(), 1);
}

#[gpui_kit::test]
fn going_back_returns_to_the_same_place(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "crowd", View::List);
    test.press(&["end"]);
    let last = test.focused().unwrap();
    test.press(&["enter"]);
    assert_ne!(test.focused().as_ref(), Some(&last));
    test.press(&["escape"]);
    assert_eq!(test.focused().as_ref(), Some(&last), "the last row has the keyboard again");
    assert!(test.see(&last).visible());

    // A row in the middle of the list doesn't move.
    test.press(&["home", "pagedown", "pagedown", "pagedown", "up", "up", "up", "up"]);
    let row = test.focused().unwrap();
    let before = test.see(&row).bounds();
    test.press(&["enter", "escape"]);
    assert_eq!(test.see(&row).bounds(), before);
}

#[gpui_kit::test]
fn newer_data_does_not_move_the_list(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "crowd", View::List);
    test.press(&["pagedown", "pagedown", "pagedown", "pagedown"]);
    let row = test.focused().unwrap();
    let name = row.split(',').next().unwrap().to_owned() + ",";
    let before = test.starting(&name).bounds().top();
    // The second project is gone.
    test.later();
    assert_eq!(test.starting(&name).bounds().top(), before);
    assert!(test.focused().unwrap().starts_with(&name));
}

#[gpui_kit::test]
fn the_keyboard_goes_to_the_neighbor_of_a_row_that_is_gone(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "crowd", View::List);
    test.press(&["pagedown", "pagedown", "pagedown", "pagedown"]);
    let gone = test.focused().unwrap();
    test.press(&["down"]);
    let neighbor = test.focused().unwrap();
    test.press(&["up"]);
    let place = test.see(&gone).bounds();
    let mut newer = (*test.sample).clone();
    for section in &mut newer.disk.sections {
        section.units.retain(|unit| !gone.starts_with(&format!("{},", unit.name)));
    }
    test.show(newer);
    assert!(test.try_see(&gone).is_none());
    assert_eq!(test.focused().as_ref(), Some(&neighbor));
    assert_eq!(test.see(&neighbor).bounds().top(), place.top(), "the list doesn't move");
}

#[gpui_kit::test]
fn the_keyboard_can_always_be_seen(cx: &mut TestAppContext) {
    let smallest = (f32::from(SMALLEST.width), f32::from(SMALLEST.height));
    for view in VIEWS {
        let mut test = Test::open_with(&mut *cx, "big", view, smallest);
        test.click("lantern, 187 GB");
        test.click("Select all");
        for action in ["Remove everything selected", "Delete 7 branches", "Clear build output in 5 worktrees"] {
            test.tab_to(action);
            let button = test.starting(action).bounds();
            let link = test.see("Clear selection").bounds();
            assert!(button.top() >= link.bottom() && button.bottom() <= px(600.), "{action} is at {button:?}");
        }
        // The whole way around, everything that has the keyboard can be used.
        let mut seen = Vec::new();
        while !seen.contains(&test.focused().unwrap()) {
            seen.push(test.focused().unwrap());
            test.press(&["tab"]);
        }
        assert!(seen.iter().all(|name| !name.starts_with("What takes the space on")), "{seen:#?}");
        assert!(seen.len() > 6, "{seen:#?}");
    }
}

#[gpui_kit::test]
fn screen_readers_find_the_plan_and_not_what_it_covers(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::List);
    test.click("lantern, 187 GB");
    test.click("reader-highlights");
    let labels = |test: &mut Test, role: &str| -> Vec<String> {
        let tree = test.tree();
        let nodes = tree["nodes"].as_object().unwrap().values();
        let nodes = nodes.filter(|node| node["aria"]["role"] == role);
        nodes.map(|node| node["aria"]["label"].as_str().unwrap_or_default().to_owned()).collect()
    };
    assert!(!labels(&mut test, "CheckBox").is_empty());
    test.click("Remove 1 worktree, keep its branch");
    test.show_plan();
    assert_eq!(labels(&mut test, "AlertDialog"), ["Remove 1 worktree, keep its branch?"]);
    assert_eq!(labels(&mut test, "List"), ["What will happen"]);
    assert_eq!(labels(&mut test, "CheckBox"), Vec::<String>::new());
    let headings = labels(&mut test, "Heading");
    assert!(headings.iter().all(|heading| !heading.starts_with("lantern")), "{headings:#?}");
}

#[gpui_kit::test]
fn a_click_on_the_ring_leaves_the_keyboard_in_the_list(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    let lantern = test.starting("lantern").bounds().center();
    test.click_at(lantern, 2);
    test.wait();
    test.arrow_to("down", "reader-highlights");

    // A slice of the ring, at its top.
    let ring = test.see("What takes the space on This laptop").bounds();
    test.click_at(point(px(255.), ring.center().y - px(228.)), 1);
    test.wait();
    test.see("1 worktree selected");
    test.press(&["down"]);
    assert!(test.focused().unwrap().starts_with("epub-footnotes"), "{:?}", test.focused());
}

#[gpui_kit::test]
fn the_tab_key_gets_into_a_list_that_was_scrolled(cx: &mut TestAppContext) {
    for disk in ["crowd", "big"] {
        let mut test = Test::open(&mut *cx, disk, View::List);
        let list = test.starting("Contents of ").bounds();
        let first = test.focused().unwrap();
        // The row with the keyboard goes out of view, so the list as a whole gets it.
        test.wheel(list.center(), -700.);
        assert_eq!(test.focused().as_deref(), Some("Contents of This laptop"));
        test.press(&["tab"]);
        let row = test.focused().unwrap();
        assert!(row != first && test.see(&row).visible(), "{row} is out of view");

        // The same with a click on the scrollbar.
        test.press(&["home"]);
        test.click_at(point(list.right() - px(10.), list.bottom() - px(20.)), 1);
        test.wait();
        assert!(test.try_see(&first).is_none_or(|row| !row.visible()), "the list didn't move");
        test.press(&["tab"]);
        let row = test.focused().unwrap();
        assert!(row.contains(" GB") || row.contains(" MB"), "the Tab key leads to {row}");
        assert!(test.see(&row).visible(), "{row} is out of view");
    }
}

#[gpui_kit::test]
fn a_key_never_changes_what_is_out_of_view(cx: &mut TestAppContext) {
    let mut test = Test::open_with(cx, "big", View::List, (560., 600.));
    test.click("lantern, 187 GB");
    test.arrow_to("down", "reader-highlights");
    let list = test.starting("Contents of ").bounds();
    test.wheel(list.center(), -3_000.);
    test.press(&["space"]);
    assert!(test.labels().iter().all(|label| !label.ends_with(" selected")));
    // From there the arrow keys go on with what is in view.
    test.press(&["down"]);
    let row = test.focused().unwrap();
    assert!(!row.starts_with("Contents of ") && test.see(&row).visible(), "{row} is out of view");
    test.press(&["escape"]);

    // The switch in a long plan.
    test.click("lantern, 187 GB");
    test.click("Select all");
    test.click("Remove everything selected");
    test.show_plan();
    test.tab_to("Save a recovery file first");
    test.press(&["pagedown", "pagedown", "space"]);
    let row = test.focused().unwrap();
    assert!(row.starts_with("Step ") && test.see(&row).visible(), "{row}");
    test.press(&["pageup", "pageup", "pageup"]);
    assert_eq!(test.see("Save a recovery file first").checked(), Some(true));
}

#[gpui_kit::test]
fn a_row_that_newer_data_moves_keeps_the_keyboard_and_stays_in_view(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "crowd", View::List);
    test.press(&["home", "down"]);
    let row = test.focused().unwrap();
    let name = row.split(',').next().unwrap().to_owned() + ",";
    let mut newer = (*test.sample).clone();
    let units = newer.disk.sections.iter_mut().flat_map(|section| &mut section.units);
    let unit = units.into_iter().find(|unit| name.starts_with(&*unit.name)).unwrap();
    match &mut unit.contents {
        Contents::Parts(parts) => parts.iter_mut().for_each(|part| part.size = part.size.map(|_| 1_000)),
        Contents::File { size, .. } | Contents::Folder { size, .. } | Contents::SmallFiles { size } => *size = 1_000,
    }
    test.show(newer);
    let row = test.focused().unwrap();
    assert!(row.starts_with(&name), "{row}");
    assert!(test.see(&row).visible(), "{row} is out of view");
}

#[gpui_kit::test]
fn the_bubble_of_an_opened_unit_has_a_name_and_goes_back(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    test.click("lantern");
    let tree = test.tree();
    let mut nodes = tree["nodes"].as_object().unwrap().values();
    let bubble = nodes
        .find(|node| node["aria"]["label"] == "lantern, 187 GB, 71.8 GB suggested, project at ~/code/lantern")
        .unwrap();
    assert_eq!(bubble["aria"]["role"], "Button");
    assert!(!bubble["aria"]["on_action"].is_null(), "{bubble:#}");
}

#[gpui_kit::test]
fn the_keyboard_works_after_the_mouse_did_everything(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    test.click("List");
    test.press(&["home"]);
    test.click("lantern, 187 GB");
    test.press(&["escape"]);
    assert_eq!(test.focused().as_deref(), Some("lantern, 187 GB, 71.8 GB suggested, project at ~/code/lantern, 19%"));
    test.press(&["end"]);
    let last = test.focused().unwrap();
    assert!(last.starts_with("test-bench, 20 MB") && test.see(&last).visible(), "{last}");
}

#[gpui_kit::test]
fn an_action_out_of_view_does_not_keep_the_keyboard(cx: &mut TestAppContext) {
    let smallest = (f32::from(SMALLEST.width), f32::from(SMALLEST.height));
    let mut test = Test::open_with(cx, "big", View::Bubbles, smallest);
    test.click("lantern, 187 GB");
    test.click("Select all");
    test.tab_to("Remove everything selected");
    let action = test.starting("Remove everything selected").bounds();
    test.wheel(action.center(), -2_000.);
    assert_eq!(test.focused().as_deref(), Some("Contents of lantern"));
    test.press(&["enter"]);
    assert!(test.events.borrow().is_empty(), "nothing was asked for");
    // The Tab key still gets to every action.
    test.tab_to("Remove everything selected");
    test.press(&["enter"]);
    assert_eq!(test.prepared().action.key, "everything");
}

#[gpui_kit::test]
fn a_long_plan_can_be_entered_again_wherever_it_was_scrolled(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::List);
    test.click("lantern, 187 GB");
    test.click("Select all");
    test.click("Remove everything selected");
    test.show_plan();
    let around = |test: &mut Test| {
        let mut seen = Vec::new();
        while !seen.contains(&test.focused().unwrap()) {
            seen.push(test.focused().unwrap());
            test.press(&["tab"]);
        }
        seen
    };
    let top = around(&mut test);
    assert!(top.contains(&"Save a recovery file first".to_owned()), "{top:#?}");
    let list = test.see("What will happen").bounds();
    test.wheel(list.center(), -5_000.);
    test.press(&["tab"]);
    let end = around(&mut test);
    assert!(end.iter().any(|name| name.starts_with("Step ")), "{end:#?}");
    assert!(!end.contains(&"Save a recovery file first".to_owned()), "{end:#?}");
    // What the plan covers is never a stop.
    assert!(top.iter().chain(&end).all(|name| !name.starts_with("Contents of ")));
}

#[gpui_kit::test]
fn every_key_moves_around_on_the_ring(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    test.press(&["right"]);
    let mut go = |keys: &[&str]| {
        test.press(keys);
        let name = test.focused().unwrap();
        name.split(',').next().unwrap().to_owned()
    };
    assert_eq!(go(&["home"]), "lantern");
    let second = go(&["right"]);
    assert_ne!(second, "lantern");
    assert_eq!(go(&["left"]), "lantern");
    assert_eq!(go(&["down"]), second);
    assert_eq!(go(&["up"]), "lantern");
    // It goes around at both ends.
    assert_eq!(go(&["left"]), "Couldn't be read");
    assert_eq!(go(&["right"]), "lantern");
    assert_eq!(go(&["end"]), "Couldn't be read");
    // From kind to kind.
    assert_eq!(go(&["home", "pagedown"]), "Phone Simulator");
    assert_eq!(go(&["pagedown"]), "Node");
    assert_eq!(go(&["right", "pageup"]), "Phone Simulator");
    assert_eq!(go(&["pageup"]), "lantern");
}

#[gpui_kit::test]
fn newer_data_leaves_the_actions_where_they_are(cx: &mut TestAppContext) {
    let smallest = (f32::from(SMALLEST.width), f32::from(SMALLEST.height));
    let mut test = Test::open_with(cx, "big", View::Bubbles, smallest);
    test.click("lantern, 187 GB");
    test.click("Select all");
    let hidden = test.starting("Delete 7 branches").bounds();
    let over = test.starting("Remove everything selected").bounds().center();
    test.wheel(over, -2_000.);
    let before = test.starting("Delete 7 branches").bounds();
    assert!(before.top() < hidden.top(), "there was nothing to scroll");
    test.show((*test.sample).clone());
    assert_eq!(test.starting("Delete 7 branches").bounds(), before);
}

#[gpui_kit::test]
fn an_action_that_newer_data_moves_stays_in_view_with_the_keyboard(cx: &mut TestAppContext) {
    /// Has more actions later, in front of the last one.
    struct Growing(usize);
    impl Answers for Growing {
        fn frees(&self, _: &Selection) -> Freed {
            Freed::default()
        }

        fn actions(&self, _: &Selection) -> Vec<Action> {
            let action = |name: String| Action {
                key: name.clone().into(),
                name: name.into(),
                offer: Offer::Frees(Freed::default()),
            };
            (0..self.0).map(|at| format!("Action {at}")).chain(["Last".to_owned()]).map(action).collect()
        }
    }
    let smallest = (f32::from(SMALLEST.width), f32::from(SMALLEST.height));
    let mut test = Test::open_with(cx, "big", View::Bubbles, smallest);
    let show = |test: &mut Test, count: usize| {
        let (disk, screen) = (test.sample.disk.clone(), test.screen.clone());
        let answers = Rc::new(Growing(count));
        test.in_window(|window, cx| screen.update(cx, |screen, cx| screen.show(disk, answers, window, cx)));
        test.wait();
    };
    show(&mut test, 6);
    test.click("lantern, 187 GB");
    test.click("Select all");
    test.tab_to("Last");
    let list = test.starting("Contents of ").bounds();
    test.in_window(|window, cx| window.pointer_move(list.center(), None, cx));
    show(&mut test, 8);
    assert!(test.focused().unwrap().starts_with("Last"));
    let last = test.starting("Last").bounds();
    assert!(last.bottom() <= px(600.), "it has the keyboard at {last:?}");
}

/// They take time in every frame, so nobody else has to wait for them.
#[gpui_kit::test]
fn bubbles_have_names_for_screen_readers_and_for_who_asks(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        reclaim_screen::init(cx).unwrap();
    });
    let sample = Rc::new(DISKS[0].1(false));
    let window = cx.open_window(SMALLEST, |window, cx| {
        let news = News::default();
        let screen = cx.new(|cx| Screen::new(sample.disk.clone(), sample.clone(), news, View::Bubbles, window, cx));
        Root::new(screen, window, cx)
    });
    let has_names = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.elements().iter().any(|element| element.label().is_some_and(|label| label.starts_with("lantern, ")))
        })
        .unwrap()
    };
    assert!(!has_names(cx));
    cx.update(|cx| cx.set_global(reclaim_screen::NamedBubbles));
    assert!(has_names(cx));
    cx.update(|cx| cx.remove_global::<reclaim_screen::NamedBubbles>());
    assert!(!has_names(cx));
    VisualTestContext::from_window(window.into(), cx).simulate_accessibility_activation();
    assert!(has_names(cx));
}

#[gpui_kit::test]
fn the_keyboard_gets_to_every_reason_why_something_is_not_possible(cx: &mut TestAppContext) {
    let smallest = (f32::from(SMALLEST.width), f32::from(SMALLEST.height));
    for view in VIEWS {
        let mut test = Test::open_with(&mut *cx, "trouble", view, smallest);
        test.click("unplugged-drive");
        test.click("Select all");
        let last = "Clear build output in 1 worktree isn't possible";
        test.tab_to(last);
        let reason = test.starting(last).bounds();
        assert!(reason.bottom() <= px(600.), "it has the keyboard at {reason:?}");
        test.press(&["enter", "space"]);
        assert!(test.events.borrow().is_empty(), "nothing can be asked for");
    }
}

#[gpui_kit::test]
fn a_list_that_was_scrolled_stays_there_when_the_window_changes_its_size(cx: &mut TestAppContext) {
    for view in VIEWS {
        let mut test = Test::open(&mut *cx, "big", view);
        test.click("lantern, 187 GB");
        test.tab_to("Select all");
        let list = test.starting("Contents of lantern").bounds();
        test.wheel(list.center(), -600.);
        let first = |test: &mut Test| {
            let labels = test.labels();
            let list = labels.iter().position(|label| label.starts_with("Contents of ")).unwrap();
            labels[list + 1..].to_vec()
        };
        let before = first(&mut test);
        assert!(test.try_see("Select all").is_none_or(|all| all.bounds().bottom() < list.top()), "it is out of view");
        test.resize(900., 700.);
        test.wait();
        let after = first(&mut test);
        assert_eq!(before[0], after[0], "the row with the keyboard was left on purpose");
    }
}

/// Whoever listens to the screen has nothing else than these keys to read a list with.
#[gpui_kit::test]
fn the_arrow_keys_get_to_every_row_also_when_nothing_in_it_can_be_used(cx: &mut TestAppContext) {
    for view in VIEWS {
        let mut test = Test::open(&mut *cx, "big", view);
        test.click("Phone Simulator, 41.3 GB");
        let list = test.see("Contents of Phone Simulator").bounds();
        let rows = test.in_window(|window, _| {
            let inside = |bounds: gpui_kit::Bounds<Pixels>| list.contains(&bounds.center());
            let elements = window.elements();
            let rows = elements.iter().filter(|element| inside(element.bounds()) && element.label().is_some());
            rows.map(|element| element.label().unwrap().to_owned()).collect::<Vec<_>>()
        });
        let rows = rows.into_iter().filter(|row| !row.starts_with("Contents of ")).collect::<Vec<_>>();
        assert!(rows.len() > 4, "{rows:#?}");
        let mut read = vec![test.focused().unwrap()];
        while read.len() < rows.len() {
            test.press(&["down", "enter", "space"]);
            read.push(test.focused().unwrap());
        }
        assert_eq!(read, rows);
        assert_eq!(test.events.borrow().iter().filter(|event| !matches!(event, Event::ViewChanged(_))).count(), 0);
        // The mouse can't put the keyboard on them.
        let first = test.see(&rows[0]).bounds().center();
        test.click_at(first, 1);
        assert_eq!(test.focused().as_ref(), rows.last());
    }
}

/// Somebody who can't see the plan has to hear all of it before they confirm it.
#[gpui_kit::test]
fn a_plan_can_be_read_from_the_top_with_the_arrow_keys(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    plan_for_your_call(&mut test, "Remove 3 worktrees and their branches");
    assert_eq!(test.focused().as_deref(), Some("What will happen"));
    test.press(&["down"]);
    assert_eq!(test.focused().as_deref(), Some("Remove 3 worktrees and their branches?"));
    test.arrow_to("down", "local/customers.csv");
    test.arrow_to("down", "Step 7, ");
}

/// A path can be longer than the list is high.
#[gpui_kit::test]
fn a_row_that_is_higher_than_the_list_is_read_to_its_end(cx: &mut TestAppContext) {
    let mut test = Test::open_with(cx, "names", View::Bubbles, (560., 600.));
    let mut sample = (*test.sample).clone();
    let units = &mut sample.disk.sections[0].units;
    let unit = units.iter_mut().find(|unit| unit.name.starts_with("a-name-as-long")).unwrap();
    let Contents::Parts(parts) = &mut unit.contents else { panic!("it has parts") };
    let path = parts[3].paths[0].join("very-deep/".repeat(60));
    parts[3].paths = vec![path];
    test.show(sample);
    test.click("a-name-as-long");
    test.arrow_to("down", "some-of-the-work-4");
    let list = test.starting("Contents of ").bounds();
    let row = |test: &mut Test| test.starting("some-of-the-work-4").bounds();
    assert!(row(&mut test).bottom() > list.bottom(), "all of it fits");
    for _ in 0..20 {
        if row(&mut test).bottom() <= list.bottom() {
            break;
        }
        test.press(&["down"]);
        assert!(test.focused().unwrap().starts_with("some-of-the-work-4"));
    }
    assert!(row(&mut test).bottom() <= list.bottom() + px(1.));
    test.press(&["down"]);
    assert!(!test.focused().unwrap().starts_with("some-of-the-work-4"));
}

/// The list is one stop, also when newer data comes in while a row that only says something has the keyboard.
#[gpui_kit::test]
fn newer_data_leaves_the_tab_key_with_the_row_that_has_the_keyboard(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "folders", View::List);
    test.click("old-laptop/out, 11.9 GB");
    test.press(&["up"]);
    let note = "No project, application or cache owns this folder.";
    assert_eq!(test.focused().as_deref(), Some(note));
    test.show((*test.sample).clone());
    assert_eq!(test.focused().as_deref(), Some(note));
    test.press(&["tab"]);
    let next = test.focused().unwrap();
    assert!(next.starts_with("Remove the folder"), "the Tab key leads to {next:?} and not out of the list");
}

/// Only a row that is higher than the list needs more than one press.
#[gpui_kit::test]
fn a_row_that_is_cut_at_the_edge_is_left_with_one_press(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::List);
    let list = test.see("Contents of This laptop").bounds();
    // The keyboard brings a row into view at the lower end, and the wheel puts it onto the edge.
    test.press(&["home", "pagedown", "down", "down", "down", "down"]);
    let name = test.focused().unwrap();
    test.wheel(list.center(), 20.);
    let row = test.see(&name).bounds();
    assert!(row.bottom() > list.bottom() + px(8.) && row.top() < list.bottom() - px(8.), "{row:?} in {list:?}");
    assert_eq!(test.focused().as_ref(), Some(&name));
    test.press(&["down"]);
    assert_ne!(test.focused().unwrap(), name);
}

/// Only the rows in view are there, so nobody could count them. What reads this for a screen reader counts from 0, and asks
/// the list how many there are.
#[gpui_kit::test]
fn a_row_says_which_one_of_how_many_it_is(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "crowd", View::List);
    test.press(&["home", "down"]);
    let about = test.about_focused();
    // Every unit, and what couldn't be read.
    let count = test.sample.disk.sections.iter().map(|section| section.units.len()).sum::<usize>() + 1;
    assert_eq!(about["position_in_set"], 1, "{about}");
    assert!(about["size_of_set"].is_null(), "nobody looks for it here: {about}");
    let tree = test.tree();
    let of = |about: &serde_json::Value| about["label"].as_str().is_some_and(|label| label.starts_with("Contents of "));
    let list = tree["nodes"].as_object().unwrap().values().map(|node| &node["aria"]).find(|about| of(about)).unwrap();
    assert_eq!(list["size_of_set"], count, "{list}");
}
