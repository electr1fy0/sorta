use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use jiff::Timestamp;
use serde::Serialize;
use uuid::Uuid;

use crate::compile::{Candidate, compile};
use crate::config::{self, Config};
use crate::hash::write_atomic;
use crate::ignore::{Ignore, IgnoreRule};
use crate::names::details::Cache;
use crate::names::{self, Recipe, Wish, name_files};
use crate::platform::stat;
use crate::scan::{FoundFile, Scan, scan};
use crate::{DuplicateGroup, Error, Kind, Mode, Operation, Plan, Progress, Result, Skipped, duplicates, paths};

const MAX_CONFIG_BYTES: u64 = 1 << 20;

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
    /// File names that someone typed instead of the proposed ones, by path.
    pub names: BTreeMap<String, String>,
}

/// The rules in effect and where they came from.
#[derive(Debug, Clone, Serialize)]
pub struct ConfigDocument {
    /// `None` for the built-in rules.
    pub path: Option<PathBuf>,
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
}

/// A folder that is ready to be read.
pub(crate) struct Root {
    pub path: PathBuf,
    pub text: String,
    pub fingerprint: crate::Fingerprint,
}

impl Root {
    pub fn open(path: &Path) -> Result<Self> {
        let bad = |message: String| Error::new("invalid_root", message);
        if path.as_os_str().is_empty() {
            return Err(bad("choose a folder".into()));
        }
        let path = dunce::canonicalize(path).map_err(|e| bad(format!("{}: {e}", path.display())))?;
        let found = stat(&path).map_err(|e| Error::io(&path, &e))?;
        if !found.is_dir() {
            return Err(bad(format!("{} is not a folder", path.display())));
        }
        if path.components().any(|part| part.as_os_str().to_str().is_some_and(paths::is_reserved)) {
            return Err(Error::new("reserved_root", "this is Sorta's own folder"));
        }
        let text = path.to_str().ok_or_else(|| bad(format!("{} has an unsupported name", path.display())))?.to_owned();
        Ok(Root { path, text, fingerprint: (&found).into() })
    }
}

impl Sorta {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Sorta { data_dir: data_dir.into(), details: Arc::default() }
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

    /// The rules file that applies to every folder without its own.
    pub fn global_config_path(&self) -> PathBuf {
        self.data_dir.join("config")
    }

    /// Reads the rules that apply to a folder, or the user's own rules if there is no folder.
    pub fn config(&self, root: Option<&Path>, rules: &Rules) -> Result<ConfigDocument> {
        let read = |path: &Path| -> Result<Option<String>> {
            let failed = |e| Error::io(path, &e);
            let meta = match path.metadata() {
                Ok(meta) => meta,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(failed(e)),
            };
            if meta.len() > MAX_CONFIG_BYTES {
                return Err(Error::new("invalid_config", format!("{} is larger than 1 MB", path.display())));
            }
            std::fs::read_to_string(path).map(Some).map_err(failed)
        };
        let document = |path: Option<PathBuf>, text: String| {
            let config = Config::parse(&text).map_err(|e| match &path {
                Some(path) => Error::new("invalid_config", format!("{}: {e}", path.display())),
                None => e,
            })?;
            Ok(ConfigDocument { path, text, warnings: config.warnings.clone(), config })
        };
        match rules {
            Rules::Text(text) => return document(None, text.clone()),
            Rules::File(path) => {
                let text = read(path)?
                    .ok_or_else(|| Error::new("config_not_found", format!("{} does not exist", path.display())))?;
                return document(Some(path.clone()), text);
            }
            Rules::Automatic => {}
        }
        let own = root.map(|root| root.join(".sorta").join("config"));
        for path in own.into_iter().chain([self.global_config_path()]) {
            if let Some(text) = read(&path)? {
                return document(Some(path), text);
            }
        }
        document(None, config::DEFAULT.to_owned())
    }

    /// Checks the text, then replaces the file in one step.
    pub fn save_config(&self, path: &Path, text: &str) -> Result<ConfigDocument> {
        let config = Config::parse(text)?;
        write_atomic(path, text.as_bytes()).map_err(|e| Error::io(path, &e))?;
        Ok(ConfigDocument {
            path: Some(path.to_owned()),
            text: text.to_owned(),
            warnings: config.warnings.clone(),
            config,
        })
    }

    /// Writes changed rules, to the user's own rules if the document is the built-in one. If the old
    /// file has comments that this would lose, it is kept next to the new one.
    pub fn save_rules(&self, document: &ConfigDocument, config: &Config) -> Result<ConfigDocument> {
        let path = document.path.clone().unwrap_or_else(|| self.global_config_path());
        if document.path.is_some() && config::has_extras(&document.text) {
            let backup = path.with_extension("backup");
            write_atomic(&backup, document.text.as_bytes()).map_err(|e| Error::io(&backup, &e))?;
        }
        self.save_config(&path, &config.to_yaml())
    }

    /// Why Sorta leaves a path alone, if a rule says so.
    pub fn explain_ignore(&self, root: &Path, rel: &str, rules: &Rules) -> Result<Option<IgnoreRule>> {
        let root = Root::open(root)?;
        let ignore = self.ignore(&root, &self.config(Some(&root.path), rules)?.config)?;
        let is_dir = stat(&paths::on_disk(&root.path, rel)).is_ok_and(|stat| stat.is_dir());
        // A file is also ignored when a folder above it is.
        Ok(paths::ancestors(rel).find_map(|path| ignore.explain(path, is_dir || path != rel).cloned()))
    }

    /// Proposes moving files into folders by rule.
    pub fn plan_sort(&self, request: &Request, job: &Job) -> Result<Plan> {
        let mut draft = Draft::new(self, request, Mode::Sort, job)?;
        let mut candidates = draft.sort_candidates()?;
        draft.name_candidates(&mut candidates, &self.details, job)?;
        draft.add(candidates, job)?;
        draft.finish()
    }

    /// Proposes new names for files, which stay in their folders.
    pub fn plan_rename(&self, request: &Request, recipe: &Recipe, job: &Job) -> Result<Plan> {
        let mut draft = Draft::new(self, request, Mode::Rename, job)?;
        let files = std::mem::take(&mut draft.scan.files);
        let wishes: Vec<_> = files.iter().map(|file| Wish { file, folder: paths::parent(&file.rel) }).collect();
        let names = name_files(&draft.root.path, recipe, &wishes, &request.names, &self.details, job)?;
        let mut candidates = Vec::new();
        for (file, name) in files.iter().zip(names) {
            match name {
                Some(Ok(name)) if name != paths::name(&file.rel) => candidates.push(Candidate {
                    file: file.clone(),
                    destination: paths::join(paths::parent(&file.rel), &name),
                    kind: Kind::Rename,
                    reason: String::new(),
                    group_id: String::new(),
                }),
                Some(Err(reason)) => draft.skipped.push(Skipped { path: file.rel.clone(), reason }),
                _ => {}
            }
        }
        draft.add(candidates, job)?;
        draft.finish()
    }

    /// The name that a recipe gives one file once it is in `folder`, or `None` if it can't name it.
    pub fn example(&self, root: &Path, rel: &str, folder: &str, recipe: &Recipe) -> Result<Option<String>> {
        let root = Root::open(root)?;
        paths::validate(rel)?;
        let path = paths::on_disk(&root.path, rel);
        let found = stat(&path).map_err(|e| Error::io(&path, &e))?;
        let file = FoundFile { rel: rel.to_owned(), path, fingerprint: (&found).into() };
        let wish = Wish { file: &file, folder: Some(folder) };
        let names = name_files(&root.path, recipe, &[wish], &BTreeMap::new(), &self.details, &Job::default())?;
        Ok(names.into_iter().flatten().next().and_then(|name| name.ok()))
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
            if destination == *from {
                continue;
            }
            let Some(file) = files.get(from.as_str()) else {
                if !draft.skipped.iter().any(|skipped| skipped.path == *from) {
                    let reason = "not a file here, or your rules say to leave it alone".into();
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
            });
        }
        draft.add(candidates, job)?;
        draft.finish()
    }

    /// Proposes setting aside all but one of each set of identical files.
    pub fn plan_duplicates(&self, request: &Request, job: &Job) -> Result<Plan> {
        let mut draft = Draft::new(self, request, Mode::Duplicates, job)?;
        let cache = self.data_dir.join("cache");
        let found = duplicates::find(&draft.root.path, &draft.scan.files, &request.keepers, &cache, job)?;
        draft.warnings.extend(found.warnings);
        draft.groups = found.groups;
        draft.add(found.candidates, job)?;
        draft.finish()
    }

    /// The largest files in a folder, biggest first.
    pub fn largest(&self, request: &Request, count: usize, job: &Job) -> Result<Vec<(String, u64)>> {
        let draft = Draft::new(self, request, Mode::Sort, job)?;
        let mut files: Vec<_> = draft.scan.files.into_iter().map(|file| (file.rel, file.fingerprint.size)).collect();
        files.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        files.truncate(count);
        Ok(files)
    }

    fn ignore(&self, root: &Root, config: &Config) -> Result<Ignore> {
        Ignore::load(&root.path, &config.ignore, &self.data_dir)
    }
}

/// Checks a folder name from a rule.
pub(crate) fn rule_folder(folder: &str) -> Result<String> {
    let clean = paths::clean(folder);
    let safe = paths::validate(&clean).is_ok() && !paths::is_reserved(&clean);
    safe.then_some(clean).ok_or_else(|| {
        Error::new("invalid_rule_folder", format!("a rule points to {folder:?}, which is not a folder inside this one"))
    })
}

/// A plan being made.
pub(crate) struct Draft {
    pub id: String,
    pub mode: Mode,
    pub root: Root,
    pub config: Config,
    pub scan: Scan,
    pub operations: Vec<Operation>,
    pub groups: Vec<DuplicateGroup>,
    pub skipped: Vec<Skipped>,
    pub unmatched: Vec<String>,
    pub warnings: Vec<String>,
}

impl Draft {
    pub fn new(sorta: &Sorta, request: &Request, mode: Mode, job: &Job) -> Result<Self> {
        let root = Root::open(&request.root)?;
        let document = sorta.config(Some(&root.path), &request.rules)?;
        let ignore = sorta.ignore(&root, &document.config)?;
        let mut scan = scan(&root.path, request.max_depth, &ignore, job)?;
        Ok(Draft {
            id: Uuid::new_v4().to_string(),
            mode,
            root,
            config: document.config,
            operations: Vec::new(),
            groups: Vec::new(),
            skipped: std::mem::take(&mut scan.skipped),
            unmatched: Vec::new(),
            warnings: document.warnings,
            scan,
        })
    }

    /// Where the rules want each file. Files that no rule wants go into `unmatched`.
    pub fn sort_candidates(&mut self) -> Result<Vec<Candidate>> {
        let mut candidates = Vec::new();
        // A file that a rule named may not have the words of that rule in its name any more.
        let rules = self.config.rules.iter();
        let at_home: Vec<_> = rules.filter_map(|rule| Some((paths::clean(&rule.folder), rule.names.made()?))).collect();
        for file in &self.scan.files {
            let name = paths::name(&file.rel);
            if at_home
                .iter()
                .any(|(folder, made)| paths::parent(&file.rel) == Some(folder) && made.is_match(names::split(name).0))
            {
                continue;
            }
            let Some(rule) = self.config.rule_for(name) else {
                self.unmatched.push(file.rel.clone());
                continue;
            };
            let folder = rule_folder(&rule.folder)?;
            let destination = format!("{folder}/{name}");
            if destination != file.rel {
                candidates.push(Candidate {
                    file: file.clone(),
                    destination,
                    kind: Kind::Move,
                    reason: format!("Matches your {folder} rule"),
                    group_id: String::new(),
                });
            }
        }
        Ok(candidates)
    }

    /// Gives files the names that their rules want. A file that can't have one still moves.
    pub fn name_candidates(&self, candidates: &mut [Candidate], cache: &Cache, job: &Job) -> Result<()> {
        for rule in self.config.rules.iter().filter(|rule| !rule.names.changes_nothing()) {
            let wanted = |item: &Candidate| {
                self.config.rule_for(paths::name(&item.file.rel)).is_some_and(|other| std::ptr::eq(other, rule))
            };
            let chosen: Vec<usize> = (0..candidates.len()).filter(|i| wanted(&candidates[*i])).collect();
            let wishes: Vec<_> = chosen
                .iter()
                .map(|i| &candidates[*i])
                .map(|item| Wish { file: &item.file, folder: paths::parent(&item.destination) })
                .collect();
            let names = name_files(&self.root.path, &rule.names, &wishes, &BTreeMap::new(), cache, job)?;
            for (i, name) in chosen.into_iter().zip(names) {
                if let Some(Ok(name)) = name {
                    let destination = paths::join(paths::parent(&candidates[i].destination), &name);
                    candidates[i].destination = destination;
                }
            }
        }
        Ok(())
    }

    pub fn add(&mut self, candidates: Vec<Candidate>, job: &Job) -> Result<()> {
        let (operations, skipped) = compile(&self.root.path, &self.id, candidates, job)?;
        self.operations = operations;
        self.skipped.extend(skipped);
        Ok(())
    }

    pub fn finish(mut self) -> Result<Plan> {
        self.warnings.sort();
        self.warnings.dedup();
        if Root::open(&self.root.path)?.fingerprint.same_object(&self.root.fingerprint) {
            Ok(Plan {
                summary: summary(self.mode, self.operations.len()),
                id: self.id,
                root: self.root.text,
                mode: self.mode,
                root_fingerprint: self.root.fingerprint,
                created_at: Timestamp::now(),
                operations: self.operations,
                skipped: self.skipped,
                unmatched: self.unmatched,
                warnings: self.warnings,
                duplicate_groups: self.groups,
                undo_of: None,
            })
        } else {
            Err(Error::new("stale_plan", "the folder was replaced while it was being read").recovery("preview_again"))
        }
    }
}

pub(crate) fn summary(mode: Mode, count: usize) -> String {
    let files = if count == 1 { "1 file".to_owned() } else { format!("{count} files") };
    match mode {
        Mode::Sort => format!("Move {files}"),
        Mode::Rename => format!("Rename {files}"),
        Mode::Duplicates => format!("Set aside {files}"),
        Mode::Custom => format!("Change {files}"),
        Mode::Undo => format!("Put back {files}"),
    }
}
