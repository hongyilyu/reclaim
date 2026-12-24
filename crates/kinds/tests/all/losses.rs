//! What keeps a worktree from being suggested although its work is finished, and worktrees that aren't
//! where their repository says. The traps are those in docs/known-traps.md.

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    process::Command,
    time::{Duration, SystemTime},
};

use reclaim_core::Finding;

use crate::{
    fixture::{Fixture, OWNER, STRANGER},
    work::{App, set_time},
};

/// An app with a worktree called `side` that is suggested, until something happens in it.
fn finished() -> App {
    let app = App::new();
    app.0.write("app/.gitignore", "*.log\n.env\nbuild/\nout/\ndist/\n.wrangler/\ntarget/\nnode_modules/\ndata/\n");
    app.0.write("app/package.json", "{}");
    app.commit("app", "folder/kept", "text\n");
    app.publish();
    app.work("side");
    app.squash("side");
    app.suggested("side");
    app
}

/// Why the worktree isn't suggested anymore. Neither is its branch then, because it is still in use.
fn loss(app: &App) -> String {
    let reasons = app.your_call("side");
    assert!(reasons.starts_with("origin/main has everything"), "{reasons}");
    reasons
}

#[test]
fn what_a_tool_makes_again_is_no_loss() {
    let app = finished();
    app.0.write("side/node_modules/package/index.js", "");
    app.0.cargo_target("side/target", 1);
    app.0.write("side/.cache/CACHEDIR.TAG", "Signature: 8a477f597d28d172789f06886806bc55\n");
    app.0.write("side/.cache/deep/file", "");
    fs::create_dir(app.0.path("side/empty")).unwrap();
    symlink("../app/list", app.0.path("side/link")).unwrap();
    let proof = app.scan().suggested("worktree:side");
    assert!(proof.contains("Every file in it is in Git"), "{proof}");
}

/// Trap 5. The names say nothing about what is inside.
#[test]
fn a_file_that_git_does_not_have_is_a_loss() {
    for file in [
        "new",
        "notes.log",
        "build/signing.p12",
        "out/results.csv",
        "dist/index.js",
        ".wrangler/state/v3/db.sqlite",
        "target/notes",
        "data/one",
    ] {
        let app = finished();
        app.0.write(&format!("side/{file}"), "only here");
        let reasons = loss(&app);
        assert!(reasons.contains(&format!("Git doesn't have these files: {file}")), "{reasons}");
    }
}

/// Decision 20 and trap 25.
#[test]
fn an_env_file_is_a_loss_unless_the_main_checkout_has_the_same() {
    let app = finished();
    app.0.write("side/.env", "KEY=1\n");
    assert!(loss(&app).contains(".env"));
    app.0.write("app/.env", "KEY=2\n");
    loss(&app);
    app.0.write("app/.env", "KEY=1\n");
    app.suggested("side");

    // The main checkout's is a link to it, or is in a folder that is one.
    fs::remove_file(app.0.path("app/.env")).unwrap();
    symlink("../side/.env", app.0.path("app/.env")).unwrap();
    loss(&app);
    fs::remove_file(app.0.path("side/.env")).unwrap();
    app.0.write("side/data/.env", "KEY=1\n");
    symlink("../side/data", app.0.path("app/data")).unwrap();
    loss(&app);
    fs::remove_file(app.0.path("app/data")).unwrap();
    app.0.write("app/data/.env", "KEY=1\n");
    app.suggested("side");

    // Large files aren't compared.
    for folder in ["app", "side"] {
        app.0.fill(&format!("{folder}/data/large"), 2);
    }
    loss(&app);
    fs::remove_file(app.0.path("side/data/large")).unwrap();
    app.suggested("side");

    // Clearing something else would take that one along.
    app.0.write("app/data/CACHEDIR.TAG", "Signature: 8a477f597d28d172789f06886806bc55\n");
    loss(&app);
    fs::remove_file(app.0.path("app/data/CACHEDIR.TAG")).unwrap();
    app.0.repository("app/data", STRANGER);
    loss(&app);
}

#[test]
fn a_change_that_is_not_committed_is_a_loss() {
    for is_staged in [false, true] {
        let app = finished();
        app.0.write("side/list", "changed\n");
        if is_staged {
            app.git("side", &["add", "list"]);
            app.0.write("side/list", &fs::read_to_string(app.0.path("app/list")).unwrap());
        }
        let expected = "origin/main has everything that its 2 commits changed\nIt has changes that aren't committed";
        assert_eq!(app.scan().your_call("worktree:side"), expected);
    }
    let app = finished();
    fs::remove_file(app.0.path("side/list")).unwrap();
    loss(&app);
}

/// Trap 4.
#[test]
fn a_change_that_git_does_not_show_is_a_loss() {
    for mark in ["--assume-unchanged", "--skip-worktree"] {
        let app = finished();
        app.git("side", &["update-index", mark, "list"]);
        app.0.write("side/list", "changed\n");
        assert!(loss(&app).contains("told to ignore changes"), "{mark}");
        // That doesn't hide what it shows.
        app.0.write("side/tracked", "changed\n");
        app.git("side", &["add", "tracked"]);
        let reasons = loss(&app);
        assert!(
            reasons.contains("told to ignore changes") && reasons.contains("aren't committed"),
            "{mark}: {reasons}"
        );
    }

    // As long as before and with the same time, so Git doesn't look at the content.
    let app = finished();
    let list = app.0.path("side/list");
    let (text, time) = (fs::read_to_string(&list).unwrap(), fs::metadata(&list).unwrap().modified().unwrap());
    app.git("side", &["config", "core.trustctime", "false"]);
    fs::write(&list, text.replace("one", "ONE")).unwrap();
    fs::File::open(&list).unwrap().set_modified(time).unwrap();
    let old = SystemTime::now() + Duration::from_secs(60);
    fs::File::open(app.0.path("app/.git/worktrees/side/index")).unwrap().set_modified(old).unwrap();
    assert!(loss(&app).contains("Git shows no change here, but these files aren't as Git has them: list"));
}

/// Trap 26. Git compares what the filter leaves, and the scan never runs it.
#[test]
fn a_change_that_a_filter_hides_is_a_loss() {
    let app = finished();
    app.git("app", &["config", "filter.strip.clean", "grep -v ^output"]);
    app.0.write("app/.git/info/attributes", "*.ipynb filter=strip\n*.bat text eol=crlf\n");
    app.commit("side", "script.bat", "one\r\n");
    app.commit("side", "notebook.ipynb", "input\n");
    app.squash("side");
    app.suggested("side");
    app.0.write("side/notebook.ipynb", "input\noutput\n");
    // Git looks at the content again if the file is as new as the index.
    set_time(&app.0.path("side/notebook.ipynb"), 1_000_000_000);
    app.git("side", &["add", "notebook.ipynb"]);
    assert!(loss(&app).contains("Git shows no change here, but these files aren't as Git has them: notebook.ipynb"));
}

/// Someone made a file executable, and Git was told to look away from that.
#[test]
fn a_permission_that_git_does_not_look_at_is_a_loss() {
    let app = finished();
    app.git("app", &["config", "core.fileMode", "false"]);
    app.suggested("side");
    let files = ["folder/kept", "list", "side-file", "tracked"];
    for file in files {
        fs::set_permissions(app.0.path("side").join(file), fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert!(loss(&app).contains(
        "Git shows no change here, but these files aren't as Git has them: folder/kept, list, side-file and 1 more"
    ));
    for file in files {
        fs::set_permissions(app.0.path("side").join(file), fs::Permissions::from_mode(0o664)).unwrap();
    }
    app.suggested("side");
}

/// Trap 1. Also one that is no project, and one whose space belongs to the project around it (40).
#[test]
fn a_repository_inside_is_a_loss() {
    for (folder, author) in [
        ("folder", OWNER),
        ("folder", STRANGER),
        ("node_modules/package", STRANGER),
        ("target/deep/clone", STRANGER),
        (".hidden/plugin", STRANGER),
    ] {
        let app = finished();
        app.0.cargo_target("side/target", 1);
        app.0.write("side/node_modules/package/index.js", "");
        app.0.repository(&format!("side/{folder}"), author);
        let reasons = loss(&app);
        assert!(reasons.contains(&format!("Another repository or worktree is inside: {folder}")), "{reasons}");
    }

    // Another worktree, a bare repository, and a worktree whose repository is gone.
    let app = finished();
    app.git("app", &["worktree", "add", "--quiet", "-b", "inner", "../side/build/inner"]);
    assert!(loss(&app).contains("inside: build/inner"));
    let app = finished();
    app.git("", &["clone", "--quiet", "--bare", "app", "side/data/bare"]);
    assert!(loss(&app).contains("inside: data/bare"));
    let app = finished();
    app.0.write("side/data/gone/.git", "gitdir: /nowhere/.git/worktrees/gone\n");
    assert!(loss(&app).contains("inside: data/gone"));
}

/// Trap 3. Git is told not to say anything about the submodule.
#[test]
fn a_submodule_with_files_is_a_loss() {
    let app = finished();
    app.0.repository("library", OWNER);
    let library = app.0.path("library").display().to_string();
    let allow = ["-c", "protocol.file.allow=always"];
    app.git("side", &[&allow[..], &["submodule", "--quiet", "add", &library, "library"]].concat());
    app.git("side", &["config", "--file", ".gitmodules", "submodule.library.ignore", "all"]);
    app.commit("side", "other", "1\n");
    app.squash("side");
    app.0.write("side/library/tracked", "changed\n");
    assert!(app.0.path("app/.git/worktrees/side/modules/library").exists());
    let reasons = loss(&app);
    assert!(reasons.contains("history of a submodule"), "{reasons}");
    // Git keeps the history after the files are gone.
    app.git("side", &["submodule", "--quiet", "deinit", "--all", "--force"]);
    assert!(loss(&app).contains("history of a submodule"));
    fs::remove_dir_all(app.0.path("app/.git/worktrees/side/modules")).unwrap();
    app.suggested("side");

    // One that was cloned before it was added has its history in its folder.
    let app = finished();
    app.0.repository("library", OWNER);
    app.git("", &["clone", "--quiet", "library", "side/library"]);
    app.git("side", &["-c", "advice.addEmbeddedRepo=false", "add", "--all"]);
    app.git("side", &["commit", "--quiet", "--message=embedded"]);
    app.squash("side");
    assert!(loss(&app).contains("inside: library"));
}

/// Trap 4. `git status` leaves such a folder out and is happy.
#[test]
fn a_folder_that_can_not_be_read_is_a_loss() {
    let app = finished();
    app.0.write("side/node_modules/closed/file", "");
    let closed = app.0.path("side/node_modules/closed");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
    // The fixture can't be removed without this, so it comes before anything that can fail.
    let found = app.scan();
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o755)).unwrap();
    let reasons = found.your_call("worktree:side");
    assert!(reasons.contains("couldn't be read: node_modules/closed"), "{reasons}");
}

#[test]
fn something_that_is_not_finished_or_locked_is_your_call() {
    let app = finished();
    app.git("app", &["worktree", "lock", "--reason", "on a\u{1b}[31m drive", "../side"]);
    assert!(loss(&app).contains("It is locked: on a\\u{1b}[31m drive"));
    app.git("app", &["worktree", "unlock", "../side"]);
    let names =
        ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "BISECT_LOG", "rebase-merge", "rebase-apply", "sequencer"];
    for name in names {
        let file = format!("app/.git/worktrees/side/{name}");
        app.0.write(&file, "");
        assert!(loss(&app).contains("isn't finished in it"), "{name}");
        fs::remove_file(app.0.path(&file)).unwrap();
    }
    app.suggested("side");
}

/// Git would change something by reading these indexes, so it isn't asked.
#[test]
fn an_index_that_is_not_read_makes_it_your_call() {
    for arguments in
        [&["update-index", "--split-index"][..], &["sparse-checkout", "set", "--cone", "--sparse-index", "folder"]]
    {
        let app = finished();
        app.git("side", arguments);
        assert!(loss(&app).contains("Git couldn't say whether it has changes"), "{arguments:?}");
    }
}

/// Trap 2. The folder has another repository's work now.
#[test]
fn a_worktree_whose_place_was_used_again_is_missing() {
    let app = finished();
    fs::remove_dir_all(app.0.path("side")).unwrap();
    app.0.repository("side", OWNER);
    let found = app.scan();
    assert!(!found.has(&format!("worktree:{}", app.0.path("side").display()).replace("side", "nothing")));
    let reasons = found.your_call("missing:side");
    assert!(reasons.contains("side now isn't this worktree"), "{reasons}");
    assert!(found.your_call("branch:side").contains("gone or wasn't scanned"));
    assert_eq!(found.0.part("side", "worktree:side").finding, None);

    // The same with a worktree of another project, and with a copy of this one.
    let app = finished();
    app.git("", &["clone", "--quiet", "app", "other"]);
    app.commit("side", "only-here", "1\n");
    let copied = Command::new("cp").arg("-a").args(["app", "app-copy"].map(|name| app.0.path(name))).status().unwrap();
    assert!(copied.success());
    let found = app.scan();
    found.your_call("worktree:side");
    let copy = found.0.part("app-copy", "missing:side");
    assert!(matches!(&copy.finding, Some(Finding::YourCall(_))));
    assert_eq!(found.0.sizes("app-copy"), [""; 0]);
}

/// Trap 6. What was staged there is still in the repository.
#[test]
fn a_missing_worktree_is_your_call() {
    let app = finished();
    app.git("app", &["worktree", "add", "--quiet", "-b", "unplugged", "../drive/unplugged"]);
    fs::rename(app.0.path("side"), app.0.path("elsewhere")).unwrap();
    let found = app.scan();
    // Its own link still leads to the repository.
    assert!(found.your_call("worktree:elsewhere").contains("It was moved"));
    assert!(!found.has("missing:side"));
    found.your_call("branch:side");

    fs::rename(app.0.path("drive"), app.0.path("unmounted")).unwrap();
    fs::remove_file(app.0.path("elsewhere/.git")).unwrap();
    fs::rename(app.0.path("elsewhere"), app.0.path("side")).unwrap();
    app.0.write("unmounted/unplugged/.git", "gitdir: /nowhere\n");
    let found = app.scan();
    let reasons = found.your_call("missing:unplugged");
    assert!(reasons.contains("There is nothing at") && reasons.contains("staged"), "{reasons}");
    assert!(found.your_call("missing:side").contains("now isn't this worktree"));
    assert_eq!(found.part("missing:side").paths.len(), 0);
    found.your_call("branch:side");
    found.your_call("branch:unplugged");

    // It is somewhere that the scan didn't look, so it isn't missing.
    let app = finished();
    assert!(!crate::work::Findings(app.0.scan_folder("app", reclaim_kinds::ALL)).has("missing:side"));
}

/// Criterion 2a.
#[test]
fn a_worktree_without_its_repository_is_listed_on_its_own() {
    let fixture = Fixture::new();
    fixture.repository("app", OWNER);
    fixture.git("app", &["worktree", "add", "--quiet", "-b", "side", "../home/.program/side"]);
    fixture.git("app", &["worktree", "add", "--quiet", "-b", "pruned", "../pruned"]);
    fixture.fill("home/.program/side/file", 2);
    fixture.write("app/inner/.git", "gitdir: /nowhere/.git/worktrees/inner\n");
    fixture.fill("app/inner/file", 1);
    fixture.write("home/.cargo/registry/one/.git", "gitdir: /nowhere/.git/worktrees/one\n");
    fixture.fill("home/.cargo/registry/one/file", 4);
    fs::remove_dir_all(fixture.path("app/.git/worktrees/pruned")).unwrap();
    let found = fixture.scan();
    assert_eq!(found.projects(), ["app", "pruned"]);
    let reasons = |place: &str| match &found.part(place, &format!("worktree:{place}")).finding {
        Some(Finding::YourCall(reasons)) => reasons.join("\n"),
        other => panic!("{other:?}"),
    };
    assert!(reasons("pruned").contains("app/.git doesn't know it anymore"));

    fs::rename(fixture.path("app"), fixture.path("moved")).unwrap();
    let found = fixture.scan();
    assert_eq!(found.projects(), ["home/.program/side", "moved", "pruned"]);
    assert_eq!(found.sizes("home/.program/side"), ["worktree:home/.program/side: 2"]);
    // What is inside a checkout or a package cache belongs to that.
    assert_eq!(
        (found.sizes("moved"), found.sizes("Rust")),
        (vec!["worktree:moved: 1".to_owned()], vec!["cache:Cargo: 4".to_owned()])
    );
    assert!(found.part("home/.program/side", "worktree:home/.program/side").last_used.is_some());
}

/// A clock can be wrong, and age proves nothing (19).
#[test]
fn every_part_says_when_it_was_used_and_a_strange_time_is_no_problem() {
    let app = App::new();
    app.0.write("app/package.json", "{}");
    app.work("side");
    app.0.write("app/node_modules/package/index.js", "");
    app.git("app", &["branch", "idle", "main"]);
    let used = |key: &str| app.scan().part(key).last_used.unwrap();
    let keys =
        ["history", "worktree:app", "worktree:side", "build:Node:app", "branch:side", "branch:main", "branch:idle"];
    assert!(keys.iter().all(|key| used(key).elapsed().unwrap() < Duration::from_secs(600)));

    let committed = used("branch:side");
    for seconds in [-86_400 * 365 * 20, 0, 86_400 * 365 * 200] {
        for path in [
            "app/.git/worktrees/side/index",
            "app/node_modules/package/index.js",
            "app/node_modules/package",
            "app/node_modules",
        ] {
            set_time(&app.0.path(path), seconds);
        }
        let distance = Duration::from_secs(seconds.unsigned_abs());
        let time = if seconds < 0 { SystemTime::UNIX_EPOCH - distance } else { SystemTime::UNIX_EPOCH + distance };
        assert_eq!(used("build:Node:app"), time);
        // The log is newer than an old index.
        assert_eq!(used("worktree:side"), time.max(committed));
        let others = ["worktree:side", "worktree:app", "branch:idle"].map(used);
        assert_eq!(Some(used("history")), others.into_iter().max());
        app.your_call("side");
    }
}

/// Trap 20, for all that is new since milestone 1. Git changes the time of an object that it would write
/// again, even in a repository that it only borrows from, so they are here in a pack and on their own.
#[test]
fn judging_work_changes_nothing() {
    let app = finished();
    app.change("app", "nine", "nine by someone else");
    app.publish();
    app.git("app", &["gc", "--quiet"]);
    app.worktree("loose");
    app.change("loose", "seven", "seven by loose");
    app.change("app", "five", "five by someone else");
    app.squash("loose");
    app.git("origin.git", &["config", "uploadpack.allowFilter", "true"]);
    let source = format!("file://{}", app.0.path("origin.git").display());
    app.git("", &["clone", "--quiet", "--filter=blob:none", &source, "partial"]);
    app.git("partial", &["switch", "--quiet", "--create", "other", "origin/main~1"]);
    app.git(
        "partial",
        &[
            "-c",
            "user.name=a",
            "-c",
            "user.email=a@example.com",
            "commit",
            "--quiet",
            "--allow-empty",
            "--message=empty",
        ],
    );
    app.git("partial", &["worktree", "add", "--quiet", "../partial-side", "main"]);
    for (name, arguments) in [
        ("split", &["update-index", "--split-index"][..]),
        ("sparse", &["sparse-checkout", "set", "--cone", "--sparse-index", "folder"]),
    ] {
        app.worktree(name);
        app.commit(name, &format!("{name}-file"), "new\n");
        app.squash(name);
        app.git(name, arguments);
    }
    let run = |what: &str| format!("touch {} && cat", app.0.path(what).display());
    for (setting, value) in [
        ("filter.loud.clean", run("ran-clean")),
        ("filter.loud.process", run("ran-process")),
        ("filter.loud.required", "true".to_owned()),
        ("core.fsmonitor", run("ran-monitor")),
        ("merge.loud.driver", run("ran-merge")),
        ("diff.external", run("ran-diff")),
        ("log.showSignature", "true".to_owned()),
        ("gpg.program", run("ran-gpg")),
    ] {
        app.git("app", &["config", setting, &value]);
    }
    app.0.write("app/.git/info/attributes", "* filter=loud merge=loud diff=loud\n");
    // The same content with a new time makes Git read the file again.
    let list = app.0.path("side/list");
    fs::write(&list, fs::read(&list).unwrap()).unwrap();

    let before = app.0.state();
    let found = app.scan();
    let after = app.0.state();
    let differences =
        after.iter().filter(|file| !before.contains(file)).chain(before.iter().filter(|file| !after.contains(file)));
    assert_eq!(differences.collect::<Vec<_>>(), [""; 0]);
    found.suggested("branch:loose");
    found.suggested("worktree:side");
}
