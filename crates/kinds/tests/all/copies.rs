//! What is a copy of a repository or a worktree on this disk (50).

use std::fs;

use crate::fixture::{Fixture, OWNER};

#[test]
fn a_copied_repository_does_not_take_the_worktrees_of_the_original() {
    let fixture = Fixture::new();
    fixture.repository("original", OWNER);
    fixture.git("original", &["worktree", "add", "--quiet", "-b", "side", "../side"]);
    fixture.fill("side/file", 1);
    fixture.repository("copy", OWNER);
    fs::create_dir_all(fixture.path("copy/.git/worktrees/side")).unwrap();
    for file in ["HEAD", "commondir", "gitdir"] {
        let name = format!(".git/worktrees/side/{file}");
        fs::copy(fixture.path("original").join(&name), fixture.path("copy").join(&name)).unwrap();
    }

    let found = fixture.scan();
    assert_eq!(found.sizes("original"), ["worktree:side: 1"]);
    assert_eq!(found.sizes("copy"), [""; 0]);
}

/// Trap 2. Its `.git` file still leads to the project, and Git only knows the original.
#[test]
fn a_copied_worktree_is_not_part_of_the_project_and_a_moved_one_is() {
    let fixture = Fixture::new();
    fixture.repository("app", OWNER);
    for name in ["kept", "moved"] {
        fixture.git("app", &["worktree", "add", "--quiet", "-b", name, &format!("../{name}")]);
    }
    fixture.fill("kept/file", 1);
    fixture.fill("moved/file", 2);
    fixture.fill("copy/file", 4);
    fs::copy(fixture.path("kept/.git"), fixture.path("copy/.git")).unwrap();
    fs::rename(fixture.path("moved"), fixture.path("elsewhere")).unwrap();
    // The old place can have something else now.
    fixture.repository("moved", OWNER);

    let found = fixture.scan();
    assert_eq!(found.sizes("app"), ["worktree:elsewhere: 2", "worktree:kept: 1"]);
    assert_eq!(found.everything_else(), 4);
}

/// Decision 50.
#[test]
fn a_repository_with_a_backup_on_this_disk_is_no_copy() {
    let fixture = Fixture::new();
    fixture.repository("home/.data/app", OWNER);
    fixture.git("", &["init", "--quiet", "--bare", "home/.data/backup.git"]);
    let backup = fixture.path("home/.data/backup.git").display().to_string();
    fixture.git("home/.data/app", &["remote", "add", "backup", &backup]);
    assert_eq!(fixture.scan().projects(), ["home/.data/app"]);
    fixture.git("home/.data/app", &["push", "--quiet", "backup", "main"]);
    assert!(fixture.scan().projects().contains(&"home/.data/app".to_owned()));
    // Whatever it is called, this repository was made here.
    fixture.git("home/.data/app", &["remote", "rename", "backup", "origin"]);
    assert!(fixture.scan().projects().contains(&"home/.data/app".to_owned()));
}

/// Decision 50. Git can also be told to use another address than the one that is written down.
#[test]
fn a_copy_is_known_by_where_git_fetches_from() {
    let fixture = Fixture::new();
    fixture.repository("app", OWNER);
    let original = fixture.path("app").display().to_string();
    let network = "https://example.com/app.git";
    // Without a log that starts with how they came to be.
    for (name, remotes) in [
        ("redirected", [("origin", network), ("second", network)]),
        ("with-backup", [("backup", original.as_str()), ("second", original.as_str())]),
        ("only-here", [("origin", original.as_str()), ("second", original.as_str())]),
    ] {
        let folder = format!("home/.data/{name}");
        fixture.repository(&folder, OWNER);
        for (remote, url) in remotes {
            fixture.git(&folder, &["remote", "add", remote, url]);
        }
        fixture.git(&folder, &["config", &format!("url.{original}.insteadOf"), network]);
        fs::remove_file(fixture.path(&folder).join(".git/logs/HEAD")).unwrap();
    }
    fixture.repository("home/.data/published", OWNER);
    fixture.git("home/.data/published", &["remote", "add", "origin", &original]);
    fixture.git("home/.data/published", &["remote", "set-url", "--push", "origin", "https://example.com/other.git"]);
    fs::remove_file(fixture.path("home/.data/published/.git/logs/HEAD")).unwrap();
    assert_eq!(fixture.scan().projects(), ["app", "home/.data/published", "home/.data/with-backup"]);
}

/// Decision 50. The other disk can be a drive with a backup.
#[cfg(target_os = "linux")]
#[test]
fn a_clone_of_a_repository_on_another_disk_is_no_copy() {
    let fixture = Fixture::new();
    let other = tempfile::tempdir_in("/dev/shm").unwrap();
    fixture.repository("home/.data/app", OWNER);
    let original = other.path().join("a b").display().to_string();
    fixture.git("", &["init", "--quiet", "--bare", &original]);
    fixture.git("home/.data/app", &["push", "--quiet", &original, "main"]);
    fs::remove_dir_all(fixture.path("home/.data/app")).unwrap();
    let address = format!("file://localhost{}/a%20b", other.path().display());
    fixture.git("", &["clone", "--quiet", "--branch=main", &address, "home/.data/app"]);
    assert_eq!(fixture.scan().projects(), ["home/.data/app"]);
    drop(other);
    assert_eq!(fixture.scan().projects(), [""; 0]);
    // It was published later.
    fixture.git("home/.data/app", &["remote", "add", "public", "https://example.com/app.git"]);
    assert_eq!(fixture.scan().projects(), ["home/.data/app"]);
}

/// Decision 50. The checkout is on this disk, and its history isn't.
#[cfg(target_os = "linux")]
#[test]
fn a_checkout_is_on_the_disk_where_its_files_are() {
    let fixture = Fixture::new();
    let other = tempfile::tempdir_in("/dev/shm").unwrap();
    let history = other.path().join("history").display().to_string();
    fixture.write("home/.data/app/file", "");
    fixture.git("home/.data/app", &["init", "--quiet", &format!("--separate-git-dir={history}")]);
    fixture.repository("home/.data/app", OWNER);
    fixture.git("home/.data/app", &["remote", "add", "origin", &other.path().display().to_string()]);
    fs::remove_file(other.path().join("history/logs/HEAD")).unwrap();
    assert_eq!(fixture.scan().projects().len(), 1);
}

/// Decision 50. It has no row of its own, also when it has more than the original or outlives it.
#[test]
fn a_clone_of_a_repository_on_this_disk_is_a_copy() {
    let fixture = Fixture::new();
    fixture.repository("app", OWNER);
    fixture.git("", &["clone", "--quiet", "app", "home/.data/clone"]);
    fixture.write("home/.data/clone/tracked", "second\n");
    let author = ["-c", "user.name=Someone", "-c", &format!("user.email={OWNER}")];
    fixture.git("home/.data/clone", &[&author[..], &["commit", "--quiet", "--all", "--message=second"]].concat());
    fixture.fill("home/.data/clone/file", 1);
    let found = fixture.scan();
    assert_eq!((found.projects(), found.everything_else()), (vec!["app".to_owned()], 1));
    fixture.git("home/.data/clone", &["remote", "rename", "origin", "mirror"]);
    assert_eq!(fixture.scan().projects(), ["app"]);
    fs::remove_dir_all(fixture.path("app")).unwrap();
    assert_eq!(fixture.scan().projects(), [""; 0]);
}

/// The copy says that it belongs to a repository, which knows only the original.
#[test]
fn build_output_in_a_copy_of_a_worktree_is_not_the_projects() {
    let fixture = Fixture::new();
    fixture.repository("app", OWNER);
    fixture.git("app", &["worktree", "add", "--quiet", "-b", "side", "../side"]);
    let link = fs::read_to_string(fixture.path("side/.git")).unwrap();
    fixture.write("app/copy/.git", &link);
    fixture.fill("app/copy/file", 1);
    fixture.cargo_target("app/copy/target", 2);
    fixture.cargo_target("app/target", 4);
    assert_eq!(fixture.scan().sizes("app"), ["worktree:app: 3", "build:Rust:app: 4"]);
}
