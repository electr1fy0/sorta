use crate::hash::sha256;
use crate::i18n::{fill, language, number, tr};
use crate::{n, t, tn};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use jiff::civil::Date;
use jiff::{Timestamp, Zoned};
use serde::Serialize;
use uuid::Uuid;

use crate::actions::Extras;
use crate::compile::{Candidate, compile, number_taken};
use crate::conditions::{self, Look};
use crate::config::{self, Config, Rule, TRASH};
use crate::duplicates::Copies;
use crate::folders::{changes_tags, missing_tags, present_tags};
use crate::hash::write_atomic;
use crate::ignore::{Ignore, IgnoreRule};
use crate::names::Block;
use crate::names::details::Cache;
use crate::names::{self, Recipe, Wish, name_files};
use crate::platform::{self, canonical, stat, unsupported};
use crate::scan::{FoundFile, Scan, scan, scan_folder};
use crate::together::{self, Together, follow};
use crate::{
    DuplicateGroup, Error, FolderCopy, Kind, Mode, Operation, Plan, Progress, Result, Skipped, Template, duplicates,
    elsewhere, guard, paths, templates, trash,
};

const MAX_CONFIG_BYTES: u64 = 1 << 20;

/// What a rule says about one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Takes,
    /// It fits, but a rule above it takes the file.
    TooLate,
    /// It doesn't fit, and why.
    No(String),
}

/// What the rules say about one file.
#[derive(Debug, Clone)]
pub struct Trial {
    pub name: String,
    /// One for each rule.
    pub verdicts: Vec<Verdict>,
    /// The folder and name it gets, or only the name if it goes to the Trash.
    pub place: Option<String>,
    /// The pattern that says to leave it alone, whatever the rules say.
    pub ignored: Option<String>,
    /// Why it can't go where its rule sends it.
    pub blocked: Option<String>,
    /// The file that it goes with, whose rules these are.
    pub with: Option<String>,
}

/// What one rule does to a folder.
#[derive(Debug, Clone)]
pub struct Trying {
    /// The changes, as if there was no other rule. Applying it does what the rule says once.
    pub plan: Plan,
    /// Files that fit and stay as they are, because they are in a folder already or have such a name.
    pub settled: Vec<String>,
    /// Files of the plan that a rule further up takes first, with the place of that rule.
    pub taken: Vec<(String, usize)>,
}

/// Lets a caller watch and stop work.
#[derive(Default)]
pub struct Job<'a> {
    pub cancelled: Option<&'a AtomicBool>,
    pub progress: Option<&'a (dyn Fn(Progress) + Sync)>,
}

impl Job<'_> {
    pub(crate) fn check(&self) -> Result<()> {
        match self.cancelled {
            Some(flag) if flag.load(Ordering::Relaxed) => Err(Error::cancelled()),
            _ => Ok(()),
        }
    }

    pub(crate) fn report(&self, progress: Progress) {
        if let Some(progress_to) = self.progress {
            progress_to(progress);
        }
    }

    /// Does slow work for each item on several threads, and returns the results in the same order.
    pub(crate) fn each<T: Sync, R: Send>(
        &self,
        stage: &'static str,
        items: &[T],
        work: impl Fn(&T) -> R + Sync,
    ) -> Result<Vec<R>> {
        let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let results: Mutex<Vec<Option<R>>> = Mutex::new(items.iter().map(|_| None).collect());
        let run = || {
            while self.check().is_ok()
                && let i = next.fetch_add(1, Ordering::Relaxed)
                && let Some(item) = items.get(i)
            {
                let result = work(item);
                results.lock().unwrap_or_else(PoisonError::into_inner)[i] = Some(result);
                let completed = done.fetch_add(1, Ordering::Relaxed) + 1;
                self.report(Progress { stage, completed, total: items.len() });
            }
        };
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).min(8).min(items.len());
        std::thread::scope(|scope| {
            for _ in 1..threads {
                scope.spawn(run);
            }
            run();
        });
        self.check()?;
        Ok(results.into_inner().unwrap_or_else(PoisonError::into_inner).into_iter().flatten().collect())
    }
}

/// Which rules to use.
#[derive(Debug, Clone, Default)]
pub enum Rules {
    /// The folder's own rules, or the user's, or the built-in ones.
    #[default]
    Automatic,
    File(PathBuf),
    Text(String),
}

/// What to preview.
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub root: PathBuf,
    pub rules: Rules,
    /// How many levels of subfolders to look into.
    pub max_depth: usize,
    /// Which member of a duplicate group to keep, by group id.
    pub keepers: BTreeMap<String, String>,
    /// Go ahead in a project or an app. See [`Sorta::allow`].
    pub anyway: bool,
    /// File names that someone typed instead of the proposed ones, by path.
    pub names: BTreeMap<String, String>,
    /// Folders that someone chose instead of the proposed ones when sorting, by the path of the file. Files
    /// that belong to it go along. An empty folder is the top one.
    pub folders: BTreeMap<String, String>,
    /// Also propose extra copies that may be there on purpose, for someone to pick. See
    /// [`Operation::optional`]. Rules that run by themselves never take those.
    pub also: bool,
    /// Sort without reading inside files, to have something to show at once. Files that a rule can't be
    /// sure of without that are in [`Plan::pending`] and are not moved.
    pub quick: bool,
}

/// The rules in effect and where they came from.
#[derive(Debug, Clone, Serialize)]
pub struct ConfigDocument {
    /// `None` for the built-in rules.
    pub path: Option<PathBuf>,
    /// The folder that gets these rules as its own when they are saved.
    #[serde(skip)]
    pub root: Option<PathBuf>,
    pub text: String,
    pub warnings: Vec<String>,
    #[serde(skip)]
    pub config: Config,
}

/// The engine. It keeps settings, history and caches in one folder per user.
#[derive(Debug, Clone)]
pub struct Sorta {
    pub(crate) data_dir: PathBuf,
    pub(crate) details: Arc<Cache>,
    /// What time it is. Tests look into the future.
    pub(crate) clock: fn() -> Zoned,
    /// The folder of made-up files to practice on. It is the one folder inside Sorta's own that may be opened.
    practice: Option<PathBuf>,
}

/// Where the rules of a folder can be: in the folder, or in Sorta's own if they can't be there. The first one that
/// exists counts.
pub(crate) fn rules_paths(data_dir: &Path, root: &Path) -> Vec<PathBuf> {
    let real = |path: &Path| canonical(path).unwrap_or_else(|_| path.to_owned());
    let root = real(root);
    let id = sha256(root.to_string_lossy().as_bytes());
    let name = root.file_name().map(|name| name.to_string_lossy()).unwrap_or_default();
    let kept = data_dir.join("folders").join(format!("{name}-{}", &id[..12])).join("config");
    // In the home folder, `.sorta` is Sorta's own.
    let inside = root.join(".sorta");
    let ours = real(&inside) == real(data_dir);
    [Some(kept), (!ours).then(|| inside.join("config"))].into_iter().flatten().collect()
}

/// A folder that is ready to be read.
pub(crate) struct Root {
    pub path: PathBuf,
    pub text: String,
    pub fingerprint: crate::Fingerprint,
}

impl Sorta {
    pub(crate) fn open_root(&self, path: &Path) -> Result<Root> {
        let bad = |message: String| Error::new("invalid_root", message);
        if path.as_os_str().is_empty() {
            return Err(bad(t!("choose a folder").into()));
        }
        let path = canonical(path).map_err(|e| bad(format!("{}: {e}", path.display())))?;
        let found = stat(&path).map_err(|e| Error::io(&path, &e))?;
        if !found.is_dir() {
            return Err(bad(t!("{path} is not a folder", path = path.display())));
        }
        if path.components().any(|part| part.as_os_str().to_str().is_some_and(paths::is_reserved))
            && !self.practice.as_deref().is_some_and(|practice| dunce::canonicalize(practice).is_ok_and(|p| p == path))
        {
            return Err(Error::new("reserved_root", t!("this is Sorta's own folder")));
        }
        let text =
            path.to_str().ok_or_else(|| bad(t!("{path} has an unsupported name", path = path.display())))?.to_owned();
        Ok(Root { path, text, fingerprint: (&found).into() })
    }
}

impl Sorta {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Sorta { data_dir: data_dir.into(), details: Arc::default(), clock: Zoned::now, practice: None }
    }

    /// One to try things on, kept apart in `place`, which may well be inside Sorta's own folder. The made-up files
    /// go into the folder that is returned with it.
    pub fn for_practice(place: &Path) -> (Self, PathBuf) {
        let folder = place.join("Practice");
        (Sorta { practice: Some(folder.clone()), ..Sorta::new(place.join("data")) }, folder)
    }

    /// Uses `SORTA_DIR`, or `.sorta` in the home folder.
    pub fn from_env() -> Result<Self> {
        if let Some(dir) = std::env::var_os("SORTA_DIR").filter(|dir| !dir.is_empty()) {
            return Ok(Sorta::new(dir));
        }
        let home = std::env::home_dir().ok_or_else(|| Error::new("no_home", "cannot find your home folder"))?;
        Ok(Sorta::new(home.join(".sorta")))
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Rules from before every folder had its own. Sorta doesn't change this file any more, but a folder that has no
    /// rules yet starts with them.
    pub fn global_config_path(&self) -> PathBuf {
        self.data_dir.join("config")
    }

    fn rules_paths(&self, root: &Path) -> Vec<PathBuf> {
        rules_paths(&self.data_dir, root)
    }

    fn rules_file(&self, root: &Path) -> Option<PathBuf> {
        self.rules_paths(root).into_iter().find(|path| path.is_file())
    }

    /// Writes the rules of a folder.
    fn save_own_rules(&self, root: &Path, text: &str) -> Result<ConfigDocument> {
        let root = self.open_root(root)?.path;
        let paths = self.rules_paths(&root);
        let saved = match paths.iter().find(|path| path.is_file()) {
            Some(path) => self.save_config(path, text),
            None => self.save_config(&paths[paths.len() - 1], text),
        };
        // The folder can be one that nobody may write to.
        let document =
            saved.or_else(|e| if e.code == "invalid_config" { Err(e) } else { self.save_config(&paths[0], text) });
        Ok(ConfigDocument { root: Some(root), ..document? })
    }

    /// Gives a folder a copy of `rules`, or of the ones that it goes by now.
    pub fn give_own_rules(&self, root: &Path, rules: &Rules) -> Result<ConfigDocument> {
        if let Some(path) = self.rules_file(root) {
            return Err(Error::new("already_exists", t!("{path} already exists", path = path.display())));
        }
        self.save_own_rules(root, &self.config(None, rules)?.text)
    }

    pub fn has_own_rules(&self, root: &Path) -> bool {
        self.rules_file(root).is_some()
    }

    /// Whether someone said that this folder has rules of its own, and there are none.
    pub fn has_no_rules(&self, root: &Path) -> bool {
        self.has_own_rules(root)
            && self.config(Some(root), &Rules::Automatic).is_ok_and(|document| document.config.rules.is_empty())
    }

    /// Takes all rules from a folder. Returns where the ones it had are kept.
    pub fn start_over(&self, root: &Path) -> Result<Option<PathBuf>> {
        let old = self.rules_file(root);
        let kept = old.as_ref().map(|path| path.with_extension("backup"));
        if let Some((old, kept)) = old.zip(kept.as_ref()) {
            std::fs::copy(&old, kept).map_err(|e| Error::io(kept, &e))?;
        }
        self.save_own_rules(root, &Config::default().to_yaml())?;
        Ok(kept)
    }

    /// Reads the rules of a folder. A folder that has none yet goes by the file that all folders shared once, if
    /// there is one, and otherwise has no rules.
    pub fn config(&self, root: Option<&Path>, rules: &Rules) -> Result<ConfigDocument> {
        let read = |path: &Path| -> Result<Option<String>> {
            let failed = |e| Error::io(path, &e);
            let meta = match path.metadata() {
                Ok(meta) => meta,
                Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => {
                    return Ok(None);
                }
                Err(e) => return Err(failed(e)),
            };
            if meta.len() > MAX_CONFIG_BYTES {
                return Err(Error::new("invalid_config", t!("{path} is larger than 1 MB", path = path.display())));
            }
            std::fs::read_to_string(path).map(Some).map_err(failed)
        };
        let document = |path: Option<PathBuf>, text: String| {
            let config = Config::parse(&text).map_err(|e| match &path {
                Some(path) => Error::new("invalid_config", format!("{}: {e}", path.display())),
                None => e,
            })?;
            Ok(ConfigDocument { path, root: None, text, warnings: config.warnings.clone(), config })
        };
        match rules {
            Rules::Text(text) => return document(None, text.clone()),
            Rules::File(path) => {
                let text = read(path)?.ok_or_else(|| {
                    Error::new("config_not_found", t!("{path} does not exist", path = path.display()))
                })?;
                return document(Some(path.clone()), text);
            }
            Rules::Automatic => {}
        }
        let own = root.map(|root| self.rules_paths(root)).unwrap_or_default();
        let mut found = document(None, String::new());
        for path in own.into_iter().chain([self.global_config_path()]) {
            // A pipe or a device is no rules file, and reading one would never end.
            if path.metadata().is_ok_and(|meta| !meta.is_file() && !meta.is_dir()) {
                continue;
            }
            if let Some(text) = read(&path)? {
                // Rules inside a folder that arrived with it are someone else's, until this user saves them.
                let inside = root.is_some_and(|root| path.starts_with(canonical(root).unwrap_or_default()));
                found = document(Some(path.clone()), text).map(|mut document| {
                    if inside && !document.config.rules.is_empty() && crate::platform::is_download(&path) {
                        document.config.rules.iter_mut().for_each(|rule| rule.off = true);
                        let why = t!("These rules came with a download, so they are off. Turn on the ones you trust");
                        document.warnings.push(why.to_owned());
                    }
                    document
                });
                break;
            }
        }
        Ok(ConfigDocument { root: root.map(Path::to_path_buf), ..found? })
    }

    fn templates_path(&self) -> PathBuf {
        self.data_dir.join("templates")
    }

    /// The templates, or the ones that Sorta comes with.
    pub fn templates(&self) -> Result<Vec<Template>> {
        let path = self.templates_path();
        match std::fs::read_to_string(&path) {
            Ok(text) => templates::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => templates::usual(),
            Err(e) => Err(Error::io(&path, &e)),
        }
    }

    pub fn save_templates(&self, list: &[Template]) -> Result<()> {
        let path = self.templates_path();
        let text = templates::to_yaml(list);
        templates::parse(&text)?;
        write_atomic(&path, text.as_bytes()).map_err(|e| Error::io(&path, &e))
    }

    /// Checks the text, then replaces the file in one step.
    pub fn save_config(&self, path: &Path, text: &str) -> Result<ConfigDocument> {
        let config = Config::parse(text)?;
        write_atomic(path, text.as_bytes()).map_err(|e| Error::io(path, &e))?;
        Ok(ConfigDocument {
            path: Some(path.to_owned()),
            root: None,
            text: text.to_owned(),
            warnings: config.warnings.clone(),
            config,
        })
    }

    /// Writes changed rules, to the folder that they are for or to the file that they are from. If the old file has
    /// something that this would lose, it is kept next to the new one.
    pub fn save_rules(&self, document: &ConfigDocument, config: &Config) -> Result<ConfigDocument> {
        let old = match &document.root {
            Some(root) => self.rules_file(root),
            None => document.path.clone(),
        };
        // A rule that can't be read isn't among the others, so it would be lost.
        let lost = config::has_extras(&document.text) || !document.warnings.is_empty();
        if let Some(old) = old.as_ref().filter(|_| lost) {
            let backup = old.with_extension("backup");
            write_atomic(&backup, document.text.as_bytes()).map_err(|e| Error::io(&backup, &e))?;
        }
        match &document.root {
            Some(root) => self.save_own_rules(root, &config.to_yaml()),
            None => self.save_config(&old.unwrap_or_else(|| self.global_config_path()), &config.to_yaml()),
        }
    }

    /// Why Sorta leaves a path alone: a line of the ignore list, what folder it is in, or what the file is.
    pub fn explain_ignore(&self, root: &Path, rel: &str, rules: &Rules) -> Result<Option<IgnoreRule>> {
        let root = self.open_root(root)?;
        let ignore =
            self.ignore(&root, &self.config(Some(&root.path), rules)?.config, guard::check(&root.path).is_err())?;
        let is_dir = stat(&paths::on_disk(&root.path, rel)).is_ok_and(|stat| stat.is_dir());
        // A file is also ignored when a folder above it is.
        let ignored = paths::ancestors(rel).find_map(|path| ignore.explain(path, is_dir || path != rel).cloned());
        let theirs = || {
            let mut folders = paths::ancestors(rel).filter(|path| is_dir || *path != rel);
            let folder = folders.find(|path| ignore.has_own_rules(&paths::on_disk(&root.path, path)))?;
            Some(IgnoreRule { pattern: folder.to_owned(), source: "a folder with its own rules".to_owned() })
        };
        let closed = || {
            let (folder, kind) = guard::closed_above(&root.path, rel, false)?;
            Some(IgnoreRule { pattern: folder.to_owned(), source: kind.to_owned() })
        };
        // Such as a file that is only in the cloud. Sorting passes it by, whatever the rules say.
        let kind = || {
            let kind = unsupported(&paths::on_disk(&root.path, rel)).ok().flatten()?;
            Some(IgnoreRule { pattern: rel.to_owned(), source: format!("a {kind}") })
        };
        Ok(ignored.or_else(theirs).or_else(closed).or_else(kind))
    }

    /// Keeps another program from changing a list between reading it and writing it back, which would drop its
    /// change. It is held until the file is dropped. Where it can't be locked, the change goes ahead all the same.
    pub fn lock_list(&self, name: &str) -> Option<std::fs::File> {
        std::fs::create_dir_all(&self.data_dir).ok()?;
        let path = self.data_dir.join(format!(".{name}.lock"));
        let file = std::fs::File::options().create(true).truncate(false).write(true).open(path).ok()?;
        file.lock().ok()?;
        Some(file)
    }

    fn allowed_path(&self) -> PathBuf {
        self.data_dir.join("allowed.json")
    }

    fn allowed(&self) -> BTreeSet<String> {
        std::fs::read(self.allowed_path()).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
    }

    /// Remembers that the user wants to tidy this project or app, or forgets it again.
    pub fn allow(&self, root: &Path, yes: bool) -> Result<()> {
        let root = canonical(root).unwrap_or_else(|_| root.to_owned()).to_string_lossy().into_owned();
        let _lock = self.lock_list("allowed");
        let mut allowed = self.allowed();
        if yes && allowed.insert(root.clone()) || !yes && allowed.remove(&root) {
            let path = self.allowed_path();
            let data = serde_json::to_vec(&allowed).map_err(|e| Error::new("save_failed", e.to_string()))?;
            write_atomic(&path, &data).map_err(|e| Error::io(&path, &e))?;
        }
        Ok(())
    }

    /// Fails if Sorta leaves the files in this folder alone unless someone insists, and says why.
    pub fn check_folder(&self, root: &Path) -> Result<()> {
        self.may_change(&self.open_root(root)?, false).map(|_| ())
    }

    /// Whether the folder is a project that the user wants sorted all the same. Fails if Sorta shouldn't move
    /// files there.
    pub(crate) fn may_change(&self, root: &Root, anyway: bool) -> Result<bool> {
        match guard::check(&root.path) {
            Ok(()) => Ok(false),
            Err(error) if error.code == "system_folder" || !anyway && !self.allowed().contains(&root.text) => {
                Err(error)
            }
            Err(_) => Ok(true),
        }
    }

    /// Proposes moving files into folders by rule.
    pub fn plan_sort(&self, request: &Request, job: &Job) -> Result<Plan> {
        let deep = |config: &Config| config.rules.iter().any(|rule| rule.subfolders && !rule.off);
        let mut draft = Draft::new(self, request, Mode::Sort, job)?;
        draft.bring_folders_in();
        let files = std::mem::take(&mut draft.scan.files);
        let mut sorted = draft.sorted_files(request.max_depth, job)?;
        if request.max_depth < usize::MAX && deep(&draft.config) {
            // Only the rules that ask for them get these, see `sort_candidates`.
            let mut found = scan(&draft.root.path, usize::MAX, false, &draft.ignore, job)?;
            let known: HashSet<&str> = files.iter().chain(&sorted).map(|file| file.rel.as_str()).collect();
            found.files.retain(|file| !known.contains(file.rel.as_str()));
            draft.together.add(found.files.iter());
            draft.scan.pages.extend(found.pages);
            // The top scan didn't come this far, so it doesn't say which folders were left to their own rules, or
            // couldn't be opened.
            let own = tr(crate::ignore::OWN_RULES);
            found.skipped.retain(|skipped| skipped.reason == own || found.unread.contains(&skipped.path));
            draft.skipped.extend(found.skipped);
            draft.inner = found.files.iter().map(|file| file.rel.clone()).collect();
            sorted.extend(found.files);
        }
        let mut candidates = draft.sort_candidates(files, sorted, request, self, job)?;
        draft.folder_candidates(&mut candidates, request, self, job)?;
        draft.name_candidates(&mut candidates, &request.names, &self.details, job)?;
        draft.add(candidates, job)?;
        draft.finish(self)
    }

    /// Proposes new names for files, which stay in their folders.
    pub fn plan_rename(&self, request: &Request, recipe: &Recipe, job: &Job) -> Result<Plan> {
        let mut draft = Draft::new(self, request, Mode::Rename, job)?;
        if recipe.pattern.as_ref().is_some_and(|pattern| pattern.blocks().any(Block::needs_text)) {
            draft.warnings.extend(cant_read());
        }
        let mut files = Vec::new();
        for file in std::mem::take(&mut draft.scan.files) {
            // A name that someone typed is only for that file.
            match draft.together.leader(&file.rel).filter(|_| !request.names.contains_key(&file.rel)) {
                Some(leader) => draft.following.push((file, leader.clone())),
                None => files.push(file),
            }
        }
        let wishes: Vec<_> = files.iter().map(|file| Wish { file, folder: paths::parent(&file.rel) }).collect();
        let names = name_files(&draft.root.path, recipe, &wishes, &request.names, &self.details, job)?;
        let mut candidates = Vec::new();
        for (file, name) in files.iter().zip(names) {
            match name {
                Some(Ok(name)) if name != paths::name(&file.rel) && draft.scan.pages.contains(&file.rel) => {
                    draft.skipped.push(Skipped { path: file.rel.clone(), reason: PAGE.into() });
                }
                Some(Ok(name)) if name != paths::name(&file.rel) => candidates.push(Candidate {
                    file: file.clone(),
                    destination: paths::join(paths::parent(&file.rel), &name),
                    kind: Kind::Rename,
                    reason: String::new(),
                    group_id: String::new(),
                    rule: None,
                    with: String::new(),
                    convert: None,
                }),
                Some(Err(reason)) => draft.skipped.push(Skipped { path: file.rel.clone(), reason }),
                _ => draft.unmatched.push(file.rel.clone()),
            }
        }
        let same: HashSet<String> = draft.unmatched.iter().cloned().collect();
        let staying = draft.following.extract_if(.., |(_, leader)| same.contains(leader));
        draft.unmatched.extend(staying.map(|(file, _)| file.rel));
        draft.unmatched.sort();
        draft.add(candidates, job)?;
        draft.finish(self)
    }

    /// Which of these files a rule fits, whatever the other rules say. It may read them.
    pub fn matches(&self, root: &Path, files: &[String], rule: &Rule, job: &Job) -> Result<Vec<String>> {
        let root = self.open_root(root)?;
        let config = Config { rules: vec![rule.clone()], ..Config::default() };
        let now = (self.clock)();
        let found = job.each("rules", files, |rel| {
            config.fits(paths::name(rel)).next()?;
            let path = paths::on_disk(&root.path, rel);
            let found = stat(&path).ok().filter(|found| found.is_file() && paths::validate(rel).is_ok())?;
            Some(FoundFile { rel: rel.clone(), path, fingerprint: (&found).into(), folder: None })
        })?;
        let found: Vec<FoundFile> = found.into_iter().flatten().collect();
        let copies = self.copies(&root.path, "", &config, &found, (&BTreeMap::new(), false), job)?;
        let look = Look {
            cache: &self.details,
            now: &now,
            copies: &copies,
            opened: Default::default(),
            failed: Default::default(),
            unread: None,
        };
        let fits = job.each("rules", &found, |file| {
            config.rule_for(paths::name(&file.rel), |rule| rule.holds(file, &look)).map(|_| file.rel.clone())
        })?;
        Ok(fits.into_iter().flatten().collect())
    }

    /// Which of the `asked` files are the same as another one below `root` in the folder `into`, if a rule wants to
    /// know. Files that such a rule set aside don't count, or a file could be the copy of its own copy.
    fn copies(
        &self,
        root: &Path,
        into: &str,
        config: &Config,
        asked: &[FoundFile],
        (keepers, also): (&BTreeMap<String, String>, bool),
        job: &Job,
    ) -> Result<Copies> {
        let asking: Vec<&Rule> = config.rules.iter().filter(|rule| rule.only_if.extra_copy && !rule.off).collect();
        if asking.is_empty() || asked.is_empty() {
            return Ok(Copies::default());
        }
        let ignore = Ignore::load(root, &config.ignore, &self.data_dir, false)?;
        let folder = if into.is_empty() { root.to_owned() } else { paths::on_disk(root, into) };
        let mut files = scan(&folder, usize::MAX, false, &ignore, job)?.files;
        for file in &mut files {
            file.rel = paths::join(Some(into).filter(|into| !into.is_empty()), &file.rel);
        }
        let known: HashSet<String> = files.iter().map(|file| file.rel.clone()).collect();
        files.extend(asked.iter().filter(|file| !known.contains(&file.rel)).cloned());
        let is_set_aside = |file: &FoundFile| {
            let folder = paths::parent(&file.rel).and_then(|folder| paths::inside(into, folder));
            folder.is_some_and(|folder| {
                paths::ancestors(folder).any(|folder| {
                    // A copy that a rule makes on purpose is no extra one.
                    asking.iter().any(|rule| rule.could_fill(folder))
                        || config.rules.iter().any(|rule| rule.could_copy_to(folder))
                })
            })
        };
        files.retain(|file| !is_set_aside(file));
        let scopes = (asking.iter().any(|rule| rule.subfolders), asking.iter().any(|rule| !rule.subfolders));
        Copies::find(&files, asked, scopes, also, keepers, &self.data_dir.join("cache"), job)
    }

    /// Where a rule puts these files, with the names it gives them. The path starts at `root`, and for the Trash
    /// it is only the name.
    pub fn places(&self, root: &Path, files: &[String], rule: &Rule) -> Result<Vec<String>> {
        let root = self.open_root(root)?;
        let mut found = Vec::new();
        for rel in files {
            paths::validate(rel)?;
            let path = paths::on_disk(&root.path, rel);
            let stat = stat(&path).map_err(|e| Error::io(&path, &e))?;
            let folder = stat.is_dir().then(Default::default);
            found.push(FoundFile { rel: rel.clone(), path, fingerprint: (&stat).into(), folder });
        }
        if rule.trash {
            return Ok(files.iter().map(|rel| paths::name(rel).to_owned()).collect());
        }
        let job = Job::default();
        if rule.compress {
            let dates = names::dates_of(&found.iter().collect::<Vec<_>>(), &self.details, &job)?;
            let zips = found.iter().zip(dates).map(|(file, date)| {
                let folder = if rule.has_dates() { rule.folder_on(date) } else { rule.folder.clone() };
                format!("{}/{}", crate::actions::zip_of(&folder), paths::name(&file.rel))
            });
            return Ok(zips.collect());
        }
        let folders: Vec<String> = if rule.stay {
            files.iter().map(|rel| paths::parent(rel).unwrap_or_default().to_owned()).collect()
        } else if rule.has_dates() {
            let dates = names::dates_of(&found.iter().collect::<Vec<_>>(), &self.details, &job)?;
            dates.into_iter().map(|date| rule.folder_on(date)).collect()
        } else {
            vec![rule.folder.clone(); found.len()]
        };
        let wishes: Vec<_> = found
            .iter()
            .zip(&folders)
            .map(|(file, folder)| Wish { file, folder: Some(folder).filter(|f| !f.is_empty()).map(String::as_str) })
            .collect();
        let names = name_files(&root.path, &rule.names, &wishes, &BTreeMap::new(), &self.details, &job)?;
        let places = found.iter().zip(&folders).zip(names).map(|((file, folder), name)| {
            // A file that can't have the new name still moves.
            let mut name = name.and_then(|name| name.ok()).unwrap_or_else(|| paths::name(&file.rel).to_owned());
            if let Some(format) = rule.also.convert.filter(|format| {
                file.folder.is_none()
                    && sorta_convert::applies(&file.rel, *format)
                    && !sorta_convert::has_frames(&file.path)
            }) {
                name = format!("{}.{}", paths::split_extension(&name).0, format.ending());
            }
            if folder.is_empty() { name } else { format!("{folder}/{name}") }
        });
        Ok(places.collect())
    }

    /// Proposes doing what one rule says, once, whether or not it is saved. `config` has the rules of the folder,
    /// which only say what to leave alone and which folders they fill.
    pub fn plan_once(&self, request: &Request, rule: &Rule, config: &Config, job: &Job) -> Result<Plan> {
        // The others don't take anything now, but it matters which folders they fill.
        let mut rules = vec![Rule { off: false, ..rule.clone() }];
        rules.extend(config.rules.iter().map(|rule| Rule { off: true, ..rule.clone() }));
        let with_others = Config { rules, ignore: config.ignore.clone(), warnings: Vec::new() };
        let request = Request { rules: Rules::Text(with_others.to_yaml()), also: true, ..request.clone() };
        let mut plan = self.plan_sort(&request, job)?;
        // So that the list and the history say what this is.
        if !plan.operations.is_empty() {
            if plan.operations.iter().all(|op| op.kind == Kind::Rename) {
                plan.mode = Mode::Rename;
            } else if plan.operations.iter().all(|op| op.is_extra_copy() || !op.with.is_empty()) {
                plan.mode = Mode::Duplicates;
            }
            plan.summary = summary(plan.mode, &plan.operations);
        }
        Ok(plan)
    }

    /// What a rule would do in a folder, before anyone saves it. `config` has the rules of the folder, of which
    /// `above` come before this one. Its command isn't in the plan unless it is allowed.
    pub fn try_rule(&self, request: &Request, rule: &Rule, config: &Config, above: usize, job: &Job) -> Result<Trying> {
        let rule = Rule { off: false, ..rule.clone() };
        let plan = self.plan_once(request, &rule, config, job)?;
        let only = Config { rules: vec![rule.clone()], ignore: config.ignore.clone(), warnings: Vec::new() };
        let root = self.open_root(&request.root)?;
        let ignore = self.ignore(&root, &only, false)?;
        if rule.folders {
            let taken = self.folders_taken(&root, &plan, config, above, &ignore, job)?;
            return Ok(Trying { settled: Vec::new(), taken, plan });
        }
        let changing: HashSet<&str> = plan
            .operations
            .iter()
            .map(|op| &op.source)
            .chain(plan.skipped.iter().map(|s| &s.path))
            .map(String::as_str)
            .collect();
        let mut others: Vec<String> = Vec::new();
        for file in scan(&root.path, usize::MAX, false, &ignore, job)?.files {
            if !changing.contains(file.rel.as_str()) {
                others.push(file.rel);
            }
        }
        // Reading everything that was ever sorted would keep the rest waiting.
        let settled =
            if rule.only_if.reads_text() { Vec::new() } else { self.matches(&root.path, &others, &rule, job)? };

        let before = Config {
            rules: config.rules.iter().take(above).cloned().collect(),
            ignore: config.ignore.clone(),
            warnings: Vec::new(),
        };
        let now = (self.clock)();
        let first = plan.operations.iter().filter(|op| op.with.is_empty() && !op.folder).map(|op| FoundFile {
            rel: op.source.clone(),
            path: paths::on_disk(&root.path, &op.source),
            fingerprint: op.fingerprint.clone(),
            folder: None,
        });
        let first: Vec<FoundFile> = first.collect();
        let copies = self.copies(&root.path, "", &before, &first, (&BTreeMap::new(), false), job)?;
        let look = Look {
            cache: &self.details,
            now: &now,
            copies: &copies,
            opened: Default::default(),
            failed: Default::default(),
            unread: None,
        };
        let taken = job.each("rules", &first, |file| {
            let deep = file.rel.contains('/') && request.max_depth == 0;
            let by = before.rule_for(paths::name(&file.rel), |rule| rule.holds(file, &look))?;
            (!deep || before.rules[by].subfolders).then(|| (file.rel.clone(), by))
        })?;
        Ok(Trying { settled, taken: taken.into_iter().flatten().collect(), plan })
    }

    /// The websites that these files were downloaded from, the one with the most files first.
    pub fn sites(&self, root: &Path, files: &[String], job: &Job) -> Result<Vec<String>> {
        let root = self.open_root(root)?;
        let mut count: HashMap<String, usize> = HashMap::new();
        for file in files {
            job.check()?;
            let sources = platform::downloaded_from(&paths::on_disk(&root.path, file));
            let mut hosts: Vec<String> = sources.iter().filter_map(|source| conditions::host(source)).collect();
            hosts.sort();
            hosts.dedup();
            for host in hosts {
                *count.entry(host).or_default() += 1;
            }
        }
        let mut sites: Vec<(String, usize)> = count.into_iter().collect();
        sites.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Ok(sites.into_iter().map(|(site, _)| site).collect())
    }

    /// What each rule of the folder `root` says about a file in it, as when the folder is sorted. Nothing moves.
    pub fn try_rules(&self, root: &Path, path: &Path, config: &Config) -> Result<Trial> {
        let mut stat_of = stat(path).map_err(|e| Error::io(path, &e))?;
        let (Some(folder), Some(name)) = (path.parent(), path.file_name().and_then(|name| name.to_str())) else {
            return Err(Error::new("invalid_path", t!("this is not a file")));
        };
        let below = folder.strip_prefix(root).ok().and_then(Path::to_str).unwrap_or_default().replace('\\', "/");
        let rel_of = |name: &str| if below.is_empty() { name.to_owned() } else { format!("{below}/{name}") };
        // A file that belongs to another one goes where that one goes.
        let mut leader = None;
        if stat_of.is_file() {
            let beside = std::fs::read_dir(folder).map_err(|e| Error::io(folder, &e))?.flatten();
            let beside = beside.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()));
            let names: Vec<String> = beside.filter_map(|entry| entry.file_name().into_string().ok()).collect();
            leader = together::leader_among(&names, name);
        }
        let own = name;
        let path = match &leader {
            Some(leader) => folder.join(leader),
            None => path.to_owned(),
        };
        let path = path.as_path();
        let name = leader.as_deref().unwrap_or(own);
        if leader.is_some() {
            stat_of = stat(path).map_err(|e| Error::io(path, &e))?;
        }
        let stat = stat_of;
        let rel = rel_of(name);
        let folders = stat.is_dir();
        if !stat.is_file() && !(folders && config.rules.iter().any(|rule| rule.folders)) {
            return Err(Error::new("invalid_path", t!("{name} is not a file", name = name)));
        }
        let ignore = Ignore::load(root, &config.ignore, &self.data_dir, false)?;
        let file = if folders {
            self.folder_item(name, path, &stat, &ignore, &Job::default())?
        } else {
            FoundFile { rel: rel.clone(), path: path.to_owned(), fingerprint: (&stat).into(), folder: None }
        };
        let now = (self.clock)();
        let near = self.open_root(root)?;
        let copies = self.copies(
            &near.path,
            "",
            config,
            std::slice::from_ref(&file),
            (&BTreeMap::new(), false),
            &Job::default(),
        )?;
        let look = Look {
            cache: &self.details,
            now: &now,
            copies: &copies,
            opened: Default::default(),
            failed: Default::default(),
            unread: None,
        };
        let mut takes = None;
        let mut verdicts = Vec::new();
        for (i, rule) in config.rules.iter().enumerate() {
            let why = if rule.off {
                Some("off".to_owned())
            } else if rule.folders != folders {
                Some(if folders { t!("only for files") } else { t!("only for folders") }.to_owned())
            } else if !below.is_empty() && !rule.subfolders {
                Some(t!("not for files in subfolders").to_owned())
            } else {
                rule.why_not_file(&file, name, &look)
            };
            verdicts.push(match why {
                Some(why) => Verdict::No(why),
                None if takes.is_some() => Verdict::TooLate,
                None => {
                    takes = Some(i);
                    Verdict::Takes
                }
            });
        }
        let kept = file
            .folder
            .as_ref()
            .and_then(|inside| self.folder_stays(path, name, &near.path, config).or_else(|| inside.stays.clone()));
        // Sorting looks at each folder on the way first, and then at the path of the file.
        let rel = rel_of(name);
        let ignored = paths::ancestors(&rel).find_map(|part| {
            let rule = ignore.explain(part, folders || part != rel);
            let hidden = || paths::name(part).starts_with('.').then(|| ".*".to_owned());
            rule.map(|rule| rule.pattern.clone()).or_else(hidden)
        });
        let place = match takes.map(|i| &config.rules[i]) {
            Some(rule) if ignored.is_none() && (rule.trash || rule.stay || !rule.folder.is_empty()) => {
                self.places(root, std::slice::from_ref(&rel), rule)?.pop()
            }
            _ => None,
        };
        let place = place.filter(|_| kept.is_none());
        // A folder somewhere else can be out of reach, such as one on a disk that isn't connected.
        let blocked = match (&place, takes.map(|i| &config.rules[i])) {
            (Some(place), Some(rule)) if !rule.trash && crate::is_elsewhere(&rule.folder) => {
                let folder = place.rsplit_once('/').map_or("/", |(folder, _)| folder);
                elsewhere::find(root, &self.data_dir, &rule.folder, folder).err()
            }
            _ => None,
        };
        let blocked = blocked.or_else(|| kept.filter(|_| takes.is_some()));
        let refused = takes.and_then(|i| crate::places::refused_rule(Some(root), &config.rules[i]));
        let blocked = blocked.or(refused);
        // Sorting leaves a file that another one points at, so this says so too.
        let moves = takes.is_some_and(|i| !config.rules[i].trash);
        let linked =
            moves.then(|| crate::linked::held(root, std::iter::once(name)).remove(&paths::collision_key(name)));
        let blocked = blocked.or(linked.flatten());
        let place = place.filter(|_| blocked.is_none());
        // It keeps its own ending, under the leader's new name.
        let place = place.map(|place| match leader.as_deref().and_then(|leader| together::ending_after(leader, own)) {
            Some(ending) => {
                let (folder, new) = place.rsplit_once('/').map_or((None, place.as_str()), |(f, n)| (Some(f), n));
                let new = format!("{}{ending}", paths::split_extension(new).0);
                folder.map_or_else(|| new.clone(), |folder| format!("{folder}/{new}"))
            }
            None => place,
        });
        Ok(Trial { name: own.to_owned(), verdicts, place, ignored, blocked, with: leader })
    }

    /// Proposes the moves and renames in `moves`, from old path to new. A new path that ends with `/`
    /// is a folder, and the file keeps its name.
    pub fn plan_moves(&self, request: &Request, moves: &BTreeMap<String, String>, job: &Job) -> Result<Plan> {
        // The paths say which files they mean, however deep.
        let request = Request { max_depth: usize::MAX, ..request.clone() };
        let mut draft = Draft::new(self, &request, Mode::Custom, job)?;
        draft.skipped.retain(|skipped| moves.contains_key(&skipped.path));
        let files: HashMap<&str, _> = draft.scan.files.iter().map(|file| (file.rel.as_str(), file)).collect();
        let mut candidates = Vec::new();
        for (from, to) in moves {
            paths::validate(from)?;
            let destination = if to.ends_with('/') { format!("{to}{}", paths::name(from)) } else { to.clone() };
            paths::validate(&destination)?;
            // Nothing here reads `~` as the home folder, so it would become a folder with that name.
            if destination.split('/').next() == Some("~") && !draft.root.path.join("~").is_dir() {
                let message = format!("path {destination:?} must be relative to the folder, without \"~\"");
                return Err(Error::new("invalid_path", message));
            }
            if destination == *from {
                continue;
            }
            let Some(file) = files.get(from.as_str()) else {
                if !draft.skipped.iter().any(|skipped| skipped.path == *from) {
                    let reason = match guard::closed_above(&draft.root.path, from, false) {
                        Some((folder, kind)) => t!("inside {folder}, {kind}", folder = folder, kind = kind),
                        None => t!("not a file here, or one that is left alone").into(),
                    };
                    draft.skipped.push(Skipped { path: from.clone(), reason });
                }
                continue;
            };
            let stays = paths::parent(from) == paths::parent(&destination);
            candidates.push(Candidate {
                file: (*file).clone(),
                destination,
                kind: if stays { Kind::Rename } else { Kind::Move },
                reason: String::new(),
                group_id: String::new(),
                rule: None,
                with: String::new(),
                convert: None,
            });
        }
        draft.add(candidates, job)?;
        draft.finish(self)
    }

    /// Proposes setting aside all but one of each set of identical files.
    pub fn plan_duplicates(&self, request: &Request, job: &Job) -> Result<Plan> {
        let mut draft = Draft::new(self, request, Mode::Duplicates, job)?;
        let cache = self.data_dir.join("cache");
        let found = duplicates::find(&draft.root.path, &draft.scan.files, &request.keepers, &cache, job)?;
        draft.warnings.extend(found.warnings);
        draft.skipped.extend(found.skipped);
        draft.groups = found.groups;
        draft.folder_copies = found.folders;
        draft.optional = found.optional;
        draft.add(found.candidates, job)?;
        draft.finish(self)
    }

    /// The largest files in a folder, biggest first.
    pub fn largest(&self, request: &Request, count: usize, job: &Job) -> Result<Vec<(String, u64)>> {
        let root = self.open_root(&request.root)?;
        let ignore = self.ignore(&root, &self.config(Some(&root.path), &request.rules)?.config, false)?;
        let found = scan(&root.path, request.max_depth, true, &ignore, job)?;
        let mut files: Vec<_> = found.files.into_iter().map(|file| (file.rel, file.fingerprint.size)).collect();
        files.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        files.truncate(count);
        Ok(files)
    }

    pub(crate) fn ignore(&self, root: &Root, config: &Config, in_project: bool) -> Result<Ignore> {
        Ignore::load(&root.path, &config.ignore, &self.data_dir, in_project)
    }
}

/// Checks a folder name from a rule.
/// Whether the rule turns this file into another kind of picture.
fn converting(rule: &Rule, file: &FoundFile) -> bool {
    rule.also.convert.is_some_and(|format| sorta_convert::applies(&file.rel, format))
}

pub(crate) fn rule_folder(folder: &str) -> Result<String> {
    let found = if crate::is_elsewhere(folder) { elsewhere::tidy(folder) } else { inside(folder) };
    found.ok_or_else(|| {
        let message = t!(
            "a rule points to {folder}. Name a folder inside this one, or one in full, as in ~/Pictures",
            folder = format!("{folder:?}")
        );
        Error::new("invalid_rule_folder", message)
    })
}

/// Checks a folder that someone chose for one file.
fn checked_folder(folder: &str) -> Result<String> {
    inside(folder).ok_or_else(|| {
        Error::new("invalid_folder", t!("{folder} is not a folder inside this one", folder = format!("{folder:?}")))
    })
}

fn inside(folder: &str) -> Option<String> {
    let clean = paths::clean(folder);
    (paths::validate(&clean).is_ok() && !paths::is_reserved(&clean)).then_some(clean)
}

/// A plan being made.
pub(crate) struct Draft {
    pub id: String,
    pub mode: Mode,
    pub root: Root,
    /// The folder below the root that has the rules and their folders. Empty for the root itself.
    pub into: String,
    pub config: Config,
    pub scan: Scan,
    /// Files further inside than the plan looks. Only rules that ask for subfolders may have them.
    pub inner: HashSet<String>,
    pub ignore: Ignore,
    pub operations: Vec<Operation>,
    pub groups: Vec<DuplicateGroup>,
    pub skipped: Vec<Skipped>,
    pub pending: Vec<String>,
    pub unmatched: Vec<String>,
    pub warnings: Vec<String>,
    pub together: Together,
    /// Files that go where another one goes, with its path.
    pub following: Vec<(FoundFile, String)>,
    /// The folders for the copies that rules ask for, by the file.
    pub copies: HashMap<String, String>,
    pub folder_copies: Vec<FolderCopy>,
    /// The extra copies that only go if someone picks them.
    pub optional: HashSet<String>,
    /// Files in folders that go, which leave first because a rule above the folder's wants them, by the folder.
    pub above: Vec<(String, String)>,
    /// Files in subfolders that a rule can't decide about before they are read, with that rule.
    pub unread: Vec<(String, usize)>,
    /// Files that a rule leaves alone, with the place of the rule.
    pub left: Vec<(String, usize)>,
    /// The zips that rules compress files into, by the path of the file.
    pub zips: HashMap<String, String>,
}

/// Why pictures and scans can't be read on this computer, if they can't.
fn cant_read() -> Option<String> {
    sorta_read::missing().map(str::to_owned)
}

/// Why a saved web page stays.
const PAGE: &str = n!("the folder next to it belongs with it");

impl Draft {
    pub fn new(sorta: &Sorta, request: &Request, mode: Mode, job: &Job) -> Result<Self> {
        let root = sorta.open_root(&request.root)?;
        let guarded = sorta.may_change(&root, request.anyway)?;
        let document = sorta.config(Some(&root.path), &request.rules)?;
        let ignore = sorta.ignore(&root, &document.config, guarded)?;
        let mut scan = scan(&root.path, request.max_depth, false, &ignore, job)?;
        let mut together = Together::default();
        together.add(scan.files.iter());
        let mut warnings = document.warnings;
        let reads = |rule: &Rule| {
            rule.only_if.reads_text()
                || rule.names.pattern.as_ref().is_some_and(|pattern| pattern.blocks().any(Block::needs_text))
        };
        if mode == Mode::Sort && document.config.rules.iter().any(reads) {
            warnings.extend(cant_read());
        }
        let tagging = |rule: &Rule| {
            !rule.off
                && !(rule.also.tags.is_empty()
                    && rule.also.untags.is_empty()
                    && rule.only_if.tags.is_empty()
                    && rule.only_if.not_tags.is_empty())
        };
        if mode == Mode::Sort && !crate::HAS_TAGS && document.config.rules.iter().any(tagging) {
            warnings.push(t!("Only a Mac has Finder tags, so rules about them don't work here").into());
        }
        Ok(Draft {
            together,
            following: Vec::new(),
            copies: HashMap::new(),
            folder_copies: Vec::new(),
            optional: HashSet::new(),
            above: Vec::new(),
            unread: Vec::new(),
            left: Vec::new(),
            zips: HashMap::new(),
            id: Uuid::new_v4().to_string(),
            mode,
            root,
            into: String::new(),
            config: document.config,
            operations: Vec::new(),
            groups: Vec::new(),
            skipped: std::mem::take(&mut scan.skipped),
            unmatched: Vec::new(),
            pending: Vec::new(),
            warnings,
            scan,
            inner: HashSet::new(),
            ignore,
        })
    }

    /// Writes the folders of rules from the sorted folder if they are inside it. `~/Downloads/Bills` is `Bills` in
    /// Downloads, and must be known as the folder that this rule fills.
    pub(crate) fn bring_folders_in(&mut self) {
        let sorted = paths::on_disk(&self.root.path, &self.into);
        for rule in &mut self.config.rules {
            if let Some(inside) = elsewhere::from_inside(&sorted, &rule.folder) {
                rule.folder = inside;
            }
            if let Some(inside) = rule.also.copy_to.as_ref().and_then(|to| elsewhere::from_inside(&sorted, to)) {
                rule.also.copy_to = Some(inside);
            }
        }
    }

    /// In how long each of these files will be old enough for a rule that doesn't want it now.
    pub(crate) fn due(&self, files: &[FoundFile], sorta: &Sorta) -> Vec<(String, Duration)> {
        let now = (sorta.clock)();
        let copies = Copies::default();
        let look = Look {
            cache: &sorta.details,
            now: &now,
            copies: &copies,
            opened: Default::default(),
            failed: Default::default(),
            unread: None,
        };
        let due = |file: &FoundFile| {
            let rules = self.config.rules.iter().filter(|rule| !rule.off && !rule.folders);
            let due = rules
                .flat_map(|rule| {
                    // A rule that leaves new files alone lets go of them when they are no longer new.
                    let free = rule.leaves().then(|| rule.only_if.no_longer_new(file, &look)).flatten();
                    [rule.only_if.due(file, &look), free]
                })
                .flatten()
                .min()?;
            let after = Duration::try_from(due.duration_since(now.timestamp())).ok()?;
            Some((file.rel.clone(), after))
        };
        files.iter().filter_map(due).collect()
    }

    /// Files in the folders that rules fill, which can have become old enough for another rule. Looking
    /// into subfolders finds them anyway.
    pub fn sorted_files(&self, max_depth: usize, job: &Job) -> Result<Vec<FoundFile>> {
        let mut files = Vec::new();
        let on = || self.config.rules.iter().filter(|rule| !rule.off && !rule.folders);
        if max_depth > 0 || !on().any(|rule| rule.only_if.by_age() && !rule.leaves()) {
            return Ok(files);
        }
        let folders: BTreeSet<String> = on()
            .filter(|rule| !rule.trash && !rule.compress && !rule.stay && !rule.folder.is_empty() && !rule.has_dates())
            .map(|rule| paths::clean(&rule.folder))
            .filter(|folder| paths::validate(folder).is_ok() && !paths::is_reserved(folder))
            .collect();
        for folder in folders {
            files.extend(scan_folder(&self.root.path, &folder, &self.ignore, job)?);
        }
        Ok(files)
    }

    /// Where the rules want each file. Files that no rule wants go into `unmatched`.
    ///
    /// Only a rule about age may take one of the `sorted` files out of its folder, and only one that looks into
    /// subfolders one of the `inner` ones. That one leaves the folders alone that rules fill, with all that is in
    /// them. The folders in the request, which someone chose, come before every rule.
    pub fn sort_candidates(
        &mut self,
        mut files: Vec<FoundFile>,
        sorted: Vec<FoundFile>,
        request: &Request,
        sorta: &Sorta,
        job: &Job,
    ) -> Result<Vec<Candidate>> {
        self.bring_folders_in();
        let folders = &request.folders;
        let asked = files.len();
        self.together.add(sorted.iter());
        files.extend(sorted);
        // Whichever file of a set someone moved, the one that leads the others takes them along.
        let mut by_hand: HashMap<&str, String> = HashMap::new();
        for (rel, folder) in folders {
            let folder = match folder.as_str() {
                "" => String::new(),
                // It can be the group of a rule that sends files elsewhere.
                full if crate::is_elsewhere(full) => {
                    let full = rule_folder(full)?;
                    elsewhere::find(&self.root.path, &sorta.data_dir, &full, &full)
                        .map_err(|reason| Error::new("invalid_folder", reason))?
                }
                inside => checked_folder(inside)?,
            };
            match self.together.leader(rel) {
                Some(leader) if folders.contains_key(leader) => {}
                Some(leader) => _ = by_hand.insert(leader, folder),
                None => _ = by_hand.insert(rel, folder),
            }
        }
        let rules = &self.config.rules;
        // A file that a rule named may not have the words of that rule in its name any more.
        let made: Vec<_> = rules
            .iter()
            .enumerate()
            .filter(|(_, rule)| !rule.folders)
            .filter_map(|(i, rule)| Some((i, rule, rule.names.made()?)))
            .collect();
        let into = self.into.clone();
        let named_by = |file: &FoundFile| -> Vec<usize> {
            let Some(folder) = paths::parent(&file.rel).and_then(|folder| paths::inside(&into, folder)) else {
                return Vec::new();
            };
            let stem = names::split(paths::name(&file.rel)).0;
            let by = made.iter().filter(|(_, rule, made)| made.is_match(stem) && rule.could_fill(folder));
            by.map(|(i, ..)| *i).collect()
        };
        let mut known = HashMap::new();
        let mut is_filled = |file: &FoundFile| {
            let Some(folder) = paths::parent(&file.rel) else { return false };
            // On most disks `papers` is the folder of the Papers rule.
            let is_same = |rule: &Rule, folder: &str| {
                !rule.trash
                    && !rule.compress
                    && !rule.stay
                    && paths::collision_key(&rule.folder) == paths::collision_key(folder)
            };
            // Copies that a rule made must not be copied again.
            let fills = |folder: &str| {
                rules.iter().any(|rule| rule.could_fill(folder) || rule.could_copy_to(folder) || is_same(rule, folder))
            };
            *known.entry(folder.to_owned()).or_insert_with(|| paths::ancestors(folder).any(fills))
        };
        let is_copy_of = |rule: &Rule, file: &FoundFile| {
            let folder = paths::parent(&file.rel).and_then(|folder| paths::inside(&into, folder));
            folder.is_some_and(|folder| paths::ancestors(folder).any(|folder| rule.could_copy_to(folder)))
        };
        let now = (sorta.clock)();
        let copies =
            sorta.copies(&self.root.path, &self.into, &self.config, &files, (&request.keepers, request.also), job)?;
        self.folder_copies.clone_from(&copies.folders);
        // The winning rule of each file, and whether that is still open because the file wasn't read.
        let choose = |file: &FoundFile| {
            let unread = AtomicBool::new(false);
            let look = Look {
                cache: &sorta.details,
                now: &now,
                copies: &copies,
                opened: Default::default(),
                unread: request.quick.then_some(&unread),
                failed: Default::default(),
            };
            // A rule that needs the text ends the search, as it may turn out to be the one.
            let rule = self.config.rule_for(paths::name(&file.rel), |rule| {
                rule.holds(file, &look) || unread.load(Ordering::Relaxed) || look.failed.load(Ordering::Relaxed)
            });
            // A new name can also come from the text.
            let named = rule.is_some_and(|rule| rules[rule].names.needs_text());
            let open =
                unread.load(Ordering::Relaxed) || request.quick && named && sorta.details.known_text(file).is_none();
            (rule, open, look.failed.into_inner())
        };
        let chosen: Vec<_> = if rules.iter().any(|rule| !rule.folders && rule.only_if.read_the_file()) {
            job.each("rules", &files, choose)?
        } else {
            files.iter().map(choose).collect()
        };

        // What goes to the Trash. A file that belongs with an extra copy only goes along if it is one too.
        let thrown = files.iter().zip(&chosen).filter_map(|(file, (rule, open, failed))| {
            let rule = rule.filter(|_| !open && !failed);
            let rule = rule.map(|rule| &rules[rule]).filter(|rule| rule.trash)?;
            Some((file.rel.clone(), rule.only_if.extra_copy))
        });
        let thrown: HashMap<String, bool> = thrown.collect();
        let mut wanted = Vec::new();
        let mut moved_by_hand = Vec::new();
        let mut with_rule = HashSet::new();
        for (i, (file, (rule, open, failed))) in files.into_iter().zip(chosen).enumerate() {
            if failed && !by_hand.contains_key(file.rel.as_str()) {
                self.skipped.push(Skipped { path: file.rel, reason: t!("couldn't read the text").into() });
                continue;
            }
            if open && !by_hand.contains_key(file.rel.as_str()) {
                if i < asked && !self.inner.contains(&file.rel) {
                    self.pending.push(file.rel);
                } else if let Some(rule) = rule.filter(|rule| rules[*rule].subfolders) {
                    self.unread.push((file.rel, rule));
                }
                continue;
            }
            let by_age = rule.is_some_and(|rule| rules[rule].only_if.by_age());
            let is_inner = self.inner.contains(&file.rel);
            let deep = rule.is_some_and(|rule| rules[rule].subfolders);
            // A new name keeps a file in its folder, and of an extra copy one is left.
            let anywhere = by_age || rule.is_some_and(|rule| rules[rule].goes_anywhere());
            let deep = deep && (is_inner || i >= asked) && (anywhere || !is_filled(&file));
            if is_inner && !deep {
                continue;
            }
            // A copy that this rule made would get a copy of its own, and that one another the next time.
            if rule.is_some_and(|rule| is_copy_of(&rules[rule], &file)) && !by_hand.contains_key(file.rel.as_str()) {
                continue;
            }
            // What Sorta packs files into stays where it is.
            let packed_into = |rule: &Rule| rule.is_its_zip(paths::inside(&into, &file.rel).unwrap_or(&file.rel));
            if rules.iter().any(packed_into) && !by_hand.contains_key(file.rel.as_str()) {
                continue;
            }
            let trash = rule.is_some_and(|rule| rules[rule].trash);
            if let Some(leader) = self.together.leader(&file.rel)
                && (!trash || by_hand.contains_key(leader.as_str()))
            {
                if thrown.get(leader) == Some(&true) && !by_hand.contains_key(leader.as_str()) {
                    self.unmatched.push(file.rel);
                    continue;
                }
                if rule.is_some() {
                    with_rule.insert(file.rel.clone());
                }
                self.following.push((file, leader.clone()));
                continue;
            }
            let folder = by_hand.get(file.rel.as_str());
            // Left alone: no rule below gets it. A folder that someone chose still counts.
            if let Some(left) = rule.filter(|rule| folder.is_none() && rules[*rule].leaves()) {
                // Only files that were asked about are worth a word, not all those deeper down.
                if i < asked && !self.inner.contains(&file.rel) {
                    self.skipped.push(Skipped { path: file.rel.clone(), reason: t!("a rule leaves it alone").into() });
                }
                self.left.push((file.rel, left));
                continue;
            }
            if (rule.is_some() || folder.is_some()) && self.scan.pages.contains(&file.rel) {
                self.skipped.push(Skipped { path: file.rel, reason: PAGE.into() });
                continue;
            }
            if let Some(folder) = folder {
                moved_by_hand.push((file, folder.clone(), rule.filter(|_| !trash)));
                continue;
            }
            if rule.is_some_and(|rule| {
                let (rule, also) = (&rules[rule], &rules[rule].also);
                let only_names = also.tags.is_empty() && also.untags.is_empty() && !converting(rule, &file);
                rule.stay && only_names && rule.has_named(&file.rel)
            }) && !request.names.contains_key(&file.rel)
            {
                continue;
            }
            let named_by = named_by(&file);
            let at_home = !named_by.is_empty() && !by_age || rule.is_some_and(|rule| named_by.contains(&rule));
            if at_home || i >= asked && !by_age && !deep {
                continue;
            }
            match rule {
                Some(rule) => wanted.push((file, rule)),
                None => self.unmatched.push(file.rel),
            }
        }

        // What belongs with a file that is still open waits with it.
        let open: HashSet<String> = self.pending.iter().cloned().collect();
        let waiting = self.following.extract_if(.., |(_, leader)| open.contains(leader));
        self.pending.extend(waiting.map(|(file, _)| file.rel));
        self.pending.sort();

        let no_rule: HashSet<String> = self.unmatched.iter().cloned().collect();
        for (file, leader) in self.following.extract_if(.., |(_, leader)| no_rule.contains(leader)) {
            if with_rule.contains(&file.rel) {
                let reason = t!("it stays with {file}, which no rule wants", file = paths::name(&leader));
                self.skipped.push(Skipped { path: file.rel, reason });
            } else {
                self.unmatched.push(file.rel);
            }
        }
        self.unmatched.sort();

        let needs_date = |rule: usize| rules[rule].needs_date();
        let dated: Vec<&FoundFile> = wanted
            .iter()
            .map(|(file, rule)| (file, Some(*rule)))
            .chain(moved_by_hand.iter().map(|(file, _, rule)| (file, *rule)))
            .filter(|(_, rule)| rule.is_some_and(needs_date))
            .map(|(file, _)| file)
            .collect();
        let found = names::dates_of(&dated, &sorta.details, job)?;
        let dates: HashMap<String, Date> = dated.iter().map(|file| file.rel.clone()).zip(found).collect();
        let date_of = |file: &FoundFile| dates.get(&file.rel).copied().unwrap_or_default();

        // Files that have to stay because a folder of their rule can't be used.
        let mut stay = HashSet::new();
        let mut candidates = Vec::new();
        for (file, folder, rule) in moved_by_hand {
            let destination = paths::join(Some(folder.as_str()).filter(|f| !f.is_empty()), paths::name(&file.rel));
            if paths::collision_key(&destination) == paths::collision_key(&file.rel) {
                continue;
            }
            match rule.map_or(Ok(None), |rule| self.copy_folder(sorta, &self.config.rules[rule], date_of(&file))) {
                Ok(copy) => self.copies.extend(copy.map(|copy| (file.rel.clone(), copy))),
                Err(reason) => {
                    self.skipped.push(Skipped { path: file.rel.clone(), reason });
                    stay.insert(file.rel);
                    continue;
                }
            }
            candidates.push(Candidate {
                file,
                destination,
                kind: Kind::Move,
                reason: t!("You chose this folder").into(),
                group_id: String::new(),
                rule,
                with: String::new(),
                convert: None,
            });
        }
        let mut trashed = BTreeSet::new();
        for (mut file, index) in wanted {
            let rule = &self.config.rules[index];
            let group = copies.group(&file.rel, rule.subfolders).filter(|_| rule.only_if.extra_copy);
            if let Some(group) = group {
                if thrown.contains_key(&group.keeper) {
                    let reason = t!("{file}, which has the same content, goes to the Trash", file = group.keeper);
                    self.skipped.push(Skipped { path: file.rel.clone(), reason });
                    stay.insert(file.rel);
                    continue;
                }
                if copies.is_optional(&file.rel, rule.subfolders) {
                    self.optional.insert(file.rel.clone());
                }
                // It is compared with the one that stays once more before it goes.
                file.fingerprint = group.fingerprints[&file.rel].clone();
                if !self.groups.iter().any(|known| known.id == group.id) {
                    self.groups.push(group.clone());
                }
            }
            let group_id = group.map(|group| group.id.clone()).unwrap_or_default();
            let name = paths::name(&file.rel);
            let date = date_of(&file);
            let placed = if rule.trash {
                Ok((
                    trash::plan_path(&file.rel, &mut trashed),
                    Kind::Trash,
                    t!("Matches your {folder} rule", folder = tr(TRASH)),
                ))
            } else if rule.compress {
                let folder = if rule.has_dates() { rule.folder_on(date) } else { rule.folder.clone() };
                let folder = rule_folder(&folder)?;
                let template = crate::actions::zip_of(&rule.folder);
                let into = paths::on_disk(&self.root.path, &self.into);
                let zip = crate::actions::zip_of(&folder);
                let allowed = crate::places::refused_folder(Some(&into), &zip).map_or(Ok(()), Err);
                allowed.and_then(|()| self.zip_for(sorta, &template, &zip)).map(|zip| {
                    self.zips.insert(file.rel.clone(), zip.trim_end_matches('/').to_owned());
                    let reason = t!("Matches your {folder} rule", folder = folder);
                    (trash::plan_path(&file.rel, &mut trashed), Kind::Trash, reason)
                })
            } else if rule.stay {
                let named = rule.names.changes_nothing() || rule.has_named(&file.rel);
                if named && !request.names.contains_key(&file.rel) && !converting(rule, &file) {
                    Ok((file.rel.clone(), Kind::Tag, t!("Matches a rule for tags").to_owned()))
                } else {
                    // It gets its new name later. Without one it is taken out again.
                    Ok((file.rel.clone(), Kind::Rename, t!("Matches a rule for names").to_owned()))
                }
            } else {
                rule_folder(&rule.folder)?;
                let folder = if rule.has_dates() { rule.folder_on(date) } else { rule.folder.clone() };
                let folder = rule_folder(&folder)?;
                self.folder_for(sorta, &rule.folder, &folder).map(|place| {
                    let destination = if place.is_empty() {
                        name.to_owned()
                    } else {
                        format!("{}/{name}", place.trim_end_matches('/'))
                    };
                    (destination, Kind::Move, t!("Matches your {folder} rule", folder = folder))
                })
            };
            // On most disks `images` and `Images` are the same folder, and on others one of them is enough.
            let there = matches!(&placed, Ok((destination, Kind::Move, _))
                if paths::collision_key(destination) == paths::collision_key(&file.rel));
            let mut placed = placed;
            let tagging = changes_tags(&file.path, &rule.also);
            if there && !tagging && !converting(rule, &file) {
                continue;
            }
            if let Ok((destination, kind, reason)) = &mut placed {
                if there {
                    // A picture to convert gets its new ending later, and keeps the rule's reason.
                    if !converting(rule, &file) {
                        (*destination, *kind) = (file.rel.clone(), Kind::Tag);
                        *reason = t!("Matches a rule for tags").to_owned();
                    } else {
                        destination.clone_from(&file.rel);
                    }
                } else if *kind == Kind::Tag && !tagging && !converting(rule, &file) {
                    continue;
                }
            }
            let placed = placed.and_then(|placed| {
                let copy = self.copy_folder(sorta, rule, date)?;
                if placed.1 == Kind::Trash
                    && let Some(folder) = &copy
                    && paths::collision_key(folder)
                        == paths::collision_key(paths::parent(&file.rel).unwrap_or_default())
                {
                    return Err(t!("the copy needs a different folder").into());
                }
                Ok((placed, copy))
            });
            match placed {
                Ok(((destination, kind, reason), copy)) => {
                    self.copies.extend(copy.map(|copy| (file.rel.clone(), copy)));
                    candidates.push(Candidate {
                        file,
                        destination,
                        kind,
                        reason,
                        group_id,
                        rule: Some(index),
                        with: String::new(),
                        convert: None,
                    });
                }
                Err(reason) => {
                    self.skipped.push(Skipped { path: file.rel.clone(), reason });
                    stay.insert(file.rel);
                }
            }
        }
        for (file, _) in self.following.extract_if(.., |(_, leader)| stay.contains(leader)) {
            let reason = t!("a file that belongs with it can't move").to_owned();
            self.skipped.push(Skipped { path: file.rel, reason });
        }
        Ok(candidates)
    }

    /// The start of a destination for a folder of a rule, from the root of the plan or in full. `template` is
    /// the folder before dates were put into it. Fails with the reason for the file to stay.
    pub(crate) fn folder_for(
        &self,
        sorta: &Sorta,
        template: &str,
        folder: &str,
    ) -> std::result::Result<String, String> {
        let into = Some(self.into.as_str()).filter(|into| !into.is_empty());
        if !crate::is_elsewhere(folder) {
            return Ok(paths::join(into, folder));
        }
        let sorted = into.map_or_else(|| self.root.path.clone(), |into| paths::on_disk(&self.root.path, into));
        let found = elsewhere::find(&sorted, &sorta.data_dir, template, folder)?;
        Ok(match found {
            full if crate::is_elsewhere(&full) => full,
            // It is inside after all.
            found if found.is_empty() => into.unwrap_or_default().to_owned(),
            found => paths::join(into, &found),
        })
    }

    /// The same for a zip. It is a file, so what has to be there is the folder that it goes into.
    fn zip_for(&self, sorta: &Sorta, template: &str, zip: &str) -> std::result::Result<String, String> {
        match (template.rsplit_once('/'), zip.rsplit_once('/')) {
            (Some((template, _)), Some((folder, name))) if crate::is_elsewhere(zip) => {
                let top = |folder: &str| if folder.is_empty() { "/".to_owned() } else { folder.to_owned() };
                let folder = self.folder_for(sorta, &top(template), &top(folder))?;
                Ok(match folder.trim_end_matches('/') {
                    "" if folder.is_empty() => name.to_owned(),
                    folder => format!("{folder}/{name}"),
                })
            }
            _ => self.folder_for(sorta, template, zip),
        }
    }

    fn copy_folder(&self, sorta: &Sorta, rule: &Rule, date: Date) -> std::result::Result<Option<String>, String> {
        let Some(template) = &rule.also.copy_to else { return Ok(None) };
        let folder = rule.copy_folder_on(date).unwrap_or_default();
        let folder = rule_folder(&folder).map_err(|e| e.message)?;
        let into = paths::on_disk(&self.root.path, &self.into);
        if let Some(reason) = crate::places::refused_folder(Some(&into), &folder) {
            return Err(reason);
        }
        self.folder_for(sorta, template, &folder).map(Some)
    }

    /// Gives files the names that their rules want. A file that can't have one still moves.
    /// `typed` has the names that someone wrote themselves, by path.
    pub fn name_candidates(
        &mut self,
        candidates: &mut Vec<Candidate>,
        typed: &BTreeMap<String, String>,
        cache: &Cache,
        job: &Job,
    ) -> Result<()> {
        let mut refused = HashSet::new();
        let mut wanted: HashSet<String> =
            candidates.iter().map(|item| paths::collision_key(&item.destination)).collect();
        for (index, rule) in self.config.rules.iter().enumerate() {
            if rule.trash || rule.compress || rule.names.changes_nothing() && typed.is_empty() {
                continue;
            }
            let chosen: Vec<usize> = (0..candidates.len()).filter(|i| candidates[*i].rule == Some(index)).collect();
            let wishes: Vec<_> = chosen
                .iter()
                .map(|i| &candidates[*i])
                .map(|item| Wish { file: &item.file, folder: paths::parent(&item.destination) })
                .collect();
            let names = name_files(&self.root.path, &rule.names, &wishes, typed, cache, job)?;
            for (i, name) in chosen.into_iter().zip(names) {
                match name {
                    Some(Ok(name)) => {
                        let item = &candidates[i];
                        let destination = paths::join(paths::parent(&item.destination), &name);
                        let (old, ending) = paths::split_extension(paths::name(&item.file.rel));
                        let stem = name.strip_suffix(ending).unwrap_or(&name);
                        let taken = |key: &String| {
                            wanted.contains(key) || self.root.path.join(&destination).symlink_metadata().is_ok()
                        };
                        // `thesis final` stays that, and doesn't turn into `thesis 2`.
                        if !(names::drops_a_version(old, stem) && taken(&paths::collision_key(&destination))) {
                            wanted.insert(paths::collision_key(&destination));
                            candidates[i].destination = destination;
                        }
                    }
                    // A file that moves does so without the new name. One that doesn't has nothing else to do.
                    Some(Err(reason))
                        if candidates[i].kind == Kind::Rename || typed.contains_key(&candidates[i].file.rel) =>
                    {
                        let path = candidates[i].file.rel.clone();
                        refused.insert(path.clone());
                        self.skipped.push(Skipped { path, reason });
                    }
                    _ => {}
                }
            }
        }
        candidates.retain(|item| !refused.contains(&item.file.rel));
        let format_of = |rule: usize| self.config.rules[rule].also.convert;
        crate::actions::convert::plan(candidates, format_of, &mut self.skipped);
        // A new name that is the old one is no change, unless there is a tag to add.
        let rules = &self.config.rules;
        candidates.retain_mut(|item| {
            if item.kind != Kind::Rename || item.destination != item.file.rel || item.convert.is_some() {
                return true;
            }
            item.kind = Kind::Tag;
            item.rule.is_some_and(|rule| changes_tags(&item.file.path, &rules[rule].also))
        });
        Ok(())
    }

    pub fn add(&mut self, mut candidates: Vec<Candidate>, job: &Job) -> Result<()> {
        follow(&self.root.path, &mut candidates, std::mem::take(&mut self.following));
        // Rules only say which folder, so a taken name must not keep a file out of it.
        if self.mode == Mode::Sort {
            number_taken(&self.root.path, &mut candidates, job)?;
        }
        // What a rule does besides moving is for the file it chose, not for those that only go along.
        let also: HashMap<String, Extras> = candidates
            .iter()
            .filter(|item| item.with.is_empty())
            .filter_map(|item| Some((item.file.rel.clone(), self.config.rules[item.rule?].also.clone())))
            .filter(|(_, also)| *also != Extras::default())
            .collect();
        let (mut operations, skipped) = compile(&self.root.path, &self.id, candidates, job)?;
        self.skipped.extend(skipped);
        self.settle_folders(&mut operations, job)?;
        for op in &mut operations {
            if let Some(also) = also.get(&op.source).filter(|_| op.kind != Kind::Trash) {
                let path = paths::on_disk(&self.root.path, &op.source);
                op.tags = missing_tags(&path, &also.tags);
                op.untag = present_tags(&path, &also.untags);
            }
            // Those that go along with a file go into its zip.
            if let Some(zip) = self.zips.get(op.set(false)).filter(|_| op.kind == Kind::Trash) {
                op.zip.clone_from(zip);
                let name = paths::name(zip);
                op.reason = t!("{reason}, compressed into {zip}", reason = op.reason, zip = name);
            }
            // A file that only goes along with an optional one is optional too.
            op.optional = self.optional.contains(op.set(false));
            if let Some(folder) = self.copies.get(&op.source).filter(|_| op.with.is_empty()) {
                let kept = if op.kind == Kind::Trash { &op.source } else { &op.destination };
                let name = paths::name(kept);
                op.copy = if folder.is_empty() {
                    name.to_owned()
                } else {
                    format!("{}/{name}", folder.trim_end_matches('/'))
                };
                op.reason = t!("{reason}, with a copy", reason = op.reason);
            }
            if !op.tags.is_empty() && op.kind != Kind::Tag {
                op.reason = t!("{reason}, and gets the tag {tags}", reason = op.reason, tags = op.tags.join(", "));
            }
            if !op.untag.is_empty() {
                let tags = op.untag.join(", ");
                op.reason = t!("{reason}, and loses the tag {tags}", reason = op.reason, tags = tags);
            }
            let Some(also) = also.get(&op.source) else { continue };
            if let Some(format) = also.convert.filter(|_| !op.convert.is_empty()) {
                op.reason = t!("{reason}, converted to {format}", reason = op.reason, format = format.name());
            }
            if let Some(command) = also.run.as_ref().filter(|_| op.kind != Kind::Trash) {
                op.run.clone_from(command);
                op.reason = t!("{reason}, then your command runs", reason = op.reason);
            }
        }
        for op in operations.iter_mut().filter(|op| {
            !op.folder && (op.kind == Kind::Trash || !op.convert.is_empty()) && op.fingerprint.sha256.is_empty()
        }) {
            let path = paths::on_disk(&self.root.path, &op.source);
            op.fingerprint.sha256 = crate::hash::hash_unchanged(&path, &op.source, &op.fingerprint, u64::MAX, job)?;
        }
        self.operations = operations;
        Ok(())
    }

    /// The rules that operations are by, so that history can say which one moved a file, also after it changed.
    /// The operations point into this list instead of into all rules of the folder.
    fn written_rules(&mut self) -> Vec<String> {
        let mut used: Vec<usize> = self.operations.iter().filter_map(|op| op.rule).collect();
        used.sort_unstable();
        used.dedup();
        for op in &mut self.operations {
            op.rule = op.rule.and_then(|rule| used.binary_search(&rule).ok());
        }
        let written = |index: usize| {
            let rule = Rule { off: false, ..self.config.rules[index].clone() };
            Config { rules: vec![rule], ..Config::default() }.to_yaml()
        };
        used.into_iter().map(written).collect()
    }

    pub fn finish(mut self, sorta: &Sorta) -> Result<Plan> {
        let destination_folders = elsewhere::destination_folders(&self.operations)?;
        for group in &self.groups {
            let mut seen = HashSet::new();
            if group.fingerprints.values().any(|fp| !seen.insert((fp.device, fp.inode))) {
                self.warnings.push(format!(
                    "Duplicate group {} contains hard-linked files. Moving one link may not free disk space",
                    group.id
                ));
            }
        }
        self.warnings.sort();
        self.warnings.dedup();
        let going: HashSet<&str> = self.operations.iter().map(|op| op.source.as_str()).collect();
        let mut folder_copies = std::mem::take(&mut self.folder_copies);
        for copy in &mut folder_copies {
            copy.files.retain(|file| going.contains(file.as_str()));
        }
        folder_copies.retain(|copy| !copy.files.is_empty());
        let rules = self.written_rules();
        if sorta.open_root(&self.root.path)?.fingerprint.same_object(&self.root.fingerprint) {
            Ok(Plan {
                summary: summary(self.mode, &self.operations),
                id: self.id,
                root: self.root.text,
                mode: self.mode,
                root_fingerprint: self.root.fingerprint,
                destination_folders,
                created_at: Timestamp::now(),
                operations: self.operations,
                rules,
                skipped: self.skipped,
                unmatched: self.unmatched,
                pending: self.pending,
                warnings: self.warnings,
                duplicate_groups: self.groups,
                folder_copies,
                undo_of: None,
                into: self.into,
                dropped: false,
            })
        } else {
            Err(Error::new("stale_plan", t!("the folder was replaced while it was being read"))
                .recovery("preview_again"))
        }
    }
}

/// Such as "2 files", "1 folder" or "2 files and 1 folder".
pub fn count_items(files: usize, folders: usize) -> String {
    let word = || tn!(folders, "1 folder", "{n} folders");
    match (files, folders) {
        (_, 0) => count_files(files),
        (0, _) => word(),
        _ => t!("{files} and {folders}", files = count_files(files), folders = word()),
    }
}

/// Such as "1 file" or "1,000 files".
pub fn count_files(count: usize) -> String {
    let line = language().say_count(count, "1 file", n!("{n} files"));
    fill(line, &[("n", &number(count))])
}

pub(crate) fn summary(mode: Mode, operations: &[Operation]) -> String {
    // What happens if nobody picks anything else.
    let count = operations.iter().filter(|op| !op.optional).count();
    let folders = operations.iter().filter(|op| !op.optional && op.folder).count();
    let files = count_items(count - folders, folders);
    if count > 0 && operations.iter().all(|op| op.kind == Kind::Tag) {
        return match mode {
            Mode::Undo => t!("Take the tags off {files}", files = files),
            _ => t!("Tag {files}", files = files),
        };
    }
    match mode {
        Mode::Duplicates if operations.iter().any(|op| op.kind == Kind::Trash) => {
            t!("Move {files} to the Trash", files = files)
        }
        Mode::Sort if count > 0 && operations.iter().all(|op| op.kind == Kind::Rename) => {
            t!("Rename {files}", files = files)
        }
        Mode::Sort => t!("Move {files}", files = files),
        Mode::Rename => t!("Rename {files}", files = files),
        Mode::Duplicates => t!("Set aside {files}", files = files),
        Mode::Custom => t!("Change {files}", files = files),
        Mode::Undo => t!("Put back {files}", files = files),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn why_answers_as_sorting_does_about_ignored_paths_and_converting() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap().join("inbox");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("sub/a.png"), "a").unwrap();
        let sorta = Sorta::new(dir.path().join("data"));
        let rules = "rules:\n  - {folder: Pictures, keywords: [.png], subfolders: true, convert: jpg}";
        let config = Config::parse(rules).unwrap();
        let trial = sorta.try_rules(&root, &root.join("sub/a.png"), &config).unwrap();
        assert_eq!(trial.place.as_deref(), Some("Pictures/a.jpg"));
        let config = Config::parse(&format!("{rules}\nignore: [sub/*.png]")).unwrap();
        let trial = sorta.try_rules(&root, &root.join("sub/a.png"), &config).unwrap();
        assert_eq!(trial.ignored.as_deref(), Some("sub/*.png"));
    }
}
