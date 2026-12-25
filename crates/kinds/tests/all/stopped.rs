//! A scan that is stopped while the Git kind works.

use std::{
    fs::{self, File, OpenOptions},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::Command,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use reclaim_core::{Disk, Error, Finding, Kind, Options, Progress, Unit, Words, scan};
use reclaim_kinds::ALL;
use rustix::fs::OFlags;

use crate::fixture::{Fixture, OWNER};

/// Keeps what the Git kind returns, because a stopped scan has no result.
struct Kept(Mutex<Vec<Unit>>);

impl Kept {
    fn kind() -> &'static dyn Kind {
        *ALL.iter().find(|kind| kind.name() == "Git projects").unwrap()
    }
}

impl Kind for Kept {
    fn name(&self) -> &'static str {
        Self::kind().name()
    }

    fn words(&self) -> Words {
        Self::kind().words()
    }

    fn looks_for(&self) -> Vec<&'static str> {
        Self::kind().looks_for()
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        *self.0.lock().unwrap() = Self::kind().find(disk);
        Vec::new()
    }
}

/// Opens a pipe once someone waits for it on the other side.
fn open_when_awaited(pipe: &Path) -> File {
    let until = Instant::now() + Duration::from_secs(20);
    let flags = i32::try_from(OFlags::NONBLOCK.bits()).unwrap();
    loop {
        match OpenOptions::new().write(true).custom_flags(flags).open(pipe) {
            Ok(file) => return file,
            Err(error) => assert!(Instant::now() < until, "nobody opens {}: {error}", pipe.display()),
        }
        thread::sleep(Duration::from_millis(1));
    }
}

/// Git waits when it opens a pipe until someone writes to it. So the scan is stopped when the branches of the first
/// project are read, and everything after that would take a while in a large project.
#[test]
fn a_stop_ends_the_work_inside_a_project_and_before_the_next_one() {
    let fixture = Fixture::new();
    for name in ["first", "second"] {
        fixture.repository(&format!("home/{name}"), OWNER);
    }
    fixture.git("home/first", &["worktree", "add", "--quiet", "-b", "work", "../work"]);
    // This is found without comparing any work.
    fixture.write("home/work/tracked", "edited\n");
    fixture.write("home/work/package.json", "{}");
    fixture.write("home/work/node_modules/library/file", "text");
    let refs = fixture.path("home/first/.git/packed-refs");
    assert!(Command::new("mkfifo").arg(&refs).status().unwrap().success());

    let (kept, progress) = (Kept(Mutex::default()), Arc::new(Progress::default()));
    let options = Options { folder: Some(fixture.home.clone()), home: fixture.home.clone(), threads: 1 };
    thread::scope(|scope| {
        let scan = scope.spawn(|| scan(&[&kept], &options, &progress));
        let pipe = open_when_awaited(&refs);
        progress.cancel();
        // The next program doesn't have to wait.
        fs::remove_file(&refs).unwrap();
        drop(pipe);
        assert!(matches!(scan.join().unwrap(), Err(Error::Cancelled)));
    });

    let units = kept.0.into_inner().unwrap();
    assert_eq!(units.iter().map(|unit| unit.name.as_str()).collect::<Vec<_>>(), ["first"]);
    let part = |name: &str| units[0].parts.iter().find(|part| part.name == name).unwrap();
    let reasons = ["whether it is finished", "whether older commits would be lost", "what clearing it would lose"];
    let reasons = reasons.map(|question| format!("The app didn't find out {question}, because the scan was stopped"));
    assert_eq!(part("work").finding, Some(Finding::YourCall(reasons.to_vec())));
    assert_eq!(part("Node build output in work").last_used, None);
}
