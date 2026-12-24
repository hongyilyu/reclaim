//! What the keyboard and screen readers can reach.

use reclaim_screen::data::{Action, Answers, Contents, Freed, Offer, Selection};

use super::*;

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
    test.press(&["down"]);
    test.starting("reader-highlights");
    assert!(test.focused().unwrap().starts_with("reader-highlights"), "{:?}", test.focused());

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
        let list = test.see("Contents").bounds();
        let first = test.focused().unwrap();
        // The row with the keyboard goes out of view, so the list as a whole gets it.
        test.wheel(list.center(), -700.);
        assert_eq!(test.focused().as_deref(), Some("Contents"));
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
    test.press(&["home", "down"]);
    assert!(test.focused().unwrap().starts_with("reader-highlights"));
    let list = test.see("Contents").bounds();
    test.wheel(list.center(), -3_000.);
    test.press(&["space"]);
    assert!(test.labels().iter().all(|label| !label.ends_with(" selected")));
    // From there the arrow keys go on with what is in view.
    test.press(&["down"]);
    let row = test.focused().unwrap();
    assert!(row != "Contents" && test.see(&row).visible(), "{row} is out of view");
    test.press(&["escape"]);

    // The switch in a long plan.
    test.click("lantern, 187 GB");
    test.click("Select all");
    test.click("Remove everything selected");
    test.show_plan();
    test.tab_to("Save a recovery file first");
    test.press(&["pagedown", "pagedown", "space"]);
    assert_eq!(test.focused().as_deref(), Some("What will happen"));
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
    assert_eq!(test.focused().as_deref(), Some("Contents"));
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
    assert!(end.contains(&"What will happen".to_owned()), "{end:#?}");
    assert!(!end.contains(&"Save a recovery file first".to_owned()), "{end:#?}");
    // What the plan covers is never a stop.
    assert!(top.iter().chain(&end).all(|name| name != "Contents"));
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
    let list = test.see("Contents").bounds();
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
