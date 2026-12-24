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
            test.see("Scanned yesterday");
            test.click("Scan again");
            test.tell(running("Scanning. 5 files found"));
            test.see("Scanned yesterday. Scanning. 5 files found");
            assert_eq!(test.focused().as_deref(), Some("Stop"), "it is the same button");
            test.click("Stop");
            assert_eq!(*test.events.borrow(), [Event::Scan, Event::Stop]);
        }
    }
}

#[gpui_kit::test]
fn a_problem_covers_nothing_however_long_it_is(cx: &mut TestAppContext) {
    for view in VIEWS {
        let mut test = Test::open_with(&mut *cx, "big", view, (560., 600.));
        let main = if view == View::Bubbles { "What takes the space on This laptop" } else { "Contents" };
        let before = test.see(main).bounds();
        test.tell(News { problems: vec![problem().into(), "This scan isn't saved.".into()], ..News::default() });
        let (news, after) = (test.starting("The scan didn't work: /very-long/").bounds(), test.see(main).bounds());
        // One line for the button, four and one for the problems, and nothing between the bar and what is above it.
        assert_eq!(news.size.height, px(33. + 5. * 19.));
        assert!(after.bottom() + px(1.) == news.top() && news.bottom() < px(600.), "{after:?} and {news:?}");
        assert!(after.bottom() < before.bottom());
        // With an opened unit it stays the same.
        test.click("lantern, 187 GB");
        let list = test.see("Contents").bounds();
        assert!(list.bottom() <= test.starting("The scan didn't work: ").bounds().top(), "{list:?}");
        // And the space comes back.
        test.press(&["escape"]);
        test.tell(News::default());
        assert_eq!(test.see(main).bounds(), before);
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
        let start = cx.new(|cx| Start::new(None, cx));
        let seen = events.clone();
        cx.subscribe(&start, move |_: &mut Root, _, event: &Event, _| seen.borrow_mut().push(event.clone())).detach();
        opened = Some(start.clone());
        Root::new(start, window, cx)
    });
    let start = opened.unwrap();
    let mut tell = |news: News| {
        cx.update(|cx| start.update(cx, |start, cx| start.tell(Some(news), cx)));
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let button = window.find("scan").bounds();
            assert!(button.bottom() < SMALLEST.height && button.right() < SMALLEST.width, "{button:?}");
            window.click("scan", cx);
            window.elements().iter().filter_map(|element| element.label().map(ToOwned::to_owned)).collect::<Vec<_>>()
        })
        .unwrap()
    };
    let labels = tell(News { about: "The first scan".into(), ..running(&"Scanning. ".repeat(40)) });
    assert!(labels[0].starts_with("The first scan. Scanning. ") && labels.contains(&"Stop".to_owned()), "{labels:?}");
    let labels = tell(News { about: "No scan yet".into(), scanning: None, problems: vec![problem().into()] });
    assert!(labels[0].starts_with("No scan yet. The scan didn't work: ") && labels.contains(&"Scan again".to_owned()));
    assert_eq!(*events.borrow(), [Event::Stop, Event::Scan]);
}
