//! The threads of the Git kind. Alone in its process, because it looks at all threads there.
#![cfg(target_os = "linux")]
#![expect(clippy::unwrap_used, reason = "a failed step must stop the test")]

use std::{
    collections::BTreeSet,
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

use reclaim_core::{Options, Progress, scan};
use reclaim_kinds::ALL;

/// How many there are now. A thread that one of them starts for a while has the same name, and any can end while this
/// looks.
fn of_git() -> usize {
    let threads = fs::read_dir("/proc/self/task").unwrap();
    let names = threads.filter_map(|thread| fs::read_to_string(thread.ok()?.path().join("comm")).ok());
    names.filter(|name| name.starts_with("git-")).collect::<BTreeSet<_>>().len()
}

/// The app stays open after a scan, and each thread would keep the memory it needed.
#[test]
fn there_are_as_many_as_the_scan_has_and_they_end_with_it() {
    let folder = tempfile::Builder::new().prefix("reclaim-").tempdir().unwrap();
    let home = folder.path().canonicalize().unwrap();
    for number in 0..200 {
        let git = home.join(format!("project-{number}/.git"));
        for name in ["objects", "refs"] {
            fs::create_dir_all(git.join(name)).unwrap();
        }
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    }
    let is_done = AtomicBool::new(false);
    let most = thread::scope(|scope| {
        let watch = scope.spawn(|| {
            let mut most = 0;
            while !is_done.load(Relaxed) {
                most = most.max(of_git());
                thread::sleep(Duration::from_millis(1));
            }
            most
        });
        let options = Options { folder: Some(home.clone()), home: home.clone(), threads: 3 };
        let found = scan(ALL, &options, &Arc::new(Progress::default()));
        is_done.store(true, Relaxed);
        assert_eq!(found.unwrap().units.len(), 200);
        watch.join().unwrap()
    });
    assert_eq!(most, 3);
    // They are told to end, and nobody waits for that.
    let until = Instant::now() + Duration::from_secs(20);
    while of_git() > 0 {
        assert!(Instant::now() < until, "{} are left", of_git());
        thread::sleep(Duration::from_millis(5));
    }
}
