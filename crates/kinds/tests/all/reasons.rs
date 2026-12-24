//! What the app says about work that is the user's call. It has to be true, and some of it has to be complete (60).

use std::fs;

use crate::{
    finished::merge,
    work::{App, LINES},
};

/// Two additions in one place are all there, but the comparison can't show that. The reason must not claim more.
#[test]
fn a_reason_only_says_what_is_known() {
    let app = App::new();
    app.worktree("side");
    app.change("side", "two", "two\nfirst");
    app.change("side", "first", "first\nsecond");
    app.squash("side");
    let expected = "The app can't tell whether the work took back something in list";
    let maybe = "Earlier versions may be nowhere else";
    assert!(app.your_call("side").contains(&format!("{expected}. {maybe}")));

    let app = App::new();
    app.worktree("side");
    app.change("side", "two", "two\nfirst");
    app.change("side", "first", "first\nsecond");
    app.commit("app", "other", "1\n");
    merge(&app, "side", "merge");
    let expected = format!("{expected}. The history of origin/main still has every step");
    assert!(app.your_call("side").contains(&expected));
}

/// The user looks at what the reason names, so it has to name or count all of it.
#[test]
fn a_reason_names_everything_that_is_not_shown() {
    let app = App::new();
    app.commit("app", "lines", LINES);
    app.publish();
    app.worktree("side");
    // Two things that it took back in files that it kept, and one file.
    for (file, then) in [("list", LINES.replace("five", "five and more")), ("lines", LINES.replace("nine\n", ""))] {
        app.commit("side", file, &LINES.replace("five", "five\nhours of work"));
        app.commit("side", file, &then);
    }
    app.commit("side", "scratch", "1\n");
    app.git("side", &["rm", "--quiet", "scratch"]);
    app.git("side", &["commit", "--quiet", "--message=not this"]);
    app.git("side", &["rm", "--quiet", "tracked"]);
    app.commit("side", "own", "work\n");
    app.commit("side", "both", "1\n");
    app.commit("app", "both", "2\n");
    // Both sides made a file in this one, and the next one drops two files.
    app.git("side", &["merge", "--quiet", "--no-edit", "--strategy-option=ours", "main"]);
    let first = app.git("side", &["rev-parse", "HEAD"]);
    app.commit("app", "a", "a\n");
    app.commit("app", "b", "b\n");
    app.git("side", &["merge", "--quiet", "--no-edit", "--strategy=ours", "main"]);
    app.git("app", &["rm", "--quiet", "-r", "."]);
    app.git("app", &["checkout", "side", "--", "."]);
    app.commit("app", "moved", "a\nb\ntracked\n");
    app.publish();
    let merges = format!(
        "Its merge {} and 1 more may have changed or dropped something in a and 2 more, and the app can't show that origin/main did the same",
        &first[..8]
    );
    let expected = [
        "The work added, changed or removed scratch, and in the end it is as before",
        "The app can't tell whether the work took back something in lines and 1 more",
        "Earlier versions may be nowhere else",
        "The work removed, renamed or replaced tracked",
        "The app can't tell whether origin/main still has that somewhere else",
        &merges,
        "Everything else that the work changed is in origin/main",
    ];
    assert_eq!(app.scan().your_call("branch:side"), expected.join(". "));

    // If the app can't tell where for one of them, it says so.
    for name in ["third", "fourth"] {
        app.git("app", &["switch", "--quiet", "--create", name, "main~3"]);
        app.commit("app", name, "1\n");
        app.git("app", &["switch", "--quiet", "main"]);
        app.commit("app", name, "1\n");
    }
    app.git("side", &["merge", "--quiet", "--no-edit", "third", "fourth"]);
    app.publish();
    let reasons = app.scan().your_call("branch:side");
    assert!(reasons.contains("in a and 2 more and maybe in others, and the app"), "{reasons}");
}

/// The checks that guard a suggestion also tell the user something about anything else (60). These are all first reasons
/// that the code has, but for a scan that was stopped, for other checksums, which have a test of their own, and for a
/// computer without room for a temporary folder.
#[test]
fn what_the_checks_find_is_named_beside_every_reason() {
    let reasons = [
        ("is merged", "origin/main has everything that its commit changed"),
        ("is merged, and nothing shows by whom", "doesn't show that any of its commits was made on it"),
        ("removed a file", "The work removed, renamed or replaced tracked."),
        ("took something back", "The work added, changed or removed scratch,"),
        ("isn't merged", "can't find everything from its commit"),
        ("is new", "Git's log doesn't show that its last commit was made on it"),
        ("follows", "Git's log doesn't show that its last commit was made on it"),
        ("is empty", "Its commit changed no file"),
        ("was merged twice", "It was merged more than once"),
        ("and main were merged into each other", "were merged into each other"),
        ("began in several places", "cross, so the app can't tell where it began"),
        ("shares nothing", "It shares no history with"),
        ("can't be read", "Git couldn't say whether it is finished"),
        ("has no branch", "It has no commit, or the app couldn't read which one"),
        ("has the default branch", "It is the default branch"),
        ("has no default branch", "The app can't tell which branch is the default one"),
        ("has an unknown default branch", "Git doesn't know the default branch of its remote here"),
        ("is shallow", "Only the latest part of the history is on this disk"),
        ("has a broken ref", "Git couldn't say which branches there are"),
    ];
    for (how, reason) in reasons {
        for only_in_worktree in [false, true] {
            let app = App::new();
            app.commit("app", ".gitignore", ".env\n");
            app.publish();
            app.worktree("side");
            if only_in_worktree {
                app.git("side", &["switch", "--quiet", "--detach"]);
            }
            app.commit("side", "attempt", "hours of work\n");
            app.commit("side", "another", "hours of work\n");
            let dropped = ["HEAD", "HEAD~1"].map(|commit| app.git("side", &["rev-parse", commit]));
            if only_in_worktree {
                app.git("side", &["switch", "--quiet", "side"]);
            } else {
                app.git("side", &["reset", "--quiet", "--hard", "HEAD~2"]);
            }
            make_unfinished(&app, how);
            app.0.write("side/.env", "KEY=1\n");
            app.0.write("side/new-module/code", "hours of work\n");

            let found = app.scan();
            let worktree = found.your_call("worktree:side");
            let case = format!("{how}, {only_in_worktree}: {worktree}");
            assert!(worktree.contains(reason), "{case}");
            assert!(worktree.contains("Git doesn't have these files: .env, new-module/code"), "{case}");
            if how == "has a broken ref" {
                // Then the app doesn't know the branches, or what else has a commit.
                assert!(worktree.contains("can't tell whether clearing this would lose commits"), "{case}");
                continue;
            }
            // Both name the same one, so the worktree says it once.
            let loss = "Something older or dropped isn't on any branch, such as ";
            assert_eq!(worktree.matches(loss).count(), 1, "{case}");
            assert!(dropped.iter().any(|commit| worktree.contains(&format!("{loss}{},", &commit[..8]))), "{case}");
            let branch = found.your_call("branch:side");
            assert_eq!(branch.matches(loss).count(), usize::from(!only_in_worktree), "{case}\n{branch}");
            assert!(!branch.contains(".env"), "{case}\n{branch}");
        }
    }
}

/// People expect that commits stay when they remove a worktree. Without a branch they don't.
#[test]
fn a_worktree_says_if_nothing_else_has_its_last_commit() {
    for (how, is_lost) in [
        ("isn't merged", true),
        ("removed a file", true),
        ("has no default branch", true),
        ("has a stash", true),
        ("has a branch", false),
        ("has a tag", false),
        ("is new", false),
        ("is empty", false),
        ("is merged", false),
    ] {
        let app = App::new();
        app.git("app", &["worktree", "add", "--quiet", "--detach", "../side"]);
        match how {
            "is new" => {}
            "is empty" => drop(app.git("side", &["commit", "--quiet", "--allow-empty", "--message=nothing"])),
            _ => app.commit("side", "own", "hours of work\n"),
        }
        let commit = app.git("side", &["rev-parse", "HEAD"]);
        match how {
            "removed a file" => {
                app.git("side", &["rm", "--quiet", "tracked"]);
                app.git("side", &["commit", "--quiet", "--amend", "--message=own"]);
                app.squash(&app.git("side", &["rev-parse", "HEAD"]));
            }
            "is merged" => app.squash(&commit),
            "has no default branch" => make_unfinished(&app, how),
            "has a branch" => drop(app.git("app", &["branch", "kept", &commit])),
            "has a tag" => drop(app.git("app", &["tag", "kept", &commit])),
            "has a stash" => {
                app.0.write("side/tracked", "an edit\n");
                app.git("side", &["stash", "--quiet"]);
            }
            _ => {}
        }
        let found = app.scan();
        if how == "is merged" {
            found.suggested("worktree:side");
            continue;
        }
        let reasons = found.your_call("worktree:side");
        let commit = app.git("side", &["rev-parse", "HEAD"]);
        let expected =
            format!("No branch or tag leads to its last commit, {}, and clearing this can lose it", &commit[..8]);
        assert_eq!(reasons.contains(&expected), is_lost, "{how}: {reasons}");
    }
}

/// No answer to that question is a reason of its own.
#[test]
fn a_last_commit_that_can_not_be_asked_about_is_said() {
    let app = App::new();
    app.git("app", &["worktree", "add", "--quiet", "--detach", "../side"]);
    make_unfinished(&app, "can't be read");
    let reasons = app.scan().your_call("worktree:side");
    assert!(reasons.contains("Git couldn't say whether its last commit would be lost"), "{reasons}");
}

/// Git and other tools delete the names that they write for themselves, and nobody asks the user.
#[test]
fn only_a_branch_or_a_tag_keeps_a_commit() {
    let app = App::new();
    app.worktree("side");
    app.commit("side", "attempt", "hours of work\n");
    let dropped = app.git("side", &["rev-parse", "HEAD"]);
    app.0.write("side/tracked", "an edit\n");
    app.git("side", &["stash", "--quiet"]);
    app.git("side", &["reset", "--quiet", "--hard", "HEAD~1"]);
    app.commit("side", "own", "work\n");
    app.squash("side");
    let is_named = |by: &str| {
        let reasons = app.your_call("side");
        assert_eq!(reasons.matches("Something older or dropped isn't on any branch").count(), 2, "{by}: {reasons}");
    };
    is_named("a stash");
    app.git("side", &["stash", "drop", "--quiet"]);
    for name in ["refs/bisect/bad", "refs/worktree/look", "refs/rewritten/onto", "refs/notes/look", "refs/tool/state/1"]
    {
        app.git("app", &["update-ref", name, &dropped]);
        is_named(name);
        app.git("app", &["update-ref", "-d", name]);
    }
    for name in ["refs/heads/kept", "refs/tags/kept", "refs/remotes/origin/kept"] {
        app.git("app", &["update-ref", name, &dropped]);
        app.suggested("side");
        app.git("app", &["update-ref", "-d", name]);
    }
}

/// Makes the work on `side` in a way that gives the app another first reason.
fn make_unfinished(app: &App, how: &str) {
    let switch = |arguments: &[&str]| drop(app.git("app", &[&["switch", "--quiet"], arguments].concat()));
    let bring = |folder: &str, what: &str| {
        app.git(folder, &["merge", "--quiet", "--no-ff", "--no-edit", what]);
    };
    match how {
        "is new" => {}
        "is merged" => {
            app.commit("side", "own", "work\n");
            app.squash("side");
        }
        "is merged, and nothing shows by whom" => {
            switch(&["--create", "elsewhere"]);
            app.commit("app", "own", "work\n");
            switch(&["main"]);
            app.squash("elsewhere");
            app.git("side", &["reset", "--quiet", "--hard", "elsewhere"]);
        }
        "removed a file" => {
            app.git("side", &["rm", "--quiet", "tracked"]);
            app.commit("side", "own", "work\n");
            app.squash("side");
        }
        "took something back" => {
            app.commit("side", "scratch", "1\n");
            app.git("side", &["rm", "--quiet", "scratch"]);
            app.commit("side", "own", "work\n");
            app.squash("side");
        }
        "isn't merged" => app.commit("side", "own", "work\n"),
        "follows" => {
            app.commit("app", "other", "1\n");
            app.publish();
            app.git("side", &["merge", "--quiet", "--ff-only", "main"]);
        }
        "is empty" => drop(app.git("side", &["commit", "--quiet", "--allow-empty", "--message=nothing"])),
        "was merged twice" => {
            app.commit("side", "own", "1\n");
            app.git("app", &["branch", "first", "side"]);
            app.commit("app", "other", "1\n");
            bring("side", "main");
            bring("app", "first");
            app.commit("side", "second", "2\n");
            bring("app", "side");
            app.publish();
        }
        "and main were merged into each other" => {
            app.commit("side", "own", "1\n");
            app.commit("app", "other", "1\n");
            app.git("app", &["branch", "before", "main"]);
            bring("app", "side");
            bring("side", "before");
            app.publish();
        }
        "began in several places" => {
            for name in ["one", "two"] {
                switch(&["--create", name, "main"]);
                app.commit("app", name, "1\n");
            }
            for (name, from, other) in [("first", "one", "two"), ("second", "two", "one")] {
                switch(&["--create", name, from]);
                bring("app", other);
            }
            switch(&["--create", "more"]);
            app.commit("app", "more", "1\n");
            switch(&["main"]);
            bring("app", "first");
            bring("app", "second");
            app.publish();
            app.git("side", &["reset", "--quiet", "--hard", "first"]);
            app.commit("side", "own", "1\n");
            bring("side", "more");
            bring("side", "main");
        }
        "shares nothing" => {
            let root = app.git("side", &["commit-tree", "HEAD^{tree}", "-m", "root"]);
            app.git("side", &["reset", "--quiet", "--hard", &root]);
        }
        "can't be read" => {
            app.commit("side", "own", "work\n");
            let folder = app.git("side", &["rev-parse", "HEAD^{tree}"]);
            fs::remove_file(app.0.path(&format!("app/.git/objects/{}/{}", &folder[..2], &folder[2..]))).unwrap();
        }
        "has no branch" => drop(app.git("side", &["switch", "--quiet", "--orphan", "nowhere"])),
        "has the default branch" => {
            switch(&["--detach"]);
            app.git("side", &["switch", "--quiet", "main"]);
        }
        "has no default branch" => {
            app.git("app", &["remote", "remove", "origin"]);
            app.git("app", &["branch", "--move", "main", "trunk"]);
        }
        "has an unknown default branch" => {
            app.git("app", &["remote", "set-head", "origin", "--delete"]);
            app.git("app", &["update-ref", "-d", "refs/remotes/origin/main"]);
        }
        "is shallow" => {
            let root = app.git("app", &["rev-list", "--max-parents=0", "main"]);
            app.0.write("app/.git/shallow", &format!("{root}\n"));
        }
        "has a broken ref" => app.0.write("app/.git/refs/heads/broken", &format!("{}\n", "1".repeat(40))),
        other => panic!("{other}"),
    }
}

/// Trap 12. Git doesn't notice that the default branch has a new name.
#[test]
fn work_has_to_be_in_every_branch_that_can_be_the_default_one() {
    let app = App::new();
    app.git("app", &["push", "--quiet", "origin", "main:master"]);
    app.git("app", &["remote", "set-head", "origin", "master"]);
    app.work("side");
    app.squash("side");
    assert!(app.your_call("side").contains("origin/master"));
    assert_eq!(app.scan().your_call("branch:main"), "It can be the default branch");
    app.git("app", &["push", "--quiet", "origin", "main:master"]);
    app.suggested("side");
    // The new one doesn't have what only the old one got.
    app.work("late");
    app.git("app", &["push", "--quiet", "origin", "late:master"]);
    assert!(app.your_call("late").contains("origin/main"));

    // Work goes to another branch first, and only that has it.
    let app = App::new();
    app.git("app", &["push", "--quiet", "origin", "main:develop"]);
    app.git("app", &["remote", "set-head", "origin", "develop"]);
    // What is the same for both is there once.
    app.worktree("empty");
    app.git("empty", &["commit", "--quiet", "--allow-empty", "--message=nothing"]);
    assert_eq!(app.scan().your_call("branch:empty"), "Its commit changed no file");
    app.work("side");
    app.git("app", &["push", "--quiet", "origin", "side:develop"]);
    assert!(app.your_call("side").contains("origin/develop has all of the work, and it can be the default branch too"));

    // That one has it with a doubt says nothing about the other, which doesn't have it at all.
    for name in ["main", "develop"] {
        let app = App::new();
        app.git("app", &["push", "--quiet", "origin", "main:develop"]);
        app.git("app", &["remote", "set-head", "origin", "develop"]);
        app.worktree("side");
        app.git("side", &["rm", "--quiet", "tracked"]);
        app.commit("side", "own", "work\n");
        app.git("app", &["push", "--quiet", "origin", &format!("side:{name}")]);
        app.git("side", &["commit", "--quiet", "--amend", "--message=another"]);
        let reasons = app.your_call("side");
        assert!(reasons.contains("can't find everything from its commit"), "{name}: {reasons}");
    }

    // Both have doubts, and each has its own. Main has the commit that removed a file in its history.
    let app = App::new();
    app.git("app", &["push", "--quiet", "origin", "main:develop"]);
    app.git("app", &["remote", "set-head", "origin", "develop"]);
    app.worktree("side");
    app.commit("side", "scratch", "1\n");
    app.git("side", &["rm", "--quiet", "scratch"]);
    app.git("side", &["rm", "--quiet", "tracked"]);
    app.commit("side", "own", "work\n");
    app.git("app", &["switch", "--quiet", "--create", "develop", "main"]);
    app.git("app", &["merge", "--quiet", "--squash", "side"]);
    app.git("app", &["commit", "--quiet", "--message=side"]);
    app.git("app", &["push", "--quiet", "origin", "develop"]);
    app.git("app", &["switch", "--quiet", "main"]);
    merge(&app, "side", "merge");
    let reasons = app.your_call("side");
    for expected in [
        "The work added, changed or removed scratch, and in the end it is as before. Earlier versions",
        "The work added, changed or removed scratch, and in the end it is as before. The history of origin/main",
        "The work removed, renamed or replaced tracked. The app can't tell whether origin/develop still has that",
    ] {
        assert!(reasons.contains(expected), "{expected}: {reasons}");
    }

    // Only one has a doubt, and the other has the work.
    let app = App::new();
    app.git("app", &["push", "--quiet", "origin", "main:develop"]);
    app.git("app", &["remote", "set-head", "origin", "develop"]);
    app.worktree("side");
    app.git("side", &["rm", "--quiet", "tracked"]);
    app.commit("side", "own", "work\n");
    app.git("app", &["push", "--quiet", "origin", "side:main"]);
    app.git("app", &["switch", "--quiet", "--create", "develop", "main"]);
    app.git("app", &["merge", "--quiet", "--squash", "side"]);
    app.git("app", &["commit", "--quiet", "--message=side"]);
    app.git("app", &["push", "--quiet", "origin", "develop"]);
    let reasons = app.your_call("side");
    assert!(reasons.contains("The work removed, renamed or replaced tracked."), "{reasons}");
    assert!(reasons.contains("origin/main has all of the work, and it can be the default branch too"), "{reasons}");

    // A remote where nothing says which one it is.
    app.git("origin.git", &["branch", "--move", "main", "trunk"]);
    app.git("origin.git", &["branch", "--delete", "--force", "develop"]);
    app.git("app", &["remote", "set-head", "origin", "--delete"]);
    app.git("app", &["-c", "remote.origin.followRemoteHEAD=never", "fetch", "--quiet", "--prune"]);
    assert!(app.your_call("side").contains("Git doesn't know the default branch of its remote here"));
}
