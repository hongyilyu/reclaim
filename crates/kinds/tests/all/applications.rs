//! Applications, and why each folder belongs to one. Both systems are tested on both, and the fixture is
//! their root, so nothing installed on this machine counts.

mod launchers;
mod linux;
mod macos;
mod names;
mod t3_code;

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
};

use reclaim_core::Part;
use reclaim_kinds::ALL;

use crate::fixture::{Fixture, Found};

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

    fn names(&self, unit: &str) -> Vec<String> {
        let unit = self.unit(unit);
        [unit.unit.name.clone()].into_iter().chain(unit.unit.parts.iter().map(Part::title)).collect()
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
