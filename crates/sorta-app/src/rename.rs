//! The Rename tab: one way to rename at a time, with what it needs.

use std::collections::BTreeMap;
use std::ops::Range;

use rune::{TextEdit, Tx};
use rune_kit::SelectState;
use sorta_core::Result;
use sorta_core::case::Case;
use sorta_core::names::{Block, FileType, Finder, Pattern, Recipe, Replace, split};

use crate::rows::file_name;
use crate::state::{App, sentence};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Way {
    #[default]
    CleanUp,
    Replace,
    Build,
}

impl Way {
    pub const ALL: [Way; 3] = [Way::CleanUp, Way::Replace, Way::Build];

    pub fn label(self) -> &'static str {
        match self {
            Way::CleanUp => "Clean up",
            Way::Replace => "Replace text",
            Way::Build => "Build a name",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Way::CleanUp => "way:clean",
            Way::Replace => "way:replace",
            Way::Build => "way:build",
        }
    }
}

/// The files that get a built name. Each kind has its own parts, and keeps its own name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    All,
    Photos,
    Music,
    Documents,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::All, Kind::Photos, Kind::Music, Kind::Documents];

    pub fn label(self) -> &'static str {
        match self {
            Kind::All => "All files",
            Kind::Photos => "Photos and videos",
            Kind::Music => "Music",
            Kind::Documents => "Documents",
        }
    }

    fn files(self) -> Option<FileType> {
        match self {
            Kind::All => None,
            Kind::Photos => Some(FileType::Photos),
            Kind::Music => Some(FileType::Music),
            Kind::Documents => Some(FileType::Documents),
        }
    }

    /// The kind that all of these endings are of.
    pub fn of(endings: &[String]) -> Kind {
        let fits = |kind: &Kind| {
            let files = kind.files();
            files.is_some_and(|files| endings.iter().all(|ending| files.includes(ending)))
        };
        Kind::ALL.into_iter().find(fits).filter(|_| !endings.is_empty()).unwrap_or_default()
    }

    /// The parts to offer. Any other can still be typed, as in `{day}`.
    pub fn blocks(self) -> &'static [Block] {
        use Block::*;
        match self {
            Kind::All => &[Date, Time, Year, Month, Day, FoundDate, Folder, Number, Name],
            Kind::Photos => &[Date, Time, Place, Region, Country, Camera, Folder, Number, Name],
            Kind::Music => &[Artist, Title, Album, Track, Year, Folder, Number, Name],
            Kind::Documents => &[Date, FoundDate, Year, Month, Title, Author, Folder, Number, Name],
        }
    }
}

fn capital(word: &str) -> String {
    word.get(..1).map(|first| first.to_uppercase() + &word[1..]).unwrap_or_default()
}

/// What a part is called on screen. A title is something else than the name of the file, so both say which one
/// they are.
pub fn part_name(block: Block, kind: Kind) -> String {
    match (block, kind) {
        (Block::Name, _) => "Current name".into(),
        (Block::Title, Kind::Music) => "Song title".into(),
        (Block::Title, Kind::Documents) => "Document title".into(),
        (Block::Title, _) => "Title inside the file".into(),
        (Block::FoundDate, _) => "Date in the text".into(),
        (Block::After(_), _) => "Words in the text".into(),
        _ => capital(block.word()),
    }
}

/// The first word of `{title|name}` or `{number:2}`.
fn first_word(block: &str) -> String {
    let inside = block.trim_matches(['{', '}']);
    inside.split(['|', ':']).next().unwrap_or_default().trim().to_lowercase()
}

/// What a piece says instead of `{title|name}`. Something that isn't a block has none.
fn piece_label(block: &str, kind: Kind) -> Option<String> {
    Pattern::parse(block).ok()?;
    let written = block.trim_matches(['{', '}']);
    let inside = written.to_lowercase();
    if let Some((word, digits)) = inside.split_once(':').filter(|(word, _)| word.trim() == "number") {
        let digits = digits.trim().parse().unwrap_or(1);
        return Some(format!("{} {:0digits$}", capital(word.trim()), 1));
    }
    // The words after `after:` keep their capitals.
    let part = |written: &str| match written.split_once(':') {
        Some((_, words)) => Some(format!("After \u{201c}{}\u{201d}", words.trim())),
        None => {
            let word = written.trim().to_lowercase();
            Block::ALL.into_iter().find(|block| block.word() == word).map(|block| part_name(block, kind))
        }
    };
    let names: Vec<_> = written.split('|').filter_map(part).collect();
    let (first, others) = names.split_first()?;
    let small = |name: &String| name[..1].to_lowercase() + &name[1..];
    Some(others.iter().fold(first.clone(), |all, name| format!("{all} or {}", small(name))))
}

fn is_separator(c: char) -> bool {
    matches!(c, ' ' | '-' | '_')
}

/// A pattern as people see it: text with a piece for each block. The id of a piece is its block as
/// it is written, such as `{title|name}`.
pub struct NameField {
    pub edit: TextEdit,
    /// The files it is for.
    pub kind: Kind,
    /// The text that last got pieces. Undo brings it back, and it must not turn into pieces again.
    typed: String,
}

impl NameField {
    pub fn new(pattern: &str, kind: Kind) -> Self {
        let edit = TextEdit::new(pattern).rich().allow_marks([]).allow_blocks([]);
        let mut field = NameField { edit, kind, typed: String::new() };
        field.make_pieces();
        field
    }

    /// Turns every block that was typed or pasted into a piece.
    pub fn make_pieces(&mut self) {
        if self.edit.text == self.typed {
            return;
        }
        let before = self.edit.text.clone();
        let mut from = 0;
        while let Some(end) = self.edit.text[from..].find('}').map(|at| from + at + 1) {
            let start = self.edit.text[from..end].rfind('{').map(|at| from + at);
            let block = start.map(|start| (start, self.edit.text[start..end].to_owned()));
            from = end;
            if let Some((start, block)) = block
                && let Some(label) = piece_label(&block, self.kind)
            {
                self.edit.replace_with_pill(start..end, block, &label);
                from = start + label.len();
                self.typed.clone_from(&before);
            }
        }
    }

    /// The name as people see it, in order: a piece, or the text between two.
    pub fn shown(&self) -> Vec<(&str, bool)> {
        let mut shown = Vec::new();
        let mut at = 0;
        for (range, _) in self.edit.pills() {
            shown.push((&self.edit.text[at..range.start], false));
            shown.push((&self.edit.text[range.clone()], true));
            at = range.end;
        }
        shown.push((&self.edit.text[at..], false));
        shown.retain(|(text, _)| !text.trim().is_empty());
        shown
    }

    /// The pattern as it is written in rules and for the command.
    pub fn pattern(&self) -> String {
        let mut out = String::new();
        let mut at = 0;
        for (range, block) in self.edit.pills() {
            out += &self.edit.text[at..range.start];
            out += block;
            at = range.end;
        }
        out + &self.edit.text[at..]
    }

    fn piece(&self, block: Block) -> Option<Range<usize>> {
        self.edit.pills().find(|(_, id)| first_word(id) == block.word()).map(|(range, _)| range)
    }

    pub fn has(&self, block: Block) -> bool {
        self.piece(block).is_some()
    }

    /// Whether the old name is somewhere in the new one.
    pub fn uses_name(&self) -> bool {
        let name = |part: &str| part.trim().eq_ignore_ascii_case(Block::Name.word());
        self.edit.pills().any(|(_, id)| id.trim_matches(['{', '}']).split('|').any(name))
    }

    /// Takes a part out, or puts it where the caret is.
    pub fn toggle(&mut self, block: Block) {
        if self.has(block) {
            while let Some(piece) = self.piece(block) {
                self.remove(piece);
            }
            return;
        }
        // Without a title or place, a file keeps its own name, unless that is in there anyway.
        let or_name = matches!(block, Block::Title | Block::Place) && !self.uses_name();
        let written = match block {
            _ if or_name => format!("{{{}|name}}", block.word()),
            // A file with no date in its text still has a date of its own.
            Block::FoundDate => format!("{{{}|date}}", block.word()),
            _ => format!("{{{}}}", block.word()),
        };
        let label = piece_label(&written, self.kind).unwrap_or_default();
        let (_, at) = self.edit.range();
        self.edit.set_selection(at, at);
        if self.edit.text[..at].chars().next_back().is_some_and(|c| !is_separator(c)) {
            self.edit.insert(" ");
        }
        self.edit.insert_pill(written, &label);
        let (_, at) = self.edit.range();
        if self.edit.text[at..].chars().next().is_some_and(|c| !is_separator(c)) {
            self.edit.insert(" ");
        }
    }

    /// Removes a piece, with what kept it apart from the one before it.
    fn remove(&mut self, piece: Range<usize>) {
        let text = &self.edit.text;
        let before = text[..piece.start].trim_end_matches(is_separator).len();
        let after = text.len() - text[piece.end..].trim_start_matches(is_separator).len();
        let (start, end) = if before == 0 { (0, after) } else { (before, piece.end) };
        self.edit.set_selection(start, end);
        self.edit.insert("");
    }
}

/// The name of one file while someone types it.
pub struct TypedName {
    pub path: String,
    /// The end of the name, such as `.pdf`, which stays.
    pub ending: String,
    pub text: TextEdit,
}

pub struct Rename {
    pub way: Way,
    /// Clean up: take out leftovers, and write dates one way.
    pub leftovers: bool,
    /// The letter case of names that are cleaned up or built.
    pub case: Option<Case>,
    pub case_menu: SelectState,
    pub find: TextEdit,
    pub with: TextEdit,
    pub regex: bool,
    /// Marks what was found in the names on screen.
    pub finder: Option<Finder>,
    pub kind: Kind,
    pub kind_menu: SelectState,
    /// One for each [`Kind`].
    fields: [NameField; 4],
    /// Also clean up the old name that a built name uses.
    pub clean: bool,
    /// Names that someone typed, by path.
    pub names: BTreeMap<String, String>,
    pub typing: Option<TypedName>,
    /// What is wrong with the name or the text to find.
    pub error: Option<String>,
}

impl Default for Rename {
    fn default() -> Self {
        let field = |kind: Kind| match kind.files() {
            Some(files) => NameField::new(files.pattern().as_str(), kind),
            None => NameField::new("{date} {name}", kind),
        };
        Rename {
            way: Way::default(),
            leftovers: true,
            case: None,
            case_menu: SelectState::default(),
            find: TextEdit::new(""),
            with: TextEdit::new(""),
            regex: false,
            finder: None,
            kind: Kind::default(),
            kind_menu: SelectState::default(),
            fields: Kind::ALL.map(field),
            clean: true,
            names: BTreeMap::new(),
            typing: None,
            error: None,
        }
    }
}

impl Rename {
    pub fn field(&self) -> &NameField {
        &self.fields[self.kind as usize]
    }

    pub fn field_mut(&mut self) -> &mut NameField {
        &mut self.fields[self.kind as usize]
    }

    pub fn recipe(&self) -> Result<Recipe> {
        if self.is_waiting() {
            return Ok(Recipe::default());
        }
        Ok(match self.way {
            Way::CleanUp => Recipe { clean: self.leftovers, case: self.case, ..Recipe::default() },
            Way::Replace => {
                let replace = Replace { find: self.find.text.clone(), with: self.with.text.clone(), regex: self.regex };
                Recipe { replace: Some(replace), ..Recipe::default() }
            }
            Way::Build => Recipe {
                files: self.kind.files(),
                clean: self.clean,
                pattern: Some(Pattern::parse(&self.field().pattern())?),
                case: self.case,
                ..Recipe::default()
            },
        })
    }

    /// Whether there is nothing to do yet.
    pub fn is_waiting(&self) -> bool {
        match self.way {
            Way::CleanUp => !self.leftovers && self.case.is_none(),
            Way::Replace => self.find.text.is_empty(),
            Way::Build => self.field().edit.text.trim().is_empty(),
        }
    }

    /// Marks what the list on screen is about. A mistake in it leaves the marks as they were.
    pub fn update_finder(&mut self) {
        let replace = Replace { find: self.find.text.clone(), with: String::new(), regex: self.regex };
        if let Ok(finder) = replace.finder() {
            self.finder = finder;
        }
    }

    /// The parts of an old name that will be replaced.
    pub fn found(&self, name: &str) -> Vec<Range<usize>> {
        let finder = self.finder.as_ref().filter(|_| self.way == Way::Replace);
        finder.map(|finder| finder.find(name)).unwrap_or_default()
    }

    /// Forgets what was about the files on screen.
    pub fn forget_files(&mut self) {
        self.names.clear();
        self.typing = None;
        self.error = None;
    }
}

impl App {
    pub fn set_way(&mut self, way: Way) {
        if self.is_applying() {
            return;
        }
        self.rename.way = way;
        self.rename.forget_files();
        self.preview();
    }

    pub fn set_kind(&mut self, kind: Kind) {
        if self.is_applying() {
            return;
        }
        self.rename.kind = kind;
        self.rename.forget_files();
        self.preview();
    }

    pub fn set_case(&mut self, case: Option<Case>) {
        self.rename.case = case;
        self.preview();
    }

    pub fn toggle_block(&mut self, block: Block) {
        self.rename.field_mut().toggle(block);
        self.preview();
    }

    /// The name was typed in.
    pub fn name_changed(&mut self) {
        self.rename.field_mut().make_pieces();
        self.preview();
    }

    /// Starts typing the name of the file that this change is about.
    pub fn type_name(&mut self, operation: usize, tx: &mut Tx) {
        let Some(op) = self.folder.plan.as_ref().and_then(|plan| plan.operations.get(operation)) else { return };
        let (stem, ending) = split(file_name(&op.destination));
        let text = TextEdit::new(stem);
        self.rename.typing = Some(TypedName { path: op.source.clone(), ending: ending.to_owned(), text });
        self.folder.version += 1;
        tx.focus("typed-name", true);
    }

    pub fn stop_typing(&mut self) {
        self.rename.typing = None;
        self.folder.version += 1;
    }

    /// Uses the typed name. Nothing typed brings back the proposed name, and the old name keeps the file as it is.
    pub fn use_typed_name(&mut self) {
        let Some(typed) = self.rename.typing.take() else { return };
        self.folder.version += 1;
        let stem = typed.text.text.trim();
        let name = format!("{stem}{}", typed.ending);
        let shown = self.folder.plan.iter().flat_map(|plan| &plan.operations).find(|op| op.source == typed.path);
        let Some(op) = shown else { return };
        if name == file_name(&op.destination) {
            return;
        }
        if name == file_name(&typed.path) {
            self.folder.unchecked.insert(op.id.clone());
            self.folder.left_out.insert(typed.path);
            return;
        }
        if stem.is_empty() {
            self.rename.names.remove(&typed.path);
        } else {
            self.rename.names.insert(typed.path, name);
        }
        self.preview();
    }

    /// Shows a mistake in what was typed, and leaves the list as it was.
    pub fn rename_mistake(&mut self, error: &sorta_core::Error) {
        self.rename.error = Some(sentence(error));
    }
}
