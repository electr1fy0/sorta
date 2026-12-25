//! A rule typed as a sentence in the builder's search. What is understood fills in the rule as it is typed, and
//! goes again with the words. Return, a button or a change by hand keeps it.

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

use rune::TextEdit;
use sorta_core::i18n::tr;
use sorta_core::t;

use crate::builder::{Act, Ask, RuleEditor, Split};
use crate::jump::{self, Meant};
use crate::rename::NameField;
use crate::sentence::{self, Reading, Said, Slot};
use crate::state::App;

/// What a sentence can change in the rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form {
    /// The conditions, with the key of each.
    lines: Vec<(Ask, String, String)>,
    next: usize,
    any: bool,
    subfolders: bool,
    folders: bool,
    tags: Option<String>,
    moves: bool,
    folder: String,
    split: Split,
    trash: bool,
    clean: bool,
    replace: Option<(String, String, bool)>,
    case: Option<sorta_core::case::Case>,
    renames: bool,
    name: String,
    copy_to: Option<String>,
    run: Option<String>,
}

/// The sentence in the search box.
pub struct Typed {
    /// The rule without it.
    before: Form,
    /// The rule with it, to notice a change by hand.
    after: Form,
    pub reading: Reading,
    /// The folders that it says to look in, by their number among the spots.
    pub places: Vec<usize>,
    /// What it asks of other folders that a rule can't do.
    pub elsewhere: Option<String>,
}

/// Something that would finish the word at the end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub slot: Slot,
    pub word: String,
    /// Where it goes in the text.
    pub from: usize,
}

/// How many are offered at once.
const OFFERED: usize = 3;

impl RuleEditor {
    /// A new rule that says this.
    #[allow(dead_code)]
    pub fn of_said(said: &Said) -> Self {
        let mut editor = RuleEditor::default();
        editor.apply_said(said);
        editor
    }

    fn form(&self) -> Form {
        let text = |edit: &Option<TextEdit>| edit.as_ref().map(|edit| edit.text.clone());
        Form {
            lines: self.lines.iter().map(|line| (line.ask, line.edit.text.clone(), line.key.clone())).collect(),
            next: self.next,
            any: self.any,
            subfolders: self.subfolders,
            folders: self.folders,
            tags: text(&self.tags),
            moves: self.moves,
            folder: self.folder.text.clone(),
            split: self.split,
            trash: self.trash,
            clean: self.clean,
            replace: self.replace.as_ref().map(|swap| (swap.find.text.clone(), swap.with.text.clone(), swap.regex)),
            case: self.case,
            renames: self.renames,
            name: self.name.pattern(),
            copy_to: text(&self.copy_to),
            run: text(&self.run),
        }
    }

    fn put(&mut self, form: &Form) {
        self.lines.clear();
        for (ask, text, key) in &form.lines {
            self.add(*ask, text);
            if let Some(line) = self.lines.last_mut() {
                line.key.clone_from(key);
            }
        }
        let edit = |text: &Option<String>| text.as_ref().map(TextEdit::new);
        (self.next, self.any, self.subfolders) = (form.next, form.any, form.subfolders);
        self.turn_to(form.folders);
        self.tags = edit(&form.tags);
        (self.moves, self.folder, self.split, self.trash) =
            (form.moves, TextEdit::new(form.folder.clone()), form.split, form.trash);
        (self.clean, self.case, self.renames) = (form.clean, form.case, form.renames);
        self.replace = form.replace.as_ref().map(|(find, with, regex)| crate::builder::Swap {
            find: TextEdit::new(find.clone()),
            with: TextEdit::new(with.clone()),
            regex: *regex,
        });
        self.name = NameField::new(&form.name, self.name.kind);
        (self.copy_to, self.run) = (edit(&form.copy_to), edit(&form.run));
    }

    /// Adds what the sentence says to the rule that is there.
    pub fn apply_said(&mut self, said: &Said) {
        if said.folders {
            if !self.folders {
                // A rule about folders has nothing that only files have.
                self.lines.retain(|line| line.ask.fits(true));
                (self.copy_to, self.run, self.subfolders) = (None, None, false);
            }
            self.turn_to(true);
        }
        for (ask, text) in &said.lines {
            let ask = *ask;
            if ask == Ask::Every {
                self.lines.clear();
            } else {
                self.lines.retain(|line| line.ask != Ask::Every);
            }
            let joins = matches!(ask, Ask::Type | Ask::NotType | Ask::From | Ask::NotFrom | Ask::Mostly);
            let once = !ask.takes_words();
            match self.lines.iter_mut().find(|line| line.ask == ask) {
                Some(line) if joins && !line.edit.text.trim().is_empty() => {
                    line.edit = TextEdit::new(format!("{}, {text}", line.edit.text.trim().trim_end_matches(',')));
                }
                Some(line) if joins || once || line.edit.text.trim().is_empty() => {
                    line.edit = TextEdit::new(text.clone());
                }
                _ => {
                    let key = self.add(ask, text);
                    // The same key while the sentence grows, so that the line doesn't come and go.
                    let said = format!("said:{}", ask_number(ask));
                    if self.lines.iter().all(|line| line.key != said)
                        && let Some(line) = self.lines.iter_mut().find(|line| line.key == key)
                    {
                        line.key = said;
                    }
                }
            }
        }
        self.any |= said.any;
        self.subfolders = said.subfolders.unwrap_or(self.subfolders);
        if said.trash {
            self.set(Act::Trash, true);
        }
        if let Some(folder) = &said.folder {
            self.set(Act::Move, true);
            let (folder, split) = Split::of(folder);
            (self.folder, self.split) = (TextEdit::new(folder), said.split.unwrap_or(split));
        } else if let Some(split) = said.split {
            self.split = split;
        }
        if said.clean {
            self.set(Act::CleanUp, true);
        }
        if let Some((find, with)) = &said.replace {
            self.set(Act::Replace, true);
            if let Some(swap) = &mut self.replace {
                (swap.find, swap.with) = (TextEdit::new(find.clone()), TextEdit::new(with.clone()));
            }
        }
        if let Some(pattern) = &said.rename {
            self.set(Act::Rename, true);
            self.name = NameField::new(pattern, self.name.kind);
        }
        if let Some(case) = said.case {
            self.set(Act::Case, true);
            self.case = Some(case);
        }
        if let Some(folder) = &said.copy_to {
            self.set(Act::Copy, true);
            self.copy_to = self.copy_to.is_some().then(|| TextEdit::new(folder.clone()));
        }
        if let Some(tags) = &said.tags {
            self.set(Act::Tag, true);
            self.tags = self.tags.is_some().then(|| TextEdit::new(tags.clone()));
        }
        // A rule that only renames or tags has nowhere to move to.
        if said.folder.is_none() && !said.trash && !self.folder.text.trim().is_empty() {
            self.moves = true;
        }
    }

    /// The parts of the search box to light up.
    pub fn lit(&self) -> &[Range<usize>] {
        self.typed.as_ref().map_or(&[], |typed| &typed.reading.lit)
    }

    /// The words that Sorta didn't understand, of a sentence or of one that was kept.
    pub fn not_understood(&self) -> Vec<String> {
        let words = |reading: &Reading| {
            let text = &self.query.text;
            reading.unknown.iter().filter_map(|range| text.get(range.clone())).map(str::to_owned).collect()
        };
        match &self.typed {
            Some(typed) => words(&typed.reading),
            None if self.left_over => vec![self.query.text.clone()],
            None => Vec::new(),
        }
    }

    /// The folders that the sentence says to look in.
    pub fn named_places(&self) -> Vec<PathBuf> {
        let places = self.typed.iter().flat_map(|typed| &typed.places);
        places.filter_map(|at| self.spots.all.get(*at)).map(|spot| spot.path.clone()).collect()
    }

    /// A rule is for one folder, so what the words ask of others is said instead of done.
    fn elsewhere_of(&self, reading: &Reading, places: &[usize], own: Option<usize>) -> Option<String> {
        if let Some(name) = &reading.no_place {
            return Some(t!("There is no folder \u{201c}{name}\u{201d} to look in", name = name));
        }
        if self.all {
            return None;
        }
        let named = !reading.places.is_empty() && places.iter().any(|at| Some(*at) != own);
        let left_out = own.is_some_and(|own| reading.not_places.contains(&own));
        let name = crate::rows::file_name(&self.root.to_string_lossy()).to_owned();
        (named || left_out)
            .then(|| t!("A rule looks in {folder} only. To look in other folders, use the bar.", folder = name))
    }

    /// Whether the search box holds nothing that the rule leaves out.
    pub fn is_said(&self) -> bool {
        let whole = |typed: &Typed| typed.reading.unknown.is_empty() && typed.elsewhere.is_none();
        self.query.text.trim().is_empty() || self.typed.as_ref().is_some_and(whole)
    }

    /// Keeps what the sentence says. The words that weren't understood stay in the box.
    pub fn keep_said(&mut self) {
        let left = self.not_understood().join(" ");
        if self.typed.take().is_some() {
            self.left_over = !left.is_empty();
            self.query = TextEdit::new(left);
            self.completions.clear();
        }
    }

    /// Keeps the sentence if something was changed by hand while it is in the box.
    pub fn notice_changes(&mut self) {
        if self.typed.as_ref().is_some_and(|typed| typed.after != self.form()) {
            self.keep_said();
            self.ideas.clear();
        }
    }

    /// Reads what is in the search box into the rule. Says whether it is a sentence.
    pub fn read_query(&mut self) -> bool {
        if let Some(typed) = self.typed.take() {
            self.put(&typed.before);
        }
        let own = self.spots.of_path(&self.root).filter(|_| !self.all);
        // Read as the bar reads it. A single word is still a search.
        let meant = jump::meant(&self.query.text, &self.spots, &self.known_folders, own, Reading::is_sentence);
        let Meant { reading, places } = meant;
        if !reading.is_sentence() {
            return false;
        }
        self.left_over = false;
        let before = self.form();
        self.apply_said(&reading.said);
        // Before looking for changes by hand, as this changes the name by itself.
        self.fit_name();
        let after = self.form();
        let elsewhere = self.elsewhere_of(&reading, &places, own);
        self.typed = Some(Typed { before, after, reading, places, elsewhere });
        true
    }

    /// What would finish the folder, website or tag at the end of the box.
    pub fn complete(&mut self, sites: &[String]) {
        self.completions.clear();
        let text = self.query.text.clone();
        let Some((slot, from)) = sentence::unfinished(&text) else { return };
        let partial = text[from..].to_lowercase();
        let known: &[String] = match slot {
            Slot::Folder => &self.known_folders,
            Slot::Site => sites,
            Slot::Tag => &self.known_tags,
        };
        // What is typed already is not offered again.
        if known.iter().any(|word| word.to_lowercase() == partial) {
            return;
        }
        let fits = |word: &&String| word.to_lowercase().starts_with(&partial);
        let offered = known.iter().filter(fits).take(OFFERED);
        self.completions = offered.map(|word| Completion { slot, word: word.clone(), from }).collect();
    }
}

/// A number for each way to ask, to keep the keys of lines apart.
fn ask_number(ask: Ask) -> usize {
    Ask::ALL.iter().position(|other| *other == ask).unwrap_or_default()
}

/// The folders that a sentence could mean: those inside, and those that rules already move files to.
pub fn folders_of(root: &Path, used: impl Iterator<Item = String>) -> Vec<String> {
    let mut folders = BTreeSet::new();
    let inside = std::fs::read_dir(root).into_iter().flatten().flatten();
    for entry in inside.take(2000) {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with('.') && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            folders.insert(name);
        }
    }
    for folder in used {
        let (folder, _) = Split::of(&folder);
        if !folder.is_empty() && !folder.contains('{') {
            folders.insert(folder.to_owned());
        }
    }
    let mut folders: Vec<String> = folders.into_iter().collect();
    folders.sort_by_key(|folder| folder.to_lowercase());
    folders
}

impl App {
    /// Takes one of the offered words.
    pub fn take_completion(&mut self, index: usize) {
        let Some(completion) = self.rule.completions.get(index).cloned() else { return };
        let mut text = self.rule.query.text.clone();
        text.truncate(completion.from);
        text.push_str(&completion.word);
        text.push(' ');
        self.rule.query = TextEdit::new(text);
        self.search_changed();
    }

    /// Looks up the websites that the files came from, once, when a sentence asks for one.
    pub fn find_sites(&mut self) {
        let asks = sentence::unfinished(&self.rule.query.text).is_some_and(|(slot, _)| slot == Slot::Site);
        if !asks || self.rule.sites.is_some() || self.rule.files.is_empty() {
            return;
        }
        self.rule.sites = Some(Vec::new());
        let (root, files, search) = (self.rule.root.clone(), self.rule.files.clone(), self.rule.asked.clone());
        self.run(move |sorta, link| {
            let job = sorta_core::Job { cancelled: Some(&search), progress: None };
            let Ok(sites) = sorta.sites(&root, &files, &job) else { return };
            link.send(move |app| {
                if app.rule.open && std::sync::Arc::ptr_eq(&app.rule.asked, &search) {
                    app.rule.complete(&sites);
                    app.rule.sites = Some(sites);
                }
            });
        });
    }

    /// Why a rule can't be kept yet, if the box has words that it would leave out.
    pub fn refuse_left_over(&mut self) -> bool {
        if let Some(why) = self.rule.typed.as_ref().and_then(|typed| typed.elsewhere.clone()) {
            self.rule.error = Some(why);
            return true;
        }
        let words = self.rule.not_understood();
        if words.is_empty() {
            return false;
        }
        let words = words.join(tr(", "));
        self.rule.error = Some(t!(
            "Sorta didn\u{2019}t understand \u{201c}{words}\u{201d}. Change or clear it first.",
            words = words
        ));
        true
    }
}
