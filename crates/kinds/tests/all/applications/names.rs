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
        let found = fixture.on_linux();
        assert_eq!(
            found.sizes("org.example.commander.desktop"),
            ["program:itself: 1", "data:entry-name: 4"],
            "{other}"
        );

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

/// None of these is another program with the name.
#[test]
fn arguments_that_lead_to_no_program_leave_a_name_as_it_is() {
    for arguments in [
        "HOME/.config/notes",
        "--file=HOME/.config/notes/notes",
        "https://example.com/notes",
        "HOME/bin/notes",
        "~/bin/notes",
        "$H/bin/notes",
        "%h/bin/notes",
        "notes",
    ] {
        let fixture = Fixture::new();
        fixture.program("usr/bin/opener", 0);
        fixture.program("home/bin/notes", 1);
        fixture.write("home/.config/notes/notes", "no program");
        fixture.fill("home/.config/notes/file", 2);
        let arguments = arguments.replace("HOME/", &format!("{}/", fixture.home.display())).replace("$H/", "$HOME/");
        fixture.entry("something", &format!("Exec=opener {arguments}"));
        assert_eq!(fixture.on_linux().sizes("notes"), ["program:itself: 1", "data:program-name: 2"], "{arguments}");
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

/// None of these makes an application, and each shows that there is another program.
#[test]
fn a_program_that_the_system_or_the_desktop_starts_makes_a_name_doubtful() {
    for (file, group, command) in [
        ("home/.config/autostart/notes.desktop", "Desktop Entry", "Exec"),
        ("etc/xdg/autostart/notes.desktop", "Desktop Entry", "Exec"),
        ("etc/systemd/system/notes.service", "Service", "ExecStart"),
    ] {
        let fixture = Fixture::new();
        fixture.program("home/bin/notes", 0);
        fixture.program("home/apps/notes", 0);
        fixture.write(file, &format!("[{group}]\n{command}={}\n", fixture.path("home/apps/notes").display()));
        fixture.fill("home/.notes/file", 1);
        assert_eq!(fixture.on_linux().applications(), [""; 0], "{file}");
        // Alone it is no application either (44).
        fs::remove_file(fixture.path("home/bin/notes")).unwrap();
        assert_eq!(fixture.on_linux().applications(), [""; 0], "{file}");
    }
}

/// The entry is called like what it opens, and that is the same program.
#[test]
fn an_entry_that_starts_a_program_in_a_terminal_leaves_it_its_folder() {
    let fixture = Fixture::new();
    fixture.program("usr/bin/terminal", 0);
    fixture.program("home/bin/monitor", 1);
    fixture.entry("monitor", "Exec=terminal -e monitor\nName=Monitor");
    fixture.fill("home/.config/monitor/file", 2);
    assert_eq!(fixture.on_linux().sizes("monitor"), ["program:itself: 1", "data:program-name: 2"]);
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

/// They are below one folder, and still two packages.
#[test]
fn two_packages_of_node_can_have_programs_with_one_name() {
    for packages in ["usr/lib/node_modules", "usr/local/lib/node_modules"] {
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
        let fixture = Fixture::new();
        fixture.program("usr/bin/bash", 0);
        fixture.fill("home/.config/bash/file", 1);
        fixture.entry(id, &format!("Exec={command}\nName=Backup"));
        fixture.service(id, command);
        assert_eq!(fixture.on_linux().applications(), [""; 0], "{command}");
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

/// They are one package, so the name isn't doubtful, and it still leads to both.
#[test]
fn two_applications_of_one_package_can_leave_a_folder_to_neither() {
    let fixture = Fixture::new();
    // The last one owns the folder of the package, and without data it is no application for that (44).
    for name in ["writer", "painter", "office"] {
        let program = format!("opt/office/{name}");
        fixture.program(&program, 0);
        let entry = format!("Exec={}\nStartupWMClass=Suite", fixture.path(&program).display());
        fixture.entry(name, &entry);
    }
    fixture.fill("home/.config/Suite/file", 1);
    assert_eq!(fixture.on_linux().applications(), [""; 0]);
}
