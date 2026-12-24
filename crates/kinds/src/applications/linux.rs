//! Applications on Linux: programs with a desktop entry, in the user's own `bin` folder, or run as a
//! user service (44).

mod launchers;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, Metadata},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};

use reclaim_core::{Disk, Kind, Unit, read_file, text};

use self::launchers::{Command, Launcher, WrittenPath, has_name, without_home};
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
// the same names.
const USERS_OTHER_BIN: &[&str] = &[".bun/bin", ".cargo/bin", ".nix-profile/bin", "go/bin"];
const SYSTEMS_OTHER_BIN: &[&str] = &["snap/bin", "home/linuxbrew/.linuxbrew/bin", "usr/sbin", "usr/local/sbin"];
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
// Where the other launchers are. None of them makes an application, and each shows that there is a program.
const USERS_LAUNCHERS: &[&str] = &[
    ".config/autostart",
    ".config/systemd",
    ".local/share/systemd",
    ".local/share/dbus-1/services",
    ".nix-profile/share/applications",
];
const SYSTEMS_LAUNCHERS: &[&str] = &[
    "etc/xdg/autostart",
    "home/linuxbrew/.linuxbrew/share/applications",
    "var/lib/snapd/desktop/applications",
    "etc/systemd",
    "etc/xdg/systemd",
    "lib/systemd",
    "usr/lib/systemd",
    "usr/local/lib/systemd",
    "usr/local/share/systemd",
    "usr/share/systemd",
    "usr/local/share/dbus-1",
    "usr/share/dbus-1",
];

#[derive(Eq, Ord, PartialEq, PartialOrd)]
enum Program {
    /// One application, whichever of its programs this is.
    Known(&'static Known),
    /// Two files with one name are two programs, unless they are from one package. The origin is the folder
    /// of the package if that has the same name, or else the file.
    Found { name: String, origin: PathBuf },
}

/// What starts a program, and what its desktop entries say about it.
#[derive(Default)]
struct Starts {
    /// Without links.
    files: Vec<PathBuf>,
    title: Option<String>,
    ids: Vec<String>,
    classes: Vec<String>,
}

type Programs = BTreeMap<Program, Starts>;

/// A program that something leads to.
#[derive(Clone)]
struct Found {
    file: PathBuf,
    /// Without links.
    target: PathBuf,
    origin: PathBuf,
}

/// A launcher, and what of it is certain on this disk.
struct Resolved {
    launcher: Launcher,
    commands: Vec<Start>,
}

struct Start {
    command: Command,
    started: Option<Found>,
    /// Every program that the command has the path of.
    leads_to: Vec<Found>,
    /// Whether it is certain where each path in it leads.
    is_certain: bool,
}

/// The folders to look in, without links in their paths.
struct Folders<'a> {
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

/// What can show that a name isn't only one program's (77).
struct Rivals<'a> {
    folders: &'a Folders<'a>,
    /// Where the programs in the `bin` folders come from, by the names of their files and of links to them.
    origins: HashMap<String, HashSet<PathBuf>>,
    launchers: Vec<Resolved>,
}

impl Kind for OnLinux<'_> {
    fn name(&self) -> &'static str {
        NAME
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        let (home, root) = (disk.home(), Path::new(self.root));
        let users_bin = folders(home, USERS_BIN);
        let search = Folders {
            places: Places::new(disk),
            bin: [users_bin.clone(), folders(root, SYSTEMS_BIN)].concat(),
            own_bin: USERS_BIN.iter().map(|bin| home.join(bin)).chain(folders(root, SYSTEMS_BIN)).collect(),
            users_bin,
            other_bin: [folders(home, USERS_OTHER_BIN), folders(root, SYSTEMS_OTHER_BIN)].concat(),
            installed: folders(root, INSTALLED),
        };
        let services = folders(home, USERS_SERVICES);
        let entries = [folders(home, USERS_ENTRIES), folders(root, SYSTEMS_ENTRIES)].concat();
        let others = [folders(home, USERS_LAUNCHERS), folders(root, SYSTEMS_LAUNCHERS)].concat();
        let everywhere = [services.clone(), entries.clone(), others].concat();
        let files = [launchers::files(&everywhere, true), launchers::files(&desktops(home), false)].concat();
        let launchers: Vec<_> = files.into_iter().map(|file| search.resolve(Launcher::read(file))).collect();
        let programs = search.programs(&launchers, &[services, entries].concat());
        // One is enough to say why applications are without their folders.
        if let Some(odd) = launchers.iter().find(|resolved| resolved.commands.iter().any(|start| !start.is_certain)) {
            let message = "A command in this launcher has a path that can't be read for sure, and could start any \
                           program. So no application gets the folders with its name";
            disk.warn(Some(&odd.launcher.file), message);
        }
        let rivals = Rivals { folders: &search, origins: search.origins(), launchers };
        let mut applications: Vec<_> =
            programs.iter().map(|(program, starts)| rivals.application(program, starts)).collect();
        // Without this the list is full of small tools, and they could dispute what is another's.
        applications.retain(Application::has_data);
        drop_disputed(&mut applications);
        applications.retain(Application::has_data);
        applications.into_iter().map(Application::into_unit).collect()
    }
}

/// The folder of the desktop, which has another name in other languages. The user can have anything else in
/// there too, in folders of any size.
fn desktops(home: &Path) -> Vec<PathBuf> {
    let names = read_file(&home.join(".config/user-dirs.dirs")).unwrap_or_default();
    let names = String::from_utf8_lossy(&names).into_owned();
    let own = names.lines().filter_map(|line| line.trim().strip_prefix("XDG_DESKTOP_DIR="));
    // Any other path is absolute, and stays that when it is joined.
    let own = own.map(|path| path.trim_matches('"')).map(|path| path.strip_prefix("$HOME/").unwrap_or(path));
    folders(home, &own.chain(["Desktop"]).collect::<Vec<_>>())
}

impl Resolved {
    fn main(&self) -> Option<&Start> {
        self.launcher.main.map(|main| &self.commands[main])
    }
}

impl Folders<'_> {
    /// The programs that can be applications: the user's own, and those with a launcher in one of these places.
    fn programs(&self, launchers: &[Resolved], places: &[PathBuf]) -> Programs {
        let mut programs = Programs::new();
        for found in self.users_bin.iter().flat_map(|folder| list(folder)).filter_map(|file| self.found(file)) {
            let Some(program) = found.program() else { continue };
            programs.entry(program).or_default().files.push(found.target);
        }
        let mut ids = HashSet::new();
        for resolved in launchers {
            let launcher = &resolved.launcher;
            if !places.iter().any(|folder| launcher.file.parent() == Some(folder)) {
                continue;
            }
            // The first with an id replaces the others, also if it is broken.
            let is_first = ids.insert(launcher.file.file_name());
            let Some(Start { command, started: Some(found), .. }) = resolved.main() else { continue };
            let Some(program) = found.program() else { continue };
            if matches!(program, Program::Found { .. }) && !(is_first && is_about(launcher, command, found)) {
                continue;
            }
            let starts = programs.entry(program).or_default();
            starts.files.push(found.target.clone());
            starts.ids.extend(launcher.is_entry.then(|| launcher.id.clone()));
            starts.classes.extend(launcher.class.clone());
            starts.title = starts.title.take().or_else(|| launcher.title.clone());
        }
        programs
    }

    fn resolve(&self, mut launcher: Launcher) -> Resolved {
        let commands = std::mem::take(&mut launcher.commands).into_iter().map(|command| {
            let started = self.started_by(&command, launcher.is_entry);
            let (mut leads_to, mut is_certain) = (Vec::from_iter(started.clone()), true);
            for WrittenPath { word, quoted, is_certain: is_plain } in command.paths() {
                let [word, quoted] = [Some(word), quoted].map(|path| self.path(path?));
                // An odd path that is there is no riddle.
                let is_there = quoted.as_ref().is_some_and(|path| path.exists());
                is_certain &= is_plain || is_there || word.as_ref().is_some_and(|path| path.is_file());
                leads_to.extend([word, quoted].into_iter().flatten().filter_map(|path| self.found(path)));
            }
            Start { command, started, leads_to, is_certain }
        });
        Resolved { commands: commands.collect(), launcher }
    }

    /// The program that a command starts. A path that isn't absolute starts in a folder that only the command
    /// knows. A name alone can lead to any program with it, so there has to be just one, and a service has
    /// folders of its own to look in.
    fn started_by(&self, command: &Command, is_entry: bool) -> Option<Found> {
        if command.program.contains('/') {
            return self.found(self.path(&command.program)?);
        }
        let bin = self.bin.iter().chain(&self.other_bin).filter(|_| is_entry);
        let mut found = bin.filter_map(|bin| self.found(bin.join(&command.program)));
        let first = found.next()?;
        found.all(|other| other.origin == first.origin).then_some(first)
    }

    fn found(&self, file: PathBuf) -> Option<Found> {
        let target = file.canonicalize().ok().filter(|_| is_program(&file))?;
        Some(Found { origin: self.origin(&target), file, target })
    }

    /// The path that a word in a command is, if it says where it starts.
    fn path(&self, word: &str) -> Option<PathBuf> {
        let in_home = without_home(word).and_then(|path| path.strip_prefix('/'));
        in_home.map(|path| self.places.home.join(path)).or_else(|| word.starts_with('/').then(|| PathBuf::from(word)))
    }

    fn origins(&self) -> HashMap<String, HashSet<PathBuf>> {
        let mut origins: HashMap<_, HashSet<_>> = HashMap::new();
        let files = self.bin.iter().chain(&self.other_bin).flat_map(|bin| list(bin));
        for found in files.filter_map(|file| self.found(file)) {
            for name in found.names() {
                origins.entry(name.to_owned()).or_default().insert(found.origin.clone());
            }
        }
        origins
    }

    fn origin(&self, target: &Path) -> PathBuf {
        let package = |place: &PathBuf| Some(place.join(target.strip_prefix(place).ok()?.components().next()?));
        let package =
            self.installed.iter().find_map(package).filter(|package| package.file_name() == target.file_name());
        package.unwrap_or_else(|| target.to_owned())
    }

    /// The scan leaves out any other disk. Often the home folder has one of its own.
    fn is_on_disk_of_home(&self, path: &Path) -> bool {
        let device = |path: &Path| fs::metadata(path).map(|metadata| metadata.dev()).ok();
        device(path) == device(self.places.home)
    }
}

impl Found {
    /// Snap starts all of its applications with one file, and none of them is recognized (79).
    fn program(&self) -> Option<Program> {
        let name = self.file.file_name()?.to_str().filter(|_| !self.target.ends_with("usr/bin/snap"))?;
        let known = self.names().find_map(known).map(Program::Known);
        Some(known.unwrap_or_else(|| Program::Found { name: name.to_owned(), origin: self.origin.clone() }))
    }

    /// The names of its file and of the link to it.
    fn names(&self) -> impl Iterator<Item = &str> {
        [&self.file, &self.target].into_iter().filter_map(|file| file.file_name()?.to_str())
    }
}

impl Rivals<'_> {
    /// Whether these folders with the name can only be those of the program from this origin.
    fn is_only(&self, name: &str, origin: &Path, folders: &[PathBuf]) -> bool {
        let has_another = self.origins.get(name).is_some_and(|others| others.iter().any(|other| other != origin));
        let could_mean_another = |resolved| self.could_mean_another(resolved, name, origin, folders);
        name.is_ascii() && !has_another && !self.launchers.iter().any(could_mean_another)
    }

    /// Whether a launcher has the name and could mean another program with it. If a command can't be followed,
    /// that is no sign that it starts nothing.
    fn could_mean_another(&self, resolved: &Resolved, name: &str, origin: &Path, folders: &[PathBuf]) -> bool {
        let is_this = |found: &Found| found.origin == origin;
        let starts_this = |start: &Start| start.started.as_ref().is_some_and(is_this);
        let is_own = resolved.commands.iter().any(starts_this);
        let mut means_this = is_own;
        for start in &resolved.commands {
            let starts_this = starts_this(start);
            if !start.is_certain {
                return true;
            }
            // What the program itself gets can be a part of it, unless that has the same name. Any other command is
            // judged for itself, because one launcher can start several programs.
            let is_called_so = |other: &str| if starts_this { other == name } else { has_name(other, name) };
            if start.leads_to.iter().any(|found| !is_this(found) && found.names().any(is_called_so)) {
                return true;
            }
            for word in start.command.mentions(name).filter(|_| !starts_this) {
                let path = self.folders.path(word);
                // What an own launcher does before and after can be about the folders of the program.
                let is_own_folder = |path: &PathBuf| is_own && folders.iter().any(|folder| path.starts_with(folder));
                let is_harmless = path.is_some_and(|path| {
                    is_own_folder(&path) || self.folders.found(path).is_some_and(|found| is_this(&found))
                });
                if !is_harmless {
                    return true;
                }
                means_this = true;
            }
        }
        !means_this && resolved.launcher.is_named(name)
    }

    fn application(&self, program: &Program, starts: &Starts) -> Application {
        match program {
            Program::Known(known) => {
                let mut application = Application::new(known.names[0].to_owned(), known.title.to_owned(), None);
                application.add_known(known, &self.folders.places);
                let names: Vec<_> = known.names.iter().copied().chain([known.title]).collect();
                self.add_programs(&mut application, &starts.files, &names);
                application
            }
            Program::Found { name, origin } => self.found(name, origin, starts),
        }
    }

    fn found(&self, name: &str, origin: &Path, starts: &Starts) -> Application {
        // Two programs with one name can both be applications, but an id is there only once.
        let key = starts.ids.first().map_or_else(|| name.to_owned(), |id| format!("{id}.desktop"));
        let title = starts.title.as_deref();
        // Names come from files that anyone can write, and end up in a terminal.
        let [key, shown] = [key.as_str(), title.unwrap_or(name)].map(|name| text(Path::new(name)));
        let mut application = Application::new(key, shown, None);

        let from_entry = starts.ids.iter().chain(&starts.classes).map(|name| (Evidence::EntryName, name.as_str()));
        let names = [(Evidence::ProgramName, name)].into_iter().chain(from_entry);
        let names: Vec<_> = names.filter(|(_, name)| is_name(name)).collect();
        for (evidence, name) in &names {
            let folders = XDG.iter().map(|(role, place)| (*role, Path::new(place).join(name)));
            let folders = folders.chain([(Role::Data, PathBuf::from(format!(".{name}")))]);
            let find = |(role, folder)| Some((role, self.folders.places.find(folder, Metadata::is_dir)?));
            let (roles, folders): (Vec<_>, Vec<_>) = folders.filter_map(find).unzip();
            if !folders.is_empty() && self.is_only(name, origin, &folders) {
                for (role, folder) in roles.into_iter().zip(folders) {
                    application.add(role, *evidence, Some(folder));
                }
            }
        }

        // For the folder it is installed in, what the user sees is enough, because the program has to be
        // in there.
        let title = title.filter(|title| is_name(title));
        let names: Vec<_> = names.into_iter().map(|(_, name)| name).chain(title).collect();
        self.add_programs(&mut application, &starts.files, &names);
        application
    }

    fn add_programs(&self, application: &mut Application, files: &[PathBuf], names: &[&str]) {
        let Folders { places, own_bin, installed, .. } = self.folders;
        for file in files.iter().cloned() {
            let mut folders = installed.iter().flat_map(|place| names.iter().map(|name| place.join(name)));
            let folder = folders.find(|folder| file != *folder && file.starts_with(folder));
            let folder = folder.and_then(|folder| places.resolve(&folder));
            application.add(Role::Program, Evidence::Installed, folder);
            let is_in_bin = own_bin.iter().any(|bin| file.parent() == Some(bin));
            let is_own = is_in_bin && self.folders.is_on_disk_of_home(&file);
            application.add_program(file, is_own, places);
        }
    }
}

/// Whether a launcher is about the program it starts. Then it is called like the program, or like the file
/// that its command links to. The last part of its id is enough, as in `org.example.Editor`, unless the
/// program could get something to run. In `backup.bash` that part is the type of a script.
fn is_about(launcher: &Launcher, command: &Command, found: &Found) -> bool {
    // What is after an `@` only says which one of several this is.
    let id = launcher.id.split('@').next().unwrap_or_default();
    let last = id.rsplit('.').next().filter(|_| command.has_only_options());
    found.names().any(|name| name.eq_ignore_ascii_case(id) || last.is_some_and(|last| name.eq_ignore_ascii_case(last)))
}

/// Desktops ask that an entry can be executed too. It is no program for that, and so no program has a name
/// that ends like the key of an application with an entry.
fn is_program(file: &Path) -> bool {
    let is_entry = file.extension().is_some_and(|extension| extension == "desktop");
    let can_run = |metadata: Metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0;
    !is_entry && fs::metadata(file).is_ok_and(can_run)
}
