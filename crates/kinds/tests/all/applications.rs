//! Applications, and why each folder belongs to one. Both systems are tested on both, and the fixture is
//! their root, so nothing installed on this machine counts.

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
};

use reclaim_core::{Finding, text};
use reclaim_kinds::ALL;

use crate::fixture::{Fixture, Found, OWNER, STRANGER};

impl Fixture {
    fn program(&self, path: &str, mib: u64) {
        self.fill(path, mib);
        fs::set_permissions(self.path(path), fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn link(&self, path: &str, target: &str) {
        fs::create_dir_all(self.path(path).parent().unwrap()).unwrap();
        symlink(self.path(target), self.path(path)).unwrap();
    }

    fn entry(&self, id: &str, lines: &str) {
        self.write(
            &format!("home/.local/share/applications/{id}.desktop"),
            &format!("[Desktop Entry]\nType=Application\n{lines}\n"),
        );
    }

    fn service(&self, name: &str, command: &str) {
        let text = format!("[Unit]\nDescription=Something\n\n[Service]\nType=simple\nExecStart={command}\n");
        self.write(&format!("home/.config/systemd/user/{name}.service"), &text);
    }

    fn bundle(&self, path: &str, information: &[u8], mib: u64) {
        self.fill(&format!("{path}/Contents/MacOS/program"), mib);
        fs::write(self.path(&format!("{path}/Contents/Info.plist")), information).unwrap();
    }
}

impl Found {
    fn applications(&self) -> Vec<String> {
        self.units("Applications")
    }

    fn names(&self, unit: &str) -> Vec<&str> {
        let unit = self.unit(unit);
        [&unit.unit.name].into_iter().chain(unit.unit.parts.iter().map(|part| &part.name)).map(String::as_str).collect()
    }
}

/// Text and binary, as macOS writes them. The binary one is from Python's `plistlib`.
const TEXT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleName</key>
	<string>Something else</string>
	<key>CFBundleIdentifier</key>
	<string>IDENTIFIER</string>
	<key>LSEnvironment</key>
	<dict/>
</dict>
</plist>
"#;
const BINARY: &[u8] =
    b"bplist00\xd3\x01\x02\x03\x04\x05\x06_\x10\x12CFBundleIdentifier\x5cCFBundleName]LSEnvironment_\x10\
      \x12com.example.viewer^Something else\xd0\x08\x0f$1?Tc\0\0\0\0\0\0\x01\x01\0\0\0\0\0\0\0\x07\0\0\0\0\
      \0\0\0\0\0\0\0\0\0\0\0d";

fn information(identifier: &str) -> Vec<u8> {
    TEXT.replace("IDENTIFIER", identifier).into_bytes()
}

/// This one looks at the real system too, so the name is one that no system has.
#[test]
fn the_kind_for_this_system_is_registered() {
    let fixture = Fixture::new();
    fixture.program("home/.local/bin/a-made-up-editor", 1);
    fixture.fill("home/.config/a-made-up-editor/file", 1);
    fixture.bundle("home/Applications/Editor.app", &information("com.example.editor"), 1);
    let expected = if cfg!(target_os = "macos") { "home/Applications/Editor.app" } else { "a-made-up-editor" };
    assert_eq!(fixture.scan_folder("", ALL).applications(), [expected]);
}

#[test]
fn a_folder_named_like_the_program_is_its_own() {
    let fixture = Fixture::new();
    fixture.program("home/.local/bin/editor", 1);
    let places = [".local/share/editor", ".config/editor", ".local/state/editor", ".editor", ".cache/editor"];
    for (place, mib) in places.iter().zip([2, 4, 8, 16, 32]) {
        fixture.fill(&format!("home/{place}/file"), mib);
    }
    let found = fixture.on_linux();
    assert_eq!(found.applications(), ["editor"]);
    assert_eq!(found.sizes("editor"), ["program:itself: 1", "data:program-name: 30", "cache:program-name: 32"]);
    assert_eq!(
        found.names("editor"),
        ["editor", "Program", "Data, named like the program", "Cache, named like the program"]
    );
    assert_eq!(found.part("editor", "cache:program-name").finding, Some(Finding::GrowsBack));
    assert_eq!(found.part("editor", "data:program-name").finding, None);
    assert_eq!(found.everything_else(), 0);
}

/// On a file system that ignores case, some of these folders are the same.
#[cfg(target_os = "linux")]
#[test]
fn a_folder_named_in_the_desktop_entry_belongs_to_its_program() {
    let fixture = Fixture::new();
    for (program, id, more) in [
        ("home/bin/Editor", "editor", ""),
        ("usr/bin/mailer", "org.example.Mailer", "Name=Post\nStartupWMClass=PostWindow"),
        ("home/bin/music player", "music player", "StartupWMClass=Music"),
        ("usr/local/bin/org.example.code", "org.example.code", ""),
    ] {
        fixture.program(program, 1);
        let program = program.rsplit('/').next().unwrap();
        let entry = format!("Exec=\"{program}\" --open %U\n{more}\n[Desktop Action new]\nName=New\nExec=other");
        fixture.entry(id, &entry);
    }
    // The system's own entry comes second.
    fixture.write(
        "usr/share/applications/com.example.mailer.desktop",
        "[Desktop Entry]\nExec=mailer\nName=Old Post\nStartupWMClass=OldWindow\n",
    );
    fixture.fill("home/.config/editor/file", 2);
    fixture.fill("home/.config/Post/file", 4);
    fixture.fill("home/.cache/PostWindow/file", 8);
    fixture.fill("home/.local/share/org.example.Mailer/file", 16);
    fixture.fill("home/.cache/OldWindow/file", 128);
    fixture.fill("home/.Music/file", 32);
    fixture.fill("home/.config/New/file", 64);
    fixture.fill("home/.local/state/org.example.code/file", 2);
    fixture.write(
        "usr/local/share/applications/mailer.desktop",
        "[Desktop Entry]\nExec=mailer\nStartupWMClass=NewWindow\n",
    );
    fixture.fill("home/.cache/NewWindow/file", 1);

    let found = fixture.on_linux();
    assert_eq!(found.applications(), ["editor", "music player", "org.example.Mailer", "org.example.code"]);
    assert_eq!(found.sizes("editor"), ["program:itself: 1", "data:entry-name: 2"]);
    assert_eq!(
        found.sizes("org.example.Mailer"),
        ["program:itself: 1", "data:entry-name: 16", "cache:entry-name: 137"]
    );
    assert_eq!(found.sizes("music player"), ["program:itself: 1", "data:entry-name: 32"]);
    let data = "Data, named in its desktop entry";
    assert_eq!(found.names("org.example.Mailer"), ["Post", "Program", data, "Cache, named in its desktop entry"]);
    // `Name` is what the user sees, and many applications can have the same one.
    assert_eq!(found.everything_else(), 64 + 4);
}

/// Often the other one is a newer version of the same program. It can also be something else, and
/// nothing here can tell.
#[test]
fn a_name_that_two_programs_have_is_no_evidence() {
    // Where the user, the system and other package managers put programs.
    let others = [
        "home/bin",
        "usr/bin",
        "usr/local/bin",
        "home/.cargo/bin",
        "home/go/bin",
        "home/.nix-profile/bin",
        "snap/bin",
        "home/linuxbrew/.linuxbrew/bin",
    ];
    for other in others {
        let fixture = Fixture::new();
        fixture.program("home/.local/bin/commander", 1);
        fixture.fill("home/.commander/file", 2);
        fixture.entry("org.example.commander", "Exec=commander\nStartupWMClass=OnlyThisOne");
        fixture.fill("home/.config/OnlyThisOne/file", 4);
        fixture.program(&format!("{other}/commander"), 8);
        let found = fixture.on_linux();
        assert_eq!(found.sizes("org.example.commander"), ["program:itself: 1", "data:entry-name: 4"], "{other}");

        // The same program under two paths is no other one.
        fs::remove_file(fixture.path("home/.local/bin/commander")).unwrap();
        fixture.link("home/.local/bin/commander", &format!("{other}/commander"));
        let data = |size: &String| size.starts_with("data:");
        let sizes = fixture.on_linux().sizes("org.example.commander");
        assert_eq!(sizes.into_iter().filter(data).collect::<Vec<_>>(), ["data:program-name: 2", "data:entry-name: 4"]);
    }
}

#[test]
fn two_programs_with_one_name_are_two_applications() {
    let fixture = Fixture::new();
    for (maker, mib) in [("alpha", 1), ("beta", 2)] {
        let program = format!("home/apps/{maker}/viewer");
        fixture.program(&program, 0);
        let entry = format!("Name=Viewer by {maker}\nExec={}", fixture.path(&program).display());
        fixture.entry(&format!("org.{maker}.viewer"), &entry);
        fixture.fill(&format!("home/.config/org.{maker}.viewer/file"), mib);
    }
    fixture.fill("home/.config/viewer/file", 4);
    let found = fixture.on_linux();
    assert_eq!(found.applications(), ["org.alpha.viewer", "org.beta.viewer"]);
    assert_eq!(found.sizes("org.alpha.viewer"), ["data:entry-name: 1"]);
    assert_eq!(found.sizes("org.beta.viewer"), ["data:entry-name: 2"]);
    assert_eq!(found.names("org.beta.viewer")[0], "Viewer by beta");
    assert_eq!(found.everything_else(), 4);
}

#[test]
fn a_service_and_an_entry_can_start_two_programs_with_one_name() {
    let fixture = Fixture::new();
    for program in ["home/projects/site/server", "home/apps/database/server"] {
        fixture.program(program, 1);
    }
    fixture.service("server", "%h/projects/site/server");
    let program = fixture.path("home/apps/database/server").display().to_string();
    fixture.entry("org.example.server", &format!("Name=Database\nExec={program}"));
    fixture.fill("home/.server/file", 2);
    let found = fixture.on_linux();
    assert_eq!(found.applications(), [""; 0]);
    assert_eq!(found.everything_else(), 4);
}

/// Its entry can start one, and its command another.
#[test]
fn two_programs_with_one_name_in_one_package_are_one_application() {
    let fixture = Fixture::new();
    fixture.program("usr/share/code/code", 1);
    fixture.program("usr/share/code/bin/code", 1);
    fixture.link("usr/bin/code", "usr/share/code/bin/code");
    fixture.link("home/.local/bin/code", "usr/share/code/bin/code");
    let program = fixture.path("usr/share/code/code").display().to_string();
    fixture.entry("code", &format!("Name=The Code Editor\nStartupWMClass=CodeWindow\nExec={program} %F"));
    fixture.fill("home/.cache/CodeWindow/file", 8);
    fixture.fill("home/.code/file", 4);
    let found = fixture.on_linux();
    assert_eq!(found.sizes("code"), ["program:installed: 2", "data:program-name: 4", "cache:entry-name: 8"]);
    assert_eq!(found.names("code")[0], "The Code Editor");
}

#[test]
fn a_name_in_an_entry_can_be_that_of_another_program() {
    let fixture = Fixture::new();
    fixture.program("home/bin/pager", 1);
    fixture.entry("pager", "Exec=pager\nStartupWMClass=less");
    fixture.program("usr/bin/less", 1);
    fixture.fill("home/.config/pager/file", 2);
    fixture.fill("home/.config/less/file", 4);
    let found = fixture.on_linux();
    assert_eq!(found.sizes("pager"), ["program:itself: 1", "data:program-name: 2"]);
}

/// The desktop only shows the first one, so the second says nothing.
#[test]
fn an_entry_of_the_user_replaces_that_of_the_system() {
    let fixture = Fixture::new();
    fixture.program("home/bin/editor", 1);
    fixture.entry("editor", "Exec=editor\nName=Mine");
    fixture.write("usr/share/applications/editor.desktop", "[Desktop Entry]\nExec=editor\nStartupWMClass=Old\n");
    fixture.fill("home/.config/editor/file", 2);
    fixture.fill("home/.config/Old/file", 4);
    let found = fixture.on_linux();
    assert_eq!(found.names("editor")[0], "Mine");
    assert_eq!(found.sizes("editor"), ["program:itself: 1", "data:program-name: 2"]);
}

#[test]
fn an_entry_can_be_called_like_what_its_command_links_to() {
    let fixture = Fixture::new();
    fixture.program("usr/bin/browser", 1);
    fixture.link("home/bin/browser-stable", "usr/bin/browser");
    fixture.entry("browser", "Exec=browser-stable %U");
    fixture.fill("home/.config/browser/file", 2);
    let found = fixture.on_linux();
    assert_eq!(found.sizes("browser"), ["program:itself: 1", "data:entry-name: 2"]);
}

/// Otherwise a browser would own what a web app keeps, and `env` the user's `.env`.
#[test]
fn an_entry_or_service_that_is_not_about_its_program_says_nothing() {
    let fixture = Fixture::new();
    for program in ["browser", "env", "launcher", "python", "bash"] {
        fixture.program(&format!("usr/bin/{program}"), 1);
        fixture.fill(&format!("home/.{program}/file"), 1);
    }
    fixture.entry("a-web-app", "Exec=browser --app=https://example.com\nName=Chat\nStartupWMClass=Chat");
    fixture.entry("browser", "Exec=browser %U\nName=The Browser");
    fixture.entry("painter", "Exec=env LANGUAGE=en painter");
    fixture.entry("A Game", "Exec=launcher run 7");
    // This ends like the name of an application, but it is the name of a script.
    fixture.entry("backup.bash", "Exec=bash /scripts/backup.bash\nName=Backup");
    fixture.service("bot", &format!("{} python bot.py", fixture.path("usr/bin/env").display()));
    fixture.service("server", &format!("{} -m server", fixture.path("usr/bin/python").display()));
    for (folder, mib) in [(".config/Chat", 4), (".cache/a-web-app", 8)] {
        fixture.fill(&format!("home/{folder}/file"), mib);
    }
    let found = fixture.on_linux();
    assert_eq!(found.applications(), ["browser"]);
    assert_eq!(found.sizes("browser"), ["program:itself: 1", "data:program-name: 1"]);
    assert_eq!(found.names("browser")[0], "The Browser");
    assert_eq!(found.everything_else(), 12 + 8);
}

#[test]
fn a_program_that_runs_as_a_user_service_is_an_application() {
    let mut fixture = Fixture::new();
    fixture.home = fixture.path("home of ada");
    for name in ["one", "two"] {
        fixture.program(&format!("usr/bin/{name}"), 1);
        fixture.fill(&format!("home of ada/.{name}/file"), 2);
    }
    let one = format!("[Service]\nExecStart=-{} --serve\n", fixture.path("usr/bin/one").display());
    fixture.write("home of ada/.config/systemd/user/one.service", &one);
    fixture.write("home of ada/.local/share/systemd/user/two.service", "[Service]\nExecStart=%h/../usr/bin/two\n");
    let found = fixture.on_linux();
    assert_eq!(found.applications(), ["one", "two"]);
    for name in ["one", "two"] {
        assert_eq!(found.sizes(name), ["program:itself: 1", "data:program-name: 2"]);
    }
}

#[test]
fn the_folder_a_program_is_installed_in_is_its_own() {
    let program = "home/.local/bin/viewer";
    let install = |fixture: &Fixture, folder: &str| {
        fixture.fill("home/.viewer/file", 4);
        fixture.program(&format!("{folder}/bin/viewer"), 1);
        fixture.fill(&format!("{folder}/lib/library"), 2);
        fixture.link(program, &format!("{folder}/bin/viewer"));
        fixture.path(&format!("{folder}/bin/viewer")).display().to_string()
    };
    for place in ["opt", "usr/lib", "usr/lib64", "usr/share", "usr/local/lib", "usr/local/share"] {
        let fixture = Fixture::new();
        let path = install(&fixture, &format!("{place}/viewer"));
        let found = fixture.on_linux();
        assert_eq!(found.sizes("viewer"), ["program:installed: 3", "data:program-name: 4"], "{place}");
        let listed = format!("Program, without a size of its own: {path}");
        assert_eq!(found.names("viewer")[1..3], [&listed, "Program, installed in a folder named like it"]);
    }
    // Someone made each of these, and can keep anything in it.
    for folder in ["home/apps/viewer", "home/bin/viewer", "data/viewer", "opt/company/viewer"] {
        let fixture = Fixture::new();
        let path = install(&fixture, folder);
        // Neither is a name for a folder in `/opt`. They would lead to all of it.
        for (id, name) in [("viewer", ".".to_owned()), ("z.example.viewer", text(&fixture.path("opt")))] {
            fixture.entry(id, &format!("Exec=viewer\nName={name}"));
        }
        let found = fixture.on_linux();
        assert_eq!(found.sizes("viewer"), ["data:program-name: 4"], "{folder}");
        assert_eq!(found.names("viewer")[1], format!("Program, without a size of its own: {path}"));
    }
}

/// Packages for the desktop do this, and some systems keep `/opt` somewhere else.
#[test]
fn a_program_can_be_installed_in_a_folder_named_in_its_entry() {
    let fixture = Fixture::new();
    fixture.program("var/opt/The Viewer/viewer", 1);
    fixture.link("opt", "var/opt");
    let program = fixture.path("opt/The Viewer/viewer").display().to_string();
    fixture.entry("viewer", &format!("Name=The Viewer\nExec=\"{program}\" %U"));
    fixture.fill("home/.viewer/file", 2);
    let found = fixture.on_linux();
    assert_eq!(found.sizes("viewer"), ["program:installed: 1", "data:program-name: 2"]);
}

/// The folder can also be a repository that is no project, as a tool leaves it that is installed with Git.
#[test]
fn a_program_in_a_folder_of_its_application_is_counted_with_the_folder() {
    let fixture = Fixture::new();
    fixture.repository("home/.local/share/finder", STRANGER);
    fixture.program("home/.local/share/finder/bin/finder", 1);
    fixture.link("home/.local/bin/finder", "home/.local/share/finder/bin/finder");
    let found = fixture.on_linux();
    assert_eq!(found.sizes("finder"), ["data:program-name: 1"]);
    let path = fixture.path("home/.local/share/finder/bin/finder");
    let program = format!("Program, without a size of its own: {}", path.display());
    assert_eq!(found.names("finder"), ["finder", &program, "Data, named like the program"]);
}

/// The scan leaves out what is on another disk, as the system is when the home folder has its own.
#[cfg(target_os = "linux")]
#[test]
fn a_program_on_another_disk_is_listed() {
    let fixture = Fixture::new();
    let system = tempfile::tempdir_in("/dev/shm").unwrap();
    let programs = ["usr/bin/editor", "opt/viewer/viewer"].map(|program| system.path().join(program));
    for program in &programs {
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(program, "program").unwrap();
        fs::set_permissions(program, fs::Permissions::from_mode(0o755)).unwrap();
    }
    for (name, program) in ["editor", "viewer"].iter().zip(&programs) {
        fixture.entry(name, &format!("Exec={}", program.display()));
        fixture.fill(&format!("home/.config/{name}/file"), 2);
    }
    let found = fixture.scan_with(&reclaim_kinds::applications::OnLinux { root: system.path().to_str().unwrap() });
    for (name, program) in ["editor", "viewer"].iter().zip(&programs) {
        let program = format!("Program, without a size of its own: {}", program.display());
        assert_eq!(found.names(name), [name, program.as_str(), "Data, named like the program"]);
    }
}

#[test]
fn a_home_folder_is_never_where_a_program_is_installed() {
    let mut fixture = Fixture::new();
    fixture.home = fixture.path("opt/ada");
    fixture.program("opt/ada/bin/ada", 1);
    fixture.fill("opt/ada/.ada/file", 2);
    fixture.fill("opt/ada/documents/file", 4);
    assert_eq!(fixture.on_linux().sizes("ada"), ["program:itself: 1", "data:program-name: 2"]);
}

/// Trap 19. Anyone can write a desktop entry, or give a file such a name.
#[test]
fn a_name_from_a_file_can_not_change_what_a_terminal_shows() {
    let fixture = Fixture::new();
    fixture.program("home/bin/editor", 1);
    fixture.entry("editor", "Exec=editor\nName=Ed\u{1b}[31mitor\u{202e}");
    fixture.program("home/bin/two\nlines", 1);
    fixture.program("home/bin/unnamed", 1);
    fixture.entry("unnamed", "Exec=unnamed\nName=");
    for name in ["editor", "two\nlines", "unnamed"] {
        fixture.fill(&format!("home/.config/{name}/file"), 1);
    }
    let found = fixture.on_linux();
    assert_eq!(found.applications(), ["editor", "two\\u{a}lines", "unnamed"]);
    assert_eq!(found.names("editor")[0], "Ed\\u{1b}[31mitor\\u{202e}");
    assert_eq!(found.names("two\\u{a}lines")[0], "two\\u{a}lines");
    assert_eq!(found.names("unnamed")[0], "unnamed");
}

/// On a file system that ignores case, two of these folders are the same.
#[cfg(target_os = "linux")]
#[test]
fn a_folder_that_only_looks_similar_is_not_matched() {
    let fixture = Fixture::new();
    fixture.program("home/.local/bin/editor", 1);
    fixture.fill("home/.config/editor/file", 2);
    let others = [
        ".config/Editor",
        ".config/editor-next",
        ".cache/editor.bak",
        ".editorrc",
        "editor",
        ".local/editor",
        ".config/company/editor",
        ".cache/my-editor",
    ];
    for folder in others {
        fixture.fill(&format!("home/{folder}/file"), 1);
    }
    fixture.fill("home/.local/share/editor", 1);
    // A link can lead to the user's own files.
    fixture.fill("home/documents/file", 1);
    fixture.link("home/.editor", "home/documents");
    let found = fixture.on_linux();
    assert_eq!(found.sizes("editor"), ["program:itself: 1", "data:program-name: 2"]);
    assert_eq!(found.everything_else(), others.len() as u64 + 2);
}

#[test]
fn a_folder_that_two_applications_could_claim_stays_with_neither() {
    let fixture = Fixture::new();
    for name in ["one", "two", "three"] {
        fixture.program(&format!("home/bin/{name}"), 1);
        fixture.entry(name, &format!("Exec={name}\nStartupWMClass=Shared"));
    }
    // Without data this is no application, so it disputes nothing.
    fixture.link("home/bin/another-name-for-one", "home/bin/one");
    fixture.link("home/bin/another-two", "home/bin/two");
    fixture.fill("home/.config/Shared/file", 2);
    fixture.fill("home/.config/one/file", 4);
    fixture.fill("home/.config/two/file", 8);
    fixture.fill("home/.config/another-two/file", 16);
    let found = fixture.on_linux();
    assert_eq!(found.applications(), ["another-two", "one", "two"]);
    assert_eq!(found.sizes("one"), ["program:itself: 1", "data:program-name: 4"]);
    // The same goes for a program with two names, and it is still listed.
    let program = format!("Program, without a size of its own: {}", fixture.path("home/bin/two").display());
    for name in ["two", "another-two"] {
        assert_eq!(found.names(name)[1..], [&program, "Data, named like the program"]);
    }
    assert_eq!(found.everything_else(), 4);
}

#[test]
fn what_is_not_installed_or_has_no_data_is_no_application() {
    let fixture = Fixture::new();
    for name in ["gone", "removed", "text", "empty", "wordy"] {
        fixture.fill(&format!("home/.config/{name}/file"), 1);
    }
    fixture.program("home/.local/bin/small-tool", 1);
    fixture.link("home/.local/bin/gone", "opt/gone");
    fixture.entry("removed", &format!("Name=Removed\nExec={} %F", fixture.path("opt/removed").display()));
    fixture.service("removed", "/opt/not/there/removed");
    fixture.write("home/.local/bin/text", "not a program");
    fixture.fill("home/.local/bin/folder/file", 1);
    fixture.fill("home/.config/folder/file", 1);
    fixture.entry("empty", "Exec=\nName=empty");
    fixture.entry("wordy", "Name=wordy");
    fixture.write("home/.local/share/applications/broken.desktop", "\u{0}\n==\n[Desktop Entry\nExec");
    let found = fixture.on_linux();
    assert_eq!(found.applications(), [""; 0]);
    assert_eq!(found.everything_else(), 8);
}

/// Several programs write to each of these themselves, whatever started them. The name decides, because
/// many of these folders have moved over the years.
#[test]
fn a_folder_that_many_programs_write_to_is_nobodys() {
    let shared = [
        // The file system standard has these below `share`.
        "color",
        "dict",
        "doc",
        "games",
        "info",
        "locale",
        "man",
        "misc",
        "nls",
        "ppd",
        "sgml",
        "terminfo",
        "tmac",
        "xml",
        "zoneinfo",
        // Desktops have these for all applications.
        "Trash",
        "applications",
        "autostart",
        "backgrounds",
        "dbus-1",
        "dconf",
        "desktop-directories",
        "fonts",
        "icons",
        "keyrings",
        "menus",
        "mime",
        "sounds",
        "systemd",
        "themes",
        "thumbnails",
        "wallpapers",
        // Applications have their data here because of what they are made with.
        "Electron",
        "java",
        "love",
        "renpy",
        "var",
    ];
    let fixture = Fixture::new();
    for name in shared {
        fixture.program(&format!("home/bin/{name}"), 0);
        for place in [".", ".cache/", ".config/", ".local/share/", ".local/state/"] {
            fixture.write(&format!("home/{place}{name}/file"), "something");
        }
    }
    fixture.program("home/bin/godot", 0);
    fixture.fill("home/.local/share/godot/app_userdata/A Game/file", 1);
    assert_eq!(fixture.on_linux().applications(), [""; 0]);
}

/// Each of these would lead to the home folder, or to one that every application uses.
#[test]
fn a_name_that_leads_somewhere_else_is_no_evidence() {
    let fixture = Fixture::new();
    for name in ["config", "local", "cache"] {
        fixture.program(&format!("home/bin/{name}"), 0);
    }
    for (name, class) in [("odd", ".."), ("strange", "other/"), ("empty", ""), ("dot", ".")] {
        fixture.program(&format!("home/bin/{name}"), 0);
        fixture.entry(name, &format!("Exec={name}\nStartupWMClass={class}"));
    }
    for folder in [".config/other", ".local/lib", ".cache/other", "documents"] {
        fixture.fill(&format!("home/{folder}/file"), 1);
    }
    fs::remove_dir_all(fixture.path("home/.local/share")).unwrap();
    fixture.write("usr/share/applications/local.desktop", "[Desktop Entry]\nExec=local\n");
    let found = fixture.on_linux();
    assert_eq!(found.applications(), [""; 0]);
    assert_eq!(found.everything_else(), 4);
}

/// 71. It put that there itself, as a version manager does with what it installs.
#[test]
fn what_an_application_runs_in_its_own_folder_counts_for_it() {
    let fixture = Fixture::new();
    for (program, folder) in [
        ("wine", ".wine/drive_c/Program Files/Another Program"),
        ("steam", ".local/share/steam/steamapps/common/A Game"),
        ("versions", ".local/share/versions/installs/editor"),
    ] {
        fixture.program(&format!("usr/bin/{program}"), 1);
        fixture.entry(program, &format!("Exec={program}"));
        fixture.fill(&format!("home/{folder}/file"), 2);
        assert_eq!(fixture.on_linux().sizes(program), ["program:itself: 1", "data:program-name: 2"]);
    }
}

/// Without a game in there, the folder has only what the engine itself keeps.
#[test]
fn a_game_engine_without_games_has_its_own_folder() {
    let fixture = Fixture::new();
    fixture.program("home/bin/godot", 1);
    fixture.fill("home/.local/share/godot/export_templates/file", 2);
    assert_eq!(fixture.on_linux().sizes("godot"), ["program:itself: 1", "data:program-name: 2"]);
}

/// The project comes first, and has the program too.
#[test]
fn a_program_in_a_project_is_not_said_to_be_the_applications() {
    let fixture = Fixture::new();
    fixture.repository("home/.local/share/notes", OWNER);
    fixture.program("home/.local/share/notes/bin/notes", 1);
    fixture.link("home/.local/bin/notes", "home/.local/share/notes/bin/notes");
    fixture.fill("home/.cache/notes/file", 2);
    let found = fixture.on_linux();
    assert_eq!(found.sizes("notes"), ["cache:program-name: 2"]);
    let program = fixture.path("home/.local/share/notes/bin/notes");
    let program = format!("Program, without a size of its own: {}", program.display());
    assert_eq!(found.names("notes"), ["notes", &program, "Cache, named like the program"]);
}

#[test]
fn the_folder_that_a_shared_one_links_to_is_nobodys() {
    let fixture = Fixture::new();
    fixture.program("home/bin/settings", 1);
    fixture.fill("home/.settings/config/other/file", 2);
    fixture.link("home/.config", "home/.settings/config");
    assert_eq!(fixture.on_linux().applications(), [""; 0]);
}

#[test]
fn what_is_in_a_checkout_belongs_to_the_project() {
    let fixture = Fixture::new();
    fixture.repository("dotfiles", OWNER);
    fixture.fill("dotfiles/config/editor/settings", 1);
    fixture.link("home/.config", "dotfiles/config");
    fixture.repository("dev/editor", OWNER);
    fixture.cargo_target("dev/editor/target", 2);
    let program = "dev/editor/target/debug/program";
    fs::set_permissions(fixture.path(program), fs::Permissions::from_mode(0o755)).unwrap();
    fixture.link("home/.local/bin/editor", program);
    fixture.fill("home/.editor/file", 4);
    fixture.repository("home/bin", OWNER);
    fixture.program("home/bin/script", 16);
    fixture.fill("home/.script/file", 1);
    // The user's own settings, with a repository of their own.
    fixture.repository("home/.local/share/editor", OWNER);
    fixture.fill("home/.local/share/editor/file", 8);

    let found = fixture.on_linux();
    assert_eq!(found.sizes("editor"), ["data:program-name: 4"]);
    assert!(found.names("editor")[1].starts_with("Program, without a size of its own"), "{:?}", found.names("editor"));
    assert_eq!(found.sizes("script"), ["data:program-name: 1"]);
    assert_eq!(found.sizes("home/bin"), ["worktree:home/bin: 16"]);
    assert_eq!(found.sizes("dotfiles"), ["worktree:dotfiles: 1"]);
    assert_eq!(found.sizes("dev/editor"), ["build:Rust:dev/editor: 2"]);
    assert_eq!(found.sizes("home/.local/share/editor"), ["worktree:home/.local/share/editor: 8"]);
}

/// A `.git` that Git doesn't take for a repository makes no checkout, here as for projects.
#[test]
fn a_git_folder_with_nothing_in_it_makes_no_checkout() {
    let fixture = Fixture::new();
    fs::create_dir_all(fixture.path("home/.settings/.git")).unwrap();
    fixture.fill("home/.settings/config/editor/file", 2);
    fixture.link("home/.config", "home/.settings/config");
    fs::create_dir_all(fixture.path("home/bin/.git")).unwrap();
    fixture.program("home/bin/editor", 1);
    let found = fixture.on_linux();
    assert_eq!(found.projects(), [""; 0]);
    assert_eq!(found.sizes("editor"), ["program:itself: 1", "data:program-name: 2"]);
}

/// 41: such a project owns only its history.
#[test]
fn a_home_folder_that_is_a_checkout_leaves_applications_their_folders() {
    let fixture = Fixture::new();
    fixture.repository("home", OWNER);
    fixture.program("home/.local/bin/editor", 1);
    fixture.fill("home/.config/editor/file", 2);
    assert_eq!(fixture.on_linux().sizes("editor"), ["program:itself: 1", "data:program-name: 2"]);
}

/// 1b and 13.
#[test]
fn an_application_owns_the_repositories_it_downloaded_and_no_project() {
    let fixture = Fixture::new();
    fixture.program("home/.local/bin/editor", 1);
    let plugin = "home/.local/share/editor/plugins/one";
    fixture.repository(plugin, STRANGER);
    fixture.fill(&format!("{plugin}/file"), 2);
    fixture.fill(&format!("{plugin}/.git/objects/pack/pack"), 4);
    fixture.repository("dev/app", OWNER);
    fixture.git("dev/app", &["worktree", "add", "--quiet", "-b", "side", "../../home/.local/share/editor/side"]);
    fixture.fill("home/.local/share/editor/side/file", 8);
    let found = fixture.on_linux();
    assert_eq!(found.sizes("editor"), ["program:itself: 1", "data:program-name: 6"]);
    assert_eq!(found.sizes("dev/app"), ["worktree:home/.local/share/editor/side: 8"]);
}

#[test]
fn a_package_cache_stays_with_its_language() {
    let fixture = Fixture::new();
    for (name, mib) in [("npm", 1), ("cargo", 2)] {
        fixture.program(&format!("home/.local/bin/{name}"), mib);
    }
    let (npm, cargo) = if cfg!(target_os = "macos") { (".npm", ".cargo/git") } else { (".npm", ".cargo/registry") };
    fixture.fill(&format!("home/{npm}/file"), 4);
    fixture.fill(&format!("home/{cargo}/file"), 8);
    fixture.fill("home/.cargo/bin/tool", 16);
    let found = fixture.on_linux();
    assert_eq!(found.applications(), ["cargo"]);
    assert_eq!(found.sizes("cargo"), ["program:itself: 2", "data:program-name: 16"]);
    assert_eq!(
        (found.sizes("Node"), found.sizes("Rust")),
        (vec!["cache:npm: 4".into()], vec!["cache:Cargo: 8".into()])
    );
}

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

/// Claiming a program in there would open the row, and show folders with names only the tool knows.
#[test]
fn a_program_in_the_folder_of_another_tool_leaves_that_folder_whole() {
    let fixture = Fixture::on_disk();
    for version in ["1", "2"] {
        fixture.fill_large(&format!("home/.versions/kits/{version}"));
    }
    fixture.program("home/.versions/kits/1/bin/editor", 1);
    fixture.link("home/.local/bin/editor", "home/.versions/kits/1/bin/editor");
    fixture.fill("home/.config/editor/file", 2);
    let found = fixture.on_linux();
    assert_eq!(found.large_folders(), ["home/.versions"]);
    assert_eq!(found.scan.large_folders[0].units_inside, [0; 0]);
    assert_eq!(found.sizes("editor"), ["data:program-name: 2"]);
}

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

/// 1g.
#[test]
fn looking_for_applications_changes_nothing() {
    let fixture = Fixture::new();
    fixture.program("home/.local/bin/editor", 1);
    fixture.entry("editor", "Exec=editor");
    fixture.service("editor", "%h/.local/bin/editor");
    fixture.fill("home/.config/editor/file", 1);
    fixture.bundle("home/Applications/Editor.app", BINARY, 1);
    let before = fixture.state();
    fixture.on_linux();
    fixture.on_macos();
    assert_eq!(fixture.state(), before);
}
