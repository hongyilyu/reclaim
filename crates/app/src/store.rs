//! Keeps the last good scan of each folder in a database, and what the view wants to remember, on a thread of its own.
//!
//! The database is only open while something is read or written, and by one copy of the app at a time. So two copies
//! can start at once, and if both scan, the scan that ends last is kept.

use std::{
    fs::{self, DirBuilder, File, OpenOptions, Permissions, TryLockError},
    io::{self, Read},
    iter,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use async_channel::{Receiver, Sender};
use laravel::{
    Application,
    config::{
        Env,
        database::{ConnectionConfig, SqliteJournalMode, SqliteOptions, SqliteSynchronous},
    },
    db,
};
use reclaim_core::{Scan, text};

use crate::{Checked, Setup};

db::migrations!(fn migrations = "database/migrations");

const FILE: &str = "reclaim.sqlite";
const LOCK: &str = "lock";
/// Marks the file as a database of this app. SQLite has a place for this in every file.
const OURS: u32 = u32::from_be_bytes(*b"RCLM");
/// How long another copy of the app may have the database.
const PATIENCE: Duration = Duration::from_secs(3);

/// Why something can't be read or saved.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The system said no.
    #[error("{} can't be used: {source}", text(path))]
    System {
        /// The file or folder.
        path: PathBuf,
        /// What the system said.
        source: io::Error,
    },
    /// There is a file where the database should be, and it is something else.
    #[error("{} isn't from reclaim, so it stays as it is", text(.0))]
    Foreign(PathBuf),
    /// A newer version of the app wrote it.
    #[error("{} is from a newer version of reclaim, so it stays as it is", text(.0))]
    Newer(PathBuf),
    /// Another copy of the app has had it for too long.
    #[error("another copy of reclaim has had {} for too long", text(.0))]
    Busy(PathBuf),
    /// SQLite or Laravel can't work with it.
    #[error("{} can't be used: {problem}", text(path))]
    Database {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        problem: String,
    },
    /// SQLite can't make sense of the file.
    #[error("{} is damaged. Remove it to start over", text(.0))]
    Damaged(PathBuf),
    /// The scan in the database can't be used. The next one replaces it.
    #[error("the saved scan is damaged: {0}")]
    BadScan(String),
}

/// What the thread has done.
pub enum Done {
    /// It looked for what is saved. This comes once, before anything else.
    Read(Result<Saved, Error>),
    /// It saved a scan, the newest of those that waited.
    Saved(Result<(), Error>),
    /// It saved what the view wants to remember.
    Remembered(Result<(), Error>),
}

/// What is in the database.
#[derive(Debug)]
pub struct Saved {
    /// The last good scan, if there is one. It can be damaged while everything else is fine.
    pub last: Result<Option<Checked>, Error>,
    /// What the view wanted to remember last.
    pub remembered: Option<String>,
}

/// What to save.
enum Save {
    Scan(Checked),
    Remember(String),
}

/// The thread, and what connects it to the window.
pub struct Store {
    work: Sender<Save>,
    thread: Option<JoinHandle<()>>,
}

impl Store {
    /// Starts the thread, which reads what is saved first.
    #[must_use]
    pub fn start(setup: Setup) -> (Self, Receiver<Done>) {
        let (work, new) = async_channel::unbounded();
        let (done, results) = async_channel::unbounded();
        let run = move || {
            // Nobody listens anymore once the window is closed. What is left is saved all the same.
            _ = done.send_blocking(Done::Read(read(&setup)));
            while let Ok(next) = new.recv_blocking() {
                // Only the newest of each counts, and each could have to wait for another copy.
                let (mut scan, mut what) = (None, None);
                for save_it in iter::once(next).chain(iter::from_fn(|| new.try_recv().ok())) {
                    match save_it {
                        Save::Scan(newer) => scan = Some(newer),
                        Save::Remember(newer) => what = Some(newer),
                    }
                }
                if let Some(scan) = scan {
                    _ = done.send_blocking(Done::Saved(save(&setup, &scan)));
                }
                if let Some(what) = what {
                    _ = done.send_blocking(Done::Remembered(remember(&setup, &what)));
                }
            }
        };
        (Self { work, thread: Some(thread::spawn(run)) }, results)
    }

    /// Saves a scan in place of the last one of the same folder.
    pub fn save(&self, scan: Checked) {
        // The thread only ends with `finish`.
        _ = self.work.try_send(Save::Scan(scan));
    }

    /// Saves what the view wants to remember, in place of what it was before.
    pub fn remember(&self, what: String) {
        _ = self.work.try_send(Save::Remember(what));
    }

    /// Waits until everything is saved, and ends the thread.
    pub fn finish(&mut self) {
        self.work.close();
        if let Some(thread) = self.thread.take() {
            _ = thread.join();
        }
    }
}

/// Everything that is saved.
///
/// # Errors
///
/// Fails if the database can't be used.
pub fn read(setup: &Setup) -> Result<Saved, Error> {
    let (folder, home) = key(setup);
    let (json, remembered) = in_database(&setup.data, async move || {
        let scan = db::query!("SELECT scan FROM scans WHERE folder = {folder} AND home = {home}");
        let remembered = db::query!("SELECT value FROM settings WHERE name = {REMEMBERED}");
        Ok((scan.scalar::<String>().await?, remembered.scalar::<String>().await?))
    })?;
    let parse = |json: String| {
        let scan = Scan::from_json(&json, setup.kinds).map_err(|error| Error::BadScan(error.to_string()))?;
        Checked::new(scan).map_err(|error| Error::BadScan(error.to_string()))
    };
    Ok(Saved { last: json.map(parse).transpose(), remembered })
}

/// Puts a scan in place of the last one of the same folder. If anything goes wrong, that one stays.
///
/// # Errors
///
/// Fails if the database can't be written.
pub fn save(setup: &Setup, scan: &Checked) -> Result<(), Error> {
    let (folder, home) = key(setup);
    let json = serde_json::to_string(&**scan);
    in_database(&setup.data, async move || {
        let json = json?;
        // One statement is a transaction of its own.
        db::query!(
            "INSERT INTO scans (folder, home, scan) VALUES ({folder}, {home}, {json})
             ON CONFLICT (folder, home) DO UPDATE SET scan = excluded.scan"
        )
        .insert()
        .await?;
        Ok(())
    })
}

/// Puts what the view wants to remember in place of what it was before. It is the same for every folder.
///
/// # Errors
///
/// Fails if the database can't be written.
pub fn remember(setup: &Setup, what: &str) -> Result<(), Error> {
    in_database(&setup.data, async move || {
        db::query!(
            "INSERT INTO settings (name, value) VALUES ({REMEMBERED}, {what})
             ON CONFLICT (name) DO UPDATE SET value = excluded.value"
        )
        .insert()
        .await?;
        Ok(())
    })
}

/// The name of the setting with what the view wants to remember.
const REMEMBERED: &str = "view";

/// What a scan is saved under: the folder, or nothing for the whole disk, and the home folder, because with another
/// one other things belong to the units.
fn key(setup: &Setup) -> (Vec<u8>, Vec<u8>) {
    let bytes = |path: &Path| path.as_os_str().as_encoded_bytes().to_vec();
    (setup.folder.as_deref().map(bytes).unwrap_or_default(), bytes(&setup.home))
}

/// Opens the database, brings it up to date, does the work and closes it again.
fn in_database<T>(data: &Path, work: impl AsyncFnOnce() -> laravel::Result<T>) -> Result<T, Error> {
    let system = |path: &Path| {
        let path = path.to_path_buf();
        |source| Error::System { path, source }
    };
    // Only the user may read it, because it has the names of everything on the disk.
    DirBuilder::new().recursive(true).mode(0o700).create(data).map_err(system(data))?;
    let lock = data.join(LOCK);
    let _locked = wait_for(&lock).map_err(system(&lock))?.ok_or_else(|| Error::Busy(data.to_path_buf()))?;
    let file = data.join(FILE);
    identify(&file)?;

    let failed = |error| what_failed(&file, &error);
    let options = SqliteOptions::new()
        .filename(&file)
        // With a write-ahead log, the file itself wouldn't say whose it is until the log is written back.
        .journal_mode(SqliteJournalMode::Delete)
        .synchronous(SqliteSynchronous::Full);
    let base = data.to_path_buf();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(system(data))?;
    runtime.block_on(async {
        let app = Application::configure()
            // Nothing here depends on the environment or on an `.env` file.
            .replace_env(Env::default())
            .with_config(move |config, _| {
                config.app.base_path = base;
                config.database.default = "sqlite".to_owned();
                config.database.add_connection("sqlite", ConnectionConfig::sqlite(options));
            })
            .with_migrations(migrations())
            .create();
        app.boot().await.map_err(failed)?;
        let result = app.scope(async || {
            mark("application_id", OURS).await?;
            db::migrate().await?;
            mark("user_version", VERSION).await?;
            work().await
        });
        result.await.map_err(failed)
    })
}

/// How many migrations there are.
const VERSION: u32 = match u32::from_str_radix(env!("MIGRATIONS"), 10) {
    Ok(version) => version,
    Err(_) => panic!("build.rs counts the migrations"),
};

/// Locks this file, or gives up after a while. The system lets go of it when the app ends, however it does.
fn wait_for(lock: &Path) -> io::Result<Option<File>> {
    let file = OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).open(lock)?;
    let until = Instant::now() + PATIENCE;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) if Instant::now() < until => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
}

/// Makes sure that the database is this app's and not from a newer version, without opening it as a database, which
/// could change it. If there is none, an empty file takes its place.
fn identify(path: &Path) -> Result<(), Error> {
    let system = |source| Error::System { path: path.to_path_buf(), source };
    let mut start = Vec::new();
    match File::open(path) {
        Ok(file) => file.take(100).read_to_end(&mut start).map_err(system)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).map_err(system)?;
            return Ok(());
        }
        Err(error) => return Err(system(error)),
    };
    // The app was ended before it wrote anything, or someone else made the file and everybody can read it.
    if start.is_empty() {
        return fs::set_permissions(path, Permissions::from_mode(0o600)).map_err(system);
    }
    // <https://www.sqlite.org/fileformat2.html#the_database_header>
    let number = |at: usize| start.get(at..at + 4).and_then(|bytes| Some(u32::from_be_bytes(bytes.try_into().ok()?)));
    match (start.starts_with(b"SQLite format 3\0"), number(68), number(60)) {
        (true, Some(OURS), Some(version)) if version <= VERSION => Ok(()),
        (true, Some(OURS), Some(_)) => Err(Error::Newer(path.to_path_buf())),
        _ => Err(Error::Foreign(path.to_path_buf())),
    }
}

/// Writes a number into the start of the file, for [`identify`], unless it is there already.
async fn mark(name: &'static str, number: u32) -> laravel::Result<()> {
    let database = db::default_connection()?;
    // A pragma can't have parameters. These are a fixed name and a number.
    let now = database.query(db::AssertSqlSafe(format!("PRAGMA {name}"))).scalar::<i64>().await?;
    if now != Some(i64::from(number)) {
        database.query(db::AssertSqlSafe(format!("PRAGMA {name} = {number}"))).statement().await?;
    }
    Ok(())
}

/// Says what went wrong, without the query that Laravel adds.
fn what_failed(file: &Path, error: &laravel::Error) -> Error {
    const CORRUPT: u32 = 11;
    const NOT_A_DATABASE: u32 = 26;
    let path = file.to_path_buf();
    let Some(db::DatabaseError::Database(error)) = error.downcast_ref::<db::DatabaseError>() else {
        return Error::Database { path, problem: format!("{error:#}") };
    };
    let code = error.code.as_deref().and_then(|code| code.parse::<u32>().ok());
    // The lowest byte is the kind of error, and the others say more about it.
    match code.map(|code| code & 0xff) {
        Some(CORRUPT | NOT_A_DATABASE) => Error::Damaged(path),
        _ => Error::Database { path, problem: error.message.clone() },
    }
}
