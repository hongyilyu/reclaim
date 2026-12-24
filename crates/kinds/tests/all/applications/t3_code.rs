//! T3 Code, which keeps the user's work in its own folder.

use super::information;
use crate::fixture::{Fixture, OWNER};

/// 4c and 11. The scratch folders have to stay rows of their own.
#[test]
fn t3_code_owns_neither_worktrees_nor_scratch_folders() {
    let fixture = Fixture::on_disk();
    fixture.program("home/.local/bin/t3", 1);
    fixture.program("home/.t3/runtime/versions/1/t3", 1);
    fixture.fill("home/.t3/runtime/versions/1/library", 2);
    fixture.service("t3code", "%h/.t3/runtime/versions/1/t3 serve");
    for (folder, mib) in [("userdata", 4), ("caches/npm", 8), ("tools/one", 16), ("rest", 32), ("ssh-launch", 1)] {
        fixture.fill(&format!("home/.t3/{folder}/file"), mib);
    }
    fixture.fill("home/.cache/t3code/file", 64);
    fixture.fill_large("home/.t3/scratch/first conversation");
    fixture.fill_large("home/.t3/scratch/second conversation");
    fixture.repository("dev/app", OWNER);
    fixture.git("dev/app", &["worktree", "add", "--quiet", "-b", "side", "../../home/.t3/worktrees/app/side"]);
    fixture.fill("home/.t3/worktrees/app/side/file", 2);

    let found = fixture.on_linux();
    assert_eq!(found.applications(), ["t3"]);
    assert_eq!(found.names("t3")[0], "T3 Code");
    assert!(found.names("t3")[1].starts_with("Program, without a size of its own: "));
    assert_eq!(found.sizes("t3"), ["program:itself: 1", "program:known: 19", "data:known: 5", "cache:known: 72"]);
    assert_eq!(found.sizes("dev/app"), ["worktree:home/.t3/worktrees/app/side: 2"]);
    assert_eq!(found.large_folders(), ["home/.t3/scratch/first conversation", "home/.t3/scratch/second conversation"]);
    assert_eq!(found.everything_else(), 32);
}

/// It can have two programs, and is still one application.
#[test]
fn t3_code_for_the_desktop_is_the_same_application() {
    let fixture = Fixture::new();
    fixture.program("opt/T3 Code/t3code", 1);
    fixture.entry("t3code", &format!("Name=T3 Code\nExec=\"{}\" %U", fixture.path("opt/T3 Code/t3code").display()));
    fixture.fill("home/.t3/userdata/file", 2);
    fixture.fill("home/.config/t3code-v2/file", 4);
    fixture.fill("home/.cache/t3code/file", 8);
    let found = fixture.on_linux();
    assert_eq!(found.applications(), ["t3"]);
    assert_eq!(found.sizes("t3"), ["program:installed: 1", "data:known: 6", "cache:known: 8"]);
    fixture.program("home/.local/bin/t3", 1);
    let found = fixture.on_linux();
    assert_eq!(found.applications(), ["t3"]);
    assert_eq!(found.sizes("t3"), ["program:itself: 1", "program:installed: 1", "data:known: 6", "cache:known: 8"]);
}

/// Its command is installed separately, and can be anywhere.
#[test]
fn t3_code_can_have_only_its_service() {
    let fixture = Fixture::new();
    fixture.program("home/.t3/runtime/versions/1/t3", 1);
    fixture.service("t3code", "%h/.t3/runtime/versions/1/t3 serve");
    fixture.fill("home/.t3/userdata/file", 2);
    assert_eq!(fixture.on_linux().sizes("t3"), ["program:known: 1", "data:known: 2"]);
}

#[test]
fn t3_code_on_macos_owns_the_same_folders() {
    let fixture = Fixture::new();
    fixture.bundle("home/Applications/T3 Code.app", &information("com.t3tools.t3code"), 1);
    fixture.fill("home/.t3/userdata/file", 2);
    fixture.fill("home/.t3/scratch/conversation/file", 4);
    fixture.fill("home/Library/Caches/com.t3tools.t3code/file", 8);
    fixture.fill("home/Library/Application Support/t3code-v2/file", 16);
    let found = fixture.on_macos();
    let bundle = "home/Applications/T3 Code.app";
    assert_eq!(found.sizes(bundle), ["program:itself: 1", "data:known: 18", "cache:identifier: 8"]);
    assert_eq!(found.everything_else(), 4);
}

/// The application would get the worktrees and scratch folders too.
#[test]
fn an_application_with_a_window_named_t3_does_not_get_the_folder() {
    let fixture = Fixture::new();
    fixture.program("home/.t3/runtime/versions/1/t3", 1);
    fixture.service("t3code", "%h/.t3/runtime/versions/1/t3 serve");
    fixture.program("home/bin/pad", 0);
    fixture.entry("pad", "Exec=pad\nStartupWMClass=t3");
    fixture.fill("home/.t3/scratch/conversation/file", 2);
    fixture.fill("home/.t3/userdata/file", 4);
    let found = fixture.on_linux();
    assert_eq!(found.applications(), ["t3"]);
    assert_eq!(found.sizes("t3"), ["program:known: 1", "data:known: 4"]);
    assert_eq!(found.everything_else(), 2);
}

/// Then no program is called `t3`, and the folder is still T3 Code's.
#[test]
fn an_application_with_a_window_named_t3_does_not_get_the_folder_of_the_desktop_application() {
    let fixture = Fixture::new();
    fixture.program("opt/T3 Code/t3code", 0);
    let program = fixture.path("opt/T3 Code/t3code").display().to_string();
    fixture.entry("t3code", &format!("Name=T3 Code\nExec=\"{program}\" %U"));
    fixture.program("home/bin/pad", 0);
    fixture.entry("pad", "Exec=pad\nStartupWMClass=t3");
    fixture.fill("home/.t3/scratch/conversation/file", 1);
    fixture.fill("home/.t3/userdata/file", 2);
    let found = fixture.on_linux();
    assert_eq!(found.applications(), ["t3"]);
    assert_eq!(found.everything_else(), 1);
}

/// The folder is in the table, so no name leads another application there.
#[test]
fn a_script_named_like_a_folder_in_the_table_is_no_application() {
    let fixture = Fixture::new();
    fixture.program("home/bin/t3code-v2", 0);
    fixture.fill("home/.config/t3code-v2/file", 1);
    assert_eq!(fixture.on_linux().applications(), [""; 0]);
    fixture.program("home/bin/t3", 0);
    fixture.fill("home/.t3/userdata/file", 2);
    let found = fixture.on_linux();
    assert_eq!(found.applications(), ["t3"]);
    assert_eq!(found.sizes("t3"), ["data:known: 3"]);
}

/// It can have been removed, and the worktrees and scratch folders are still there.
#[test]
fn an_application_with_a_window_named_t3_does_not_get_a_folder_that_was_left_behind() {
    let fixture = Fixture::new();
    fixture.program("home/bin/pad", 0);
    fixture.entry("pad", "Exec=pad\nStartupWMClass=t3");
    fixture.fill("home/.t3/scratch/conversation/file", 1);
    assert_eq!(fixture.on_linux().applications(), [""; 0]);
}
