//! New names: the pieces that one is made of, and one that someone types by hand.

use sorta_core::i18n::{Lang, language, tr};
use sorta_core::{n, t};
use std::ops::Range;

use rune::TextEdit;
use sorta_core::names::{Block, FileType, Pattern};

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

    fn files(self) -> Option<FileType> {
        match self {
            Kind::All => None,
            Kind::Photos => Some(FileType::Photos),
            Kind::Music => Some(FileType::Music),
            Kind::Documents => Some(FileType::Documents),
        }
    }

    /// The name that files of this kind get, until someone makes another one.
    pub fn usual(self) -> String {
        self.files().map_or_else(|| "{date} {name}".to_owned(), |files| files.pattern().as_str().to_owned())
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
            Kind::All => &[Date, Time, Year, Month, Day, FoundDate, Title, Folder, Number, Name],
            Kind::Photos => &[Date, Time, Place, Region, Country, Camera, Title, Folder, Number, Name],
            Kind::Music => &[Artist, Title, Album, Track, Year, Folder, Number, Name],
            Kind::Documents => &[Date, FoundDate, Year, Month, Title, Author, Folder, Number, Name],
        }
    }
}

fn capital(word: &str) -> String {
    word.get(..1).map(|first| first.to_uppercase() + &word[1..]).unwrap_or_default()
}

/// The parts that are called by the word that stands for them in a pattern.
fn block_name(block: Block) -> String {
    let word = capital(block.word());
    let known = [
        n!("Date"),
        n!("Time"),
        n!("Year"),
        n!("Month"),
        n!("Day"),
        n!("Folder"),
        n!("Number"),
        n!("Place"),
        n!("Region"),
        n!("Country"),
        n!("Camera"),
        n!("Artist"),
        n!("Album"),
        n!("Track"),
        n!("Author"),
    ];
    known.into_iter().find(|name| *name == word).map_or(word, |name| tr(name).to_owned())
}

/// What a part is called on screen. A title is something else than the name of the file, so both say which one
/// they are.
pub fn part_name(block: Block, kind: Kind) -> String {
    match (block, kind) {
        (Block::Name, _) => t!("Current name").into(),
        (Block::Title, Kind::Music) => t!("Song title").into(),
        (Block::Title, Kind::Documents) => t!("Document title").into(),
        (Block::Title, _) => t!("Title inside the file").into(),
        (Block::FoundDate, _) => t!("Date in the text").into(),
        (Block::After(_), _) => t!("Words in the text").into(),
        _ => block_name(block),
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
    if let Some((_, digits)) = inside.split_once(':').filter(|(word, _)| word.trim() == "number") {
        let digits = digits.trim().parse().unwrap_or(1);
        return Some(format!("{} {:0digits$}", t!("Number"), 1));
    }
    // The words after `after:` keep their capitals.
    let part = |written: &str| match written.split_once(':') {
        Some((_, words)) => Some(t!("After \u{201c}{words}\u{201d}", words = words.trim())),
        None => {
            let word = written.trim().to_lowercase();
            Block::ALL.into_iter().find(|block| block.word() == word).map(|block| part_name(block, kind))
        }
    };
    let names: Vec<_> = written.split('|').filter_map(part).collect();
    let (first, others) = names.split_first()?;
    let small = |name: &String| {
        // German nouns keep their capital.
        let mut chars = name.chars();
        match language() {
            Lang::German => name.clone(),
            _ => chars.next().map(|first| first.to_lowercase().chain(chars).collect()).unwrap_or_default(),
        }
    };
    Some(others.iter().fold(first.clone(), |all, name| t!("{some} or {last}", some = all, last = small(name))))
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
                // The editor can change what it was given, so the piece says where it ends.
                let piece = self.edit.pills().find(|(range, _)| range.contains(&start)).map(|(range, _)| range.end);
                from = piece.unwrap_or(self.edit.text.len());
                self.typed.clone_from(&before);
            }
        }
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
