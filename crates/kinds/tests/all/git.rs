//! Which repositories are projects, and what belongs to them.

use std::fs;

use reclaim_core::Finding;

use crate::fixture::{Fixture, MIB, OWNER, STRANGER};

#[test]
fn a_worktree_counts_under_its_project_wherever_it_is() {
    let fixture = Fixture::new();
    fixture.repository("home/dev/app", OWNER);
    fixture.write("home/.program/other", "");
    fixture.git("home/dev/app", &["worktree", "add", "--quiet", "-b", "side", "../../.program/app/side"]);
    fixture.fill("home/dev/app/file", 1);
    fixture.fill("home/dev/app/.git/objects/pack/pack", 2);
    fixture.fill("home/.program/app/side/file", 4);
    fixture.fill("home/.program/database", 8);

    let found = fixture.scan();
    assert_eq!(found.projects(), ["home/dev/app"]);
    assert_eq!(
        found.sizes("home/dev/app"),
        ["history: 2", "worktree:home/dev/app: 1", "worktree:home/.program/app/side: 4"]
    );
    assert_eq!(found.everything_else(), 8);
}

#[test]
fn a_worktree_counts_under_its_project_when_only_the_worktree_is_scanned() {
    let fixture = Fixture::new();
    fixture.repository("home/dev/app", OWNER);
    fixture.git("home/dev/app", &["worktree", "add", "--quiet", "-b", "side", "../../.program/side"]);
    fixture.fill("home/.program/side/inner/file", 4);

    for folder in ["home/.program", "home/.program/side/inner"] {
        let found = fixture.scan_folder(folder, reclaim_kinds::ALL);
        assert_eq!(found.sizes("home/dev/app"), ["worktree:home/.program/side: 4"], "{folder}");
        assert_eq!(found.everything_else(), 0);
    }
}

#[test]
fn a_repository_in_a_hidden_folder_is_a_project_only_with_the_users_own_work() {
    let fixture = Fixture::new();
    let network = "https://example.com/plugin.git";

    fixture.repository("home/.data/plugin", STRANGER);
    fixture.git("home/.data/plugin", &["remote", "add", "origin", network]);
    fixture.write("home/.data/plugin/untracked", "left by a tool");

    fixture.repository("home/.data/edited", STRANGER);
    fixture.git("home/.data/edited", &["remote", "add", "origin", "git@example.com:edited.git"]);
    fixture.write("home/.data/edited/tracked", "changed by the user\n");

    fixture.repository("home/.data/edited-without-remote", STRANGER);
    fixture.write("home/.data/edited-without-remote/tracked", "changed by a test\n");

    fixture.repository("home/.data/own", OWNER);
    fixture.git("home", &["clone", "--quiet", &fixture.path("home/.data/own").display().to_string(), ".data/copy"]);

    // Its own configuration names a checkout that is gone.
    fixture.repository("home/.data/moved", OWNER);
    fixture.git("home/.data/moved", &["config", "core.worktree", "/nowhere/moved"]);

    fixture.repository("home/.settings", STRANGER);
    fixture.repository("home/visible", STRANGER);

    let found = fixture.scan();
    assert_eq!(
        found.projects(),
        ["home/.data/edited", "home/.data/moved", "home/.data/own", "home/.settings", "home/visible"]
    );
    assert_eq!(found.scan.warnings.iter().filter(|warning| warning.path.is_some()).count(), 0);
}

#[test]
fn a_repository_in_a_tagged_folder_follows_the_same_rule() {
    let fixture = Fixture::new();
    fixture.write("home/results/CACHEDIR.TAG", "Signature: 8a477f597d28d172789f06886806bc55\n");
    fixture.repository("home/results/one", STRANGER);
    fixture.repository("home/results/two", OWNER);
    fixture.write("home/untagged/CACHEDIR.TAG", "something else");
    fixture.repository("home/untagged/three", STRANGER);
    assert_eq!(fixture.scan().projects(), ["home/results/two", "home/untagged/three"]);
}

#[test]
fn an_identity_set_under_a_condition_counts() {
    let fixture = Fixture::new();
    let conditional = "[includeIf \"gitdir:~/nowhere/\"]\n\tpath = ~/work/.gitconfig\n";
    fixture.write("home/.gitconfig", conditional);
    fixture.write("home/work/.gitconfig", "[include]\n\tpath = more/config\n");
    fixture.write("home/work/more/config", "[user]\n\temail = Owner@Work.example\n");
    fixture.repository("home/.data/own", "owner@work.example");
    fixture.repository("home/.data/longer", "co-owner@work.example");
    assert_eq!(fixture.scan().projects(), ["home/.data/own"]);
}

#[test]
fn a_repository_that_git_can_not_read_is_reported() {
    let fixture = Fixture::new();
    fixture.repository("home/.data/broken", OWNER);
    fixture.write("home/.data/broken/.git/config", "[core\n");
    let found = fixture.scan();
    assert_eq!(found.projects(), [""; 0]);
    let warnings: Vec<_> = found.scan.warnings.iter().filter_map(|warning| warning.path.as_deref()).collect();
    assert_eq!(warnings, [fixture.path("home/.data/broken")]);
}

#[test]
fn git_folders_in_unusual_places_are_counted_once() {
    let fixture = Fixture::new();
    fixture.repository("source", OWNER);

    // A bare clone with worktrees inside.
    fixture.git("", &["clone", "--quiet", "--bare", "source", "bare"]);
    fixture.git("bare", &["worktree", "add", "--quiet", "main"]);
    fixture.fill("bare/main/file", 1);
    fixture.fill("bare/objects/pack/pack", 2);

    // A Git folder that isn't in the checkout.
    fixture.git("", &["clone", "--quiet", "--separate-git-dir=elsewhere", "source", "separate"]);
    fixture.fill("separate/file", 1);
    fixture.fill("elsewhere/objects/pack/pack", 2);

    // A Git folder reached through a symbolic link.
    fixture.git("", &["clone", "--quiet", "source", "linked"]);
    fs::rename(fixture.path("linked/.git"), fixture.path("moved")).unwrap();
    std::os::unix::fs::symlink("../moved", fixture.path("linked/.git")).unwrap();
    fixture.fill("linked/file", 1);
    fixture.fill("moved/objects/pack/pack", 2);

    let found = fixture.scan();
    assert_eq!(found.projects(), ["bare", "linked", "separate", "source"]);
    assert_eq!(found.sizes("bare"), ["history: 2", "worktree:bare/main: 1"]);
    assert_eq!(found.sizes("separate"), ["history: 2", "worktree:separate: 1"]);
    assert_eq!(found.sizes("linked"), ["history: 2", "worktree:linked: 1"]);
    assert_eq!(found.everything_else(), 0);
}

#[test]
fn a_repository_called_like_build_output_is_not_build_output() {
    let fixture = Fixture::new();
    fixture.repository("app", OWNER);
    fixture.write("app/package.json", "{}");
    fixture.git("app", &["worktree", "add", "--quiet", "-b", "side", "node_modules"]);
    fixture.fill("app/node_modules/file", 1);
    fixture.write("app/packages/one/package.json", "{}");
    fixture.git("app", &["clone", "--quiet", "--bare", ".", "packages/one/node_modules"]);
    fixture.fill("app/packages/one/node_modules/objects/pack/pack", 2);

    // A submodule, and a worktree whose repository is gone.
    fixture.repository("library", OWNER);
    fixture.write("app/packages/two/package.json", "{}");
    let library = fixture.path("library").display().to_string();
    let add =
        ["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", &library, "packages/two/node_modules"];
    fixture.git("app", &add);
    fixture.fill("app/packages/two/node_modules/file", 4);
    fixture.write("app/packages/three/package.json", "{}");
    fixture.write("app/packages/three/node_modules/.git", "gitdir: /nowhere\n");
    fixture.fill("app/packages/three/node_modules/file", 8);

    let found = fixture.scan();
    assert_eq!(found.sizes("app"), ["worktree:app: 12", "worktree:app/node_modules: 1"]);
    assert_ne!(found.part("app", "worktree:app/node_modules").finding, Some(Finding::GrowsBack));
    assert_eq!(found.sizes("app/packages/one/node_modules"), ["history: 2"]);
}

/// Decision 40, an exception to 31. If the owner decides against it, this is the test that changes: the
/// plugin's 3 MiB are then nobody's.
#[test]
fn a_repository_that_is_no_project_counts_for_the_checkout_around_it() {
    let fixture = Fixture::new();
    // The second project is in a hidden folder itself, and so is everything inside it.
    for project in ["app", "home/.config/editor"] {
        fixture.repository(project, OWNER);
        fixture.repository(&format!("{project}/.tools/plugin"), STRANGER);
        fixture.fill(&format!("{project}/.tools/plugin/.git/objects/pack/pack"), 1);
        fixture.cargo_target(&format!("{project}/.tools/plugin/target"), 2);
        fixture.cargo_target(&format!("{project}/target"), 4);
        fixture.fill(&format!("{project}/.tools/file"), 8);
    }
    let found = fixture.scan();
    for project in found.projects() {
        let expected = [format!("worktree:{project}: 11"), format!("build:Rust:{project}: 4")];
        assert_eq!(found.sizes(&project), expected);
    }
    assert_eq!((found.projects().len(), found.everything_else()), (2, 0));
}

/// One checkout with an edit is proof, whatever Git can't say about the others.
#[test]
fn an_edit_in_any_checkout_counts() {
    let fixture = Fixture::new();
    fixture.repository("home/.data/app", STRANGER);
    fixture.git("home/.data/app", &["remote", "add", "origin", "https://example.com/app.git"]);
    fixture.git("home/.data/app", &["worktree", "add", "--quiet", "-b", "side", "../side"]);
    fixture.git("home/.data/app", &["update-index", "--split-index"]);
    assert_eq!(fixture.scan().projects(), [""; 0]);
    fixture.write("home/.data/side/tracked", "changed by the user\n");
    assert_eq!(fixture.scan().projects(), ["home/.data/app"]);
    fixture.git("home/.data/app", &["update-index", "--no-split-index"]);
    assert_eq!(fixture.scan().projects(), ["home/.data/app"]);
}

/// Decision 51. Git says nothing about changes to files with these marks (trap 4).
#[test]
fn a_file_that_git_was_told_to_ignore_counts_as_edited() {
    for mark in ["--assume-unchanged", "--skip-worktree"] {
        let fixture = Fixture::new();
        for name in ["here", "removed", "left-out", "unmarked"] {
            let folder = format!("home/.data/{name}");
            fixture.downloaded_repository(&folder);
            if name != "unmarked" {
                fixture.git(&folder, &["update-index", mark, "tracked"]);
            }
            if name == "removed" || name == "left-out" {
                fs::remove_file(fixture.path(&folder).join("tracked")).unwrap();
            }
        }
        fixture.git("home/.data/left-out", &["config", "core.sparseCheckout", "yes"]);

        let found = fixture.scan();
        let edited: &[_] = if mark == "--skip-worktree" {
            &["home/.data/here", "home/.data/removed"]
        } else {
            // A sparse checkout doesn't use this mark.
            &["home/.data/here", "home/.data/left-out", "home/.data/removed"]
        };
        assert_eq!((found.projects(), found.scan.warnings), (edited.iter().map(ToString::to_string).collect(), vec![]));
    }
}

/// The scan reads the index before Git does, to know whether Git would change something.
#[test]
fn every_format_of_an_index_can_be_read() {
    let fixture = Fixture::new();
    for (version, checksums) in [("2", "sha1"), ("3", "sha1"), ("4", "sha1"), ("2", "sha256"), ("4", "sha256")] {
        let folder = format!("home/.data/{checksums}-{version}");
        fixture.write(&format!("{folder}/folder/file"), "first\n");
        // In an index without extensions, the end looks as if there was one called `sdir`.
        fixture.write(&format!("{folder}/zzsdir"), "first\n");
        fixture.git(&folder, &["init", "--quiet", &format!("--object-format={checksums}")]);
        fixture.git(&folder, &["remote", "add", "origin", "https://example.com/one.git"]);
        // In version 4, a path says how much of the one before it to drop. After `99`, that is all of its
        // 128 bytes, and this number ends in a zero byte.
        let long = "x".repeat(125);
        (0..700).for_each(|number| fixture.write(&format!("{folder}/{long}/{number}"), ""));
        fixture.git(&folder, &["add", "folder", &long, "zzsdir"]);
        if version == "3" {
            // Git writes this version for a file that was only announced.
            fixture.write(&format!("{folder}/announced"), "");
            fixture.git(&folder, &["add", "--intent-to-add", "announced"]);
        }
        fixture.git(&folder, &["update-index", "--index-version", version]);
        let index = fs::read(fixture.path(&folder).join(".git/index")).unwrap();
        assert_eq!((index[7], index.len() > 64 * 1024), (version.as_bytes()[0] - b'0', version != "4"));
    }
    let found = fixture.scan();
    assert_eq!((found.projects().len(), found.scan.warnings), (5, vec![]));
}

/// Git would wait for a pipe, and so would the scan.
#[test]
fn an_index_that_is_no_file_is_not_read() {
    let fixture = Fixture::new();
    fixture.downloaded_repository("home/.data/app");
    let index = fixture.path("home/.data/app/.git/index");
    fs::remove_file(&index).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(&index).status().unwrap().success());
    let found = fixture.scan();
    assert_eq!((found.projects(), found.scan.warnings.len()), (vec![], 1));
    fs::remove_file(&index).unwrap();
    fixture.write("home/.data/app/.git/index", "DIRC");
    assert!(fixture.scan().scan.warnings[0].message.ends_with("its index can't be read"));
}

/// A program can clone a repository and leave it like that.
#[test]
fn a_checkout_without_files_has_no_edits() {
    let fixture = Fixture::new();
    fixture.downloaded_repository("home/.data/app");
    fs::remove_file(fixture.path("home/.data/app/tracked")).unwrap();
    fs::remove_file(fixture.path("home/.data/app/.git/index")).unwrap();
    let found = fixture.scan();
    assert_eq!((found.projects(), found.scan.warnings), (vec![], vec![]));
}

#[test]
fn an_edit_counts_when_git_can_not_say_who_made_the_commits() {
    let fixture = Fixture::new();
    for name in ["edited", "same"] {
        let folder = format!("home/.data/{name}");
        fixture.repository(&folder, STRANGER);
        fixture.git(&folder, &["remote", "add", "origin", "https://example.com/one.git"]);
        // As after a crash.
        fixture.write(&format!("{folder}/.git/refs/heads/broken"), "");
    }
    // As long as before, so that Git has to look at the content.
    fixture.write("home/.data/edited/tracked", "other\n");
    // Neither does a program that Git has to run, when it is told so without a value.
    let configuration = fixture.path("home/.data/edited/.git/config");
    let text = fs::read_to_string(&configuration).unwrap() + "[filter \"loud\"]\n\tclean = cat\n\trequired\n";
    fs::write(configuration, text).unwrap();
    fixture.write("home/.data/edited/.git/info/attributes", "* filter=loud\n");
    // A file that Git can't read doesn't make the others useless.
    fixture.write("home/.config/git/config", "[user\n");
    fixture.repository("home/.data/own", OWNER);

    let found = fixture.scan();
    assert_eq!(found.projects(), ["home/.data/edited", "home/.data/own"]);
    let mut warnings: Vec<_> = found.scan.warnings.iter().filter_map(|warning| warning.path.as_deref()).collect();
    warnings.sort();
    assert_eq!(warnings, [fixture.path("home/.config/git/config"), fixture.path("home/.data/same")]);
}

/// Git leaves the shared file behind, and that alone doesn't mean that the index is split.
#[test]
fn an_index_that_is_no_longer_split_is_read() {
    let fixture = Fixture::new();
    for name in ["split", "not-split-anymore"] {
        let folder = format!("home/.data/{name}");
        fixture.repository(&folder, STRANGER);
        fixture.git(&folder, &["remote", "add", "origin", "https://example.com/one.git"]);
        // A new index has no extensions. So when it is no longer split, it ends with the same checksum as
        // the shared file, which is also that file's name.
        fs::remove_file(fixture.path(&format!("{folder}/.git/index"))).unwrap();
        fixture.git(&folder, &["add", "tracked"]);
        fixture.git(&folder, &["update-index", "--split-index"]);
    }
    fixture.git("home/.data/not-split-anymore", &["update-index", "--no-split-index"]);
    for name in ["split", "not-split-anymore"] {
        fixture.write(&format!("home/.data/{name}/tracked"), "changed by the user\n");
    }
    let files = fs::read_dir(fixture.path("home/.data/not-split-anymore/.git")).unwrap();
    let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    assert_eq!(names.filter(|name| name.starts_with("sharedindex.")).count(), 1);

    let found = fixture.scan();
    assert_eq!(found.projects(), ["home/.data/not-split-anymore"]);
    let warnings: Vec<_> = found.scan.warnings.iter().filter_map(|warning| warning.path.as_deref()).collect();
    assert_eq!(warnings, [fixture.path("home/.data/split")]);
}

#[test]
fn the_key_of_a_project_does_not_depend_on_what_is_scanned() {
    let fixture = Fixture::new();
    fixture.repository("source", OWNER);
    // Git accepts a name that ends in a space.
    fixture.git("", &["clone", "--quiet", "--separate-git-dir=history ", "source", "app"]);
    fixture.git("app", &["worktree", "add", "--quiet", "-b", "side", "../elsewhere/side"]);
    fixture.fill("elsewhere/side/file", 1);
    fixture.fill("app/file", 2);

    let keys = |folder| {
        let found = fixture.scan_folder(folder, reclaim_kinds::ALL);
        found.scan.units.iter().map(|unit| unit.unit.key.clone()).collect::<Vec<_>>()
    };
    let history = fixture.path("history ").display().to_string();
    assert_eq!(keys("elsewhere"), [history.as_str()]);
    assert!(keys("").contains(&history));
    assert_eq!(fixture.scan().sizes("app"), ["worktree:app: 2", "worktree:elsewhere/side: 1"]);
}

/// Decision 31 leaves the repository out, and it is still worth seeing.
#[test]
fn what_a_program_or_a_build_left_is_a_large_folder() {
    let fixture = Fixture::on_disk();
    for name in ["one", "two"] {
        fixture.repository(&format!("home/.plugins/{name}"), STRANGER);
        fixture.fill_large(&format!("home/.plugins/{name}/assets"));
        fixture.fill_large(&format!("home/.plugins/{name}/models"));
    }
    // Cargo's output without a cache tag, beside notes in the same folder.
    fixture.write("home/scratch/2026-01-05-photo-import/notes", "");
    for profile in ["debug", "release"] {
        fixture.fill_large(&format!("home/scratch/2026-01-05-photo-import/{profile}/deps"));
    }
    fixture.write("home/scratch/2026-01-05-photo-import/.rustc_info.json", "{}");
    fixture.cargo_target("home/scratch/2026-02-11-parser", 1);
    for profile in ["debug", "release"] {
        fixture.fill_large(&format!("home/scratch/2026-02-11-parser/{profile}/deps"));
    }

    // Someone made an environment in their home folder. That doesn't make everything in it Python's.
    fixture.write("home/pyvenv.cfg", "");
    // Mostly one large library with a name that only Python knows.
    fixture.write("home/scratch/2026-03-02-model/environment/pyvenv.cfg", "");
    fixture.write("home/scratch/2026-03-02-model/environment/lib/library", "");
    fixture.allocate("home/scratch/2026-03-02-model/environment/lib/library", 1_100_000_000);
    // A folder called like a sign isn't one, and neither is a tag without the text for it.
    fixture.write("home/scratch/2026-04-09-notes/.rustc_info.json/file", "");
    fixture.write("home/scratch/2026-04-09-notes/CACHEDIR.TAG", "something else");
    for name in ["one", "two"] {
        fixture.fill_large(&format!("home/scratch/2026-04-09-notes/{name}"));
    }

    let found = fixture.scan();
    assert_eq!(found.scan.units, []);
    assert_eq!(found.scan.large_files, []);
    assert_eq!(
        found.large_folders(),
        [
            "home/.plugins/one",
            "home/.plugins/two",
            "home/scratch/2026-01-05-photo-import",
            "home/scratch/2026-02-11-parser",
            "home/scratch/2026-03-02-model/environment",
            "home/scratch/2026-04-09-notes/one",
            "home/scratch/2026-04-09-notes/two",
        ]
    );
}

#[test]
fn a_git_file_that_leads_nowhere_is_ignored() {
    let fixture = Fixture::new();
    fixture.write("empty/.git", "");
    fixture.write("folder/.git/HEAD", "ref: refs/heads/main\n");
    fixture.fill("empty/file", 1);
    let found = fixture.scan();
    assert_eq!(found.projects(), [""; 0]);
    assert_eq!(found.everything_else(), 1);
}

#[test]
fn a_home_folder_in_git_does_not_own_everything_in_it() {
    let fixture = Fixture::new();
    fixture.repository("home", OWNER);
    fixture.fill("home/.git/objects/pack/pack", 2);
    fixture.fill("home/video", 4);
    let found = fixture.scan();
    assert_eq!(found.sizes("home"), ["history: 2"]);
    assert_eq!(found.everything_else(), 4);
}

#[test]
fn a_repository_inside_a_package_cache_belongs_to_the_cache() {
    let fixture = Fixture::new();
    fixture.repository("home/.cargo/git/checkouts/library", OWNER);
    fixture.fill("home/.cargo/git/checkouts/library/file", 2);
    let found = fixture.scan();
    assert_eq!(found.projects(), [""; 0]);
    assert_eq!(found.sizes("Rust"), ["cache:Cargo: 2"]);
}

/// Someone moved the cache to where there was space.
#[test]
fn a_package_cache_inside_build_output_keeps_its_repositories() {
    let fixture = Fixture::new();
    fixture.repository("app", OWNER);
    fixture.cargo_target("app/target", 1);
    fixture.repository("app/target/moved/checkouts/library", STRANGER);
    fixture.fill("app/target/moved/checkouts/library/file", 2);
    fixture.write("home/.cargo/config", "");
    std::os::unix::fs::symlink(fixture.path("app/target/moved"), fixture.path("home/.cargo/git")).unwrap();
    let found = fixture.scan();
    assert_eq!(found.sizes("Rust"), ["cache:Cargo: 2"]);
    assert_eq!(found.sizes("app"), ["build:Rust:app: 1"]);
}

/// Trap 1. Clearing the output would take them along.
#[test]
fn what_else_lives_inside_build_output_is_not_part_of_it() {
    let fixture = Fixture::new();
    fixture.repository("app", OWNER);
    fixture.cargo_target("app/target", 1);
    fixture.git("app", &["worktree", "add", "--quiet", "-b", "side", "target/side"]);
    fixture.fill("app/target/side/file", 2);
    fixture.cargo_target("app/target/side/target", 4);
    fixture.repository("app/target/own", OWNER);
    fixture.fill("app/target/own/file", 8);
    fixture.repository("app/target/other", STRANGER);
    fixture.fill("app/target/other/file", 16);
    fixture.cargo_target("app/target/other/target", 32);

    // None of these is a repository that the scan could look at on its own.
    fixture.repository("library", OWNER);
    let library = fixture.path("library").display().to_string();
    let add =
        ["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", "--force", &library, "target/submodule"];
    fixture.git("app", &add);
    fixture.fill("app/target/submodule/file", 64);
    fixture.write("app/target/gone/.git", "gitdir: /nowhere\n");
    fixture.fill("app/target/gone/file", 128);
    fixture.repository("home/.cargo/git/db/library", STRANGER);
    let worktree = fixture.path("app/target/cached").display().to_string();
    fixture.git("home/.cargo/git/db/library", &["worktree", "add", "--quiet", "-b", "side", &worktree]);
    fixture.fill("app/target/cached/file", 256);

    fixture.cargo_target("loose/target", 1);
    fixture.repository("loose/target/other", STRANGER);
    fixture.fill("loose/target/other/file", 2);

    let found = fixture.scan();
    assert_eq!(found.projects(), ["app", "app/target/own", "library"]);
    assert_eq!(
        found.sizes("app"),
        [
            &format!("worktree:app: {}", 16 + 32 + 64 + 128 + 256),
            "build:Rust:app: 1",
            "worktree:app/target/side: 2",
            "build:Rust:app/target/side: 4"
        ]
    );
    assert_eq!(found.sizes("app/target/own"), ["worktree:app/target/own: 8"]);
    assert_eq!(found.everything_else(), 1 + 2);
}

/// Git would write the index, run filters and hooks, and download what a partial clone left out.
#[test]
fn scanning_changes_nothing_and_runs_nothing() {
    let fixture = Fixture::new();
    fixture.repository("app", OWNER);
    fixture.git("app", &["worktree", "add", "--quiet", "-b", "side", "../home/.data/side"]);
    fixture.cargo_target("app/target", 1);
    fixture.repository("home/.data/plugin", STRANGER);
    fixture.write("home/.data/plugin/.gitattributes", "* filter=loud\n");
    let run = |what: &str| format!("touch {} && cat", fixture.path(what).display());
    for (setting, value) in [
        ("remote.origin.url", "https://example.com/plugin.git"),
        ("filter.loud.clean", &run("ran-clean")),
        ("filter.loud.process", &run("ran-process")),
        ("filter.loud.required", "true"),
        ("core.fsmonitor", &run("ran-monitor")),
    ] {
        fixture.git("home/.data/plugin", &["config", setting, value]);
    }
    fixture.repository("home/.data/split", STRANGER);
    fixture.git("home/.data/split", &["remote", "add", "origin", "https://example.com/split.git"]);
    fixture.git("home/.data/split", &["update-index", "--split-index"]);
    // To read a sparse index, Git writes the folders it leaves out. It does so too when it is only told to
    // make one.
    for (name, kind) in [("sparse", "--sparse-index"), ("not-sparse-yet", "--no-sparse-index")] {
        let folder = format!("home/.data/{name}");
        fixture.downloaded_repository(&folder);
        for file in ["in/one", "out/one", "out/deep/two"] {
            fixture.write(&format!("{folder}/{file}"), "first\n");
        }
        fixture.git(&folder, &["add", "--all"]);
        fixture.git(&folder, &["commit", "--quiet", "--message=second"]);
        fixture.git(&folder, &["sparse-checkout", "set", "--cone", kind, "in"]);
        fixture.git(&folder, &["config", "--worktree", "index.sparse", "true"]);
        fixture.write(&format!("{folder}/out/new"), "");
        fixture.repository(&format!("{folder}/in/nested"), STRANGER);
    }
    // The same content with a new time makes Git read the file again.
    fixture.write("home/.data/plugin/tracked", "first\n");

    let before = fixture.state();
    let found = fixture.scan();
    assert_eq!(found.projects(), ["app"]);
    let after = fixture.state();
    let differences =
        after.iter().filter(|file| !before.contains(file)).chain(before.iter().filter(|file| !after.contains(file)));
    assert_eq!(differences.collect::<Vec<_>>(), [""; 0]);
    let warned = |name: &str| found.scan.warnings.iter().any(|warning| warning.path == Some(fixture.path(name)));
    let are_warned = ["split", "sparse", "not-sparse-yet"].map(|name| warned(&format!("home/.data/{name}")));
    assert_eq!(are_warned, [true, true, false]);
    assert!(found.scan.sizes().iter().sum::<u64>() >= MIB);
}
