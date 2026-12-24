//! Keeps the app up to date. A new version is downloaded in the background, and takes over the next
//! time the app starts.

use std::sync::OnceLock;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use sorta_update::{Release, Step, Updater};

use crate::state::App;
use crate::tray::HANDLE;

/// Found when the app starts, because the app may be replaced while it runs.
static UPDATER: OnceLock<Option<Updater>> = OnceLock::new();

fn updater() -> Option<&'static Updater> {
    UPDATER.get_or_init(|| Updater::new(crate::sorta().data_dir())).as_ref()
}

/// Goes on as the new version if one is ready. Returns whether this process should end.
pub fn switch() -> bool {
    updater().is_some_and(|updater| updater.switch(std::env::args_os().skip(1).collect()))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Unknown,
    Checking,
    /// With how much of it is here, in percent, if that is known.
    Downloading(String, Option<u8>),
    /// Downloaded, and being unpacked and checked.
    Preparing(String),
    Latest,
    /// It is out, but this copy can't replace itself.
    Out(String),
    Ready(String),
    Failed(String),
}

#[derive(Default)]
pub struct Updates {
    pub status: Status,
    /// Someone asked from a menu, so the window at the menu bar icon says what came of it.
    pub asked: bool,
    /// Wakes the thread that looks for updates.
    ask: Option<Sender<()>>,
}

impl Updates {
    pub fn is_ready(&self) -> bool {
        matches!(self.status, Status::Ready(_))
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.status, Status::Checking | Status::Downloading(..) | Status::Preparing(_))
    }

    /// How far an update on its way is: `Some(None)` if there is one, but nobody knows how far.
    pub fn progress(&self) -> Option<Option<f32>> {
        match self.status {
            Status::Downloading(_, percent) => Some(percent.map(|percent| f32::from(percent) / 100.0)),
            Status::Preparing(_) => Some(None),
            _ => None,
        }
    }

    /// What there is room for at the bottom of the window at the menu bar icon. An update on its way is
    /// always worth a word, the rest only to someone who asked.
    pub fn in_brief(&self) -> Option<String> {
        Some(match &self.status {
            Status::Downloading(_, Some(percent)) => format!("Updating… {percent}%"),
            Status::Downloading(_, None) | Status::Preparing(_) => "Updating…".into(),
            Status::Checking if self.asked => "Checking…".into(),
            Status::Latest if self.asked => "Up to date".into(),
            Status::Out(version) if self.asked => format!("{version} is out"),
            Status::Failed(_) if self.asked => "Couldn't update".into(),
            // A button says that one is ready.
            _ => return None,
        })
    }

    pub fn describe(&self) -> String {
        match &self.status {
            Status::Unknown => "See if there is a new version.".into(),
            Status::Checking => "Checking…".into(),
            Status::Downloading(version, Some(percent)) => format!("Downloading Sorta {version}… {percent}%"),
            Status::Downloading(version, None) => format!("Downloading Sorta {version}…"),
            Status::Preparing(version) => format!("Getting Sorta {version} ready…"),
            Status::Latest => "This is the latest version.".into(),
            Status::Out(version) => {
                format!("Sorta {version} is out. This copy can't update itself, so update it the way you installed it.")
            }
            Status::Ready(version) => format!("Sorta {version} is ready."),
            Status::Failed(why) => why.clone(),
        }
    }
}

impl App {
    pub fn set_updates(&mut self, on: bool) {
        self.settings.no_updates = !on;
        self.save_settings();
        if on {
            self.check_for_updates();
        }
    }

    pub fn check_for_updates(&mut self) {
        if let Some(ask) = self.updates.ask.as_ref().filter(|_| !self.updates.is_busy() && !self.updates.is_ready()) {
            ask.send(()).ok();
            // Not what the last check said, until the other thread gets to it.
            self.updates.status = Status::Checking;
        }
    }

    /// Restarts into the new version, unless files are being moved.
    pub fn restart_to_update(&mut self) {
        let Some(handle) = HANDLE.get().filter(|_| self.updates.is_ready()) else { return };
        if self.is_applying() {
            self.notice = Some("Sorta is still moving files. Restart it when that is done.".into());
        } else if updater().is_some_and(Updater::restarts_after_exit) {
            handle.quit();
        } else {
            handle.relaunch();
        }
    }
}

/// Looks for a new version soon after the start and then a few times a day.
pub fn look_for_updates(app: &mut App) {
    const FIRST: Duration = Duration::from_secs(15);
    const OFFLINE: Duration = Duration::from_secs(30 * 60);
    const AGAIN: Duration = Duration::from_secs(6 * 60 * 60);
    let (ask, asked) = channel();
    app.updates.ask = Some(ask);
    let link = app.link.clone();
    let work = move || {
        let show = |status: Status| link.send(move |app| app.updates.status = status);
        let mut wait = FIRST;
        loop {
            let by_hand = match asked.recv_timeout(wait) {
                Ok(()) => true,
                Err(RecvTimeoutError::Timeout) => false,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if by_hand {
                show(Status::Checking);
                wait = if look(true, &show) { AGAIN } else { OFFLINE };
                continue;
            }
            wait = AGAIN;
            updater().inspect(|updater| updater.clean());
            // Only the window's thread knows the settings.
            let (answer, answered) = channel();
            link.send(move |app| {
                answer.send(!app.settings.no_updates).ok();
            });
            if answered.recv() == Ok(true) && updater().is_some() {
                wait = if look(false, &show) { AGAIN } else { OFFLINE };
            }
        }
    };
    std::thread::Builder::new().name("sorta-update".into()).spawn(work).ok();
}

/// Returns whether GitHub answered. If not, only someone who asked is told.
fn look(by_hand: bool, show: &impl Fn(Status)) -> bool {
    let Ok(release) = sorta_update::latest() else {
        if by_hand {
            show(Status::Failed("Couldn't reach GitHub. Try again later.".into()));
        }
        return false;
    };
    show(get(&release, by_hand, show));
    true
}

fn get(release: &Release, by_hand: bool, show: &impl Fn(Status)) -> Status {
    let version = release.version.to_string();
    if release.version <= sorta_update::current() {
        return Status::Latest;
    }
    let Some(updater) = updater() else { return Status::Out(version) };
    let failed = || {
        let how = sorta_update::INSTALL;
        Status::Failed(format!("Sorta {version} is out, but couldn't be installed. Install it from a terminal: {how}"))
    };
    if !by_hand && updater.has_failed(&release.version) {
        return failed();
    }
    show(Status::Downloading(version.clone(), None));
    let mut shown = Status::Unknown;
    let mut progress = |step| {
        let status = match step {
            Step::Downloading { done, total } => Status::Downloading(version.clone(), percent(done, total)),
            Step::Installing => Status::Preparing(version.clone()),
        };
        // The window only has to hear about it when what it says changes.
        if status != shown {
            shown = status.clone();
            show(status);
        }
    };
    let prepared = updater.prepare(release, &mut progress);
    if prepared.is_ok() { Status::Ready(version.clone()) } else { failed() }
}

fn percent(done: u64, total: Option<u64>) -> Option<u8> {
    total.filter(|total| *total > 0).map(|total| (done.saturating_mul(100) / total).min(100) as u8)
}
