//! What is saved, what isn't, and what happens to a file that isn't ours.

use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, SystemTime},
};

use reclaim_app::{
    Checked, Last,
    store::{Error, Place, read, save},
};
use reclaim_core::{Kind, Options, Progress, Scan};
use reclaim_kinds::ALL;
use rusqlite::Connection;

use crate::fixture::{Fixture, last, scan};

fn read_again(place: &Place) -> Option<Last> {
    read(place, ALL).unwrap()
}

fn open(fixture: &Fixture) -> Connection {
    Connection::open(fixture.path("data/reclaim.sqlite")).unwrap()
}

/// The content of every file in the data folder, and everything about each that opening it could change.
fn state(fixture: &Fixture) -> Vec<(String, Vec<u8>, u32, i64, i64, u64)> {
    let mut files: Vec<_> = fs::read_dir(fixture.path("data")).unwrap().map(|entry| entry.unwrap()).collect();
    files.retain(|file| file.file_name() != "lock");
    files.sort_by_key(fs::DirEntry::file_name);
    let state = |file: &fs::DirEntry| {
        let about = file.metadata().unwrap();
        let name = file.file_name().into_string().unwrap();
        (name, fs::read(file.path()).unwrap(), about.mode(), about.mtime_nsec(), about.ctime_nsec(), about.ino())
    };
    files.iter().map(state).collect()
}

#[test]
fn a_saved_scan_is_the_same_as_before() {
    let fixture = Fixture::new();
    assert_eq!(read_again(&fixture.place()), None);
    let last = last();
    save(&fixture.place(), &last).unwrap();
    let again = read_again(&fixture.place()).unwrap();
    assert_eq!(again, last);

    let holders: Vec<usize> = (0..7).collect();
    let asked = [&holders[..1], &holders[1..3], &holders[2..6], &holders];
    assert_eq!(asked.map(|asked| again.scan.frees(asked)), asked.map(|asked| last.scan.frees(asked)));
    assert_eq!((again.scan.sizes(), again.scan.remainder()), (last.scan.sizes(), last.scan.remainder()));
}

#[test]
fn a_real_scan_keeps_every_limit_and_is_the_same_after_a_restart() {
    let fixture = Fixture::new();
    fixture.project("line\nbreak", 1);
    #[cfg(target_os = "linux")]
    {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let odd = fixture.path("home").join(OsStr::from_bytes(b"project-\xff"));
        fs::rename(fixture.path("home/line\nbreak"), odd).unwrap();
        fixture.project("line\nbreak", 1);
    }
    let setup = fixture.setup();
    let options = Options { folder: setup.folder, home: setup.home, threads: 4 };
    let scan = reclaim_core::scan(ALL, &options, &Arc::new(Progress::default())).unwrap();
    assert!(scan.units.len() >= 3);
    let last = Last { scan: Checked::new(scan).unwrap(), made: SystemTime::now() };
    save(&fixture.place(), &last).unwrap();
    assert_eq!(read_again(&fixture.place()), Some(last));
}

#[test]
fn a_new_scan_replaces_only_the_one_of_the_same_folder() {
    let fixture = Fixture::new();
    let place = fixture.place();
    let places = [
        place.clone(),
        Place { folder: None, ..place.clone() },
        Place { folder: Some(fixture.path("home/app")), ..place.clone() },
        Place { home: fixture.path("other"), ..place.clone() },
    ];
    let made = |number: u64| Last { made: SystemTime::UNIX_EPOCH + Duration::from_secs(number), ..last() };
    for (place, number) in places.iter().zip(1..) {
        assert_eq!(read_again(place), None);
        save(place, &made(number)).unwrap();
    }
    save(&place, &made(9)).unwrap();
    assert_eq!(places.map(|place| read_again(&place).unwrap()), [9, 2, 3, 4].map(made));
    let count: i64 = open(&fixture).query_row("SELECT count(*) FROM scans", [], |row| row.get(0)).unwrap();
    assert_eq!(count, 4);
}

#[test]
fn only_the_user_can_read_what_is_saved() {
    let fixture = Fixture::new();
    let mode = |path: &str| fs::metadata(fixture.path(path)).unwrap().permissions().mode() & 0o777;
    save(&fixture.place(), &last()).unwrap();
    assert_eq!([mode("data"), mode("data/reclaim.sqlite"), mode("data/lock")], [0o700, 0o600, 0o600]);
}

/// Trap 28.
#[test]
fn a_file_that_is_not_ours_stays_as_it_is() {
    let fixture = Fixture::new();
    let data = fixture.path("data");
    fs::create_dir(&data).unwrap();
    let file = data.join("reclaim.sqlite");
    let check = |content: &str| {
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        let before = state(&fixture);
        assert!(matches!(read(&fixture.place(), ALL), Err(Error::Foreign(_))), "{content}");
        let error = save(&fixture.place(), &last()).unwrap_err();
        assert!(matches!(error, Error::Foreign(_)) && error.to_string().contains("isn't from reclaim"), "{content}");
        assert_eq!(state(&fixture), before, "{content}");
        fs::remove_file(&file).unwrap();
    };
    fs::write(&file, "My notes").unwrap();
    check("a text");
    fs::write(&file, b"SQLite format 3\0").unwrap();
    check("the start of a database");
    let database = Connection::open(&file).unwrap();
    database.execute_batch("CREATE TABLE scans (id INTEGER); INSERT INTO scans VALUES (7)").unwrap();
    drop(database);
    check("the database of another program");
}

#[test]
fn a_database_from_a_newer_version_stays_as_it_is() {
    let fixture = Fixture::new();
    save(&fixture.place(), &last()).unwrap();
    let database = open(&fixture);
    let version = |name: &str| database.query_row(name, [], |row| row.get::<_, i64>(0)).unwrap();
    let migrations = version("SELECT count(*) FROM migrations");
    assert_eq!(version("PRAGMA user_version"), migrations);
    database.execute_batch(&format!("PRAGMA user_version = {}", migrations + 1)).unwrap();
    drop(database);

    let before = state(&fixture);
    for error in [read(&fixture.place(), ALL).unwrap_err(), save(&fixture.place(), &last()).unwrap_err()] {
        assert!(matches!(error, Error::Newer(_)), "{error}");
    }
    assert_eq!(state(&fixture), before);
}

#[test]
fn a_damaged_file_is_told_and_kept() {
    let fixture = Fixture::new();
    save(&fixture.place(), &last()).unwrap();
    let file = fixture.path("data/reclaim.sqlite");
    let mut content = fs::read(&file).unwrap();
    content[100..].fill(0xa5);
    fs::write(&file, content).unwrap();
    let before = state(&fixture);
    for error in [read(&fixture.place(), ALL).unwrap_err(), save(&fixture.place(), &last()).unwrap_err()] {
        assert!(matches!(error, Error::Damaged(_)), "{error}");
    }
    assert_eq!(state(&fixture), before);
}

/// Someone can change what is in the database, and a version without a kind can find it there.
#[test]
fn a_scan_that_can_not_be_right_is_told_and_replaced_by_the_next() {
    let fixture = Fixture::new();
    let place = fixture.place();
    let changes = [
        ("\"key\":\"branch\"", "\"key\":\"history\""),
        ("\"key\":\"Node\"", "\"key\":\"No\\u0000de\""),
        ("\"key\":\"Node\"", "\"key\":\"\""),
        ("\"holder\":5", "\"holder\":50"),
        ("\"first\":1", "\"first\":2"),
        ("\"bytes\":1000}", "\"bytes\":1125899906842625}"),
        ("\"size\":1125899906842624", "\"size\":1125899906842625"),
        ("\"size\":1125899906842624", "\"size\":-1"),
        ("\"kind\":\"Applications\"", "\"kind\":\"Games\""),
        ("\"secs\":86400", "\"secs\":18446744073709551615"),
        ("\"is_whole_disk\":false", "\"is_whole_disk\":0"),
        ("\"scan\":", "\"scam\":"),
    ];
    for (from, to) in changes {
        save(&place, &last()).unwrap();
        let database = open(&fixture);
        let changed = database
            .execute("UPDATE scans SET content = replace(content, ?1, ?2) WHERE instr(content, ?1) > 0", [from, to])
            .unwrap();
        drop(database);
        assert_eq!(changed, 1, "{from} isn't saved");
        assert!(matches!(read(&place, ALL), Err(Error::BadScan(_))), "{to}");
    }
    let last = last();
    save(&place, &last).unwrap();
    assert_eq!(read_again(&place), Some(last));
}

#[test]
fn a_kind_that_is_gone_is_told() {
    let fixture = Fixture::new();
    save(&fixture.place(), &last()).unwrap();
    let kinds: Vec<&dyn Kind> = ALL.iter().copied().filter(|kind| kind.name() != "Applications").collect();
    assert!(matches!(read(&fixture.place(), &kinds), Err(Error::BadScan(problem)) if problem.contains("Applications")));
}

#[test]
fn a_data_folder_that_can_not_be_written_still_shows_the_last_scan() {
    let fixture = Fixture::new();
    let last = last();
    save(&fixture.place(), &last).unwrap();
    let allow = |path: &str, mode| fs::set_permissions(fixture.path(path), fs::Permissions::from_mode(mode)).unwrap();
    for (folder, file) in [(0o500, 0o600), (0o500, 0o400), (0o700, 0o400)] {
        allow("data/reclaim.sqlite", file);
        allow("data", folder);
        let (saved, again) = (save(&fixture.place(), &self::last()), read(&fixture.place(), ALL));
        allow("data", 0o700);
        assert!(saved.is_err(), "{folder:o} {file:o}");
        assert_eq!(again.unwrap().as_ref(), Some(&last), "{folder:o} {file:o}");
    }
}

#[test]
fn a_data_folder_that_can_not_be_made_is_an_error_with_its_name() {
    let fixture = Fixture::new();
    fs::write(fixture.path("file"), "").unwrap();
    let place = Place { data: fixture.path("file/data"), ..fixture.place() };
    assert!(read(&place, ALL).unwrap_err().to_string().contains("file/data"));
}

/// Someone can end the app after it made the file and before it wrote anything.
#[test]
fn an_empty_file_is_a_new_database() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.path("data")).unwrap();
    fs::write(fixture.path("data/reclaim.sqlite"), "").unwrap();
    let last = last();
    save(&fixture.place(), &last).unwrap();
    assert_eq!(read_again(&fixture.place()), Some(last));
}

/// Trap 22.
#[test]
fn many_copies_can_start_at_once() {
    let fixture = Fixture::new();
    let saved = scan();
    let copy = |number: u64| {
        let (place, scan): (Place, Scan) = (fixture.place(), saved.clone());
        move || {
            read(&place, ALL).unwrap();
            let made = SystemTime::UNIX_EPOCH + Duration::from_secs(number);
            save(&place, &Last { scan: Checked::new(scan).unwrap(), made }).unwrap();
            read(&place, ALL).unwrap().unwrap()
        }
    };
    let copies: Vec<_> = (0..8).map(|number| thread::spawn(copy(number))).collect();
    for copy in copies {
        assert_eq!(*copy.join().unwrap().scan, saved);
    }
    assert!(!Path::new(&fixture.path("data/reclaim.sqlite-journal")).exists());
}
