//! The rule editor, what a rule says in plain words, and trying a file on the rules.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use jiff::Zoned;
use rune::TextEdit;
use rune_kit::SelectState;
use sorta_core::Extras;
use sorta_core::conditions::Conditions;
use sorta_core::config::{Config, Matcher, Pattern as Word, Rule, kind, name_types, split_words};
use sorta_core::names::{Block, Pattern, Recipe};
use sorta_core::{Error, Job, Result, Trial, Verdict, shown};

use crate::rename::{Kind, NameField, part_name};
use crate::rows::file_name;
use crate::state::{App, Page, sentence};

/// Something a rule can ask about a file, in the order of the lines in the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ask {
    Type,
    /// Can be asked more than once, because every line has to fit.
    Name,
    NotName,
    OlderThan,
    LargerThan,
    SmallerThan,
    From,
    Text,
}

impl Ask {
    pub const ALL: [Ask; 8] =
        [Ask::Type, Ask::Name, Ask::NotName, Ask::OlderThan, Ask::LargerThan, Ask::SmallerThan, Ask::From, Ask::Text];

    pub fn key(self) -> &'static str {
        match self {
            Ask::Type => "type",
            Ask::Name => "name",
            Ask::NotName => "not",
            Ask::OlderThan => "older",
            Ask::LargerThan => "larger",
            Ask::SmallerThan => "smaller",
            Ask::From => "from",
            Ask::Text => "text",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Ask::Type => "Type",
            Ask::Name => "Name has",
            Ask::NotName => "Name without",
            Ask::OlderThan => "Older than",
            Ask::LargerThan => "Larger than",
            Ask::SmallerThan => "Smaller than",
            Ask::From => "Downloaded from",
            Ask::Text => "Text inside",
        }
    }

    /// For the button that adds it.
    pub fn short(self) -> &'static str {
        match self {
            Ask::Type => "Type",
            Ask::Name => "Also in the name",
            Ask::NotName => "Not in the name",
            Ask::OlderThan => "Age",
            Ask::LargerThan => "Larger",
            Ask::SmallerThan => "Smaller",
            Ask::From => "Website",
            Ask::Text => "Text inside",
        }
    }

    pub fn placeholder(self) -> &'static str {
        match self {
            Ask::Type => ".pdf, .docx or images",
            Ask::Name => "invoice, receipt",
            Ask::NotName => "draft",
            Ask::OlderThan => "30 days",
            Ask::LargerThan => "100 MB",
            Ask::SmallerThan => "1 MB",
            Ask::From => "example.com",
            Ask::Text => "account statement",
        }
    }
}

/// One line of the editor. A file has to fit all of them.
pub struct Line {
    pub ask: Ask,
    pub edit: TextEdit,
    pub key: String,
    /// The lines for the type and the name are always there, and can be left empty.
    pub fixed: bool,
}

/// Whether the folder gets a subfolder for each month, and so on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Split {
    #[default]
    None,
    Year,
    Month,
    Day,
}

impl Split {
    pub const ALL: [Split; 4] = [Split::None, Split::Year, Split::Month, Split::Day];

    pub fn label(self) -> &'static str {
        match self {
            Split::None => "None",
            Split::Year => "One for each year",
            Split::Month => "One for each month",
            Split::Day => "One for each day",
        }
    }

    fn ending(self) -> &'static str {
        match self {
            Split::None => "",
            Split::Year => "/{year}",
            Split::Month => "/{year}-{month}",
            Split::Day => "/{date}",
        }
    }

    /// Takes the subfolder off a folder. Any other way to write dates stays as it is.
    fn of(folder: &str) -> (&str, Split) {
        let found = Split::ALL[1..].iter().find_map(|split| {
            let base = folder.strip_suffix(split.ending())?;
            (!base.is_empty() && !base.contains('{')).then_some((base, *split))
        });
        found.unwrap_or((folder, Split::None))
    }
}

/// What happens to the names of the files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Naming {
    #[default]
    Keep,
    CleanUp,
    Build,
}

impl Naming {
    pub const ALL: [Naming; 3] = [Naming::Keep, Naming::CleanUp, Naming::Build];

    pub fn label(self) -> &'static str {
        match self {
            Naming::Keep => "Keep",
            Naming::CleanUp => "Clean up",
            Naming::Build => "Build a name",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Naming::Keep => "naming:keep",
            Naming::CleanUp => "naming:clean",
            Naming::Build => "naming:build",
        }
    }
}

/// What the rule does to some files.
pub struct Preview {
    /// How many files on screen it fits, or `None` if there is no list to look at.
    pub count: Option<usize>,
    /// Some of them, as they are called now, with the folder and name they get.
    pub files: Vec<(String, String)>,
}

/// The rule being added or changed.
pub struct RuleEditor {
    pub open: bool,
    pub index: Option<usize>,
    /// It is a template, and not a rule of the folder on the page.
    pub template: bool,
    pub lines: Vec<Line>,
    next: usize,
    /// What the rule is called. While it is empty, the rule goes by its folder.
    pub title: TextEdit,
    pub folder: TextEdit,
    pub split: Split,
    pub split_menu: SelectState,
    /// The files go to the Trash instead of a folder.
    pub trash: bool,
    pub naming: Naming,
    pub name: NameField,
    /// Also clean up the current name that a built one uses.
    pub clean: bool,
    /// The folder that also gets a copy, if the rule has one.
    pub copy_to: Option<TextEdit>,
    /// Also unzip each .zip.
    pub unzip: bool,
    /// The command to run on each file, if the rule has one.
    pub run: Option<TextEdit>,
    pub preview: Option<Preview>,
    /// The files of the preview are listed.
    pub listing: bool,
    /// Stops the work on `preview` when something else was typed.
    search: Arc<AtomicBool>,
    /// A file that was dropped on the editor, and why the rule doesn't fit it.
    pub tried: Option<PathBuf>,
    pub misfit: Option<String>,
    pub error: Option<String>,
    /// What just happened to it.
    pub note: Option<&'static str>,
}

impl Default for RuleEditor {
    fn default() -> Self {
        let line = |ask, key: &str| Line { ask, edit: TextEdit::default(), key: key.into(), fixed: true };
        RuleEditor {
            open: false,
            index: None,
            template: false,
            lines: vec![line(Ask::Type, "rule-type"), line(Ask::Name, "rule-words")],
            next: 0,
            title: TextEdit::default(),
            folder: TextEdit::default(),
            split: Split::default(),
            split_menu: SelectState::default(),
            trash: false,
            naming: Naming::default(),
            name: NameField::new("{date} {name}", Kind::All),
            clean: false,
            copy_to: None,
            unzip: false,
            run: None,
            preview: None,
            listing: false,
            search: Arc::default(),
            tried: None,
            misfit: None,
            error: None,
            note: None,
        }
    }
}

impl RuleEditor {
    /// The editor as it shows this rule.
    pub fn of(rule: &Rule) -> Self {
        let mut editor = RuleEditor::default();
        let text = |words: &[Matcher]| words.iter().map(Matcher::text).collect::<Vec<_>>().join(", ");
        let mut not = Vec::new();
        for words in &rule.words {
            let is_type = words.iter().all(Matcher::is_type) && editor.lines[0].edit.text.is_empty();
            match words.as_slice() {
                [one] if one.negate => not.push(one.text().trim_start_matches('!').to_owned()),
                words if is_type => editor.lines[0].edit = TextEdit::new(text(words)),
                words if editor.lines[1].edit.text.is_empty() => editor.lines[1].edit = TextEdit::new(text(words)),
                words => _ = editor.add(Ask::Name, &text(words)),
            }
        }
        let only_if = &rule.only_if;
        let asks = [
            (Ask::NotName, not.join(", ")),
            (Ask::OlderThan, only_if.older_than.map(|age| age.to_string()).unwrap_or_default()),
            (Ask::LargerThan, only_if.larger_than.map(|size| size.to_string()).unwrap_or_default()),
            (Ask::SmallerThan, only_if.smaller_than.map(|size| size.to_string()).unwrap_or_default()),
            (Ask::From, only_if.from.join(", ")),
            (Ask::Text, only_if.text.join(", ")),
        ];
        for (ask, text) in asks.iter().filter(|(_, text)| !text.is_empty()) {
            editor.add(*ask, text);
        }
        let (folder, split) = Split::of(&rule.folder);
        (editor.folder, editor.split) = (TextEdit::new(folder), split);
        editor.title = TextEdit::new(rule.name.clone().unwrap_or_default());
        editor.trash = rule.trash;
        editor.clean = rule.names.clean;
        editor.copy_to = rule.also.copy_to.as_deref().map(TextEdit::new);
        editor.unzip = rule.also.unzip;
        editor.run = rule.also.run.as_deref().map(TextEdit::new);
        editor.naming = match &rule.names.pattern {
            Some(pattern) => {
                editor.name = NameField::new(pattern.as_str(), editor.kind());
                Naming::Build
            }
            None if rule.names.clean => Naming::CleanUp,
            None => Naming::Keep,
        };
        editor
    }

    /// Adds a line below the others of its kind, and says what its key is.
    fn add(&mut self, ask: Ask, text: &str) -> String {
        self.next += 1;
        let key = if ask == Ask::Name { format!("ask:name-{}", self.next) } else { format!("ask:{}", ask.key()) };
        let at = self.lines.iter().rposition(|line| line.ask <= ask).map_or(0, |last| last + 1);
        self.lines.insert(at, Line { ask, edit: TextEdit::new(text), key: key.clone(), fixed: false });
        key
    }

    pub fn line_mut(&mut self, key: &str) -> Option<&mut TextEdit> {
        self.lines.iter_mut().find(|line| line.key == key).map(|line| &mut line.edit)
    }

    /// What can still be asked.
    pub fn left(&self) -> impl Iterator<Item = Ask> {
        let asked = |ask: Ask| self.lines.iter().any(|line| line.ask == ask);
        Ask::ALL.into_iter().filter(move |ask| *ask == Ask::Name || !asked(*ask))
    }

    /// The kind of files that the types are of. It decides which parts a name can have.
    fn kind(&self) -> Kind {
        let types = Matcher::types(&self.lines[0].edit.text).unwrap_or_default();
        Kind::of(&types.iter().map(Matcher::text).collect::<Vec<_>>())
    }

    /// The part of the rule that says which files it is for.
    /// A line that was added and is still empty is a mistake once the rule is saved.
    fn question(&self, finished: bool) -> Result<(Vec<Vec<Matcher>>, Conditions)> {
        let mut words = Vec::new();
        let mut only_if = Conditions::default();
        for line in &self.lines {
            let text = line.edit.text.trim();
            if text.is_empty() && (line.fixed || !finished) {
                continue;
            }
            if text.is_empty() {
                let title = line.ask.title().to_lowercase();
                return Err(Error::new("invalid_condition", format!("fill in \u{201c}{title}\u{201d}, or remove it")));
            }
            let list = || split_words(text).map(str::to_owned).collect();
            match line.ask {
                Ask::Type => words.push(Matcher::types(text)?),
                Ask::Name => words.push(Matcher::list(text)?),
                Ask::NotName => {
                    for mut word in Matcher::list(text)? {
                        word.negate = true;
                        words.push(vec![word]);
                    }
                }
                Ask::OlderThan => only_if.older_than = Some(text.parse()?),
                Ask::LargerThan => only_if.larger_than = Some(text.parse()?),
                Ask::SmallerThan => only_if.smaller_than = Some(text.parse()?),
                Ask::From => only_if.from = list(),
                Ask::Text => only_if.text = list(),
            }
        }
        Ok((words, only_if))
    }

    fn names(&self) -> Result<Recipe> {
        Ok(match self.naming {
            _ if self.trash => Recipe::default(),
            Naming::Keep => Recipe::default(),
            Naming::CleanUp => Recipe { clean: true, ..Recipe::default() },
            Naming::Build => {
                let pattern = Pattern::parse(&self.name.pattern())?;
                Recipe { clean: self.clean && self.name.uses_name(), pattern: Some(pattern), ..Recipe::default() }
            }
        })
    }

    /// The folder with its subfolders, if there is one yet.
    pub fn place(&self) -> Option<String> {
        let folder = self.folder.text.trim().trim_end_matches('/');
        (!folder.is_empty()).then(|| format!("{folder}{}", self.split.ending()))
    }

    /// What the rule is called without a name.
    pub fn usual_title(&self) -> String {
        place_of(&Rule { folder: self.place().unwrap_or_default(), trash: self.trash, ..Rule::default() })
    }

    /// The rule as it is now. Without a folder, `unnamed` stands for it.
    pub fn rule(&self, unnamed: &str, off: bool) -> Result<Rule> {
        let (words, only_if) = self.question(unnamed.is_empty())?;
        let folder = self.place().unwrap_or_else(|| unnamed.to_owned());
        if folder.is_empty() && !self.trash {
            return Err(Error::new("invalid_config", "choose a folder for these files"));
        }
        let name = Some(self.title.text.clone()).filter(|name| name.trim() != self.usual_title());
        let run = self.run.as_ref().filter(|_| !self.trash).map(|edit| edit.text.trim().to_owned());
        let copy_to = self.copy_to.as_ref().map(|edit| edit.text.trim().to_owned());
        let also = Extras { copy_to, unzip: self.unzip, run };
        let rule = Rule { name, folder, trash: self.trash, off, words, only_if, names: self.names()?, also };
        rule.checked()
    }

    /// The rule to show, or what is wrong with it so far.
    pub fn draft(&self) -> Result<Rule> {
        self.rule(NEW_FOLDER, false)
    }

    /// Whether nothing says yet which files it is for.
    pub fn is_blank(&self) -> bool {
        self.lines.iter().all(|line| line.edit.text.trim().is_empty())
    }

    /// Writes out words such as `images` that are complete, so that people see and can change what they mean.
    fn spell_out(&mut self, finished: bool) {
        let text = &self.lines[0].edit.text;
        let done = if finished { text.len() } else { text.rfind(',').unwrap_or(0) };
        let (words, rest) = text.split_at(done);
        if !split_words(words).any(|word| kind(word).is_some()) {
            return;
        }
        let Ok(types) = Matcher::types(words) else { return };
        let types: Vec<_> = types.iter().map(Matcher::text).collect();
        self.lines[0].edit = TextEdit::new(types.join(", ") + rest);
    }
}

pub const NEW_FOLDER: &str = "New folder";

impl App {
    /// Opens the editor for a new rule, for a file like this one if there is one.
    pub fn new_rule(&mut self, like: Option<&str>) {
        let mut editor = RuleEditor { open: true, ..RuleEditor::default() };
        if let Some(rel) = like {
            self.load_rules(Some(self.folder.path.clone()));
            let name = file_name(rel);
            match name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()) {
                Some((_, ending)) => editor.lines[0].edit = TextEdit::new(format!(".{ending}")),
                None => editor.lines[1].edit = TextEdit::new(name),
            }
        } else if self.page != Page::Rules {
            // From another page, it is for the folder on screen, if there is one.
            let here = (self.page == Page::Folder).then(|| self.folder.path.clone());
            self.load_rules(here.or_else(|| self.folder_for_rules()));
        }
        if self.rules.document.is_none() {
            return;
        }
        self.rule = editor;
        self.try_rule();
    }

    pub fn change_rule(&mut self, index: usize) {
        let Some(rule) = self.rules.document.as_ref().and_then(|doc| doc.config.rules.get(index)) else { return };
        self.rule = RuleEditor { open: true, index: Some(index), ..RuleEditor::of(rule) };
        self.try_rule();
    }

    pub fn close_rule(&mut self) {
        self.rule.search.store(true, Ordering::Relaxed);
        // Back to where it was opened from.
        self.templates.open |= self.rule.template;
        self.rule = RuleEditor::default();
    }

    pub fn save_rule(&mut self) {
        let index = self.rule.index;
        if let (true, Some(index)) = (self.rule.template, index) {
            let saved = self.rule.rule("", false).and_then(|rule| self.save_template(index, rule));
            match saved {
                Ok(()) => self.close_rule(),
                Err(e) => self.rule.error = Some(sentence(&e)),
            }
            return;
        }
        let old = index.and_then(|i| self.rules.document.as_ref()?.config.rules.get(i));
        let (off, command) = (old.is_some_and(|old| old.off), old.and_then(|old| old.also.run.clone()));
        let result = self.rule.rule("", off).and_then(|rule| {
            // Someone who typed a command here wants it to run. One that was only saved again keeps waiting.
            if let Some(new) = &rule.also.run
                && command.as_ref() != Some(new)
            {
                self.sorta.allow_command(new, true)?;
            }
            self.save_rules(|config| match index {
                Some(index) => config.replace(index, rule),
                None => config.add(rule),
            })
        });
        match result {
            Ok(()) => self.close_rule(),
            Err(e) => self.rule.error = Some(sentence(&e)),
        }
    }

    /// Puts a folder that someone picked into the editor. One inside the folder of the rules is written from there.
    pub fn choose_place(&mut self, path: &Path) {
        let root = self.rules.root.clone().unwrap_or_else(|| self.folder.path.clone());
        let inside = path.strip_prefix(&root).ok().filter(|rest| !self.rule.template && !rest.as_os_str().is_empty());
        let place = inside.map_or_else(|| shown(&path.to_string_lossy()), |rest| rest.to_string_lossy().into_owned());
        self.rule.folder = TextEdit::new(if cfg!(windows) { place.replace('\\', "/") } else { place });
        self.try_rule();
    }

    /// Adds a line, and says what its key is.
    pub fn add_ask(&mut self, ask: Ask) -> String {
        let key = self.rule.add(ask, "");
        self.try_rule();
        key
    }

    pub fn remove_line(&mut self, key: &str) {
        self.rule.lines.retain(|line| line.fixed || line.key != key);
        self.try_rule();
    }

    /// The types were typed in, or the field was left.
    pub fn types_changed(&mut self, finished: bool) {
        self.rule.spell_out(finished);
        self.try_rule();
    }

    pub fn toggle_rule_block(&mut self, block: Block) {
        self.rule.name.toggle(block);
        self.try_rule();
    }

    /// Finds the files on screen that the rule would catch, and what becomes of some of them. That can mean
    /// reading files, so it happens elsewhere.
    pub fn try_rule(&mut self) {
        /// As many as there is room for.
        const SHOWN: usize = 4;
        let editor = &mut self.rule;
        editor.search.store(true, Ordering::Relaxed);
        editor.search = Arc::default();
        editor.name.make_pieces();
        editor.note = None;
        let kind = editor.kind();
        if kind != editor.name.kind {
            editor.name = NameField::new(&editor.name.pattern(), kind);
        }
        // Someone who picked no parts yet, or is still typing a word, made no mistake.
        let unfinished = editor.name.edit.text.trim().is_empty();
        editor.error = editor.names().err().filter(|_| !unfinished).map(|e| sentence(&e));
        let Ok(rule) = editor.draft() else {
            (editor.preview, editor.misfit) = (None, None);
            return;
        };
        let on_screen = self.folder.plan.as_ref().map(|plan| {
            plan.operations.iter().map(|op| &op.source).chain(&plan.unmatched).cloned().collect::<Vec<_>>()
        });
        let (root, search, tried) = (self.folder.path.clone(), editor.search.clone(), editor.tried.clone());
        self.run(move |sorta, link| {
            let job = Job { cancelled: Some(&search), progress: None };
            let found = on_screen.map(|files| sorta.matches(&root, &files, &rule, &job));
            let Ok(found) = found.transpose() else { return };
            let mut some: Vec<String> = found.iter().flatten().take(SHOWN).cloned().collect();
            let mut from = root;
            let mut misfit = None;
            if let Some((path, folder)) = tried.as_ref().and_then(|path| Some((path, path.parent()?))) {
                let only = Config { rules: vec![rule.clone()], ..Config::default() };
                misfit = match sorta.try_rules(path, &only) {
                    Ok(trial) => trial.verdicts.into_iter().find_map(|verdict| match verdict {
                        Verdict::No(why) => Some(why),
                        _ => None,
                    }),
                    Err(e) => Some(e.to_string()),
                };
                (from, some) = (folder.to_owned(), vec![file_name(&path.to_string_lossy()).to_owned()]);
                some.retain(|_| misfit.is_none());
            }
            let places = sorta.places(&from, &some, &rule).unwrap_or_default();
            let whole = |rel: &String| from.join(rel).to_string_lossy().into_owned();
            let files: Vec<_> = some.iter().map(whole).zip(places).collect();
            let preview = Preview { count: found.map(|found| found.len()), files };
            let search = search.clone();
            link.send(move |app| {
                // Something else may have been typed since.
                if app.rule.open && Arc::ptr_eq(&app.rule.search, &search) {
                    (app.rule.preview, app.rule.misfit) = (Some(preview), misfit);
                }
            });
        });
    }

    // Trying a file

    /// Whether a file that is dropped now is meant for the rules on screen.
    pub fn takes_tries(&self) -> bool {
        self.rule.open || self.page == Page::Rules && self.rules.document.is_some()
    }

    /// Shows what the rules on screen would do with a file. It stays where it is.
    pub fn try_file(&mut self, path: PathBuf) {
        if self.rule.open {
            self.rule.tried = Some(path);
            self.try_rule();
        } else {
            self.rules.tried = Some(path);
            self.try_rules();
        }
    }

    pub fn stop_trying(&mut self) {
        (self.rules.tried, self.rules.trial) = (None, None);
        if self.rule.tried.take().is_some() {
            self.try_rule();
        }
    }

    pub fn try_rules(&mut self) {
        // Until the answer is there, the old one could be about other rules.
        self.rules.trial = None;
        let (Some(path), Some(document)) = (self.rules.tried.clone(), &self.rules.document) else { return };
        let config = document.config.clone();
        self.run(move |sorta, link| {
            let result = sorta.try_rules(&path, &config);
            link.send(move |app| {
                let rules = app.rules.document.as_ref().map_or(0, |document| document.config.rules.len());
                match result {
                    _ if app.rules.tried.as_ref() != Some(&path) => {}
                    Ok(trial) => app.rules.trial = Some(trial).filter(|trial| trial.verdicts.len() == rules),
                    Err(e) => {
                        app.rules.tried = None;
                        app.rules.error = Some(sentence(&e));
                    }
                }
            });
        });
    }
}

// In plain words

fn quoted(word: &Matcher) -> String {
    let text = word.text();
    let text = text.trim_start_matches('!');
    match &word.pattern {
        Word::Regex(regex) => format!("a match for {regex}"),
        Word::Extension(_) => format!("{text} at the end"),
        _ => format!("\u{201c}{text}\u{201d}"),
    }
}

/// One thing that a rule asks of a file. One of the words is enough.
pub struct Need {
    pub title: &'static str,
    pub words: Vec<String>,
    /// The file must have none of the words instead.
    pub not: bool,
}

/// All that a rule asks, for the picture of it.
pub fn needs(rule: &Rule) -> Vec<Need> {
    let (mut types, mut names, mut without) = (Vec::new(), Vec::new(), Vec::new());
    let need = |title, words| Need { title, words, not: false };
    for words in &rule.words {
        match words.as_slice() {
            [Matcher { pattern: Word::CatchAll, negate: false }] => {}
            [one] if one.negate => without.push(one.text().trim_start_matches('!').to_owned()),
            words if types.is_empty() && words.iter().all(Matcher::is_type) => {
                let types_of = name_types(&words.iter().map(Matcher::text).collect::<Vec<_>>());
                let plain = |name: &String| if name.starts_with('.') { name.clone() } else { name.to_lowercase() };
                types.push(need("Type", types_of.iter().map(plain).collect()));
            }
            words => {
                let say = |word: &Matcher| if word.negate { format!("not {}", &word.text()[1..]) } else { word.text() };
                names.push(need("In the name", words.iter().map(say).collect()));
            }
        }
    }
    let only_if = &rule.only_if;
    let without = (!without.is_empty()).then_some(Need { title: "Not in the name", words: without, not: true });
    let limits = [
        ("Older than", only_if.older_than.map(|age| age.to_string())),
        ("Larger than", only_if.larger_than.map(|size| size.to_string())),
        ("Smaller than", only_if.smaller_than.map(|size| size.to_string())),
    ];
    let limits = limits.into_iter().filter_map(|(title, limit)| Some(need(title, vec![limit?])));
    let lists = [("Downloaded from", &only_if.from), ("Text inside", &only_if.text)];
    let lists =
        lists.into_iter().filter(|(_, words)| !words.is_empty()).map(|(title, words)| need(title, words.clone()));
    types.into_iter().chain(names).chain(without).chain(limits).chain(lists).collect()
}

fn join(words: &[String], last: &str) -> String {
    match words {
        [some @ .., one] if !some.is_empty() => format!("{} {last} {one}", some.join(", ")),
        _ => words.concat(),
    }
}

/// Which files a rule is for, such as `.pdf files with “invoice” in the name, older than 30 days`.
fn files_of(rule: &Rule) -> String {
    describe(rule, |kind| kind.to_lowercase())
}

/// The same for the list of rules, where a kind says that it stands for a number of types.
pub fn files_in_list(rule: &Rule) -> String {
    let count = |name: &str| {
        let one = name.to_lowercase();
        format!("{} {} types", kind(name).map_or(0, <[_]>::len), one.trim_end_matches('s'))
    };
    let text = describe(rule, count);
    // The other words are enough there.
    let text = text.strip_prefix("Files with ").map(str::to_owned).unwrap_or(text);
    text.get(..1).map(|first| first.to_uppercase() + &text[1..]).unwrap_or(text)
}

/// Every type and word of a rule.
pub fn exact_words(rule: &Rule) -> String {
    let lists = rule.words.iter().map(|words| words.iter().map(Matcher::text).collect::<Vec<_>>().join(", "));
    lists.chain(rule.only_if.describe()).collect::<Vec<_>>().join("\n")
}

fn describe(rule: &Rule, say_kind: impl Fn(&str) -> String) -> String {
    if rule.is_fallback() {
        return "Everything else".into();
    }
    let mut types = None;
    let (mut with, mut without) = (Vec::new(), Vec::new());
    for words in &rule.words {
        match words.as_slice() {
            [one] if one.negate => without.push(quoted(one)),
            words if types.is_none() && words.iter().all(Matcher::is_type) => types = Some(words),
            words => with.push(join(&words.iter().map(quoted).collect::<Vec<_>>(), "or")),
        }
    }
    let mut text = match types {
        Some(types) => {
            let types = name_types(&types.iter().map(Matcher::text).collect::<Vec<_>>());
            let is_kind = |name: &&String| !name.starts_with('.');
            let kinds: Vec<_> = types.iter().filter(is_kind).map(|name| say_kind(name)).collect();
            let endings: Vec<_> = types.iter().filter(|name| !is_kind(name)).cloned().collect();
            let endings = (!endings.is_empty()).then(|| join(&endings, "or") + " files");
            join(&kinds.into_iter().chain(endings).collect::<Vec<_>>(), "and")
        }
        None => "Files".into(),
    };
    if !with.is_empty() {
        text += &format!(" with {} in the name", with[0]);
        text += &with[1..].iter().map(|words| format!(", and also {words}")).collect::<String>();
    }
    if !without.is_empty() {
        let but = if with.is_empty() { " without" } else { ", but not" };
        text += &format!("{but} {}", join(&without, "or"));
        text += if with.is_empty() { " in the name" } else { "" };
    }
    let only_if = rule.only_if.describe();
    if !only_if.is_empty() {
        let plain = text == "Files";
        text += if plain { " " } else { ", " };
        text += &only_if.join(", ");
    }
    text
}

/// Where a rule puts files, such as `Archive by month`.
pub fn place_of(rule: &Rule) -> String {
    if rule.trash {
        return rule.place().to_owned();
    }
    let (folder, split) = Split::of(&rule.folder);
    match split {
        Split::None => folder.replace(['{', '}'], ""),
        Split::Year => format!("{folder} by year"),
        Split::Month => format!("{folder} by month"),
        Split::Day => format!("{folder} by day"),
    }
}

/// What a rule is called: its name, or else where it puts files.
pub fn title_of(rule: &Rule) -> String {
    rule.name.clone().unwrap_or_else(|| place_of(rule))
}

/// What else the rule does, in a few words each, so that nobody is surprised by a copy or a command.
pub fn also_words(rule: &Rule) -> Vec<String> {
    let also = [
        rule.also.copy_to.as_ref().map(|folder| format!("Copy in {folder}")),
        rule.also.unzip.then(|| "Unzipped".to_owned()),
        rule.also.run.as_ref().map(|_| "Runs a command".to_owned()),
    ];
    also.into_iter().flatten().collect()
}

/// The whole rule in one sentence.
pub fn rule_sentence(rule: &Rule) -> String {
    let files = files_of(rule);
    // It is in the middle of the sentence here.
    let files = files.get(..1).map(|first| first.to_lowercase() + &files[1..]).unwrap_or(files);
    let to = if rule.trash { "the Trash".to_owned() } else { Split::of(&rule.folder).0.replace(['{', '}'], "") };
    let each = match Split::of(&rule.folder).1 {
        Split::None => "",
        _ if rule.trash => "",
        Split::Year => ", in a folder for each year",
        Split::Month => ", in a folder for each month",
        Split::Day => ", in a folder for each day",
    };
    let names = match &rule.names {
        Recipe { pattern: Some(_), .. } => ", with a new name",
        Recipe { clean: true, .. } => ", with a clean name",
        _ => "",
    };
    let comma = if files.contains(',') { "," } else { "" };
    let copy = rule.also.copy_to.as_ref().map(|folder| format!(", with a copy in {folder}")).unwrap_or_default();
    let then = match (rule.also.unzip, rule.also.run.is_some()) {
        (true, true) => ", then unzip them and run a command",
        (true, false) => ", then unzip them",
        (false, true) => ", then run a command on them",
        (false, false) => "",
    };
    format!("Move {files}{comma} to {to}{each}{names}{copy}{then}.")
}

/// The words that a name must have, as someone could write them.
fn sample_stem(rule: &Rule) -> Option<String> {
    let word = |words: &Vec<Matcher>| {
        words.iter().find_map(|word| match &word.pattern {
            Word::Keyword(text) if !word.negate => Some(text.clone()),
            _ => None,
        })
    };
    let stem = rule.words.iter().filter_map(word).collect::<Vec<_>>().join(" ");
    let first = stem.chars().next()?;
    Some(first.to_uppercase().chain(stem.chars().skip(1)).collect())
}

fn sample_ending(rule: &Rule) -> Option<String> {
    rule.words.iter().flatten().find(|word| word.is_type()).map(Matcher::text)
}

fn sample_name(rule: &Rule, pattern: &Pattern, stem: &str) -> String {
    let now = Zoned::now();
    let kind = Kind::of(&sample_ending(rule).into_iter().collect::<Vec<_>>());
    let folder = rule.folder_on(now.date());
    pattern.sample(|block| match block {
        Block::Name => stem.to_owned(),
        Block::Date | Block::FoundDate => now.date().to_string(),
        Block::Time => format!("{:02}.{:02}", now.hour(), now.minute()),
        Block::Year => format!("{:04}", now.year()),
        Block::Month => format!("{:02}", now.month()),
        Block::Day => format!("{:02}", now.day()),
        Block::Folder => file_name(&folder).to_owned(),
        block => part_name(block, kind),
    })
}

/// What the names look like that a rule gives, such as `2026-12 Invoice.pdf`.
pub fn names_like(rule: &Rule) -> Option<String> {
    let pattern = rule.names.pattern.as_ref()?;
    let stem = sample_stem(rule).unwrap_or_else(|| part_name(Block::Name, Kind::All));
    Some(sample_name(rule, pattern, &stem) + &sample_ending(rule).unwrap_or_default())
}

/// The folders on the way to a rule's files, as they are called today. Some get a new one for each month, and so on.
pub fn folders(place: &str) -> Vec<(String, Option<&'static str>)> {
    let today = Rule { folder: place.to_owned(), ..Rule::default() }.folder_on(Zoned::now().date());
    let each = |part: &str| {
        let has = |block: Block| part.contains(&format!("{{{}}}", block.word()));
        match part {
            _ if has(Block::Date) || has(Block::Day) => Some("one for each day"),
            _ if has(Block::Month) => Some("one for each month"),
            _ if has(Block::Year) => Some("one for each year"),
            _ => None,
        }
    };
    // The way to a folder somewhere else starts at the home folder or the disk.
    let steps = place.split('/').zip(today.split('/')).filter(|(part, _)| !part.is_empty() && *part != "~");
    steps.map(|(part, name)| (name.to_owned(), each(part))).collect()
}

/// What the rules do with a file that was tried, in one sentence.
pub fn trial_sentence(trial: &Trial, config: &Config) -> String {
    let name = &trial.name;
    if let Some(pattern) = &trial.ignored {
        return format!("{name} stays where it is, because Sorta never touches {pattern}");
    }
    if let Some(why) = &trial.blocked {
        return format!("{name} stays where it is: {why}");
    }
    let rule = trial.verdicts.iter().position(|verdict| *verdict == Verdict::Takes).map(|i| &config.rules[i]);
    match (&trial.place, rule) {
        (Some(_), Some(rule)) if rule.trash => format!("{name} goes to the Trash"),
        (Some(place), _) => {
            let (folder, new) = place.rsplit_once('/').unwrap_or(("", place));
            let named = if new == name { String::new() } else { format!(" as {new}") };
            format!("{name} goes to {folder}{named}")
        }
        _ => format!("{name} stays where it is, because no rule fits it"),
    }
}

/// Why, next to the rule.
pub fn verdict_words(verdict: &Verdict) -> String {
    match verdict {
        Verdict::Takes => "Takes it".into(),
        Verdict::TooLate => "Fits too, but a rule above takes it".into(),
        Verdict::No(why) => {
            let mut why = why.chars();
            why.next().map(|first| first.to_uppercase().chain(why).collect()).unwrap_or_default()
        }
    }
}

/// Whether the names of a file differ in more than the folder.
pub fn new_name<'a>(old: &str, place: &'a str) -> Option<&'a str> {
    let new = file_name(place);
    (new != file_name(old)).then_some(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(text: &str) -> Vec<Rule> {
        let config = Config::parse(&format!("top_rule_wins: true\nrules:\n{text}")).unwrap();
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
        config.rules
    }

    const RULES: &str = "
  - {folder: Papers, keywords: [.pdf]}
  - {folder: Mixed, keywords: [.pdf, invoice, 'regex(^a{1,2})']}
  - {folder: Acme, all_of: [[.pdf, .docx], [invoice, bill], [acme], ['!draft'], ['!old']], older_than: 30 days}
  - {folder: Tax, keywords: [tax, .pdf, .old], match: all, clean: true}
  - {folder: 'Shots/{year}-{month}', keywords: [screenshot], rename: '{date} {name}', clean: true}
  - {folder: '{year}/{month}', larger_than: 1 GB, from: [a.com, b.com]}
  - {trash: true, keywords: ['!keep']}
  - {folder: Off, name: Notes I keep, keywords: [.txt], priority: -1}
  - {folder: Rest, catch_all: true}";

    #[test]
    fn the_editor_never_changes_what_a_rule_means() {
        for rule in rules(RULES) {
            let again = RuleEditor::of(&rule).rule("", rule.off).unwrap();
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
    fn rules_are_said_in_plain_words() {
        let said: Vec<_> = rules(RULES).iter().map(rule_sentence).collect();
        assert_eq!(
            said,
            [
                "Move .pdf files to Papers.",
                "Move files with .pdf at the end, \u{201c}invoice\u{201d} or a match for ^a{1,2} in the name, to Mixed.",
                "Move .pdf or .docx files with \u{201c}invoice\u{201d} or \u{201c}bill\u{201d} in the name, \
                 and also \u{201c}acme\u{201d}, but not \u{201c}draft\u{201d} or \u{201c}old\u{201d}, \
                 older than 30 days, to Acme.",
                "Move .pdf files with \u{201c}tax\u{201d} in the name, and also .old at the end, to Tax, \
                 with a clean name.",
                "Move files with \u{201c}screenshot\u{201d} in the name to Shots, in a folder for each month, \
                 with a new name.",
                "Move files larger than 1 GB, from a.com or b.com, to year/month.",
                "Move files without \u{201c}keep\u{201d} in the name to the Trash.",
                "Move .txt files to Off.",
                "Move everything else to Rest.",
            ]
        );
        let all =
            rules("  - {folder: A, keywords: [.psd, .jpg, .jpeg, .png, .gif, .webp, .heic, .svg, .tif, .tiff, .bmp]}");
        assert_eq!(files_in_list(&all[0]), "10 image types and .psd files");
        assert_eq!(rule_sentence(&all[0]), "Move images and .psd files to A.");
    }
}
