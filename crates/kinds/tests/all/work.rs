//! Projects with a remote, for tests about which work is finished.

use std::{fs, path::Path};

use reclaim_core::{Finding, Part};

use crate::fixture::{Fixture, Found, OWNER};

/// Nine lines, so that two changes can be far enough apart to be merged.
pub const LINES: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\n";

/// A project in `app`, whose `main` is on a remote called `origin`.
pub struct App(pub Fixture);

impl App {
    pub fn new() -> Self {
        let app = Self(Fixture::new());
        app.0.repository("app", OWNER);
        app.commit("app", "list", LINES);
        app.0.git("", &["init", "--quiet", "--bare", "--initial-branch=main", "origin.git"]);
        app.git("app", &["remote", "add", "origin", "../origin.git"]);
        app.git("app", &["push", "--quiet", "origin", "main"]);
        app.git("app", &["remote", "set-head", "origin", "main"]);
        app
    }

    pub fn git(&self, folder: &str, arguments: &[&str]) -> String {
        self.0.git(folder, arguments)
    }

    /// Writes a file in a checkout and commits it.
    pub fn commit(&self, folder: &str, file: &str, text: &str) {
        self.0.write(&format!("{folder}/{file}"), text);
        self.git(folder, &["add", "--all"]);
        self.git(folder, &["commit", "--quiet", &format!("--message=change {file}")]);
    }

    /// The same for one line of `list`.
    pub fn change(&self, folder: &str, line: &str, to: &str) {
        let list = fs::read_to_string(self.0.path(folder).join("list")).unwrap();
        assert!(list.contains(line), "{list}");
        self.commit(folder, "list", &list.replace(line, to));
    }

    /// Adds a worktree beside the project, with a new branch of the same name.
    pub fn worktree(&self, name: &str) {
        self.git("app", &["worktree", "add", "--quiet", "-b", name, &format!("../{name}")]);
    }

    /// A worktree with two commits. One changes a line of `list`, and the other adds a file.
    pub fn work(&self, name: &str) {
        self.worktree(name);
        self.change(name, "two", &format!("two by {name}"));
        self.commit(name, &format!("{name}-file"), "new\n");
    }

    /// Puts everything a branch changed into `main` as one commit, as GitHub does for a squash.
    pub fn squash(&self, name: &str) {
        self.git("app", &["merge", "--quiet", "--squash", name]);
        self.git("app", &["commit", "--quiet", &format!("--message=squash {name}")]);
        self.publish();
    }

    pub fn publish(&self) {
        self.git("app", &["push", "--quiet", "origin", "main"]);
    }

    pub fn scan(&self) -> Findings {
        Findings(self.0.scan())
    }

    /// Asserts that neither the worktree nor the branch is suggested, and returns why.
    pub fn your_call(&self, name: &str) -> String {
        let found = self.scan();
        let worktree = found.your_call(&format!("worktree:{name}"));
        format!("{worktree}\n{}", found.your_call(&format!("branch:{name}")))
    }

    /// Asserts that both are, and returns the proof for the branch.
    pub fn suggested(&self, name: &str) -> String {
        let found = self.scan();
        found.suggested(&format!("worktree:{name}"));
        found.suggested(&format!("branch:{name}"))
    }
}

pub struct Findings(pub Found);

impl Findings {
    pub fn part(&self, key: &str) -> &Part {
        self.0.part("app", key)
    }

    pub fn has(&self, key: &str) -> bool {
        let parts = self.0.scan.units.iter().flat_map(|unit| &unit.unit.parts);
        parts.map(|part| part.key.as_str()).any(|other| other == key)
    }

    pub fn suggested(&self, key: &str) -> String {
        match &self.part(key).finding {
            Some(Finding::Suggested(reasons)) => reasons.join("\n"),
            other => panic!("{key} is {other:?}"),
        }
    }

    pub fn your_call(&self, key: &str) -> String {
        match &self.part(key).finding {
            Some(Finding::YourCall(reasons)) => reasons.join("\n"),
            other => panic!("{key} is {other:?}"),
        }
    }
}

/// Sets when a file or folder was last changed, in seconds since 1970.
pub fn set_time(path: &Path, seconds: i64) {
    let time = rustix::fs::Timespec { tv_sec: seconds, tv_nsec: 0 };
    let times = rustix::fs::Timestamps { last_access: time, last_modification: time };
    rustix::fs::utimensat(rustix::fs::CWD, path, &times, rustix::fs::AtFlags::SYMLINK_NOFOLLOW).unwrap();
}
