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
// Where the system and other package managers put more programs. Those aren't applications (44), and can have
// the same names. The same goes for what starts with the system or the desktop.
const USERS_OTHER_BIN: &[&str] = &[".bun/bin", ".cargo/bin", ".nix-profile/bin", "go/bin"];
const SYSTEMS_OTHER_BIN: &[&str] = &["snap/bin", "home/linuxbrew/.linuxbrew/bin", "usr/sbin", "usr/local/sbin"];
const USERS_AUTOSTART: &[&str] = &[".config/autostart"];
const SYSTEMS_AUTOSTART: &[&str] = &["etc/xdg/autostart"];
const SYSTEMS_SERVICES: &[&str] = &["etc/systemd/system"];
/// Where a package gets a folder of its own. One inside of another comes first.
const INSTALLED: &[&str] = &[
    "usr/lib/node_modules",
    "usr/local/lib/node_modules",
    "opt",
    "usr/lib",
    "usr/lib64",
    "usr/share",
    "usr/local/lib",
    "usr/local/share",
];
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

/// Where the programs with a name come from.
type Origins = HashMap<String, HashSet<PathBuf>>;

/// How a desktop entry or a service is written. Both have the same format, and a service has no names.
struct Format {
    extension: &'static str,
    group: &'static str,
    command: &'static str,
    has_names: bool,
}

const SERVICE: Format = Format { extension: "service", group: "Service", command: "ExecStart", has_names: false };
const ENTRY: Format = Format { extension: "desktop", group: "Desktop Entry", command: "Exec", has_names: true };

/// A desktop entry or a service. A service has none of the last three.
struct Description {
    /// What its command starts, and what else the command leads to.
    file: Option<PathBuf>,
    mentioned: Vec<PathBuf>,
    /// The program that it is about. There is none if it is about something that its file opens or runs.
    program: Option<Program>,
    id: Option<String>,
    class: Option<String>,
    title: Option<String>,
}

/// The folders to look in, without links in their paths.
struct Search<'a> {
    places: Places<'a>,
    users_bin: Vec<PathBuf>,
    /// The user's and the system's.
    bin: Vec<PathBuf>,
    /// Those where a program can be claimed. If a link leads to a folder of the user, that is no `bin`
    /// folder.
    own_bin: Vec<PathBuf>,
    other_bin: Vec<PathBuf>,
    installed: Vec<PathBuf>,
}

impl Kind for OnLinux<'_> {
    fn name(&self) -> &'static str {
        NAME
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        let (home, root) = (disk.home(), Path::new(self.root));
        let users_bin = folders(home, USERS_BIN);
        let search = Search {
            places: Places::new(disk),
            bin: [users_bin.clone(), folders(root, SYSTEMS_BIN)].concat(),
            own_bin: USERS_BIN.iter().map(|bin| home.join(bin)).chain(folders(root, SYSTEMS_BIN)).collect(),
            users_bin,
            other_bin: [folders(home, USERS_OTHER_BIN), folders(root, SYSTEMS_OTHER_BIN)].concat(),
            installed: folders(root, INSTALLED),
        };
        let entries = [folders(home, USERS_ENTRIES), folders(root, SYSTEMS_ENTRIES)].concat();
        let mut descriptions = search.descriptions(&folders(home, USERS_SERVICES), &SERVICE);
        descriptions.extend(search.descriptions(&entries, &ENTRY));
        let autostart = [folders(home, USERS_AUTOSTART), folders(root, SYSTEMS_AUTOSTART)].concat();
        let mut others = search.descriptions(&autostart, &ENTRY);
        others.extend(search.descriptions(&folders(root, SYSTEMS_SERVICES), &SERVICE));
        descriptions.extend(others.into_iter().map(|other| Description { program: None, ..other }));
        let origins = search.origins(&descriptions);
        let programs = search.programs(descriptions);
        let mut applications: Vec<_> =
            programs.iter().map(|(program, starts)| search.application(program, starts, &origins)).collect();
        // Without this the list is full of small tools, and they could dispute what is another's.
        applications.retain(Application::has_data);
        drop_disputed(&mut applications);
        applications.retain(Application::has_data);
        applications.into_iter().map(Application::into_unit).collect()
    }
}

impl Search<'_> {
    fn programs(&self, descriptions: Vec<Description>) -> Programs {
        let mut programs = Programs::new();
        for file in self.users_bin.iter().flat_map(|folder| list(folder)).filter(|file| is_program(file)) {
            let Some(program) = self.program(&file) else { continue };
            programs.entry(program).or_default().files.push(file);
        }
        for description in descriptions {
            let (Some(program), Some(file)) = (description.program, description.file) else { continue };
            let starts = programs.entry(program).or_default();
            starts.files.push(file);
            starts.ids.extend(description.id);
            starts.classes.extend(description.class);
            starts.title = starts.title.take().or(description.title);
        }
        programs
    }

    /// Every program there is, by the names of its file, of a link to it and of its window. It doesn't
    /// matter whether it is an application, because folders with one of these names can be its own.
    fn origins(&self, descriptions: &[Description]) -> Origins {
        let in_bin = self.bin.iter().chain(&self.other_bin).flat_map(|bin| list(bin)).filter(|file| is_program(file));
        let started = descriptions.iter().filter_map(|description| {
            // An entry that is about something else has the name of that.
            let id = description.id.clone().filter(|_| description.program.is_some());
            Some((description.file.clone()?, [description.class.clone(), id]))
        });
        let mentioned = descriptions.iter().flat_map(|description| description.mentioned.clone());
        let mut origins = Origins::new();
        for (file, names) in in_bin.chain(mentioned).map(|file| (file, [None, None])).chain(started) {
            let target = file.canonicalize().unwrap_or_else(|_| file.clone());
            let of_files = [&file, &target].into_iter().filter_map(|file| file.file_name()?.to_str());
            for name in of_files.map(str::to_owned).chain(names.into_iter().flatten()) {
                origins.entry(name).or_default().insert(self.origin(&target));
            }
        }
        origins
    }

    /// The program that a file is. Snap starts all of its applications with one file, and they have their
    /// data somewhere else (79).
    fn program(&self, file: &Path) -> Option<Program> {
        let target = file.canonicalize().ok().filter(|target| !target.ends_with("usr/bin/snap"))?;
        let name = file.file_name()?.to_str()?;
        let known = known(name).or_else(|| known(target.file_name()?.to_str()?));
        Some(match known {
            Some(known) => Program::Known(known),
            None => Program::Found { name: name.to_owned(), origin: self.origin(&target) },
        })
    }

    fn origin(&self, target: &Path) -> PathBuf {
        let package = |place: &PathBuf| Some(place.join(target.strip_prefix(place).ok()?.components().next()?));
        self.installed.iter().find_map(package).unwrap_or_else(|| target.to_owned())
    }

    fn descriptions(&self, folders: &[PathBuf], format: &Format) -> Vec<Description> {
        let mut ids = HashSet::new();
        let files = folders.iter().flat_map(|folder| list(folder));
        let files = files.filter(|file| file.extension().is_some_and(|extension| extension == format.extension));
        let description = |described: PathBuf| {
            // The first with an id replaces the others, also if it is broken. Their programs are still there.
            let is_replaced = !ids.insert(described.file_name().map(OsStr::to_owned));
            let mut settings = settings(&described, format.group)?;
            let command = settings.remove(format.command)?;
            let started = self.started_by(&command);
            let id = described.file_stem()?.to_str()?;
            let is_about = |program: &Program| match program {
                Program::Known(_) => true,
                Program::Found { .. } => !is_replaced && started.as_ref().is_some_and(|started| is_about(id, started)),
            };
            Some(Description {
                program: started.as_ref().and_then(|(file, _)| self.program(file)).filter(is_about),
                id: format.has_names.then(|| id.to_owned()),
                class: settings.remove("StartupWMClass"),
                title: settings.remove("Name").filter(|title| !title.is_empty()),
                // Without a program that starts, any word can be the one.
                mentioned: self.mentioned_in(started.as_ref().map_or(&command, |(_, arguments)| arguments)),
                file: started.map(|(file, _)| file),
            })
        };
        files.filter_map(description).collect()
    }

    /// The program that a command line starts, if it is there, and what it gets.
    fn started_by<'a>(&self, command: &'a str) -> Option<(PathBuf, &'a str)> {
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
        Some((files.into_iter().find(|file| is_program(file))?, arguments))
    }

    /// The programs that a command leads to, also inside of what a shell runs. A path that starts in a folder
    /// only the command knows counts too, because nothing shows that it leads to no program.
    fn mentioned_in(&self, command: &str) -> Vec<PathBuf> {
        let words = command.split([' ', '\t', '"', '\'', ';', '&', '|', '=', '(', ')']);
        let words = words.filter(|word| word.contains('/') && !word.contains("://"));
        let paths = words.map(|word| {
            let in_home = ["%h/", "~/", "$HOME/"].iter().find_map(|home| word.strip_prefix(home));
            in_home.map_or_else(|| PathBuf::from(word), |path| self.places.home.join(path))
        });
        paths.filter(|path| path.is_relative() || is_program(path)).collect()
    }

    fn application(&self, program: &Program, starts: &Starts, origins: &Origins) -> Application {
        match program {
            Program::Known(known) => {
                let mut application = Application::new(known.names[0].to_owned(), known.title.to_owned(), None);
                application.add_known(known, &self.places);
                let names: Vec<_> = known.names.iter().copied().chain([known.title]).collect();
                self.add_programs(&mut application, &starts.files, &names);
                application
            }
            Program::Found { name, origin } => self.found(name, origin, starts, origins),
        }
    }

    fn found(&self, name: &str, origin: &Path, starts: &Starts, origins: &Origins) -> Application {
        // Two programs with one name can both be applications, but an id is there only once.
        let key = starts.ids.first().map_or_else(|| name.to_owned(), |id| format!("{id}.desktop"));
        let title = starts.title.as_deref();
        // Names come from files that anyone can write, and end up in a terminal.
        let [key, shown] = [key.as_str(), title.unwrap_or(name)].map(|name| text(Path::new(name)));
        let mut application = Application::new(key, shown, None);

        let from_entry = starts.ids.iter().chain(&starts.classes).map(|name| (Evidence::EntryName, name.as_str()));
        let names = [(Evidence::ProgramName, name)].into_iter().chain(from_entry);
        let names: Vec<_> = names.filter(|(_, name)| is_name(name)).collect();
        // Otherwise folders with the name could be another program's.
        let is_only = |name: &str| origins.get(name).is_some_and(|others| others.iter().all(|other| other == origin));
        for (evidence, name) in names.iter().filter(|(_, name)| is_only(name)) {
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
            let is_in_bin = self.own_bin.iter().any(|bin| file.parent() == Some(bin));
            let is_own = is_in_bin && self.is_on_disk_of_home(&file);
            application.add_program(file, is_own, &self.places);
        }
    }

    /// The scan leaves out any other disk. Often the home folder has one of its own.
    fn is_on_disk_of_home(&self, path: &Path) -> bool {
        let device = |path: &Path| fs::metadata(path).map(|metadata| metadata.dev()).ok();
        device(path) == device(self.places.home)
    }
}

/// Whether an entry or a service with this id is about the program it starts. Then it is called like the
/// program, or like the file that its command links to. The last part of the id is enough, as in
/// `org.example.Editor`, unless the program could get something to run. In `backup.bash` that part is the
/// type of a script.
fn is_about(id: &str, (program, arguments): &(PathBuf, &str)) -> bool {
    let last = id.rsplit('.').next().filter(|_| has_only_options(arguments));
    let is_called_so =
        |name: &OsStr| name.eq_ignore_ascii_case(id) || last.is_some_and(|last| name.eq_ignore_ascii_case(last));
    let target = program.canonicalize().ok();
    [Some(program), target.as_ref()].into_iter().flatten().filter_map(|file| file.file_name()).any(is_called_so)
}

/// Whether a program gets nothing but options without a value, and what the user opens. Anything else
/// could be a script, or lead to one.
fn has_only_options(arguments: &str) -> bool {
    arguments.split_whitespace().all(|argument| match argument.strip_prefix("--") {
        Some(option) => !option.contains('='),
        None => ["%f", "%F", "%u", "%U"].contains(&argument) || argument.len() == 2 && argument.starts_with('-'),
    })
}

/// Desktops ask that an entry can be executed too. It is no program for that, and so no program has a name
/// that ends like the key of an application with an entry.
fn is_program(file: &Path) -> bool {
    let is_entry = file.extension().is_some_and(|extension| extension == "desktop");
    let can_run = |metadata: Metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0;
    !is_entry && fs::metadata(file).is_ok_and(can_run)
}

/// What a group of a desktop entry says, or a section of a service. Both are written the same way.
fn settings(file: &Path, group: &str) -> Option<HashMap<String, String>> {
    let text = String::from_utf8_lossy(&read_start(file)?).into_owned();
    let lines = text.lines().map(str::trim).skip_while(|line| *line != format!("[{group}]")).skip(1);
    let settings = lines.take_while(|line| !line.starts_with('[')).filter_map(|line| line.split_once('='));
    Some(settings.map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned())).collect())
}
