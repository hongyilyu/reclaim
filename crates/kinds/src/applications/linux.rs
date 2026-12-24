//! Applications on Linux: programs with a desktop entry, in the user's own `bin` folder, or run as a
//! user service (44).

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::OsStr,
    fs::{self, Metadata},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};

use reclaim_core::{Disk, Kind, Unit, read_start, text};

use super::{Application, Evidence, Known, NAME, Places, Role, XDG, drop_disputed, folders, is_name, known, list};

/// Finds applications the way Linux keeps them.
pub struct OnLinux<'a> {
    /// Where the system starts, which is `/` outside of tests.
    pub root: &'a str,
}

// Folders of the user are below the home folder, and those of the system below its root.
const USERS_BIN: &[&str] = &[".local/bin", "bin"];
const SYSTEMS_BIN: &[&str] = &["usr/local/bin", "usr/bin", "usr/games"];
// Where other package managers put programs. Those aren't applications (44), and can have the same names.
const USERS_OTHER_BIN: &[&str] = &[".bun/bin", ".cargo/bin", ".nix-profile/bin", "go/bin"];
const SYSTEMS_OTHER_BIN: &[&str] = &["snap/bin", "home/linuxbrew/.linuxbrew/bin"];
/// Where a package gets a folder of its own.
const INSTALLED: &[&str] = &["opt", "usr/lib", "usr/lib64", "usr/share", "usr/local/lib", "usr/local/share"];
const USERS_ENTRIES: &[&str] = &[".local/share/applications"];
const SYSTEMS_ENTRIES: &[&str] = &["usr/local/share/applications", "usr/share/applications"];
/// Those of the system are parts of it, and no applications.
const USERS_SERVICES: &[&str] = &[".config/systemd/user", ".local/share/systemd/user"];

#[derive(Eq, Ord, PartialEq, PartialOrd)]
enum Program {
    /// One application, whichever of its programs this is.
    Known(&'static Known),
    /// Two files with one name are two programs, unless they are from one package. The origin is the folder
    /// of the package, or else the file.
    Found { name: String, origin: PathBuf },
}

/// What starts a program, and what its desktop entries say about it.
#[derive(Default)]
struct Starts {
    files: Vec<PathBuf>,
    title: Option<String>,
    ids: Vec<String>,
    classes: Vec<String>,
}

type Programs = BTreeMap<Program, Starts>;

/// A desktop entry or a service.
struct Description {
    id: String,
    program: PathBuf,
    settings: HashMap<String, String>,
}

/// The folders to look in, without links in their paths.
struct Search<'a> {
    places: Places<'a>,
    users_bin: Vec<PathBuf>,
    /// The user's and the system's.
    bin: Vec<PathBuf>,
    other_bin: Vec<PathBuf>,
    installed: Vec<PathBuf>,
    entries: Vec<PathBuf>,
    services: Vec<PathBuf>,
}

impl Kind for OnLinux<'_> {
    fn name(&self) -> &'static str {
        NAME
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        let (home, root) = (disk.home(), Path::new(self.root));
        let search = Search {
            places: Places::new(disk),
            users_bin: folders(home, USERS_BIN),
            bin: [folders(home, USERS_BIN), folders(root, SYSTEMS_BIN)].concat(),
            other_bin: [folders(home, USERS_OTHER_BIN), folders(root, SYSTEMS_OTHER_BIN)].concat(),
            installed: folders(root, INSTALLED),
            entries: [folders(home, USERS_ENTRIES), folders(root, SYSTEMS_ENTRIES)].concat(),
            services: folders(home, USERS_SERVICES),
        };
        let programs = search.programs();
        let mut applications: Vec<_> =
            programs.iter().map(|(program, starts)| search.application(program, starts, &programs)).collect();
        // Without this the list is full of small tools, and they could dispute what is another's.
        applications.retain(Application::has_data);
        drop_disputed(&mut applications);
        applications.retain(Application::has_data);
        applications.into_iter().map(Application::into_unit).collect()
    }
}

impl Search<'_> {
    fn programs(&self) -> Programs {
        let mut programs = Programs::new();
        for file in self.users_bin.iter().flat_map(|folder| list(folder)).filter(|file| is_program(file)) {
            self.add(&mut programs, file);
        }
        for service in self.descriptions(&self.services, "service", "Service", "ExecStart") {
            self.add(&mut programs, service.program);
        }
        for mut entry in self.descriptions(&self.entries, "desktop", "Desktop Entry", "Exec") {
            let Some(starts) = self.add(&mut programs, entry.program) else { continue };
            starts.ids.push(entry.id);
            starts.classes.extend(entry.settings.remove("StartupWMClass"));
            let title = entry.settings.remove("Name").filter(|title| !title.is_empty());
            starts.title = starts.title.take().or(title);
        }
        programs
    }

    fn add<'a>(&self, programs: &'a mut Programs, file: PathBuf) -> Option<&'a mut Starts> {
        let name = file.file_name()?.to_str()?;
        let program = match known(name) {
            Some(known) => Program::Known(known),
            None => Program::Found { name: name.to_owned(), origin: self.origin(&file)? },
        };
        let starts = programs.entry(program).or_default();
        starts.files.push(file);
        Some(starts)
    }

    fn origin(&self, file: &Path) -> Option<PathBuf> {
        let file = file.canonicalize().ok()?;
        let package = |place: &PathBuf| Some(place.join(file.strip_prefix(place).ok()?.components().next()?));
        Some(self.installed.iter().find_map(package).unwrap_or(file))
    }

    /// The entries or services that are about the program they start. Any other can start a web app
    /// through a browser, or a script through an interpreter, and says nothing about either.
    fn descriptions(&self, folders: &[PathBuf], extension: &str, group: &str, command: &str) -> Vec<Description> {
        // The first with an id replaces the others, also if it is broken.
        let mut ids = HashSet::new();
        let files = folders.iter().flat_map(|folder| list(folder));
        let files = files.filter(|file| file.extension().is_some_and(|found| found == extension));
        let files = files.filter(|file| ids.insert(file.file_name().map(OsStr::to_owned)));
        let description = |file: PathBuf| {
            let settings = settings(&file, group)?;
            let (program, is_given_a_file) = self.started_by(settings.get(command)?)?;
            let id = file.file_stem()?.to_str()?.to_owned();
            is_about(&id, &program, is_given_a_file).then_some(Description { id, program, settings })
        };
        files.filter_map(description).collect()
    }

    /// The program that a command line starts, if it is there, and whether it gets a file to open or run.
    fn started_by(&self, command: &str) -> Option<(PathBuf, bool)> {
        // In a service, this says to ignore a failure, and `%h` is the home folder.
        let command = command.trim_start_matches('-');
        let (first, arguments) = match command.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"')?,
            None => command.split_once(char::is_whitespace).unwrap_or((command, "")),
        };
        let files = match first.strip_prefix("%h/") {
            Some(path) => vec![self.places.home.join(path)],
            None if first.starts_with('/') => vec![PathBuf::from(first)],
            None => self.bin.iter().map(|bin| bin.join(first)).collect(),
        };
        // The desktop puts what the user opens in place of `%U` and the like.
        let is_file = |argument: &str| !argument.starts_with('-') && argument.contains(['/', '.', '"', '\'']);
        let is_given_a_file = arguments.split_whitespace().any(|argument| argument.len() > 2 && is_file(argument));
        Some((files.into_iter().find(|file| is_program(file))?, is_given_a_file))
    }

    fn application(&self, program: &Program, starts: &Starts, programs: &Programs) -> Application {
        match program {
            Program::Known(known) => {
                let mut application = Application::new(known.names[0].to_owned(), known.title.to_owned(), None);
                application.add_known(known, &self.places);
                let names: Vec<_> = known.names.iter().copied().chain([known.title]).collect();
                self.add_programs(&mut application, &starts.files, &names);
                application
            }
            Program::Found { name, origin } => self.found(name, origin, starts, programs),
        }
    }

    fn found(&self, name: &str, origin: &Path, starts: &Starts, programs: &Programs) -> Application {
        // Two programs with one name can both be applications, but an id is there only once. The ending
        // keeps it apart from the names of programs.
        let key = starts.ids.first().map_or_else(|| name.to_owned(), |id| format!("{id}.desktop"));
        let title = starts.title.as_deref();
        // Names come from files that anyone can write, and end up in a terminal.
        let [key, shown] = [key.as_str(), title.unwrap_or(name)].map(|name| text(Path::new(name)));
        let mut application = Application::new(key, shown, None);

        let from_entry = starts.ids.iter().chain(&starts.classes).map(|name| (Evidence::EntryName, name.as_str()));
        let names = [(Evidence::ProgramName, name)].into_iter().chain(from_entry);
        let names: Vec<_> = names.filter(|(_, name)| is_name(name)).collect();
        for (evidence, name) in names.iter().filter(|(_, name)| self.is_only(name, origin, programs)) {
            for (role, place) in XDG {
                application.add(role, *evidence, self.places.find(Path::new(place).join(name), Metadata::is_dir));
            }
            application.add(Role::Data, *evidence, self.places.find(format!(".{name}"), Metadata::is_dir));
        }

        // For the folder it is installed in, what the user sees is enough, because the program has to be
        // in there.
        let title = title.filter(|title| is_name(title));
        let names: Vec<_> = names.into_iter().map(|(_, name)| name).chain(title).collect();
        self.add_programs(&mut application, &starts.files, &names);
        application
    }

    fn add_programs(&self, application: &mut Application, files: &[PathBuf], names: &[&str]) {
        for file in files.iter().filter_map(|file| file.canonicalize().ok()) {
            let mut folders = self.installed.iter().flat_map(|place| names.iter().map(|name| place.join(name)));
            let installed = folders.find(|folder| file != *folder && file.starts_with(folder));
            let installed = installed.and_then(|folder| self.places.resolve(&folder));
            application.add(Role::Program, Evidence::Installed, installed);
            let is_in_bin = self.bin.iter().any(|bin| file.parent() == Some(bin));
            let is_own = is_in_bin && self.is_on_disk_of_home(&file);
            application.add_program(file, is_own, &self.places);
        }
    }

    /// Whether only the program from this origin has the name, of all programs in the `bin` folders and all
    /// that something starts. Otherwise folders with the name could be another one's.
    fn is_only(&self, name: &str, origin: &Path, programs: &Programs) -> bool {
        let is_another = |program: &Program, starts: &Starts| match program {
            Program::Known(known) => known.names.contains(&name),
            Program::Found { name: own, origin: other } => {
                let mut names = [own].into_iter().chain(&starts.ids).chain(&starts.classes);
                other != origin && names.any(|other| other == name)
            }
        };
        let mut in_bin =
            self.bin.iter().chain(&self.other_bin).map(|bin| bin.join(name)).filter(|file| is_program(file));
        in_bin.all(|file| self.origin(&file).is_some_and(|other| other == origin))
            && !programs.iter().any(|(program, starts)| is_another(program, starts))
    }

    /// The scan leaves out any other disk. Often the home folder has one of its own.
    fn is_on_disk_of_home(&self, path: &Path) -> bool {
        let device = |path: &Path| fs::metadata(path).map(|metadata| metadata.dev()).ok();
        device(path) == device(self.places.home)
    }
}

/// Whether an entry or a service with this id is about the program it starts. Then it is called like the
/// program, or like the file that its command links to. The last part of the id is enough, as in
/// `org.example.Editor`, unless the program gets a file. In `backup.bash` it is the type of a script.
fn is_about(id: &str, program: &Path, is_given_a_file: bool) -> bool {
    let last = id.rsplit('.').next().filter(|_| !is_given_a_file);
    let is_called_so =
        |name: &OsStr| name.eq_ignore_ascii_case(id) || last.is_some_and(|last| name.eq_ignore_ascii_case(last));
    let target = program.canonicalize().ok();
    let mut names = [Some(program), target.as_deref()].into_iter().flatten().filter_map(Path::file_name);
    names.any(|name| is_called_so(name) || name.to_str().and_then(known).is_some())
}

fn is_program(file: &Path) -> bool {
    fs::metadata(file).is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

/// What a group of a desktop entry says, or a section of a service. Both are written the same way.
fn settings(file: &Path, group: &str) -> Option<HashMap<String, String>> {
    let text = String::from_utf8_lossy(&read_start(file)?).into_owned();
    let lines = text.lines().map(str::trim).skip_while(|line| *line != format!("[{group}]")).skip(1);
    let settings = lines.take_while(|line| !line.starts_with('[')).filter_map(|line| line.split_once('='));
    Some(settings.map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned())).collect())
}
