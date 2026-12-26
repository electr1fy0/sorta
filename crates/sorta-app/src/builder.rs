//! The rule builder: a search that adds conditions, what happens to the files, and what that does right now.

use sorta_core::config::kind_word;
use sorta_core::i18n::tr;
use sorta_core::{n, t};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rune::{TextEdit, Tx};
use rune_kit::SelectState;
use sorta_core::case::Case;
use sorta_core::config::{Config, Matcher, Pattern as Word, Place, Rule, name_types, split_words};
use sorta_core::names::{Block, Finder, Pattern, Recipe, Replace, split};
use sorta_core::{Error, Extras, Format, Job, Kind as Change, Operation, Plan, Request, Result, Trying, shown};

use crate::ideas::{Idea, ideas};
use crate::lesson::Task;
use crate::parts::Picked;
use crate::rename::{Kind, NameField, TypedName};
use crate::rows::{count_items, file_name};
use crate::rule::title_of;
use crate::state::{App, Page, sentence};
use crate::typed::{Completion, Typed};
use sorta_words::Spots;
use sorta_words::{Ask, Split, folders_of, question};

/// One condition.
pub struct Line {
    pub ask: Ask,
    pub edit: TextEdit,
    pub key: String,
    pub menu: SelectState,
}

/// Something that happens to the files. They happen in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    CleanUp,
    Replace,
    Rename,
    Case,
    Convert,
    Move,
    Trash,
    Compress,
    Leave,
    Copy,
    Run,
    Tag,
    Untag,
}

impl Act {
    pub const ALL: [Act; 13] = [
        Act::CleanUp,
        Act::Replace,
        Act::Rename,
        Act::Case,
        Act::Convert,
        Act::Move,
        Act::Trash,
        Act::Compress,
        Act::Leave,
        Act::Copy,
        Act::Run,
        Act::Tag,
        Act::Untag,
    ];
    /// What most rules do. The others are at the end of the menu.
    pub const USUAL: [Act; 3] = [Act::Move, Act::Rename, Act::Trash];
    pub const RARE: [Act; 7] = [Act::Leave, Act::Compress, Act::Convert, Act::Tag, Act::Untag, Act::Copy, Act::Run];
    /// The ways to rename. They are one entry in the menu, and each line says which way it is.
    pub const NAMING: [Act; 4] = [Act::Rename, Act::CleanUp, Act::Replace, Act::Case];

    /// Which way of renaming it is, if it is one.
    pub fn way(self) -> Option<&'static str> {
        match self {
            Act::Rename => Some(n!("New name")),
            Act::CleanUp => Some(n!("Clean up")),
            Act::Replace => Some(n!("Replace text")),
            Act::Case => Some(n!("Letter case")),
            Act::Convert
            | Act::Move
            | Act::Trash
            | Act::Compress
            | Act::Leave
            | Act::Copy
            | Act::Run
            | Act::Tag
            | Act::Untag => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Act::CleanUp | Act::Replace | Act::Rename | Act::Case => n!("Rename"),
            Act::Convert => n!("Convert pictures"),
            Act::Move => n!("Move to a folder"),
            Act::Trash => n!("Move to Trash"),
            Act::Copy => n!("Keep a copy"),
            Act::Run => n!("Run a command"),
            Act::Tag => n!("Add a Finder tag"),
            Act::Untag => n!("Remove a Finder tag"),
            Act::Compress => n!("Compress into a zip"),
            Act::Leave => n!("Leave alone"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Act::CleanUp => "clean",
            Act::Replace => "replace",
            Act::Rename => "rename",
            Act::Case => "case",
            Act::Convert => "convert",
            Act::Move => "move",
            Act::Trash => "trash",
            Act::Copy => "copy",
            Act::Run => "run",
            Act::Tag => "tag",
            Act::Untag => "untag",
            Act::Compress => "compress",
            Act::Leave => "leave",
        }
    }

    /// Where someone types after adding it.
    pub fn field(self) -> Option<&'static str> {
        match self {
            Act::Replace => Some("rule-find"),
            Act::Rename => Some("rule-pattern"),
            Act::Move | Act::Compress => Some("rule-folder"),
            Act::Copy => Some("rule-copy"),
            Act::Run => Some("rule-command"),
            Act::Tag => Some("rule-tag"),
            Act::Untag => Some("rule-untag"),
            Act::CleanUp | Act::Case | Act::Convert | Act::Trash | Act::Leave => None,
        }
    }
}

/// Text to look for in names, and what to put there.
#[derive(Default)]
pub struct Swap {
    pub find: TextEdit,
    pub with: TextEdit,
    pub regex: bool,
}

/// A menu of the builder that is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    Conditions,
    Acts,
    Parts,
    More,
}

/// A file that the rule takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Its path in the folder.
    pub file: String,
    /// Where it goes and what it is called then, once the rule says so.
    pub to: Option<String>,
    /// What else there is to know, such as a rule that takes it first.
    pub note: Option<String>,
    /// Something happens to it, and it isn't left alone.
    pub changes: bool,
    /// An extra copy that may be there on purpose, so it isn't picked.
    pub optional: bool,
}

/// What the rule does to the files that are there now.
pub struct Preview {
    pub hits: Vec<Hit>,
    /// Files that fit and can't be changed, each with why.
    pub stayed: Vec<Hit>,
    /// Files that fit and are left as they are.
    pub settled: Vec<String>,
    /// Nothing says yet which files it is for, so these are all of them.
    pub everything: bool,
    pub plan: Plan,
    /// On the page with all folders, the changes of each, which `plan` has together.
    pub parts: Vec<Plan>,
    destinations: std::collections::HashMap<String, String>,
    /// Folders that couldn't be searched, by name, and why.
    pub left_out: Vec<(String, String)>,
}

/// How many files the list shows before someone asks for more.
pub const PAGE: usize = 200;

/// The rule being added or changed.
pub struct RuleEditor {
    pub open: bool,
    pub index: Option<usize>,
    /// It is a template, and not a rule of the folder.
    pub template: bool,
    /// The template that the rule is in, or is added to. Without one it becomes a template of its own.
    pub into: Option<usize>,
    /// The page that it was opened from and is shown on.
    pub page: Page,
    /// The folder with the files to show.
    pub root: PathBuf,
    /// It searches every folder. Then files are known by their full paths, and nothing can be kept as a rule.
    pub all: bool,
    /// Which folders those are, with their real paths.
    pub folders_searched: Vec<(PathBuf, String)>,
    /// The folder whose copies are kept, of the same files in several folders.
    pub keep: Option<PathBuf>,
    pub keep_menu: SelectState,
    /// What is typed in the search box, and what it can mean.
    pub query: TextEdit,
    pub ideas: Vec<Idea>,
    pub picked: usize,
    /// The sentence in the box, while it isn't kept yet.
    pub typed: Option<Typed>,
    /// The part of the sentence that is being changed.
    pub picked_part: Picked,
    /// The folders that a sentence can name, as the bar knows them.
    pub spots: Spots,
    /// The box holds words of a kept sentence that weren't understood.
    pub left_over: bool,
    /// Folders, websites and tags that a sentence can name, and those offered to finish one.
    pub known_folders: Vec<String>,
    pub known_tags: Vec<String>,
    pub sites: Option<Vec<String>>,
    pub completions: Vec<Completion>,
    /// Ends the look for websites when the builder closes.
    pub asked: Arc<AtomicBool>,
    pub lines: Vec<Line>,
    pub next: usize,
    /// One condition is enough.
    pub any: bool,
    /// Files in folders inside are for it too.
    pub subfolders: bool,
    /// It is about whole folders.
    pub folders: bool,
    /// The Finder tags to add, if the rule adds some.
    pub tags: Option<TextEdit>,
    /// What the rule is called. While it is empty, the rule goes by its folder.
    pub title: TextEdit,
    /// The files go to the folder. Without this and without `trash` they stay.
    pub moves: bool,
    pub folder: TextEdit,
    pub split: Split,
    pub split_menu: SelectState,
    pub trash: bool,
    /// The files go into a zip with the folder's name.
    pub compress: bool,
    /// The files stay as they are, and no rule below gets them.
    pub leave: bool,
    /// The Finder tags to take off, if the rule takes any off.
    pub untags: Option<TextEdit>,
    pub clean: bool,
    pub replace: Option<Swap>,
    pub case: Option<Case>,
    pub case_menu: SelectState,
    /// The menu on each line that renames, in the order of [`Act::NAMING`].
    pub way_menus: [SelectState; 4],
    pub renames: bool,
    pub name: NameField,
    /// What pictures are turned into, if the rule converts them.
    pub convert: Option<Format>,
    pub convert_menu: SelectState,
    /// The folder that also gets a copy, if the rule has one.
    pub copy_to: Option<TextEdit>,
    /// The command to run on each file, if the rule has one.
    pub run: Option<TextEdit>,
    /// How many rules come before it.
    pub at: usize,
    /// Opened to do something now. Keeping it as a rule comes second then.
    pub for_now: bool,
    /// Files that are left out when it is done once.
    pub unticked: HashSet<String>,
    /// Extra copies that may be there on purpose, which someone picked anyway.
    pub ticked: HashSet<String>,
    /// The copied folders whose files are on screen.
    pub open_copies: HashSet<String>,
    /// Names that someone typed, by path, for doing it once.
    pub names: BTreeMap<String, String>,
    pub typing: Option<TypedName>,
    /// Which of the same files to keep, by the id of their group.
    keepers: BTreeMap<String, String>,
    /// Finds the text to replace in the names on screen.
    finder: Option<Finder>,
    /// How many files the list shows.
    pub shown: usize,
    /// The files that are left as they are are on screen too.
    pub settled_open: bool,
    pub menu: Option<Menu>,
    spare: SelectState,
    pub preview: Option<Preview>,
    /// The preview is about the rule as it is now.
    pub is_fresh: bool,
    /// Why there is nothing to show yet.
    pub stuck: Option<String>,
    /// Every file that the search looks through.
    pub files: Arc<Vec<String>>,
    /// Stops the work on `preview` when something else was typed.
    search: Arc<AtomicBool>,
    /// A file that was dropped on the builder, and why the rule doesn't fit it.
    pub error: Option<String>,
    /// What just happened to it.
    pub note: Option<&'static str>,
}

impl Default for RuleEditor {
    fn default() -> Self {
        RuleEditor {
            open: false,
            index: None,
            template: false,
            all: false,
            folders_searched: Vec::new(),
            keep: None,
            keep_menu: SelectState::default(),
            into: None,
            page: Page::Rules,
            root: PathBuf::new(),
            query: TextEdit::default(),
            ideas: Vec::new(),
            picked: 0,
            typed: None,
            left_over: false,
            picked_part: Picked::default(),
            spots: Spots::default(),
            known_folders: Vec::new(),
            known_tags: Vec::new(),
            sites: None,
            completions: Vec::new(),
            asked: Arc::default(),
            lines: Vec::new(),
            next: 0,
            any: false,
            // For new ones. Others say it themselves.
            subfolders: true,
            folders: false,
            tags: None,
            title: TextEdit::default(),
            moves: true,
            folder: TextEdit::default(),
            split: Split::default(),
            split_menu: SelectState::default(),
            trash: false,
            compress: false,
            leave: false,
            untags: None,
            clean: false,
            replace: None,
            case: None,
            case_menu: SelectState::default(),
            way_menus: Default::default(),
            renames: false,
            name: NameField::new("{date} {name}", Kind::All),
            convert: None,
            convert_menu: SelectState::default(),
            copy_to: None,
            run: None,
            at: 0,
            for_now: false,
            unticked: HashSet::new(),
            ticked: HashSet::new(),
            open_copies: HashSet::new(),
            names: BTreeMap::new(),
            typing: None,
            keepers: BTreeMap::new(),
            finder: None,
            shown: PAGE,
            settled_open: false,
            menu: None,
            spare: SelectState::default(),
            preview: None,
            is_fresh: false,
            stuck: None,
            files: Arc::default(),
            search: Arc::default(),
            error: None,
            note: None,
        }
    }
}

/// The line that shows a list of words, of which one is enough.
fn line_of(words: &[Matcher]) -> (Ask, String) {
    let texts: Vec<String> = words.iter().map(Matcher::text).collect();
    let as_words = (Ask::Name, texts.join(", "));
    match words {
        [Matcher { pattern: Word::CatchAll, negate: false }] => return (Ask::Every, String::new()),
        [Matcher { pattern: Word::Regex(regex), negate: false }] if words[0].placed().is_none() => {
            return (Ask::Pattern, regex.to_string());
        }
        _ => {}
    }
    if words.iter().all(Matcher::is_type) {
        let named: Vec<String> = name_types(&texts)
            .into_iter()
            .map(|name| if name.starts_with('.') { name } else { kind_word(&name) })
            .collect();
        let same = |types: Vec<Matcher>| {
            let has = |list: &[String], one: &str| list.iter().any(|other| other.eq_ignore_ascii_case(one));
            let types: Vec<String> = types.iter().map(Matcher::text).collect();
            types.iter().all(|one| has(&texts, one)) && texts.iter().all(|one| has(&types, one))
        };
        let named = named.join(", ");
        return if Matcher::types(&named).is_ok_and(same) { (Ask::Type, named) } else { as_words };
    }
    let placed: Option<Vec<(Place, String)>> = words.iter().map(Matcher::placed).collect();
    let Some(placed) = placed else { return as_words };
    let place = placed[0].0;
    if placed.iter().any(|(other, word)| *other != place || word.contains(',') || word.trim() != word) {
        return as_words;
    }
    let ask = [Ask::Starts, Ask::Ends, Ask::Is].into_iter().find(|ask| ask.place() == Some(place));
    (ask.unwrap_or(Ask::Name), placed.into_iter().map(|(_, word)| word).collect::<Vec<_>>().join(", "))
}

/// Adds an idea to conditions. No file has two types or comes from two sites, so another one of those joins the
/// line that is there. Another word for the name narrows it down.
fn with_idea(asks: &mut Vec<(Ask, String)>, idea: &Idea) -> usize {
    let joins = !matches!(idea.ask, Ask::Name | Ask::Pattern);
    if let Some(i) = asks.iter().position(|(ask, _)| *ask == idea.ask && joins) {
        let text = &mut asks[i].1;
        if idea.ask.takes_words() && !text.trim().is_empty() {
            *text = format!("{}, {}", text.trim().trim_end_matches(','), idea.text);
        } else {
            text.clone_from(&idea.text);
        }
        return i;
    }
    asks.push((idea.ask, idea.text.clone()));
    asks.len() - 1
}

impl RuleEditor {
    /// The builder as it shows this rule.
    pub fn of(rule: &Rule) -> Self {
        let mut editor = RuleEditor::default();
        let (mut not, mut not_types) = (Vec::new(), Vec::new());
        for words in &rule.words {
            match words.as_slice() {
                [one] if one.negate && rule.only_if.any => {
                    let ask = if matches!(one.pattern, Word::Extension(_)) { Ask::NotType } else { Ask::NotName };
                    editor.add(ask, &one.bare());
                }
                [one] if one.negate => {
                    let list = if matches!(one.pattern, Word::Extension(_)) { &mut not_types } else { &mut not };
                    list.push(one.bare());
                }
                words => {
                    let (ask, text) = line_of(words);
                    editor.add(ask, &text);
                }
            }
        }
        // Such as an ending with a space in it, which isn't a type to anyone.
        if Matcher::types(&not_types.join(", ")).is_err() {
            not.append(&mut not_types);
        }
        let not_types: Vec<String> = name_types(&not_types)
            .into_iter()
            .map(|name| if name.starts_with('.') { name } else { kind_word(&name) })
            .collect();
        let only_if = &rule.only_if;
        let asks = [
            (Ask::NotType, not_types.join(", ")),
            (Ask::NotName, not.join(", ")),
            (Ask::OlderThan, only_if.older_than.map(|age| age.words()).unwrap_or_default()),
            (Ask::NewerThan, only_if.newer_than.map(|age| age.words()).unwrap_or_default()),
            (Ask::Unused, only_if.unused_for.map(|age| age.words()).unwrap_or_default()),
            (Ask::LargerThan, only_if.larger_than.map(|size| size.to_string()).unwrap_or_default()),
            (Ask::SmallerThan, only_if.smaller_than.map(|size| size.to_string()).unwrap_or_default()),
            (Ask::From, only_if.from.join(", ")),
            (Ask::NotFrom, only_if.not_from.join(", ")),
            (Ask::Text, only_if.text.join(", ")),
            (Ask::NotText, only_if.not_text.join(", ")),
            (
                Ask::Mostly,
                name_types(&only_if.mostly)
                    .into_iter()
                    .map(|name| if name.starts_with('.') { name } else { kind_word(&name) })
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            (
                Ask::HasType,
                name_types(&only_if.has_type)
                    .into_iter()
                    .map(|name| if name.starts_with('.') { name } else { kind_word(&name) })
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            (
                Ask::OnlyHas,
                name_types(&only_if.only_has)
                    .into_iter()
                    .map(|name| if name.starts_with('.') { name } else { kind_word(&name) })
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            (
                Ask::HasNoType,
                name_types(&only_if.has_no_type)
                    .into_iter()
                    .map(|name| if name.starts_with('.') { name } else { kind_word(&name) })
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            (Ask::HasName, only_if.has_name.join(", ")),
            (Ask::Tagged, only_if.tags.join(", ")),
            (Ask::NotTagged, only_if.not_tags.join(", ")),
        ];
        for (ask, text) in asks.iter().filter(|(_, text)| !text.is_empty()) {
            editor.add(*ask, text);
        }
        if only_if.extra_copy {
            editor.add(Ask::ExtraCopy, "");
        }
        if only_if.empty {
            editor.add(Ask::Empty, "");
        }
        (editor.any, editor.subfolders) = (only_if.any, rule.subfolders);
        editor.folders = rule.folders;
        editor.tags = (!rule.also.tags.is_empty()).then(|| TextEdit::new(rule.also.tags.join(", ")));
        let (folder, split) = Split::of(&rule.folder);
        (editor.folder, editor.split) = (TextEdit::new(folder), split);
        (editor.moves, editor.trash) = (!rule.trash && !rule.stay && !rule.compress, rule.trash);
        (editor.compress, editor.leave) = (rule.compress, rule.leaves());
        editor.untags = (!rule.also.untags.is_empty()).then(|| TextEdit::new(rule.also.untags.join(", ")));
        editor.title = TextEdit::new(rule.name.clone().unwrap_or_default());
        let names = &rule.names;
        editor.clean = names.clean;
        editor.case = names.case;
        editor.replace = names.replace.as_ref().map(|replace| Swap {
            find: TextEdit::new(replace.find.clone()),
            with: TextEdit::new(replace.with.clone()),
            regex: replace.regex,
        });
        if let Some(pattern) = &names.pattern {
            editor.renames = true;
            editor.name = NameField::new(pattern.as_str(), editor.kind());
        }
        editor.convert = rule.also.convert;
        editor.copy_to = rule.also.copy_to.as_deref().map(TextEdit::new);
        editor.run = rule.also.run.as_deref().map(TextEdit::new);
        editor
    }

    /// Gives the name the parts that the files of the rule have.
    pub fn fit_name(&mut self) {
        let kind = self.kind();
        if kind != self.name.kind {
            let old = self.name.pattern();
            let name = if old == self.name.kind.usual() { kind.usual() } else { old };
            self.name = NameField::new(&name, kind);
        }
    }

    /// Turns to files or to folders. The files to look through are others then.
    pub fn turn_to(&mut self, folders: bool) {
        if self.folders != folders {
            (self.folders, self.files, self.preview) = (folders, Arc::default(), None);
            (self.unticked, self.ticked, self.names) = Default::default();
        }
    }

    /// Adds a condition, and says what its key is.
    pub fn add(&mut self, ask: Ask, text: &str) -> String {
        self.next += 1;
        let key = format!("ask:{}", self.next);
        self.lines.push(Line { ask, edit: TextEdit::new(text), key: key.clone(), menu: SelectState::default() });
        key
    }

    pub fn line_mut(&mut self, key: &str) -> Option<&mut TextEdit> {
        self.lines.iter_mut().find(|line| line.key == key).map(|line| &mut line.edit)
    }

    /// The menu with the ways to ask of a line, which may be gone by now.
    pub fn line_menu(&mut self, key: &str) -> &mut SelectState {
        self.lines.iter_mut().find(|line| line.key == key).map_or(&mut self.spare, |line| &mut line.menu)
    }

    fn asks(&self) -> Vec<(Ask, String)> {
        self.lines.iter().map(|line| (line.ask, line.edit.text.clone())).collect()
    }

    /// The kind of files that the types are of. It decides which parts a name can have.
    fn kind(&self) -> Kind {
        let types = self.lines.iter().find(|line| line.ask == Ask::Type).map(|line| Matcher::types(&line.edit.text));
        let types = types.and_then(|types| types.ok()).unwrap_or_default();
        Kind::of(&types.iter().map(Matcher::text).collect::<Vec<_>>())
    }

    /// Opens this menu, or closes it if it is the open one.
    pub fn toggle_menu(&mut self, menu: Menu) {
        self.menu = if self.menu == Some(menu) { None } else { Some(menu) };
    }

    pub fn has(&self, act: Act) -> bool {
        match act {
            Act::CleanUp => self.clean,
            Act::Replace => self.replace.is_some(),
            Act::Rename => self.renames,
            Act::Case => self.case.is_some(),
            Act::Convert => self.convert.is_some(),
            Act::Move => self.moves,
            Act::Trash => self.trash,
            Act::Copy => self.copy_to.is_some(),
            Act::Run => self.run.is_some(),
            Act::Tag => self.tags.is_some(),
            Act::Untag => self.untags.is_some(),
            Act::Compress => self.compress,
            Act::Leave => self.leave,
        }
    }

    /// Whether it makes sense together with the rest.
    pub fn allows(&self, act: Act) -> bool {
        let goes = self.trash || self.compress;
        match act {
            Act::CleanUp | Act::Replace | Act::Rename | Act::Case => !goes,
            Act::Run => self.moves && !self.folders,
            Act::Convert => !goes && !self.folders,
            Act::Copy => (self.moves || goes) && !self.folders,
            // A rule that has it keeps it on screen on every system.
            Act::Tag => !goes && (sorta_core::HAS_TAGS || self.tags.is_some()),
            Act::Untag => !goes && (sorta_core::HAS_TAGS || self.untags.is_some()),
            Act::Compress => !self.folders,
            Act::Move | Act::Trash | Act::Leave => true,
        }
    }

    pub fn set(&mut self, act: Act, on: bool) {
        // Anything else that happens to the files ends leaving them alone.
        self.leave &= !on;
        match act {
            Act::CleanUp => self.clean = on,
            Act::Replace => self.replace = on.then(Swap::default),
            Act::Rename => {
                self.renames = on;
                self.name = NameField::new(&self.kind().usual(), self.kind());
            }
            Act::Case => self.case = on.then_some(Case::Title),
            Act::Convert => self.convert = on.then_some(Format::Jpg),
            Act::Move | Act::Trash | Act::Compress => {
                let was = [(Act::Move, self.moves), (Act::Trash, self.trash), (Act::Compress, self.compress)];
                let [moves, trash, compress] = was.map(|(one, is)| if one == act { on } else { is && !on });
                (self.moves, self.trash, self.compress) = (moves, trash, compress);
            }
            Act::Leave => {
                if on {
                    for other in Act::ALL.into_iter().filter(|other| *other != Act::Leave) {
                        if self.has(other) {
                            self.set(other, false);
                        }
                    }
                }
                self.leave = on;
            }
            Act::Copy => self.copy_to = on.then(TextEdit::default),
            Act::Run => self.run = on.then(TextEdit::default),
            Act::Tag => self.tags = on.then(TextEdit::default),
            Act::Untag => self.untags = on.then(TextEdit::default),
        }
        for act in Act::ALL {
            if self.has(act) && !self.allows(act) {
                self.set(act, false);
            }
        }
    }

    fn names(&self) -> Result<Recipe> {
        if self.trash || self.compress {
            return Ok(Recipe::default());
        }
        let pattern = self.renames.then(|| Pattern::parse(&self.name.pattern())).transpose()?;
        let replace = self.replace.as_ref().filter(|swap| !swap.find.text.is_empty()).map(|swap| Replace {
            find: swap.find.text.clone(),
            with: swap.with.text.clone(),
            regex: swap.regex,
        });
        Ok(Recipe { clean: self.clean, replace, pattern, case: self.case, files: None })
    }

    /// The folder with its subfolders, if there is one yet.
    pub fn place(&self) -> Option<String> {
        let folder = self.folder.text.trim().trim_end_matches('/');
        ((self.moves || self.compress) && !folder.is_empty()).then(|| format!("{folder}{}", self.split.ending()))
    }

    /// What the rule is called without a name.
    pub fn usual_title(&self) -> String {
        let folder = self.place().unwrap_or_default();
        let also = Extras { convert: self.converts(), tags: self.tags(), untags: self.untags(), ..Extras::default() };
        title_of(&Rule {
            folder,
            trash: self.trash,
            compress: self.compress,
            stay: self.stays(),
            names: self.names().unwrap_or_default(),
            also,
            ..Rule::default()
        })
    }

    /// Whether the files stay in their folder. They do too when they get a new name, and nobody says where to.
    pub fn stays(&self) -> bool {
        let extras = self.copy_to.is_some() || self.run.is_some();
        let goes = self.trash || self.compress;
        !goes && (!self.moves || self.place().is_none() && !extras && self.changes_in_place())
    }

    /// Whether it does something to files that stay where they are.
    fn changes_in_place(&self) -> bool {
        self.renames_files() || self.adds_tags() || !self.untags().is_empty() || self.converts().is_some()
    }

    fn converts(&self) -> Option<Format> {
        self.convert.filter(|_| !self.trash && !self.compress && !self.folders)
    }

    fn adds_tags(&self) -> bool {
        self.tags.as_ref().is_some_and(|tags| split_words(&tags.text).next().is_some())
    }

    fn renames_files(&self) -> bool {
        self.names().is_ok_and(|names| !names.changes_nothing())
    }

    /// Whether the rule says what happens to its files.
    fn does_something(&self) -> bool {
        self.trash || self.leave || self.place().is_some() || self.stays() && self.changes_in_place()
    }

    fn tags(&self) -> Vec<String> {
        let tags = self.tags.iter().flat_map(|tags| split_words(&tags.text));
        tags.map(str::to_owned).filter(|_| !self.trash && !self.compress).collect()
    }

    fn untags(&self) -> Vec<String> {
        let tags = self.untags.iter().flat_map(|tags| split_words(&tags.text));
        tags.map(str::to_owned).filter(|_| !self.trash && !self.compress).collect()
    }

    fn rule_with(&self, asks: &[(Ask, String)], finished: bool, off: bool) -> Result<Rule> {
        let (words, only_if) = question(asks, self.any, finished)?;
        let name = Some(self.title.text.clone()).filter(|name| name.trim() != self.usual_title());
        let written = |edit: &Option<TextEdit>| edit.as_ref().map(|edit| edit.text.trim().to_owned());
        let also = Extras {
            convert: self.converts(),
            copy_to: written(&self.copy_to),
            run: written(&self.run),
            tags: self.tags(),
            untags: self.untags(),
        };
        let mut rule = Rule {
            name,
            folder: self.place().unwrap_or_default(),
            trash: self.trash,
            compress: self.compress,
            stay: self.stays(),
            subfolders: self.subfolders && !self.folders,
            folders: self.folders,
            off,
            words,
            only_if,
            names: self.names()?,
            also,
        };
        if !finished && !self.does_something() {
            // Until it says what happens, this shows which files it is about.
            (rule.stay, rule.compress, rule.folder, rule.also) =
                (false, false, tr(NEW_FOLDER).to_owned(), Extras::default());
        }
        if finished {
            if rule.words.is_empty() && rule.only_if.is_empty() {
                return Err(Error::new("invalid_config", t!("say which files it is for")));
            }
            if !rule.stay && !rule.trash && rule.folder.is_empty() {
                return Err(Error::new("invalid_config", t!("choose a folder for these files")));
            }
            if rule.leaves() && !self.leave {
                return Err(Error::new("invalid_config", t!("add what happens to these files")));
            }
            if self.tags.is_some() && !self.trash && !self.adds_tags() {
                return Err(Error::new("invalid_config", t!("name the tag to add, or remove that line")));
            }
            if self.untags.is_some() && self.untags().is_empty() {
                return Err(Error::new("invalid_config", t!("name the tag to remove, or remove that line")));
            }
            if self.replace.as_ref().is_some_and(|swap| swap.find.text.is_empty()) {
                return Err(Error::new("invalid_config", t!("fill in the text to replace, or remove that line")));
            }
        }
        rule.checked()
    }

    /// The rule as it is now, or what is still missing.
    pub fn rule(&self, off: bool) -> Result<Rule> {
        self.rule_with(&self.asks(), true, off)
    }

    /// Why nothing may go to a folder that the rule names, as soon as it is typed.
    pub fn refused(&self) -> Option<String> {
        let moves = (self.moves || self.compress).then_some(&self.folder);
        moves.into_iter().chain(&self.copy_to).find_map(|folder| self.refused_in(&folder.text))
    }

    /// The same for one of them.
    pub fn refused_in(&self, folder: &str) -> Option<String> {
        if !self.all {
            let root = (!self.template).then_some(self.root.as_path());
            return sorta_core::refused_folder(root, folder);
        }
        // A folder inside each one has to be fine in all of them.
        let mut roots = self.folders_searched.iter();
        roots.find_map(|(path, _)| sorta_core::refused_folder(Some(path), folder))
    }

    /// Whether nothing says yet which files it is for.
    pub fn is_blank(&self) -> bool {
        self.lines.iter().all(|line| line.ask.takes_text() && line.edit.text.trim().is_empty())
    }

    /// The changes that doing it now would make, if they are known.
    fn changes(&self) -> impl Iterator<Item = &Operation> {
        let preview = self.preview.as_ref().filter(|preview| self.is_fresh && !preview.everything);
        let shown = preview.filter(|_| self.is_said() && self.does_something());
        let operations = shown.into_iter().flat_map(|preview| &preview.plan.operations);
        operations.filter(|op| !self.is_out(op))
    }

    /// Whether doing it now would leave this change out.
    fn is_out(&self, op: &Operation) -> bool {
        self.is_left_out(op.set(false), op.optional)
    }

    fn is_left_out(&self, set: &str, optional: bool) -> bool {
        if optional { !self.ticked.contains(set) } else { self.unticked.contains(set) }
    }

    /// Keep the unnumbered plans for the next selection. Only the displayed
    /// destinations are used when applying the current one.
    fn resolve_names(&mut self) {
        let Some(preview) = &self.preview else { return };
        if preview.parts.len() < 2 {
            return;
        }
        let mut selected = preview.parts.clone();
        for part in &mut selected {
            part.operations
                .retain(|op| !self.is_left_out(&sorta_core::full_path(&part.root, op.set(false)), op.optional));
        }
        let names = crate::all::resolved(&mut selected);
        let Some(preview) = &mut self.preview else { return };
        preview.destinations = names;
        let mut destinations = BTreeMap::new();
        for (op, (root, original)) in preview
            .plan
            .operations
            .iter_mut()
            .zip(preview.parts.iter().flat_map(|plan| plan.operations.iter().map(|op| (&plan.root, op))))
        {
            if op.kind != Change::Move {
                continue;
            }
            let dest = preview.destinations.get(&original.id).unwrap_or(&original.destination);
            op.destination =
                if sorta_core::is_elsewhere(dest) { dest.clone() } else { sorta_core::full_path(root, dest) };
            destinations.insert(op.source.as_str(), shown(dest));
        }
        for hit in &mut preview.hits {
            if hit.to.is_some()
                && let Some(name) = destinations.get(hit.file.as_str())
            {
                hit.to = Some(name.clone());
            }
        }
    }

    /// Takes back what was ticked and unticked by hand.
    pub fn forget_picks(&mut self) {
        self.ticked.clear();
        self.unticked.clear();
        self.keepers.clear();
    }

    /// How many files would change.
    pub fn ready(&self) -> usize {
        if self.typing.is_some() { 0 } else { self.changes().count() }
    }

    /// What the button for doing it once says.
    pub fn once_label(&self) -> String {
        let folders = if self.folders { self.ready() } else { 0 };
        let count = count_items(self.ready() - folders, folders);
        match self.changes().next().map(|op| op.kind) {
            None => t!("Do it once").to_owned(),
            Some(Change::Tag) => t!("Tag {files}", files = count),
            Some(Change::Trash) if self.changes().all(|op| !op.zip.is_empty()) => {
                t!("Compress {files}", files = count)
            }
            Some(Change::Trash) => t!("Move {files} to Trash", files = count),
            Some(Change::Rename) => t!("Rename {files}", files = count),
            Some(_) => t!("Move {files} once", files = count),
        }
    }

    pub fn is_ticked(&self, file: &str) -> bool {
        let op = self.preview.iter().flat_map(|preview| &preview.plan.operations).find(|op| op.source == file);
        op.map_or_else(|| !self.unticked.contains(file), |op| !self.is_out(op))
    }

    /// The parts of an old name that will be replaced.
    pub fn found(&self, name: &str) -> Vec<Range<usize>> {
        self.finder.as_ref().map(|finder| finder.find(name)).unwrap_or_default()
    }

    /// Whether files get a name that someone could want to change by hand.
    pub fn can_type(&self) -> bool {
        !self.trash && !self.compress && !self.leave && !self.template && !self.folders && self.does_something()
    }
}

/// A line for each file that a rule is about.
fn hits_of(
    trying: &Trying,
    says: bool,
    everything: bool,
    first: impl Fn(&str) -> Option<String>,
) -> (Vec<Hit>, Vec<Hit>) {
    let hits: Vec<Hit> = trying
        .plan
        .operations
        .iter()
        .map(|op| {
            let to = says.then(|| match op.kind {
                Change::Trash if !op.zip.is_empty() => shown(&op.zip),
                Change::Trash => t!("Trash").to_owned(),
                Change::Tag => crate::rule::tag_words(&op.tags, &op.untag),
                _ => shown(&op.destination),
            });
            let extras = [
                (!op.copy.is_empty()).then(|| t!("a copy").to_owned()),
                (!op.run.is_empty()).then(|| t!("your command").to_owned()),
                (!op.tags.is_empty() && op.kind != Change::Tag).then(|| t!("tag {tags}", tags = op.tags.join(", "))),
                (!op.untag.is_empty() && op.kind != Change::Tag)
                    .then(|| t!("Remove tag {tags}", tags = op.untag.join(", "))),
            ];
            let extras: Vec<String> = extras.into_iter().flatten().filter(|_| says).collect();
            let extras = (!extras.is_empty()).then(|| format!("+ {}", extras.join(", ")));
            Hit {
                file: op.source.clone(),
                to,
                note: first(&op.source).or(extras),
                changes: says,
                optional: op.optional,
            }
        })
        .collect();
    let stays = |skipped: &sorta_core::Skipped| {
        let note = Some(skipped.reason.clone());
        Hit { file: skipped.path.clone(), to: None, note, changes: false, optional: false }
    };
    let stayed = if everything { Vec::new() } else { trying.plan.skipped.iter().map(stays).collect() };
    (hits, stayed)
}

/// No idea is picked.
pub const NONE: usize = usize::MAX;

/// Stands for a folder that has no name yet.
const NEW_FOLDER: &str = n!("New folder");

impl App {
    /// Whether the rule builder is on screen. It waits on its page while someone looks at another one.
    pub fn is_building(&self) -> bool {
        let rule = &self.rule;
        rule.open && self.page == rule.page && (self.page != Page::Folder || self.folder.path == rule.root)
    }

    fn open_builder(&mut self, editor: RuleEditor) {
        self.rule.search.store(true, Ordering::Relaxed);
        let root = self.rules.root.clone().filter(|_| self.page != Page::Folder);
        let root = root.unwrap_or_else(|| self.folder.path.clone());
        let rules = self.rules.document.iter().flat_map(|document| &document.config.rules);
        let tags: BTreeSet<String> = rules.clone().flat_map(|rule| rule.also.tags.iter().cloned()).collect();
        let known_tags = tags.into_iter().collect();
        let used: Vec<String> = rules.map(|rule| rule.folder.clone()).collect();
        self.rule = RuleEditor { open: true, page: self.page, root, known_tags, ..editor };
        if self.page == Page::All {
            self.rule.all = true;
            self.rule.root.clone_from(&self.home);
            self.rule.folders_searched = self.searched_folders();
            // There is no folder whose rule it could be.
            self.rule.for_now = true;
        }
        self.rule.known_folders = folders_of(&self.rule.root, used.into_iter());
        let mut roots = self.saved_roots();
        if !self.rule.all && !roots.contains(&self.rule.root) {
            roots.push(self.rule.root.clone());
        }
        self.rule.spots = Spots::of(&roots);
        self.load_templates();
        self.try_rule();
    }

    /// Opens the builder for a new rule.
    pub fn new_rule(&mut self) {
        let editor = RuleEditor::default();
        if self.page == Page::Folder {
            self.load_rules(Some(self.folder.path.clone()));
        } else if !matches!(self.page, Page::Rules | Page::All) {
            self.open_rules(None);
        }
        if self.rules.document.is_none() && self.page != Page::All {
            return;
        }
        self.open_builder(editor);
    }

    /// Opens the builder on the folder's page for something to do now.
    pub fn start_search(&mut self) {
        if self.page == Page::All {
            return self.new_rule();
        }
        self.open_folder(self.folder.path.clone());
        self.new_rule();
        self.rule.for_now = self.rule.open;
    }

    /// Opens the builder on the folder's page with a new rule that says this much already.
    pub fn build_rule(&mut self, editor: RuleEditor) {
        self.load_rules(Some(self.folder.path.clone()));
        if self.rules.document.is_some() {
            self.open_builder(editor);
        }
    }

    pub fn change_rule(&mut self, index: usize) {
        let Some(rule) = self.rules.document.as_ref().and_then(|doc| doc.config.rules.get(index)) else { return };
        let editor = RuleEditor { index: Some(index), at: index, ..RuleEditor::of(rule) };
        self.open_builder(editor);
    }

    /// Opens a rule of a template in the builder, or a new one.
    pub fn build_template(&mut self, into: Option<usize>, old: Option<(usize, &Rule)>) {
        let editor = old.map(|(index, rule)| RuleEditor { index: Some(index), ..RuleEditor::of(rule) });
        self.open_builder(RuleEditor { template: true, into, ..editor.unwrap_or_default() });
    }

    pub fn close_rule(&mut self) {
        self.rule.search.store(true, Ordering::Relaxed);
        self.rule.asked.store(true, Ordering::Relaxed);
        self.rule = RuleEditor::default();
    }

    /// Closes the builder if nothing would be lost, and says whether it did.
    pub fn leave_rule(&mut self) -> bool {
        let editor = &self.rule;
        let old = match (editor.index, editor.template) {
            (None, _) => None,
            (Some(index), true) => editor.into.and_then(|into| self.templates.list.get(into)?.rules.get(index)),
            (Some(index), false) => self.rules.document.as_ref().and_then(|doc| doc.config.rules.get(index)),
        };
        let is_same = match old {
            Some(old) => editor.rule(old.off).is_ok_and(|rule| rule.same_as(old) && rule.name == old.name),
            None => editor.is_blank() && !editor.does_something() && editor.query.text.is_empty() && !editor.folders,
        };
        if is_same {
            self.close_rule();
        }
        is_same
    }

    /// The rules besides this one that can change places with it.
    pub fn other_rules(&self) -> Vec<Rule> {
        if self.rule.all {
            return Vec::new();
        }
        let config = self.rules.document.as_ref().map(|document| &document.config);
        let own = self.rule.index.filter(|_| !self.rule.template);
        let others = config.into_iter().flat_map(|config| config.rules.iter().take(config.movable()).enumerate());
        others.filter(|(i, _)| Some(*i) != own).map(|(_, rule)| rule.clone()).collect()
    }

    pub fn save_rule(&mut self) {
        if self.rule.refused().is_some() || self.refuse_left_over() {
            return;
        }
        self.rule.keep_said();
        let index = self.rule.index;
        if self.rule.template {
            let into = self.rule.into;
            let saved = self.rule.rule(false).and_then(|rule| self.save_template_rule(into, index, rule));
            match saved {
                Ok(()) => self.close_rule(),
                Err(e) => self.rule.error = Some(sentence(&e)),
            }
            return;
        }
        let old = index.and_then(|i| self.rules.document.as_ref()?.config.rules.get(i));
        let off = old.is_some_and(|old| old.off);
        let (command, was_last) = (old.and_then(|old| old.also.run.clone()), old.is_some_and(|old| old.is_fallback()));
        let at = self.rule.at;
        let result = self.rule.rule(off).and_then(|rule| {
            // Someone who typed a command here wants it to run. One that was only saved again keeps waiting.
            if let Some(new) = &rule.also.run
                && command.as_ref() != Some(new)
            {
                self.sorta.allow_command(new, true)?;
            }
            self.save_rules(|config| {
                // Rules for everything else are always last.
                let can_move = !rule.is_fallback() && !was_last;
                match index {
                    Some(index) => config.replace(index, rule),
                    None => config.add(rule),
                }
                if can_move {
                    config.move_rule(index.unwrap_or(0), at.min(config.movable().saturating_sub(1)));
                }
            })
        });
        match result {
            Ok(()) => {
                self.close_rule();
                self.did(Task::Rule);
            }
            Err(e) => self.rule.error = Some(sentence(&e)),
        }
    }

    /// Does what the rule says to the files that are there now, without keeping it.
    pub fn do_once(&mut self) {
        if self.is_applying() || self.rule.ready() == 0 {
            return;
        }
        let allowed = self.rule.rule(false).and_then(|rule| match &rule.also.run {
            Some(command) => self.sorta.allow_command(command, true),
            None => Ok(()),
        });
        if let Err(e) = allowed {
            self.rule.error = Some(sentence(&e));
            return;
        }
        self.rule.keep_said();
        let Some(preview) = self.rule.preview.take() else { return };
        if self.rule.all {
            let parts = preview.parts.into_iter().filter_map(|mut plan| {
                for op in &mut plan.operations {
                    if let Some(dest) = preview.destinations.get(&op.id) {
                        op.destination.clone_from(dest);
                    }
                }
                let picked = plan.operations.iter().filter(|op| {
                    !self.rule.is_left_out(&sorta_core::full_path(&plan.root, op.set(false)), op.optional)
                });
                let ids: HashSet<String> = picked.map(|op| op.id.clone()).collect();
                (!ids.is_empty()).then_some((plan, ids))
            });
            let parts = parts.collect();
            self.close_rule();
            return self.apply_many(parts);
        }
        let root = self.rule.root.clone();
        let left_out = preview.plan.operations.iter().filter(|op| self.rule.is_out(op));
        let left_out = left_out.map(|op| op.source.clone()).collect();
        self.close_rule();
        self.open_folder(root);
        self.did(Task::Rule);
        self.apply_plan(preview.plan, left_out);
    }

    /// Return in a field of the rule. It saves a rule, but not one that was only meant for once.
    pub fn enter_rule(&mut self) {
        if !self.rule.for_now {
            self.save_rule();
        }
    }

    /// Leaves a file out when it is done once, or takes it in again, with what belongs to it.
    pub fn tick_file(&mut self, file: &str) {
        let ticked = self.rule.is_ticked(file);
        self.set_ticked(file, !ticked);
        self.rule.resolve_names();
    }

    /// The same for some files at once: all of them out if all are in.
    pub fn tick_these(&mut self, files: &[String]) {
        let all = files.iter().all(|file| self.rule.is_ticked(file));
        for file in files {
            self.set_ticked(file, !all);
        }
        self.rule.resolve_names();
    }

    /// The same for all that are picked without asking.
    pub fn tick_files(&mut self) {
        let Some(preview) = &self.rule.preview else { return };
        let sure = preview.plan.operations.iter().filter(|op| !op.optional);
        let sets: HashSet<String> = sure.map(|op| op.set(false).to_owned()).collect();
        let all = sets.is_disjoint(&self.rule.unticked);
        self.rule.unticked = if all { sets } else { HashSet::new() };
        self.rule.resolve_names();
    }

    fn set_ticked(&mut self, file: &str, ticked: bool) {
        let op = self.rule.preview.iter().flat_map(|preview| &preview.plan.operations).find(|op| op.source == file);
        let (set, optional) = op.map_or((file.to_owned(), false), |op| (op.set(false).to_owned(), op.optional));
        // What is picked without asking is noted when it is left out, and the rest when it is taken in.
        let (notes, noted) =
            if optional { (&mut self.rule.ticked, ticked) } else { (&mut self.rule.unticked, !ticked) };
        if noted {
            notes.insert(set);
        } else {
            notes.remove(&set);
        }
    }

    /// Keeps this file of a group of same ones instead of the proposed one.
    pub fn keep_copy(&mut self, group: &str, member: &str) {
        self.rule.keepers.insert(group.to_owned(), member.to_owned());
        self.rule.unticked.remove(member);
        self.rule.ticked.remove(member);
        self.try_rule();
    }

    /// Starts typing the name of one file.
    pub fn type_name(&mut self, file: &str, tx: &mut Tx) {
        let operations = self.rule.preview.iter().flat_map(|preview| &preview.plan.operations);
        let new = operations.clone().find(|op| op.source == file).map_or(file, |op| &op.destination);
        let (stem, ending) = split(file_name(new));
        let text = TextEdit::new(stem);
        self.rule.typing = Some(TypedName { path: file.to_owned(), ending: ending.to_owned(), text });
        tx.focus("typed-name", true);
    }

    /// Uses the typed name. Nothing typed brings back the proposed one.
    pub fn use_typed_name(&mut self) {
        let Some(typed) = self.rule.typing.take() else { return };
        let stem = typed.text.text.trim();
        let name = format!("{stem}{}", typed.ending);
        let operations = self.rule.preview.iter().flat_map(|preview| &preview.plan.operations);
        let shown = operations.clone().find(|op| op.source == typed.path).map_or(&typed.path, |op| &op.destination);
        if name == file_name(shown) {
            return;
        }
        if stem.is_empty() {
            self.rule.names.remove(&typed.path);
        } else {
            self.rule.names.insert(typed.path, name);
        }
        self.try_rule();
    }

    /// Puts a folder that someone picked into the builder. One inside the folder of the rules is written from there.
    pub fn choose_place(&mut self, path: &Path) {
        let root = self.rule.root.clone();
        let relative = !self.rule.template && !self.rule.all;
        let inside = path.strip_prefix(&root).ok().filter(|rest| relative && !rest.as_os_str().is_empty());
        let place = inside.map_or_else(|| shown(&path.to_string_lossy()), |rest| rest.to_string_lossy().into_owned());
        self.rule.folder = TextEdit::new(if cfg!(windows) { place.replace('\\', "/") } else { place });
        self.try_rule();
    }

    /// Adds a condition, and says what its key is.
    pub fn add_ask(&mut self, ask: Ask) -> String {
        self.rule.menu = None;
        if ask == Ask::Every {
            self.rule.lines.clear();
        } else {
            self.rule.lines.retain(|line| line.ask != Ask::Every);
        }
        // An age or a size is asked for once in each way.
        let is_asked = |ask: &Ask| self.rule.lines.iter().any(|line| line.ask == *ask);
        // So is each way of asking about the files inside.
        let once = !ask.takes_words() || ask.field() == "Files inside";
        let ask = if !once { ask } else { ask.others().find(|ask| !is_asked(ask)).unwrap_or(ask) };
        let key = self.rule.add(ask, "");
        self.try_rule();
        key
    }

    pub fn change_ask(&mut self, key: &str, ask: Ask) {
        if let Some(line) = self.rule.lines.iter_mut().find(|line| line.key == key) {
            line.ask = ask;
        }
        self.try_rule();
    }

    pub fn remove_line(&mut self, key: &str) {
        self.rule.lines.retain(|line| line.key != key);
        self.try_rule();
    }

    pub fn set_act(&mut self, act: Act, on: bool) {
        self.rule.menu = None;
        self.rule.set(act, on);
        self.try_rule();
    }

    pub fn toggle_rule_subfolders(&mut self) {
        self.rule.subfolders = !self.rule.subfolders;
        // Other files are there to look through now.
        self.rule.files = Arc::default();
        self.try_rule();
    }

    /// Turns the rule to files or to whole folders. What only the other one can have goes.
    pub fn set_rule_folders(&mut self, folders: bool) {
        let rule = &mut self.rule;
        if rule.folders == folders {
            return;
        }
        (rule.folders, rule.subfolders, rule.menu) = (folders, !folders, None);
        // A type of file is what a folder holds.
        for line in &mut rule.lines {
            line.ask = match line.ask {
                Ask::Type if folders => Ask::Mostly,
                Ask::NotType if folders => Ask::HasNoType,
                Ask::Mostly | Ask::OnlyHas | Ask::HasType if !folders => Ask::Type,
                Ask::HasNoType if !folders => Ask::NotType,
                ask => ask,
            };
        }
        rule.lines.retain(|line| line.ask.fits(folders));
        if folders {
            (rule.convert, rule.copy_to, rule.run, rule.compress) = (None, None, None, false);
        }
        (rule.files, rule.preview) = (Arc::default(), None);
        (rule.unticked, rule.ticked, rule.names) = Default::default();
        self.search_changed();
    }

    pub fn toggle_rule_block(&mut self, block: Block) {
        self.rule.name.toggle(block);
        self.try_rule();
    }

    /// Something was typed in the search box.
    pub fn search_changed(&mut self) {
        let sentence = self.rule.read_query();
        let folders = self.rule.folders;
        let mut found = if sentence { self.fixes() } else { ideas(&self.rule.query.text) };
        if folders {
            found.iter_mut().filter(|idea| idea.ask == Ask::Type).for_each(|idea| idea.ask = Ask::Mostly);
        }
        found.retain(|idea| idea.ask.fits(folders));
        // A sentence with conditions stands as it is. Without one, a word that is left is likely for the name.
        let reads = self.rule.typed.as_ref().is_some_and(|typed| typed.reading.asks());
        (self.rule.ideas, self.rule.picked) = (found, if sentence && reads { NONE } else { 0 });
        let sites = self.rule.sites.clone().unwrap_or_default();
        self.rule.complete(&sites);
        self.find_sites();
        self.try_rule();
    }

    /// What the words of a sentence that weren't understood could be.
    fn fixes(&self) -> Vec<Idea> {
        let words = self.rule.not_understood();
        let idea = |ask: Ask, text: &String| Idea { ask, text: text.clone(), count: None };
        let mut fixes: Vec<Idea> = words.iter().take(3).map(|word| idea(Ask::Name, word)).collect();
        fixes.extend(words.first().map(|word| idea(Ask::Text, word)));
        fixes
    }

    /// Takes one of the ideas as a condition.
    pub fn take_idea(&mut self, index: usize) {
        let Some(idea) = self.rule.ideas.get(index).cloned() else {
            // Return on a sentence keeps it.
            self.rule.keep_said();
            return self.after_keeping();
        };
        // Other words of the sentence that weren't understood stay.
        let kept = self.rule.typed.is_some().then(|| {
            let words = self.rule.not_understood();
            self.rule.keep_said();
            words.into_iter().filter(|word| *word != idea.text).collect::<Vec<_>>().join(" ")
        });
        let mut asks = self.rule.asks();
        if idea.ask == Ask::Every {
            self.rule.lines.clear();
            asks.clear();
        }
        let i = with_idea(&mut asks, &idea);
        match self.rule.lines.get_mut(i) {
            Some(line) => line.edit = TextEdit::new(asks[i].1.clone()),
            None => _ = self.rule.add(idea.ask, &idea.text),
        }
        if idea.ask != Ask::Every {
            self.rule.lines.retain(|line| line.ask != Ask::Every);
        }
        match kept {
            Some(left) => {
                (self.rule.left_over, self.rule.query) = (!left.is_empty(), TextEdit::new(left));
                self.after_keeping();
            }
            None => self.clear_search(),
        }
    }

    /// The ideas for what is left in the box once a sentence is kept.
    fn after_keeping(&mut self) {
        let found = if self.rule.left_over { ideas(&self.rule.query.text) } else { Vec::new() };
        (self.rule.ideas, self.rule.picked) = (found, 0);
        self.try_rule();
    }

    pub fn clear_search(&mut self) {
        self.rule.query = TextEdit::default();
        self.rule.left_over = false;
        self.search_changed();
    }

    /// Puts the number that is `steps` from `from` into a line, and shows what fits it now.
    pub fn scrub(&mut self, key: &str, ask: Ask, from: f32, steps: i32) {
        let Some(edit) = self.rule.line_mut(key) else { return };
        if let Some(text) = crate::scrub::stepped(ask, &edit.text, from, steps) {
            *edit = TextEdit::new(text);
            self.try_rule();
        }
    }

    /// Finds the files that the rule takes and what becomes of them. That can mean reading files, so it happens
    /// elsewhere.
    pub fn try_rule(&mut self) {
        if self.rule.all {
            self.rule.folders_searched = self.searched_folders();
            // A sentence can say which of them.
            let named = self.rule.named_places();
            if !named.is_empty() {
                self.rule.folders_searched = sorta_words::roots(named.into_iter());
            }
        }
        let others = self.other_rules();
        let editor = &mut self.rule;
        editor.notice_changes();
        editor.search.store(true, Ordering::Relaxed);
        editor.search = Arc::default();
        editor.name.make_pieces();
        (editor.note, editor.is_fresh, editor.error) = (None, false, None);
        editor.at = editor.at.min(others.len());
        editor.fit_name();
        // A mistake in it leaves the marks as they were.
        let find = editor.names().ok().and_then(|names| names.replace);
        if let Ok(finder) = find.map_or(Ok(None), |replace| replace.finder()) {
            editor.finder = finder;
        }
        let mut asks = editor.asks();
        if let Some(idea) = editor.ideas.get(editor.picked) {
            if idea.ask == Ask::Every {
                asks.clear();
            }
            with_idea(&mut asks, idea);
        }
        asks.retain(|(ask, text)| !ask.takes_text() || !text.trim().is_empty());
        let everything = asks.is_empty();
        if everything {
            asks.push((Ask::Every, String::new()));
        }
        let rule = match editor.rule_with(&asks, false, false) {
            Ok(rule) => rule,
            Err(e) => {
                (editor.preview, editor.stuck) = (None, Some(sentence(&e)));
                return;
            }
        };
        let (says, folders) = (editor.does_something() && !everything, editor.folders);
        let above = if editor.template { 0 } else { editor.at };
        let (root, search) = (editor.root.clone(), editor.search.clone());
        let (guesses, mut own) = (editor.ideas.clone(), editor.asks());
        own.retain(|(ask, text)| !ask.takes_text() || !text.trim().is_empty());
        let (files, any) = (editor.files.clone(), editor.any);
        let titles: Vec<String> = others.iter().map(title_of).collect();
        let ignore = self.rules.document.as_ref().map(|document| document.config.ignore.clone()).unwrap_or_default();
        if self.rule.all {
            return self.try_rule_all(rule, everything, says, asks);
        }
        let config = Config { rules: others, ignore, ..Config::default() };
        let (keepers, names) = (self.rule.keepers.clone(), self.rule.names.clone());
        let request = Request { root: root.clone(), keepers, names, ..Request::default() };
        self.run(move |sorta, link| {
            let job = Job { cancelled: Some(&search), progress: None };
            let result = sorta.try_rule(&request, &rule, &config, above, &job);
            if result.as_ref().is_err_and(|e| e.code == "cancelled") {
                return;
            }
            let first = |file: &str| {
                let by = result.as_ref().ok()?.taken.iter().find(|(taken, _)| taken == file)?.1;
                Some(t!("The {rule} rule takes it first", rule = titles.get(by)?))
            };
            let result = result.as_ref().map(|trying| {
                let (hits, stayed) = hits_of(trying, says, everything, first);
                let settled = if everything { Vec::new() } else { trying.settled.clone() };
                let plan = trying.plan.clone();
                Preview {
                    destinations: Default::default(),
                    hits,
                    stayed,
                    settled,
                    everything,
                    plan,
                    parts: Vec::new(),
                    left_out: Vec::new(),
                }
            });
            let result = result.map_err(sentence);
            let token = search.clone();
            link.send(move |app| app.show_preview(&token, result));
            // How many files each idea leaves. Text is only read for the one that is picked.
            let mut files = files;
            // Counting is only for files.
            if folders {
                return;
            }
            if files.is_empty() && !guesses.is_empty() {
                let Ok((words, _)) = question(&[(Ask::Every, String::new())], false, false) else { return };
                let every = Rule { folder: tr(NEW_FOLDER).into(), words, ..Rule::default() };
                let Ok(all) = sorta.try_rule(&request, &every, &Config::default(), 0, &job) else { return };
                files = Arc::new(all.plan.operations.iter().map(|op| op.source.clone()).collect());
            }
            for (i, idea) in guesses.iter().enumerate() {
                let mut asks = own.clone();
                with_idea(&mut asks, idea);
                if asks.iter().any(|(ask, _)| matches!(ask, Ask::Text | Ask::NotText | Ask::ExtraCopy)) {
                    continue;
                }
                let Ok((words, only_if)) = question(&asks, any, false) else { continue };
                let rule = Rule { folder: tr(NEW_FOLDER).into(), words, only_if, ..Rule::default() };
                let Ok(found) = sorta.matches(&root, &files, &rule, &job) else { return };
                let token = search.clone();
                link.send(move |app| {
                    if Arc::ptr_eq(&app.rule.search, &token)
                        && let Some(idea) = app.rule.ideas.get_mut(i)
                    {
                        idea.count = Some(found.len());
                    }
                });
            }
        });
    }
}

impl App {
    /// Shows what was found, unless something else was typed since.
    fn show_preview(&mut self, search: &Arc<AtomicBool>, result: std::result::Result<Preview, String>) {
        if !self.rule.open || !Arc::ptr_eq(&self.rule.search, search) {
            return;
        }
        let rule = &mut self.rule;
        rule.is_fresh = result.is_ok();
        match result {
            Ok(preview) => {
                if preview.everything && rule.files.is_empty() {
                    rule.files = Arc::new(preview.hits.iter().map(|hit| hit.file.clone()).collect());
                }
                (rule.preview, rule.stuck) = (Some(preview), None);
                rule.resolve_names();
            }
            Err(why) => (rule.preview, rule.stuck) = (None, Some(why)),
        }
    }

    /// The same as [`App::try_rule`] in every folder. Copies are the same files anywhere in them.
    fn try_rule_all(&mut self, mut rule: Rule, everything: bool, says: bool, mut asks: Vec<(Ask, String)>) {
        let editor = &mut self.rule;
        let copies = asks.iter().any(|(ask, _)| *ask == Ask::ExtraCopy);
        if copies && !everything {
            // Which files are copies is found across the folders, so each is only asked about the rest.
            let mixed = editor.any && asks.len() > 1;
            asks.retain(|(ask, _)| *ask != Ask::ExtraCopy);
            if asks.is_empty() {
                asks.push((Ask::Every, String::new()));
            }
            let rest: std::result::Result<(), String> =
                if mixed { Err(t!("Extra copies can't be an either-or here").to_owned()) } else { Ok(()) };
            match rest.and_then(|()| editor.rule_with(&asks, false, false).map_err(|e| sentence(&e))) {
                Ok(other) => rule = other,
                Err(why) => {
                    (editor.preview, editor.stuck) = (None, Some(why));
                    return;
                }
            }
        }
        let folders = editor.folders_searched.clone();
        let (search, keepers, typed) = (editor.search.clone(), editor.keepers.clone(), editor.names.clone());
        let keep = editor.keep.as_ref().and_then(|keep| folders.iter().position(|(path, _)| path == keep));
        let (guesses, mut own_asks) = (editor.ideas.clone(), editor.asks());
        own_asks.retain(|(ask, text)| !ask.takes_text() || !text.trim().is_empty());
        let (files, any, only_folders) = (editor.files.clone(), editor.any, editor.folders);
        self.run(move |sorta, link| {
            let job = Job { cancelled: Some(&search), progress: None };
            let names: Vec<String> = folders.iter().map(|(_, root)| root.clone()).collect();
            let paths: Vec<PathBuf> = folders.iter().map(|(path, _)| path.clone()).collect();
            let across = match copies.then(|| sorta.copies_across(&paths, rule.subfolders, &job)).transpose() {
                Ok(across) => across,
                Err(e) if e.code == "cancelled" => return,
                Err(e) => {
                    let why = sentence(&e);
                    let token = search.clone();
                    return link.send(move |app| app.show_preview(&token, Err(why)));
                }
            };
            let (mut hits, mut stayed, mut settled) = (Vec::new(), Vec::new(), Vec::new());
            let (mut parts, mut left_out) = (Vec::new(), Vec::new());
            for (at, (path, root)) in folders.iter().enumerate() {
                let full = |rel: &str| sorta_core::full_path(root, rel);
                let typed = typed.iter().filter(|(file, _)| sorta_core::owner(&names, file) == Some(at));
                let typed = typed.map(|(file, name)| (file[full("").len()..].to_owned(), name.clone()));
                let request = Request { root: path.clone(), names: typed.collect(), ..Request::default() };
                let tried = sorta.config(Some(path), &sorta_core::Rules::Automatic).and_then(|document| {
                    let config = Config { ignore: document.config.ignore, ..Config::default() };
                    sorta.try_rule(&request, &rule, &config, 0, &job)
                });
                let mut trying = match tried {
                    Ok(trying) => trying,
                    Err(e) if e.code == "cancelled" => return,
                    Err(e) => {
                        left_out.push((file_name(&path.to_string_lossy()).to_owned(), sentence(&e)));
                        continue;
                    }
                };
                sorta_core::own(&names, at, &mut trying.plan);
                if let Some(across) = &across {
                    across.pick(at, &mut trying.plan, keep, &keepers);
                    trying.settled.clear();
                }
                trying.settled.retain(|file| sorta_core::owner(&names, &full(file)) == Some(at));
                if !everything {
                    settled.extend(trying.settled.iter().map(|file| full(file)));
                }
                let (mine, kept) = hits_of(&trying, says, everything, |_| None);
                let in_full = |mut hit: Hit| {
                    hit.file = full(&hit.file);
                    hit
                };
                hits.extend(mine.into_iter().map(in_full));
                stayed.extend(kept.into_iter().map(in_full));
                parts.push(trying.plan);
            }
            let result = match crate::all::merged(&parts) {
                Some(plan) => Ok(Preview {
                    destinations: Default::default(),
                    hits,
                    stayed,
                    settled,
                    everything,
                    plan,
                    parts,
                    left_out,
                }),
                None => {
                    Err(left_out.into_iter().map(|(name, why)| format!("{name}: {why}")).collect::<Vec<_>>().join("\n"))
                }
            };
            let token = search.clone();
            link.send(move |app| app.show_preview(&token, result));
            // How many files each idea leaves.
            if only_folders || guesses.is_empty() {
                return;
            }
            let Ok((words, _)) = question(&[(Ask::Every, String::new())], false, false) else { return };
            let every = Rule { folder: tr(NEW_FOLDER).into(), words, ..Rule::default() };
            // The files of each folder, by their paths in it.
            let mut inside: Vec<Vec<String>> = vec![Vec::new(); folders.len()];
            for (at, (path, root)) in folders.iter().enumerate() {
                if files.is_empty() {
                    let request = Request { root: path.clone(), ..Request::default() };
                    let Ok(all) = sorta.try_rule(&request, &every, &Config::default(), 0, &job) else { continue };
                    let mut plan = all.plan;
                    sorta_core::own(&names, at, &mut plan);
                    inside[at] = plan.operations.iter().map(|op| op.source.clone()).collect();
                } else {
                    let mine = files.iter().filter(|file| sorta_core::owner(&names, file) == Some(at));
                    let start = sorta_core::full_path(root, "").len();
                    inside[at] = mine.map(|file| file[start..].to_owned()).collect();
                }
            }
            for (i, idea) in guesses.iter().enumerate() {
                let mut asks = own_asks.clone();
                with_idea(&mut asks, idea);
                if asks.iter().any(|(ask, _)| matches!(ask, Ask::Text | Ask::NotText | Ask::ExtraCopy)) {
                    continue;
                }
                let Ok((words, only_if)) = question(&asks, any, false) else { continue };
                let rule = Rule { folder: tr(NEW_FOLDER).into(), words, only_if, ..Rule::default() };
                let mut count = 0;
                for ((path, _), files) in folders.iter().zip(&inside) {
                    match sorta.matches(path, files, &rule, &job) {
                        Ok(found) => count += found.len(),
                        Err(e) if e.code == "cancelled" => return,
                        Err(_) => {}
                    }
                }
                let token = search.clone();
                link.send(move |app| {
                    if Arc::ptr_eq(&app.rule.search, &token)
                        && let Some(idea) = app.rule.ideas.get_mut(i)
                    {
                        idea.count = Some(count);
                    }
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: &str = r#"top_rule_wins: true
rules:
  - {trash: true, extra_copy: true, keywords: [.jpg], subfolders: true}
  - {folder: Papers, keywords: [.pdf]}
  - {folder: Mixed, keywords: [.pdf, invoice, 'regex(^a{1,2})']}
  - {folder: Acme, all_of: [[.pdf, .docx], [invoice, bill], [acme], ['!draft'], ['!old']], older_than: 30 days}
  - {folder: Tax, keywords: [tax, .pdf, .old], match: all, clean: true}
  - {folder: 'Shots/{year}-{month}', keywords: [screenshot], rename: '{date} {name}', clean: true}
  - {folder: '{year}/{month}', larger_than: 1 GB, from: [a.com, b.com]}
  - {trash: true, keywords: ['!keep']}
  - {folder: Off, name: Notes I keep, keywords: [.txt], priority: -1}
  - {folder: Photos, all_of: [['regex(^IMG_\d+, x)'], ['!.gif'], ['!.bmp']], subfolders: true}
  - {folder: Any, keywords: [.pdf], text: [total, not(draft)], from: [not(b.com)], fit: any}
  - {stay: true, older_than: [2 days, not(1 year)], replace: IMG, replace_with: Goa, case: kebab}
  - {folder: Either, all_of: [['!a'], ['!b'], ['!.pdf']], larger_than: 1 MB, fit: any}
  - {folder: Zips, keywords: [.zip], copy_to: ~/Backup, run: 'echo "$1"'}
  - {folder: Odd, keywords: ['.tar gz', '!.a b']}
  - {folder: Rest, catch_all: true}
  - {folder: Archive, older_than: 60 days, catch_all: true, fit: folders}
  - {folder: Albums, keywords: [trip], mostly: [images], larger_than: 1 MB, fit: folders}
  - {folder: Design, has_type: [videos, .psd], has_name: [final, logo], only_has: [images], has_no_type: [documents], fit: folders}
  - {trash: true, empty: true, fit: folders}
  - {trash: true, keywords: [old], fit: folders}
  - {stay: true, keywords: [.pdf], add_tag: [Red]}
  - {folder: Kept, tag: [Keep, not(Old)], fit: tags}"#;

    #[test]
    fn the_builder_never_changes_what_a_rule_means() {
        let config = Config::parse(RULES).unwrap();
        assert_eq!(config.warnings, Vec::<String>::new());
        let mut rules = config.rules;
        for place in [Place::Start, Place::End, Place::Whole] {
            let words = ["a+b", "scan 1"].map(|word| Matcher::at(place, word).unwrap());
            rules.push(Rule { folder: "Placed".into(), words: vec![words.to_vec()], ..Rule::default() });
        }
        for rule in rules {
            let again = RuleEditor::of(&rule).rule(rule.off).unwrap();
            // The lines can be in another order.
            let words = |rule: &Rule| {
                let mut lists: Vec<_> = rule.words.iter().map(|words| format!("{words:?}")).collect();
                lists.sort();
                lists
            };
            assert_eq!(words(&again), words(&rule));
            let rest = |rule: &Rule| format!("{:?}", Rule { words: Vec::new(), ..rule.clone() });
            assert_eq!(rest(&again), rest(&rule));
        }
    }

    #[test]
    fn words_are_shown_the_way_they_were_picked() {
        let line = |ask: Ask, text: &str| {
            let (words, _) = question(&[(ask, text.to_owned())], false, true).unwrap();
            line_of(&words[0])
        };
        for (ask, text) in [
            (Ask::Type, "images, .psd"),
            (Ask::Starts, "scan, img_"),
            (Ask::Ends, "final"),
            (Ask::Is, "readme"),
            (Ask::Pattern, r"^\d{2,4}, x"),
            (Ask::Name, "invoice"),
        ] {
            assert_eq!(line(ask, text), (ask, text.to_owned()));
        }
    }

    #[test]
    fn a_word_that_starts_with_an_exclamation_mark_stays() {
        for fit in ["all", "any"] {
            let text =
                format!("rules:\n  - {{folder: A, keywords: [.pdf], older_than: 1 year, all: ['!!x'], fit: {fit}}}\n");
            let rule = sorta_core::config::Config::parse(&text).unwrap().rules.remove(0);
            assert!(RuleEditor::of(&rule).rule(false).unwrap().same_as(&rule), "{fit}");
        }
    }

    #[test]
    fn a_second_type_joins_its_line_and_a_second_word_narrows_down() {
        let idea = |ask, text: &str| Idea { ask, text: text.into(), count: None };
        let mut asks = vec![(Ask::Name, "invoice".to_owned()), (Ask::OlderThan, "2 days".to_owned())];
        with_idea(&mut asks, &idea(Ask::Name, "bill"));
        with_idea(&mut asks, &idea(Ask::OlderThan, "3 days"));
        with_idea(&mut asks, &idea(Ask::Type, ".pdf"));
        with_idea(&mut asks, &idea(Ask::Type, ".docx"));
        let said: Vec<_> = asks.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(said, ["invoice", "3 days", "bill", ".pdf, .docx"]);
    }

    #[test]
    fn rules_that_stay_in_place_can_be_saved() {
        for (act, text) in [(Act::Leave, ""), (Act::Untag, "Red"), (Act::Convert, "")] {
            let mut editor = RuleEditor::default();
            editor.set(act, true);
            if let Some(tags) = &mut editor.untags {
                tags.text = text.into();
            }
            let asks = [(Ask::Type, ".png".to_owned())];
            let rule = editor.rule_with(&asks, true, false).unwrap();
            assert!(rule.stay, "{}", act.label());
        }
    }

    #[test]
    fn what_cannot_go_together_is_taken_out() {
        let mut editor = RuleEditor::default();
        for act in [Act::Rename, Act::Run, Act::Copy] {
            editor.set(act, true);
        }
        editor.set(Act::Trash, true);
        assert!(editor.trash && !editor.moves && !editor.renames && editor.run.is_none() && editor.copy_to.is_some());
        editor.set(Act::Trash, false);
        assert!(editor.copy_to.is_none());
    }
}
