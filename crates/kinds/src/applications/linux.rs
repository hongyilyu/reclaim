//! Applications on Linux: programs with a desktop entry, in the user's own `bin` folder, or run as a
//! user service (44).

mod launchers;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::OsStr,
    fs::{self, Metadata},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};

use reclaim_core::{Disk, Kind, Unit, text};

use self::launchers::{Launcher, mentions, searchable, words};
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
// What else starts programs. None of it makes an application, and all of it shows that there is a program.
const USERS_LAUNCHERS: &[&str] = &[".config/autostart", ".local/share/dbus-1/services"];
const SYSTEMS_LAUNCHERS: &[&str] = &[
    "etc/xdg/autostart",
    "var/lib/snapd/desktop/applications",
    "etc/systemd",
    "lib/systemd",
    "usr/lib/systemd",
    "usr/local/lib/systemd",
    "usr/local/share/dbus-1",
    "usr/share/dbus-1",
];
/// Here the user can have anything else too, in folders of any size.
const DESKTOP: &[&str] = &["Desktop"];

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
    files: Vec<PathBuf>,
    title: Option<String>,
    ids: Vec<String>,
    classes: Vec<String>,
}

type Programs = BTreeMap<Program, Starts>;

/// What a launcher starts, as far as that is certain.
struct Starter {
    launcher: Launcher,
    /// The file that its main command starts, and where that comes from.
    main: Option<(PathBuf, PathBuf)>,
    commands: Vec<Command>,
}

struct Command {
    /// To look for names in.
    text: String,
    /// Where the program that it starts comes from.
    origin: Option<PathBuf>,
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
    /// Where the programs that are there come from, by the names of their files and of links to them.
    origins: HashMap<String, HashSet<PathBuf>>,
    starters: Vec<Starter>,
}

impl Kind for OnLinux<'_> {
    fn name(&self) -> &'static str {
        NAME
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        let (home, root) = (disk.home(), Path::new(self.root));
        let users_bin = folders(home, USERS_BIN);
        let mut search = Search {
            places: Places::new(disk),
            bin: [users_bin.clone(), folders(root, SYSTEMS_BIN)].concat(),
            own_bin: USERS_BIN.iter().map(|bin| home.join(bin)).chain(folders(root, SYSTEMS_BIN)).collect(),
            users_bin,
            other_bin: [folders(home, USERS_OTHER_BIN), folders(root, SYSTEMS_OTHER_BIN)].concat(),
            installed: folders(root, INSTALLED),
            origins: HashMap::new(),
            starters: Vec::new(),
        };
        let services = folders(home, USERS_SERVICES);
        let entries = [folders(home, USERS_ENTRIES), folders(root, SYSTEMS_ENTRIES)].concat();
        let others = [folders(home, USERS_LAUNCHERS), folders(root, SYSTEMS_LAUNCHERS)].concat();
        let everywhere = [services.clone(), entries.clone(), others].concat();
        let files = [launchers::files(&everywhere, true), launchers::files(&folders(home, DESKTOP), false)].concat();
        search.starters = files.into_iter().filter_map(|file| Some(search.starter(Launcher::read(file)?))).collect();
        search.origins = search.origins();
        let programs = search.programs(&[services, entries].concat());
        let mut applications: Vec<_> =
            programs.iter().map(|(program, starts)| search.application(program, starts)).collect();
        // Without this the list is full of small tools, and they could dispute what is another's.
        applications.retain(Application::has_data);
        drop_disputed(&mut applications);
        applications.retain(Application::has_data);
        applications.into_iter().map(Application::into_unit).collect()
    }
}

impl Search<'_> {
    /// The programs that can be applications.
    fn programs(&self, launchers: &[PathBuf]) -> Programs {
        let mut programs = Programs::new();
        for file in self.users_bin.iter().flat_map(|folder| list(folder)).filter(|file| is_program(file)) {
            let Some(program) = self.program(&file) else { continue };
            programs.entry(program).or_default().files.push(file);
        }
        let mut ids = HashSet::new();
        for Starter { launcher, main, .. } in &self.starters {
            if !launchers.iter().any(|folder| launcher.file.parent() == Some(folder)) {
                continue;
            }
            // The first with an id replaces the others, also if it is broken.
            let is_first = ids.insert(launcher.file.file_name());
            let Some((file, _)) = main else { continue };
            let Some(program) = self.program(file) else { continue };
            if matches!(program, Program::Found { .. }) && !(is_first && is_about(launcher, file)) {
                continue;
            }
            let starts = programs.entry(program).or_default();
            starts.files.push(file.clone());
            starts.ids.extend(launcher.is_entry.then(|| launcher.id.clone()));
            starts.classes.extend(launcher.class.clone());
            starts.title = starts.title.take().or_else(|| launcher.title.clone());
        }
        programs
    }

    fn starter(&self, launcher: Launcher) -> Starter {
        let started = |command: &String| self.started_by(command, launcher.is_entry);
        let main = launcher.main.as_ref().and_then(started);
        let commands = launcher
            .commands
            .iter()
            .map(|command| Command { text: searchable(command), origin: started(command).map(|(_, origin)| origin) });
        Starter { main, commands: commands.collect(), launcher }
    }

    /// The file that a command starts, and where that comes from. A path that isn't absolute starts in a
    /// folder that only the command knows. A name alone can lead to any program with it, so there has to be
    /// just one, and a service has folders of its own to look in.
    fn started_by(&self, command: &str, is_entry: bool) -> Option<(PathBuf, PathBuf)> {
        let first = first_word(command)?;
        let files = match first.contains('/') {
            true => vec![self.path(first)?],
            false if is_entry => self.bin.iter().chain(&self.other_bin).map(|bin| bin.join(first)).collect(),
            false => Vec::new(),
        };
        let mut files = files.into_iter().filter(|file| is_program(file));
        let file = files.next()?;
        let origin = self.origin(&file.canonicalize().ok()?);
        let is_same = |file: PathBuf| file.canonicalize().is_ok_and(|target| self.origin(&target) == origin);
        files.all(is_same).then_some((file, origin))
    }

    /// The path that a word in a command is, if it says where it starts.
    fn path(&self, word: &str) -> Option<PathBuf> {
        let in_home = ["%h/", "~/", "$HOME/", "${HOME}/"].iter().find_map(|home| word.strip_prefix(home));
        in_home.map(|path| self.places.home.join(path)).or_else(|| word.starts_with('/').then(|| PathBuf::from(word)))
    }

    /// Where the programs come from that are in a `bin` folder or that a command leads to. It doesn't matter
    /// whether they are applications, because folders with one of these names can be theirs.
    fn origins(&self) -> HashMap<String, HashSet<PathBuf>> {
        let in_bin = self.bin.iter().chain(&self.other_bin).flat_map(|bin| list(bin));
        let started = self.starters.iter().filter_map(|starter| Some(starter.main.as_ref()?.0.clone()));
        let commands = self.starters.iter().flat_map(|starter| &starter.commands);
        let mentioned = commands.flat_map(|command| words(&command.text)).filter_map(|word| self.path(word));
        let mut origins: HashMap<_, HashSet<_>> = HashMap::new();
        for file in in_bin.chain(started).chain(mentioned).filter(|file| is_program(file)) {
            let Ok(target) = file.canonicalize() else { continue };
            for name in [&file, &target].into_iter().filter_map(|file| file.file_name()?.to_str()) {
                origins.entry(name.to_owned()).or_default().insert(self.origin(&target));
            }
        }
        origins
    }

    /// Whether a folder with the name can only be that of the program from this origin. No other program that
    /// is there has the name, and each launcher that has it means this one. If a command can't be followed,
    /// that is no sign that it starts nothing.
    fn is_only(&self, name: &str, origin: &Path) -> bool {
        let is_same = |other: &PathBuf| other == origin;
        let means_this = |starter: &Starter| {
            let is_own = starter.main.as_ref().is_some_and(|(_, main)| is_same(main));
            let is_this = |word: &str| match self.path(word) {
                Some(path) if is_own && path.is_dir() => true,
                Some(path) => path.canonicalize().is_ok_and(|target| self.origin(&target) == origin),
                None => is_own && !word.contains('/'),
            };
            let others = starter.commands.iter().filter(|command| !command.origin.as_ref().is_some_and(is_same));
            let mut words = others.flat_map(|command| mentions(&command.text, name)).peekable();
            // The launcher can have the name too, if a command in it leads to this program, as after `env`.
            let is_named = starter.launcher.names().any(|other| other == name);
            (is_own || !is_named || words.peek().is_some()) && words.all(is_this)
        };
        self.origins.get(name).is_none_or(|others| others.iter().all(is_same)) && self.starters.iter().all(means_this)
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
        let package =
            self.installed.iter().find_map(package).filter(|package| package.file_name() == target.file_name());
        package.unwrap_or_else(|| target.to_owned())
    }

    fn application(&self, program: &Program, starts: &Starts) -> Application {
        match program {
            Program::Known(known) => {
                let mut application = Application::new(known.names[0].to_owned(), known.title.to_owned(), None);
                application.add_known(known, &self.places);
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
            let folders =
                folders.filter_map(|(role, folder)| Some((role, self.places.find(folder, Metadata::is_dir)?)));
            let folders: Vec<_> = folders.collect();
            if !folders.is_empty() && self.is_only(name, origin) {
                folders.into_iter().for_each(|(role, folder)| application.add(role, *evidence, Some(folder)));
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

/// Whether a launcher is about the program it starts. Then it is called like the program, or like the file
/// that its command links to. The last part of its id is enough, as in `org.example.Editor`, unless the
/// program could get something to run. In `backup.bash` that part is the type of a script.
fn is_about(Launcher { id, main, .. }: &Launcher, program: &Path) -> bool {
    let last = id.rsplit('.').next().filter(|_| main.as_deref().is_some_and(has_only_options));
    let is_called_so =
        |name: &OsStr| name.eq_ignore_ascii_case(id) || last.is_some_and(|last| name.eq_ignore_ascii_case(last));
    let target = program.canonicalize().ok();
    [Some(program), target.as_deref()].into_iter().flatten().filter_map(Path::file_name).any(is_called_so)
}

/// Whether a program gets nothing but options without a value, and what the user opens. Anything else
/// could be a script, or lead to one.
fn has_only_options(command: &str) -> bool {
    let arguments = first_word(command).and_then(|first| command.split_once(first)).map_or("", |(_, rest)| rest);
    arguments.trim_start_matches('"').split_whitespace().all(|argument| match argument.strip_prefix("--") {
        Some(option) => !option.contains('='),
        None => ["%f", "%F", "%u", "%U"].contains(&argument) || argument.len() == 2 && argument.starts_with('-'),
    })
}

/// The program or path at the start of a command.
fn first_word(command: &str) -> Option<&str> {
    match command.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        None => command.split_whitespace().next(),
    }
}

/// Desktops ask that an entry can be executed too. It is no program for that, and so no program has a name
/// that ends like the key of an application with an entry.
fn is_program(file: &Path) -> bool {
    let is_entry = file.extension().is_some_and(|extension| extension == "desktop");
    let can_run = |metadata: Metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0;
    !is_entry && fs::metadata(file).is_ok_and(can_run)
}
