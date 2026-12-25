//! Runs the real program with a `gh` or a `git` that the test made. The real `gh` is never called.
#![expect(clippy::unwrap_used, reason = "a failed step must stop the test")]

use std::{
    env, fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::Value;
use tempfile::TempDir;

/// A home folder with a project on GitHub. Its branch `merged` is in the default branch, and `side` isn't.
struct Home {
    root: PathBuf,
    /// The only folder where programs are looked for. It has Git.
    programs: PathBuf,
    _folder: TempDir,
}

impl Home {
    fn new() -> Self {
        let folder = tempfile::Builder::new().prefix("reclaim-").tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let home = Self { programs: root.join("programs"), root, _folder: folder };
        for name in ["programs", "home/app", "calls"] {
            fs::create_dir_all(home.root.join(name)).unwrap();
        }
        for name in ["git", "sh", "cat", "touch", "env"] {
            symlink(find(name), home.programs.join(name)).unwrap();
        }
        home.git(&["init", "--quiet", "--initial-branch=main"]);
        home.git(&["config", "user.name", "Ada"]);
        home.git(&["config", "user.email", "ada@example.com"]);
        home.commit("first");
        home.git(&["remote", "add", "origin", "https://github.com/ada/app.git"]);
        for name in ["merged", "side"] {
            home.git(&["switch", "--quiet", "--create", name, "main"]);
            home.commit(name);
        }
        home.git(&["switch", "--quiet", "main"]);
        home.git(&["merge", "--quiet", "--no-ff", "--no-edit", "merged"]);
        home.git(&["update-ref", "refs/remotes/origin/main", "main"]);
        // As it is after `git switch --create side origin/main` (trap 13).
        home.git(&["branch", "--quiet", "--set-upstream-to=origin/main", "side"]);
        home
    }

    fn git(&self, arguments: &[&str]) -> String {
        let folder = self.root.join("home/app");
        assert!(folder.canonicalize().unwrap().starts_with(&self.root));
        let mut command = Command::new("git");
        for (name, _) in env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("GIT_")) {
            command.env_remove(name);
        }
        command.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").arg("-C").arg(folder);
        // A folder without a repository must not lead to one outside of the fixture.
        command.env("HOME", self.root.join("home")).env("GIT_CEILING_DIRECTORIES", self.root.parent().unwrap());
        let output = command.args(arguments).output().unwrap();
        assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn commit(&self, file: &str) {
        fs::write(self.root.join("home/app").join(file), "text\n").unwrap();
        self.git(&["add", file]);
        self.git(&["commit", "--quiet", "--message=change"]);
    }

    /// Makes a program from the lines of a shell script.
    fn program(&self, name: &str, script: &str) {
        let program = self.programs.join(name);
        drop(fs::remove_file(&program));
        fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Makes a `gh` that writes down how it was called and gives this answer about the only commit.
    fn github(&self, answer: &str) {
        // One file for each call, because two at once could mix up their lines.
        let calls = self.root.join("calls").display().to_string();
        fs::write(self.root.join("answer"), answer).unwrap();
        let answer = self.root.join("answer").display().to_string();
        self.program("gh", &format!("echo \"$@\" > {calls}/$$\nenv >> {calls}/$$\ncat {answer}"));
    }

    fn pull_requests(&self, nodes: &str) {
        self.github(&format!(
            r#"{{"data":{{"repository":{{"c0":{{"associatedPullRequests":{{"nodes":[{nodes}]}}}}}}}}}}"#
        ));
    }

    fn scan(&self) -> Found {
        let mut command = Command::new(env!("CARGO_BIN_EXE_reclaim"));
        command.args(["scan", "--json"]).arg(self.root.join("home"));
        command.env("HOME", self.root.join("home")).env("PATH", &self.programs);
        command.env("GH_REPO", "someone/else").env("GH_HOST", "example.com").env("GIT_DIR", "/nowhere");
        let output = command.output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        Found(serde_json::from_slice(&output.stdout).unwrap())
    }

    fn calls(&self) -> String {
        let mut files: Vec<_> =
            fs::read_dir(self.root.join("calls")).unwrap().map(|file| file.unwrap().path()).collect();
        files.sort();
        files.iter().map(|file| fs::read_to_string(file).unwrap()).collect()
    }
}

fn find(program: &str) -> PathBuf {
    let folders = env::var_os("PATH").unwrap();
    env::split_paths(&folders).map(|folder| folder.join(program)).find(|path| Path::is_file(path)).unwrap()
}

struct Found(Value);

impl Found {
    fn finding(&self, branch: &str, kind: &str) -> String {
        self.part(&format!("Branch {branch}"), kind)
    }

    fn part(&self, name: &str, kind: &str) -> String {
        let parts = self.0["units"][0]["parts"].as_array().unwrap();
        let part = parts.iter().find(|part| part["name"] == *name).unwrap();
        let reasons = part["finding"][kind].as_array().unwrap_or_else(|| panic!("{part}"));
        reasons.iter().map(|reason| reason.as_str().unwrap()).collect::<Vec<_>>().join("\n")
    }

    fn warnings(&self) -> Vec<&str> {
        self.0["warnings"].as_array().unwrap().iter().map(|warning| warning["message"].as_str().unwrap()).collect()
    }
}

/// Criterion 2e. What Git knows is there all the same.
#[test]
fn without_an_answer_from_github_the_scan_says_what_it_could_not_check() {
    let home = Home::new();
    let check = |expected: &str| {
        let found = home.scan();
        assert!(found.finding("merged", "suggested").contains("merged into origin/main"));
        assert!(found.finding("side", "your_call").contains("can't find everything from"));
        let warnings = found.warnings();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("can't say which of them were merged"), "{warnings:?}");
        assert!(warnings[0].ends_with(expected), "{warnings:?}");
    };
    check("gh isn't installed");
    home.program(
        "gh",
        "echo 'error connecting to api.github.com' >&2; echo 'check your internet connection' >&2; exit 1",
    );
    check("error connecting to api.github.com");
    home.program("gh", "echo 'To get started with GitHub CLI, please run:  gh auth login' >&2; exit 4");
    check("gh auth login");
    home.program("gh", "echo '<html>'");
    check("gh gave no complete answer");
}

/// Trap 13.
#[test]
fn github_is_asked_once_about_commits_and_never_told_anything() {
    let home = Home::new();
    let commit = home.git(&["rev-parse", "side"]);
    home.pull_requests("");
    home.scan();
    let calls = home.calls();
    let lines: Vec<_> = calls.lines().filter(|line| line.starts_with("api ")).collect();
    assert_eq!(lines.len(), 1, "{calls}");
    assert!(lines[0].starts_with("api graphql --hostname github.com --raw-field query=query("), "{calls}");
    assert!(lines[0].contains(&commit) && lines[0].ends_with("owner=ada --raw-field name=app"), "{calls}");
    for name in ["GH_REPO=", "GH_HOST=", "GIT_DIR="] {
        assert!(!calls.lines().any(|line| line.starts_with(name)), "{calls}");
    }
    for setting in ["GH_PROMPT_DISABLED=1", "GH_NO_UPDATE_NOTIFIER=1", "GH_TELEMETRY=0"] {
        assert!(calls.lines().any(|line| line == setting), "{calls}");
    }

    // More commits than fit into one question.
    let tree = home.git(&["rev-parse", "side^{tree}"]);
    for number in 0..100 {
        let commit = home.git(&["commit-tree", "-p", "main~1", "-m", &number.to_string(), &tree]);
        home.git(&["branch", &format!("many-{number}"), &commit]);
    }
    home.scan();
    let asked = home.calls().lines().filter(|line| line.starts_with("api ")).count();
    assert_eq!(asked, lines.len() + 2);
    let calls = home.calls();
    (0..100)
        .for_each(|number| drop(home.git(&["branch", "--quiet", "--delete", "--force", &format!("many-{number}")])));

    // Nothing is open there, or it isn't on GitHub.
    home.git(&["branch", "--quiet", "--delete", "--force", "side"]);
    home.scan();
    home.git(&["branch", "--quiet", "side", &commit]);
    home.git(&["remote", "set-url", "origin", "https://example.com/ada/app.git"]);
    assert_eq!(home.scan().warnings(), [""; 0]);
    assert_eq!(home.calls(), calls);
}

/// Trap 13. A pull request alone never makes work suggested.
#[test]
fn only_a_pull_request_that_ends_in_the_same_commit_counts() {
    let home = Home::new();
    let commit = home.git(&["rev-parse", "side"]);
    let main = home.git(&["rev-parse", "main"]);
    let other = "1".repeat(40);
    let node = |number: u64, state: &str, base: &str, head: &str, merge: &str| {
        let merge = if merge.is_empty() { "null".to_owned() } else { format!(r#"{{"oid":"{merge}"}}"#) };
        format!(
            r#"{{"number":{number},"state":"{state}","baseRefName":"{base}","headRefOid":"{head}","mergeCommit":{merge}}}"#
        )
    };
    let say = |nodes: &[String]| {
        home.pull_requests(&nodes.join(","));
        home.scan().finding("side", "your_call")
    };
    // One from another repository with a branch of the same name, and one with a commit more.
    assert!(
        say(&[node(99, "OPEN", "main", &other, ""), node(98, "MERGED", "main", &other, &main)])
            .contains("can't find everything from")
    );
    assert!(say(&[node(7, "OPEN", "main", &commit, "")]).contains("#7 is still open"));
    assert!(say(&[node(7, "CLOSED", "main", &commit, "")]).contains("#7 was closed without being merged"));
    assert!(say(&[node(7, "MERGED", "next", &commit, &main)]).contains("#7 was merged into next, which isn't"));
    // GitHub says that it was merged, and it isn't here or the app doesn't find all of it.
    assert!(
        say(&[node(7, "MERGED", "main", &commit, &other)])
            .contains("#7 was merged, and origin/main on this disk doesn't have it yet")
    );
    let merged = say(&[node(8, "OPEN", "next", &commit, ""), node(7, "MERGED", "main", &commit, &main)]);
    assert!(
        merged.starts_with("Pull request #7 was merged into origin/main\nThe app can't find everything from"),
        "{merged}"
    );
    // The remote has two branches that can be the default one, and only one of them has the work.
    home.git(&["branch", "--quiet", "--delete", "--force", "merged"]);
    home.git(&["update-ref", "refs/remotes/origin/next", "side"]);
    home.git(&["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/next"]);
    let merged = say(&[node(7, "MERGED", "next", &commit, &commit)]);
    assert!(merged.starts_with("Pull request #7 was merged into origin/next\n"), "{merged}");
    assert!(merged.contains("from its commit in origin/main, as of the last fetch"), "{merged}");
    assert!(merged.contains("origin/next has all of the work, and it can be the default branch too"), "{merged}");
    // The app also asks if neither of them has it.
    home.git(&["update-ref", "refs/remotes/origin/next", "side~1"]);
    let open = say(&[node(7, "OPEN", "next", &commit, "")]);
    assert!(open.starts_with("Pull request #7 is still open\n"), "{open}");
    assert!(open.contains("in origin/main") && open.contains("in origin/next"), "{open}");
    home.git(&["symbolic-ref", "--delete", "refs/remotes/origin/HEAD"]);
    home.git(&["update-ref", "-d", "refs/remotes/origin/next"]);

    // Everything is there, but nothing shows what a merge in the work did.
    home.git(&["switch", "--quiet", "side"]);
    home.git(&["merge", "--quiet", "--strategy=ours", "--no-edit", "main"]);
    let merge = home.git(&["rev-parse", "side"]);
    let same = home.git(&["commit-tree", "-p", "main", "-m", "the same files", "side^{tree}"]);
    home.git(&["update-ref", "refs/remotes/origin/main", &same]);
    home.git(&["switch", "--quiet", "main"]);
    let merged = say(&[node(9, "MERGED", "main", &merge, &same)]);
    assert!(merged.starts_with("Pull request #9 was merged into origin/main\nIts merge "), "{merged}");
    home.git(&["branch", "--quiet", "--force", "side", &commit]);
    home.git(&["update-ref", "refs/remotes/origin/main", "main"]);

    home.github(r#"{"data":{"repository":null},"errors":[{"type":"NOT_FOUND"}]}"#);
    let found = home.scan();
    assert!(found.warnings()[0].contains("GitHub has no ada/app that you can see"));
    assert!(found.finding("side", "your_call").contains("can't find everything from"));
}

/// Criterion 2e. What GitHub did answer still counts.
#[test]
fn a_part_of_an_answer_from_github_is_a_warning() {
    let home = Home::new();
    let commit = home.git(&["rev-parse", "side"]);
    let node =
        format!(r#"{{"number":7,"state":"OPEN","baseRefName":"main","headRefOid":"{commit}","mergeCommit":null}}"#);
    let known = format!(r#"{{"c0":{{"associatedPullRequests":{{"nodes":[{node}]}}}}}}"#);
    let limited = r#""errors":[{"type":"RATE_LIMITED","message":"API rate limit exceeded"}]"#;
    for (repository, errors, expected) in [
        (r#"{"c0":null}"#, limited, "API rate limit exceeded"),
        (known.as_str(), limited, "API rate limit exceeded"),
        ("{}", r#""other":1"#, "gh gave no complete answer"),
        (r#"{"c0":{}}"#, r#""other":1"#, "gh gave no complete answer"),
    ] {
        home.github(&format!(r#"{{"data":{{"repository":{repository}}},{errors}}}"#));
        let found = home.scan();
        assert_eq!(found.warnings().len(), 1, "{repository}");
        assert!(found.warnings()[0].ends_with(expected), "{:?}", found.warnings());
        let reason = found.finding("side", "your_call");
        assert_eq!(reason.contains("#7 is still open"), repository == known, "{reason}");
    }
    // It didn't look, and that isn't the same as having no such repository.
    for other in ["", r#",{"type":"NOT_FOUND"}"#] {
        home.github(&format!(
            r#"{{"data":{{"repository":null}},"errors":[{{"type":"FORBIDDEN","message":"Sign in first"}}{other}]}}"#
        ));
        assert!(home.scan().warnings()[0].ends_with("Sign in first"));
    }
    // GitHub doesn't know a commit that was never pushed, and says so.
    home.github(r#"{"data":{"repository":{"c0":null}}}"#);
    assert_eq!(home.scan().warnings(), [""; 0]);
    // The answer looks whole, but the program failed.
    home.program("gh", r#"echo '{"data":{"repository":{"c0":null}}}'; echo 'connection reset' >&2; exit 1"#);
    assert!(home.scan().warnings()[0].ends_with("connection reset"));
}

/// That is the last question before a worktree is suggested.
#[test]
fn a_worktree_whose_files_can_not_be_compared_is_your_call() {
    let home = Home::new();
    home.pull_requests("");
    let git = find("git").display().to_string();
    home.git(&["worktree", "add", "--quiet", "../tree", "merged"]);
    home.scan().part("tree", "suggested");
    home.program(
        "git",
        &format!(
            "for argument; do case $argument in hash-object) echo broken >&2; exit 128;; esac; done\nexec {git} \"$@\""
        ),
    );
    let reasons = home.scan().part("tree", "your_call");
    assert!(reasons.ends_with("Git couldn't say whether it has other changes: broken"), "{reasons}");
}

/// A question that Git doesn't answer is a reason, and never a proof.
#[test]
fn a_git_that_fails_makes_work_your_call() {
    let home = Home::new();
    home.pull_requests("");
    let git = find("git").display().to_string();
    for (command, reason) in [
        ("merge-base", "whether it is finished"),
        ("rev-list", "whether it is finished"),
        ("diff-tree", "whether it is finished"),
        ("cat-file", "whether older commits would be lost"),
    ] {
        home.program("git", &format!("for argument; do case $argument in {command}) echo broken >&2; exit 128;; esac; done\nexec {git} \"$@\""));
        let found = home.scan();
        let reasons = found.finding("merged", "your_call");
        assert!(reasons.contains(&format!("Git couldn't say {reason}: broken")), "{command}: {reasons}");
    }
    // A file that changed on both sides has to be compared by its lines.
    let list = |two: &str, nine: &str| format!("one\n{two}\nthree\nfour\nfive\nsix\nseven\neight\n{nine}\n");
    let write = |two: &str, nine: &str| {
        fs::write(home.root.join("home/app/list"), list(two, nine)).unwrap();
        home.git(&["add", "list"]);
        home.git(&["commit", "--quiet", "--all", "--message=change"]);
    };
    write("two", "nine");
    home.git(&["switch", "--quiet", "--create", "lines"]);
    write("two\nan experiment", "nine");
    write("two", "nine by lines");
    home.git(&["switch", "--quiet", "main"]);
    home.git(&["merge", "--quiet", "--squash", "lines"]);
    home.git(&["commit", "--quiet", "--message=lines"]);
    home.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    let with_git = |script: &str| {
        home.program("git", &format!("{script}\nexec {git} \"$@\""));
        home.scan().finding("lines", "your_call")
    };
    assert!(with_git("").contains("can't tell whether the work took back something in list"));
    let failing = "for argument; do case $argument in --batch) echo broken >&2; exit 128;; esac; done";
    assert_eq!(with_git(failing), "Git couldn't say whether it is finished: broken");
    home.git(&["branch", "--quiet", "--delete", "--force", "lines"]);

    home.program("git", &format!("case $1 in for-each-ref) echo broken >&2; exit 1;; esac\nexec {git} \"$@\""));
    let found = home.scan();
    assert_eq!(found.0["units"][0]["parts"].as_array().unwrap().len(), 2, "{}", found.0);
    assert!(found.warnings()[0].starts_with("The branches of this project aren't listed"), "{:?}", found.warnings());
}
