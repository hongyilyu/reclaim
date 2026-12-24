//! Which program a name leads to on Linux, and what a desktop entry or a service says about it.

use std::fs;

use crate::fixture::Fixture;

/// Often the other one is a newer version of the same program. It can also be something else, and
/// nothing here can tell.
#[test]
fn a_name_that_two_programs_have_is_no_evidence() {
    // Where the user, the system and other package managers put programs.
    let others = [
        "home/bin",
        "usr/bin",
        "usr/local/bin",
        "usr/games",
        "home/.bun/bin",
        "home/.cargo/bin",
        "home/go/bin",
        "home/.nix-profile/bin",
        "snap/bin",
        "home/linuxbrew/.linuxbrew/bin",
        "usr/sbin",
        "usr/local/sbin",
    ];
    for other in others {
        let fixture = Fixture::new();
        fixture.program("home/.local/bin/commander", 1);
        fixture.fill("home/.commander/file", 2);
        fixture.entry("org.example.commander", "Exec=commander\nStartupWMClass=OnlyThisOne");
        fixture.fill("home/.config/OnlyThisOne/file", 4);
        fixture.program(&format!("{other}/commander"), 8);
        // The entry could start either, so what it says goes to neither.
        assert_eq!(fixture.on_linux().applications(), [""; 0], "{other}");

        // The same program under two paths is no other one.
        fs::remove_file(fixture.path("home/.local/bin/commander")).unwrap();
        fixture.link("home/.local/bin/commander", &format!("{other}/commander"));
        let data = |size: &String| size.starts_with("data:");
        let sizes = fixture.on_linux().sizes("org.example.commander.desktop");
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
    assert_eq!(found.applications(), ["org.alpha.viewer.desktop", "org.beta.viewer.desktop"]);
    assert_eq!(found.sizes("org.alpha.viewer.desktop"), ["data:entry-name: 1"]);
    assert_eq!(found.sizes("org.beta.viewer.desktop"), ["data:entry-name: 2"]);
    assert_eq!(found.names("org.beta.viewer.desktop")[0], "Viewer by beta");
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

/// It doesn't matter which of them is in a `bin` folder, or whether that is only a link.
#[test]
fn a_program_in_a_bin_folder_gets_nothing_that_could_be_anothers() {
    for bin in ["home/bin", "usr/bin", "home/.cargo/bin"] {
        for is_link in [true, false] {
            let fixture = Fixture::new();
            for maker in ["alpha", "beta"] {
                let program = format!("home/apps/{maker}/viewer");
                fixture.program(&program, 0);
                let entry = format!("Exec={}\nStartupWMClass=Viewer", fixture.path(&program).display());
                fixture.entry(&format!("org.{maker}.viewer"), &entry);
            }
            for name in ["viewer", "Viewer"] {
                match is_link {
                    true => fixture.link(&format!("{bin}/{name}"), "home/apps/alpha/viewer"),
                    false => fixture.program(&format!("{bin}/{name}"), 0),
                }
                fixture.fill(&format!("home/.config/{name}/file"), 1);
            }
            let found = fixture.on_linux();
            assert_eq!(found.applications(), [""; 0], "{bin} {is_link}");
        }
    }
}

#[test]
fn a_script_gets_nothing_from_an_application_that_a_service_or_an_entry_starts() {
    let fixture = Fixture::new();
    for name in ["server", "notes"] {
        fixture.program(&format!("home/.local/bin/{name}"), 0);
        fixture.program(&format!("home/apps/{name}-1.4/{name}"), 0);
        fixture.fill(&format!("home/.local/share/{name}/file"), 1);
    }
    fixture.service("server", "%h/apps/server-1.4/server");
    let notes = fixture.path("home/apps/notes-1.4/notes").display().to_string();
    fixture.entry("notes", &format!("Name=Notes\nExec={notes} %U\nStartupWMClass=NotesWindow"));
    fixture.fill("home/.cache/NotesWindow/file", 2);
    let found = fixture.on_linux();
    // The entry's own name for its window leads to nothing else.
    assert_eq!(found.applications(), ["notes.desktop"]);
    assert_eq!(found.sizes("notes.desktop"), ["cache:entry-name: 2"]);
    assert_eq!(found.everything_else(), 2);
}

/// What starts the other program can be called anything. It is still a program with this name.
#[test]
fn a_program_that_something_else_starts_makes_a_name_doubtful() {
    let other = |fixture: &Fixture, program: &str, entry: Option<&str>, class: &str| {
        fixture.program(program, 0);
        let path = fixture.path(program).display().to_string();
        match entry {
            Some(id) => fixture.entry(id, &format!("Exec={path} %U\nStartupWMClass={class}")),
            None => fixture.service("something", &path),
        }
    };
    for (program, entry, class) in [
        ("home/apps/notes-1.4/notes", Some("notes-app"), ""),
        ("home/apps/notes-1.4/notes", None, ""),
        // An AppImage has its version in the name, and only its window is called like this.
        ("home/apps/Notes-1.4.AppImage", Some("notes-app"), "notes"),
    ] {
        let fixture = Fixture::new();
        other(&fixture, program, entry, class);
        fixture.program("home/bin/notes", 0);
        fixture.fill("home/.local/share/notes/file", 1);
        assert_eq!(fixture.on_linux().applications(), [""; 0], "{program}");
    }

    let fixture = Fixture::new();
    other(&fixture, "home/apps/one/tool", Some("tool"), "");
    other(&fixture, "home/apps/two/tool", Some("other-tool"), "");
    fixture.fill("home/.config/tool/file", 1);
    assert_eq!(fixture.on_linux().applications(), [""; 0]);
}

/// The first word of a command isn't always the program that it is about.
#[test]
fn a_program_that_starts_through_another_one_makes_a_name_doubtful() {
    for command in [
        "env LANGUAGE=en HOME/apps/notes-1.4/notes %U",
        "terminal -e HOME/apps/notes-1.4/notes",
        "terminal --command=HOME/apps/notes-1.4/notes",
        "'HOME/apps/notes-1.4/notes' %U",
        "env \"HOME/my apps/notes\"",
        "bash -c \"cd HOME/apps/notes-1.4 && ./notes\"",
        "bash -c 'HOME/apps/notes-1.4/notes; date'",
        "bash -c 'exec ~/apps/notes-1.4/notes'",
        "bash -c 'exec $HOME/apps/notes-1.4/notes'",
        "env %h/apps/notes-1.4/notes",
        "not-installed HOME/apps/notes-1.4/notes",
    ] {
        for is_entry in [true, false] {
            let fixture = Fixture::new();
            for program in ["usr/bin/env", "usr/bin/bash", "usr/bin/terminal", "home/bin/notes"] {
                fixture.program(program, 0);
            }
            fixture.program("home/apps/notes-1.4/notes", 0);
            fixture.program("home/my apps/notes", 0);
            fixture.fill("home/.local/share/notes/file", 1);
            let command = command.replace("$HOME/", "$H/").replace("HOME/", &format!("{}/", fixture.home.display()));
            let command = command.replace("$H/", "$HOME/");
            match is_entry {
                true => fixture.entry("notes", &format!("Name=Notes\nExec={command}")),
                false => fixture.service("notes", &command),
            }
            assert_eq!(fixture.on_linux().applications(), [""; 0], "{command}");
        }
    }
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
    fixture.fill("home/.config/notes/file", 2);
    let file = match file.rsplit_once('.') {
        _ if file.contains('/') => file.to_owned(),
        Some((_, "service")) => format!("home/.config/systemd/user/{file}"),
        _ => format!("home/.local/share/applications/{file}"),
    };
    let text =
        text.replace("$HOME", "$H").replace("{HOME}", "{H}").replace("HOME", &fixture.home.display().to_string());
    let text = text.replace("$H", "$HOME").replace("{H}", "{HOME}");
    fixture.write(&file, &text.replace("ROOT", &fixture.root.display().to_string()));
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
        "opener HOME/bin/notes",
        "opener ~/bin/notes",
        "opener $HOME/bin/notes",
        "opener ${HOME}/bin/notes",
        "opener %h/bin/notes",
        "env LANGUAGE=en \"HOME/bin/notes\"",
        "env 'HOME/bin/notes'",
        "sh -c \"HOME/bin/notes>/dev/null\"",
        "sh -c 'echo `HOME/bin/notes`,HOME/bin/notes'",
        // Other names, and addresses.
        "opener https://example.com/notes",
        "opener notes-app my-notes notes2 notes_old notes.txt .notes --notes notes++",
        "opener\tHOME/bin/notes",
        // It starts this program, and what it gets is its own.
        "HOME/bin/notes --file=data/notes HOME/.config/notes notes",
    ] {
        assert!(is_evidence_with("something.desktop", &format!("[Desktop Entry]\nExec={command}")), "{command}");
    }
    // An entry can have the name and start it through something else.
    assert!(is_evidence_with(
        "notes.desktop",
        "[Desktop Entry]\nExec=env LANGUAGE=en HOME/bin/notes %U\nStartupWMClass=notes"
    ));
    // What an own service does before and after with the names and folders of the program.
    let service = "[Service]\nExecStartPre=mkdir -p HOME/.config/notes\nExecStart=%h/bin/notes\nExecStop=pkill notes";
    assert!(is_evidence_with("notes.service", service));
    // Without a command there is no program.
    assert!(is_evidence_with("notes.desktop", "[Desktop Entry]\nStartupWMClass=notes"));
}

/// The scan can't follow any of these, or it leads to the other one.
#[test]
fn a_command_that_could_mean_another_program_makes_a_name_doubtful() {
    for command in [
        // A path that starts in a folder that only the command knows.
        "./notes",
        "env -C HOME/apps/notes-1.4 ./notes",
        "sh -c \"cd HOME/apps && notes-1.4/notes\"",
        // A name that is looked up somewhere else.
        "env PATH=HOME/apps/notes-1.4:/usr/bin notes",
        "sh -c 'PATH=HOME/apps/notes-1.4; exec notes'",
        // More ways to write it.
        "sh -c \"HOME/apps/notes-1.4/notes>/dev/null\"",
        "sh -c '\"$HOME\"/apps/notes-1.4/notes'",
        "sh -c 'echo `HOME/apps/notes-1.4/notes`'",
        "sh -c 'HOME/apps/notes-1.4/notes,x'",
        "env HOME/apps\\snotes-1.4/notes",
        "HOME/apps/notes-1.4/no\"\"tes",
        "sh -c 'cd HOME/apps; ./n\\otes'",
        "opener\\snotes",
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
        "opener\\x20notes",
        "opener\tnotes",
        // Nothing is there, as on a drive that isn't mounted, or it can't be executed.
        "HOME/mnt/notes",
        "/home/$USER/apps/notes-1.4/notes",
        "sh HOME/.config/notes/file/notes",
        "python3 HOME/apps/notes/notes",
        // The data of this program could be what the other one is about.
        "opener HOME/.config/notes",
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
        ("something.desktop", "[Desktop Entry]\nPath=HOME/apps/notes-1.4\nExec=./notes %U\nStartupWMClass=NotesWindow"),
        ("notes.desktop", "[Desktop Entry]\nPath=HOME/apps/notes-1.4\nExec=./notes %U\nStartupWMClass=NotesWindow"),
        ("something.desktop", "[Desktop Entry]\nTryExec=HOME/apps/notes-1.4/notes\nExec=opener"),
        ("something.service", "[Service]\nExecStart=/usr/bin/env \\\n  PORT=80 \\\n  HOME/apps/notes-1.4/notes"),
        ("something.service", "[Service]\nExecStart=\\\n# why\n  HOME/apps/notes-1.4/notes"),
        ("something.service", "[Service]\nExecStart=HOME/apps/notes-1.4/notes\nExecStart=ROOT/usr/bin/true"),
        ("something.service", "[Service]\nExecStart=ROOT/usr/bin/true\n[Service]\nExecStop=HOME/apps/notes-1.4/notes"),
        ("something.service", "[Service]\nEnvironment=PATH=%h/apps/notes-1.4\nExecStart=ROOT/usr/bin/env notes"),
        // This program starts, and before it something that isn't followed.
        ("notes.service", "[Service]\nExecStart=%h/bin/notes\nExecStartPre=python3 HOME/mnt/notes"),
        ("notes.service", "[Service]\nExecStart=%h/bin/notes\nExecStartPre=sh -c \"cd HOME/apps && ./notes\""),
        ("notes.service", "[Service]\nExecStart=%h/bin/notes\nExecStartPre=%h/apps/notes-1.4/notes"),
        // The name is only in that of the file or the window.
        ("notes.service", "[Service]\nExecStart=%h/apps/%p-1.4/%p"),
        ("notes@.service", "[Service]\nExecStart=%h/apps/%p-1.4/%p"),
        ("notes.desktop", "[Desktop Entry]\nExec=python3 HOME/apps/start.py"),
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
        "home/.local/share/applications/work/something.desktop",
        "home/.local/share/dbus-1/services/something.service",
        "home/Desktop/something.desktop",
        "etc/xdg/autostart/something.desktop",
        "etc/systemd/system/something.service",
        "etc/systemd/user/something.service",
        "lib/systemd/system/something.service",
        "usr/lib/systemd/user/something.service",
        "usr/local/lib/systemd/system/something.service",
        "usr/local/share/dbus-1/services/something.service",
        "usr/share/dbus-1/system-services/something.service",
        "var/lib/snapd/desktop/applications/something.desktop",
    ] {
        for key in ["Exec", "ExecStart", "ExecStartPre", "ExecReload", "TryExec"] {
            let text = |program: &str| format!("[Something]\n{key} = {program}\n");
            assert!(!is_evidence_with(file, &text("HOME/apps/notes-1.4/notes")), "{file} {key}");
            assert!(is_evidence_with(file, &text("HOME/bin/notes")), "{file} {key}");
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
    fixture.service("notes", &format!("{other}\nExecStart={program}"));
    assert_eq!(fixture.on_linux().applications(), [""; 0]);
    fixture.service("notes", &program);
    assert_eq!(fixture.on_linux().applications(), ["notes"]);
}

/// The menu of an entry can name something else.
#[test]
fn only_the_entry_itself_names_the_application() {
    let fixture = Fixture::new();
    fixture.program("usr/bin/notes", 1);
    fixture.entry("notes", "Exec=notes\n[Desktop Action new]\nName=New Note\nStartupWMClass=NewNote\nExec=notes --new");
    fixture.fill("home/.config/notes/file", 2);
    fixture.fill("home/.config/NewNote/file", 4);
    let found = fixture.on_linux();
    assert_eq!(found.names("notes.desktop")[0], "notes");
    assert_eq!(found.sizes("notes.desktop"), ["program:itself: 1", "data:program-name: 2"]);
}

/// The command has the name of the link, and the program has another.
#[test]
fn a_link_in_a_command_makes_the_name_of_its_program_doubtful() {
    let mut commands = vec!["HOME/apps/painter".to_owned(), "\"HOME/my apps/painter\"".to_owned()];
    for separator in " ;&|<>()`,=:".chars() {
        commands.push(format!("sh -c 'x{separator}HOME/apps/painter{separator}x'"));
    }
    for command in commands {
        let fixture = Fixture::new();
        for program in ["usr/bin/env", "usr/bin/sh", "home/bin/notes", "home/apps/notes-1.4/notes"] {
            fixture.program(program, 0);
        }
        fixture.link("home/apps/painter", "home/apps/notes-1.4/notes");
        fixture.link("home/my apps/painter", "home/apps/notes-1.4/notes");
        fixture.fill("home/.config/notes/file", 1);
        fixture.entry("something", &format!("Exec={}", command.replace("HOME", &fixture.home.display().to_string())));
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

/// A folder with entries can lead back to one around it, and the desktop of the user can have anything in it.
#[test]
fn folders_with_launchers_are_read_once_and_the_desktop_not_deeply() {
    let fixture = Fixture::new();
    fixture.program("home/bin/notes", 1);
    fixture.fill("home/.config/notes/file", 2);
    fixture.write("home/Desktop/project/something.desktop", "[Desktop Entry]\nExec=./notes\n");
    fixture.write("home/.local/share/applications/work/other.desktop", "[Desktop Entry]\nExec=true\n");
    // With two of them, a walk that doesn't remember where it was never ends.
    for link in ["back", "again"] {
        fixture.link(&format!("home/.local/share/applications/work/{link}"), "home/.local/share/applications");
    }
    assert_eq!(fixture.on_linux().sizes("notes"), ["program:itself: 1", "data:program-name: 2"]);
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

/// Then its command could start either.
#[test]
fn an_entry_whose_program_has_a_namesake_says_nothing() {
    let fixture = Fixture::new();
    fixture.program("usr/bin/terminal", 1);
    fixture.write("usr/share/applications/terminal.desktop", "[Desktop Entry]\nExec=terminal\nStartupWMClass=Window\n");
    fixture.fill("home/.config/Window/file", 2);
    assert_eq!(fixture.on_linux().sizes("terminal.desktop"), ["program:itself: 1", "data:entry-name: 2"]);
    fixture.program("home/bin/terminal", 1);
    assert_eq!(fixture.on_linux().applications(), [""; 0]);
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

/// A link in any `bin` folder or in a command can have another name than its program.
#[test]
fn a_program_behind_a_link_makes_its_own_name_doubtful() {
    for link in ["home/bin/painter", "usr/bin/painter", "home/.cargo/bin/painter", "home/apps/painter"] {
        for starts in ["entry", "other entry", "service", "nothing"] {
            let fixture = Fixture::new();
            fixture.program("home/bin/viewer", 0);
            fixture.program("home/apps/maker/viewer", 0);
            fixture.link(link, "home/apps/maker/viewer");
            let command = fixture.path(link).display().to_string();
            match starts {
                "entry" => fixture.entry("painter", &format!("Exec={command}")),
                "other entry" => fixture.entry("something", &format!("Exec={command}")),
                "service" => fixture.service("something", &command),
                // Then nothing leads to a program that is outside of the `bin` folders.
                _ if link == "home/apps/painter" => continue,
                _ => {}
            }
            fixture.fill("home/.config/viewer/file", 1);
            assert_eq!(fixture.on_linux().applications(), [""; 0], "{link} {starts}");
        }
    }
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

/// A name in an entry can belong to a program that only another entry starts.
#[test]
fn a_window_named_like_another_application_leaves_the_folder_to_neither() {
    let fixture = Fixture::new();
    fixture.program("home/bin/pad", 0);
    fixture.entry("pad", "Exec=pad\nStartupWMClass=note");
    fixture.program("home/bin/note", 0);
    fixture.fill("home/.config/note/file", 1);
    assert_eq!(fixture.on_linux().applications(), [""; 0]);
}

/// The fixture checks for every scan that no key is there twice.
#[test]
fn an_entry_can_be_called_like_another_program() {
    let fixture = Fixture::new();
    fixture.program("usr/bin/paint", 0);
    fixture.entry("org.example.paint", "Exec=paint\nName=Painter");
    fixture.program("home/bin/org.example.paint", 0);
    for name in ["paint", "org.example.paint"] {
        fixture.fill(&format!("home/.cache/{name}/file"), 1);
    }
    let found = fixture.on_linux();
    // Both have the longer name, so its folder goes to neither.
    assert_eq!(found.sizes("org.example.paint.desktop"), ["cache:program-name: 1"]);
    assert_eq!(found.everything_else(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn programs_whose_names_differ_only_in_case_have_keys_of_their_own() {
    let fixture = Fixture::new();
    fixture.program("home/bin/Editor", 0);
    fixture.entry("editor", "Exec=Editor");
    fixture.program("home/.local/bin/editor", 0);
    fixture.fill("home/.config/Editor/file", 1);
    fixture.fill("home/.config/editor/file", 2);
    let found = fixture.on_linux();
    assert_eq!(found.applications(), ["editor.desktop"]);
    assert_eq!(found.sizes("editor.desktop"), ["data:program-name: 1"]);
}

/// Desktops ask for this before they start one from a folder. It is an entry all the same.
#[test]
fn an_entry_that_can_be_executed_is_no_program() {
    let fixture = Fixture::new();
    fixture.program("home/bin/pad", 0);
    fixture.entry("org.example.pad", "Exec=pad");
    fixture.program("home/bin/org.example.pad.desktop", 0);
    fixture.fill("home/.config/pad/file", 1);
    fixture.fill("home/.config/org.example.pad.desktop/file", 2);
    let found = fixture.on_linux();
    assert_eq!(found.applications(), ["org.example.pad.desktop"]);
    assert_eq!(found.sizes("org.example.pad.desktop"), ["data:program-name: 1"]);
}

/// 79. It has its data somewhere else, so the folder is that of another one.
#[test]
fn a_snap_is_not_recognized() {
    for link in [None, Some("home/bin/editor")] {
        let fixture = Fixture::new();
        fixture.program("usr/bin/snap", 1);
        fixture.link("snap/bin/editor", "usr/bin/snap");
        if let Some(link) = link {
            fixture.link(link, "snap/bin/editor");
        }
        fixture.service("editor", &fixture.path("snap/bin/editor").display().to_string());
        fixture.fill("home/.config/editor/file", 2);
        assert_eq!(fixture.on_linux().applications(), [""; 0], "{link:?}");
    }
}

/// Some systems keep `/snap` somewhere else, and Steam is in the table.
#[test]
fn a_snap_is_not_recognized_wherever_its_folder_is_and_whatever_its_name() {
    let fixture = Fixture::new();
    fixture.program("usr/bin/snap", 1);
    fixture.link("snap", "var/lib/snapd/snap");
    for name in ["editor", "steam"] {
        fixture.link(&format!("var/lib/snapd/snap/bin/{name}"), "usr/bin/snap");
        fixture.service(name, &fixture.path(&format!("snap/bin/{name}")).display().to_string());
    }
    fixture.fill("home/.config/editor/file", 2);
    fixture.fill("home/.local/share/Steam/file", 2);
    assert_eq!(fixture.on_linux().applications(), [""; 0]);
}

/// They are below one folder, which has another name than they have, and are still two packages.
#[test]
fn two_packages_of_node_can_have_programs_with_one_name() {
    for packages in ["usr/lib/node_modules", "usr/local/lib/node_modules", "usr/lib/node_modules/@example", "opt/maker"]
    {
        let fixture = Fixture::new();
        for package in ["one", "two"] {
            fixture.program(&format!("{packages}/{package}/tool"), 0);
        }
        fixture.link("usr/bin/tool", &format!("{packages}/one/tool"));
        fixture.service("tool", &fixture.path(&format!("{packages}/two/tool")).display().to_string());
        fixture.fill("home/.tool/file", 1);
        assert_eq!(fixture.on_linux().applications(), [""; 0], "{packages}");
    }
}

/// Then the id is about the script, however it is written.
#[test]
fn an_entry_or_service_for_a_script_is_not_about_what_runs_it() {
    let commands = [
        ("backup.bash", "bash /scripts/backup.bash"),
        ("backup.weekly.bash", "bash backup.weekly.bash"),
        ("backup.weekly.bash", "bash -e \"/my scripts/backup.weekly.bash\""),
        ("org.example.bash", "bash %h/scripts/backup.sh"),
        ("org.example.bash", "bash -c 'date; ls'"),
        ("org.example.bash", "bash /scripts/backup"),
        ("org.example.bash", "bash backup"),
        ("backup.bash", "bash -c backup"),
        ("backup.bash", "bash -cbackup"),
        ("backup.bash", "bash --init-file=backup"),
        ("backup.bash", "bash %k"),
    ];
    for (id, command) in commands {
        for is_entry in [true, false] {
            let fixture = Fixture::new();
            fixture.program("usr/bin/bash", 0);
            fixture.fill("home/.config/bash/file", 1);
            let command = command.replacen("bash", &fixture.path("usr/bin/bash").display().to_string(), 1);
            match is_entry {
                true => fixture.entry(id, &format!("Exec={command}\nName=Backup")),
                false => fixture.service(id, &command),
            }
            assert_eq!(fixture.on_linux().applications(), [""; 0], "{command}");
        }
    }
}

#[test]
fn an_entry_with_options_is_about_its_program() {
    for arguments in ["", " %U", " --new-window %F", " -b --verbose %u"] {
        let fixture = Fixture::new();
        fixture.program("usr/bin/terminal", 1);
        fixture.entry("org.example.terminal", &format!("Exec=terminal{arguments}"));
        fixture.fill("home/.config/terminal/file", 2);
        let sizes = fixture.on_linux().sizes("org.example.terminal.desktop");
        assert_eq!(sizes, ["program:itself: 1", "data:program-name: 2"], "{arguments}");
    }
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
    assert_eq!(found.sizes("code.desktop"), ["program:installed: 2", "data:program-name: 4", "cache:entry-name: 8"]);
    assert_eq!(found.names("code.desktop")[0], "The Code Editor");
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
    assert_eq!(found.sizes("pager.desktop"), ["program:itself: 1", "data:program-name: 2"]);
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
    assert_eq!(found.names("editor.desktop")[0], "Mine");
    assert_eq!(found.sizes("editor.desktop"), ["program:itself: 1", "data:program-name: 2"]);
}

#[test]
fn an_entry_can_be_called_like_what_its_command_links_to() {
    let fixture = Fixture::new();
    fixture.program("usr/bin/browser", 1);
    fixture.link("home/bin/browser-stable", "usr/bin/browser");
    fixture.entry("browser", "Exec=browser-stable %U");
    fixture.fill("home/.config/browser/file", 2);
    let found = fixture.on_linux();
    assert_eq!(found.sizes("browser.desktop"), ["program:itself: 1", "data:entry-name: 2"]);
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
    assert_eq!(found.applications(), ["browser.desktop"]);
    assert_eq!(found.sizes("browser.desktop"), ["program:itself: 1", "data:program-name: 1"]);
    assert_eq!(found.names("browser.desktop")[0], "The Browser");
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

/// Someone can write an entry for a script that starts Steam, and give it the window's name for the icon.
#[test]
fn an_application_with_a_window_named_steam_does_not_get_the_games() {
    for is_there in [true, false] {
        let fixture = Fixture::new();
        fixture.program("home/bin/launcher", 0);
        fixture.entry("launcher", "Exec=launcher\nStartupWMClass=Steam");
        fixture.fill("home/.local/share/Steam/file", 1);
        if is_there {
            fixture.program("usr/bin/steam", 0);
            fixture.entry("steam", "Exec=steam");
        }
        let expected: &[&str] = if is_there { &["steam"] } else { &[] };
        assert_eq!(fixture.on_linux().applications(), expected);
    }
}

/// Both start one file, so the name isn't doubtful, and it still leads to both.
#[test]
fn two_applications_with_one_program_leave_a_folder_to_neither() {
    let fixture = Fixture::new();
    fixture.program("opt/office/start", 1);
    for (name, title) in [("writer", "office"), ("painter", "Painter")] {
        fixture.link(&format!("usr/bin/{name}"), "opt/office/start");
        fixture.entry(name, &format!("Exec={name}\nName={title}\nStartupWMClass=Suite"));
    }
    fixture.fill("home/.config/Suite/file", 2);
    // One has the folder of the program, and without data it is no application for that (44).
    assert_eq!(fixture.on_linux().applications(), [""; 0]);
    fixture.fill("home/.config/writer/file", 4);
    let found = fixture.on_linux();
    assert_eq!(found.sizes("writer.desktop"), ["program:installed: 1", "data:program-name: 4"]);
    assert_eq!(found.everything_else(), 2);
}
