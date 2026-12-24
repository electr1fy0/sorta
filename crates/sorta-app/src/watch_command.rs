//! `sorta watch` and `sorta unwatch`. The command starts the app, or a second copy of it, with one of these flags and
//! a folder, and then reads the settings to see that it happened.

use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use sorta_update::App as Installed;

use crate::state::App;

const WATCH: &str = "--watch";
const UNWATCH: &str = "--unwatch";

/// Does what these arguments ask for. Returns whether they asked for anything.
pub fn run(app: &mut App, args: &[OsString], cwd: Option<&Path>) -> bool {
    let Some(at) = args.iter().position(|arg| arg == WATCH || arg == UNWATCH) else { return false };
    let Some(folder) = args.get(at + 1) else { return true };
    let folder = cwd.map_or_else(|| folder.into(), |cwd| cwd.join(folder));
    let on = args[at] == WATCH;
    if on {
        app.remember_folder(&folder);
    }
    app.set_automatic(&folder, on);
    true
}

/// How often to look for folders that the command set up.
const LOOK: Duration = Duration::from_secs(2);

impl App {
    /// Puts the folders in the list that got rules from the command, now and whenever that happens.
    pub fn show_added(&mut self) {
        self.take_added();
        let (list, link) = (self.sorta.data_dir().join("added"), self.link.clone());
        // Without this thread they show up at the next start.
        rune::task::spawn("sorta-added", move || {
            loop {
                std::thread::sleep(LOOK);
                if list.exists() {
                    link.send(App::take_added);
                }
            }
        })
        .ok();
    }

    fn take_added(&mut self) {
        let list = self.sorta.data_dir().join("added");
        // Taken first, so that nothing the command adds meanwhile gets lost.
        let taken = list.with_extension("taken");
        if std::fs::rename(&list, &taken).is_err() {
            return;
        }
        let text = std::fs::read_to_string(&taken).unwrap_or_default();
        std::fs::remove_file(&taken).ok();
        let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
        for folder in text.lines().map(Path::new).filter(|folder| folder.is_dir()) {
            if !self.settings.folders.iter().any(|listed| real(&listed.path) == real(folder)) {
                self.remember_folder(folder);
            }
        }
    }

    /// Saves where this app is.
    pub fn note_program(&mut self) {
        let installed = Installed::running().map(|app| app.program());
        let program = installed.or_else(|| std::env::current_exe().ok());
        if program.is_some() && self.settings.program != program {
            self.settings.program = program;
            // Nothing to tell anyone about if it can't be saved.
            self.settings.save(self.sorta.data_dir()).ok();
        }
    }
}
