//! The Rename tab: one way to rename at a time, with what it needs.

use std::collections::{BTreeMap, HashSet};

use rune::{TextEdit, Tx};
use sorta_core::Result;
use sorta_core::case::Case;
use sorta_core::names::{Block, FileType, Pattern, Recipe, Replace, split};

use crate::rows::file_name;
use crate::state::{App, sentence};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Way {
    #[default]
    CleanUp,
    Photos,
    Music,
    Documents,
    Pattern,
    Replace,
    Case,
}

impl Way {
    pub const ALL: [Way; 7] =
        [Way::CleanUp, Way::Photos, Way::Music, Way::Documents, Way::Pattern, Way::Replace, Way::Case];

    pub fn label(self) -> &'static str {
        match self {
            Way::CleanUp => "Clean up",
            Way::Photos => "Photos",
            Way::Music => "Music",
            Way::Documents => "Documents",
            Way::Pattern => "Any files",
            Way::Replace => "Find and replace",
            Way::Case => "Letter case",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Way::CleanUp => "way:clean",
            Way::Photos => "way:photos",
            Way::Music => "way:music",
            Way::Documents => "way:documents",
            Way::Pattern => "way:pattern",
            Way::Replace => "way:replace",
            Way::Case => "way:case",
        }
    }

    fn files(self) -> Option<FileType> {
        match self {
            Way::Photos => Some(FileType::Photos),
            Way::Music => Some(FileType::Music),
            Way::Documents => Some(FileType::Documents),
            _ => None,
        }
    }

    pub fn has_pattern(self) -> bool {
        self == Way::Pattern || self.files().is_some()
    }

    /// The blocks to offer. Any other can still be typed.
    pub fn blocks(self) -> &'static [Block] {
        use Block::*;
        match self {
            Way::Photos => &[Date, Time, Place, Region, Country, Camera, Folder, Number, Name],
            Way::Music => &[Artist, Title, Album, Track, Year, Folder, Number, Name],
            Way::Documents => &[Date, Year, Month, Title, Author, Folder, Number, Name],
            _ => &[Date, Time, Year, Month, Day, Folder, Number, Name],
        }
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
    patterns: BTreeMap<&'static str, TextEdit>,
    /// Also clean up the names that a pattern uses.
    pub clean: bool,
    pub find: TextEdit,
    pub with: TextEdit,
    pub regex: bool,
    pub case: Case,
    /// Names that someone typed, by path.
    pub names: BTreeMap<String, String>,
    pub typing: Option<TypedName>,
    /// Files that were unticked, by path.
    pub left_out: HashSet<String>,
    /// What is wrong with the pattern or the text to find.
    pub error: Option<String>,
}

impl Default for Rename {
    fn default() -> Self {
        let pattern = |way: Way| {
            let text = way.files().map_or_else(|| "{date} {name}".to_owned(), |files| files.pattern().to_string());
            (way.key(), TextEdit::new(text))
        };
        Rename {
            way: Way::default(),
            patterns: Way::ALL.into_iter().filter(|way| way.has_pattern()).map(pattern).collect(),
            clean: true,
            find: TextEdit::new(""),
            with: TextEdit::new(""),
            regex: false,
            case: Case::Lower,
            names: BTreeMap::new(),
            typing: None,
            left_out: HashSet::new(),
            error: None,
        }
    }
}

impl Rename {
    /// The pattern of the way that is chosen, if it has one.
    pub fn pattern(&self) -> Option<&TextEdit> {
        self.patterns.get(self.way.key())
    }

    pub fn pattern_mut(&mut self) -> Option<&mut TextEdit> {
        self.patterns.get_mut(self.way.key())
    }

    pub fn recipe(&self) -> Result<Recipe> {
        Ok(match self.way {
            Way::CleanUp => Recipe { clean: true, ..Recipe::default() },
            Way::Case => Recipe { case: Some(self.case), ..Recipe::default() },
            Way::Replace => {
                let replace = Replace { find: self.find.text.clone(), with: self.with.text.clone(), regex: self.regex };
                Recipe { replace: Some(replace), ..Recipe::default() }
            }
            _ => Recipe {
                files: self.way.files(),
                clean: self.clean,
                pattern: Some(Pattern::parse(self.pattern().map_or("", |edit| &edit.text))?),
                ..Recipe::default()
            },
        })
    }

    /// Whether there is nothing to look for yet.
    pub fn is_waiting(&self) -> bool {
        self.way == Way::Replace && self.find.text.is_empty()
    }

    /// Forgets what was about the files on screen.
    pub fn forget_files(&mut self) {
        self.names.clear();
        self.left_out.clear();
        self.typing = None;
        self.error = None;
    }
}

/// Puts a block where the caret is, apart from the word before it.
pub fn insert_block(edit: &mut TextEdit, block: Block) {
    let (start, _) = edit.range();
    let before = edit.text[..start].chars().next_back();
    let space = if before.is_some_and(|c| c.is_alphanumeric() || c == '}') { " " } else { "" };
    edit.insert(&format!("{space}{{{}}}", block.word()));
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

    pub fn set_case(&mut self, case: Case) {
        self.rename.case = case;
        self.preview();
    }

    pub fn add_block(&mut self, block: Block) {
        if let Some(edit) = self.rename.pattern_mut() {
            insert_block(edit, block);
            self.preview();
        }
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
            self.rename.left_out.insert(typed.path);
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
