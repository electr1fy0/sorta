//! **Sort with Sorta** in the right-click menu of folders: Finder, Explorer and the file managers of Linux.
//!
//! On a Mac it is a Service that `scripts/package.sh` puts into the app, so it comes and goes with it.
//! Elsewhere the app adds an entry that starts it with [`SORT`] and the folder.

use sorta_core::t;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::state::{App, Page};
use crate::tray;

/// Comes before the folder to open.
pub const SORT: &str = "--sort";
/// What the Service on a Mac is called, also in `scripts/package.sh`.
pub const SERVICE: &str = "sortFolder";

/// The folder that the app was started with. `cwd` is where that was.
pub fn wanted(args: &[OsString], cwd: Option<&Path>) -> Option<PathBuf> {
    let at = args.iter().position(|arg| arg == SORT)?;
    let folder = Path::new(args.get(at + 1)?);
    let folder = cwd.map_or_else(|| folder.to_path_buf(), |cwd| cwd.join(folder));
    // Explorer's entry adds a dot at the end, which goes here.
    Some(folder.components().collect())
}

/// Shows folders that were chosen elsewhere: the first one, with the others in the list.
pub fn open(app: &mut App, folders: &[PathBuf]) {
    app.sort_from_outside(folders);
    tray::show();
}

impl App {
    /// Opens the first of these folders with a fresh list of what would move. Nothing moves yet.
    pub fn sort_from_outside(&mut self, folders: &[PathBuf]) {
        let Some(first) = folders.first() else { return };
        self.end_lesson();
        if self.lesson.is_some() {
            return;
        }
        for folder in &folders[1..] {
            self.remember_folder(folder);
        }
        if self.is_applying() {
            // Files are on their way. It is the folder's turn when they have arrived.
            self.remember_folder(first);
            self.next_folder = Some(first.clone());
            self.page = Page::Folder;
            return;
        }
        self.look = None;
        self.folder.menu = None;
        // A rule that someone started stays, unless there is nothing in it yet.
        if self.is_building() {
            self.leave_rule();
        }
        // It may have been on screen for days.
        let was_open = self.folder.path == *first && self.folder.plan.is_some();
        self.open_folder(first.clone());
        if was_open {
            self.preview();
        }
    }

    pub fn set_sort_renamed(&mut self, on: bool) {
        self.settings.sort_renamed = on;
        self.watched.sort_renamed(on);
        self.save_settings();
    }

    pub fn set_right_click(&mut self, on: bool) {
        // The switch only moves if the menu did, so that the next start agrees with it.
        match if on { add() } else { remove() } {
            Ok(()) => {
                self.settings.no_right_click = !on;
                self.save_settings();
            }
            Err(e) => self.settings_note = Some(t!("Couldn't change the right-click menu: {error}", error = e)),
        }
    }
}

/// Whether the app adds the entry itself on this computer.
#[cfg(target_os = "macos")]
pub fn is_offered() -> bool {
    false
}

#[cfg(target_os = "macos")]
pub fn add() -> std::io::Result<()> {
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn remove() -> std::io::Result<()> {
    Ok(())
}

#[cfg(windows)]
pub use windows::{add, is_offered, remove};

#[cfg(windows)]
mod windows {
    use std::io::{Error, Result};
    use std::path::Path;

    use windows_registry::CURRENT_USER;

    use super::SORT;
    use crate::system::APP_ID;
    use sorta_core::t;

    /// A folder, and the empty space in an open one.
    const PLACES: [&str; 2] = [r"Software\Classes\Directory\shell", r"Software\Classes\Directory\Background\shell"];

    /// Only the setup program's copy, because uninstalling that takes the entry away again.
    fn installed() -> Option<std::path::PathBuf> {
        sorta_update::App::running().map(|app| app.program())
    }

    pub fn is_offered() -> bool {
        installed().is_some()
    }

    pub fn add() -> Result<()> {
        installed().map_or(Ok(()), |program| PLACES.iter().try_for_each(|place| add_to(place, &program)))
    }

    pub fn remove() -> Result<()> {
        PLACES.iter().try_for_each(|place| remove_from(place))
    }

    pub fn add_to(place: &str, program: &Path) -> Result<()> {
        let program = program.display();
        let entry = CURRENT_USER.create(format!(r"{place}\{APP_ID}")).map_err(Error::from)?;
        entry.set_string("", t!("Sort with Sorta")).map_err(Error::from)?;
        entry.set_string("Icon", format!("\"{program}\"")).map_err(Error::from)?;
        // Not for several folders at once, which would start one program for each.
        entry.set_string("MultiSelectModel", "Single").map_err(Error::from)?;
        let command = entry.create("command").map_err(Error::from)?;
        // Without the dot, the \ at the end of C:\ would make the quote after it part of the path.
        command.set_string("", format!(r#""{program}" {SORT} "%V\.""#)).map_err(Error::from)
    }

    pub fn remove_from(place: &str) -> Result<()> {
        let Ok(place) = CURRENT_USER.options().read().write().open(place) else { return Ok(()) };
        if place.open(APP_ID).is_err() {
            return Ok(());
        }
        place.remove_tree(APP_ID).map_err(Error::from)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_entry_comes_and_goes() {
            let place = format!(r"Software\Classes\SortaTest{}\shell", std::process::id());
            add_to(&place, Path::new(r"C:\Program Files\Sorta\sorta-app.exe")).unwrap();
            let command = CURRENT_USER.open(format!(r"{place}\{APP_ID}\command")).unwrap().get_string("").unwrap();
            assert_eq!(command, r#""C:\Program Files\Sorta\sorta-app.exe" --sort "%V\.""#);
            remove_from(&place).unwrap();
            assert!(CURRENT_USER.open(format!(r"{place}\{APP_ID}")).is_err());
            remove_from(&place).unwrap();
            CURRENT_USER.remove_tree(place.trim_end_matches(r"\shell")).unwrap();
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub use linux::{add, is_offered, remove};

#[cfg(not(any(windows, target_os = "macos")))]
mod linux {
    use std::io::{Error, ErrorKind, Result};
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    use super::SORT;
    use crate::system::APP_ID;
    use sorta_core::t;

    const NAME: &str = "Sort with Sorta";

    /// What the file managers that read a name from the file show.
    fn title() -> &'static str {
        t!("Sort with Sorta")
    }

    /// The file that adds the entry to one file manager.
    struct Entry {
        manager: &'static str,
        path: PathBuf,
        text: String,
    }

    /// The command to start the app with, unless this is a build that may be gone tomorrow.
    fn installed() -> Option<PathBuf> {
        let packaged = || std::env::current_exe().ok().filter(|program| program.starts_with("/usr"));
        sorta_update::App::running().map(|app| app.program()).or_else(packaged)
    }

    fn dir(variable: &str, usual: &str) -> Option<PathBuf> {
        let chosen = std::env::var_os(variable).map(PathBuf::from).filter(|dir| dir.is_absolute());
        chosen.or_else(|| Some(std::env::home_dir()?.join(usual)))
    }

    fn all(program: &str) -> Option<[Entry; 4]> {
        Some(entries(&dir("XDG_DATA_HOME", ".local/share")?, &dir("XDG_CONFIG_HOME", ".config")?, program))
    }

    fn entries(data: &Path, config: &Path, program: &str) -> [Entry; 4] {
        // GNOME and MATE only take scripts, which get the names of the selected files.
        let script = format!(
            "#!/bin/sh\n\
             # Added by Sorta, which has a switch for it in Settings.\n\
             if [ ! -x \"{program}\" ]; then exec rm -- \"$0\"; fi\n\
             # If nothing is selected, it is the folder on screen.\n\
             exec \"{program}\" {SORT} \"${{1:-$PWD}}\"\n"
        );
        let nemo = format!(
            "[Nemo Action]\n\
             Name={title}\n\
             Exec=\"{program}\" {SORT} %F\n\
             Icon-Name={APP_ID}\n\
             Selection=s\n\
             Extensions=dir;\n\
             Dependencies={program};\n",
            title = title()
        );
        let dolphin = format!(
            "[Desktop Entry]\n\
             Type=Service\n\
             MimeType=inode/directory;\n\
             Actions=sort;\n\
             X-KDE-Priority=TopLevel\n\
             X-KDE-Protocols=file\n\
             X-KDE-MaxNumberOfUrls=1\n\
             \n\
             [Desktop Action sort]\n\
             Name={title}\n\
             Icon={APP_ID}\n\
             Exec=\"{program}\" {SORT} %f\n",
            title = title()
        );
        [
            Entry { manager: "nautilus", path: data.join("nautilus/scripts").join(NAME), text: script.clone() },
            Entry { manager: "caja", path: config.join("caja/scripts").join(NAME), text: script },
            Entry { manager: "nemo", path: data.join(format!("nemo/actions/{APP_ID}.nemo_action")), text: nemo },
            Entry { manager: "dolphin", path: data.join(format!("kio/servicemenus/{APP_ID}.desktop")), text: dolphin },
        ]
    }

    fn has_program(name: &str) -> bool {
        std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(name).is_file()))
    }

    pub fn is_offered() -> bool {
        installed().is_some() && ["nautilus", "caja", "nemo", "dolphin"].into_iter().any(has_program)
    }

    pub fn add() -> Result<()> {
        let Some(program) = installed() else { return Ok(()) };
        // These mean something in the files below, each in another way.
        let odd = |c: char| c.is_control() || "\"'`$\\%;".contains(c);
        let Some(program) = program.to_str().filter(|program| !program.contains(odd)) else {
            return Err(Error::new(ErrorKind::InvalidInput, "Sorta is in a folder with an unusual name"));
        };
        let wanted = all(program).into_iter().flatten().filter(|entry| has_program(entry.manager));
        wanted.map(|entry| write(&entry)).fold(Ok(()), Result::and)
    }

    pub fn remove() -> Result<()> {
        all("").into_iter().flatten().map(|entry| delete(&entry.path)).fold(Ok(()), Result::and)
    }

    fn write(entry: &Entry) -> Result<()> {
        if std::fs::read_to_string(&entry.path).is_ok_and(|text| text == entry.text) {
            return Ok(());
        }
        std::fs::create_dir_all(entry.path.parent().unwrap_or(&entry.path))?;
        std::fs::write(&entry.path, &entry.text)?;
        // Scripts need this to run, and Dolphin to trust the file.
        std::fs::set_permissions(&entry.path, PermissionsExt::from_mode(0o755))
    }

    fn delete(path: &Path) -> Result<()> {
        std::fs::remove_file(path).or_else(|e| if e.kind() == ErrorKind::NotFound { Ok(()) } else { Err(e) })
    }

    #[cfg(test)]
    mod tests {
        use std::process::Command;

        use super::*;

        #[test]
        fn the_script_passes_the_folder_on_and_goes_with_the_app() {
            let dir = tempfile::tempdir().unwrap();
            let program = dir.path().join("sorta app");
            let said = dir.path().join("said");
            std::fs::write(&program, format!("#!/bin/sh\nprintf '%s|' \"$@\" >'{}'\n", said.display())).unwrap();
            std::fs::set_permissions(&program, PermissionsExt::from_mode(0o755)).unwrap();
            let [script, ..] = entries(dir.path(), dir.path(), program.to_str().unwrap());
            write(&script).unwrap();
            let run = |args: &[&str]| {
                assert!(Command::new(&script.path).args(args).current_dir(dir.path()).status().unwrap().success());
                std::fs::read_to_string(&said).unwrap()
            };
            assert_eq!(run(&["My $HOME \"files\""]), "--sort|My $HOME \"files\"|");
            assert_eq!(run(&[]), format!("--sort|{}|", dir.path().canonicalize().unwrap().display()));
            std::fs::remove_file(&program).unwrap();
            run(&[]);
            assert!(!script.path.exists());
        }

        #[test]
        fn entries_can_be_removed_twice() {
            let dir = tempfile::tempdir().unwrap();
            for entry in entries(dir.path(), dir.path(), "/usr/bin/sorta-app") {
                write(&entry).unwrap();
                assert!(entry.path.is_file());
                delete(&entry.path).unwrap();
                delete(&entry.path).unwrap();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_comes_after_the_flag() {
        let wanted = |args: &[&str], cwd: Option<&str>| {
            let args: Vec<OsString> = args.iter().map(Into::into).collect();
            super::wanted(&args, cwd.map(Path::new))
        };
        assert_eq!(wanted(&["--sort", "/a/My files/."], Some("/b")), Some("/a/My files".into()));
        assert_eq!(wanted(&["--sort", "My files"], Some("/b")), Some("/b/My files".into()));
        assert_eq!(wanted(&["--sort"], None), None);
        assert_eq!(wanted(&["--background"], Some("/b")), None);
    }
}
