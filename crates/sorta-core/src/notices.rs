//! Hearing from the system that something in a folder changed, instead of looking all the time.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use notify::event::{AccessKind, AccessMode, EventKind, ModifyKind};
use notify::{Config, Event, RecommendedWatcher, RecursiveMode, Watcher};

/// What happened in a folder since somebody last asked.
#[derive(Debug, Default)]
pub(crate) struct News {
    /// Something that is worth a look.
    pub any: bool,
    /// Anything at all, so the system does tell.
    pub heard: bool,
    /// Names that a file got by a rename, or that a program finished writing. Browsers download to
    /// another name first, so these files are most likely complete.
    pub whole: BTreeSet<String>,
    /// The system stopped telling.
    pub broken: bool,
}

pub(crate) struct Notices {
    news: Arc<Mutex<News>>,
    /// Listens until it is dropped.
    _watcher: RecommendedWatcher,
}

impl Notices {
    /// Listens to a folder, and wakes the calling thread when there is news. `None` if this folder
    /// has to be looked at instead.
    pub fn open(root: &Path, data_dir: &Path) -> Option<Self> {
        if cfg!(windows) && !on_same_drive(root, data_dir) {
            // Listening keeps the folder open, and then Windows wouldn't eject its drive.
            return None;
        }
        let news: Arc<Mutex<News>> = Arc::default();
        let (inbox, reader) = (news.clone(), std::thread::current());
        let hear = move |event: notify::Result<Event>| {
            let mut news = open(&inbox);
            let before = (news.any, news.whole.len());
            match event {
                Ok(event) => note(&mut news, &event),
                Err(_) => (news.any, news.broken) = (true, true),
            }
            if before != (news.any, news.whole.len()) {
                reader.unpark();
            }
        };
        let mut watcher = RecommendedWatcher::new(hear, Config::default()).ok()?;
        watcher.watch(root, RecursiveMode::NonRecursive).ok()?;
        Some(Notices { news, _watcher: watcher })
    }

    pub fn has_news(&self) -> bool {
        open(&self.news).any
    }

    /// Whether the system said anything since the last [`Notices::take`].
    pub fn heard(&self) -> bool {
        open(&self.news).heard
    }

    pub fn take(&self) -> News {
        std::mem::take(&mut *open(&self.news))
    }
}

fn open(news: &Mutex<News>) -> MutexGuard<'_, News> {
    news.lock().unwrap_or_else(PoisonError::into_inner)
}

fn on_same_drive(a: &Path, b: &Path) -> bool {
    let drive = |path: &Path| {
        let path = dunce::canonicalize(path).ok()?;
        Some(path.components().next()?.as_os_str().to_ascii_lowercase())
    };
    drive(a).is_some_and(|a| drive(b) == Some(a))
}

fn note(news: &mut News, event: &Event) {
    let written = event.kind == EventKind::Access(AccessKind::Close(AccessMode::Write));
    let whole = written || matches!(event.kind, EventKind::Modify(ModifyKind::Name(_)));
    if matches!(event.kind, EventKind::Access(_)) && !written {
        // Looking at the folder causes these.
        return;
    }
    news.heard = true;
    if event.need_rescan() || event.paths.is_empty() {
        news.any = true;
        return;
    }
    for path in &event.paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let writing = matches!(event.kind, EventKind::Modify(ModifyKind::Data(_) | ModifyKind::Any));
        // A long download would be news all the time.
        if name.starts_with('.') || writing && crate::watch::is_partial(&name) {
            continue;
        }
        news.any = true;
        if whole {
            news.whole.insert(name.into_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use notify::event::{CreateKind, DataChange, RenameMode};

    use super::*;

    #[test]
    fn only_what_matters_is_news() {
        let hear = |kind: EventKind, name: &str| {
            let mut news = News::default();
            note(&mut news, &Event::new(kind).add_path(Path::new("folder").join(name)));
            (news.any, news.whole.contains(name))
        };
        let data = EventKind::Modify(ModifyKind::Data(DataChange::Content));
        assert_eq!(hear(EventKind::Create(CreateKind::File), "a.pdf"), (true, false));
        assert_eq!(hear(data, "a.pdf"), (true, false));
        assert_eq!(hear(EventKind::Modify(ModifyKind::Name(RenameMode::Any)), "a.pdf"), (true, true));
        assert_eq!(hear(EventKind::Access(AccessKind::Close(AccessMode::Write)), "a.pdf"), (true, true));
        assert_eq!(hear(data, "a.pdf.crdownload"), (false, false), "it is still downloading");
        assert_eq!(hear(EventKind::Access(AccessKind::Open(AccessMode::Any)), "a.pdf"), (false, false));
        assert_eq!(hear(data, ".DS_Store"), (false, false));
    }
}
