//! What the app says about its scans.

use reclaim_screen::Start;

use super::*;

fn running(how_far: &str) -> News {
    News { about: "Scanned yesterday".into(), scanning: Some(how_far.to_owned().into()), problems: Vec::new() }
}

/// A path that takes four lines in the smallest window.
fn problem() -> String {
    format!("The scan didn't work: /{}: No such file or directory.", "very-long/".repeat(20))
}

#[gpui_kit::test]
fn a_scan_can_be_started_and_stopped_from_everywhere(cx: &mut TestAppContext) {
    for view in VIEWS {
        let mut test = Test::open(&mut *cx, "big", view);
        for opened in [None, Some("lantern, 187 GB")] {
            opened.into_iter().for_each(|unit| test.click(unit));
            test.events.borrow_mut().clear();
            test.tell(News { about: "Scanned yesterday".into(), ..News::default() });
            test.see("Scanned yesterday.");
            test.click("Scan again");
            test.tell(running("Scanning. 5 files found"));
            test.see("Scanned yesterday. Scanning. 5 files found.");
            assert_eq!(test.focused().as_deref(), Some("Stop"), "it is the same button");
            test.click("Stop");
            assert_eq!(*test.events.borrow(), [Event::Scan, Event::Stop]);
        }
    }
}

/// The Tab key gets to the button and not to the text next to it.
#[gpui_kit::test]
fn the_scan_button_says_what_happened_to_the_last_scan(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::List);
    test.tell(News {
        problems: vec!["The scan didn't work: it is gone.".into()],
        ..running("Scanning. 5 files found")
    });
    test.tab_to("Stop");
    assert_eq!(test.about_focused()["description"], "Scanned yesterday. The scan didn't work: it is gone.");
}

/// How much of it there is room for depends on the window.
#[gpui_kit::test]
fn a_problem_is_only_shortened_as_far_as_it_has_to_be(cx: &mut TestAppContext) {
    let height = |cx: &mut TestAppContext, width: f32, problem: &str| {
        let mut test = Test::open_with(cx, "big", View::List, (width, 600.));
        test.tell(News { problems: vec![problem.to_owned().into()], ..News::default() });
        f32::from(test.starting(&problem[..12]).bounds().size.height)
    };
    let lines = |lines: f32| 8. + lines * 19. + 33.;
    let long = format!("The scan didn't work: /{}: No such file", "very-long/".repeat(30));
    assert_eq!(height(&mut *cx, 560., &long), lines(4.));
    assert_eq!(height(&mut *cx, 1_300., &long), lines(3.), "all of it is there");
}

/// The same button stops the scan that its first click started.
#[gpui_kit::test]
fn a_double_click_starts_a_scan_and_does_not_stop_it(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::List);
    let button = test.see("Scan again").bounds().center();
    test.click_nth(button, 1);
    test.tell(running("Scanning. 5 files found"));
    test.see("Stop");
    test.click_nth(button, 2);
    assert_eq!(*test.events.borrow(), [Event::Scan]);
}

/// A scan can end between the two halves of a click.
#[gpui_kit::test]
fn a_press_on_stop_never_starts_a_scan(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::List);
    test.tell(running("Scanning. 5 files found"));
    let button = test.see("Stop").bounds().center();
    test.hold(button, 1);
    test.tell(News::default());
    test.see("Scan again");
    test.let_go(button, 1);
    assert_eq!(*test.events.borrow(), []);
    test.click("Scan again");
    assert_eq!(*test.events.borrow(), [Event::Scan]);
}

#[gpui_kit::test]
fn a_problem_covers_nothing_however_long_it_is(cx: &mut TestAppContext) {
    for view in VIEWS {
        let mut test = Test::open_with(&mut *cx, "big", view, (560., 600.));
        let main =
            if view == View::Bubbles { "What takes the space on This laptop" } else { "Contents of This laptop" };
        let before = test.see(main).bounds();
        let button = test.see("Scan again").bounds();
        test.tell(News { problems: vec![problem().into(), "This scan isn't saved.".into()], ..News::default() });
        let (news, after) = (test.starting("The scan didn't work: /very-long/").bounds(), test.see(main).bounds());
        // One line for the button, four and one for the problems, and nothing between the bar and what is above it.
        assert_eq!(news.size.height, px(8. + 5. * 19. + 33.));
        assert!(after.bottom() + px(1.) == news.top() && news.bottom() == px(600.), "{after:?} and {news:?}");
        assert!(after.bottom() < before.bottom());
        assert_eq!(test.see("Scan again").bounds(), button, "it stays under the pointer");
        // With an opened unit it stays the same.
        test.click("lantern, 187 GB");
        let list = test.see("Contents of lantern").bounds();
        assert!(list.bottom() <= test.starting("The scan didn't work: ").bounds().top(), "{list:?}");
        // And the space comes back.
        test.press(&["escape"]);
        test.tell(News::default());
        assert_eq!(test.see(main).bounds(), before);
    }
}

/// A scan that failed, one that isn't saved, and a view that is forgotten have nothing to do with each other.
#[gpui_kit::test]
fn problems_that_come_together_leave_room_for_the_list(cx: &mut TestAppContext) {
    let because = |what: &str| format!("{what}, because /{}: Permission denied.", "very-long/".repeat(20));
    let problems = ["The scan didn't work", "This scan isn't saved", "What you picked is forgotten"].map(because);
    for view in VIEWS {
        let mut test = Test::open_with(&mut *cx, "big", view, (560., 600.));
        let mut sample = (*test.sample).clone();
        sample.disk.is_whole_disk = false;
        sample.disk.name = "a-folder-with-a-long-name-".repeat(10).into();
        let lantern = sample.disk.sections[0].units.iter_mut().find(|unit| unit.name == "lantern").unwrap();
        lantern.name = "lantern-and-so-on-".repeat(14).into();
        lantern.place = Some(["deep-in-a-folder"; 30].iter().collect());
        test.show(sample);
        test.tell(News { problems: problems.clone().map(Into::into).to_vec(), ..News::default() });
        let bar = test.starting("The scan didn't work, because /very-long/").bounds();
        let says = test.starting("The scan didn't work, because /very-long/").label().unwrap().to_string();
        assert!(problems.iter().all(|problem| says.contains(problem)), "somebody who listens hears all of it");
        if view == View::List {
            let list = test.starting("Contents of a-folder").bounds();
            assert!(list.size.height >= px(96.) && list.bottom() <= bar.top(), "{list:?} and {bar:?}");
        }
        test.click("lantern-and-so-on-");
        let list = test.starting("Contents of lantern").bounds();
        assert!(list.size.height >= px(96.) && list.bottom() <= bar.top(), "{view:?}: {list:?} and {bar:?}");
    }
}

#[gpui_kit::test]
fn the_window_says_what_happens_before_there_is_a_disk(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        reclaim_screen::init(cx).unwrap();
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut opened = None;
    let window = cx.open_window(SMALLEST, |window, cx| {
        let start = cx.new(|cx| Start::new(window, cx));
        let seen = events.clone();
        cx.subscribe(&start, move |_: &mut Root, _, event: &Event, _| seen.borrow_mut().push(event.clone())).detach();
        opened = Some(start.clone());
        Root::new(start, window, cx)
    });
    let start = opened.unwrap();
    let mut tell = |news: News| {
        let is_running = news.scanning.is_some();
        cx.update(|cx| start.update(cx, |start, cx| start.tell(news, cx)));
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let button = if is_running { "Stop" } else { "Scan again" };
            let place = window.find(button).bounds();
            assert!(place.bottom() < SMALLEST.height && place.right() < SMALLEST.width, "{place:?}");
            window.click(button, cx);
            window.elements().iter().filter_map(|element| element.label().map(ToOwned::to_owned)).collect::<Vec<_>>()
        })
        .unwrap()
    };
    let labels = tell(News { about: "The first scan".into(), ..running(&"Scanning. ".repeat(40)) });
    assert!(labels[0].starts_with("The first scan. Scanning. ") && labels.contains(&"Stop".to_owned()), "{labels:?}");
    let labels = tell(News { about: "No scan yet".into(), scanning: None, problems: vec![problem().into()] });
    assert!(labels[0].starts_with("No scan yet. The scan didn't work: ") && labels.contains(&"Scan again".to_owned()));
    assert_eq!(*events.borrow(), [Event::Stop, Event::Scan]);

    // What was measured for a problem is what is drawn. Else its end could be cut off, which says what is wrong.
    let mut height = |problems: Vec<gpui_kit::SharedString>| {
        cx.update(|cx| start.update(cx, |start, cx| start.tell(News { problems, ..News::default() }, cx)));
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let is_news = |id: Option<&gpui_kit::ElementId>| id.is_some_and(|id| id.to_string() == "news");
            window.elements().iter().find(|element| is_news(element.path().last())).unwrap().bounds().size.height
        })
        .unwrap()
    };
    let without = height(Vec::new());
    for (length, lines) in [(1, 1.), (12, 2.), (60, 4.)] {
        let words = format!("It is gone: {}(os error 2).", "word ".repeat(length));
        assert_eq!(height(vec![words.into()]) - without, px(10. + lines * 19.), "{length} words");
    }

    // Nothing has the keyboard on this page at first, and the Tab key still gets to the button.
    let keys = |cx: &mut TestAppContext, keys: [&str; 2]| {
        cx.update_window(window.into(), |_, window, cx| {
            window.blur(cx);
            for key in keys {
                window.render_frame(cx);
                window.press(key, cx);
            }
        })
        .unwrap();
    };
    events.borrow_mut().clear();
    keys(cx, ["tab", "enter"]);
    assert_eq!(*events.borrow(), [Event::Scan]);
}

/// Before, a part of it was cut off although the rest of the line was empty.
#[gpui_kit::test]
fn what_happened_to_the_last_scan_has_the_whole_line(cx: &mut TestAppContext) {
    let mut test = Test::open_with(cx, "big", View::List, (560., 600.));
    let about = "Scanned on 24 December 2026 at 10:12. The new scan was stopped";
    test.tell(News { about: about.into(), ..News::default() });
    let width = |test: &mut Test| test.in_window(|window, _| window.find("about the scans").bounds().size.width);
    assert!(width(&mut test) > px(560. * 0.7), "nothing else needs the line");
    test.tell(News { about: about.into(), ..running("Scanning. 5 files found") });
    assert!(width(&mut test) < px(560. * 0.6), "the rest is for how far the scan is");
}

/// GPUI says once that the colors are known, right after a window opens. It says the same when they change.
#[gpui_kit::test]
fn the_first_page_follows_the_colors_of_the_system(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        reclaim_screen::init(cx).unwrap();
    });
    let drawn = Rc::new(RefCell::new(0));
    cx.open_window(SMALLEST, |window, cx| {
        let start = cx.new(|cx| Start::new(window, cx));
        let count = drawn.clone();
        cx.observe(&start, move |_: &mut Root, _, _| *count.borrow_mut() += 1).detach();
        Root::new(start, window, cx)
    });
    cx.run_until_parked();
    assert_eq!(*drawn.borrow(), 1);
}
