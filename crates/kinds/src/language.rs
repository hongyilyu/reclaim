//! The languages: where their tools keep caches, and which folders they can recreate.

use std::{
    fs,
    path::{Path, PathBuf},
};

use reclaim_core::{Disk, read_small_file};

/// One programming ecosystem.
pub(crate) struct Language {
    pub(crate) name: &'static str,
    pub(crate) caches: &'static [Cache],
    build_output: &'static [BuildOutput],
}

/// Where one tool keeps what it downloads, below the home folder.
pub(crate) struct Cache {
    pub(crate) tool: &'static str,
    linux: &'static [&'static str],
    macos: &'static [&'static str],
}

impl Cache {
    pub(crate) fn folders(&self, home: &Path) -> Vec<PathBuf> {
        let folders = if cfg!(target_os = "macos") { self.macos } else { self.linux };
        folders.iter().map(|folder| home.join(folder)).collect()
    }
}

/// How to recognize a folder that a tool can recreate. Its name alone is never enough.
struct BuildOutput {
    /// The file or folder to look for.
    sign: &'static str,
    /// The folder it proves to be build output, if it does.
    folder: fn(&Path) -> Option<&Path>,
}

pub(crate) const LANGUAGES: &[Language] = &[
    Language {
        name: "Node",
        caches: &[
            Cache { tool: "npm", linux: &[".npm"], macos: &[".npm"] },
            Cache {
                tool: "Yarn",
                linux: &[".cache/yarn", ".yarn/berry/cache"],
                macos: &["Library/Caches/Yarn", ".yarn/berry/cache"],
            },
            Cache {
                tool: "pnpm",
                linux: &[".local/share/pnpm/store", ".cache/pnpm"],
                macos: &["Library/pnpm/store", "Library/Caches/pnpm"],
            },
            Cache { tool: "Bun", linux: &[".bun/install/cache"], macos: &[".bun/install/cache"] },
        ],
        build_output: &[
            BuildOutput { sign: "node_modules", folder: next_to_package_json },
            BuildOutput { sign: ".next", folder: next_to_package_json },
            BuildOutput { sign: ".turbo", folder: next_to_package_json },
        ],
    },
    Language {
        name: "Rust",
        caches: &[Cache {
            tool: "Cargo",
            linux: &[".cargo/registry", ".cargo/git"],
            macos: &[".cargo/registry", ".cargo/git"],
        }],
        build_output: &[BuildOutput { sign: CACHE_TAG, folder: tagged_by_cargo }],
    },
    Language {
        name: "Python",
        caches: &[
            Cache { tool: "pip", linux: &[".cache/pip"], macos: &["Library/Caches/pip"] },
            Cache { tool: "uv", linux: &[".cache/uv"], macos: &[".cache/uv"] },
            Cache {
                tool: "Poetry",
                // Its virtual environments are next to these, and belong to projects.
                linux: &[".cache/pypoetry/cache", ".cache/pypoetry/artifacts"],
                macos: &["Library/Caches/pypoetry/cache", "Library/Caches/pypoetry/artifacts"],
            },
        ],
        build_output: &[BuildOutput { sign: "pyvenv.cfg", folder: environment_of_a_project }],
    },
];

/// The file that marks a folder as a cache, whatever made it. See <https://bford.info/cachedir/>.
const CACHE_TAG: &str = "CACHEDIR.TAG";
const CACHE_TAG_START: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";

/// Whether this folder is tagged as a cache.
pub(crate) fn is_tagged_as_cache(folder: &Path) -> bool {
    read_small_file(&folder.join(CACHE_TAG)).is_some_and(|tag| tag.starts_with(CACHE_TAG_START))
}

fn next_to_package_json(folder: &Path) -> Option<&Path> {
    let is_folder = fs::symlink_metadata(folder).is_ok_and(|metadata| metadata.is_dir());
    (is_folder && folder.with_file_name("package.json").is_file()).then_some(folder)
}

fn tagged_by_cargo(tag: &Path) -> Option<&Path> {
    let text = read_small_file(tag)?;
    let by_cargo = text.windows(b"created by cargo".len()).any(|words| words == b"created by cargo");
    (text.starts_with(CACHE_TAG_START) && by_cargo).then(|| tag.parent()).flatten()
}

/// An environment is only replaceable if something next to it says what was installed. Tools such as
/// pipx keep installed programs in environments too, and nothing recreates those.
fn environment_of_a_project(configuration: &Path) -> Option<&Path> {
    const MANIFESTS: [&str; 5] = ["pyproject.toml", "requirements.txt", "setup.py", "setup.cfg", "Pipfile"];
    let environment = configuration.parent()?;
    let has_manifest = MANIFESTS.iter().any(|name| environment.with_file_name(name).is_file());
    (configuration.is_file() && has_manifest).then_some(environment)
}

/// Cargo leaves this file in every folder it builds into, also in one without a cache tag. It doesn't
/// prove that the folder can be recreated, because Cargo can be told to build into any folder.
const CARGO_BUILD: &str = ".rustc_info.json";

/// The names to look for before calling [`find_tool_folders`].
pub(crate) const TOOL_SIGNS: &[&str] = &[CACHE_TAG, CARGO_BUILD];

/// Folders whose insides have names that only a tool knows.
pub(crate) fn find_tool_folders(disk: &Disk) -> impl Iterator<Item = PathBuf> {
    let tagged =
        disk.named(CACHE_TAG).iter().filter_map(|tag| tag.parent()).filter(|folder| is_tagged_as_cache(folder));
    let built = disk.named(CARGO_BUILD).iter().filter_map(|file| file.parent());
    tagged.chain(built).map(Path::to_path_buf)
}

/// The names to look for before calling [`find_build_output`].
pub(crate) fn signs() -> Vec<&'static str> {
    LANGUAGES.iter().flat_map(|language| language.build_output).map(|output| output.sign).collect()
}

/// Every folder where a tool keeps what it downloads, without symbolic links in its path.
pub(crate) fn cache_folders(disk: &Disk) -> Vec<PathBuf> {
    let caches = LANGUAGES.iter().flat_map(|language| language.caches);
    caches.flat_map(|cache| cache.folders(disk.home())).filter_map(|folder| folder.canonicalize().ok()).collect()
}

/// Every folder on the disk that a language can recreate, in order, with the language's name. Some
/// are inside others. A repository is never one, whatever its folder is called, and what is inside a
/// package cache belongs to the cache.
pub(crate) fn find_build_output(disk: &Disk) -> Vec<(PathBuf, &'static str)> {
    let caches = cache_folders(disk);
    let mut found = Vec::new();
    for language in LANGUAGES {
        for output in language.build_output {
            let folders = disk.named(output.sign).iter().filter_map(|sign| (output.folder)(sign));
            let folders = folders.filter(|folder| !caches.iter().any(|cache| folder.starts_with(cache)));
            let folders = folders.filter(|folder| fs::symlink_metadata(folder.join(".git")).is_err());
            found.extend(folders.map(|folder| (folder.to_path_buf(), language.name)));
        }
    }
    found.sort_unstable();
    found
}
