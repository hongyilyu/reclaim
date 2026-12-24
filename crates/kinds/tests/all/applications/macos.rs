//! Applications on macOS.

use super::{BINARY, information};
use crate::fixture::{Fixture, OWNER};

#[test]
fn a_bundle_owns_the_folders_with_its_identifier() {
    let fixture = Fixture::new();
    let bundles = [
        ("home/Applications/Editor.app", information("com.example.editor")),
        ("System/Applications/Tools/Viewer.app", BINARY.to_vec()),
    ];
    for (bundle, information) in &bundles {
        fixture.bundle(bundle, information, 1);
    }
    for identifier in ["com.example.editor", "com.example.viewer"] {
        for (place, mib) in [("Application Support", 2), ("Containers", 4), ("Caches", 8)] {
            fixture.fill(&format!("home/Library/{place}/{identifier}/file"), mib);
        }
        fixture.fill(&format!("home/Library/Preferences/{identifier}.plist"), 16);
    }
    for similar in ["Application Support/Editor", "Caches/com.example.editor.helper", "Caches/com.example"] {
        fixture.fill(&format!("home/Library/{similar}/file"), 1);
    }
    let found = fixture.on_macos();
    assert_eq!(found.applications(), ["System/Applications/Tools/Viewer.app", "home/Applications/Editor.app"]);
    for bundle in found.applications() {
        assert_eq!(found.sizes(&bundle), ["program:itself: 1", "data:identifier: 22", "cache:identifier: 8"]);
    }
    let data = "Data, named by its bundle identifier";
    assert_eq!(
        found.names("home/Applications/Editor.app"),
        ["Editor", "Program", data, "Cache, named by its bundle identifier"]
    );
    assert_eq!(found.everything_else(), 3);
}

#[test]
fn a_bundle_without_a_usable_identifier_has_only_its_program() {
    let fixture = Fixture::new();
    let broken: [(&str, &[u8]); 5] = [
        ("Damaged", b"bplist00 and then nothing"),
        ("Empty", b""),
        ("None", b"<plist version=\"1.0\"><dict/></plist>"),
        ("Nameless", &information("")),
        ("Outside", &information("../../documents")),
    ];
    for (name, information) in broken {
        fixture.bundle(&format!("home/Applications/{name}.app"), information, 1);
    }
    fixture.fill("home/Library/Caches/file", 1);
    fixture.fill("home/documents/file", 1);
    fixture.fill("home/Applications/file.app", 1);
    let found = fixture.on_macos();
    assert_eq!(found.applications().len(), broken.len());
    for bundle in found.applications() {
        assert_eq!(found.sizes(&bundle), ["program:itself: 1"]);
    }
    assert_eq!(found.everything_else(), 3);
}

/// Its space counts for where it is, as for a program on Linux (76).
#[test]
fn a_bundle_in_a_checkout_or_behind_a_link_is_listed() {
    let fixture = Fixture::new();
    fixture.repository("dev/tools", OWNER);
    fixture.bundle("dev/tools/Editor.app", &information("com.example.editor"), 1);
    fixture.link("home/Applications/Editor.app", "dev/tools/Editor.app");
    fixture.bundle("elsewhere/2.0/Viewer.app", &information("com.example.viewer"), 2);
    fixture.link("Applications/Viewer.app", "elsewhere/2.0/Viewer.app");
    for identifier in ["com.example.editor", "com.example.viewer"] {
        fixture.fill(&format!("home/Library/Caches/{identifier}/file"), 4);
    }
    let found = fixture.on_macos();
    assert_eq!(found.applications(), ["Applications/Viewer.app", "home/Applications/Editor.app"]);
    for bundle in found.applications() {
        assert_eq!(found.sizes(&bundle), ["cache:identifier: 4"]);
        assert!(found.names(&bundle)[1].starts_with("Program, without a size of its own: "));
    }
    assert_eq!(found.sizes("dev/tools"), ["worktree:dev/tools: 1"]);
    assert_eq!(found.everything_else(), 2);
}

#[test]
fn a_link_to_a_bundle_in_another_applications_folder_is_no_second_application() {
    for (bundle, link) in [("Applications", "home/Applications"), ("home/Applications", "Applications")] {
        let fixture = Fixture::new();
        let bundle = format!("{bundle}/Editor.app");
        fixture.bundle(&bundle, &information("com.example.editor"), 1);
        fixture.link(&format!("{link}/Editor.app"), &bundle);
        fixture.fill("home/Library/Caches/com.example.editor/file", 2);
        let found = fixture.on_macos();
        assert_eq!(found.applications(), [bundle.as_str()]);
        assert_eq!(found.sizes(&bundle), ["program:itself: 1", "cache:identifier: 2"]);
    }
}

/// The user can have made that folder for anything.
#[test]
fn a_bundle_in_a_linked_folder_is_listed() {
    for link in ["Applications/Work", "Applications", "home/Applications", "System/Applications"] {
        let fixture = Fixture::new();
        fixture.bundle("home/builds/Editor.app", &information("com.example.editor"), 1);
        fixture.link(link, "home/builds");
        fixture.fill("home/Library/Caches/com.example.editor/file", 2);
        assert_eq!(fixture.on_macos().sizes(&format!("{link}/Editor.app")), ["cache:identifier: 2"], "{link}");
    }
}

#[test]
fn a_folder_behind_a_link_is_not_matched() {
    let fixture = Fixture::new();
    fixture.bundle("Applications/Editor.app", &information("com.example.editor"), 1);
    fixture.fill("home/documents/com.example.editor/file", 2);
    fixture.link("home/Library/Application Support", "home/documents");
    assert_eq!(fixture.on_macos().sizes("Applications/Editor.app"), ["program:itself: 1"]);
}

/// It is only a name, and another application can keep its data under that.
#[test]
fn an_identifier_without_a_dot_is_no_evidence() {
    let fixture = Fixture::new();
    fixture.bundle("Applications/Code.app", &information("Code"), 1);
    fixture.fill("home/Library/Application Support/Code/file", 2);
    assert_eq!(fixture.on_macos().sizes("Applications/Code.app"), ["program:itself: 1"]);
}

#[test]
fn steam_owns_its_games_on_macos() {
    let fixture = Fixture::new();
    fixture.bundle("Applications/Steam.app", &information("com.valvesoftware.steam"), 1);
    fixture.fill("home/Library/Application Support/Steam/file", 2);
    assert_eq!(fixture.on_macos().sizes("Applications/Steam.app"), ["program:itself: 1", "data:known: 2"]);
}

/// Every application run from Electron's own bundle has this one.
#[test]
fn an_identifier_that_many_applications_have_is_no_evidence() {
    let fixture = Fixture::new();
    fixture.bundle("Applications/Electron.app", &information("com.github.Electron"), 1);
    fixture.fill("home/Library/Caches/com.github.Electron/file", 2);
    assert_eq!(fixture.on_macos().sizes("Applications/Electron.app"), ["program:itself: 1"]);
}

#[test]
fn two_bundles_with_one_identifier_leave_the_data_to_nobody() {
    let fixture = Fixture::new();
    for name in ["Editor", "Editor Preview"] {
        fixture.bundle(&format!("home/Applications/{name}.app"), &information("com.example.editor"), 1);
    }
    fixture.link("Applications/Editor.app", "home/Applications/Editor.app");
    fixture.fill("home/Library/Caches/com.example.editor/file", 2);
    let found = fixture.on_macos();
    assert_eq!(found.applications(), ["home/Applications/Editor Preview.app", "home/Applications/Editor.app"]);
    assert_eq!(found.sizes("home/Applications/Editor.app"), ["program:itself: 1"]);
    assert_eq!(found.everything_else(), 2);
}
