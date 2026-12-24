//! Applications on Linux: programs with a desktop entry, in the user's own `bin` folder, or run as a
//! user service (44).

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::{self, Metadata},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};

use reclaim_core::{Disk, Kind, Unit, read_start, text};

use super::{Application, Evidence, NAME, Places, Role, XDG, drop_disputed, is_name, known, list};

/// Finds applications the way Linux keeps them.
pub struct OnLinux<'a> {
    /// Where the system starts, which is `/` outside of tests.
    pub root: &'a str,
}

// Folders of the user are below the home folder, and those of the system below its root.
const USERS_BIN: &[&str] = &[".local/bin", "bin"];
const SYSTEMS_BIN: &[&str] = &["usr/local/bin", "usr/bin"];
/// Where a package gets a folder of its own.
const INSTALLED: &[&str] = &["opt", "usr/lib", "usr/lib64", "usr/share", "usr/local/lib", "usr/local/share"];
const USERS_ENTRIES: &[&str] = &[".local/share/applications"];
const SYSTEMS_ENTRIES: &[&str] = &["usr/local/share/applications", "usr/share/applications"];
/// Those of the system are parts of it, and no applications.
const USERS_SERVICES: &[&str] = &[".config/systemd/user", ".local/share/systemd/user"];

/// What starts a program, for each program's name.
type Programs = BTreeMap<String, Starts>;

#[derive(Default)]
struct Starts {
    files: Vec<PathBuf>,
    title: Option<String>,
    /// What the desktop entry calls the application, besides the program's name and what the user sees.
    names: Vec<String>,
}

impl Kind for OnLinux<'_> {
    fn name(&self) -> &'static str {
        NAME
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        let places = Places::new(disk, self.root);
        let mut applications: Vec<_> =
            programs(&places).into_iter().map(|(name, starts)| application(&name, starts, &places)).collect();
        // Without this the list is full of small tools, and they could dispute what is another's.
        applications.retain(Application::has_data);
        drop_disputed(&mut applications);
        applications.retain(Application::has_data);
        applications.into_iter().map(Application::into_unit).collect()
    }
}

fn programs(places: &Places) -> Programs {
    let mut programs = Programs::new();
    for file in places.folders(USERS_BIN, &[]).iter().flat_map(|folder| list(folder)).filter(|file| is_program(file)) {
        add(&mut programs, file);
    }
    for service in descriptions(&places.folders(USERS_SERVICES, &[]), "service", "Service", "ExecStart", places) {
        add(&mut programs, service.program);
    }
    let entries = places.folders(USERS_ENTRIES, SYSTEMS_ENTRIES);
    for mut entry in descriptions(&entries, "desktop", "Desktop Entry", "Exec", places) {
        let Some(starts) = add(&mut programs, entry.program) else { continue };
        let title = entry.settings.remove("Name").filter(|title| !title.is_empty());
        starts.names.push(entry.id);
        starts.names.extend(entry.settings.remove("StartupWMClass"));
        starts.title = starts.title.take().or(title);
    }
    programs
}

fn add(programs: &mut Programs, file: PathBuf) -> Option<&mut Starts> {
    let name = file.file_name()?.to_str()?;
    // Such an application can have several programs.
    let name = known(name).map_or(name, |known| known.names[0]);
    let starts = programs.entry(name.to_owned()).or_default();
    starts.files.push(file);
    Some(starts)
}

/// A desktop entry or a service.
struct Description {
    id: String,
    program: PathBuf,
    settings: HashMap<String, String>,
}

/// The entries or services that are about the program they start. Any other can start a web app through a
/// browser, or a script through an interpreter, and says nothing about either. One that is about its
/// program is called like it, as `org.example.Editor` is for `editor`.
fn descriptions(folders: &[PathBuf], extension: &str, group: &str, command: &str, places: &Places) -> Vec<Description> {
    let files = folders.iter().flat_map(|folder| list(folder));
    let files = files.filter(|file| file.extension().is_some_and(|found| found == extension));
    let description = |file: PathBuf| {
        let settings = settings(&file, group)?;
        let program = started_by(settings.get(command)?, places)?;
        let id = file.file_stem()?.to_str()?.to_owned();
        let ids = [id.as_str(), id.rsplit('.').next()?];
        let is_called_so =
            |file: &Path| file.file_name().is_some_and(|name| ids.iter().any(|id| name.eq_ignore_ascii_case(id)));
        let is_about_program = is_called_so(&program)
            || program.canonicalize().is_ok_and(|program| is_called_so(&program))
            || known(program.file_name()?.to_str()?).is_some();
        is_about_program.then_some(Description { id, program, settings })
    };
    files.filter_map(description).collect()
}

fn application(name: &str, starts: Starts, places: &Places) -> Application {
    // Names come from files that anyone can write, and end up in a terminal.
    let title = text(Path::new(starts.title.as_deref().unwrap_or(name)));
    let mut application = Application::new(text(Path::new(name)), title, None);
    let names = starts.names.iter().map(|name| (Evidence::EntryName, name.as_str()));
    let names: Vec<_> =
        [(Evidence::ProgramName, name)].into_iter().chain(names).filter(|(_, name)| is_name(name)).collect();
    let bins = places.folders(USERS_BIN, SYSTEMS_BIN);
    let namesakes = bins.iter().map(|bin| bin.join(name)).filter(|file| is_program(file));
    let namesakes: BTreeSet<_> = namesakes.filter_map(|file| file.canonicalize().ok()).collect();
    if let Some(known) = known(name) {
        application.add_known(known, places);
    } else if namesakes.len() < 2 {
        // With two programs of this name, the folders can be the other one's.
        for (evidence, name) in &names {
            for (role, place) in XDG {
                application.add(role, *evidence, places.find(Path::new(place).join(name), Metadata::is_dir));
            }
            application.add(Role::Data, *evidence, places.find(format!(".{name}"), Metadata::is_dir));
        }
    }
    // Here what the user sees is enough, because the program has to be in the folder.
    let title = starts.title.as_deref().filter(|title| is_name(title));
    let names: Vec<_> = names.into_iter().map(|(_, name)| name).chain(title).collect();
    let installed = places.folders(&[], INSTALLED);
    let installed: Vec<_> = installed.iter().flat_map(|place| names.iter().map(|name| place.join(name))).collect();
    for file in starts.files.iter().filter_map(|file| file.canonicalize().ok()) {
        let folder = installed.iter().find(|folder| file.starts_with(folder) && is_on_disk_of_home(folder, places));
        application.add(Role::Program, Evidence::Installed, folder.and_then(|folder| places.resolve(folder)));
        // Anywhere but in a `bin` folder, a claim on the file would take apart a folder of the user, or
        // of the tool that installed the program.
        let is_in_bin = bins.iter().any(|bin| file.parent() == Some(bin));
        if is_in_bin && is_on_disk_of_home(&file, places) && places.resolve(&file).is_some() {
            application.add(Role::Program, Evidence::Itself, Some(file));
        } else {
            application.unclaimed.insert(file);
        }
    }
    application
}

/// The scan leaves out any other disk. Often the home folder has one of its own.
fn is_on_disk_of_home(file: &Path, places: &Places) -> bool {
    let device = |path: &Path| fs::metadata(path).map(|metadata| metadata.dev()).ok();
    device(file) == device(places.home)
}

/// The program that a command line starts, if it is there.
fn started_by(command: &str, places: &Places) -> Option<PathBuf> {
    // In a service, the first says to ignore a failure, and `%h` is the home folder.
    let command = command.trim_start_matches('-').replace("%h", places.home.to_str()?);
    let first = match command.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => command.split_whitespace().next()?,
    };
    let files = match first.starts_with('/') {
        true => vec![PathBuf::from(first)],
        false => places.folders(USERS_BIN, SYSTEMS_BIN).iter().map(|bin| bin.join(first)).collect(),
    };
    files.into_iter().find(|file| is_program(file))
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
