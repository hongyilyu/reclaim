//! Selecting, planning and removing.

use reclaim_screen::data::{Plan, Recovery};

use super::*;

#[gpui_kit::test]
fn opening_a_unit_selects_nothing_and_applications_offer_nothing(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::List);
    test.click("lantern, 187 GB");
    let checked = test.in_window(|window, _| {
        let boxes = window.find_all_by_role(gpui_kit::Role::CheckBox);
        assert!(!boxes.is_empty());
        boxes.iter().filter(|element| element.checked() == Some(true)).count()
    });
    assert_eq!(checked, 0);
    test.see("329 GB free of 994 GB");

    test.press(&["escape"]);
    test.click("Phone Simulator, 41.3 GB");
    test.starting("Data, 6.7 GB");
    let checkboxes = test.in_window(|window, _| window.find_all_by_role(gpui_kit::Role::CheckBox).len());
    assert_eq!(checkboxes, 0);
}

#[gpui_kit::test]
fn a_selection_survives_switching_views_but_not_another_unit(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    test.click("lantern, 187 GB");
    test.click("Select all");
    test.see("5 worktrees and 7 branches selected");
    test.see("329 GB free, 401 GB after this");
    test.click("List");
    test.see("5 worktrees and 7 branches selected");
    test.click("Bubbles");
    test.see("5 worktrees and 7 branches selected");

    test.press(&["escape"]);
    test.click("atlas-mobile, 28.6 GB");
    test.see("329 GB free of 994 GB");
    test.press(&["escape"]);
    test.click("lantern, 187 GB");
    assert!(test.try_see("5 worktrees and 7 branches selected").is_none());
}

/// Opens the big project and asks to remove what is the user's call.
pub(crate) fn plan_for_your_call(test: &mut Test, action: &str) {
    test.resize(900., 1_600.);
    test.click("lantern, 187 GB");
    for part in ["sync-engine", "billing-webhooks", "local-summaries"] {
        test.click(part);
    }
    test.click(action);
    test.show_plan();
    test.resize(900., 2_400.);
    test.wait();
}

#[gpui_kit::test]
fn without_a_recovery_file_everything_that_would_be_lost_is_named(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    plan_for_your_call(&mut test, "Remove 3 worktrees and their branches");
    let ignored = "2 ignored files in billing-webhooks that the recovery file leaves out";
    // With a recovery file only what it doesn't hold is lost.
    test.see(ignored);
    test.see("local/customers.csv");
    assert!(test.try_see("9 commits in sync-engine").is_none());

    test.click("Save a recovery file first");
    for lost in [
        "9 commits in sync-engine",
        "8c1f20e Try another way to page through chapters",
        "Uncommitted changes in 4 files in billing-webhooks",
        "src/billing.rs",
        "The .env of local-summaries",
        "local-summaries/.env",
        ignored,
    ] {
        test.see(lost);
    }
}

#[gpui_kit::test]
fn the_recovery_file_is_on_again_for_the_next_removal(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    plan_for_your_call(&mut test, "Remove 3 worktrees and their branches");
    assert_eq!(test.see("Save a recovery file first").checked(), Some(true));
    test.click("Save a recovery file first");
    assert_eq!(test.see("Save a recovery file first").checked(), Some(false));
    test.click("Go back");
    test.click("Remove 3 worktrees and their branches");
    test.show_plan();
    assert_eq!(test.see("Save a recovery file first").checked(), Some(true));
}

#[gpui_kit::test]
fn nothing_runs_without_the_last_confirmation_and_nothing_runs_twice(cx: &mut TestAppContext) {
    for view in VIEWS {
        let mut test = Test::open_with(&mut *cx, "big", view, (900., 760.));
        test.click("lantern, 187 GB");
        test.click("Select all");
        // The second half of a double click lands where the button of the plan appears.
        let at = test.starting("Delete 7 branches").bounds().center();
        test.click_nth(at, 1);
        test.show_plan();
        if view == View::Bubbles {
            let confirm = test.in_window(|window, _| window.find("confirm").bounds());
            assert!(confirm.contains(&at), "{confirm:?} isn't under the pointer at {at:?}");
        }
        test.click_nth(at, 2);
        assert_eq!(test.runs(), 0);
        // A key on the plan itself does nothing either.
        test.press(&["enter", "space"]);
        assert_eq!(test.runs(), 0);
        let at = test.in_window(|window, _| window.find("confirm").bounds().center());
        test.click_at(at, 3);
        assert_eq!(test.runs(), 1);
        test.click_at(at, 1);
        test.press(&["enter", "escape"]);
        assert_eq!(test.runs(), 1);
        // Nothing else can be opened while it runs.
        test.click("This laptop");
        test.see("Delete 7 branches");
    }
}

#[gpui_kit::test]
fn the_plan_that_runs_is_the_plan_that_was_shown(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    plan_for_your_call(&mut test, "Remove 3 worktrees, keep their branches");
    test.click("Save a recovery file first");
    test.confirm();
    let events = test.events.borrow();
    let Some(Event::Run(confirmed)) = events.last() else { panic!("nothing runs") };
    assert_eq!(confirmed.request, test.prepared());
    assert_eq!(confirmed.plan, test.sample.plan(&confirmed.request).unwrap());
    assert!(!confirmed.write_recovery);
}

#[gpui_kit::test]
fn a_result_says_what_was_left_out(cx: &mut TestAppContext) {
    let mut test = Test::open_with(cx, "big", View::Bubbles, (900., 1_600.));
    test.click("lantern, 187 GB");
    test.click("Select all");
    test.click("Remove 5 worktrees, keep their branches");
    test.show_plan();
    test.confirm();
    test.finish(&[
        ("epub-footnotes", Trouble::Skip("A server is running in it.".to_owned())),
        ("settings-rewrite", Trouble::Fail("Permission denied.".to_owned())),
    ]);
    test.see("Done, except for 3 steps");
    test.see("Open the recovery file at ~/.reclaim/recovery/2026-12-24.tar.zst.");
    test.see("Step 1, Write the recovery file, ~/.reclaim/recovery/2026-12-24.tar.zst, Done");
    test.see("Step 2, Remove the folder, ~/worktrees/lantern/reader-highlights, 17.8 GB, Done");
    test.see(
        "Step 3, Remove the folder, ~/worktrees/lantern/epub-footnotes, 15.1 GB, Left out. A server is running in it.",
    );
    test.starting("Step 5, Remove the folder, ~/worktrees/lantern/settings-rewrite, 12.9 GB, Didn't work.");
    test.starting("Step 6, Remove the folder, ~/worktrees/lantern/fix-cover-crop, 11.4 GB, Not started");
    // Two of five worktrees went, with 17.8 and 14.6 GB.
    test.see("32.4 GB freed. You now have 362 GB free.");
    test.click("Back to lantern");
    test.see("362 GB free of 994 GB");
    test.starting("epub-footnotes, 15.1 GB, Merged in #402, 6 weeks ago. ~/");
}

#[gpui_kit::test]
fn a_unit_that_is_gone_leads_back_to_where_it_was(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "folders", View::List);
    test.click("frames, 38.2 GB");
    test.see("38.2 GB, 19% of the disk, large folder at ~/scratch/frames");
    test.click("Remove the folder, frees 38.2 GB");
    test.show_plan();
    test.see("The folder and everything in it. There is no recovery file for a large folder.");
    assert!(test.try_see("Save a recovery file first").is_none());
    test.confirm();
    test.finish(&[]);
    test.see("Done");
    test.click("Back to This laptop");
    test.starting("Small files, 12.0 GB");
}

#[gpui_kit::test]
fn a_large_folder_says_what_is_in_the_way_and_what_would_be_lost(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "folders", View::List);
    test.click("tests/out, 17.4 GB, large folder at ~/scratch/tests/out");
    test.see("tests/out");
    test.starting("Remove the folder isn't possible. The worktree nightly of test-bench is inside.");
    test.press(&["escape"]);
    test.click("old-laptop/out, 11.9 GB, large folder at ~/Downloads/old-laptop/out");
    test.click("Remove the folder");
    test.show_plan();
    test.see("2 commits in a repository inside it");
    test.see("experiments/fit.py");
}

#[gpui_kit::test]
fn what_cannot_be_done_says_why(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "trouble", View::Bubbles);
    test.click("unplugged-drive");
    test.click("on-a-usb-stick");
    test.see("Remove 1 worktree, keep its branch isn't possible. The drive it is on isn't connected.");
    test.press(&["escape"]);

    test.click("half-a-copy");
    test.click("broken-index");
    test.click("Remove 1 worktree, keep its branch");
    test.show_plan();
    test.see("The steps couldn't be worked out. Git can't read the index of broken-index.");
    test.see("1 worktree selected");
}

#[gpui_kit::test]
fn a_long_reason_can_be_read_to_its_end(cx: &mut TestAppContext) {
    for view in VIEWS {
        let mut test = Test::open_with(&mut *cx, "folders", view, (560., 600.));
        test.click("old-backups, 6.2 GB");
        let reason = test.starting("Remove the folder isn't possible. Another disk or folder is connected inside, at ");
        assert!(reason.label().unwrap().ends_with("/external-drive"));
        let (reason, news) = (reason.bounds(), test.in_window(|window, _| window.find("news").bounds()));
        assert!(reason.size.height > px(100.) && reason.bottom() <= news.top(), "{reason:?} and {news:?}");
    }
}

#[gpui_kit::test]
fn an_answer_nobody_waits_for_is_ignored(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::List);
    test.click("lantern, 187 GB");
    test.click("reader-highlights");
    test.click("Remove 1 worktree, keep its branch");
    let old = test.prepared();
    test.press(&["escape"]);
    test.click("Remove 1 worktree and its branch");
    let plan = test.sample.plan(&old);
    let screen = test.screen.clone();
    test.in_window(|window, cx| screen.update(cx, |screen, cx| screen.show_plan(old.id, plan, window, cx)));
    test.see("Working out the exact steps.");
}

#[gpui_kit::test]
fn newer_data_has_the_plan_made_again_before_it_can_be_confirmed(cx: &mut TestAppContext) {
    for view in VIEWS {
        let mut test = Test::open(&mut *cx, "big", view);
        plan_for_your_call(&mut test, "Remove 3 worktrees and their branches");
        test.click("Save a recovery file first");
        let confirm = test.in_window(|window, _| window.find("confirm").bounds().center());
        test.show((*test.sample).clone());
        test.see("Checking again");
        test.click_at(confirm, 1);
        test.press(&["enter", "space"]);
        assert_eq!(test.runs(), 0);

        // The answer is the same, so everything is as the user left it.
        test.show_plan();
        assert_eq!(test.see("Save a recovery file first").checked(), Some(false));
        test.confirm();
        assert_eq!(test.confirmed().request, test.prepared());
    }
}

#[gpui_kit::test]
fn a_plan_that_would_lose_more_than_it_said_is_dropped(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    plan_for_your_call(&mut test, "Remove 3 worktrees and their branches");
    // Nothing that the list of parts shows is different.
    let mut newer = (*test.sample).clone();
    let billing = newer.facts.iter_mut().find(|((_, part), _)| part.ends_with("billing-webhooks"));
    billing.unwrap().1.changed.push("src/invoices.rs".to_owned());
    test.show(newer);
    test.show_plan();
    test.see("This changed on the disk, so nothing was removed. Look at it again first.");
    test.click("Remove 3 worktrees and their branches");
    test.show_plan();
    test.click("Save a recovery file first");
    test.see("src/invoices.rs");
    assert_eq!(test.runs(), 0);
}

#[gpui_kit::test]
fn a_plan_is_dropped_when_its_parts_change(cx: &mut TestAppContext) {
    let mut test = Test::open_with(cx, "big", View::List, (900., 1_600.));
    test.click("lantern, 187 GB");
    test.click("target, 41.7 GB");
    test.click("Clear build output");
    test.show_plan();
    // Build output grows in newer data.
    test.later();
    test.show_plan();
    test.starting("This changed on the disk, so nothing was removed.");
    assert_eq!(test.runs(), 0);
    test.see("1 build folder selected");
}

/// A run of 17 steps and a recovery file, which is more than fits into the window.
struct LongRun(Run);

impl LongRun {
    fn start(test: &mut Test) -> Self {
        test.click("lantern, 187 GB");
        test.click("Select all");
        test.click("Remove everything selected");
        test.show_plan();
        test.confirm();
        Self(test.confirmed().start())
    }

    /// Goes on to a step. The app reports each change by itself, and both of these before the next frame.
    fn go_to(&mut self, test: &mut Test, step: usize) {
        let screen = test.screen.clone();
        test.in_window(|window, cx| {
            if step > 0 {
                self.0.steps[step - 1] = Progress::Done;
                screen.update(cx, |screen, cx| screen.show_run(self.0.clone(), window, cx));
            }
            self.0.steps[step] = Progress::Now;
            screen.update(cx, |screen, cx| screen.show_run(self.0.clone(), window, cx));
        });
        test.wait();
    }

    /// Goes through these steps, and each has to be in view.
    #[track_caller]
    fn follow(&mut self, test: &mut Test, steps: std::ops::Range<usize>) {
        for step in steps {
            self.go_to(test, step);
            // The recovery file is the first one.
            let name = format!("Step {}, ", step + 2);
            assert!(test.starting(&name).visible(), "{name}is out of view");
        }
    }
}

#[gpui_kit::test]
fn the_list_goes_along_with_the_steps_until_the_user_scrolls_away(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    let mut run = LongRun::start(&mut test);
    run.follow(&mut test, 0..10);
    let list = test.see("What will happen").bounds();
    test.wheel(list.center(), 2_000.);
    let before = test.starting("Step 1, ").bounds();
    for step in 10..13 {
        run.go_to(&mut test, step);
    }
    assert_eq!(test.starting("Step 1, ").bounds(), before);
    // Whoever scrolls back to the current step wants to see it go on.
    test.wheel(list.center(), -2_000.);
    run.follow(&mut test, 13..16);
}

#[gpui_kit::test]
fn a_window_that_shows_the_current_step_again_goes_along_with_the_next_ones(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    let mut run = LongRun::start(&mut test);
    run.follow(&mut test, 0..11);
    let list = test.see("What will happen").bounds();
    test.wheel(list.center(), 2_000.);
    let has = |test: &mut Test, step: &str| test.labels().iter().any(|label| label.starts_with(step));
    assert!(!has(&mut test, "Step 12, "));
    test.resize(900., 1_050.);
    test.wait();
    assert!(test.starting("Step 12, ").visible() && !has(&mut test, "Step 18, "));
    run.follow(&mut test, 11..17);
}

#[gpui_kit::test]
fn a_smaller_list_still_goes_along_with_the_steps(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    let mut run = LongRun::start(&mut test);
    run.follow(&mut test, 0..10);
    test.resize(900., 600.);
    test.wait();
    assert!(test.starting("Step 11, ").visible(), "the current step is brought back");
    run.follow(&mut test, 10..13);

    let mut test = Test::open_with(cx, "big", View::List, (560., 600.));
    let mut run = LongRun::start(&mut test);
    run.follow(&mut test, 0..10);
    // Between two steps nothing is running.
    run.0.steps[9] = Progress::Done;
    test.show_run(run.0.clone());
    test.click("Bubbles");
    run.follow(&mut test, 10..13);

    // A result isn't a run. It stays at its top.
    test.resize(900., 1_600.);
    test.finish(&[]);
    assert!(test.starting("Step 18, ").visible());
    test.resize(900., 600.);
    test.wait();
    assert!(test.see("71.8 GB freed. You now have 401 GB free.").visible());
}

#[gpui_kit::test]
fn a_plan_is_dropped_when_something_gets_in_its_way(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "folders", View::List);
    test.click("frames, 38.2 GB");
    test.click("Remove the folder");
    test.show_plan();
    let mut newer = (*test.sample).clone();
    for facts in newer.facts.values_mut() {
        facts.blocked = Some("The worktree new-parser of kettle is inside.".to_owned());
    }
    test.show(newer);
    test.see("This changed on the disk, so nothing was removed. Look at it again first.");
    test.see("Remove the folder isn't possible. The worktree new-parser of kettle is inside.");
    assert_eq!(test.runs(), 0);
}

#[gpui_kit::test]
fn a_recovery_file_alone_is_not_a_removal(cx: &mut TestAppContext) {
    let mut test = Test::open_with(cx, "trouble", View::List, (900., 1_600.));
    test.click("leaky-boat");
    test.click("owned-by-root");
    test.click("Remove 1 worktree and its branch");
    test.show_plan();
    test.confirm();
    test.finish(&[("owned-by-root", Trouble::Fail("Permission denied.".to_owned()))]);
    test.see("Nothing was removed");
    test.see("0 B freed. You now have 112 GB free.");
    // The branch stays when its worktree does.
    test.click("Back to leaky-boat");
    test.starting("owned-by-root, 7.0 GB");
}

#[gpui_kit::test]
fn a_late_answer_about_an_old_run_changes_nothing(cx: &mut TestAppContext) {
    let mut test = Test::open_with(cx, "big", View::List, (900., 1_600.));
    test.click("lantern, 187 GB");
    let mut runs = ["reader-highlights", "epub-footnotes"].map(|part| {
        test.click(part);
        test.click("Remove 1 worktree, keep its branch");
        test.show_plan();
        test.confirm();
        let run = test.finish(&[]);
        test.click("Back to lantern");
        run
    });
    test.show_run(runs[1].clone());
    test.see("Select all");

    test.click("settings-rewrite");
    test.click("Remove 1 worktree, keep its branch");
    test.show_plan();
    test.confirm();
    test.show_run(runs[0].clone());
    test.see("Working");
    // Its own result counts.
    runs[0].request = test.confirmed().request.id;
    test.show_run(runs[0].clone());
    test.see("Back to lantern");
    test.see("Select all");
}

#[gpui_kit::test]
fn a_full_disk_says_what_helps(cx: &mut TestAppContext) {
    let mut test = Test::open_with(cx, "no-space", View::List, (900., 1_600.));
    test.click("lantern, 116 GB");
    test.click("dark-mode-covers");
    test.click("Delete 1 branch");
    test.show_plan();
    test.confirm();
    test.finish(&[]);
    test.see("Nothing was removed");
    test.starting("The recovery file comes first, so no step was started. If there is no space for it");
    test.click("Back to lantern");
    test.click("dark-mode-covers");
    test.click("Delete 1 branch");
    test.show_plan();
    test.click("Save a recovery file first");
    test.confirm();
    test.finish(&[]);
    test.see("Done");
}

#[gpui_kit::test]
fn a_plan_for_a_folder_never_has_a_recovery_file(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "folders", View::Bubbles);
    test.click("frames, 38.2 GB");
    test.click("Remove the folder");
    let request = test.prepared();
    let recovery = Recovery { path: "/home/robin/file".into(), size: 1, holds: "Nothing".into() };
    let plan = Plan { recovery: Some(recovery), ..test.sample.plan(&request).unwrap() };
    let screen = test.screen.clone();
    test.in_window(|window, cx| screen.update(cx, |screen, cx| screen.show_plan(request.id, Ok(plan), window, cx)));
    test.wait();
    test.see("The folder and everything in it. There is no recovery file for a large folder.");
    assert!(test.try_see("Save a recovery file first").is_none());
    test.confirm();
    assert!(!test.confirmed().write_recovery);
}

#[gpui_kit::test]
fn the_command_that_undoes_a_removal_can_be_copied(cx: &mut TestAppContext) {
    for is_written in [true, false] {
        let mut test = Test::open_with(&mut *cx, "big", View::List, (900., 1_200.));
        test.click("lantern, 187 GB");
        test.click("epub-footnotes");
        test.click("Remove 1 worktree, keep its branch");
        test.show_plan();
        if !is_written {
            test.click("Save a recovery file first");
        }
        test.confirm();
        test.finish(&[]);
        assert_eq!(test.try_see("Copy this command").is_some(), is_written);
        if is_written {
            test.starting("Open the recovery file at ~/.reclaim/");
            let command = "reclaim restore /home/robin/.reclaim/recovery/2026-12-24.tar.zst";
            test.tab_to("Copy this command");
            assert_eq!(test.about_focused()["description"], command, "nothing else reads it");
            test.press(&["enter"]);
            let copied = test.cx.read_from_clipboard().and_then(|copied| copied.text());
            assert_eq!(copied.as_deref(), Some(command));
            test.see(command);
        }
    }
}

#[gpui_kit::test]
fn the_last_button_says_all_of_what_it_does(cx: &mut TestAppContext) {
    let mut test = Test::open(cx, "big", View::Bubbles);
    plan_for_your_call(&mut test, "Remove 3 worktrees and their branches");
    let confirm = test.in_window(|window, _| window.find("confirm").bounds());
    let back = test.see("Go back").bounds();
    // It needs two lines, and the button next to it stays as it is.
    assert!(confirm.size.height > back.size.height + px(15.), "{confirm:?} next to {back:?}");
    assert_eq!(confirm.center().y, back.center().y);
}
