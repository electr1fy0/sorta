//! What the app remembers between launches.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sorta_core::i18n::Lang;
use sorta_core::{Error, Result, write_atomic};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub folders: Vec<SavedFolder>,
    /// Watching is switched off for every folder, without forgetting which ones were watched.
    pub paused: bool,
    /// Where the `sorta` command was installed from this app, and which version.
    pub command: Option<InstalledCommand>,
    /// The app that ran last, so that `sorta watch` can find it.
    pub program: Option<PathBuf>,
    /// How many seconds new files stayed put up to v0.11.1. Rules ask for it now, and then this is 0.
    pub wait: u64,
    /// Don't look for new versions.
    pub no_updates: bool,
    /// The folder for dropped files that aren't in one of the others.
    pub inbox: Option<PathBuf>,
    /// In a watched folder, sort a file again when someone renames it.
    pub sort_renamed: bool,
    /// Keep out of the right-click menu of folders.
    pub no_right_click: bool,
    /// The first launch isn't finished yet.
    pub setup_due: bool,
    /// Light or dark, if not as the system is.
    pub theme: Theme,
    /// The accent color that was picked, a key of [`crate::view::accent::CHOICES`] or its `SYSTEM`. Without one it is
    /// Sorta's blue.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    /// The app icon that was picked, a key of [`crate::app_icon::CHOICES`]. Without one it is the usual.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_icon: Option<String>,
    /// The code of the app's language, such as `de`, if not the system's.
    pub language: Option<String>,
    /// The keys that open the bar from any app. None are the usual ones, and empty is off.
    pub hotkey: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];

    /// Whether to draw dark, on a system that is or isn't.
    pub fn dark(self, system: bool) -> bool {
        match self {
            Theme::System => system,
            Theme::Light => false,
            Theme::Dark => true,
        }
    }

    /// The same for what the system draws around the app's windows.
    pub fn scheme(self) -> rune::ColorScheme {
        match self {
            Theme::System => rune::ColorScheme::System,
            Theme::Light => rune::ColorScheme::Light,
            Theme::Dark => rune::ColorScheme::Dark,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedFolder {
    pub path: PathBuf,
    /// Every rule looked into subfolders, up to v0.10.0. Each rule decides that now, see
    /// [`crate::state::App::let_rules_decide`].
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub subfolders: bool,
    /// Sort new files as they arrive.
    pub automatic: bool,
    /// The icon that was picked for it in the sidebar. Without one, its name decides.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The line color that was picked for that icon.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledCommand {
    pub path: PathBuf,
    pub version: String,
}

impl Settings {
    /// The language to speak: the chosen one, or the system's, or English.
    pub fn language(&self) -> Lang {
        let chosen = self.language.as_deref().and_then(Lang::of);
        // Tests read English, whatever the computer that runs them speaks.
        let system = || sys_locale::get_locales().find_map(|locale| Lang::of(&locale)).filter(|_| !cfg!(test));
        chosen.or_else(system).unwrap_or_default()
    }

    fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("app.json")
    }

    /// The saved settings, or Downloads and Desktop on the first launch.
    pub fn load(data_dir: &Path, home: Option<PathBuf>) -> Self {
        let saved = std::fs::read(Self::path(data_dir)).ok().and_then(|data| serde_json::from_slice(&data).ok());
        saved.unwrap_or_else(|| {
            let usual = home.into_iter().flat_map(|home| ["Downloads", "Desktop"].map(|name| home.join(name)));
            let folders = usual.filter(|path| path.is_dir()).map(|path| SavedFolder { path, ..Default::default() });
            Settings { folders: folders.collect(), setup_due: true, ..Default::default() }
        })
    }

    pub fn save(&self, data_dir: &Path) -> Result<()> {
        let path = Self::path(data_dir);
        let data = serde_json::to_vec_pretty(self).map_err(|e| Error::new("save_failed", e.to_string()))?;
        write_atomic(&path, &data).map_err(|e| Error::io(&path, &e))
    }

    pub fn folder(&self, path: &Path) -> Option<&SavedFolder> {
        self.folders.iter().find(|folder| folder.path == path)
    }

    pub fn folder_mut(&mut self, path: &Path) -> Option<&mut SavedFolder> {
        self.folders.iter_mut().find(|folder| folder.path == path)
    }

    /// Where dropped files go that aren't in a folder of the list: the one that was chosen, Downloads or the first.
    pub fn inbox(&self) -> Option<PathBuf> {
        let listed = |path: &&PathBuf| self.folder(path).is_some();
        let downloads = self.folders.iter().map(|folder| &folder.path).find(|path| path.ends_with("Downloads"));
        let first = self.folders.first().map(|folder| &folder.path);
        self.inbox.as_ref().filter(listed).or(downloads).or(first).cloned()
    }

    /// Whether there is a folder to watch, now or after a pause.
    pub fn can_watch(&self) -> bool {
        self.folders.iter().any(|folder| folder.automatic)
    }

    /// The folders to watch now.
    pub fn watched(&self) -> Vec<PathBuf> {
        if self.paused {
            return Vec::new();
        }
        self.folders.iter().filter(|folder| folder.automatic).map(|folder| folder.path.clone()).collect()
    }
}
