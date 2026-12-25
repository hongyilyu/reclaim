//! Which branches and worktrees are suggested because their work is in the default branch, and which
//! only look like it. The traps are those in docs/known-traps.md.

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
};

use reclaim_core::Finding;

use crate::{
    fixture::{Fixture, OWNER, STRANGER},
    work::{App, LINES},
};

/// How work gets into `main`.
pub fn merge(app: &App, name: &str, how: &str) {
    let range = format!("main..{name}");
    let arguments: &[&str] = match how {
        "merge" => &["merge", "--quiet", "--no-ff", "--no-edit", name],
        "fast-forward" | "rebase here" => &["merge", "--quiet", "--ff-only", name],
        "squash" => return app.squash(name),
        // GitHub writes the commits again.
        "rebase" => &["cherry-pick", &range],
        _ => unreachable!("{how}"),
    };
    if how == "rebase here" {
        app.git(name, &["rebase", "--quiet", "main"]);
    }
    app.git("app", arguments);
    app.publish();
}

#[test]
fn work_is_finished_however_it_was_merged() {
    for how in ["merge", "fast-forward", "squash", "rebase", "rebase here"] {
        for is_deleted in [true, false] {
            let app = App::new();
            app.work("side");
            app.git("side", &["push", "--quiet", "--set-upstream", "origin", "side"]);
            if how != "fast-forward" {
                app.change("app", "eight", "eight by someone else");
            }
            merge(&app, "side", how);
            app.commit("app", "later", "something else\n");
            app.publish();
            if is_deleted {
                app.git("app", &["push", "--quiet", "origin", "--delete", "side"]);
            }
            let proof = app.suggested("side");
            assert!(proof.contains("origin/main"), "{how}: {proof}");
            assert_eq!(proof.contains("merged into origin/main with"), how == "merge", "{proof}");
            // The branch stays when only the worktree goes, and without it, it is judged alone.
            app.git("app", &["worktree", "remove", "side"]);
            app.scan().suggested("branch:side");
        }
    }
}

#[test]
fn a_project_without_a_remote_has_a_local_default_branch() {
    let app = App::new();
    app.git("app", &["remote", "remove", "origin"]);
    app.work("side");
    assert!(app.your_call("side").contains("from its 2 commits in main"));
    app.git("app", &["merge", "--quiet", "--no-ff", "--no-edit", "side"]);
    assert!(app.suggested("side").contains("main still has everything"));
    app.git("app", &["branch", "--move", "main", "trunk"]);
    assert!(app.your_call("side").contains("can't tell which branch is the default one"));
}

/// The part of the unit that isn't work, and what is the project itself.
#[test]
fn the_default_branch_and_the_main_checkout_are_not_suggested() {
    let app = App::new();
    app.work("side");
    app.squash("side");
    app.git("app", &["switch", "--quiet", "--create", "here"]);
    app.change("app", "nine", "nine by me");
    app.git("app", &["push", "--quiet", "origin", "here:main"]);
    app.git("app", &["worktree", "add", "--quiet", "../again", "main"]);
    let found = app.scan();
    assert!(found.your_call("branch:main").contains("default branch"));
    assert!(found.your_call("worktree:again").contains("default branch"));
    assert!(found.your_call("branch:here").contains("The main checkout has it"));
    assert_eq!((found.part("worktree:app").finding.clone(), found.part("history").finding.clone()), (None, None));
}

#[test]
fn unfinished_work_is_your_call_however_old_it_is() {
    let app = App::new();
    app.work("side");
    // Twenty years without a change.
    app.git("side", &["commit", "--quiet", "--amend", "--no-edit", "--date=2001-02-03T04:05:06Z"]);
    assert!(app.your_call("side").contains("can't find everything from its 2 commits in origin/main"));
    // Another branch has all of it, and that one isn't finished either.
    app.git("app", &["branch", "copy", "side"]);
    app.your_call("side");
    // Only a part of it was merged.
    app.git("app", &["cherry-pick", "side"]);
    app.publish();
    app.your_call("side");
}

/// Trap 8. Neither spaces nor the place in a file make a difference to a patch ID.
#[test]
fn work_that_only_looks_like_a_merged_change_is_not_finished() {
    let app = App::new();
    app.commit("app", "script.py", "if ok:\n    pass\nprint()\n");
    let block =
        |name: &str, extra: &str| format!("{name}:\n  image: one\n  ports: two\n{extra}  volumes: three\n  end: x\n");
    app.commit("app", "deploy.yml", &(block("staging", "") + &block("production", "")));
    app.publish();
    for name in ["indented", "production"] {
        app.worktree(name);
    }
    app.commit("indented", "script.py", "if ok:\n    pass\n    delete()\nprint()\n");
    app.commit("production", "deploy.yml", &(block("staging", "") + &block("production", "  replicas: 3\n")));
    app.commit("app", "script.py", "if ok:\n    pass\ndelete()\nprint()\n");
    app.commit("app", "deploy.yml", &(block("staging", "  replicas: 3\n") + &block("production", "")));
    app.publish();
    app.your_call("indented");
    app.your_call("production");
}

/// Someone made the same change, but not to who may run the file.
#[test]
fn a_permission_is_part_of_the_work() {
    let app = App::new();
    app.worktree("side");
    fs::set_permissions(app.0.path("side/list"), fs::Permissions::from_mode(0o755)).unwrap();
    app.change("side", "two", "two changed");
    app.change("app", "two", "two changed");
    app.publish();
    app.your_call("side");
    fs::set_permissions(app.0.path("app/list"), fs::Permissions::from_mode(0o755)).unwrap();
    app.change("app", "nine", "nine changed");
    app.publish();
    app.suggested("side");
}

/// Trap 9, with settings, attributes and merge programs of the repository. None may change the answer.
#[test]
fn settings_of_a_repository_do_not_finish_work() {
    let app = App::new();
    app.0.repository("app/library", OWNER);
    app.0.submodule("app", "library");
    app.git("app", &["add", "--all"]);
    app.git("app", &["commit", "--quiet", "--message=library"]);
    app.publish();
    app.worktree("side");
    app.change("side", "two", "two by me");
    app.squash("side");
    // Only now the branch moves the submodule.
    let entry = format!("160000,{},library", "1".repeat(40));
    app.git("side", &["update-index", "--cacheinfo", &entry]);
    app.git("side", &["commit", "--quiet", "--message=move the library"]);
    for (key, value) in
        [("diff.submodule", "log"), ("diff.ignoreSubmodules", "all"), ("diff.suppressBlankEmpty", "true")]
    {
        app.git("app", &["config", key, value]);
    }
    app.your_call("side");

    // This program keeps the default branch's file, whatever the work changed.
    app.work("other");
    app.git("app", &["config", "merge.ours.driver", "true"]);
    app.change("app", "two", "two in main");
    app.publish();
    app.0.write("app/.git/info/attributes", "* merge=ours\n");
    app.0.write("home/.config/git/attributes", "* merge=ours\n");
    app.your_call("other");
}

/// Trap 10.
#[test]
fn work_with_several_starts_is_your_call() {
    let app = App::new();
    app.worktree("side");
    app.commit("side", "first", "1\n");
    app.git("app", &["branch", "first", "side"]);
    app.commit("app", "setting", "new\n");
    app.git("side", &["merge", "--quiet", "--no-edit", "main"]);
    app.git("app", &["merge", "--quiet", "--no-ff", "--no-edit", "first"]);
    app.publish();
    // Compared with `first`, which has no `setting` either, this changes nothing.
    app.git("side", &["rm", "--quiet", "setting"]);
    app.git("side", &["commit", "--quiet", "--message=remove the setting"]);
    assert_eq!(app.git("side", &["merge-base", "--all", "main", "side"]).lines().count(), 2);
    assert!(app.your_call("side").contains("merged into each other"));
}

/// Trap 8. The file has two blocks that look alike, and the default branch never got the work.
#[test]
fn work_that_was_never_merged_is_not_finished_because_of_another_block() {
    let body = "  row = get(id)\n  return row\n\n";
    let (load, load_unsafe) = (format!("load(id)\n{body}"), format!("load_unsafe(id)\n{body}"));
    let app = App::new();
    app.commit("app", "api", &format!("{load}{load_unsafe}save\n"));
    app.publish();
    app.worktree("side");
    app.commit("side", "api", &format!("{load}save\n"));
    app.commit("app", "api", &format!("load(id, cached)\n{body}{load_unsafe}save\n"));
    app.publish();
    assert!(app.your_call("side").contains("can't find everything from its commit in origin/main"));

    // The line is there, but not where the work put it.
    let service = |name: &str, more: &str| format!("- {name}\n  image\n{more}  volumes\n  env\n");
    let app = App::new();
    app.commit("app", "deploy", &service("staging", ""));
    app.publish();
    app.worktree("side");
    app.commit("side", "deploy", &service("staging", "  replicas: 3\n"));
    let both = service("production", "  replicas: 3\n") + &service("staging", "");
    app.commit("app", "deploy", &both);
    app.publish();
    assert!(app.your_call("side").contains("can't find everything from its commit in origin/main"));
}

/// That a file is gone doesn't show whether the default branch removed it too or moved it (60). So it doesn't
/// matter what became of it there.
#[test]
fn work_that_removed_a_file_is_your_call() {
    let unknown = "The app can't tell whether origin/main still has that somewhere else";
    for (names, expected) in [
        (&["tracked"][..], "The work removed, renamed or replaced tracked."),
        (&["old/1", "old/2", "tracked"], "The work removed, renamed or replaced old/1 and 2 more."),
    ] {
        let app = App::new();
        app.0.write("app/old/1", "1\n");
        app.commit("app", "old/2", "2\n");
        app.publish();
        app.worktree("side");
        app.git("side", &[&["rm", "--quiet"], names].concat());
        app.commit("side", "new", "new\n");
        app.squash("side");
        let reasons = app.your_call("side");
        assert!(
            reasons.contains(&format!("{expected} {unknown}. Everything else that the work changed is in origin/main")),
            "{reasons}"
        );
    }

    // The work moved it itself.
    let app = App::new();
    app.worktree("side");
    app.git("side", &["mv", "tracked", "moved"]);
    app.git("side", &["commit", "--quiet", "--message=move it"]);
    app.squash("side");
    assert!(app.your_call("side").contains("The work removed, renamed or replaced tracked."));

    // A file became a link or a link became a file, and the default branch has the same. That doesn't say what
    // became of the one before.
    for was_link in [false, true] {
        let app = App::new();
        symlink("list", app.0.path("app/link")).unwrap();
        app.commit("app", "other", "1\n");
        app.publish();
        app.worktree("side");
        let name = if was_link { "link" } else { "tracked" };
        fs::remove_file(app.0.path("side").join(name)).unwrap();
        if was_link {
            app.0.write("side/link", "");
        } else {
            symlink("list", app.0.path("side/tracked")).unwrap();
        }
        app.git("side", &["commit", "--quiet", "--all", "--message=another kind"]);
        app.squash("side");
        assert!(app.your_call("side").contains(&format!("The work removed, renamed or replaced {name}.")));
    }

    // It wasn't there yet when the work began, and came with the default branch.
    let app = App::new();
    app.work("side");
    app.commit("app", "legacy", "1\n");
    app.git("side", &["merge", "--quiet", "--no-edit", "main"]);
    app.git("side", &["rm", "--quiet", "legacy"]);
    app.git("side", &["commit", "--quiet", "--message=remove it"]);
    app.squash("side");
    assert!(app.your_call("side").contains("The work removed, renamed or replaced legacy."));

    // A commit that is in the history itself can't be lost, whatever comes after it.
    for how in ["fast-forward", "merge"] {
        let app = App::new();
        app.worktree("side");
        app.git("side", &["rm", "--quiet", "tracked"]);
        app.git("side", &["commit", "--quiet", "--message=remove it"]);
        if how == "merge" {
            app.commit("app", "other", "1\n");
        }
        merge(&app, "side", how);
        app.suggested("side");
        app.commit("side", "new", "1\n");
        app.squash("side");
        app.suggested("side");
    }
}

/// The default branch can move a file in more ways than Git's history shows. Later edits hide what it was.
#[test]
fn a_file_that_the_default_branch_only_moved_is_not_removed() {
    for (how, name) in [("move", "legacy"), ("move", "leg\nacy"), ("merge", "legacy"), ("copy", "legacy")] {
        let app = App::new();
        let text = |edited: usize| {
            (0..30)
                .map(|at| if at < edited { format!("rewritten {at}\n") } else { format!("{at}\n") })
                .collect::<String>()
        };
        app.commit("app", name, &text(0));
        app.publish();
        app.worktree("side");
        app.git("side", &["rm", "--quiet", name]);
        app.commit("side", "new", "1\n");
        app.commit("app", "new", "1\n");
        match how {
            "merge" => {
                app.git("app", &["switch", "--quiet", "--create", "other"]);
                app.commit("app", "other", "1\n");
                app.git("app", &["switch", "--quiet", "main"]);
                app.git("app", &["merge", "--quiet", "--no-ff", "--no-commit", "other"]);
            }
            "copy" => app.commit("app", "old", &text(0)),
            _ => {}
        }
        app.git("app", &["rm", "--quiet", name]);
        app.commit("app", "old", &text(0));
        for edited in [10, 20, 30] {
            app.commit("app", "old", &text(edited));
        }
        app.publish();
        let reasons = app.your_call("side");
        assert!(reasons.contains("The work removed, renamed or replaced leg"), "{how}: {reasons}");
    }
}

/// After that, the branch has nothing that the default branch doesn't have, and nothing was taken back.
#[test]
fn work_that_then_got_the_default_branch_is_finished() {
    let app = App::new();
    app.work("side");
    app.squash("side");
    app.git("side", &["merge", "--quiet", "--no-edit", "main"]);
    assert!(app.suggested("side").contains("origin/main has everything that its 3 commits changed"));
    // Its files are compared with the default branch as it is now all the same.
    app.change("app", "two by side", "two");
    app.publish();
    assert!(app.your_call("side").contains("the same parts may have changed again or moved"));
}

/// `git pull --rebase` puts it on top of what is new.
#[test]
fn work_that_was_pulled_with_a_rebase_is_finished() {
    for how in ["fast-forward", "squash"] {
        let app = App::new();
        app.worktree("side");
        app.change("side", "two", "two by side");
        app.commit("app", "other", "1\n");
        app.publish();
        app.git("side", &["pull", "--quiet", "--rebase", "origin", "main"]);
        merge(&app, "side", how);
        assert!(app.suggested("side").contains("origin/main has everything that its commit changed"), "{how}");
    }
}

/// It writes another message into the log when it merges.
#[test]
fn a_merge_that_came_with_a_pull_is_the_work_of_the_branch() {
    let app = App::new();
    app.worktree("side");
    app.change("side", "two", "two by side");
    app.commit("app", "other", "1\n");
    app.publish();
    app.git("side", &["pull", "--quiet", "--no-rebase", "--no-edit", "origin", "main"]);
    merge(&app, "side", "fast-forward");
    app.suggested("side");
}

/// Only what the work changed itself counts, and not what came with the default branch.
#[test]
fn what_a_merge_of_the_default_branch_brought_is_not_the_work() {
    let app = App::new();
    app.work("side");
    app.commit("app", "other", "1\n");
    app.git("side", &["merge", "--quiet", "--no-edit", "main"]);
    app.squash("side");
    app.commit("app", "other", "2\n");
    app.publish();
    app.suggested("side");

    // Here the merge left out what was new, and nobody took that over.
    let app = App::new();
    app.worktree("side");
    app.commit("side", "new", "1\n");
    app.change("app", "five", "five by someone else");
    app.git("side", &["merge", "--quiet", "--no-edit", "--strategy=ours", "main"]);
    app.commit("app", "new", "1\n");
    app.publish();
    assert!(app.your_call("side").contains("can't find everything"));
}

/// The same for text. The default branch can have moved it into another file.
#[test]
fn a_commit_that_only_removed_text_is_your_call() {
    let function = |name: &str| format!("{name}() {{\n  {name} works\n}}\n\n");
    let (one, two) = (function("one"), function("two"));
    let both = format!("{one}{two}");
    let start = || {
        let app = App::new();
        app.commit("app", "code", &both);
        app.publish();
        app.worktree("side");
        app
    };
    let expected =
        "The work removed text from code. The app can't tell whether origin/main still has that somewhere else";

    // What came before it on the branch is there, and shows nothing about it.
    for before in ["nothing", "fast-forward", "merge", "squash", "a commit of the default branch"] {
        let app = start();
        match before {
            "nothing" => {}
            "a commit of the default branch" => {
                app.commit("app", "fix", "fixed\n");
                app.commit("side", "own", "");
                app.git("side", &["cherry-pick", "main"]);
            }
            how => {
                app.commit("side", "feature", "new\n");
                if how != "fast-forward" {
                    app.commit("app", "other", "1\n");
                }
                merge(&app, "side", how);
                app.suggested("side");
            }
        }
        app.commit("side", "code", &one);
        app.commit("app", "own", "");
        app.commit("app", "code", &one);
        app.commit("app", "moved", &two);
        app.publish();
        let reasons = app.your_call("side");
        assert!(reasons.contains(expected), "{before}: {reasons}");
    }

    // A link leads to less than before.
    let app = App::new();
    symlink("docs/old/list", app.0.path("app/link")).unwrap();
    app.commit("app", "other", "1\n");
    app.publish();
    app.worktree("side");
    fs::remove_file(app.0.path("side/link")).unwrap();
    symlink("docs", app.0.path("side/link")).unwrap();
    app.git("side", &["commit", "--quiet", "--all", "--message=docs"]);
    app.squash("side");
    assert!(app.your_call("side").contains("The work removed text from link."));

    // A line of marks can be code too, as in a shell script where these start another shell. And a line that is
    // only shorter now, or somewhere else, has nothing new.
    for (old, new) in [
        ("(\nx=1\n)\n", "x=1\n"),
        ("*~\n*.log\n", "*.log\n"),
        ("[\n  \"alpha\",\n  \"beta\"\n]\n", "[\n  \"alpha\"\n]\n"),
        ("if ready {\n    start();\n}\n", "start();\n"),
        ("X, Y and Z\n", "X and Y\n"),
        ("get_user_name()\n", "get_name()\n"),
        ("one\ntwo\nthree\nfour\n", "four\none\n"),
        ("\u{5b57}\u{5178}\n", "\u{5b57}\n"),
        ("caf\u{e9}\n", "caf\n"),
        // Outside of ASCII nothing counts as added, neither a mark nor a letter.
        ("(\nx=1\n)\n", "x=1\n# \u{5b78}\u{93e}\n"),
        ("(\nx=1\n)\n", "x=1\n# \u{2192}\n"),
        ("(\nx=1\n)\n", "x=1\n\u{a0}\n"),
    ] {
        let app = App::new();
        app.commit("app", "code", old);
        app.publish();
        app.worktree("side");
        app.commit("side", "code", new);
        app.squash("side");
        let reasons = app.your_call("side");
        assert!(reasons.contains(expected), "{new}: {reasons}");
    }
    // A brace or an empty line that came with it fits anywhere.
    let app = start();
    app.commit("side", "code", &format!("{one}//\n"));
    app.squash("side");
    assert!(app.your_call("side").contains(expected));
    // The file isn't text, and now it is empty.
    let app = App::new();
    app.commit("app", "code", "a\0b\n");
    app.publish();
    app.worktree("side");
    app.commit("side", "code", "");
    app.squash("side");
    assert!(app.your_call("side").contains(expected));
    // It removed a file too.
    app.git("side", &["rm", "--quiet", "tracked"]);
    app.git("side", &["commit", "--quiet", "--message=remove it"]);
    app.squash("side");
    assert!(
        app.your_call("side").contains("The work removed, renamed or replaced tracked and removed text from code.")
    );

    // If the commit is in the history itself, it can't be lost. If it added text too, that shows it.
    for how in ["fast-forward", "merge", "squash"] {
        let app = start();
        if how == "squash" {
            app.0.write("side/notes", "removed two\n");
        }
        app.commit("side", "code", &one);
        if how != "fast-forward" {
            app.commit("app", "other", "1\n");
        }
        merge(&app, "side", how);
        app.suggested("side");
    }
}

/// What a merge dropped can be somewhere else in the default branch too. If both sides changed a file, the app
/// can't tell what the merge itself did with it.
#[test]
fn a_merge_that_may_have_done_more_is_your_call() {
    for (how, place) in [
        ("nothing", None),
        ("the same on both sides", None),
        ("both changed a file", Some(" in list")),
        ("the other side removed text there", Some(" in list")),
        ("a line of the other side", Some(" in list")),
        ("everything of the other side", Some(" in list and 1 more")),
        ("a file of the other side", Some(" in theirs")),
        ("a file of its own", Some(" in more")),
        ("three sides", Some("")),
        ("several starts", Some("")),
        ("the other version of a file", Some(" in list")),
    ] {
        let app = App::new();
        app.worktree("side");
        app.commit("side", "own", "work\n");
        match how {
            "the same on both sides" => {
                app.commit("side", "both", "1\n");
                app.commit("app", "both", "1\n");
            }
            "both changed a file" => app.change("side", "one", "ONE"),
            "the other side removed text there" => {
                app.change("side", "one", "ONE");
                app.change("app", "five\n", "");
            }
            _ => {}
        }
        app.commit("app", "theirs", "by someone else\n");
        if how != "the other side removed text there" {
            app.change("app", "nine", "nine and more");
        }
        let main = app.git("app", &["rev-parse", "main"]);
        app.git("app", &["branch", "third", "main~1"]);
        let start = |more: &[&str]| {
            app.git("side", &[&["merge", "--quiet", "--no-ff", "--no-commit"], more, &["main"]].concat());
        };
        match how {
            "a line of the other side" => {
                start(&[]);
                app.0.write("side/list", &LINES.replace("nine\n", ""));
            }
            "everything of the other side" => start(&["--strategy=ours"]),
            "a file of the other side" => {
                start(&[]);
                app.git("side", &["rm", "--quiet", "--force", "theirs"]);
            }
            "a file of its own" => {
                start(&[]);
                app.0.write("side/more", "1\n");
            }
            "three sides" => {
                app.git("app", &["switch", "--quiet", "third"]);
                app.commit("app", "third", "1\n");
                app.git("app", &["switch", "--quiet", "main"]);
                start(&["third"]);
            }
            "several starts" => {
                start(&[]);
                app.git("side", &["commit", "--quiet", "--message=main"]);
                app.git("app", &["merge", "--quiet", "--no-ff", "--no-edit", "side~1"]);
                app.commit("app", "later", "by someone else\n");
                start(&["--strategy=ours"]);
            }
            "the other version of a file" => {
                start(&[]);
                app.git("side", &["commit", "--quiet", "--message=main"]);
                app.git("app", &["switch", "--quiet", "third"]);
                app.change("app", "nine", "the ninth");
                app.git("app", &["switch", "--quiet", "main"]);
                app.git("side", &["merge", "--quiet", "--strategy-option=theirs", "--no-commit", "third"]);
            }
            _ => start(&[]),
        }
        app.git("side", &["add", "--all"]);
        app.git("side", &["commit", "--quiet", "--message=merge"]);
        let merge = app.git("side", &["rev-parse", "HEAD"]);
        // Now the default branch gets the same files, and has what is missing somewhere else.
        app.git("app", &["rm", "--quiet", "-r", "."]);
        app.git("app", &["checkout", &merge, "--", "."]);
        app.commit("app", "moved", "by someone else\nnine and more\n");
        app.publish();
        let Some(place) = place else {
            app.suggested("side");
            continue;
        };
        let expected = format!("Its merge {} may have changed or dropped something{place}, and", &merge[..8]);
        let reasons = app.your_call("side");
        assert!(reasons.contains(&expected), "{how}: {reasons}");
        // What someone else removed isn't the work's.
        assert!(!reasons.contains("The work removed"), "{how}: {reasons}");
        // Now only the log names it.
        app.git("side", &["reset", "--quiet", "--hard", &main]);
        app.commit("side", "again", "more work\n");
        app.commit("app", "again", "more work\n");
        app.publish();
        let reasons = app.your_call("side");
        assert!(reasons.contains("Something older or dropped"), "{how}: {reasons}");
    }
}

/// Old source files are often in another encoding than UTF-8. What is left there after a removal can look like
/// other letters.
#[test]
fn removed_text_is_seen_in_every_encoding() {
    for (old, new) in [
        // Latin-1 and its variant for Windows, where two letters or marks beside each other can look like one letter.
        (&b"arriv\xe9\x85 enfin\n"[..], &b"arriv\xe9 enfin\n"[..]),
        (b"\xab\xa0cr\xe9\xe9 par Ada\xa0\xbb est l\xe0.\nAncienne \xe9\n", b"\xab\xa0cr\xe9\xe9\xa0\xbb est l\xe0.\n"),
        (b"\x93caf\xe9\x94 hier\n", b"\x93caf\xe9 hier\n"),
        // GBK, with two bytes for each letter.
        (
            b"\xb3\xf5\xca\xbc\xbb\xaf\xc5\xe4\xd6\xc3\xa3\xac\xc8\xbb\xba\xf3\xc6\xf4\xb6\xaf\xa1\xa3\n",
            b"\xb3\xf5\xca\xbc\xbb\xaf\xc5\xe4\xd6\xc3\xa1\xa3\n",
        ),
    ] {
        let app = App::new();
        let commit = |folder: &str, text: &[u8]| {
            fs::write(app.0.path(folder).join("code"), text).unwrap();
            app.git(folder, &["add", "--all"]);
            app.git(folder, &["commit", "--quiet", "--message=change"]);
        };
        commit("app", old);
        app.publish();
        app.worktree("side");
        commit("side", new);
        app.squash("side");
        let reasons = app.your_call("side");
        assert!(reasons.contains("The work removed text from code."), "{old:x?}: {reasons}");
    }
}

/// Then it can't be lost, whatever it did.
#[test]
fn a_merge_that_is_in_the_history_is_no_problem() {
    let app = App::new();
    app.worktree("side");
    app.change("side", "one", "ONE");
    app.change("app", "nine", "NINE");
    app.git("side", &["merge", "--quiet", "--no-edit", "main"]);
    merge(&app, "side", "fast-forward");
    app.suggested("side");
    app.commit("side", "more", "1\n");
    app.squash("side");
    app.suggested("side");
}

/// These are there for everyone to see, unlike something that is gone.
#[test]
fn work_that_only_changed_something_can_be_finished() {
    let changes: [&dyn Fn(&App); 9] = [
        // An empty line went away, a line starts further right, a mark came, and a word became another one.
        &|app| app.commit("side", "spaced", "a\n1000 {\n}\n"),
        &|app| app.commit("side", "spaced", "a\n  \n    1000 {\n}\n"),
        &|app| app.commit("side", "spaced", "a\n  \n1000 {\n},\n"),
        &|app| app.commit("side", "spaced", "a\n  \n100 {\n}\n"),
        &|app| app.commit("side", "list", &format!("{LINES}\n")),
        &|app| app.commit("side", "empty", ""),
        &|app| app.commit("side", "picture", "a\0b"),
        &|app| {
            symlink("list", app.0.path("side/link")).unwrap();
            app.git("side", &["add", "--all"]);
            app.git("side", &["commit", "--quiet", "--message=link"]);
        },
        &|app| {
            fs::set_permissions(app.0.path("side/list"), fs::Permissions::from_mode(0o755)).unwrap();
            app.git("side", &["commit", "--quiet", "--all", "--message=run it"]);
        },
    ];
    for change in changes {
        let app = App::new();
        app.commit("app", "spaced", "a\n  \n1000 {\n}\n");
        app.publish();
        app.worktree("side");
        change(&app);
        app.commit("app", "other", "1\n");
        app.squash("side");
        app.suggested("side");
    }
}

/// The default branch has another file in that place.
#[test]
fn an_empty_file_is_work_too() {
    let app = App::new();
    app.worktree("side");
    app.commit("side", "marker", "");
    app.commit("app", "marker", "something else\n");
    app.publish();
    app.your_call("side");
}

/// Work can be to take something out. This one did, and it is in the default branch.
#[test]
fn a_revert_that_was_merged_is_finished() {
    let app = App::new();
    app.change("app", "five", "changed");
    app.publish();
    app.worktree("side");
    app.git("side", &["revert", "--no-edit", "HEAD"]);
    app.your_call("side");
    app.commit("app", "other", "1\n");
    app.squash("side");
    app.suggested("side");
}

/// Trap 12. A trial that was never published looks merged from here.
#[test]
fn work_counts_for_the_default_branch_of_the_remote_whatever_that_is_called() {
    let app = App::new();
    app.git("app", &["remote", "rename", "origin", "upstream"]);
    app.work("side");
    app.git("app", &["merge", "--quiet", "--no-ff", "--no-edit", "side"]);
    assert!(app.your_call("side").contains("upstream/main"));
    app.git("app", &["push", "--quiet", "upstream", "main"]);
    app.suggested("side");

    // A second remote where it isn't.
    app.git("", &["init", "--quiet", "--bare", "--initial-branch=main", "fork.git"]);
    app.git("app", &["remote", "add", "fork", "../fork.git"]);
    app.suggested("side");
    app.git("app", &["push", "--quiet", "fork", "main~1:refs/heads/main"]);
    assert!(app.your_call("side").contains("fork/main"));
}

/// Git refuses to delete the branch then, and without it the rebase can't finish. No checkout has it meanwhile.
#[test]
fn a_branch_that_a_rebase_or_a_bisect_has_is_your_call() {
    for how in ["rebase", "bisect"] {
        for folder in ["side", "app"] {
            let app = App::new();
            // One is on top of the other, and a rebase can take both.
            app.worktree("lower");
            app.commit("lower", "lower-file", "1\n");
            app.git("lower", &["switch", "--quiet", "--detach"]);
            app.git("app", &["worktree", "add", "--quiet", "-b", "side", "../side", "lower"]);
            app.commit("side", "side-file", "1\n");
            app.squash("side");
            app.git("side", &["switch", "--quiet", "--detach"]);
            let found = app.scan();
            found.suggested("branch:side");
            found.suggested("branch:lower");
            app.git(folder, &["switch", "--quiet", "side"]);
            if how == "rebase" {
                let edit = "sequence.editor=sed -i 1s/^pick/edit/";
                app.git(folder, &["-c", edit, "rebase", "--quiet", "--interactive", "--update-refs", "HEAD~2"]);
            } else {
                app.git(folder, &["bisect", "start", "HEAD", "HEAD~2"]);
            }
            let found = app.scan();
            assert!(app.git("app", &["for-each-ref", "--format=%(worktreepath)", "refs/heads/side"]).is_empty());
            let expected = "A rebase or a bisect that isn't finished has it";
            assert!(found.your_call("branch:side").contains(expected), "{how}, {folder}");
            if how == "rebase" {
                assert!(found.your_call("branch:lower").contains(expected), "{how}, {folder}");
            }
            app.git(folder, &[how, if how == "rebase" { "--abort" } else { "reset" }]);
            app.git(folder, &["switch", "--quiet", "--detach"]);
            app.scan().suggested("branch:side");
        }
    }
}

/// The older kind of rebase keeps the name in another place. And a place that can't be read is no answer.
#[test]
fn where_git_keeps_the_branch_of_a_rebase_is_read_or_said() {
    let app = App::new();
    app.work("side");
    app.squash("side");
    app.git("side", &["switch", "--quiet", "--detach"]);
    let file = "app/.git/worktrees/side/rebase-apply/head-name";
    app.0.write(file, "refs/heads/side\n");
    let reasons = app.scan().your_call("branch:side");
    assert!(reasons.contains("A rebase or a bisect that isn't finished has it"), "{reasons}");
    fs::set_permissions(app.0.path(file), fs::Permissions::from_mode(0o000)).unwrap();
    let reasons = app.scan().your_call("branch:side");
    assert!(reasons.contains("can't tell whether a rebase or a bisect that isn't finished has it"), "{reasons}");
    fs::remove_dir_all(app.0.path("app/.git/worktrees/side/rebase-apply")).unwrap();
    app.scan().suggested("branch:side");
}

/// They are too rare for code of their own.
#[test]
fn work_with_other_checksums_is_your_call() {
    let fixture = Fixture::new();
    fixture.write("app/list", LINES);
    fixture.git("app", &["init", "--quiet", "--initial-branch=main", "--object-format=sha256"]);
    fixture.repository("app", OWNER);
    fixture.git("app", &["switch", "--quiet", "--create", "side"]);
    fixture.write("app/tracked", "second\n");
    fixture.git("app", &["commit", "--quiet", "--all", "--message=second"]);
    fixture.git("app", &["branch", "--force", "main"]);
    fixture.git("app", &["worktree", "add", "--quiet", "-b", "other", "../other"]);
    fixture.write("other/tracked", "third\n");
    fixture.git("other", &["commit", "--quiet", "--all", "--message=third"]);
    fixture.git("other", &["reset", "--quiet", "--hard", "HEAD~1"]);
    fixture.write("other/draft", "1\n");
    fixture.git("app", &["worktree", "add", "--quiet", "--detach", "../alone"]);
    fixture.write("alone/tracked", "fourth\n");
    fixture.git("alone", &["commit", "--quiet", "--all", "--message=fourth"]);
    // Both questions about its commits have no answer, and one sentence is enough.
    let lost = fixture.git("alone", &["rev-parse", "HEAD"]);
    fixture.git("alone", &["commit", "--quiet", "--amend", "--message=again"]);
    fixture.write("app/.git/worktrees/alone/KEPT", &format!("{lost}\n"));
    fs::remove_file(fixture.path("app/.git/worktrees/alone/logs/HEAD")).unwrap();
    let found = fixture.scan();
    assert!(matches!(found.part("app", "branch:side").finding, Some(Finding::YourCall(_))));
    let Some(Finding::YourCall(reasons)) = &found.part("app", "worktree:other").finding else { panic!() };
    assert_eq!(
        reasons[..],
        [
            "Its commits have SHA-256 names, and the app can't compare those",
            "The app can't tell whether clearing this would lose commits",
            "Git doesn't have these files: draft"
        ]
    );
    let Some(Finding::YourCall(reasons)) = &found.part("app", "worktree:alone").finding else { panic!() };
    assert_eq!(reasons[1..], ["The app can't tell whether clearing this would lose commits"]);
}

#[test]
fn work_that_changes_no_file_is_your_call() {
    let app = App::new();
    app.worktree("side");
    app.git("side", &["commit", "--quiet", "--allow-empty", "--message=start the build"]);
    assert!(app.your_call("side").contains("Its commit changed no file"));
}

/// Like trap 10, after the merge.
#[test]
fn work_that_was_merged_twice_is_your_call() {
    let app = App::new();
    app.worktree("side");
    app.commit("side", "first", "1\n");
    app.git("app", &["branch", "first", "side"]);
    app.commit("app", "setting", "new\n");
    app.git("side", &["merge", "--quiet", "--no-edit", "main"]);
    app.git("app", &["merge", "--quiet", "--no-ff", "--no-edit", "first"]);
    app.commit("side", "second", "2\n");
    app.git("app", &["merge", "--quiet", "--no-ff", "--no-edit", "side"]);
    app.publish();
    assert!(app.your_call("side").contains("merged more than once"));
}

/// The history that isn't here could say something else.
#[test]
fn work_in_a_shallow_clone_is_your_call() {
    let app = App::new();
    app.work("side");
    app.git("side", &["push", "--quiet", "origin", "side"]);
    app.squash("side");
    let source = format!("file://{}", app.0.path("origin.git").display());
    app.git("", &["clone", "--quiet", "--depth=1", "--no-single-branch", &source, "shallow"]);
    app.git("shallow", &["switch", "--quiet", "side"]);
    app.git("shallow", &["switch", "--quiet", "main"]);
    let found = app.scan().0;
    let Some(Finding::YourCall(reasons)) = &found.part("shallow", "branch:side").finding else { panic!() };
    assert!(reasons[0].contains("Only the latest part of the history"), "{reasons:?}");
}

/// Files that a partial clone left out don't have to be read as long as nobody else changed them.
#[test]
fn work_in_a_partial_clone_is_judged_by_what_is_there() {
    let app = App::new();
    app.git("origin.git", &["config", "uploadpack.allowFilter", "true"]);
    let source = format!("file://{}", app.0.path("origin.git").display());
    app.git("", &["clone", "--quiet", "--filter=blob:none", &source, "partial"]);
    for (key, value) in [("user.name", "Someone"), ("user.email", STRANGER)] {
        app.git("partial", &["config", key, value]);
    }
    for name in ["same", "changed"] {
        app.git("partial", &["switch", "--quiet", "--create", name, "origin/main"]);
        app.commit("partial", "list", &LINES.replace("two", name));
        app.git("partial", &["push", "--quiet", "origin", name]);
    }
    app.git("partial", &["switch", "--quiet", "main"]);
    app.git("app", &["fetch", "--quiet"]);
    app.squash("origin/same");
    app.git("partial", &["fetch", "--quiet"]);
    let found = app.scan().0;
    assert!(matches!(found.part("partial", "branch:same").finding, Some(Finding::Suggested(_))));
    app.change("app", "nine", "nine by someone else");
    app.publish();
    app.git("partial", &["fetch", "--quiet"]);
    let before = app.0.state();
    let found = app.scan().0;
    let Some(Finding::YourCall(reasons)) = &found.part("partial", "branch:same").finding else { panic!() };
    assert!(reasons[0].starts_with("Git couldn't say whether it is finished"), "{reasons:?}");
    assert_eq!(app.0.state(), before);
    assert!(fs::exists(app.0.path("partial/.git")).unwrap());
}
