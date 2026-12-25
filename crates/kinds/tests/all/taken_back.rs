//! Work that was taken back, on the default branch or on its own (trap 11).

use std::{fs, os::unix::fs::PermissionsExt};

use crate::{
    finished::merge,
    work::{App, LINES},
};

/// Trap 11, first case. All of the ways to merge.
#[test]
fn work_that_was_taken_out_again_is_not_finished() {
    for how in ["merge", "fast-forward", "squash", "rebase", "rebase here"] {
        let app = App::new();
        app.work("side");
        if how != "fast-forward" {
            app.commit("app", "other", "1\n");
        }
        let before = app.git("app", &["rev-parse", "main"]);
        merge(&app, "side", how);
        app.git("app", &["checkout", "--quiet", &before, "--", "."]);
        app.git("app", &["rm", "--quiet", "--force", "side-file"]);
        app.git("app", &["commit", "--quiet", "--message=back"]);
        app.publish();
        app.your_call("side");
    }
}

/// Trap 11, second case. The default branch had the same change before, and doesn't anymore.
#[test]
fn work_that_lands_a_change_again_is_not_finished() {
    let app = App::new();
    app.work("older");
    app.change("app", "five", "five changed");
    app.git("app", &["revert", "--no-edit", "HEAD"]);
    app.publish();
    app.worktree("again");
    app.change("again", "five", "five changed");
    app.your_call("again");

    // On the same branch, after it was merged and reverted.
    let app = App::new();
    app.work("side");
    app.squash("side");
    app.git("app", &["revert", "--no-edit", "HEAD"]);
    app.publish();
    app.git("side", &["merge", "--quiet", "--no-edit", "main"]);
    assert_eq!(app.git("side", &["show", "side:list"]), LINES.replace("two", "two by side").trim_end());
    app.your_call("side");
}

/// Trap 11, third case. What was undone on the branch itself is nowhere else.
#[test]
fn work_that_was_undone_on_its_own_branch_is_not_finished() {
    let app = App::new();
    app.worktree("nothing");
    app.commit("nothing", "experiment", "a lot of work\n");
    app.git("nothing", &["revert", "--no-edit", "HEAD"]);
    let reason = "The work added, changed or removed experiment, and in the end it is as before. Earlier versions may be nowhere else";
    assert!(app.your_call("nothing").contains(reason));

    // The same after something that was merged.
    app.work("file");
    app.commit("file", "experiment", "a lot of work\n");
    app.git("file", &["rm", "--quiet", "experiment"]);
    app.git("file", &["commit", "--quiet", "--message=not now"]);
    app.commit("file", "attempt", "1\n");
    app.git("file", &["rm", "--quiet", "attempt"]);
    app.git("file", &["commit", "--quiet", "--message=not this"]);
    app.squash("file");
    let reason = "The work added, changed or removed attempt and 1 more, and in the end they are as before.";
    assert!(app.your_call("file").contains(reason));

    // In a file that also changed otherwise, before and after.
    app.work("line");
    app.change("line", "seven", "seven, an experiment");
    app.change("line", "nine", "nine by line");
    app.git("line", &["revert", "--no-edit", "HEAD~1"]);
    app.squash("line");
    app.your_call("line");

    // Together with another change, so the file was never like this before.
    app.work("edited");
    app.change("edited", "six", "six, an experiment");
    let list = fs::read_to_string(app.0.path("edited/list")).unwrap();
    app.commit("edited", "list", &list.replace("six, an experiment", "six").replace("nine", "nine by edited"));
    app.squash("edited");
    assert!(app.your_call("edited").contains("can't tell whether the work took back something in list"));

    // The same by hand, so no message says it.
    app.work("by-hand");
    let before = fs::read_to_string(app.0.path("by-hand/list")).unwrap();
    app.change("by-hand", "seven", "seven, an experiment");
    app.commit("by-hand", "list", &before);
    app.squash("by-hand");
    app.your_call("by-hand");

    // The message names a commit from before a rebase.
    app.work("rebased");
    app.change("rebased", "seven", "seven, an experiment");
    app.change("rebased", "nine", "nine by rebased");
    app.git("rebased", &["revert", "--no-edit", "HEAD~1"]);
    app.commit("app", "other", "1\n");
    app.git("rebased", &["rebase", "--quiet", "main"]);
    app.squash("rebased");
    assert!(app.your_call("rebased").contains("can't tell whether the work took back something in list"));

    // Tried, put back, and then the same line changed for good.
    app.work("again");
    let before = fs::read_to_string(app.0.path("again/list")).unwrap();
    app.change("again", "seven", "seven, an experiment");
    app.commit("again", "list", &before);
    app.change("again", "seven", "seven by again");
    app.squash("again");
    assert!(app.your_call("again").contains("can't tell whether the work took back something in list"));

    // The line next to it changed too.
    app.work("beside");
    app.change("beside", "four", "four, an experiment");
    let list = fs::read_to_string(app.0.path("beside/list")).unwrap();
    app.commit("beside", "list", &list.replace("four, an experiment", "four").replace("five", "five by beside"));
    app.squash("beside");
    assert!(app.your_call("beside").contains("can't tell whether the work took back something in list"));

    // Exactly what it was before.
    app.work("restored");
    app.commit("restored", "tracked", "an experiment\n");
    app.commit("restored", "tracked", "first\n");
    app.squash("restored");
    assert!(
        app.your_call("restored")
            .contains("The work added, changed or removed tracked, and in the end it is as before")
    );

    // Something large in a file that is gone in the end.
    app.work("replaced");
    app.commit("replaced", "tracked", &"hours of work\n".repeat(200));
    app.git("replaced", &["rm", "--quiet", "tracked"]);
    app.commit("replaced", "library", "1\n");
    app.squash("replaced");
    assert!(app.your_call("replaced").contains("can't tell whether the work took back something in tracked"));
    assert!(app.your_call("replaced").contains("The work removed, renamed or replaced tracked."));

    // A merge made the file, and no other commit.
    app.work("made");
    app.commit("app", "another", "1\n");
    app.publish();
    app.git("made", &["merge", "--quiet", "--no-ff", "--no-commit", "main"]);
    app.0.write("made/adapter", "hours of work\n");
    app.git("made", &["add", "adapter"]);
    app.git("made", &["commit", "--quiet", "--message=merge main"]);
    app.git("made", &["rm", "--quiet", "adapter"]);
    app.git("made", &["commit", "--quiet", "--message=not now"]);
    app.squash("made");
    assert!(app.your_call("made").contains("The work added, changed or removed adapter,"));

    // A merge can drop it too.
    app.work("merged");
    app.commit("app", "merged-file", "from main\n");
    app.publish();
    app.git("merged", &["merge", "--quiet", "--no-edit", "--strategy-option=theirs", "main"]);
    app.squash("merged");
    let reason = "The app can't tell whether the work took back something in merged-file";
    assert!(app.your_call("merged").contains(reason));
}

/// Trap 11, for every way that a step of the work can end. It has to be there as a whole, and everything
/// else could be a loss, so exactly one kind of row is finished.
#[test]
fn only_work_whose_steps_are_all_there_in_the_end_is_finished() {
    let ten = |list: &str| list.replace("three\n", &format!("three\n{}", "added\n".repeat(10)));
    let list = |line: &str, to: &str| LINES.replace(line, to);
    let steps = [
        ("in different places", list("two", "2"), list("two", "2").replace("eight", "8"), true),
        ("the same line twice", list("two", "2"), list("two", "II"), false),
        ("the line next to it", list("two", "2"), list("two", "2").replace("three", "3"), false),
        ("back", list("two", "2"), list("nine", "9"), false),
        ("back beside another change", list("two", "2"), list("three", "3"), false),
        ("one of two lines back", list("two\nthree", "2\n3"), list("three", "3"), false),
        ("ten lines, and two are left", ten(LINES), list("three\n", "three\nadded\nadded\n"), false),
        ("ten lines, and one other", ten(LINES), list("three\n", "three\nother\n"), false),
        ("ten lines, and none", ten(LINES), list("nine", "9"), false),
        ("everything new", "other\n".to_owned(), "again\n".to_owned(), false),
        ("not text", "a\0".to_owned(), "b\0".to_owned(), false),
    ];
    for (name, first, second, is_finished) in steps {
        let app = App::new();
        app.worktree("side");
        app.commit("side", "list", &first);
        app.commit("side", "list", &second);
        app.squash("side");
        if is_finished {
            drop(app.suggested("side"))
        } else {
            drop(app.your_call("side"))
        }
        assert_eq!(app.git("app", &["show", "main:list"]), second.trim_end(), "{name}");
    }
    // The file is something else in the end.
    for last in ["gone", "link", "moved", "may be run"] {
        let app = App::new();
        app.worktree("side");
        app.change("side", "two", "2");
        let file = app.0.path("side/list");
        match last {
            "may be run" => fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap(),
            "moved" => fs::rename(&file, app.0.path("side/other")).unwrap(),
            _ => fs::remove_file(&file).unwrap(),
        }
        if last == "link" {
            std::os::unix::fs::symlink("tracked", &file).unwrap();
        }
        app.commit("side", "new", "1\n");
        app.squash("side");
        // Who may run it is a change of its own, and the lines are all there.
        if last == "may be run" { drop(app.suggested("side")) } else { drop(app.your_call("side")) }
    }
}

/// Clearing a branch loses nothing then, and the reason says so.
#[test]
fn what_work_took_back_can_still_be_in_the_history() {
    let app = App::new();
    app.work("side");
    app.commit("side", "experiment", "1\n");
    app.git("side", &["rm", "--quiet", "experiment"]);
    app.git("side", &["commit", "--quiet", "--message=not now"]);
    app.commit("app", "other", "1\n");
    merge(&app, "side", "merge");
    let expected = "The work added, changed or removed experiment, and in the end it is as before. The history of origin/main still has every step";
    assert!(app.your_call("side").contains(expected));

    // The log of the branch says that both commits were made on it, also if the first one was merged alone.
    let app = App::new();
    app.worktree("side");
    app.change("side", "two", "two by side");
    app.commit("app", "other", "1\n");
    merge(&app, "side", "merge");
    app.change("side", "two by side", "two, corrected");
    merge(&app, "side", "merge");
    let expected = "The app can't tell whether the work took back something in list. The history of origin/main still has every step";
    assert!(app.your_call("side").contains(expected));
    // Not so if they are in different places.
    let app = App::new();
    app.worktree("side");
    app.change("side", "two", "two by side");
    app.commit("app", "other", "1\n");
    merge(&app, "side", "merge");
    app.change("side", "eight", "eight by side");
    merge(&app, "side", "merge");
    app.suggested("side");
}

/// Decision 61. The default branch had all of it once, and nothing shows what became of it.
#[test]
fn work_that_was_merged_and_changed_again_later_is_your_call() {
    let change = |app: &App, name: &str| match name {
        "its own line" => app.change("app", "two by side", "two by both"),
        "the line next to it" => app.change("app", "three", "three by someone else"),
        "back" => app.commit("app", "list", &LINES.replace("nine", "nine by someone else")),
        "moved" => {
            app.git("app", &["mv", "list", "moved"]);
            app.git("app", &["commit", "--quiet", "--message=move"]);
        }
        "removed" => {
            app.git("app", &["rm", "--quiet", "side-file"]);
            app.git("app", &["commit", "--quiet", "--message=remove"]);
        }
        _ => unreachable!("{name}"),
    };
    for name in ["its own line", "the line next to it", "back", "moved", "removed"] {
        for how in ["squash", "merge", "fast-forward"] {
            let app = App::new();
            app.work("side");
            if how == "merge" {
                app.commit("app", "other", "1\n");
            }
            merge(&app, "side", how);
            app.suggested("side");
            change(&app, name);
            app.publish();
            let reasons = app.your_call("side");
            // Git knows that it was merged only if the commits are in the history.
            let expected = match how {
                "merge" => "It was merged into origin/main with",
                "fast-forward" => "The history of origin/main has its commits, but the app can't find everything",
                _ => "If it was merged, the same parts may have changed again or moved",
            };
            assert!(reasons.contains(expected), "{name}, {how}: {reasons}");
        }
    }
}
