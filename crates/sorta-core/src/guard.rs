//! Folders whose files belong together, such as a code project. Taking a file out would break them, so
//! Sorta treats each one as a single thing.

use crate::t;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use crate::ignore::UNFINISHED;
use crate::platform::{stat, usual_spelling};
use crate::{Error, Result};

/// Only a project has these. Someone who made one of these folders in Documents has a project there.
const PROJECT: [&str; 6] = [".git", ".hg", ".svn", ".jj", ".bzr", ".obsidian"];

/// Files that describe a project. A single one can also end up in a folder by accident.
const MANIFESTS: [&str; 28] = [
    "package.json",
    "tsconfig.json",
    "deno.json",
    "cargo.toml",
    "go.mod",
    "go.work",
    "pyproject.toml",
    "setup.py",
    "pipfile",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
    "build.sbt",
    "cmakelists.txt",
    "meson.build",
    "build.zig",
    "composer.json",
    "gemfile",
    "mix.exs",
    "pubspec.yaml",
    "package.swift",
    "dune-project",
    "stack.yaml",
    "flake.nix",
    "platformio.ini",
    "project.godot",
];

/// The same, by ending. Nobody downloads one of these alone.
const PROJECT_ENDINGS: [&str; 8] =
    [".xcodeproj", ".xcworkspace", ".sln", ".uproject", ".csproj", ".fsproj", ".vcxproj", ".cabal"];

/// What else is in a project. It says little by itself.
const SIGNS: [&str; 29] = [
    ".gitignore",
    ".editorconfig",
    ".vscode",
    ".idea",
    "makefile",
    "dockerfile",
    "docker-compose.yml",
    "requirements.txt",
    "environment.yml",
    "package-lock.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "bun.lock",
    "cargo.lock",
    "go.sum",
    "poetry.lock",
    "uv.lock",
    "gemfile.lock",
    "composer.lock",
    "node_modules",
    "target",
    "src",
    "lib",
    "app",
    "cmd",
    "crates",
    "packages",
    "test",
    "tests",
];

const CODE: [&str; 25] = [
    ".js", ".jsx", ".mjs", ".ts", ".tsx", ".vue", ".svelte", ".py", ".go", ".rs", ".c", ".cc", ".cpp", ".h", ".java",
    ".kt", ".swift", ".m", ".rb", ".php", ".cs", ".ex", ".dart", ".zig", ".lua",
];

/// Files of one kind of work that needs the files around it, by ending: music, video, 3D, design, maps and
/// research. In the folder that someone opened, one only counts with a folder next to it, as one can be downloaded.
const WORK_ENDINGS: [&str; 18] = [
    ".ipynb",
    ".als",
    ".rpp",
    ".flp",
    ".ptx",
    ".prproj",
    ".aep",
    ".drp",
    ".blend",
    ".yyp",
    ".rproj",
    ".nimble",
    ".ino",
    ".kicad_pro",
    ".sldasm",
    ".qgz",
    ".lrcat",
    ".cosessiondb",
];

/// The same, by name.
const WORK_FILES: [&str; 17] = [
    "project.clj",
    "deps.edn",
    "rebar.config",
    "shard.yml",
    "dub.json",
    "dub.sdl",
    "makefile.pl",
    "cpanfile",
    "package.yaml",
    "chart.yaml",
    "hugo.toml",
    "foundry.toml",
    "zotero.sqlite",
    "metadata.db",
    "main.tf",
    "main.tex",
    "ableton project info",
];

/// What makes a folder one thing only all together, whatever it is called: a Unity game, a git repository without a
/// working copy, a backup by restic or of a phone, a Minecraft world.
const LAYOUTS: [&[&str]; 7] = [
    // Pictures and what was marked on them, to train on.
    &["images", "labels", "data.yaml"],
    // Hyper-V.
    &["virtual machines", "virtual hard disks"],
    &["assets", "projectsettings"],
    &["head", "objects", "refs"],
    &["config", "data", "index", "keys", "snapshots"],
    &["manifest.db", "info.plist", "status.plist"],
    &["level.dat", "region"],
];

/// Folders for everything. A package.json in Downloads doesn't make Downloads a project.
const PERSONAL: [&str; 19] = [
    "downloads",
    "desktop",
    "documents",
    "pictures",
    "music",
    "movies",
    "videos",
    "public",
    "onedrive",
    "dropbox",
    // What Linux calls the first two in other languages.
    "téléchargements",
    "descargas",
    "transferências",
    "डाउनलोड",
    "ダウンロード",
    "下载",
    "bureau",
    "escritorio",
    "schreibtisch",
];

/// Folders people keep their projects in. A project there can be called `music`.
const CODE_HOMES: [&str; 7] = ["code", "dev", "projects", "repos", "src", "workspace", "developer"];

/// Folders that a Mac shows as a single file, by ending.
const PACKAGES: [&str; 44] = [
    ".app",
    ".appex",
    ".aplibrary",
    ".backupbundle",
    ".band",
    ".bundle",
    ".component",
    ".download",
    ".dsym",
    ".fcpbundle",
    ".framework",
    ".imovielibrary",
    ".kext",
    ".key",
    ".logicx",
    ".lrdata",
    ".lrlibrary",
    ".mpkg",
    ".musiclibrary",
    ".numbers",
    ".pages",
    ".photoboothlibrary",
    ".photolibrary",
    ".photoslibrary",
    ".pkg",
    ".playground",
    ".plugin",
    ".prefpane",
    ".pvm",
    ".rtfd",
    ".saver",
    ".scptd",
    ".sparsebundle",
    ".swiftpm",
    ".theater",
    ".tvlibrary",
    ".utm",
    ".vmwarevm",
    ".vst",
    ".vst3",
    ".workflow",
    ".xcarchive",
    ".xcassets",
    ".xcresult",
];

/// What the system and other programs keep in people's folders. A disk from another system shows these.
const HOUSEKEEPING: [&str; 19] = [
    "$recycle.bin",
    "recycler",
    "system volume information",
    "found.000",
    "lost+found",
    "backups.backupdb",
    "#recycle",
    "#snapshot",
    "@recycle",
    "@recently-snapshot",
    "pagefile.sys",
    "hiberfil.sys",
    "swapfile.sys",
    "dumpstack.log",
    "@eadir",
    "desktop.ini",
    "thumbs.db",
    "ehthumbs.db",
    "icon\r",
];

/// Whether this is never anyone's own file. Names with `~$` say who has an Office document open.
pub(crate) fn is_housekeeping(name: &str) -> bool {
    name.starts_with("~$") || HOUSEKEEPING.contains(&name.to_lowercase().as_str())
}

/// Whether a folder with this name is one thing, such as an app.
pub(crate) fn is_package(name: &str) -> bool {
    let name = name.to_lowercase();
    PACKAGES.iter().chain(&PROJECT_ENDINGS).any(|end| name.ends_with(end))
}

/// The names in a folder, in lower case.
#[derive(Default)]
pub(crate) struct Names(HashSet<String>);

impl Names {
    pub fn add(&mut self, name: &str) {
        self.0.insert(name.to_lowercase());
    }

    fn read(folder: &Path) -> Self {
        let mut names = Names::default();
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            names.add(&entry.file_name().to_string_lossy());
        }
        names
    }

    fn any(&self, wanted: &[&str]) -> bool {
        wanted.iter().any(|name| self.0.contains(*name))
    }

    fn all(&self, wanted: &[&str]) -> bool {
        wanted.iter().all(|name| self.0.contains(*name))
    }

    fn count(&self, endings: &[&str]) -> usize {
        self.0.iter().filter(|name| endings.iter().any(|end| name.len() > end.len() && name.ends_with(end))).count()
    }

    /// Whether a download app keeps a file next to this one that says it isn't complete.
    pub fn unfinished(&self, name: &str) -> bool {
        let mut beside = name.to_lowercase();
        let length = beside.len();
        UNFINISHED.iter().any(|end| {
            beside.truncate(length);
            beside.push_str(end);
            self.0.contains(&beside)
        })
    }

    /// Whether a browser saved a folder with this web page.
    pub fn folder_of(&self, page: &str) -> bool {
        let page = page.to_lowercase();
        let stem = [".html", ".htm", ".xhtml"].iter().find_map(|end| page.strip_suffix(end));
        stem.is_some_and(|stem| ["_files", ".files"].iter().any(|end| self.0.contains(&format!("{stem}{end}"))))
    }

    /// The web page that a browser saved these pictures and styles for.
    pub fn page_of(&self, folder: &str) -> Option<String> {
        let folder = folder.to_lowercase();
        let page = folder.strip_suffix("_files").or_else(|| folder.strip_suffix(".files"))?;
        [".html", ".htm", ".xhtml"].iter().map(|end| format!("{page}{end}")).find(|name| self.0.contains(name))
    }
}

/// Why the files in a folder have to stay together, if they do.
///
/// In a subfolder a hint is enough, because leaving it alone does no harm. The folder that someone opened
/// has to be `certain`.
pub(crate) fn whole(path: &Path, names: &Names, certain: bool) -> Option<&'static str> {
    if names.any(&PROJECT) {
        return Some(t!("a project"));
    }
    let name = path.file_name().map(|name| name.to_string_lossy().to_lowercase()).unwrap_or_default();
    if LAYOUTS.iter().any(|layout| names.all(layout)) {
        return Some(t!("a project"));
    }
    if PERSONAL.contains(&name.as_str()) {
        // A project can be called `music` too. One in the home folder is the folder that the name says.
        // The home folder can be behind a link, and `path` has the links followed.
        let home = std::env::home_dir().map(|home| dunce::canonicalize(&home).unwrap_or(home));
        let inside_home = home.is_some_and(|home| path.parent() == Some(home.as_path()));
        let under = path.parent().and_then(Path::file_name).map(|name| name.to_string_lossy().to_lowercase());
        let among_code = under.is_some_and(|under| CODE_HOMES.contains(&under.as_str()));
        let project = !inside_home && names.any(&MANIFESTS) && (among_code || names.any(&["src"]));
        return project.then_some(t!("a project"));
    }
    let manifests = MANIFESTS.iter().filter(|name| names.0.contains(**name)).count();
    let confirmed = names.any(&SIGNS) || names.count(&CODE) > 0;
    let project = manifests > 1
        || manifests == 1 && (confirmed || !certain)
        || names.count(&PROJECT_ENDINGS) > 0
        || names.any(&["requirements.txt", "makefile", ".gitignore"]) && names.count(&CODE) > 0
        || is_work(path, names, certain);
    if project {
        return Some(t!("a project"));
    }
    // A disk image can be downloaded by itself.
    if names.count(&[".vmx", ".vbox", ".vmcx"]) > 0 || !certain && names.count(&[".qcow2"]) > 0 {
        return Some(t!("a virtual machine"));
    }
    let program = names.any(&["pyvenv.cfg", "conda-meta", "steamapps", "steam_appid.txt", "cachedir.tag"])
        || names.count(&[".exe"]) > 0 && names.count(&[".dll"]) >= if certain { 3 } else { 1 }
        // A program that runs from its folder, without being installed.
        || names.count(&[".exe"]) > 0
            && ["data", "resources", "plugins", "locales"].iter().filter(|name| names.0.contains(**name)).count()
                >= if certain { 2 } else { 1 }
        || names.any(&["contents"]) && path.join("Contents").join("Info.plist").exists();
    program.then_some(t!("a program's own folder"))
}

/// Whether this looks like someone's work in a program that finds its files by where they are.
fn is_work(path: &Path, names: &Names, certain: bool) -> bool {
    let site = names.any(&["index.html"]) && names.any(&["css", "js", "style.css", "styles.css", "script.js"]);
    let paper = names.count(&[".tex"]) > 0 && names.count(&[".bib"]) > 0;
    let pairs = [["project.toml", "manifest.toml"], ["description", "namespace"]];
    // A MATLAB script and its data, a Java library and what describes it, notes and what is attached to them.
    let matlab = names.count(&[".m"]) > 0 && names.count(&[".mat"]) > 0;
    let library = names.count(&[".jar"]) > 0 && names.count(&[".pom"]) > 0;
    let notes = names.count(&[".md"]) >= if certain { 3 } else { 1 }
        && names.any(&["attachments", "_attachments", "_resources"]);
    if site || paper || pairs.iter().any(|pair| names.all(pair)) {
        return true;
    }
    // Installers don't lie among someone's work. Where they do, it is a pile of downloads.
    if certain && names.count(&[".dmg", ".exe", ".msi", ".pkg", ".deb", ".rpm", ".appimage"]) > 0 {
        return false;
    }
    if matlab || library || notes {
        return true;
    }
    let has_folder = || {
        let mut entries = std::fs::read_dir(path).into_iter().flatten().flatten();
        entries.any(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
    };
    (names.any(&WORK_FILES) || names.count(&WORK_ENDINGS) > 0) && (!certain || has_folder())
}

/// Fails for a folder that nobody means to tidy, or that needs a deliberate yes.
pub(crate) fn check(root: &Path) -> Result<()> {
    let home = std::env::home_dir().and_then(|home| dunce::canonicalize(home).ok());
    check_from(root, home.as_deref())
}

fn check_from(root: &Path, home: Option<&Path>) -> Result<()> {
    if is_system(root, home) || root.parent().is_none() && cfg!(unix) {
        return Err(Error::new(
            "system_folder",
            t!("this folder belongs to the system, so Sorta never moves its files"),
        ));
    }
    if crate::places::is_trusted(root) {
        let folder = crate::shown(&root.to_string_lossy());
        return Err(Error::new("system_folder", crate::places::reason(&folder)));
    }
    // Every program keeps its settings in these, so taking files out breaks them.
    let settings = [".config", "appdata", "appdata/roaming", "appdata/local", "appdata/locallow"];
    let inside = home.and_then(|home| root.strip_prefix(home).ok()).map(|rest| rest.to_string_lossy().to_lowercase());
    if inside.is_some_and(|inside| settings.contains(&inside.replace('\\', "/").as_str())) {
        return Err(Error::new(
            "system_folder",
            t!("this folder belongs to the system, so Sorta never moves its files"),
        ));
    }
    // A home folder can have its settings in git, and that doesn't make everything in it a project.
    for folder in root.ancestors().take_while(|folder| Some(*folder) != home && folder.parent().is_some()) {
        let name = folder.file_name().map(|name| name.to_string_lossy()).unwrap_or_default();
        let kind = if is_package(&name) { Some(t!("an app or a library")) } else { None };
        if let Some(kind) = kind.or_else(|| whole(folder, &Names::read(folder), true)) {
            let message = if folder == root {
                t!("“{name}” is {kind}. Moving files out of it could break it", name = name, kind = kind)
            } else {
                t!(
                    "“{name}” holds this folder and is {kind}. Moving files out of it could break it",
                    name = name,
                    kind = kind
                )
            };
            return Err(Error::new("protected_folder", message).recovery("anyway"));
        }
    }
    Ok(())
}

/// Whether the system or its programs keep their files here.
pub(crate) fn is_system(path: &Path, home: Option<&Path>) -> bool {
    let path = &usual_spelling(path);
    if let Some(inside) = home.and_then(|home| path.strip_prefix(home).ok()) {
        return is_library(inside);
    }
    let system: Vec<PathBuf> = if cfg!(windows) {
        let names = ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData"];
        names.iter().filter_map(std::env::var_os).map(PathBuf::from).filter(|path| path.is_absolute()).collect()
    } else if cfg!(target_os = "macos") {
        ["/System", "/Library", "/usr", "/bin", "/sbin", "/dev", "/private/etc", "/private/var/db"]
            .map(PathBuf::from)
            .into()
    } else {
        let folders = [
            "/usr",
            "/bin",
            "/sbin",
            "/lib",
            "/lib64",
            "/etc",
            "/boot",
            "/dev",
            "/proc",
            "/sys",
            "/snap",
            "/nix",
            "/var/log",
            "/var/lib",
            "/var/cache",
            "/var/spool",
        ];
        folders.map(PathBuf::from).into()
    };
    system.iter().any(|folder| starts_with(path, folder))
}

/// Where a Mac's apps keep their files. Cloud disks are in there too, and the files that chat apps got.
fn is_library(inside_home: &Path) -> bool {
    const OPEN: [&str; 4] = ["Mobile Documents", "CloudStorage", "Containers", "Group Containers"];
    let mut parts = inside_home.components().map(|part| part.as_os_str().to_string_lossy());
    cfg!(target_os = "macos")
        && parts.next().is_some_and(|part| part == "Library")
        && parts.next().is_none_or(|part| !OPEN.contains(&part.as_ref()))
}

/// Windows ignores case.
fn starts_with(path: &Path, folder: &Path) -> bool {
    let same = |a: Component, b: Component| {
        a == b
            || cfg!(windows) && a.as_os_str().to_string_lossy().eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
    };
    let mut parts = path.components();
    folder.components().all(|wanted| parts.next().is_some_and(|part| same(part, wanted)))
}

/// Why a folder inside `root` or one above it has to stay as it is.
pub(crate) fn closed_above<'a>(root: &Path, rel: &'a str, certain: bool) -> Option<(&'a str, &'static str)> {
    crate::paths::ancestors(rel).find_map(|folder| {
        let path = crate::paths::on_disk(root, folder);
        let is_dir = stat(&path).is_ok_and(|stat| stat.is_dir());
        let package = is_package(crate::paths::name(folder)).then_some(t!("an app or a library"));
        let kind = is_dir.then(|| package.or_else(|| whole(&path, &Names::read(&path), certain)))??;
        Some((folder, kind))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(folder: &str, names: &[&str], certain: bool) -> Option<&'static str> {
        let mut found = Names::default();
        names.iter().for_each(|name| found.add(name));
        whole(&Path::new("/x").join(folder), &found, certain)
    }

    #[test]
    fn projects_are_recognised() {
        for names in [
            &[".git", "README.md"][..],
            &["package.json", "src"],
            &["Cargo.toml", "Cargo.lock"],
            &["go.mod", "main.go"],
            &["requirements.txt", "app.py"],
            &["Notes.md", ".obsidian"],
            &["Game.xcodeproj", "Game"],
            &["Makefile", "main.c"],
        ] {
            assert_eq!(kind("thing", names, true), Some("a project"), "{names:?}");
        }
        assert_eq!(kind("thing", &["package.json"], false), Some("a project"));
        assert_eq!(kind("thing", &["app.exe", "a.dll"], false), Some("a program's own folder"));
        assert_eq!(kind("thing", &["Windows.vmx", "disk.vmdk"], true), Some("a virtual machine"));
    }

    #[test]
    fn a_stray_file_is_not_a_project() {
        for names in [
            &["package.json", "cv.pdf"][..],
            &["script.py", "cv.pdf"],
            &["requirements.txt", "cv.pdf"],
            &["setup.exe", "a.dll"],
            &["src", "lib"],
        ] {
            assert_eq!(kind("thing", names, true), None, "{names:?}");
        }
        let npm_by_accident = ["package.json", "package-lock.json", "node_modules", "script.js", "cv.pdf"];
        assert_eq!(kind("Downloads", &npm_by_accident, true), None);
        assert_eq!(kind("Downloads", &npm_by_accident, false), None);
        assert_eq!(kind("Documents", &[".git"], true), Some("a project"));
    }

    #[test]
    fn settings_in_git_do_not_make_a_home_folder_a_project() {
        let temp = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(temp.path()).unwrap();
        for folder in [".git", "Downloads", "site/.git", "site/docs", "Photos.photoslibrary/originals"] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
        }
        let check = |rel: &str| check_from(&home.join(rel), Some(&home)).map_err(|e| (e.code, e.message));
        assert!(check("").is_ok() && check("Downloads").is_ok());
        let (code, message) = check("site").unwrap_err();
        assert_eq!(code, "protected_folder");
        assert!(message.starts_with("“site” is a project."), "{message}");
        assert!(check("site/docs").unwrap_err().1.starts_with("“site” holds this folder and is a project."));
        assert!(check("Photos.photoslibrary/originals").is_err());
    }

    #[test]
    fn more_work_is_recognized() {
        let whole_of = |files: &[&str]| {
            let mut names = Names::default();
            files.iter().for_each(|file| names.add(file));
            whole(Path::new("/x/thing"), &names, false).is_some()
        };
        for files in [
            &["analysis.ipynb", "data.csv"][..],
            &["fit.m", "points.mat"],
            &["images", "labels", "data.yaml"],
            &["Virtual Machines", "Virtual Hard Disks"],
            &["disk.qcow2"],
            &["tool.exe", "resources"],
            &["a-1.0.jar", "a-1.0.pom"],
            &["trip.md", "attachments"],
        ] {
            assert!(whole_of(files), "{files:?}");
        }
        assert!(!whole_of(&["setup.exe", "photo.jpg", "notes.md"]));
        assert!(!whole_of(&["images", "labels", "a.pdf"]));
        let mut pile = Names::default();
        ["app.dmg", "model.blend", "nb.ipynb", "old stuff"].iter().for_each(|name| pile.add(name));
        assert!(whole(Path::new("/x/stuff"), &pile, true).is_none());
        let mut names = Names::default();
        names.add("Cargo.toml");
        assert!(whole(Path::new("/x/code/music"), &names, true).is_some());
        assert!(whole(Path::new("/x/stuff/music"), &names, true).is_none());
    }

    #[test]
    fn folders_of_settings_cannot_be_sorted() {
        let temp = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(temp.path()).unwrap();
        for dir in [".ssh", ".config", "AppData/Roaming", "AppData/Local/Temp/pictures"] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
        }
        for dir in [".config", "AppData/Roaming"] {
            let error = check_from(&home.join(dir), Some(&home)).unwrap_err();
            assert_eq!(error.code, "system_folder", "{dir}");
        }
        assert!(check_from(&home.join("AppData/Local/Temp/pictures"), Some(&home)).is_ok());
    }

    #[test]
    fn system_folders_are_left_alone() {
        let home = std::env::home_dir().unwrap();
        #[cfg(windows)]
        let (system, open) = (["c:\\windows\\System32", "C:\\Program Files\\App"], "D:\\Files");
        #[cfg(target_os = "macos")]
        let (system, open) = (["/Library/Fonts", "/System/Library"], "/Volumes/Disk");
        #[cfg(all(unix, not(target_os = "macos")))]
        let (system, open) = (["/etc", "/usr/share"], "/media/me/Disk");
        for path in system {
            assert!(is_system(Path::new(path), Some(&home)), "{path}");
        }
        assert!(!is_system(Path::new(open), Some(&home)) && !is_system(&home.join("Downloads"), Some(&home)));
        #[cfg(target_os = "macos")]
        {
            for path in ["/System/Volumes/Data/private/etc", "/System/Volumes/Data/Library/Fonts", "/private/var/db"] {
                assert!(is_system(Path::new(path), Some(&home)), "{path}");
            }
            let below = Path::new("/System/Volumes/Data").join(home.strip_prefix("/").unwrap());
            assert!(is_system(&below.join("Library/Preferences"), Some(&home)));
            assert!(!is_system(&below.join("Downloads"), Some(&home)));
            assert!(crate::places::is_trusted(&below.join(".ssh")));
        }
        assert_eq!(is_system(&home.join("Library/Preferences"), Some(&home)), cfg!(target_os = "macos"));
        assert!(!is_system(&home.join("Library/CloudStorage/Dropbox"), Some(&home)));
    }

    #[test]
    fn saved_pages_know_their_folder() {
        let mut names = Names::default();
        names.add("My Trip.html");
        assert_eq!(names.page_of("My Trip_files").as_deref(), Some("my trip.html"));
        assert_eq!(names.page_of("Other_files"), None);
    }

    #[test]
    fn other_work_that_needs_its_files_stays_together() {
        let dir = tempfile::tempdir().unwrap();
        let make = |folder: &str, entries: &[&str]| {
            let path = dir.path().join(folder);
            for entry in entries {
                let at = path.join(entry.trim_end_matches('/'));
                std::fs::create_dir_all(if entry.ends_with('/') { &at } else { at.parent().unwrap() }).unwrap();
                if !entry.ends_with('/') {
                    std::fs::write(at, "x").unwrap();
                }
            }
            (path.clone(), Names::read(&path))
        };
        let is_whole = |folder: &str, entries: &[&str], certain| {
            let (path, names) = make(folder, entries);
            whole(&path, &names, certain).is_some()
        };
        for (folder, entries) in [
            ("game", &["Assets/", "ProjectSettings/"][..]),
            ("proj.git", &["HEAD", "objects/", "refs/"]),
            ("song", &["song.als", "Samples/"]),
            ("film", &["edit.prproj", "footage/"]),
            ("thesis", &["main.tex", "figures/"]),
            ("paper", &["a.tex", "refs.bib"]),
            ("site", &["index.html", "css/"]),
            ("jl", &["Project.toml", "Manifest.toml"]),
            ("music", &["package.json", "src/"]),
        ] {
            assert!(is_whole(folder, entries, true), "{folder}");
        }
        // One file that could have been downloaded is only a hint, so only a folder further in stays for it.
        assert!(!is_whole("inbox", &["model.blend", "notes.pdf"], true));
        assert!(is_whole("scene", &["model.blend"], false));
        assert!(!is_whole("Downloads", &["package.json", "model.blend", "a/"], true));
    }
}
