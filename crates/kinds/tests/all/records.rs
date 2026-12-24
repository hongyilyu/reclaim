//! What Git writes down about a branch or a worktree: who began it, and what nothing else names anymore.

use std::{
    fs,
    os::unix::{fs::PermissionsExt, net::UnixListener},
};

use reclaim_core::Finding;
use rustix::fs::{CWD, FileType, Mode};

use crate::{
    finished::merge,
    fixture::{Fixture, OWNER},
    work::{App, LINES},
};

/// Trap 24.
#[test]
fn work_that_has_not_begun_is_not_finished() {
    let app = App::new();
    app.worktree("new");
    app.git("app", &["worktree", "add", "--quiet", "--detach", "../detached"]);
    // Git only goes to the commit that is there already.
    app.worktree("picked");
    app.commit("app", "other", "1\n");
    app.git("picked", &["cherry-pick", "--ff", "main"]);
    app.work("side");
    app.git("app", &["merge", "--quiet", "--no-ff", "--no-edit", "side"]);
    app.publish();
    // From something that is finished, and that has commits.
    for name in ["next", "renamed"] {
        app.git("app", &["worktree", "add", "--quiet", "-b", name, &format!("../{name}"), "side"]);
    }
    app.git("app", &["branch", "--move", "renamed", "new-name"]);
    // Someone wrote something and dropped it again.
    app.worktree("dropped");
    app.change("dropped", "two", "two by nobody");
    app.git("dropped", &["reset", "--quiet", "--hard", "main"]);
    // These follow the default branch.
    app.git("new", &["merge", "--quiet", "--ff-only", "main"]);
    app.git("app", &["worktree", "add", "--quiet", "-b", "follows", "../follows", "main~1"]);
    app.git("follows", &["rebase", "--quiet", "main"]);
    // This one had work, which was merged, and was then used again.
    app.git("app", &["worktree", "add", "--quiet", "-b", "again", "../again", "main~1"]);
    app.commit("again", "again-file", "1\n");
    app.git("app", &["merge", "--quiet", "--no-ff", "--no-edit", "again"]);
    app.publish();
    app.git("again", &["reset", "--quiet", "--hard", "main"]);

    let found = app.scan();
    for key in [
        "branch:new",
        "worktree:new",
        "worktree:detached",
        "branch:next",
        "branch:follows",
        "branch:picked",
        "worktree:picked",
        "branch:again",
        "worktree:again",
        "worktree:next",
        "branch:new-name",
        "worktree:renamed",
    ] {
        assert!(
            found.your_call(key).to_lowercase().contains("git's log doesn't show that"),
            "{key}: {}",
            found.your_call(key)
        );
    }
    for key in ["branch:dropped", "worktree:dropped"] {
        let reasons = found.your_call(key);
        assert!(reasons.contains("It is where origin/main is or was"), "{key}: {reasons}");
        assert!(reasons.contains("Something older or dropped isn't on any branch"), "{key}: {reasons}");
    }
    found.suggested("branch:side");
}

/// The log only knows what happened here. So it says nothing about work that has commits from elsewhere.
#[test]
fn a_branch_with_commits_is_not_called_empty() {
    let app = App::new();
    // Someone made them on another computer, and here the branch was only checked out.
    app.work("source");
    app.git("app", &["push", "--quiet", "origin", "source"]);
    app.git("app", &["worktree", "add", "--quiet", "-b", "elsewhere", "../elsewhere", "origin/source"]);
    app.squash("source");
    let expected = "origin/main has everything that its 2 commits changed, but Git's log doesn't show that any of its commits was made on it";
    assert!(app.your_call("elsewhere").contains(expected));
    // The same for a branch without a log.
    fs::remove_file(app.0.path("app/.git/logs/refs/heads/elsewhere")).unwrap();
    assert!(app.scan().your_call("branch:elsewhere").contains(expected));

    // It was merged with its own commit, and follows the default branch since.
    app.worktree("reused");
    app.commit("reused", "own", "1\n");
    app.git("app", &["merge", "--quiet", "--ff-only", "reused"]);
    app.commit("app", "other", "1\n");
    app.publish();
    app.git("reused", &["merge", "--quiet", "--ff-only", "main"]);
    let expected = "It is where origin/main is or was, and Git's log doesn't show that its last commit was made on it";
    assert_eq!(app.scan().your_call("branch:reused"), expected);
}

/// Git drops what is old from a log, and keeps none for a branch that was made in a bare repository.
#[test]
fn work_without_a_whole_log_is_judged_by_its_commits() {
    let app = App::new();
    app.work("side");
    app.squash("side");
    app.git("app", &["reflog", "expire", "--expire=all", "--all"]);
    app.suggested("side");
    app.worktree("new");
    app.git("app", &["reflog", "expire", "--expire=all", "--all"]);
    app.your_call("new");

    let fixture = Fixture::new();
    fixture.repository("source", OWNER);
    fixture.git("", &["clone", "--quiet", "--bare", "source", "app"]);
    fixture.git("app", &["remote", "remove", "origin"]);
    fixture.git("app", &["worktree", "add", "--quiet", "-b", "new", "new"]);
    assert!(!fixture.path("app/logs/refs/heads/new").exists());
    let found = fixture.scan();
    assert!(matches!(found.part("app", "worktree:app/new").finding, Some(Finding::YourCall(_))));
}

/// Trap 7. After a rebase the old commits are in the log too, and nothing of them is lost.
#[test]
fn a_commit_that_only_a_log_has_is_not_finished() {
    let app = App::new();
    app.work("side");
    app.commit("side", "dropped", "only here\n");
    app.git("side", &["reset", "--quiet", "--hard", "HEAD~1"]);
    app.squash("side");
    assert!(app.your_call("side").contains("Something older or dropped isn't on any branch"));
    app.git("app", &["worktree", "remove", "side"]);
    assert!(app.scan().your_call("branch:side").contains("Something older or dropped isn't on any branch"));

    app.git("app", &["worktree", "add", "--quiet", "--detach", "../detached"]);
    app.commit("detached", "kept", "only here\n");
    app.squash(&app.git("detached", &["rev-parse", "HEAD"]));
    app.scan().suggested("worktree:detached");
    app.commit("detached", "lost", "only here\n");
    app.git("detached", &["checkout", "--quiet", "--detach", "HEAD~1"]);
    app.scan().your_call("worktree:detached");
}

/// A merge can have changes of its own, and only the log knows this one.
#[test]
fn a_dropped_merge_with_changes_is_not_finished() {
    let app = App::new();
    app.work("side");
    app.git("app", &["merge", "--quiet", "--no-ff", "--no-edit", "side"]);
    app.commit("app", "other", "1\n");
    app.publish();
    app.git("side", &["merge", "--quiet", "--no-ff", "--no-edit", "main"]);
    app.0.write("side/adapter", "hours of work\n");
    app.git("side", &["add", "adapter"]);
    app.git("side", &["commit", "--quiet", "--amend", "--no-edit"]);
    app.git("side", &["reset", "--quiet", "--hard", "HEAD^"]);
    assert!(app.your_call("side").contains("isn't on any branch"));
}

/// Nothing of these would be lost, but the app doesn't compare that many.
#[test]
fn many_replaced_commits_are_your_call() {
    let app = App::new();
    app.work("side");
    app.squash("side");
    let amend = |count: usize| {
        for number in 0..count {
            app.git("side", &["commit", "--quiet", "--amend", &format!("--message=attempt {number} of {count}")]);
        }
    };
    amend(10);
    app.suggested("side");
    amend(51);
    assert!(app.your_call("side").contains("Something older or dropped isn't on any branch"));
}

/// Then the commit has to be in both, and it still counts once.
#[test]
fn a_dropped_commit_that_only_one_default_branch_has_is_not_finished() {
    for has_it in ["main", "master", "none"] {
        let app = App::new();
        app.work("side");
        app.squash("side");
        app.git("app", &["push", "--quiet", "origin", "main:master"]);
        app.suggested("side");
        app.commit("side", "dropped", "1\n");
        app.git("side", &["reset", "--quiet", "--hard", "HEAD~1"]);
        if has_it != "none" {
            app.git("app", &["switch", "--quiet", "--detach"]);
            app.commit("app", "dropped", "1\n");
            app.git("app", &["push", "--quiet", "origin", &format!("HEAD:{has_it}")]);
        }
        assert!(app.your_call("side").contains("\nSomething older or dropped isn't on any branch"), "{has_it}");
    }
}

/// What can't be read could say anything.
#[test]
fn something_of_git_that_can_not_be_read_makes_it_your_call() {
    for file in ["logs/HEAD", "locked", "refs/worktree/kept", "ORIG_HEAD"] {
        let app = App::new();
        app.work("side");
        app.squash("side");
        let commit = app.git("side", &["rev-parse", "HEAD"]);
        app.git("side", &["update-ref", "refs/worktree/kept", &commit]);
        app.git("side", &["reset", "--quiet"]);
        if file == "locked" {
            app.git("app", &["worktree", "lock", "../side"]);
        } else {
            app.suggested("side");
        }
        let path = app.0.path("app/.git/worktrees/side").join(file);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        app.scan().your_call("worktree:side");
    }
    let app = App::new();
    app.work("side");
    app.squash("side");
    app.git("app", &["worktree", "remove", "side"]);
    fs::set_permissions(app.0.path("app/.git/logs/refs/heads/side"), fs::Permissions::from_mode(0o000)).unwrap();
    assert!(app.scan().your_call("branch:side").contains("couldn't be read"));
}

/// What names nothing could have named anything.
#[test]
fn a_record_that_names_no_commit_makes_it_your_call() {
    let (nothing, zeros) = ("1".repeat(40), "0".repeat(40));
    let person = "Ada <ada@example.com> 1 +0000";
    for (file, content) in [
        ("refs/worktree/kept", "garbage\n".to_owned()),
        ("refs/worktree/kept", format!("{nothing}\n")),
        ("refs/worktree/kept", "ref: refs/heads/side\n".to_owned()),
        ("ORIG_HEAD", format!("{nothing}\n")),
        ("refs/worktree/kept", format!("{zeros}\n")),
        ("ORIG_HEAD", format!("{zeros}\n")),
        ("AUTO_MERGE", format!("{zeros}\n")),
        ("logs/refs/worktree/kept", format!("{nothing} {nothing} {person}\tcommit: kept\n")),
        ("logs/refs/worktree/kept", format!("{nothing} {person}\tcommit: kept\n")),
        ("logs/refs/worktree/kept", format!("{zeros} {zeros} {person}\treset: moving\n")),
        ("logs/refs/worktree/kept", "something else\n".to_owned()),
    ] {
        let app = App::new();
        app.work("side");
        app.squash("side");
        app.suggested("side");
        app.0.write(&format!("app/.git/worktrees/side/{file}"), &content);
        let reasons = app.scan().your_call("worktree:side");
        assert!(reasons.contains("older commits"), "{file}: {reasons}");
    }
    let app = App::new();
    app.work("side");
    app.squash("side");
    let log = app.0.path("app/.git/logs/refs/heads/side");
    let content = fs::read_to_string(&log).unwrap();
    fs::write(&log, format!("something else\n{content}")).unwrap();
    assert!(app.your_call("side").contains("has a line that the app doesn't understand"));
}

/// A pipe has nothing to read, and waiting for something would never end.
#[test]
fn a_record_that_is_no_file_makes_it_your_call_unless_it_is_a_socket() {
    let app = App::new();
    app.work("side");
    app.squash("side");
    let folder = app.0.path("app/.git/worktrees/side");
    // Git keeps one like this for what watches for changes.
    let _socket = UnixListener::bind(folder.join("fsmonitor--daemon.ipc")).unwrap();
    app.suggested("side");
    fs::create_dir_all(folder.join("refs/worktree")).unwrap();
    for name in ["refs/worktree/pipe", "MADE_HEAD"] {
        let mode = Mode::RUSR | Mode::WUSR;
        rustix::fs::mknodat(CWD, folder.join(name), FileType::Fifo, mode, 0).unwrap();
        assert!(app.scan().your_call("worktree:side").contains("can't be read"), "{name}");
        fs::remove_file(folder.join(name)).unwrap();
    }
    app.suggested("side");
}

/// Git ignores such files in its folders. The Finder leaves one in each folder that it showed.
#[test]
fn a_stray_file_in_a_folder_of_git_changes_nothing() {
    let app = App::new();
    app.work("side");
    app.squash("side");
    app.0.write("app/.git/worktrees/note", "1\n");
    fs::create_dir_all(app.0.path("app/.git/worktrees/side/refs/worktree")).unwrap();
    for folder in ["", "worktrees/", "worktrees/side/", "worktrees/side/refs/", "worktrees/side/logs/"] {
        app.0.write(&format!("app/.git/{folder}.DS_Store"), "\0\0\0\u{1}Bud1\0");
    }
    app.suggested("side");
}

/// `git update-ref` can put a checkout on something else than a commit, and then only the log names it.
#[test]
fn a_log_can_name_something_else_than_a_commit() {
    for what in ["tag", "folder", "file"] {
        let app = App::new();
        app.work("side");
        app.squash("side");
        app.git("app", &["switch", "--quiet", "--detach"]);
        app.commit("app", "draft", "hours of work\n");
        let id = match what {
            "tag" => {
                app.git("app", &["tag", "--annotate", "--message=saved", "saved"]);
                let tag = app.git("app", &["rev-parse", "refs/tags/saved"]);
                app.git("app", &["tag", "--delete", "saved"]);
                tag
            }
            "folder" => app.git("app", &["rev-parse", "HEAD^{tree}"]),
            _ => app.git("app", &["rev-parse", "HEAD:draft"]),
        };
        app.git("app", &["switch", "--quiet", "main"]);
        app.suggested("side");
        let log = "app/.git/worktrees/side/logs/HEAD";
        let content = fs::read_to_string(app.0.path(log)).unwrap();
        app.0.write(log, &format!("{content}{id} {id} Ada <ada@example.com> 1 +0000\tupdate\n"));
        let expected = format!("Something older or dropped isn't on any branch, such as {},", &id[..8]);
        let reasons = app.scan().your_call("worktree:side");
        assert!(reasons.contains(&expected), "{what}: {reasons}");
    }
}

/// What shows nothing for the last commit shows nothing for one before it (60).
#[test]
fn a_dropped_commit_that_only_removed_something_is_not_finished() {
    for removes_file in [false, true] {
        let app = App::new();
        app.worktree("side");
        if removes_file {
            app.git("side", &["rm", "--quiet", "tracked"]);
            app.git("side", &["commit", "--quiet", "--message=remove it"]);
        } else {
            app.commit("side", "list", &LINES.replace("two\n", ""));
        }
        let dropped = app.git("side", &["rev-parse", "HEAD"]);
        app.git("side", &["reset", "--quiet", "--hard", "HEAD~1"]);
        app.commit("side", "new", "new\n");
        app.commit("app", "other", "so that the next commit isn't the same one\n");
        app.commit("app", "list", &LINES.replace("two\n", ""));
        app.git("app", &["rm", "--quiet", "tracked"]);
        app.git("app", &["commit", "--quiet", "--message=remove it"]);
        app.squash("side");
        let expected = format!("Something older or dropped isn't on any branch, such as {},", &dropped[..8]);
        let reasons = app.your_call("side");
        assert!(reasons.contains(&expected), "{reasons}");
    }
}

/// Decision 64. Git has many files that can name a commit, and a newer one can have more.
#[test]
fn every_file_that_names_a_commit_counts() {
    let app = App::new();
    app.work("side");
    app.squash("side");
    // Only the log of the main checkout names this one, and clearing the worktree doesn't touch that. But
    // nothing says that it stays there.
    app.git("app", &["switch", "--quiet", "--detach"]);
    app.commit("app", "dropped", "hours of work\n");
    let lost = app.git("app", &["rev-parse", "HEAD"]);
    app.git("app", &["switch", "--quiet", "main"]);
    let folder = app.git("side", &["rev-parse", &format!("{lost}^{{tree}}")]);
    let known = app.git("app", &["rev-parse", "main"]);
    let person = "Ada <ada@example.com> 1 +0000";
    for file in [
        "ORIG_HEAD",
        "FETCH_HEAD",
        "MERGE_AUTOSTASH",
        "REBASE_HEAD",
        "AUTO_MERGE",
        "BISECT_START",
        "BISECT_EXPECTED_REV",
        "SQUASH_MSG",
        "NEW_THING",
        "new-folder/deep/state",
        "refs/worktree/kept",
        // Only the file with this name right in the folder is something else.
        "refs/worktree/index",
        "refs/bisect/bad",
        "refs/rewritten/onto",
        "logs/refs/worktree/kept",
        // Git doesn't clean these up before the user finishes something, so they are a reason of their own too.
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "BISECT_LOG",
        "rebase-merge/orig-head",
        "rebase-apply/abort-safety",
        "sequencer/todo",
    ] {
        let path = format!("app/.git/worktrees/side/{file}");
        let line = |id: &str| match file {
            "FETCH_HEAD" => format!("{id}\tnot-for-merge\tbranch 'main' of ../source\n"),
            "sequencer/todo" | "SQUASH_MSG" => format!("pick {id} kept\n"),
            _ if file.starts_with("logs") => format!("{} {id} {person}\tcommit: kept\n", "0".repeat(40)),
            // Git reads capital letters too.
            "NEW_THING" => format!("{}\n", id.to_uppercase()),
            _ => format!("{id}\n"),
        };
        let lost = if file == "AUTO_MERGE" { &folder } else { &lost };
        // One that is known comes first, because all of them count.
        app.0.write(&path, &(if file.starts_with("refs") { String::new() } else { line(&known) } + &line(lost)));
        let reasons = app.scan().your_call("worktree:side");
        assert!(reasons.contains("Something older or dropped isn't on any branch"), "{file}: {reasons}");
        app.0.write(&path, &line(&known));
        if !matches!(file, "MERGE_HEAD" | "CHERRY_PICK_HEAD" | "REVERT_HEAD" | "BISECT_LOG")
            && !file.starts_with("rebase-")
            && !file.starts_with("sequencer")
        {
            app.suggested("side");
        }
        fs::set_permissions(app.0.path(&path), fs::Permissions::from_mode(0o000)).unwrap();
        let found = app.scan();
        fs::set_permissions(app.0.path(&path), fs::Permissions::from_mode(0o644)).unwrap();
        found.your_call("worktree:side");
        let first = file.split('/').next().unwrap();
        if first == "refs" || first == "logs" || first == file {
            fs::remove_file(app.0.path(&path)).unwrap();
        } else {
            fs::remove_dir_all(app.0.path("app/.git/worktrees/side").join(first)).unwrap();
        }
    }
    app.suggested("side");
}

/// Anyone can write such a number, and a message or the name of a folder isn't what keeps a commit.
#[test]
fn a_number_in_a_message_or_in_a_path_names_nothing() {
    let app = App::new();
    let number = "1".repeat(40);
    app.git("app", &["worktree", "add", "--quiet", "-b", "side", &format!("../{number}/side")]);
    let folder = format!("{number}/side");
    app.commit(&folder, "new", "1\n");
    app.git(&folder, &["commit", "--quiet", "--amend", &format!("--message=like {number} in the other project")]);
    app.squash("side");
    app.scan().suggested(&format!("worktree:{folder}"));
}

/// The same as Git does it.
#[test]
fn what_someone_fetched_or_git_put_aside_is_not_lost() {
    let app = App::new();
    app.work("side");
    app.squash("side");
    // Nothing else names what comes from here, and the place itself is gone later.
    app.git("", &["clone", "--quiet", "app", "source"]);
    app.commit("source", "new", "hours of work\n");
    app.git("side", &["fetch", "--quiet", "../source", "main"]);
    fs::remove_dir_all(app.0.path("source")).unwrap();
    assert!(app.scan().your_call("worktree:side").contains("Something older or dropped isn't on any branch"));
    // What comes from the remote has a branch here.
    app.git("side", &["fetch", "--quiet", "origin"]);
    app.suggested("side");

    let app = App::new();
    app.work("side");
    app.squash("side");
    app.commit("app", "other", "1\n");
    app.publish();
    app.0.write("side/tracked", "hours of work\n");
    app.git("side", &["-c", "merge.autostash=true", "merge", "--quiet", "--squash", "main"]);
    app.git("side", &["restore", "--staged", "--worktree", "--source=HEAD", "."]);
    assert_eq!(app.git("side", &["status", "--porcelain"]), "");
    assert!(app.scan().your_call("worktree:side").contains("Something older or dropped isn't on any branch"));
}

/// Git reads no branch at all then.
#[test]
fn a_branch_without_its_commit_is_a_warning() {
    let app = App::new();
    app.work("side");
    app.0.write("app/.git/refs/heads/broken", &format!("{}\n", "1".repeat(40)));
    let found = app.scan();
    assert!(found.your_call("worktree:side").contains("which branches there are"));
    let warnings: Vec<_> = found.0.scan.warnings.iter().filter(|warning| warning.path.is_some()).collect();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].message.starts_with("The branches of this project aren't listed"), "{warnings:?}");
}

/// The message is a commit's own, and not one of a rebase.
#[test]
fn a_commit_can_have_any_title() {
    let app = App::new();
    app.worktree("side");
    app.0.write("side/list", &LINES.replace("two", "two by side"));
    app.git("side", &["commit", "--quiet", "--all", "--message=Move the parser onto disk"]);
    merge(&app, "side", "fast-forward");
    app.suggested("side");

    // The default branch can take over a merge that was made on the branch.
    app.worktree("merged");
    app.commit("merged", "merged-file", "1\n");
    app.commit("app", "between", "1\n");
    app.git("merged", &["merge", "--quiet", "--no-edit", "main"]);
    merge(&app, "merged", "fast-forward");
    app.suggested("merged");

    // A rebase says it like this for each commit.
    app.git("app", &["worktree", "add", "--quiet", "--detach", "../detached", "main~1"]);
    app.commit("detached", "new", "1\n");
    app.git("detached", &["commit", "--quiet", "--amend", "--message=Move the lexer onto disk"]);
    app.git("detached", &["rebase", "--quiet", "main"]);
    let commit = app.git("detached", &["rev-parse", "HEAD"]);
    app.git("app", &["merge", "--quiet", "--ff-only", &commit]);
    app.publish();
    app.scan().suggested("worktree:detached");
}

#[test]
fn a_ref_that_only_a_worktree_has_is_not_finished() {
    let app = App::new();
    app.work("side");
    app.squash("side");
    app.suggested("side");
    let commit = app.git("side", &["commit-tree", "-p", "HEAD", "-m", "kept", "HEAD^{tree}"]);
    app.git("side", &["update-ref", "refs/worktree/kept", &commit]);
    // It has the same files as a commit that is finished, so nothing of it would be lost.
    app.suggested("side");
    let tree = app.git("side", &["rev-parse", "HEAD~2^{tree}"]);
    let commit = app.git("side", &["commit-tree", "-p", "HEAD", "-m", "kept", &tree]);
    for name in ["refs/worktree/kept", "ORIG_HEAD"] {
        app.git("side", &["update-ref", name, &commit]);
        app.scan().your_call("worktree:side");
        app.git("side", &["update-ref", "-d", name]);
        app.suggested("side");
    }

    // Now only the log of the ref still has it.
    let main = app.git("app", &["rev-parse", "main"]);
    app.git("side", &["update-ref", "--create-reflog", "refs/worktree/kept", &commit]);
    app.git("side", &["update-ref", "refs/worktree/kept", &main]);
    assert!(app.scan().your_call("worktree:side").contains("Something older or dropped isn't on any branch"));
    let log = app.0.path("app/.git/worktrees/side/logs/refs/worktree/kept");
    fs::set_permissions(&log, fs::Permissions::from_mode(0o000)).unwrap();
    assert!(app.scan().your_call("worktree:side").contains("couldn't be read"));
    fs::remove_file(log).unwrap();
    app.suggested("side");
    // A ref can lead to a file or a folder too, and nothing compares those. The app only knows the folder of
    // a commit.
    for (name, is_known) in [("HEAD:list", false), ("HEAD^{tree}", true)] {
        let id = app.git("side", &["rev-parse", name]);
        app.git("side", &["update-ref", "refs/worktree/kept", &id]);
        if is_known { drop(app.suggested("side")) } else { drop(app.scan().your_call("worktree:side")) }
    }
}
