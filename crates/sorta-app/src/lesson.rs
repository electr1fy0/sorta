//! Trying Sorta on made-up files: sort them, take it back and make one rule. It has a Sorta of its own, with its
//! own folder, rules and history, so that nothing of the user's is read or changed.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use sorta_core::{Mode, Record, Sorta};

use crate::settings::{SavedFolder, Settings};
use crate::state::{App, Folder, Page, Step};
use crate::templates::Templates;

/// What there is to do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    Pick,
    Move,
    Undo,
    Rule,
    Done,
}

pub struct Lesson {
    pub task: Task,
    /// The move that there is to take back.
    pub moved: Option<String>,
    /// The user's own, which wait here.
    sorta: Sorta,
    settings: Settings,
}

/// The made-up files, and how many days old each one is, so that they fall into a few months.
const FILES: [(&str, u64); 11] = [
    ("Invoice March.pdf", 70),
    ("Invoice April.pdf", 40),
    ("Reading list.md", 3),
    ("IMG_2041.jpg", 65),
    ("Screenshot 2026-12-02.png", 20),
    ("beach.jpg", 100),
    ("Demo day.mov", 35),
    ("Rain sounds.mp3", 68),
    ("holiday-photos.zip", 5),
    ("poster-draft.psd", 2),
    ("logo.sketch", 45),
];

fn write_files(folder: &Path) -> std::io::Result<()> {
    fs::create_dir_all(folder)?;
    let now = SystemTime::now();
    for (name, days) in FILES {
        // What a file holds counts for its picture, not its ending.
        let content: &[u8] = match name {
            "IMG_2041.jpg" => include_bytes!("scene-photo.jpg"),
            "beach.jpg" => include_bytes!("scene-beach.jpg"),
            _ if name.ends_with(".png") => include_bytes!("scene-window.jpg"),
            _ => name.as_bytes(),
        };
        let path = folder.join(name);
        fs::write(&path, content)?;
        let then = now - Duration::from_secs(days * 24 * 60 * 60);
        fs::File::options().write(true).open(&path)?.set_modified(then)?;
    }
    Ok(())
}

impl App {
    /// Starts over with new made-up files.
    pub fn start_lesson(&mut self) {
        if self.lesson.is_some() || self.is_applying() || self.drops.work.is_some() {
            return;
        }
        let place = self.sorta.data_dir().join("practice");
        let (folder, data) = (place.join("Practice"), place.join("data"));
        // Only what an earlier try left there.
        for old in [&folder, &data] {
            fs::remove_dir_all(old).ok();
        }
        if let Err(e) = write_files(&folder) {
            self.notice = Some(format!("Couldn't make the files to practice on: {e}"));
            return;
        }
        let folder = dunce::canonicalize(&folder).unwrap_or(folder);
        // How the app looks stays as it is.
        let settings = Settings {
            folders: vec![SavedFolder { path: folder.clone(), ..Default::default() }],
            paused: false,
            inbox: None,
            setup_due: false,
            wait: 0,
            ..self.settings.clone()
        };
        self.lesson = Some(Lesson {
            task: Task::Pick,
            moved: None,
            sorta: std::mem::replace(&mut self.sorta, Sorta::new(data)),
            settings: std::mem::replace(&mut self.settings, settings),
        });
        self.clear_pages();
        self.page = Page::Folder;
        self.open_folder(folder);
    }

    /// Goes back to the user's own, and on with the setup.
    pub fn end_lesson(&mut self) {
        if self.is_applying() {
            return;
        }
        let Some(lesson) = self.lesson.take() else { return };
        self.sorta = lesson.sorta;
        self.settings = lesson.settings;
        self.clear_pages();
        self.set_step(Step::Agents);
        self.load_history();
        self.sort_dropped();
    }

    /// Forgets what was read for the pages, because it is about to come from somewhere else.
    fn clear_pages(&mut self) {
        if let Some(work) = self.folder.work.take() {
            work.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.folder = Folder::default();
        self.close_rule();
        self.rules.root = None;
        self.rules.document = None;
        self.templates = Templates::default();
        self.history = None;
        self.entries.clear();
        self.opened.clear();
        self.history_lines.clear();
        self.history_version += 1;
        self.history_note = None;
        self.interrupted.clear();
        self.notice = None;
        self.look = None;
    }

    /// Whether a folder is the one with the made-up files.
    pub fn is_practice(&self, folder: &Path) -> bool {
        self.lesson.is_some() && self.settings.folder(folder).is_some()
    }

    /// Goes on to the next task if this was the one.
    pub fn did(&mut self, task: Task) {
        let Some(lesson) = self.lesson.as_mut().filter(|lesson| lesson.task == task) else { return };
        lesson.task = match task {
            Task::Pick => Task::Move,
            Task::Move => Task::Undo,
            Task::Undo => Task::Rule,
            Task::Rule | Task::Done => Task::Done,
        };
    }

    /// A change of files went well.
    pub fn lesson_saw(&mut self, record: &Record) {
        if record.mode == Mode::Undo {
            return self.did(Task::Undo);
        }
        if let Some(lesson) = self.lesson.as_mut().filter(|lesson| lesson.task == Task::Move) {
            lesson.moved = Some(record.id.clone());
            self.did(Task::Move);
        }
    }
}
