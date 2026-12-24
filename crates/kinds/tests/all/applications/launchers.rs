//! What in a launcher makes a name doubtful, and what doesn't (77).

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
};

use crate::fixture::Fixture;

/// The first word of a command isn't always the program that it is about.
#[test]
fn a_program_that_starts_through_another_one_makes_a_name_doubtful() {
    for command in [
        "env LANGUAGE=en @HOME@/apps/notes-1.4/notes %U",
        "terminal -e @HOME@/apps/notes-1.4/notes",
        "terminal --command=@HOME@/apps/notes-1.4/notes",
        "'@HOME@/apps/notes-1.4/notes' %U",
        "env \"@HOME@/my apps/notes\"",
        "bash -c \"cd @HOME@/apps/notes-1.4 && ./notes\"",
        "bash -c '@HOME@/apps/notes-1.4/notes; date'",
        "bash -c 'exec ~/apps/notes-1.4/notes'",
        "bash -c 'exec $HOME/apps/notes-1.4/notes'",
        "env %h/apps/notes-1.4/notes",
        "not-installed @HOME@/apps/notes-1.4/notes",
    ] {
        for is_entry in [true, false] {
            let fixture = Fixture::new();
            for program in ["usr/bin/env", "usr/bin/bash", "usr/bin/terminal", "home/bin/notes"] {
                fixture.program(program, 0);
            }
            fixture.program("home/apps/notes-1.4/notes", 0);
            fixture.program("home/my apps/notes", 0);
            fixture.fill("home/.local/share/notes/file", 1);
            let command = in_fixture(&fixture, command);
            match is_entry {
                true => fixture.entry("notes", &format!("Name=Notes\nExec={command}")),
                false => fixture.service("notes", &command),
            }
            assert_eq!(fixture.on_linux().applications(), [""; 0], "{command}");
        }
    }
}

/// Fills in where the fixture is.
fn in_fixture(fixture: &Fixture, text: &str) -> String {
    let text = text.replace("@HOME@", &fixture.home.display().to_string());
    text.replace("@ROOT@", &fixture.root.display().to_string())
}

/// A made-up home folder with a program of the user, `notes`, and a folder with its name. Another `notes` is
/// in `apps`, and the test says what a file has in it that can start one of them.
fn is_evidence_with(file: &str, text: &str) -> bool {
    let fixture = Fixture::new();
    for program in ["env", "sh", "terminal", "opener", "python3", "true"] {
        fixture.program(&format!("usr/bin/{program}"), 0);
    }
    fixture.program("home/bin/notes", 1);
    fixture.program("home/apps/notes-1.4/notes", 0);
    fixture.program("home/apps/notes-helper", 0);
    fixture.program("home/apps/Notes-1.4.AppImage", 0);
    for link in ["home/apps/current", "usr/bin/start-it"] {
        fixture.link(link, "home/apps/Notes-1.4.AppImage");
    }
    fixture.link("home/link", "home");
    fixture.link("home/other apps/painter", "home/apps/notes-1.4/notes");
    fixture.fill("home/.config/notes/file", 2);
    let file = match file.rsplit_once('.') {
        _ if file.contains('/') => file.to_owned(),
        Some((_, "service")) => format!("home/.config/systemd/user/{file}"),
        _ => format!("home/.local/share/applications/{file}"),
    };
    fixture.write(&file, &in_fixture(&fixture, text));
    let found = fixture.on_linux();
    match found.applications()[..] {
        [] => false,
        _ => {
            assert_eq!(found.applications(), ["notes"], "{text}");
            assert_eq!(found.sizes("notes"), ["program:itself: 1", "data:program-name: 2"], "{text}");
            true
        }
    }
}

/// None of these can be another program with the name.
#[test]
fn a_command_that_can_only_mean_this_program_leaves_a_name_as_it_is() {
    for command in [
        "opener @HOME@/bin/notes",
        "opener ~/bin/notes",
        "opener $HOME/bin/notes",
        "opener ${HOME}/bin/notes",
        "opener %h/bin/notes",
        "opener %h//bin/notes",
        "env LANGUAGE=en \"@HOME@/bin/notes\"",
        "env '@HOME@/bin/notes'",
        "sh -c \"@HOME@/bin/notes>/dev/null\"",
        "sh -c 'echo `@HOME@/bin/notes`,@HOME@/bin/notes'",
        // Other names, and addresses.
        "opener https://example.com/notes",
        "opener notes2 3notes footnotes notesapp",
        // The start of this path isn't the start of a word.
        "opener data@HOME@/apps/current ./data@HOME@/apps/current .@HOME@/apps/current",
        "opener a_@HOME@/apps/current a-@HOME@/apps/current a~@HOME@/apps/current é@HOME@/apps/current",
        "opener ~apps/current %happs/current",
        "opener\t@HOME@/bin/notes",
        // It starts this program, and what it gets is its own.
        "@HOME@/bin/notes --file=data/notes @HOME@/.config/notes notes",
        "@HOME@/bin/notes --helper=@HOME@/apps/notes-helper",
    ] {
        assert!(is_evidence_with("something.desktop", &format!("[Desktop Entry]\nExec={command}")), "{command}");
    }
    for separator in " ;&|<>()`,=:".chars() {
        let command = format!("sh -c 'x{separator}@HOME@/bin/notes{separator}x'");
        assert!(is_evidence_with("something.desktop", &format!("[Desktop Entry]\nExec={command}")), "{command}");
    }
    assert!(is_evidence_with("something.desktop", "[Desktop Entry]\nTryExec=notes\nExec=@HOME@/bin/notes %U"));
    // An entry can have the name and start it through something else.
    assert!(is_evidence_with(
        "notes.desktop",
        "[Desktop Entry]\nExec=opener @HOME@/bin/notes %U\nStartupWMClass=notes"
    ));
    // What an own service does before and after with the names and folders of the program.
    let service = "[Service]\nExecStartPre=mkdir -p @HOME@/.config/notes\nExecStart=%h/bin/notes\nExecStop=rm @HOME@/.config/notes/lock";
    assert!(is_evidence_with("notes.service", service));
    // The same through a link to a folder above.
    let service = "[Service]\nExecStartPre=mkdir -p @HOME@/link/.config/notes\nExecStart=%h/bin/notes";
    assert!(is_evidence_with("notes.service", service));
    // Each of these starts the program too, and has its name in its own.
    let service = "[D-BUS Service]\nName=org.example.Notes\nExec=@HOME@/bin/notes --gapplication-service";
    assert!(is_evidence_with("home/.local/share/dbus-1/services/org.example.Notes.service", service));
    let service = "[D-BUS Service]\nName=org.example.Notes\nExec=notes --gapplication-service";
    assert!(is_evidence_with("home/.local/share/dbus-1/services/org.example.Notes.service", service));
    let service = "[Service]\nType=oneshot\nExecStart=%h/bin/notes --first\nExecStart=%h/bin/notes --second";
    assert!(is_evidence_with("notes.service", service));
    let entry = "[Desktop Entry]\nExec=python3 @HOME@/apps/start.py\n[Desktop Action new]\nExec=@HOME@/bin/notes --new";
    assert!(is_evidence_with("notes.desktop", entry));
    // For D-Bus, this is no folder.
    let service = "[D-BUS Service]\nName=org.example.Other\nPath=/org/example/notes\nExec=/usr/bin/other";
    assert!(is_evidence_with("home/.local/share/dbus-1/services/org.example.Other.service", service));
    // Without a command there is no program.
    assert!(is_evidence_with("notes.desktop", "[Desktop Entry]\nStartupWMClass=notes"));
}

/// A program can have an ending, a version or more words in its name, and use a shorter one for its folders.
#[test]
fn a_longer_name_makes_the_name_in_it_doubtful() {
    for command in [
        "@HOME@/apps/notes.AppImage %U",
        "@HOME@/apps/Notes-1.4.AppImage",
        "@HOME@/apps/notes-gtk",
        "@HOME@/apps/my_notes_app",
        "java -jar @HOME@/apps/notes.jar",
        "java -jar notes.jar",
        "python3 @HOME@/apps/notes.py",
        "opener --notes",
        // This is a link to one.
        "@HOME@/apps/current",
        "env @HOME@/apps/current",
        "opener ~/apps/current",
        "opener $HOME/apps/current",
        "opener %h/apps/current",
    ] {
        assert!(!is_evidence_with("something.desktop", &format!("[Desktop Entry]\nExec={command}")), "{command}");
        assert!(!is_evidence_with("something.service", &format!("[Service]\nExecStart={command}")), "{command}");
    }
    for (file, text) in [
        // This is a link to one too.
        ("something.desktop", "[Desktop Entry]\nExec=start-it %U"),
        ("notes-gtk.desktop", "[Desktop Entry]\nExec=./start"),
        ("org.example.Notes.desktop", "[Desktop Entry]\nExec=./start"),
        ("made_notes_ab12.desktop", "[Desktop Entry]\nExec=./start"),
        ("notes.sync.service", "[Service]\nExecStart=./start"),
        ("start@notes.service", "[Service]\nExecStart=%h/apps/%i/%i"),
        ("something.desktop", "[Desktop Entry]\nExec=./start\nStartupWMClass=org.example.Notes"),
        ("something.desktop", "[Desktop Entry]\nExec=./start\nName=My Notes"),
        ("something.desktop", "[Desktop Entry]\nExec=./start\nPath=@HOME@/apps/notes"),
        ("something.service", "[Service]\nExecStart=/usr/bin/env start\nWorkingDirectory=%h/apps/notes"),
    ] {
        assert!(!is_evidence_with(file, text), "{file} {text}");
    }
}

/// Then nothing shows that it means this program. Without any name in it, nobody can know.
#[test]
fn a_launcher_that_can_not_be_read_makes_its_own_name_doubtful() {
    for (id, expected) in [("notes", false), ("org.example.notes-sync", false), ("something", true)] {
        let fixture = Fixture::new();
        fixture.program("home/bin/notes", 1);
        fixture.fill("home/.config/notes/file", 2);
        fixture.service(id, "%h/bin/other");
        let service = fixture.path(&format!("home/.config/systemd/user/{id}.service"));
        fs::set_permissions(&service, fs::Permissions::from_mode(0o000)).unwrap();
        assert_eq!(fixture.on_linux().applications().len(), usize::from(expected), "{id}");
    }
    // One that leads to nothing is switched off.
    let fixture = Fixture::new();
    fixture.program("home/bin/notes", 1);
    fixture.fill("home/.config/notes/file", 2);
    fs::create_dir_all(fixture.path("home/.config/systemd/user")).unwrap();
    symlink("/dev/null", fixture.path("home/.config/systemd/user/notes.service")).unwrap();
    assert_eq!(fixture.on_linux().applications(), ["notes"]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_launcher_can_have_any_name() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let fixture = Fixture::new();
    fixture.program("home/bin/notes", 1);
    fixture.fill("home/.config/notes/file", 2);
    let folder = fixture.path("home/.local/share/applications");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(OsStr::from_bytes(b"caf\xe9.desktop")), "[Desktop Entry]\nExec=./notes\n").unwrap();
    assert_eq!(fixture.on_linux().applications(), [""; 0]);
}

/// The user's settings say where it is. Without them it has its English name.
#[test]
fn the_desktop_can_have_another_name() {
    let desktops =
        [("$HOME/Schreibtisch", "home/Schreibtisch"), ("$HOME/", "home"), ("@ROOT@/data/desktop", "data/desktop")];
    for (setting, folder) in desktops {
        let fixture = Fixture::new();
        fixture.program("home/bin/notes", 1);
        fixture.fill("home/.config/notes/file", 2);
        fixture.write(&format!("{folder}/something.desktop"), "[Desktop Entry]\nExec=./notes\n");
        assert_eq!(fixture.on_linux().applications(), ["notes"], "{setting}");
        let settings = format!("# Folders\nXDG_DESKTOP_DIR=\"{setting}\"\nXDG_MUSIC_DIR=\"$HOME/Musik\"\n");
        fixture.write("home/.config/user-dirs.dirs", &in_fixture(&fixture, &settings));
        assert_eq!(fixture.on_linux().applications(), [""; 0], "{setting}");
    }
}

/// The scan can't follow any of these, or it leads to the other one.
#[test]
fn a_command_that_could_mean_another_program_makes_a_name_doubtful() {
    for command in [
        // A path that starts in a folder that only the command knows.
        "./notes",
        "env -C @HOME@/apps/notes-1.4 ./notes",
        "sh -c \"cd @HOME@/apps && notes-1.4/notes\"",
        // A name that is looked up somewhere else.
        "env PATH=@HOME@/apps/notes-1.4:/usr/bin notes",
        "sh -c 'PATH=@HOME@/apps/notes-1.4; exec notes'",
        // More ways to write it.
        "sh -c \"@HOME@/apps/notes-1.4/notes>/dev/null\"",
        "sh -c '\"$HOME\"/apps/notes-1.4/notes'",
        "sh -c 'echo `@HOME@/apps/notes-1.4/notes`'",
        "sh -c '@HOME@/apps/notes-1.4/notes,x'",
        "env @HOME@/apps\\snotes-1.4/notes",
        "@HOME@/apps/notes-1.4/no\"\"tes",
        "sh -c 'cd @HOME@/apps; ./n\\otes'",
        "opener\\snotes",
        // Here a shell reads the first letter of the name.
        "sh -c 'cd @HOME@/apps; ./\\notes'",
        // An address ends before the next command.
        "sh -c 'opener https://example.com/a notes'",
        "sh -c 'opener \"https://example.com/a\"notes'",
        "sh -c \"opener 'https://example.com/a'notes\"",
        "sh -c 'opener https://example.com/a;notes'",
        "sh -c 'opener https://example.com/a&notes'",
        "sh -c 'opener https://example.com/a|notes'",
        "sh -c 'opener https://example.com/a>notes'",
        "sh -c 'opener https://example.com/a<notes'",
        "sh -c '(opener https://example.com/a)notes'",
        "sh -c '`opener https://example.com/a`notes'",
        // A shell runs what is in there, also inside of an address.
        "sh -c 'opener https://example.com/$(@HOME@/apps/notes-1.4/notes)'",
        "sh -c 'opener \"https://example.com/a?b=$(notes)\"'",
        "sh -c 'opener https://example.com/`notes`'",
        "sh -c 'opener https://example.com/{notes,b}'",
        "opener\\x20notes",
        "opener\\tnotes",
        "opener\tnotes",
        // Nothing is there, as on a drive that isn't mounted, or it can't be executed.
        "@HOME@/mnt/notes",
        "/home/$USER/apps/notes-1.4/notes",
        "sh @HOME@/.config/notes/file/notes",
        "python3 @HOME@/apps/notes/notes",
        // The data of this program could be what the other one is about.
        "opener @HOME@/.config/notes",
    ] {
        let entry = format!("[Desktop Entry]\nExec={command}");
        assert!(!is_evidence_with("something.desktop", &entry), "{command}");
        assert!(!is_evidence_with("something.service", &format!("[Service]\nExecStart={command}")), "{command}");
        // It doesn't matter what else is in the file, or where the command is.
        assert!(!is_evidence_with(
            "something.desktop",
            &format!("[Desktop Entry]\nExec=true\n[Desktop Action a]\nExec={command}")
        ));
        assert!(!is_evidence_with("something.service", &format!("[Service]\nExecStart=true\nExecStartPre={command}")));
    }
    for (file, text) in [
        (
            "something.desktop",
            "[Desktop Entry]\nPath=@HOME@/apps/notes-1.4\nExec=./notes %U\nStartupWMClass=NotesWindow",
        ),
        ("notes.desktop", "[Desktop Entry]\nPath=@HOME@/apps/notes-1.4\nExec=./notes %U\nStartupWMClass=NotesWindow"),
        ("something.desktop", "[Desktop Entry]\nTryExec=@HOME@/apps/notes-1.4/notes\nExec=opener"),
        ("something.service", "[Service]\nExecStart=/usr/bin/env \\\n  PORT=80 \\\n  @HOME@/apps/notes-1.4/notes"),
        ("something.service", "[Service]\nExecStart=\\\n# why\n  @HOME@/apps/notes-1.4/notes"),
        ("something.service", "[Service]\nExecStart=@HOME@/apps/notes-1.4/notes\nExecStart=@ROOT@/usr/bin/true"),
        (
            "something.service",
            "[Service]\nExecStart=@ROOT@/usr/bin/true\n[Service]\nExecStop=@HOME@/apps/notes-1.4/notes",
        ),
        ("something.service", "[Service]\nEnvironment=PATH=%h/apps/notes-1.4\nExecStart=@ROOT@/usr/bin/env notes"),
        // In an entry, this ends the line and nothing else.
        ("something.desktop", "[Desktop Entry]\nComment=C:\\data\\\nExec=./notes"),
        // This program starts, and before it something that isn't followed.
        ("notes.service", "[Service]\nExecStart=%h/bin/notes\nExecStartPre=python3 @HOME@/mnt/notes"),
        ("notes.service", "[Service]\nExecStart=%h/bin/notes\nExecStartPre=sh -c \"cd @HOME@/apps && ./notes\""),
        ("notes.service", "[Service]\nExecStart=%h/bin/notes\nExecStartPre=%h/apps/notes-1.4/notes"),
        // One command of a launcher can be about another program than the others.
        ("notes.service", "[Service]\nExecStart=%h/bin/notes\nExecStartPre=/usr/bin/env PATH=%h/apps notes.AppImage"),
        ("notes.service", "[Service]\nExecStart=%h/bin/notes\nExecStop=sh -c \"cd /x && sh notes\""),
        ("notes.service", "[Service]\nExecStart=%h/bin/notes\nExecStartPost=pkill notes"),
        ("notes.service", "[Service]\nExecStart=%h/bin/notes\nExecStartPre=opener %h/apps/current"),
        ("notes.service", "[Service]\nExecStart=%h/bin/notes\nExecStartPre=python3 %h/apps/notes"),
        ("notes.service", "[Service]\nExecStart=%h/bin/notes --with=%h/apps/notes-1.4/notes"),
        // For a service, this is the end of the first command.
        ("notes.service", "[Service]\nType=oneshot\nExecStart=%h/bin/notes ; @ROOT@/usr/bin/start-it"),
        // A folder or a setting that a service gets can have the name.
        ("something.service", "[Service]\nExecStart=/usr/bin/python3 %h/srv/main.py\nStateDirectory=notes"),
        (
            "something.service",
            "[Service]\nExecStart=/usr/bin/python3 %h/srv/main.py\nEnvironmentFile=%h/.config/notes/env",
        ),
        ("something.service", "[Service]\nExecStart=/usr/bin/python3 %h/srv/main.py\nEnvironment=A=%h/.config/notes/a"),
        ("something.service", "[Service]\nExecStart=/usr/bin/python3 %h/srv/main.py\nDescription=Notes"),
        ("something.service", "[Service]\nExecStart=/usr/bin/python3 %h/srv/main.py\nReadWritePaths=%h/.config/notes"),
        (
            "something.service",
            "[Service]\nExecStart=/usr/bin/python3 %h/srv/main.py\nLoadCredential=a:%h/.config/notes/a",
        ),
        (
            "something.service",
            "[Service]\nExecStart=/usr/bin/python3 %h/srv/main.py\nStandardOutput=file:%h/.config/notes/a",
        ),
        ("something.service", "[Service]\nExecStart=/usr/bin/python3 %h/srv/main.py\nBusName=org.example.Notes"),
        ("something.service", "[Service]\nExecStart=/usr/bin/python3 %h/srv/main.py\nSyslogIdentifier=notes"),
        // This is one path, and no command.
        ("something.desktop", "[Desktop Entry]\nTryExec=@HOME@/other apps/painter\nExec=opener"),
        ("home/.local/share/dbus-1/services/a.service", "[D-BUS Service]\nName=org.example.Notes\nExec=/usr/bin/start"),
        // Systemd writes some characters like this, also in the names of files.
        ("start\\x2dnotes.service", "[Service]\nExecStart=/usr/bin/python3 %h/srv/main.py"),
        ("something.service", "[Service]\nExecStart=/usr/bin/python3 main.py\nWorkingDirectory=/srv/my\\x20notes"),
        ("something.service", "[Service]\nExecStart=/usr/bin/python3 main.py\nEnvironment=A=C:\\notes"),
        ("something.service", "[Service]\nExecStart=/usr/bin/python3 /srv/start\\x2dnotes"),
        // These end the line, so the next one counts.
        ("something.service", "[Service]\nEnvironment=A=\\\\\nExecStart=%h/apps/notes-1.4/notes"),
        ("something.service", "[Service]\nEnvironment=A=1 \\ \nExecStart=%h/apps/notes-1.4/notes"),
        // The name is only in that of the file or the window.
        ("notes.service", "[Service]\nExecStart=%h/apps/%p-1.4/%p"),
        ("notes@.service", "[Service]\nExecStart=%h/apps/%p-1.4/%p"),
        ("notes.desktop", "[Desktop Entry]\nExec=python3 @HOME@/apps/start.py"),
        ("something.desktop", "[Desktop Entry]\nExec=./start\nStartupWMClass=notes"),
    ] {
        assert!(!is_evidence_with(file, text), "{file} {text}");
    }
}

/// None of these makes an application, and each shows that there is another program.
#[test]
fn every_place_that_starts_programs_makes_a_name_doubtful() {
    for file in [
        "home/.config/autostart/something.desktop",
        "home/.config/systemd/user/something.service.d/override.conf",
        "home/.config/systemd/user/something.socket",
        "home/.config/systemd/user.control/something.service",
        "home/.local/share/systemd/user/something.service",
        "home/.local/share/applications/work/something.desktop",
        "home/.nix-profile/share/applications/something.desktop",
        "home/linuxbrew/.linuxbrew/share/applications/something.desktop",
        "home/.local/share/dbus-1/services/something.service",
        "home/Desktop/something.desktop",
        "etc/xdg/autostart/something.desktop",
        "etc/systemd/system/something.service",
        "etc/systemd/user/something.service",
        "etc/xdg/systemd/user/something.service",
        "lib/systemd/system/something.service",
        "usr/lib/systemd/user/something.service",
        "usr/local/lib/systemd/system/something.service",
        "usr/local/share/systemd/user/something.service",
        "usr/share/systemd/user/something.service",
        "usr/local/share/dbus-1/services/something.service",
        "usr/share/dbus-1/system-services/something.service",
        "var/lib/snapd/desktop/applications/something.desktop",
    ] {
        for key in ["Exec", "ExecStart", "ExecStartPre", "ExecReload", "TryExec"] {
            let text = |program: &str| format!("[Something]\n{key} = {program}\n");
            assert!(!is_evidence_with(file, &text("@HOME@/apps/notes-1.4/notes")), "{file} {key}");
            assert!(is_evidence_with(file, &text("@HOME@/bin/notes")), "{file} {key}");
        }
    }
    // A drop-in is about the service that its folder names.
    assert!(!is_evidence_with(
        "home/.config/systemd/user/notes.service.d/a.conf",
        "[Service]\nExecStart=%h/apps/%p-1.4/%p"
    ));
}

/// Only entries, and services of the user, say what an application is (44).
#[test]
fn a_program_that_only_starts_with_the_desktop_or_the_system_is_no_application() {
    for place in [
        "home/.config/autostart",
        "home/.local/share/applications/work",
        "home/.local/share/dbus-1/services",
        "home/Desktop",
        "etc/xdg/autostart",
        "etc/systemd/system",
        "usr/lib/systemd/user",
    ] {
        let fixture = Fixture::new();
        fixture.program("usr/bin/notes", 1);
        fixture.fill("home/.config/notes/file", 2);
        let program = fixture.path("usr/bin/notes").display().to_string();
        fixture.write(&format!("{place}/notes.desktop"), &format!("[Desktop Entry]\nExec={program}\n"));
        fixture.write(&format!("{place}/notes.service"), &format!("[Service]\nExecStart={program}\n"));
        assert_eq!(fixture.on_linux().applications(), [""; 0], "{place}");
    }
}

/// Then nothing says which one it is there for.
#[test]
fn a_service_that_starts_several_programs_makes_no_application() {
    let fixture = Fixture::new();
    fixture.program("usr/bin/true", 1);
    fixture.program("usr/bin/notes", 1);
    fixture.fill("home/.config/notes/file", 2);
    let [other, program] = ["true", "notes"].map(|name| fixture.path(&format!("usr/bin/{name}")).display().to_string());
    for (first, second) in [(&other, &program), (&program, &other)] {
        for between in ["\nExecStart=", " ; "] {
            fixture.service("notes", &format!("{first}{between}{second}"));
            assert_eq!(fixture.on_linux().applications(), [""; 0], "{first}{between}{second}");
        }
    }
    fixture.service("notes", &program);
    assert_eq!(fixture.on_linux().applications(), ["notes"]);
}

/// The command has the name of the link, and the program has another.
#[test]
fn a_link_in_a_command_makes_the_name_of_its_program_doubtful() {
    let mut commands = vec!["@HOME@/apps/painter".to_owned(), "\"@HOME@/my apps/painter\"".to_owned()];
    for separator in " ;&|<>()`,=:".chars() {
        commands.push(format!("sh -c 'x{separator}@HOME@/apps/painter{separator}x'"));
    }
    // The path itself can have anything in it, and a command has its own ways to say so.
    for folder in ["my apps", "a&b", "a:b", "a=b", "a, b (c)"] {
        commands.push(format!("env \"@HOME@/{folder}/painter\""));
        commands.push(format!("sh -c 'cd /; exec \"@HOME@/{folder}/painter\" --now; date'"));
    }
    commands.push("terminal -e@HOME@/apps/painter".to_owned());
    // It can also have a character in it that a command uses for itself.
    commands.extend(
        [
            r#"terminal -e "@HOME@/Alice's Apps/painter""#,
            r#"sh -c "exec \"@HOME@/Alice's Apps/painter\"""#,
            r#"sh -c 'exec "@HOME@/Alice'\''s Apps/painter"'"#,
            r#"sh -c 'exec "@HOME@/Alice'\\''s Apps/painter"'"#,
            r#"terminal -e "@HOME@/a\"b/painter""#,
            r#"terminal -e "@HOME@/a\\"b/painter""#,
            r#"terminal -e "@HOME@/a\\b/painter""#,
            r#"terminal -e "@HOME@/a\\\\b/painter""#,
            "terminal -e \"@HOME@/a\tb/painter\"",
            r#"sh -c '"$HOME"/"my apps"/painter'"#,
            r#"sh -c '$HOME"/my apps/painter"'"#,
            r#"sh -c '"@HOME@/my apps"/painter'"#,
            r#"sh -c 'exec @HOME@/my" apps"/painter'"#,
            "sh -c \"exec '@HOME@/my apps/painter'\"",
            r#"sh -c 'exec @HOME@/my" apps/painter"'"#,
            r#"sh -c '"@HOME@/ap"ps/painter'"#,
            r#"sh -c 'exec @HOME@/ap"ps/painter"'"#,
            r#"opener "--exec=@HOME@/my apps/painter""#,
            r#"opener "file://@HOME@/my apps/painter""#,
            "opener file://@HOME@/apps/painter?x=1#top",
            r#"sh -c 'exec @HOME@/apps/painter"$@"' sh"#,
            "sh -c 'exec @HOME@/apps/painter$ARGS'",
            "opener %h//apps/painter",
            "sh -c 'exec $HOME//apps/painter'",
            r#"python3 -c "import subprocess; subprocess.run(['@HOME@/my apps/painter'])""#,
            // Only what is after a `#` has a quote without an end.
            r#"sh -c "cd /; '@HOME@/my apps/painter' # don't""#,
            r#"sh -c "@HOME@/my\\\\ apps/painter # don't""#,
            r#"opener "@HOME@/100%% mine/painter""#,
            r#"sh -c "exec '@HOME@/100%% mine/painter'""#,
            r#"opener "x=@HOME@/a&b/painter""#,
            r#"opener "--run=@HOME@/a, b (c)/painter""#,
            "sh -c 'opener -e${HOME}/apps/painter'",
            "opener @HOME@/a:/painter",
            "opener --all=@HOME@/a:b/painter,@HOME@/x",
            "opener @HOME@/x:@HOME@/a=b/painter:@HOME@/y",
            "sh -c 'opener @HOME@/wide\u{a0}space/painter'",
            "opener @HOME@/a:b/painter",
            "sh -c '{@HOME@/apps/painter,--now}'",
            "sh -c '${BROWSER:-@HOME@/apps/painter} start.html'",
            "opener @HOME@/x:y/painter",
            "opener a+@HOME@/apps/painter",
            "terminal -e%h/apps/painter",
            "sh -c 'terminal -e$HOME/apps/painter'",
            r#"sh -c "exec @HOME@/ap"ps/painter"#,
            r#"opener "@HOME@/my"" apps/painter""#,
            "opener\t@HOME@/apps/painter\t",
        ]
        .map(str::to_owned),
    );
    commands.extend(
        ["env @HOME@/my\\ apps/painter", "env @HOME@/my\\x20apps/painter", "env @HOME@/my\\sapps/painter"]
            .map(str::to_owned),
    );
    // A shell can start another one, and each of them reads the quotes that are left.
    let mut command = "exec '@HOME@/my apps/painter'".to_owned();
    for _ in 0..6 {
        command = format!("sh -c '{}'", command.replace('\'', r"'\''"));
        commands.push(command.replace('\\', r"\\"));
    }
    for command in commands {
        let fixture = Fixture::new();
        for program in ["usr/bin/env", "usr/bin/sh", "home/bin/notes", "home/apps/notes-1.4/notes"] {
            fixture.program(program, 0);
        }
        fixture.link("home/apps/painter", "home/apps/notes-1.4/notes");
        let folders = [
            "my apps",
            "100% mine",
            "x:y",
            "a&b",
            "a:b",
            "a:",
            "a=b",
            "a, b (c)",
            "Alice's Apps",
            "a\"b",
            "a\\b",
            "a\tb",
        ];
        for folder in folders.into_iter().chain(["wide\u{a0}space"]) {
            fixture.link(&format!("home/{folder}/painter"), "home/apps/notes-1.4/notes");
        }
        // The first part of a path can be there too, and be something else.
        for file in ["home/my", "home/Alice", "home/a"] {
            fixture.program(file, 0);
        }
        fixture.fill("home/.config/notes/file", 1);
        fixture.entry("something", &format!("Exec={}", in_fixture(&fixture, &command)));
        assert_eq!(fixture.on_linux().applications(), [""; 0], "{command}");
    }

    // A service starts its programs without a shell, so `;` and the like end no word. And it reads a `\` in its
    // own way, also between single quotes.
    for (folder, command) in [
        ("R&D", "%h/R&D/painter"),
        ("old(1)", "%h/old(1)/painter"),
        ("a;b", "%h/a;b/painter"),
        ("a|b", "%h/a|b/painter"),
        ("my apps", r"'%h/my\x20apps/painter'"),
        ("Bob's", r"'%h/Bob\'s/painter'"),
        (r"a\qb", r"%h/a\qb/painter"),
        (r"a\qb", r"%h/a\\qb/painter"),
        ("a;", "%h/a;/painter"),
        ("100%", "%h/100%%/painter"),
        ("a$b", "%h/a$$b/painter"),
        ("mine", "/bin/sh -c '$$HOME/mine/painter'"),
        ("café", r"%h/caf\xc3\xa9/painter"),
    ] {
        let fixture = Fixture::new();
        for program in ["home/bin/notes", "home/apps/notes-1.4/notes"] {
            fixture.program(program, 0);
        }
        fixture.link(&format!("home/{folder}/painter"), "home/apps/notes-1.4/notes");
        fixture.fill("home/.config/notes/file", 1);
        fixture.service("something", &format!("/usr/bin/nice {command}"));
        assert_eq!(fixture.on_linux().applications(), [""; 0], "{command}");
    }

    // A link in a `bin` folder can have the name too, and its program another.
    let fixture = Fixture::new();
    fixture.program("home/bin/notes", 0);
    fixture.program("opt/maker/start", 0);
    fixture.link("usr/bin/notes", "opt/maker/start");
    fixture.fill("home/.config/notes/file", 1);
    assert_eq!(fixture.on_linux().applications(), [""; 0]);
}

/// A link can lead to anything, and the desktop of the user can have anything in it.
#[test]
fn folders_with_launchers_are_not_left_through_a_link_and_the_desktop_not_read_deeply() {
    let fixture = Fixture::new();
    fixture.program("home/bin/notes", 1);
    fixture.fill("home/.config/notes/file", 2);
    let entry = "[Desktop Entry]\nExec=./notes\n";
    fixture.write("home/Desktop/project/something.desktop", entry);
    fixture.write("home/documents/something.desktop", entry);
    fixture.write("home/.local/share/applications/work/other.desktop", "[Desktop Entry]\nExec=true\n");
    for link in ["home/.local/share/applications/linked", "home/.local/share/applications/work/linked"] {
        fixture.link(link, "home/documents");
    }
    assert_eq!(fixture.on_linux().sizes("notes"), ["program:itself: 1", "data:program-name: 2"]);
    // One of the folders itself can be a link, as with settings that are kept in one place.
    fs::remove_dir_all(fixture.path("home/.local/share/applications")).unwrap();
    fixture.link("home/.local/share/applications", "home/documents");
    assert_eq!(fixture.on_linux().applications(), [""; 0]);
}

/// It only sets something for the program, and starts it as without that.
#[test]
fn an_entry_that_starts_its_program_through_env_is_about_it() {
    for command in [
        "env LANGUAGE=en notes %U",
        "env LANGUAGE=en A=\"b c\" notes %U",
        "/usr/bin/env A= notes",
        "env notes",
        "env LANGUAGE=en @ROOT@/usr/bin/notes",
        "env \"@ROOT@/usr/bin/notes\" --new-window",
    ] {
        let fixture = Fixture::new();
        fixture.program("usr/bin/env", 1);
        fixture.program("usr/bin/notes", 1);
        fixture.fill("home/.config/notes/file", 2);
        fixture.entry("notes", &in_fixture(&fixture, &format!("Exec={command}")));
        let sizes = fixture.on_linux().sizes("notes.desktop");
        assert_eq!(sizes, ["program:itself: 1", "data:program-name: 2"], "{command}");
    }
    // These can lead to another one.
    for command in [
        "env PATH=/opt/bin notes",
        "env 'PATH=/opt/bin:/usr/bin' notes",
        "env A=1 'B C=2' notes",
        "env -i notes",
        "env -C /opt/notes notes",
        "env A=1 ./notes",
        "envy notes",
    ] {
        assert!(!is_evidence_with("something.desktop", &format!("[Desktop Entry]\nExec={command}")), "{command}");
    }
}

/// 71. Wine and game launchers write an entry for each program that they keep in their folder.
#[test]
fn an_application_keeps_its_folders_when_it_writes_entries_for_what_it_runs() {
    let fixture = Fixture::new();
    for program in ["env", "wine", "gamehub"] {
        fixture.program(&format!("usr/bin/{program}"), 1);
    }
    fixture.entry("wine", "Exec=wine start /unix %f\nName=Wine");
    fixture.entry("gamehub", "Exec=gamehub %U\nName=Games");
    fixture.fill("home/.wine/drive_c/file", 2);
    fixture.fill("home/.local/share/gamehub/file", 4);
    let entry = r#"Exec=env WINEPREFIX="@HOME@/.wine" wine C:\\\\ProgramData\\\\Programs\\\\Editor.lnk"#;
    let file = "home/.local/share/applications/wine/Programs/Editor.desktop";
    fixture.write(
        file,
        &in_fixture(&fixture, &format!("[Desktop Entry]\nName=Editor\n{entry}\nStartupWMClass=editor.exe\n")),
    );
    fixture.entry("a-game", "Exec=env GAMEHUB_SKIP_INIT=1 gamehub gamehub:rungameid/5\nName=A Game");
    let found = fixture.on_linux();
    assert_eq!(found.applications(), ["gamehub.desktop", "wine.desktop"]);
    assert_eq!(found.sizes("wine.desktop"), ["program:itself: 1", "data:program-name: 2"]);
    assert_eq!(found.sizes("gamehub.desktop"), ["program:itself: 1", "data:program-name: 4"]);
    assert_eq!(found.names("wine.desktop")[0], "Wine");
}

/// Any other file with this ending has settings of something else.
#[test]
fn only_a_drop_in_is_read_of_the_files_with_settings() {
    for (file, is_read) in [
        ("home/Desktop/something.conf", false),
        ("etc/systemd/something.conf", false),
        ("etc/systemd/system/something.service.d/something.conf", true),
    ] {
        assert_eq!(is_evidence_with(file, "[Service]\nExecStart=./notes"), !is_read, "{file}");
    }
}

/// One disk has one result, wherever the scan is started.
#[test]
fn a_path_in_a_command_never_starts_where_the_scan_does() {
    let fixture = Fixture::new();
    fixture.program("home/bin/notes", 1);
    fixture.fill("home/.config/notes/file", 2);
    // From here, this leads to the user's own program.
    let here = std::env::current_dir().unwrap();
    let up = "../".repeat(here.components().count() - 1);
    let path = fixture.path("home/bin/notes").display().to_string();
    let relative = format!("{up}{}", path.trim_start_matches('/'));
    assert!(fs::canonicalize(&relative).unwrap() == fs::canonicalize(&path).unwrap());
    fixture.entry("something", &format!("Exec=env {relative}"));
    assert_eq!(fixture.on_linux().applications(), [""; 0]);
}

/// In a service, these say how to run it.
#[test]
fn a_service_with_a_prefix_is_about_its_program() {
    for prefix in ["", "-", "@", ":", "+", "!", "!!", "|", "-@"] {
        let fixture = Fixture::new();
        fixture.program("usr/bin/notes", 1);
        fixture.fill("home/.config/notes/file", 2);
        fixture.service("notes", &format!("{prefix}{} --serve", fixture.path("usr/bin/notes").display()));
        assert_eq!(fixture.on_linux().sizes("notes"), ["program:itself: 1", "data:program-name: 2"], "{prefix}");
        fixture.service("other", &format!("{prefix}notes"));
        assert_eq!(fixture.on_linux().applications(), [""; 0], "{prefix}");
    }
}

/// The user's entry is the only one that shows, but both programs are there.
#[test]
fn a_program_of_an_entry_that_was_replaced_makes_a_name_doubtful() {
    let fixture = Fixture::new();
    for program in ["opt/maker/viewer", "home/apps/viewer"] {
        fixture.program(program, 0);
    }
    let of_system = format!("[Desktop Entry]\nExec={}\n", fixture.path("opt/maker/viewer").display());
    fixture.write("usr/share/applications/viewer.desktop", &of_system);
    fixture.entry("viewer", &format!("Exec={}", fixture.path("home/apps/viewer").display()));
    fixture.fill("home/.viewer/file", 1);
    assert_eq!(fixture.on_linux().applications(), [""; 0]);
}

/// The entry can mean a program that only it knows, as in a container. Nothing shows that it doesn't.
#[test]
fn a_name_alone_in_the_command_of_another_program_makes_it_doubtful() {
    for command in ["terminal -e notes", "sh -c \"cd /apps/notes-1.4 && sh notes\"", "box enter one -- notes"] {
        assert!(!is_evidence_with("something.desktop", &format!("[Desktop Entry]\nExec={command}")), "{command}");
    }
    let folder = "[Desktop Entry]\nPath=/apps/notes-1.4\nExec=sh notes";
    assert!(!is_evidence_with("something.desktop", folder));
}

/// Only a drop-in has the name of its folder.
#[test]
fn a_folder_that_is_called_like_one_with_drop_ins_changes_no_name() {
    for file in ["home/.local/share/applications/work.d/notes.desktop", "etc/systemd/system/work.d/notes.service"] {
        assert!(!is_evidence_with(file, "[Desktop Entry]\nExec=./start\n[Service]\nExecStart=./start"), "{file}");
    }
}

/// Nobody can say for each letter of the world which other one is the same.
#[test]
fn a_name_with_other_letters_than_ascii_is_no_evidence() {
    let fixture = Fixture::new();
    fixture.program("home/bin/café", 1);
    fixture.fill("home/.config/café/file", 2);
    assert_eq!(fixture.on_linux().applications(), [""; 0]);
}

/// How real programs and people write them. The files can be there or not.
#[test]
fn launchers_of_other_programs_leave_an_application_its_folders() {
    let launchers = [
        // Wine: up to version 6, 8 to 10, and now.
        r#"env WINEPREFIX="@HOME@/.wine" wine C:\\\\windows\\\\command\\\\start.exe /Unix @HOME@/.wine/dosdevices/c:/ProgramData/Microsoft/Windows/Start\\ Menu/Programs/Foo.lnk"#,
        r#"env WINEPREFIX="@HOME@/.wine" wine C:\\\\ProgramData\\\\Microsoft\\\\Windows\\\\Start\\ Menu\\\\Programs\\\\Foo.lnk"#,
        r#"env "WINEPREFIX=@HOME@/.wine" wine "C:\\\\ProgramData\\\\Microsoft\\\\Windows\\\\Start Menu\\\\Programs\\\\Foo.lnk""#,
        r#"env "WINEPREFIX=@HOME@/.wine" wine "C:\\\\Foo\\\\foo.exe" "/open \\"C:\\\\x y\\"""#,
        // Folders with a space, a bracket or an apostrophe, by tools and by hand.
        r#""@HOME@/Apps/My App.AppImage" --no-sandbox %U"#,
        r"@HOME@/Apps/My\\ App.AppImage %U",
        r"@HOME@/Apps/My\ App.AppImage %U",
        r"@HOME@/Apps/My\sApp.AppImage %U",
        r#""@HOME@/Apps/Foo (beta)/foo" %U"#,
        r#""@HOME@/Bob's Apps/foo" %U"#,
        // Game launchers, tools with a start script, and web apps of a browser.
        "steam steam://rungameid/570",
        "env LUTRIS_SKIP_INIT=1 lutris lutris:rungameid/5",
        r#""@HOME@/.local/share/JetBrains/apps/idea/bin/idea" %u"#,
        r#"/usr/lib/virtualbox/VirtualBoxVM --comment "Win 10" --startvm "{1-2}""#,
        r#"/opt/google/chrome/google-chrome "--profile-directory=Profile 1" --app-id=abc"#,
        "xdg-open https://example.com/a?b=c&d='e'",
        "foo --file /home/a@b/x",
        "xdg-open http://localhost:631/",
        "chromium --app=https://example.com/?tab=inbox",
        "/usr/bin/podman run --rm -v %h/db:/var/lib/db:Z -v /srv/x:/x:ro --mount type=bind,source=/srv/data,target=/data img",
        "restic -r rest:https://backup.example.com:8000/me backup %h/Documents",
        "java -javaagent:/opt/agent/agent.jar=port=9404 -jar /opt/server.jar",
        r#"terminal -e "@HOME@/Alice's Apps/gone""#,
        r#"/bin/sh -c 'exec "$HOME"/.local/lib/sync/run --quiet'"#,
        // What someone writes for a shell or another interpreter.
        r#"bash -c 'cd "@HOME@/My Folder" && ./start.sh; exec bash'"#,
        r#"bash -c "cd @HOME@/games/foo && ./start.sh""#,
        r#"sh -c '"$HOME/.local/bin/foo" "$@"'"#,
        r#"sh -c "\\$HOME/.local/bin/foo --x""#,
        r#"sh -c "/usr/bin/foo 'a b' it\\'s""#,
        r#"python3 -c "import os; os.execv('/usr/bin/foo', ['foo'])""#,
        // Here a `/` starts no path.
        r#"sh -c "u=\\$(echo \\"\\$1\\" | sed 's/[\\\\\\\"]/\\\\\\\\&/g'); exec foo --eval \\"(mail \\\\\\\"\\$u\\\\\\\")\\"" sh %u"#,
        r#"sh -c "sed s/\\/old\\//new/ /opt/a | awk '/default/ {print \\"x\\"}'""#,
    ];
    for files in
        [vec![], vec!["Apps/My App.AppImage", "Apps/My", "Bob's Apps/foo", "Apps/Foo (beta)/foo", ".local/bin/foo"]]
    {
        let fixture = Fixture::new();
        fixture.program("home/.local/bin/notes", 1);
        fixture.entry("notes", &in_fixture(&fixture, "Exec=@HOME@/.local/bin/notes %U\nName=Notes"));
        fixture.fill("home/.config/notes/file", 2);
        files.iter().for_each(|file| fixture.program(&format!("home/{file}"), 0));
        for (index, launcher) in launchers.iter().enumerate() {
            let entry = in_fixture(&fixture, &format!("Name=Foo\nExec={launcher}"));
            fixture.entry(&format!("foo-{index}"), &entry);
            fixture.service(&format!("foo-{index}"), &in_fixture(&fixture, launcher));
            assert_eq!(
                fixture.on_linux().sizes("notes.desktop"),
                ["program:itself: 1", "data:program-name: 2"],
                "{launcher}"
            );
        }
    }
}

/// Only systemd reads it as the end of a command, and only without quotes.
#[test]
fn a_semicolon_can_be_an_argument_of_an_application() {
    let fixture = Fixture::new();
    fixture.program("usr/bin/notes", 0);
    fixture.fill("home/.config/notes/file", 2);
    let program = fixture.path("usr/bin/notes").display().to_string();
    for semicolon in [";", "\";\"", "';'"] {
        fixture.entry("notes", &format!("Exec={program} --split {semicolon} --open"));
        assert_eq!(fixture.on_linux().applications(), ["notes.desktop"], "{semicolon}");
    }
    fs::remove_file(fixture.path("home/.local/share/applications/notes.desktop")).unwrap();
    for (semicolon, applications) in
        [("\";\"", &["notes"][..]), ("';'", &["notes"]), (r"\;", &["notes"]), ("\"a ; b\"", &["notes"]), (";", &[])]
    {
        fixture.service("notes", &format!("{program} --split {semicolon} --open"));
        assert_eq!(fixture.on_linux().applications(), applications, "{semicolon}");
    }
}

/// D-Bus reads its services like the desktop reads an entry.
#[test]
fn a_service_of_dbus_has_only_one_command() {
    for command in
        [r#"sh -c "sh -c \\"true ; '@HOME@/my apps/painter'\\"""#, "@HOME@/bin/notes ; '@HOME@/my apps/painter'"]
    {
        let fixture = Fixture::new();
        for program in ["home/bin/notes", "home/apps/notes-1.4/notes"] {
            fixture.program(program, 0);
        }
        fixture.link("home/my apps/painter", "home/apps/notes-1.4/notes");
        fixture.fill("home/.config/notes/file", 1);
        let service = in_fixture(&fixture, &format!("[D-BUS Service]\nName=org.example.Other\nExec={command}\n"));
        fixture.write("home/.local/share/dbus-1/services/other.service", &service);
        assert_eq!(fixture.on_linux().applications(), [""; 0], "{command}");
    }
}

/// The desktop reads its signs first, and then the quotes. A service has other signs.
#[test]
fn a_program_with_a_space_in_its_path_can_have_a_launcher() {
    for command in [r#""@ROOT@/opt/my apps/notes""#, r"@ROOT@/opt/my\\ apps/notes", r"@ROOT@/opt/my\ apps/notes"] {
        let fixture = Fixture::new();
        fixture.program("opt/my apps/notes", 0);
        fixture.fill("home/.config/notes/file", 2);
        for path in ["my apps", r"my\sapps"] {
            let entry = format!("TryExec=@ROOT@/opt/{path}/notes\nExec={command} %U");
            fixture.entry("notes", &in_fixture(&fixture, &entry));
            assert_eq!(fixture.on_linux().sizes("notes.desktop"), ["data:program-name: 2"], "{entry}");
        }
    }
    let fixture = Fixture::new();
    fixture.program("opt/my apps/notes", 0);
    fixture.fill("home/.config/notes/file", 2);
    fixture.service("notes", &in_fixture(&fixture, r"@ROOT@/opt/my\x20apps/notes"));
    assert_eq!(fixture.on_linux().sizes("notes"), ["data:program-name: 2"]);
}
