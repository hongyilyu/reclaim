//! What is a submodule, and what its files and worktrees count for (52).

use std::fs;

use crate::fixture::{Fixture, OWNER, STRANGER};

/// Git keeps the history of a submodule in the project around it, unless it was cloned before it was
/// added.
#[test]
fn a_submodule_is_part_of_the_checkout_around_it() {
    for has_own_history in [false, true] {
        let fixture = Fixture::new();
        fixture.repository("app", OWNER);
        fixture.repository("app/inner", OWNER);
        // Not a submodule, only a project in the same place.
        fixture.repository("app/separate", OWNER);
        fixture.submodule("app", "inner");
        let mut history = "app/inner/.git";
        if !has_own_history {
            fixture.git("app", &["submodule", "--quiet", "absorbgitdirs", "inner"]);
            // As on a branch that doesn't have it. Git leaves the folder where it is.
            fs::remove_file(fixture.path("app/.gitmodules")).unwrap();
            history = "app/.git/modules/inner";
        }
        fixture.repository("app/inner/innermost", OWNER);
        fixture.submodule("app/inner", "innermost");
        fixture.fill("app/inner/file", 1);
        fixture.fill(&format!("{history}/objects/pack/pack"), 2);
        fixture.cargo_target("app/inner/target", 4);
        fixture.fill("app/inner/innermost/file", 8);

        let found = fixture.scan();
        assert_eq!(found.projects(), ["app", "app/separate"], "{has_own_history}");
        let sizes = found.sizes("app");
        if has_own_history {
            assert_eq!(sizes, ["worktree:app: 11", "build:Rust:app: 4"]);
        } else {
            assert_eq!(sizes, ["history: 2", "worktree:app: 9", "build:Rust:app: 4"]);
        }
        assert_eq!(found.scan.warnings, []);
    }
}

/// Decision 11. The worktree isn't in the checkout that has the submodule.
#[test]
fn a_worktree_of_a_submodule_counts_for_a_project_of_its_own() {
    for has_own_history in [false, true] {
        let fixture = Fixture::new();
        fixture.repository("app", OWNER);
        fixture.repository("app/inner", STRANGER);
        fixture.submodule("app", "inner");
        let mut history = "app/inner/.git";
        if !has_own_history {
            fixture.git("app", &["submodule", "--quiet", "absorbgitdirs", "inner"]);
            history = "app/.git/modules/inner";
        }
        let side = fixture.path("home/.program/side").display().to_string();
        fixture.git("app/inner", &["worktree", "add", "--quiet", "-b", "side", &side]);
        fixture.fill("app/inner/file", 1);
        fixture.fill(&format!("{history}/objects/pack/pack"), 2);
        fixture.fill("home/.program/side/file", 4);
        fixture.cargo_target("home/.program/side/target", 8);

        let found = fixture.scan();
        assert_eq!(found.projects(), ["app", "app/inner"], "{has_own_history}");
        let app: &[_] = if has_own_history { &["worktree:app: 3"] } else { &["history: 2", "worktree:app: 1"] };
        assert_eq!(found.sizes("app"), app);
        assert_eq!(found.sizes("app/inner"), ["worktree:home/.program/side: 4", "build:Rust:home/.program/side: 8"]);
        // The rest belongs to the same project without the worktree in the scan.
        assert_eq!(fixture.scan_folder("app", reclaim_kinds::ALL).sizes("app"), app);
    }
}

/// The same in a project in a hidden folder, where the submodule isn't the user's own work.
#[test]
fn a_worktree_of_a_submodule_counts_wherever_the_submodule_is() {
    for has_own_history in [false, true] {
        let fixture = Fixture::new();
        fixture.repository("home/.data/app", OWNER);
        fixture.repository("home/.data/app/inner", STRANGER);
        fixture.submodule("home/.data/app", "inner");
        if !has_own_history {
            fixture.git("home/.data/app", &["submodule", "--quiet", "absorbgitdirs", "inner"]);
        }
        let side = fixture.path("side").display().to_string();
        fixture.git("home/.data/app/inner", &["worktree", "add", "--quiet", "-b", "side", &side]);
        fixture.fill("side/file", 1);
        assert_eq!(fixture.scan().sizes("home/.data/app/inner"), ["worktree:side: 1"]);

        let alone = fixture.scan_folder("side", reclaim_kinds::ALL);
        assert_eq!((alone.projects().len(), alone.everything_else()), (1, 0), "{has_own_history}");
        assert_eq!(alone.scan.units[0].unit.key, fixture.scan().scan.units[1].unit.key);
        if !has_own_history {
            fixture.git("home/.data/app", &["submodule", "--quiet", "deinit", "--force", "inner"]);
            assert_eq!((fixture.scan().projects().len(), fixture.scan().everything_else()), (2, 0));
        }
    }
}

/// It has a Git folder like any other repository, wherever that is.
#[test]
fn a_repository_inside_a_git_folder_is_no_submodule() {
    let fixture = Fixture::new();
    fixture.repository("app", OWNER);
    fixture.repository("app/.git/kept/notes", OWNER);
    assert_eq!(fixture.scan().projects(), ["app", "app/.git/kept/notes"]);
}

/// Git accepts a worktree of another repository as a submodule.
#[test]
fn a_linked_worktree_can_be_a_submodule() {
    let fixture = Fixture::new();
    fixture.repository("app", OWNER);
    fixture.repository("library", OWNER);
    fixture.git("library", &["worktree", "add", "--quiet", "-b", "side", "../app/inner"]);
    fixture.submodule("app", "inner");
    fixture.fill("library/file", 1);
    fixture.fill("app/inner/file", 2);
    let found = fixture.scan();
    assert_eq!(found.sizes("app"), ["worktree:app: 2"]);
    assert_eq!(found.sizes("library"), ["worktree:library: 1"]);
}

/// Decision 52. The repository stays what it is where it is, and it can be bare.
#[test]
fn a_repository_whose_worktree_is_a_submodule_stays_what_it_is() {
    let fixture = Fixture::new();
    fixture.repository("app", OWNER);
    fixture.repository("library", OWNER);
    fixture.repository("home/.data/plugin", STRANGER);
    fixture.git("home/.data/plugin", &["worktree", "add", "--quiet", "-b", "side", "../../../app/plugin"]);
    fixture.submodule("app", "plugin");
    assert_eq!(fixture.scan().projects(), ["app", "library"]);

    fixture.git("", &["clone", "--quiet", "--bare", "library", "bare.git"]);
    fixture.git("", &["clone", "--quiet", "--bare", "home/.data/plugin", "home/.data/bare.git"]);
    for (repository, name) in [("bare.git", "from-bare"), ("home/.data/bare.git", "from-hidden")] {
        let path = fixture.path(&format!("app/{name}")).display().to_string();
        fixture.git(repository, &["worktree", "add", "--quiet", "-b", name, &path]);
        fixture.submodule("app", name);
    }
    let elsewhere = fixture.path("home/.data/elsewhere").display().to_string();
    fixture.git("home/.data/bare.git", &["worktree", "add", "--quiet", "-b", "elsewhere", &elsewhere]);
    assert_eq!(fixture.scan().projects(), ["app", "bare.git", "library"]);
    assert_eq!(fixture.scan_folder("app", reclaim_kinds::ALL).projects(), ["app"]);
}

/// Its main checkout isn't in what is scanned here.
#[test]
fn a_repository_whose_worktree_is_a_submodule_is_where_its_main_checkout_is() {
    let fixture = Fixture::new();
    fixture.repository("library", OWNER);
    fixture.repository("home/.tools/app", OWNER);
    for name in ["borrowed", "other"] {
        let path = fixture.path(&format!("home/.tools/app/{name}")).display().to_string();
        fixture.git("library", &["worktree", "add", "--quiet", "-b", name, &path]);
    }
    fixture.submodule("home/.tools/app", "borrowed");
    fixture.git("library", &["commit", "--quiet", "--amend", "--reset-author", "--no-edit"]);
    fixture.fill("home/.tools/app/other/file", 1);
    let found = fixture.scan_folder("home/.tools", reclaim_kinds::ALL);
    assert_eq!(found.sizes("library"), ["worktree:home/.tools/app/other: 1"]);
}

/// `git add` records every repository it finds, and that alone doesn't make it a submodule.
#[test]
fn a_repository_that_no_checkout_names_as_a_submodule_is_a_project() {
    let fixture = Fixture::new();
    fixture.repository("app", OWNER);
    fixture.repository("app/tools", OWNER);
    fixture.repository("app/tools/library", OWNER);
    fixture.submodule("app", "tools/library");
    fixture.repository("app/with\ttab", OWNER);
    fixture.submodule("app", "with\ttab");
    fixture.repository("app/added", OWNER);
    fixture.git("app", &["-c", "advice.addEmbeddedRepo=false", "add", "added"]);
    // The nearest checkout around it is the one that counts.
    assert_eq!(fixture.scan().projects(), ["app", "app/added", "app/tools", "app/tools/library"]);
}

#[test]
fn a_folder_that_is_no_repository_has_no_submodule() {
    let fixture = Fixture::new();
    fixture.write("notes/.gitmodules", "[submodule \"own\"]\n\tpath = own\n");
    fs::create_dir(fixture.path("notes/.git")).unwrap();
    fixture.repository("notes/own", OWNER);
    assert_eq!(fixture.scan().projects(), ["notes/own"]);
}

/// Decision 52. The list can name what the index doesn't have.
#[test]
fn the_name_of_a_submodule_is_only_enough_if_the_index_can_not_be_asked() {
    let fixture = Fixture::new();
    fixture.repository("app", OWNER);
    fixture.repository("app/tools", OWNER);
    fixture.repository("app/with\ttab", OWNER);
    fixture.submodule("app", "with\ttab");
    assert_eq!(fixture.scan().projects(), ["app", "app/tools"]);
    // Here the index has something inside the folder.
    fixture.git("app", &["config", "--file", ".gitmodules", "submodule.old.path", "tools"]);
    let entry = format!("160000,{},tools/library", "1".repeat(40));
    fixture.git("app", &["update-index", "--add", "--cacheinfo", &entry]);
    assert_eq!(fixture.scan().projects(), ["app", "app/tools"]);
    fixture.git("app", &["rm", "--quiet", "--cached", "--force", "with\ttab"]);
    assert_eq!(fixture.scan().projects(), ["app", "app/tools", "app/with\ttab"]);

    // Git would change something by reading this one.
    fixture.git("app", &["update-index", "--split-index"]);
    assert_eq!(fixture.scan().projects(), ["app"]);
    fixture.git("app", &["update-index", "--no-split-index"]);
    // And with these settings it reads none.
    fixture.write("app/.git/config", "[core\n");
    assert_eq!(fixture.scan().projects(), ["app"]);
}

#[test]
fn a_list_of_submodules_that_can_not_be_read_is_a_warning() {
    let fixture = Fixture::new();
    fixture.repository("app", OWNER);
    fixture.repository("app/inner", OWNER);
    fixture.submodule("app", "inner");
    fixture.write("app/.gitmodules", "[submodule\n");
    let found = fixture.scan();
    assert_eq!(found.projects(), ["app", "app/inner"]);
    let warnings: Vec<_> = found.scan.warnings.iter().map(|warning| warning.path.clone()).collect();
    assert_eq!(warnings, [Some(fixture.path("app/.gitmodules"))]);
}

/// Two names can look the same as text. macOS doesn't accept the second one.
#[cfg(target_os = "linux")]
#[test]
fn a_submodule_is_known_by_the_bytes_of_its_name() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let fixture = Fixture::new();
    fixture.repository("app", OWNER);
    fixture.repository("app/name-\u{fffd}", OWNER);
    fixture.submodule("app", "name-\u{fffd}");
    fixture.repository("app/other", OWNER);
    fs::rename(fixture.path("app/other"), fixture.path("app").join(OsStr::from_bytes(b"name-\xff"))).unwrap();
    let found = fixture.scan();
    assert_eq!((found.projects().len(), found.scan.warnings), (2, vec![]));
    // Now only the list knows, because Git would change something to read this index.
    fixture.git("app", &["update-index", "--split-index"]);
    assert_eq!(fixture.scan().projects().len(), 2);
}

/// A plugin that someone added to their settings, for example.
#[test]
fn a_submodule_of_the_home_folder_is_no_project() {
    for has_own_history in [false, true] {
        let fixture = Fixture::new();
        fixture.repository("home", OWNER);
        fixture.repository("home/plugin", OWNER);
        fixture.submodule("home", "plugin");
        if !has_own_history {
            fixture.git("home", &["submodule", "--quiet", "absorbgitdirs", "plugin"]);
        }
        fixture.fill("home/plugin/file", 1);
        let found = fixture.scan();
        assert_eq!((found.projects(), found.everything_else()), (vec!["home".to_owned()], 1), "{has_own_history}");
    }
}
