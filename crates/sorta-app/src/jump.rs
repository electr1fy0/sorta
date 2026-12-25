//! The ⌘K bar: type what to do, see the files, press Return. It happens once, and no rule is saved.
//!
//! It works on every folder of the sidebar, unless the words name the ones to look in. Over the window and from any
//! other app it is the same bar.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rune::{TextEdit, Tx};
use sorta_core::config::Rule;
use sorta_core::{Job, Kind as Change, Operation, Plan, Request, Rules, own, t};

use crate::all;
use crate::builder::RuleEditor;
use crate::finished::{Finished, Stayed};
use crate::lesson::Task;
use crate::parts::Picked;
use crate::rows::{count_items, file_name};
use crate::sentence::{self, Part, Place, Reading};
use crate::state::{App, Page, sentence as sentence_of};
use crate::typed::folders_of;

/// What the typed words say.
#[derive(Debug, Clone, Default)]
pub struct Understood {
    /// The words that mean something, which light up.
    pub known: Vec<Range<usize>>,
    /// Only once every word is understood and they say which files and what happens to them. Anything less could
    /// move files that nobody meant.
    pub rule: Option<Rule>,
    /// The words say which files and nothing about them yet, so `rule` only finds them.
    pub finds: bool,
    /// What is still in the way.
    pub why_not: Option<String>,
    /// Only the word at the end isn't understood, which may not be finished yet.
    pub typing: bool,
    /// The folders to look in, by their number among the spots. Without any, it is all of them.
    pub places: Vec<usize>,
    /// What each part of the words became.
    pub parts: Vec<Part>,
}

/// A folder that nobody has, so that no file counts as being there already.
const NOWHERE: &str = "Sorta \u{2063}found";

/// A folder that the words can name.
#[derive(Debug, Clone)]
pub struct Spot {
    pub path: PathBuf,
    /// The folder of the sidebar that it is in, if it isn't one itself.
    pub inside: Option<PathBuf>,
}

/// The folders that the words can name, and what each can be called.
#[derive(Debug, Clone, Default)]
pub struct Spots {
    pub all: Vec<Spot>,
    places: Vec<Place>,
}

impl Spots {
    /// The folders of the sidebar, and those right inside them.
    pub fn of(roots: &[PathBuf]) -> Self {
        let mut spots = Spots::default();
        for path in roots {
            let names = vec![name_of(path), longer_name(path), written(path), path.to_string_lossy().into_owned()];
            spots.all.push(Spot { path: path.clone(), inside: None });
            spots.places.push(Place { names, saved: true });
        }
        let saved: Vec<String> = roots.iter().map(|path| name_of(path).to_lowercase()).collect();
        for root in roots {
            for name in folders_of(root, std::iter::empty()) {
                let path = root.join(&name);
                if roots.contains(&path) {
                    continue;
                }
                let mut names = vec![longer_name(&path), written(&path), path.to_string_lossy().into_owned()];
                // A folder of the sidebar is meant by its name first.
                if !saved.contains(&name.to_lowercase()) {
                    names.push(name);
                }
                spots.all.push(Spot { path, inside: Some(root.clone()) });
                spots.places.push(Place { names, saved: false });
            }
        }
        spots
    }

    pub fn of_path(&self, path: &Path) -> Option<usize> {
        self.all.iter().position(|spot| spot.path == path)
    }

    pub fn saved(&self) -> impl Iterator<Item = usize> {
        self.all.iter().enumerate().filter(|(_, spot)| spot.inside.is_none()).map(|(at, _)| at)
    }

    /// The folder of the sidebar that these words name, such as `Work` or `work/2025`, and what comes after it.
    fn saved_called<'a>(&self, words: &'a str) -> Option<(&Path, &'a str)> {
        let words = words.trim_end_matches(['/', '\\']);
        let (name, rest) = words.split_once(['/', '\\']).unwrap_or((words, ""));
        let found = sentence::place_called(name, &self.places)?;
        let [at] = found.as_slice() else { return None };
        Some((&self.all[*at].path, rest))
    }

    /// Where files go that are sorted to `folder`, which was said with these folders to look in.
    fn destination(&self, folder: &str, places: &[usize], inside: &[usize]) -> String {
        if sorta_core::is_elsewhere(folder) {
            return folder.to_owned();
        }
        let full = |path: &Path, rest: &str| {
            let path = if rest.is_empty() { path.to_path_buf() } else { path.join(rest) };
            path.to_string_lossy().into_owned()
        };
        if let [at] = inside {
            return full(&self.all[*at].path, folder);
        }
        if let [at] = places {
            let spot = &self.all[*at];
            // What is there already is meant before a folder of the same name elsewhere.
            if spot.path.join(folder).is_dir() {
                return folder.to_owned();
            }
            if let Some(beside) = spot.inside.as_ref().map(|root| root.join(folder)).filter(|path| path.is_dir()) {
                return full(&beside, "");
            }
        }
        match self.saved_called(folder) {
            Some((path, rest)) => full(path, rest),
            None => folder.to_owned(),
        }
    }
}

pub fn name_of(path: &Path) -> String {
    file_name(&path.to_string_lossy()).to_owned()
}

/// Its name with that of the folder that it is in, which tells two of the same name apart.
fn longer_name(path: &Path) -> String {
    match path.parent().and_then(Path::file_name) {
        Some(parent) => format!("{}/{}", parent.to_string_lossy(), name_of(path)),
        None => name_of(path),
    }
}

/// As people write it, with `~`.
fn written(path: &Path) -> String {
    sorta_core::shown(&path.to_string_lossy())
}

/// What typed words say, in the bar and in the rule builder alike.
pub struct Meant {
    pub reading: Reading,
    /// The folders to look in, by their number among the spots. Without any, it is all of them.
    pub places: Vec<usize>,
}

/// Reads what was typed. With `names`, words that mean nothing else are looked for in the names of files.
/// `here` is the folder that is meant when the words name none.
pub fn meant(
    text: &str,
    spots: &Spots,
    folders: &[String],
    here: Option<usize>,
    names: impl Fn(&Reading) -> bool,
) -> Meant {
    let mut reading = sentence::read_with(text, &spots.places);
    if names(&reading) {
        reading.look_in_names(text);
    }
    reading.spell(folders);
    let mut places = reading.places.clone();
    if !reading.not_places.is_empty() {
        if places.is_empty() {
            places = spots.saved().collect();
        }
        places.retain(|at| !reading.not_places.contains(at));
    }
    places.sort_unstable();
    places.dedup();
    let near: Vec<usize> = here.filter(|_| reading.places.is_empty()).into_iter().collect();
    let near = if near.is_empty() { &reading.places } else { &near };
    for target in [&mut reading.said.folder, &mut reading.said.copy_to].into_iter().flatten() {
        *target = spots.destination(target, near, &reading.inside);
    }
    Meant { reading, places }
}

fn understand(text: &str, spots: &Spots, folders: &[String]) -> Understood {
    let Meant { reading, places } = meant(text, spots, folders, None, |_| true);
    // The word that is still being typed isn't a mistake yet.
    let lost = reading.unknown.iter().find(|range| range.end < text.len()).or_else(|| reading.unknown.first());
    let says_nothing = !reading.asks() && !reading.said.acts();
    let typing = lost.map_or(says_nothing, |range| range.end == text.len());
    let why_not = match &reading.no_place {
        Some(name) => Some(t!("There is no folder \u{201c}{name}\u{201d} to look in", name = name)),
        None => lost.map(|range| {
            let words = text.get(range.clone()).unwrap_or_default();
            t!("Sorta doesn't understand \u{201c}{words}\u{201d}", words = words)
        }),
    };
    let known = reading.lit.clone();
    let parts = reading.parts.clone();
    let mut read = Understood { known, why_not, typing, places, parts, ..Understood::default() };
    if !reading.unknown.is_empty() {
        return read;
    }
    if read.places.is_empty() && !reading.not_places.is_empty() {
        read.why_not = Some(t!("no folder is left to look in").to_owned());
        return read;
    }
    let mut editor = RuleEditor::of_said(&reading.said);
    let first = read.places.first().copied().unwrap_or_default();
    editor.root = spots.all.get(first).map(|spot| spot.path.clone()).unwrap_or_default();
    read.finds = reading.asks() && !reading.said.acts();
    if read.finds {
        // A rule has to say where files go. Nothing goes there: Return and the button stay off.
        editor.folder = TextEdit::new(NOWHERE);
    }
    let rule = match editor.refused() {
        Some(why) => Err(why),
        None if !reading.asks() => Err(t!("say which files it is for").to_owned()),
        None if !read.finds && !reading.said.acts() => Err(t!("add what happens to these files").to_owned()),
        None => editor.rule(false).map_err(|e| sentence_of(&e)),
    };
    match rule {
        Ok(rule) => read.rule = Some(rule),
        Err(why) => read.why_not = Some(why),
    }
    read
}

#[derive(Default)]
pub struct Jump {
    pub open: bool,
    /// It has a window of its own, and Sorta's may be closed.
    pub window: bool,
    pub query: TextEdit,
    pub read: Understood,
    /// The folders that the words are about: the ones they name, or every folder of the sidebar.
    pub roots: Vec<PathBuf>,
    pub spots: Spots,
    /// The folders that a name in the words can mean.
    pub folders: Vec<String>,
    /// The part of the words that is being changed.
    pub picked_part: Picked,
    /// What would happen, one for each folder that could be looked at.
    pub plans: Vec<Plan>,
    /// The bar's own window waits for the files to arrive.
    sent: bool,
    /// What they did, and the changes that Undo takes back. It is all the window shows then.
    pub done: Option<(String, Vec<String>)>,
    /// Why there is nothing to show.
    pub stuck: Option<String>,
    /// Files that were left out, and extra copies that were taken in, which are left out until then.
    unticked: HashSet<(usize, String)>,
    ticked: HashSet<(usize, String)>,
    /// The plan for what was last typed is still on its way.
    pub working: bool,
    /// Return was pressed, so what is in the way is said even while a word may not be finished.
    asked: bool,
    /// Stops the work on `plan` when something else was typed.
    search: Arc<AtomicBool>,
}

impl Jump {
    /// Whether a file of the `at`th plan stays.
    pub fn is_out(&self, at: usize, op: &Operation) -> bool {
        let file = (at, op.set(false).to_owned());
        if op.optional { !self.ticked.contains(&file) } else { self.unticked.contains(&file) }
    }

    fn operations(&self) -> impl Iterator<Item = (usize, &Operation)> {
        self.plans.iter().enumerate().flat_map(|(at, plan)| plan.operations.iter().map(move |op| (at, op)))
    }

    /// The changes that Return would make.
    fn changes(&self) -> impl Iterator<Item = &Operation> {
        let all = self.operations().filter(|_| !self.read.finds);
        all.filter(|(at, op)| !self.is_out(*at, op)).map(|(_, op)| op)
    }

    /// How many files the words found, while they don't say what to do with them.
    pub fn found(&self) -> Option<usize> {
        Some(self.operations().count()).filter(|count| *count > 0 && self.read.finds)
    }

    pub fn ready(&self) -> usize {
        self.changes().count()
    }

    /// What Return does, once there is something for it to do.
    pub fn label(&self) -> Option<String> {
        let kind = self.changes().next()?.kind;
        let folders = self.changes().filter(|op| op.folder).count();
        let count = count_items(self.ready() - folders, folders);
        Some(match kind {
            Change::Tag => t!("Tag {files}", files = count),
            Change::Trash => t!("Move {files} to Trash", files = count),
            Change::Rename => t!("Rename {files}", files = count),
            _ => t!("Move {files}", files = count),
        })
    }

    /// The only folder with files in the list, which is where a rule for them would go.
    pub fn one_folder(&self) -> Option<&Path> {
        if let [root] = self.roots.as_slice() {
            return Some(root);
        }
        let mut with = self.plans.iter().filter(|plan| !plan.operations.is_empty());
        let (only, None) = (with.next()?, with.next()) else { return None };
        Some(Path::new(&only.root))
    }

    /// The folder that a rule with these words would be for. Rules belong to the folders of the sidebar.
    pub fn rule_folder(&self) -> Option<&Path> {
        let folder = self.one_folder()?;
        let real = |path: &Path| dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let own = real(folder);
        let mut saved = self.spots.all.iter().filter(|spot| spot.inside.is_none());
        saved.find(|spot| real(&spot.path) == own).map(|spot| spot.path.as_path())
    }

    /// The folders that it looks in, in a few words.
    pub fn place(&self) -> String {
        match self.roots.as_slice() {
            roots if roots.len() < 4 && !self.read.places.is_empty() || roots.len() == 1 => {
                roots.iter().map(|root| name_of(root)).collect::<Vec<_>>().join(", ")
            }
            _ => t!("All folders").to_owned(),
        }
    }
}

impl App {
    /// Whether the bar has somewhere to work, and nothing in the way.
    pub fn can_jump(&self) -> bool {
        let busy = self.is_applying() || self.is_building() || self.look.is_some();
        // What is shown there is the past.
        let busy = busy || self.looking_back().is_some();
        let setting_up = matches!(self.page, Page::Setup(_)) || self.lesson.is_some();
        !busy && !setting_up && !self.bar_roots().is_empty()
    }

    /// Opens the bar, or closes it.
    pub fn toggle_jump(&mut self, tx: &mut Tx) {
        if self.jump.open {
            self.close_jump();
        } else if self.can_jump() {
            self.open_jump();
            tx.focus("jump-field", true);
        }
    }

    pub fn open_jump(&mut self) {
        self.folder.menu = None;
        self.icon_picker = None;
        self.close_bar_window();
        let roots = self.bar_roots();
        // What is open is what is meant, most of the time. It is written there, so it can be seen and taken away.
        let here = roots.iter().filter(|_| self.page == Page::Folder).find(|root| **root == self.folder.path);
        let starts = here.map(|here| {
            let same = roots.iter().filter(|root| name_of(root) == name_of(here)).count();
            let name = if same > 1 { longer_name(here) } else { name_of(here) };
            // The words go on after it.
            t!("In {folder}, ", folder = name)
        });
        self.open_jump_in(roots);
        if let Some(starts) = starts {
            self.jump.query = TextEdit::new(starts);
            self.jump_typed();
        }
    }

    /// Where the bar looks: the folders of the sidebar, and one that is only open.
    fn bar_roots(&self) -> Vec<PathBuf> {
        let mut roots = self.saved_roots();
        let open = &self.folder.path;
        if self.page == Page::Folder && open.is_dir() && !roots.contains(open) {
            roots.push(open.clone());
        }
        roots
    }

    /// The folders of the sidebar that are there now.
    pub fn saved_roots(&self) -> Vec<PathBuf> {
        let there = self.settings.folders.iter().map(|folder| folder.path.clone()).filter(|path| path.is_dir());
        all::roots(there).into_iter().map(|(path, _)| path).collect()
    }

    fn open_jump_in(&mut self, roots: Vec<PathBuf>) {
        let mut used = Vec::new();
        for root in &roots {
            let document = self.sorta.config(Some(root), &Rules::Automatic).ok();
            let rules = document.iter().flat_map(|document| &document.config.rules);
            used.push((root, rules.map(|rule| rule.folder.clone()).collect::<Vec<_>>()));
        }
        let mut folders: Vec<String> =
            used.into_iter().flat_map(|(root, rules)| folders_of(root, rules.into_iter())).collect();
        folders.sort();
        folders.dedup();
        let spots = Spots::of(&roots);
        self.jump = Jump { open: true, roots, spots, folders, ..Jump::default() };
    }

    /// Gets the bar ready for a window of its own, unless there is no folder to work in yet.
    pub fn open_jump_window(&mut self) -> bool {
        let setting_up = matches!(self.page, Page::Setup(_)) || self.lesson.is_some();
        let roots = self.saved_roots();
        if setting_up || roots.is_empty() {
            return false;
        }
        self.close_jump();
        self.open_jump_in(roots);
        self.jump.window = true;
        true
    }

    pub fn close_jump(&mut self) {
        self.jump.search.store(true, Ordering::Relaxed);
        self.jump = Jump::default();
    }

    /// Something was typed in the bar.
    pub fn jump_typed(&mut self) {
        let read = understand(&self.jump.query.text, &self.jump.spots, &self.jump.folders);
        self.jump_understood(read);
    }

    /// Finds what the words would do. Nothing moves.
    pub fn jump_understood(&mut self, read: Understood) {
        let jump = &mut self.jump;
        jump.search.store(true, Ordering::Relaxed);
        jump.search = Arc::default();
        jump.picked_part.part = None;
        (jump.stuck, jump.working, jump.sent, jump.done) = (None, false, false, None);
        jump.plans.clear();
        (jump.unticked, jump.ticked) = Default::default();
        jump.read = read;
        let places = &jump.read.places;
        let all: Vec<usize> = if places.is_empty() { jump.spots.saved().collect() } else { places.clone() };
        jump.roots = all.into_iter().map(|at| jump.spots.all[at].path.clone()).collect();
        jump.asked = false;
        // A command only runs for a rule that someone saved with it.
        let Some(rule) = jump.read.rule.clone().filter(|rule| rule.also.run.is_none()) else { return self.fit_bar() };
        jump.working = true;
        let (roots, search) = (jump.roots.clone(), jump.search.clone());
        let saved: Vec<PathBuf> = jump.spots.saved().map(|at| jump.spots.all[at].path.clone()).collect();
        self.run(move |sorta, link| {
            let job = Job { cancelled: Some(&search), progress: None };
            // Also the folders that aren't looked in keep their files.
            let names: Vec<String> =
                all::roots(roots.iter().cloned().chain(saved)).into_iter().map(|(_, root)| root).collect();
            let real = all::roots(roots.into_iter());
            let (mut plans, mut stuck) = (Vec::new(), None);
            for (at, (root, _)) in real.iter().enumerate() {
                let request = Request { root: root.clone(), ..Request::default() };
                let result = sorta
                    .config(Some(root), &Rules::Automatic)
                    .and_then(|document| sorta.plan_once(&request, &rule, &document.config, &job));
                match result {
                    Ok(mut plan) => {
                        // A folder inside another one keeps its files to itself.
                        own(&names, at, &mut plan);
                        plans.push(plan);
                    }
                    Err(e) if e.code == "cancelled" => return,
                    Err(e) => stuck = Some(sentence_of(&e)),
                }
            }
            link.send(move |app| {
                // Something else may have been typed since.
                if app.jump.open && Arc::ptr_eq(&app.jump.search, &search) {
                    app.jump.working = false;
                    // One folder that can't be read doesn't keep the others from being sorted.
                    app.jump.stuck = stuck.filter(|_| plans.is_empty());
                    app.jump.plans = plans;
                    app.fit_bar();
                }
            });
        });
    }

    /// Leaves a file out, or takes it in again, with what belongs to it.
    pub fn jump_tick(&mut self, at: usize, file: &str) {
        let jump = &mut self.jump;
        let mut operations = jump.plans.get(at).into_iter().flat_map(|plan| &plan.operations);
        let Some(op) = operations.find(|op| op.source == file) else { return };
        let (set, optional) = ((at, op.set(false).to_owned()), op.optional);
        let notes = if optional { &mut jump.ticked } else { &mut jump.unticked };
        if !notes.remove(&set) {
            notes.insert(set);
        }
    }

    /// Return: does what the list shows. Until the list is there, it does nothing.
    pub fn jump_go(&mut self) {
        if self.jump.done.is_some() {
            self.close_bar_window();
            return;
        }
        if self.is_applying() || self.jump.sent || self.jump.ready() == 0 {
            self.jump.asked = true;
            return;
        }
        let jump = &self.jump;
        let changes = jump.plans.iter().enumerate().filter_map(|(at, plan)| {
            let kept = plan.operations.iter().filter(|op| !jump.is_out(at, op));
            let ids: HashSet<String> = kept.map(|op| op.id.clone()).collect();
            (!ids.is_empty()).then(|| (plan.clone(), ids))
        });
        let changes: Vec<_> = changes.collect();
        self.did(Task::Rule);
        if self.jump.window {
            // The window stays, to say what happened and offer Undo.
            self.jump.sent = true;
            // The window of Sorta may be looking at how a folder was, which this changes.
            self.stop_looking_back();
            self.apply_many(changes);
            return;
        }
        if self.page == Page::Welcome {
            // Nothing is on screen yet, so it shows where this happens.
            match self.jump.rule_folder().map(Path::to_path_buf).filter(|_| changes.len() == 1) {
                Some(folder) => self.open_folder(folder),
                None if self.has_all() => self.open_all(),
                None => {}
            }
        }
        let real = dunce::canonicalize(&self.folder.path).unwrap_or_else(|_| self.folder.path.clone());
        self.close_jump();
        match changes.as_slice() {
            // The files of the folder on screen are seen moving.
            [(plan, ids)] if self.page == Page::Folder && Path::new(&plan.root) == real => {
                let left_out = plan.operations.iter().filter(|op| !ids.contains(&op.id)).map(|op| op.source.clone());
                self.apply_plan(plan.clone(), left_out.collect());
            }
            _ => {
                self.typed_sort = true;
                self.apply_many(changes);
            }
        }
    }

    /// The files that the bar's own window sent off have arrived, or stayed.
    pub fn jump_finished(&mut self, done: Option<&Finished>, note: Option<&str>) {
        if !self.jump.sent {
            return;
        }
        self.jump.sent = false;
        match done {
            Some(done) => {
                let stayed = done.stayed.as_ref().map(Stayed::sentence);
                let words = [Some(done.title.clone()), stayed].into_iter().flatten().collect::<Vec<_>>().join(". ");
                self.jump.done = Some((words, done.undo.clone()));
            }
            None => self.jump.stuck = note.map(str::to_owned),
        }
        self.fit_bar();
    }

    /// Takes back what the bar's own window did.
    pub fn jump_undo(&mut self) {
        let Some((_, changes)) = self.jump.done.clone() else { return };
        self.close_bar_window();
        self.undo_changes(changes);
        // Where the files were can be seen there.
        crate::tray::show();
    }

    /// Opens the typed words as a rule, to be looked at and saved there.
    pub fn jump_keep(&mut self) {
        let Some(rule) = self.jump.read.rule.clone().filter(|_| !self.jump.read.finds) else { return };
        let Some(root) = self.jump.rule_folder().map(Path::to_path_buf) else { return };
        let outside = self.close_bar_window();
        self.close_jump();
        self.open_folder(root);
        if outside {
            crate::tray::show();
        }
        self.build_rule(RuleEditor::of(&rule));
    }

    /// Why Return does nothing, if that is worth saying.
    pub fn jump_note(&self) -> Option<String> {
        let jump = &self.jump;
        if jump.query.text.trim().is_empty() {
            return None;
        }
        let nothing = !jump.plans.is_empty()
            && jump.operations().next().is_none()
            && (jump.read.finds || jump.plans.iter().all(|plan| plan.skipped.is_empty()));
        let in_the_way = jump.read.why_not.clone().filter(|_| jump.asked || !jump.read.typing);
        jump.stuck
            .clone()
            .or(in_the_way)
            .or_else(|| nothing.then(|| t!("Nothing in {folder} fits.", folder = jump.place())))
    }
}
