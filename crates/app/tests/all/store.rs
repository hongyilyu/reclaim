//! What is saved, what isn't, and what happens to a file that isn't ours.

use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    sync::Arc,
    thread,
    time::{Duration, SystemTime},
};

use reclaim_app::{
    Checked, Setup,
    store::{Done, Error, Saved, Store, read, remember, save},
};
use reclaim_core::{Options, Progress, Scan};
use reclaim_kinds::ALL;
use rusqlite::Connection;

use crate::fixture::{Fixture, Same, scan};

fn last() -> Checked {
    Checked::new(scan()).unwrap()
}

fn read_again(setup: &Setup) -> Option<Checked> {
    read(setup).unwrap().last.unwrap()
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
    assert_eq!(read_again(&fixture.setup()), None);
    let last = last();
    save(&fixture.setup(), &last).unwrap();
    let again = read_again(&fixture.setup()).unwrap();
    assert_eq!(again, last);

    let holders: Vec<usize> = (0..7).collect();
    let asked = [&holders[..1], &holders[1..3], &holders[2..6], &holders];
    assert_eq!(asked.map(|asked| again.frees(asked)), asked.map(|asked| last.frees(asked)));
    assert_eq!((again.sizes(), again.remainder()), (last.sizes(), last.remainder()));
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
    let last = Checked::new(scan).unwrap();
    save(&fixture.setup(), &last).unwrap();
    assert_eq!(read_again(&fixture.setup()), Some(last));
}

#[test]
fn a_new_scan_replaces_only_the_one_of_the_same_folder() {
    let fixture = Fixture::new();
    let setup = fixture.setup();
    let setups = [
        setup.clone(),
        Setup { folder: None, ..setup.clone() },
        Setup { folder: Some(fixture.path("home/app")), ..setup.clone() },
        Setup { home: fixture.path("other"), ..setup.clone() },
    ];
    let made = |number| {
        let made = SystemTime::UNIX_EPOCH + Duration::from_secs(number);
        Checked::new(Scan { made, ..scan() }).unwrap()
    };
    for (setup, number) in setups.iter().zip(1..) {
        assert_eq!(read_again(setup), None);
        save(setup, &made(number)).unwrap();
    }
    save(&setup, &made(9)).unwrap();
    assert_eq!(setups.map(|setup| read_again(&setup).unwrap()), [9, 2, 3, 4].map(made));
    let count: i64 = open(&fixture).query_row("SELECT count(*) FROM scans", [], |row| row.get(0)).unwrap();
    assert_eq!(count, 4);
}

#[test]
fn only_the_user_can_read_what_is_saved() {
    let fixture = Fixture::new();
    let mode = |path: &str| fs::metadata(fixture.path(path)).unwrap().permissions().mode() & 0o777;
    save(&fixture.setup(), &last()).unwrap();
    assert_eq!([mode("data"), mode("data/reclaim.sqlite"), mode("data/lock")], [0o700, 0o600, 0o600]);
}

/// Someone can end the app after it made the file and before it wrote anything. Anybody could make such a file.
#[test]
fn an_empty_file_becomes_a_database_that_only_the_user_can_read() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.path("data")).unwrap();
    let file = fixture.path("data/reclaim.sqlite");
    fs::write(&file, "").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    save(&fixture.setup(), &last()).unwrap();
    assert_eq!(read_again(&fixture.setup()), Some(last()));
    assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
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
        assert!(matches!(read(&fixture.setup()), Err(Error::Foreign(_))), "{content}");
        let error = save(&fixture.setup(), &last()).unwrap_err();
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
    save(&fixture.setup(), &last()).unwrap();
    let database = open(&fixture);
    let version = |name: &str| database.query_row(name, [], |row| row.get::<_, i64>(0)).unwrap();
    let migrations = version("SELECT count(*) FROM migrations");
    assert_eq!(version("PRAGMA user_version"), migrations);
    database.execute_batch(&format!("PRAGMA user_version = {}", migrations + 1)).unwrap();
    drop(database);

    let before = state(&fixture);
    for error in [read(&fixture.setup()).unwrap_err(), save(&fixture.setup(), &last()).unwrap_err()] {
        assert!(matches!(error, Error::Newer(_)), "{error}");
    }
    assert_eq!(state(&fixture), before);
}

#[test]
fn a_damaged_file_is_told_and_kept() {
    let fixture = Fixture::new();
    save(&fixture.setup(), &last()).unwrap();
    let file = fixture.path("data/reclaim.sqlite");
    let mut content = fs::read(&file).unwrap();
    content[100..].fill(0xa5);
    fs::write(&file, content).unwrap();
    let before = state(&fixture);
    for error in [read(&fixture.setup()).unwrap_err(), save(&fixture.setup(), &last()).unwrap_err()] {
        assert!(matches!(error, Error::Damaged(_)), "{error}");
    }
    assert_eq!(state(&fixture), before);
}

/// Someone can change what is in the database, and a version without a kind can find it there.
#[test]
fn a_scan_that_can_not_be_right_is_told_and_replaced_by_the_next() {
    let fixture = Fixture::new();
    let setup = fixture.setup();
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
        ("\"units\":", "\"unit\":"),
    ];
    for (from, to) in changes {
        save(&setup, &last()).unwrap();
        let database = open(&fixture);
        let changed = database
            .execute("UPDATE scans SET scan = replace(scan, ?1, ?2) WHERE instr(scan, ?1) > 0", [from, to])
            .unwrap();
        drop(database);
        assert_eq!(changed, 1, "{from} isn't saved");
        assert!(matches!(read(&setup).unwrap().last, Err(Error::BadScan(_))), "{to}");
    }
    save(&setup, &last()).unwrap();
    assert_eq!(read_again(&setup), Some(last()));
}

#[test]
fn a_kind_that_is_gone_is_told() {
    static OTHERS: [&dyn reclaim_core::Kind; 1] = [&Same("Games")];
    let fixture = Fixture::new();
    save(&fixture.setup(), &last()).unwrap();
    let error = read(&fixture.setup_with(&OTHERS)).unwrap().last.unwrap_err();
    assert!(matches!(&error, Error::BadScan(problem) if problem.contains("Package caches")), "{error}");
}

#[test]
fn a_data_folder_that_can_not_be_written_still_shows_the_last_scan() {
    let fixture = Fixture::new();
    let last = last();
    save(&fixture.setup(), &last).unwrap();
    let allow = |path: &str, mode| fs::set_permissions(fixture.path(path), fs::Permissions::from_mode(mode)).unwrap();
    for (folder, file) in [(0o500, 0o600), (0o500, 0o400), (0o700, 0o400)] {
        allow("data/reclaim.sqlite", file);
        allow("data", folder);
        let (saved, again) = (save(&fixture.setup(), &last), read(&fixture.setup()));
        allow("data", 0o700);
        // In plain words, without the query.
        let problem = saved.unwrap_err().to_string();
        assert!(
            problem.ends_with("can't be used: attempt to write a readonly database"),
            "{folder:o} {file:o} {problem}"
        );
        assert_eq!(again.unwrap().last.unwrap().as_ref(), Some(&last), "{folder:o} {file:o}");
    }
}

#[test]
fn a_data_folder_that_can_not_be_made_is_an_error_with_its_name() {
    let fixture = Fixture::new();
    fs::write(fixture.path("file"), "").unwrap();
    let setup = Setup { data: fixture.path("file/data"), ..fixture.setup() };
    assert!(read(&setup).unwrap_err().to_string().contains("file/data"));
}

/// Such as one that was stopped in the middle of its work.
#[test]
fn a_copy_that_never_lets_go_is_told() {
    let fixture = Fixture::new();
    save(&fixture.setup(), &last()).unwrap();
    let lock = fs::File::open(fixture.path("data/lock")).unwrap();
    lock.lock().unwrap();
    assert!(matches!(read(&fixture.setup()), Err(Error::Busy(_))));
    drop(lock);
    assert_eq!(read_again(&fixture.setup()), Some(last()));
}

/// As if it was made so many seconds later.
fn later(seconds: u64) -> Checked {
    let scan = scan();
    Checked::new(Scan { made: scan.made + Duration::from_secs(seconds), ..scan }).unwrap()
}

/// Trap 22. On a busy disk a copy can give up on the others (85). Nothing else may go wrong, and what one has saved
/// isn't lost.
#[test]
fn many_copies_can_start_at_once() {
    fn unless_busy<T>(result: Result<T, Error>) -> Option<T> {
        match result {
            Err(Error::Busy(_)) => None,
            result => Some(result.unwrap()),
        }
    }
    let fixture = Fixture::new();
    let copy = |number| {
        let setup = fixture.setup();
        move || {
            unless_busy(read(&setup));
            let scan = later(number);
            unless_busy(save(&setup, &scan)).map(|()| scan)
        }
    };
    let copies: Vec<_> = (0..8).map(|number| thread::spawn(copy(number))).collect();
    let saved: Vec<_> = copies.into_iter().filter_map(|copy| copy.join().unwrap()).collect();
    // The last one that asks only has to wait for others that save.
    assert!(!saved.is_empty());
    assert!(saved.contains(&read_again(&fixture.setup()).unwrap()));
    assert!(!fixture.path("data/reclaim.sqlite-journal").exists());
}

/// Each could have to wait for another copy, and closing the window waits for all of them.
#[test]
fn only_the_newest_of_what_waits_is_saved() {
    let fixture = Fixture::new();
    save(&fixture.setup(), &last()).unwrap();
    let lock = fs::File::open(fixture.path("data/lock")).unwrap();
    lock.lock().unwrap();
    let (mut store, results) = Store::start(fixture.setup());
    for number in 1..=3 {
        store.save(later(number));
        store.remember(number.to_string());
    }
    drop(lock);
    store.finish();
    assert!(matches!(results.try_recv(), Ok(Done::Read(Ok(Saved { last: Ok(Some(scan)), .. }))) if scan == last()));
    assert!(matches!(results.try_recv(), Ok(Done::Saved(Ok(())))));
    assert!(matches!(results.try_recv(), Ok(Done::Remembered(Ok(())))));
    assert!(results.try_recv().is_err());
    let saved = read(&fixture.setup()).unwrap();
    assert_eq!((saved.last.unwrap(), saved.remembered.as_deref()), (Some(later(3)), Some("3")));
}

#[test]
fn what_a_view_remembers_is_the_same_for_every_folder_and_the_last_one_counts() {
    let fixture = Fixture::new();
    let setup = fixture.setup();
    assert_eq!(read(&setup).unwrap().remembered, None);
    for what in ["one", "", "two \u{1f389}\n"] {
        remember(&setup, what).unwrap();
        let other = Setup { folder: None, home: fixture.path("other"), ..setup.clone() };
        assert_eq!(read(&other).unwrap().remembered.as_deref(), Some(what));
    }
    // It is still there when the scan can't be used.
    save(&setup, &last()).unwrap();
    open(&fixture).execute("UPDATE scans SET scan = 'none'", []).unwrap();
    let saved = read(&setup).unwrap();
    assert!(matches!(saved.last, Err(Error::BadScan(_))) && saved.remembered.is_some());
}

/// The first version had only the scans.
#[test]
fn a_database_from_an_older_version_keeps_its_scan() {
    let fixture = Fixture::new();
    save(&fixture.setup(), &last()).unwrap();
    let database = open(&fixture);
    let older =
        "DROP TABLE settings; DELETE FROM migrations WHERE migration LIKE '%settings%'; PRAGMA user_version = 1";
    database.execute_batch(older).unwrap();
    drop(database);
    let saved = read(&fixture.setup()).unwrap();
    assert_eq!((saved.last.unwrap(), saved.remembered), (Some(last()), None));
    remember(&fixture.setup(), "one").unwrap();
    assert_eq!(read(&fixture.setup()).unwrap().remembered.as_deref(), Some("one"));
    let version: i64 = open(&fixture).query_row("PRAGMA user_version", [], |row| row.get(0)).unwrap();
    assert_eq!(version, 2);
}
