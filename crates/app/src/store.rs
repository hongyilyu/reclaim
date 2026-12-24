//! Keeps the last good scan of each folder in a database, on a thread of its own.
//!
//! The database is only open while something is read or written, and by one copy of the app at a time. So two copies
//! can start at once, and if both scan, the scan that ends last is kept.

use std::{
    fs::{DirBuilder, File, OpenOptions},
    io::{self, Read},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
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
use reclaim_core::{Kind, Scan, text};
use serde::{Deserialize, Serialize};

use crate::{Checked, Last};

db::migrations!(fn migrations = "database/migrations");

const FILE: &str = "reclaim.sqlite";
const LOCK: &str = "lock";
/// Marks the file as a database of this app. SQLite has a place for this in every file.
const OURS: u32 = u32::from_be_bytes(*b"RCLM");
/// How long another copy of the app may have the database.
const PATIENCE: Duration = Duration::from_secs(10);

/// Why a scan can't be read or saved.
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

/// Whose scans to keep, and where.
#[derive(Clone)]
pub struct Place {
    /// The folder for the app's own data.
    pub data: PathBuf,
    /// The folder that is scanned, or `None` for the whole disk.
    pub folder: Option<PathBuf>,
    /// The user's home folder. With another one, other things belong to the units.
    pub home: PathBuf,
}

/// What the thread has done.
pub enum Done {
    /// It looked for the last good scan. This comes once, before anything else.
    Read(Result<Option<Last>, Error>),
    /// It saved a scan.
    Saved(Result<(), Error>),
}

/// The thread, and what connects it to the window.
pub struct Store {
    scans: Sender<Arc<Last>>,
    thread: Option<JoinHandle<()>>,
}

impl Store {
    /// Starts the thread, which reads the last good scan first.
    #[must_use]
    pub fn start(place: Place, kinds: &'static [&'static dyn Kind]) -> (Self, Receiver<Done>) {
        let (scans, new) = async_channel::unbounded::<Arc<Last>>();
        let (done, results) = async_channel::unbounded();
        let work = move || {
            // Nobody listens anymore once the window is closed. What is left is saved all the same.
            _ = done.send_blocking(Done::Read(read(&place, kinds)));
            while let Ok(last) = new.recv_blocking() {
                _ = done.send_blocking(Done::Saved(save(&place, &last)));
            }
        };
        (Self { scans, thread: Some(thread::spawn(work)) }, results)
    }

    /// Saves a scan in place of the last one of the same folder.
    pub fn save(&self, last: Arc<Last>) {
        // The thread only ends when this is dropped.
        _ = self.scans.try_send(last);
    }
}

impl Drop for Store {
    /// Waits until everything is saved.
    fn drop(&mut self) {
        self.scans.close();
        if let Some(thread) = self.thread.take() {
            _ = thread.join();
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Content<S> {
    #[serde(with = "reclaim_core::saved")]
    made: SystemTime,
    scan: S,
}

/// The last good scan, if there is one.
///
/// # Errors
///
/// Fails if the database or the scan in it can't be used.
pub fn read(place: &Place, kinds: &[&dyn Kind]) -> Result<Option<Last>, Error> {
    let (folder, home) = place.key();
    let content = in_database(&place.data, async move || {
        db::query!("SELECT content FROM scans WHERE folder = {folder} AND home = {home}").scalar::<String>().await
    })?;
    content.map(|content| parse(&content, kinds).map_err(Error::BadScan)).transpose()
}

fn parse(content: &str, kinds: &[&dyn Kind]) -> Result<Last, String> {
    let Content { made, scan } = serde_json::from_str::<Content<Scan>>(content).map_err(|error| error.to_string())?;
    let scan = scan.find_kinds(kinds).map_err(|kind| format!("this version has no kind {kind:?}"))?;
    Ok(Last { scan: Checked::new(scan).map_err(|error| error.to_string())?, made })
}

/// Puts a scan in place of the last one of the same folder. If anything goes wrong, that one stays.
///
/// # Errors
///
/// Fails if the database can't be written.
pub fn save(place: &Place, last: &Last) -> Result<(), Error> {
    let (folder, home) = place.key();
    let content = serde_json::to_string(&Content { made: last.made, scan: &*last.scan });
    in_database(&place.data, async move || {
        let content = content?;
        // One statement is a transaction of its own.
        db::query!(
            "INSERT INTO scans (folder, home, content) VALUES ({folder}, {home}, {content})
             ON CONFLICT (folder, home) DO UPDATE SET content = excluded.content"
        )
        .insert()
        .await?;
        Ok(())
    })
}

impl Place {
    fn key(&self) -> (Vec<u8>, Vec<u8>) {
        let bytes = |path: &Path| path.as_os_str().as_encoded_bytes().to_vec();
        (self.folder.as_deref().map(bytes).unwrap_or_default(), bytes(&self.home))
    }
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
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < until => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(error)) => return Err(error),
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
    // The app was ended before it wrote anything.
    if start.is_empty() {
        return Ok(());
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
