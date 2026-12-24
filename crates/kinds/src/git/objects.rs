//! Reads a repository's commits and files without going through the repository.

use std::{
    ffi::{OsStr, OsString},
    fs, io,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    process::Command,
};

use reclaim_core::Disk;
use tempfile::TempDir;

use super::command::{GitError, answer, go_on, prepare};

/// An empty repository in a temporary folder that borrows the objects of the real ones. The settings and
/// attributes of a real repository have no effect in it, and neither do its replaced objects. Nothing that
/// writes objects may run here, because it would change times in the real one.
///
/// Repositories with SHA-256 checksums are rare and can't be read from here, so their work is your call.
pub(crate) struct Scratch(TempDir);

/// The objects of one real repository.
pub(crate) struct Objects<'a> {
    folder: PathBuf,
    borrowed: OsString,
    disk: &'a Disk<'a>,
}

impl Scratch {
    pub(crate) fn new() -> io::Result<Self> {
        let folder = tempfile::Builder::new().prefix("reclaim-").tempdir()?;
        for name in ["objects", "refs"] {
            fs::create_dir(folder.path().join(name))?;
        }
        fs::write(folder.path().join("HEAD"), "ref: refs/heads/none\n")?;
        fs::write(folder.path().join("config"), "[core]\n\trepositoryformatversion = 0\n\tbare = true\n")?;
        Ok(Self(folder))
    }

    pub(crate) fn objects<'a>(&self, git_folder: &Path, disk: &'a Disk) -> Objects<'a> {
        let borrowed = OsString::from_vec(quoted(git_folder.join("objects").as_os_str().as_bytes()));
        Objects { folder: self.0.path().to_path_buf(), borrowed, disk }
    }
}

impl Objects<'_> {
    pub(crate) fn ask(&self, arguments: &[&str]) -> Result<String, GitError> {
        self.ask_about(arguments, String::new())
    }

    /// The same with input. The answer is only ids, numbers and text that was read as such.
    pub(crate) fn ask_about(&self, arguments: &[&str], input: String) -> Result<String, GitError> {
        let output = self.ask_for_bytes(arguments, input.into_bytes())?;
        Ok(String::from_utf8_lossy(&output).into_owned())
    }

    /// The same without reading the answer as text, because it has paths in it.
    pub(crate) fn ask_for_bytes<S: AsRef<OsStr>>(&self, arguments: &[S], input: Vec<u8>) -> Result<Vec<u8>, GitError> {
        // Whatever compares work asks many times, and this ends it.
        go_on(self.disk)?;
        answer(self.command().args(arguments), input)
    }

    /// What is in these files, in the same order.
    pub(super) fn contents(&self, ids: &[&str]) -> Result<Vec<Vec<u8>>, GitError> {
        let output = self.ask_for_bytes(&["cat-file", "--batch"], (ids.join("\n") + "\n").into_bytes())?;
        let mut rest = output.as_slice();
        let mut contents = Vec::new();
        for id in ids {
            // `<id> blob <size>`, the content and a new line. A partial clone can have left the file out.
            let missing = || GitError::Failed(format!("this clone left out a file, {id}"));
            let end = rest.iter().position(|byte| *byte == b'\n').ok_or_else(missing)?;
            let details = String::from_utf8_lossy(&rest[..end]);
            let size = details.rsplit_once(" blob ").and_then(|(_, size)| size.parse::<usize>().ok());
            let content = end + 1..end + 1 + size.ok_or_else(missing)?;
            contents.push(rest.get(content.clone()).ok_or_else(missing)?.to_vec());
            rest = rest.get(content.end + 1..).ok_or_else(missing)?;
        }
        Ok(contents)
    }

    fn command(&self) -> Command {
        let mut command = prepare(&self.folder, None, &[("core.attributesFile".to_owned(), "/dev/null")]);
        command
            .env("GIT_DIR", &self.folder)
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &self.borrowed)
            .env("GIT_ATTR_NOSYSTEM", "1");
        command
    }
}

/// A path as Git reads it where some characters would mean something else.
pub(crate) fn quoted(path: &[u8]) -> Vec<u8> {
    let mut quoted = vec![b'"'];
    for byte in path {
        match byte {
            b'"' | b'\\' => quoted.extend([b'\\', *byte]),
            b'\n' => quoted.extend(b"\\n"),
            _ => quoted.push(*byte),
        }
    }
    quoted.push(b'"');
    quoted
}

/// The path in a field of Git's output.
pub(crate) fn path(field: &[u8]) -> &Path {
    Path::new(OsStr::from_bytes(field))
}
