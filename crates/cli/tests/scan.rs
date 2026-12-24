//! Runs the real program on a folder of its own.
#![expect(clippy::unwrap_used, reason = "a failed step must stop the test")]

use std::{
    ffi::OsStr,
    fs,
    io::Read,
    path::Path,
    process::{Command, Output, Stdio},
};

use serde_json::Value;
use tempfile::TempDir;

/// A home folder with 3 MB in the npm cache, 2 MB of them linked into the build output of a project.
fn home() -> TempDir {
    let home = tempfile::Builder::new().prefix("reclaim-").tempdir().unwrap();
    let write = |path: &str, bytes| {
        let path = home.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![7; bytes]).unwrap();
    };
    write(".npm/linked", 2_000_000);
    write(".npm/own", 1_000_000);
    write("app/package.json", 2);
    write("app/node_modules/own", 4_000_000);
    fs::hard_link(home.path().join(".npm/linked"), home.path().join("app/node_modules/linked")).unwrap();
    make_git_folder(&home.path().join("app/.git"));
    home
}

fn reclaim(home: &Path, arguments: &[&OsStr]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_reclaim"));
    command.env("HOME", home).arg("scan").args(arguments);
    command
}

fn run(home: &Path, arguments: &[&str]) -> Output {
    let arguments: Vec<_> = [home.as_os_str()].into_iter().chain(arguments.iter().map(OsStr::new)).collect();
    reclaim(home, &arguments).output().unwrap()
}

fn json(home: &Path, arguments: &[&str]) -> Value {
    let output = run(home, &[&["--json"], arguments].concat());
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    serde_json::from_slice(&output.stdout).unwrap()
}

fn make_git_folder(folder: &Path) {
    for name in ["objects", "refs"] {
        fs::create_dir_all(folder.join(name)).unwrap();
    }
    fs::write(folder.join("HEAD"), "ref: refs/heads/main\n").unwrap();
}

#[test]
fn the_json_has_every_row_and_they_add_up() {
    let home = home();
    let scan = json(home.path(), &[]);
    let number = |value: &Value| value.as_u64().unwrap();
    let units: u64 = scan["units"].as_array().unwrap().iter().map(|unit| number(&unit["size"])).sum();
    let rest = number(&scan["everything_else"]) + number(&scan["remainder"]);
    assert_eq!(units + rest + number(&scan["disk"]["free"]), number(&scan["disk"]["size"]));

    let names: Vec<_> = scan["units"].as_array().unwrap().iter().map(|unit| &unit["name"]).collect();
    assert_eq!(names, ["app", "Node"]);
    let node = &scan["units"][1];
    assert_eq!((&node["kind"], &node["key"]), (&"Package caches".into(), &"Package caches:Node".into()));
    assert_eq!(node["parts"][0]["key"], "Package caches:Node#cache:npm");
    assert_eq!(node["parts"][0]["finding"], "grows_back");
}

#[test]
fn a_selection_is_answered_as_a_whole() {
    let home = home();
    let app = home.path().canonicalize().unwrap().join("app").display().to_string();
    let modules = format!("Git projects:{app}/.git#build:Node:{app}");
    let frees = |keys: &[&str]| {
        let arguments: Vec<_> = keys.iter().flat_map(|key| ["--select", key]).collect();
        json(home.path(), &arguments)["selection"]["at_most"].as_u64().unwrap() / 1_000_000
    };
    let npm = "Package caches:Node#cache:npm";
    assert_eq!((frees(&[npm]), frees(&[&modules]), frees(&[npm, &modules])), (1, 4, 7));
    assert_eq!(frees(&["Package caches:Node"]), 1);
}

/// A project called `app#history` is not the history of `app`, and a name with a new line is not one
/// that has the text for it.
#[test]
fn a_key_means_one_thing() {
    let home = home();
    fs::rename(home.path().join("app/.git"), home.path().join("app/repo")).unwrap();
    fs::rename(home.path().join("app"), home.path().join("one")).unwrap();
    for name in ["repo#history", "repo\n", "repo\\u{a}", "repo%23history"] {
        make_git_folder(&home.path().join("one").join(name));
    }
    let scan = json(home.path(), &[]);
    let units = scan["units"].as_array().unwrap();
    let keys = units.iter().flat_map(|unit| {
        [&unit["key"]].into_iter().chain(unit["parts"].as_array().unwrap().iter().map(|part| &part["key"]))
    });
    let mut keys: Vec<_> = keys.map(Value::to_string).collect();
    let all = keys.len();
    keys.sort();
    keys.dedup();
    assert_eq!((all, keys.iter().filter(|key| key.contains("repo")).count()), (keys.len(), 10), "{keys:?}");
}

#[test]
fn an_unknown_key_is_an_error_after_the_result() {
    let home = home();
    let output = run(home.path(), &["--select", "Package caches:Nod"]);
    assert!(!output.status.success() && String::from_utf8_lossy(&output.stderr).contains("Package caches:Nod"));
    assert!(String::from_utf8_lossy(&output.stdout).contains("Size of the disk"));
}

#[test]
fn the_table_lists_units_the_other_rows_and_parts_on_request() {
    let home = home();
    let table = |arguments: &[&str]| String::from_utf8(run(home.path(), arguments).stdout).unwrap();
    let short = table(&[]);
    for row in ["Node", "Everything else", "Free space", "Outside this folder", "Size of the disk"] {
        assert!(short.contains(row), "{row} is missing from\n{short}");
    }
    assert!(!short.contains("npm cache"));
    assert!(table(&["--parts"]).contains("npm cache"));
}

#[test]
fn without_git_the_scan_works_and_says_so_once() {
    let home = home();
    for project in ["visible", ".hidden/one", ".hidden/two"] {
        make_git_folder(&home.path().join(project).join(".git"));
    }
    let path = [home.path().as_os_str(), OsStr::new("--json")];
    let output = reclaim(home.path(), &path).env("PATH", "").output().unwrap();
    let scan: Value = serde_json::from_slice(&output.stdout).unwrap();
    let names: Vec<_> = scan["units"].as_array().unwrap().iter().map(|unit| unit["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"visible") && names.len() == 3, "{names:?}");
    let warnings: Vec<_> = scan["warnings"].as_array().unwrap().iter().map(|warning| &warning["message"]).collect();
    let about_git = |message: &&&Value| !message.as_str().unwrap().starts_with("Files that couldn't be asked");
    assert_eq!(warnings.iter().filter(about_git).count(), 1, "{warnings:?}");
}

/// Trap 19. macOS doesn't accept such names.
#[cfg(target_os = "linux")]
#[test]
fn a_path_that_is_not_text_reaches_every_output() {
    use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};

    let home = home();
    let folder = home.path().join(OsStr::from_bytes(b"closed-\xff"));
    fs::create_dir(&folder).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
    make_git_folder(&home.path().join(OsStr::from_bytes(b"project-\xfe/.git")));

    let scan = json(home.path(), &[]);
    let table = String::from_utf8(run(home.path(), &[]).stdout).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();

    assert!(scan["unreadable"][0]["path"].as_str().unwrap().ends_with("closed-\\xFF"));
    let names: Vec<_> = scan["units"].as_array().unwrap().iter().map(|unit| unit["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"project-\\xFE"), "{names:?}");
    assert!(table.contains("closed-\\xFF") && table.contains("project-\\xFE"));
}

/// A downloaded folder could otherwise forge a row, or hide one.
#[test]
fn a_name_can_not_change_what_the_terminal_shows() {
    let home = home();
    make_git_folder(&home.path().join("evil\n\x1b[31m  0 B  forged\u{202e}/.git"));
    // Git repeats the name in its message about this one.
    let broken = home.path().join(".hidden/evil\n\x1b[31m\u{202e}/.git");
    make_git_folder(&broken);
    fs::write(broken.join("config"), "[core\n").unwrap();
    for arguments in [&["--parts"][..], &["--json"]] {
        let output = String::from_utf8(run(home.path(), arguments).stdout).unwrap();
        assert!(!output.contains(['\x1b', '\u{202e}']) && output.contains("[31m  0 B  forged"));
        assert!(output.contains("couldn't be checked"), "{output}");
        assert!(!output.lines().any(|line| line.starts_with("\u{1b}") || line.starts_with("  0 B  forged")));
    }
}

/// Trap 18.
#[test]
fn a_mistyped_or_empty_folder_is_an_error_and_prints_no_result() {
    let home = home();
    fs::create_dir(home.path().join("empty")).unwrap();
    for folder in ["mistyped", "empty", ""] {
        let path = if folder.is_empty() { folder.into() } else { home.path().join(folder) };
        let output = reclaim(home.path(), &[path.as_os_str(), OsStr::new("--json")]).output().unwrap();
        assert!(!output.status.success() && output.stdout.is_empty(), "{folder:?}");
        assert!(!output.stderr.is_empty());
    }
}

#[test]
fn a_reader_that_stops_early_is_not_an_error() {
    let home = home();
    for number in 0..3000 {
        let environment = home.path().join(format!("project-{number}/node_modules"));
        fs::create_dir_all(&environment).unwrap();
        fs::write(environment.with_file_name("package.json"), "{}").unwrap();
    }
    let mut command = reclaim(home.path(), &[home.path().as_os_str(), OsStr::new("--parts")]);
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdout.take().unwrap().read_exact(&mut [0; 10]).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}
