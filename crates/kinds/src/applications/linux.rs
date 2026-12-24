//! Applications on Linux: programs with a desktop entry, in the user's own `bin` folder, or run as a
//! user service (44).

use std::{
    collections::{BTreeMap, HashMap},
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use reclaim_core::{Disk, Kind, Unit, read_start};

use super::{Application, Evidence, NAME, Places, Role, drop_disputed, is_name, known, list};

/// Finds applications the way Linux keeps them.
pub struct OnLinux;

/// Where a command without a path is looked for. A path that isn't absolute is below the home folder,
/// here and in the lists below.
const BIN: [&str; 5] = [".local/bin", "bin", "/usr/local/bin", "/usr/bin", "/bin"];
const USERS_BIN: &[&str] = &[BIN[0], BIN[1]];
const ENTRIES: &[&str] = &[".local/share/applications", "/usr/local/share/applications", "/usr/share/applications"];
/// Not those of the system, which are parts of it and no applications.
const USERS_SERVICES: &[&str] = &[".config/systemd/user", ".local/share/systemd/user"];
/// Where the XDG base directory specification puts an application's folders.
const PLACES: [(Role, &str); 4] =
    [(Role::Data, ".local/share"), (Role::Data, ".config"), (Role::Data, ".local/state"), (Role::Cache, ".cache")];

/// What starts a program, for each program's name.
type Programs = BTreeMap<String, Starts>;

#[derive(Default)]
struct Starts {
    files: Vec<PathBuf>,
    title: Option<String>,
    /// What the desktop entry calls the application, besides the program's name.
    names: Vec<String>,
}

impl Kind for OnLinux {
    fn name(&self) -> &'static str {
        NAME
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        let places = Places::new(disk);
        let mut applications: Vec<_> =
            programs(disk.home()).into_iter().map(|(name, starts)| application(name, starts, &places)).collect();
        // Without this the list is full of small tools, and they could dispute what is another's.
        applications.retain(Application::has_data);
        drop_disputed(&mut applications);
        applications.retain(Application::has_data);
        applications.into_iter().map(Application::into_unit).collect()
    }
}

fn programs(home: &Path) -> Programs {
    let files = |folders: &[&str], extension: &str| -> Vec<PathBuf> {
        let files = folders.iter().flat_map(|folder| list(&home.join(folder)));
        files.filter(|file| file.extension().unwrap_or_default() == extension).collect()
    };
    let mut programs = Programs::new();
    for file in USERS_BIN.iter().flat_map(|folder| list(&home.join(folder))).filter(|file| is_program(file)) {
        add(&mut programs, file);
    }
    for service in files(USERS_SERVICES, "service") {
        let Some(settings) = settings(&service, "Service") else { continue };
        // These can stand before the path, and `%h` is the home folder.
        let command =
            settings.get("ExecStart").map(|command| command.trim_start_matches(['-', '@', ':', '+', '!', '|']));
        let command = command.map(|command| command.replace("%h", &home.to_string_lossy()));
        if let Some(file) = command.and_then(|command| started_by(&command, home)) {
            add(&mut programs, file);
        }
    }
    for entry in files(ENTRIES, "desktop") {
        let Some(settings) = settings(&entry, "Desktop Entry") else { continue };
        let Some(file) = settings.get("Exec").and_then(|command| started_by(command, home)) else { continue };
        // An entry can also start a web app through a browser, or a game through a launcher. Its names
        // are those of the program only if it is called like the program, as in `org.example.editor`.
        let Some(id) = entry.file_stem().and_then(|id| id.to_str()) else { continue };
        let last = id.rsplit('.').next().unwrap_or(id);
        let is_called_so = |file: &Path| file.file_name().is_some_and(|name| name.eq_ignore_ascii_case(last));
        let is_about_program = is_called_so(&file) || file.canonicalize().is_ok_and(|file| is_called_so(&file));
        let Some(starts) = add(&mut programs, file).filter(|_| is_about_program) else { continue };
        let names = ["Name", "StartupWMClass"].map(|key| settings.get(key).cloned());
        if starts.title.is_none() {
            starts.title.clone_from(&names[0]);
        }
        starts.names.push(id.to_owned());
        starts.names.extend(names.into_iter().flatten().filter(|name| is_name(name)));
    }
    programs
}

fn add(programs: &mut Programs, file: PathBuf) -> Option<&mut Starts> {
    let starts = programs.entry(file.file_name()?.to_str()?.to_owned()).or_default();
    starts.files.push(file);
    Some(starts)
}

fn application(name: String, starts: Starts, places: &Places) -> Application {
    let title = starts.title.unwrap_or_else(|| name.clone());
    let mut application = Application::new(name.clone(), title, None);
    if let Some(known) = known(&name) {
        application.add_known(known, places);
    } else {
        let names = [(Evidence::ProgramName, &name)].into_iter();
        for (evidence, name) in names.chain(starts.names.iter().map(|name| (Evidence::EntryName, name))) {
            for (role, place) in PLACES {
                application.add(role, evidence, places.find(Path::new(place).join(name)));
            }
            application.add(Role::Data, evidence, places.find(format!(".{name}")));
        }
    }
    for file in starts.files.iter().filter_map(|file| file.canonicalize().ok()) {
        if let Some(file) = places.resolve(&file).filter(|file| is_own(file, &application, places)) {
            application.add(Role::Program, Evidence::AroundProgram, around(&file, &name, places));
            application.add(Role::Program, Evidence::Itself, Some(file));
        } else {
            application.elsewhere.insert(file);
        }
    }
    application
}

/// Whether a program is the application's own. In the home folder that takes the user's `bin` folder or
/// a folder of the application. Anything else there belongs to the user, or to the tool that installed
/// the program, and claiming a file inside would take that folder apart.
fn is_own(file: &Path, application: &Application, places: &Places) -> bool {
    let is_in = |folder: &Path| file.starts_with(folder);
    !is_in(places.home)
        || USERS_BIN.iter().any(|folder| is_in(&places.home.join(folder)))
        || application.owns.iter().any(|(.., folder)| is_in(folder))
}

/// The folder around a program that has its name, such as `/opt/editor` for `/opt/editor/bin/editor`.
fn around(file: &Path, name: &str, places: &Places) -> Option<PathBuf> {
    places.resolve(file.ancestors().skip(1).find(|folder| folder.ends_with(name))?)
}

/// The program that a command line starts, if it is there.
fn started_by(command: &str, home: &Path) -> Option<PathBuf> {
    let first = match command.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        None => command.split_whitespace().next(),
    };
    let first = first?;
    BIN.iter().map(|folder| home.join(folder).join(first)).find(|file| is_program(file))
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
