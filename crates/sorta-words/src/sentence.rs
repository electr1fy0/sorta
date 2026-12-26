//! A rule typed as a sentence, such as `screenshots older than a month to Trash`.
//!
//! There is no guessing: Sorta knows a list of set phrases in each language (`words.rs`), and a word that is in
//! none of them is left alone and reported. A phrase may leave room for something of the person's own, which is
//! `{}` in it: an age, a size, a website, or any text such as the name of a folder.

mod words;

use std::ops::Range;

use sorta_core::case::Case;
use sorta_core::conditions::{Age, Size};
use sorta_core::config::{Matcher, Rule, is_known_type, kind_word, split_words};
use sorta_core::i18n::{Lang, language};
use sorta_core::names::{Pattern, Recipe, Replace};
use sorta_core::{Error, Extras, Format, HAS_TAGS, Result, t};

use crate::{Ask, Split, question};

/// What a phrase means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tag {
    /// A word that changes nothing, such as `files`.
    Filler,
    And,
    Or,
    /// What comes next is ruled out.
    Not,
    /// Says not to, or something else that no rule can say, so that nothing is made of the sentence.
    Refuse,
    /// A kind of file, by its English name.
    Kind(&'static str),
    /// Kinds that go by their endings, such as spreadsheets.
    Types(&'static str),
    Screenshots,
    Copies,
    Every,
    Folders,
    Empty,
    /// What most files in a folder are.
    Mostly,
    Subfolders,
    NoSubfolders,
    /// Where to look: one of the folders that Sorta knows.
    In,
    /// The same for words that can also mean something else, such as `from {}`. Only for folders of the sidebar.
    InSaved,
    Everywhere,
    Older,
    Newer,
    Unused,
    Larger,
    Smaller,
    From,
    NotFrom,
    Name,
    NotName,
    Starts,
    Ends,
    Text,
    NotText,
    Tagged,
    NotTagged,
    Trash,
    To,
    CopyTo,
    /// `copy`, which needs a `to` after the files.
    Copy,
    ConvertTo,
    /// `convert`, which needs a `to` after the files.
    Convert,
    /// `compress`, with or without a folder for the zip.
    Compress,
    CompressTo,
    /// Files that stay as they are.
    Leave,
    Label,
    /// A tag to take off.
    Untag,
    RenameTo,
    /// `rename`, which needs a `to` after the files.
    Rename,
    /// `replace {} …`, which needs a `With` after it.
    Replace,
    With,
    Clean,
    Case(Case),
    Split(Split),
}

/// What the text of a `{}` has to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Value {
    Age,
    Size,
    Site,
    Place,
    /// Any text.
    Free,
}

impl Tag {
    fn value(self) -> Value {
        match self {
            Tag::Older | Tag::Newer | Tag::Unused => Value::Age,
            Tag::Larger | Tag::Smaller => Value::Size,
            Tag::From | Tag::NotFrom => Value::Site,
            Tag::In | Tag::InSaved => Value::Place,
            _ => Value::Free,
        }
    }

    /// Whether it ends the text of a `{}` before it. A single word such as `photos` doesn't: a folder can be
    /// called that.
    fn breaks(self) -> bool {
        !matches!(
            self,
            Tag::Filler
                | Tag::And
                | Tag::Or
                | Tag::Kind(_)
                | Tag::Types(_)
                | Tag::Screenshots
                | Tag::Copies
                | Tag::Every
                | Tag::Folders
        )
    }
}

/// What can be finished while it is typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Folder,
    Site,
    Tag,
}

/// A folder that a sentence can say to look in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    /// What it can be called.
    pub names: Vec<String>,
    /// It is in the sidebar, and not just inside one that is.
    pub saved: bool,
}

/// What the text is read with.
struct Known<'a> {
    langs: Vec<words::Lexicon>,
    places: &'a [Place],
    /// `in {}` says where files go, as in `put PDFs in Work`.
    puts: bool,
}

impl Known<'_> {
    fn new(lang: Lang, places: &[Place]) -> Known<'_> {
        let mut langs = vec![words::of(lang)];
        if lang != Lang::English {
            langs.push(words::of(Lang::English));
        }
        Known { langs, places, puts: false }
    }

    /// The end of the longest name of a folder at this place, and the folders that are called that.
    fn place(&self, text: &str, at: usize, saved: bool) -> Option<(usize, Vec<usize>)> {
        if let Some((inside, end)) = quoted_at(text, at) {
            let (stop, found) = self.place(&text[..inside.end], inside.start, saved)?;
            return (stop == inside.end).then_some((end, found));
        }
        let mut best: Option<(usize, Vec<usize>)> = None;
        for (i, place) in self.places.iter().enumerate().filter(|(_, place)| place.saved || !saved) {
            // Finder calls `Downloads` what the language does.
            let own = self.langs.iter().flat_map(|lang| lang.places);
            let own = own.filter(|(_, english)| place.saved && place.names.iter().any(|name| name == english));
            let names = place.names.iter().map(String::as_str).chain(own.map(|(own, _)| *own));
            let Some(end) = names.filter(|name| !name.is_empty()).filter_map(|name| literal(text, at, name)).max()
            else {
                continue;
            };
            match &mut best {
                Some((longest, found)) if *longest == end => found.push(i),
                Some((longest, _)) if *longest > end => {}
                _ => best = Some((end, vec![i])),
            }
        }
        best
    }

    /// Where the name of a folder that is there ends, if one starts here. Only for names in the scripts whose words
    /// can be cut apart.
    fn folder_at(&self, text: &str, at: usize) -> Option<usize> {
        let names = self.places.iter().flat_map(|place| &place.names);
        let names = names.filter(|name| name.chars().any(|c| unspaced(c) || matches!(c, '\u{0900}'..='\u{097f}')));
        names.filter_map(|name| literal(text, at, name)).max()
    }

    /// The folder that these words are the whole name of.
    fn place_called(&self, words: &str, saved: bool) -> Option<Vec<usize>> {
        self.place(words, 0, saved).filter(|(end, _)| *end == words.len()).map(|(_, found)| found)
    }

    /// `Downloads and Desktop`. A comma doesn't join, because what comes after it can be about the files.
    /// Whether this word is also one of those that say nothing but that files move.
    fn also_moves(&self, word: &str) -> bool {
        let word = word.to_lowercase();
        let fillers = self.langs.iter().flat_map(|lang| lang.phrases).filter(|(tag, _)| *tag == Tag::Filler);
        fillers.into_iter().any(|(_, all)| all.split('|').any(|one| one == word))
    }

    fn places_at(&self, text: &str, at: usize, saved: bool) -> Option<(usize, Vec<usize>)> {
        let (mut end, mut found) = self.place(text, at, saved)?;
        let joins = |at: usize| {
            let phrases = self.langs.iter().flat_map(|lang| lang.phrases);
            let joins =
                phrases.filter(|(tag, _)| matches!(tag, Tag::And | Tag::Or)).flat_map(|(_, all)| all.split('|'));
            joins.filter_map(|word| literal(text, at, word)).max()
        };
        while let Some(next) = joins(skip_spaces(text, end))
            && let Some((later, more)) = self.place(text, skip_spaces(text, next), saved)
        {
            end = later;
            found.extend(more);
        }
        Some((end, found))
    }

    fn is_small(&self, word: &str) -> bool {
        let word = word.to_lowercase();
        let is = |small: &str| {
            // Chinese and Japanese words have no space around them.
            small == word || small.chars().count() > 1 && small.starts_with(unspaced) && word.contains(small)
        };
        self.langs.iter().any(|lang| lang.small.split('|').any(is))
    }

    fn says_small(&self, words: &str) -> bool {
        words.split(|c: char| !in_word(c) && c != '\'').any(|word| self.is_small(word))
    }
}

/// What the sentence says about the rule.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Said {
    /// Conditions, in the order in which they were said. Types are in one line.
    pub lines: Vec<(Ask, String)>,
    /// `or` between two different things.
    pub any: bool,
    pub folders: bool,
    pub subfolders: Option<bool>,
    pub trash: bool,
    pub folder: Option<String>,
    pub split: Option<Split>,
    pub copy_to: Option<String>,
    /// What pictures are turned into.
    pub convert: Option<Format>,
    pub tags: Option<String>,
    /// Finder tags to take off.
    pub untags: Option<String>,
    pub compress: bool,
    /// The files stay as they are, and no rule below gets them.
    pub leave: bool,
    pub rename: Option<String>,
    pub replace: Option<(String, String)>,
    pub clean: bool,
    pub case: Option<Case>,
}

impl Said {
    /// Whether it says what happens to the files.
    pub fn acts(&self) -> bool {
        self.trash
            || self.folder.is_some()
            || self.copy_to.is_some()
            || self.convert.is_some()
            || self.tags.is_some()
            || self.untags.is_some()
            || self.compress
            || self.leave
            || self.rename.is_some()
            || self.replace.is_some()
            || self.clean
            || self.case.is_some()
            || self.split.is_some()
    }
}

impl Said {
    /// The folders that files or copies go to.
    pub fn targets(&self) -> impl Iterator<Item = &str> {
        self.folder.iter().chain(&self.copy_to).map(String::as_str)
    }

    /// The rule that says this, as the rule builder makes it from the same words.
    pub fn rule(&self) -> Result<Rule> {
        let mut asks: Vec<(Ask, String)> = Vec::new();
        // `everything` says nothing next to what narrows it, as in `keep PDFs and trash the rest`.
        let narrowed = self.lines.iter().any(|(ask, _)| *ask != Ask::Every);
        for (ask, text) in &self.lines {
            let ask = *ask;
            if ask == Ask::Every && narrowed {
                continue;
            }
            let joins = matches!(ask, Ask::Type | Ask::NotType | Ask::From | Ask::NotFrom | Ask::Mostly);
            match asks.iter_mut().find(|(other, _)| *other == ask) {
                Some((_, old)) if joins => *old = format!("{}, {text}", old.trim().trim_end_matches(',')),
                Some((_, old)) if !ask.takes_words() => old.clone_from(text),
                _ => asks.push((ask, text.clone())),
            }
        }
        // Of two exclusions one has to fit, so together they would take every file.
        let ruled_out: usize = asks
            .iter()
            .filter(|(ask, _)| matches!(ask, Ask::NotName | Ask::NotType))
            .map(|(_, text)| split_words(text).count())
            .sum();
        if self.any && ruled_out > 1 {
            let message = t!("with \u{201c}Any of them\u{201d}, only one word or type can be ruled out");
            return Err(Error::new("invalid_condition", message));
        }
        let (words, only_if) = question(&asks, self.any, true)?;
        let folder = self.folder.as_deref().map(|folder| {
            let (folder, split) = Split::of(folder);
            let folder = folder.trim().trim_end_matches('/');
            format!("{folder}{}", self.split.unwrap_or(split).ending())
        });
        let folder = folder.filter(|_| !self.trash).unwrap_or_default();
        let mut names = Recipe::default();
        if !self.trash && !self.compress {
            let replace = self.replace.clone().map(|(find, with)| Replace { find, with, regex: false });
            let pattern = self.rename.as_deref().map(Pattern::parse).transpose()?;
            names = Recipe { clean: self.clean, replace, pattern, case: self.case, files: None };
        }
        let tags = self.tags.iter().flat_map(|tags| split_words(tags)).map(str::to_owned);
        let tags: Vec<String> = tags.filter(|_| HAS_TAGS && !self.trash).collect();
        let untags = self.untags.iter().flat_map(|tags| split_words(tags)).map(str::to_owned);
        let untags: Vec<String> = untags.filter(|_| HAS_TAGS && !self.trash).collect();
        let copy_to = self.copy_to.clone().filter(|_| !self.folders);
        let convert = self.convert.filter(|_| !self.folders && !self.trash);
        // New names, tags and new kinds alone leave files where they are.
        let changes = !names.changes_nothing() || !tags.is_empty() || !untags.is_empty() || convert.is_some();
        let stay = self.leave || !self.trash && !self.compress && folder.is_empty() && copy_to.is_none() && changes;
        if !stay && !self.trash && !self.compress && folder.is_empty() && copy_to.is_some() {
            return Err(Error::new(
                "invalid_config",
                t!("say where the files go too, as Sorta copies them only as it moves them"),
            ));
        }
        if !stay && !self.trash && folder.is_empty() {
            return Err(Error::new("invalid_config", t!("choose a folder for these files")));
        }
        let also = Extras { convert, copy_to, run: None, tags, untags };
        Rule {
            folder,
            trash: self.trash,
            compress: self.compress,
            stay,
            subfolders: self.subfolders.unwrap_or(true) && !self.folders,
            folders: self.folders,
            words,
            only_if,
            names,
            also,
            ..Rule::default()
        }
        .checked()
    }

    /// Whether a rule can have all of it.
    fn fits_together(&self) -> bool {
        let renames = self.rename.is_some() || self.replace.is_some() || self.clean || self.case.is_some();
        let tags = self.tags.is_some() || self.untags.is_some();
        // Files that stay as they are have nothing else happen to them.
        let others = Said { leave: false, ..self.clone() };
        if self.leave && others.acts()
            || self.compress && (self.trash || self.folders || self.convert.is_some() || renames || tags)
        {
            return false;
        }
        self.lines.iter().all(|(ask, _)| ask.fits(self.folders) || matches!(ask, Ask::Tagged | Ask::NotTagged))
            && !(self.folders && (self.copy_to.is_some() || self.convert.is_some()))
            && !(self.trash && (renames || self.convert.is_some() || tags || self.split.is_some()))
    }
}

/// What one part of a sentence turned into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    /// A condition about the files.
    Files(Ask, String),
    /// Folders to look in, or to leave out, by their number.
    Places(Vec<usize>, bool),
    MoveTo(String),
    CopyTo(String),
    ConvertTo(Format),
    Trash,
    Compress,
    Leave,
    TagWith(String),
    Untag(String),
    RenameTo(String),
    Replace(String, String),
    Clean,
    Case(Case),
    Split(Split),
    Subfolders(bool),
    /// It is about whole folders.
    Folders,
}

/// A part of a sentence that means something by itself, such as `older than 30 days`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// All its words.
    pub at: Range<usize>,
    /// The words that can be swapped for others of the same sort, such as the `30 days`.
    pub value: Option<Range<usize>>,
    pub what: What,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reading {
    pub said: Said,
    /// The parts of the text that were understood, to light them up.
    pub lit: Vec<Range<usize>>,
    /// The same in parts, each with what it says, in the order of the text.
    pub parts: Vec<Part>,
    /// The parts that weren't, which change nothing.
    pub unknown: Vec<Range<usize>>,
    /// How much was understood, without the words that change nothing.
    pieces: usize,
    /// There were words such as `all` or `files`, which nobody types to find one name.
    talks: bool,
    /// The folders to look in and those to leave out, by their number. Without any, it is all of them.
    pub places: Vec<usize>,
    pub not_places: Vec<usize>,
    /// The folder that the one to move to is in, as in `to Work on my Desktop`.
    pub inside: Vec<usize>,
    /// It names a folder to look in that there isn't.
    pub no_place: Option<String>,
    /// The words that could be part of a name: they are in no phrase, and no phrase is missing them.
    names: Vec<Range<usize>>,
}

impl Reading {
    /// Whether it reads as a rule, and not as something to look for in names.
    pub fn is_sentence(&self) -> bool {
        let said = &self.said;
        let screenshots = said.lines.iter().any(|(_, text)| text.to_lowercase().contains("screenshot"));
        self.pieces > 1 || said.acts() || (self.pieces == 1 && self.unknown.is_empty() && (self.talks || screenshots))
    }

    /// Writes folders that are there already the way they are written, so that `to work` means `Work`.
    pub fn spell(&mut self, folders: &[String]) {
        for target in [&mut self.said.folder, &mut self.said.copy_to].into_iter().flatten() {
            let wanted = target.to_lowercase();
            if !folders.contains(target)
                && let Some(known) = folders.iter().find(|folder| folder.to_lowercase() == wanted)
            {
                target.clone_from(known);
            }
        }
    }

    /// Looks for the words that mean nothing else in the names of files, so that `invoices to Bills` does what it
    /// says. It can only leave files out, never take more. Says which words they are.
    pub fn look_in_names(&mut self, text: &str) -> Vec<String> {
        // After `or`, one more condition would take more files.
        if self.said.any || self.said.folders && !self.asks() {
            return Vec::new();
        }
        let mut found = Vec::new();
        for range in std::mem::take(&mut self.names) {
            let words = text[range.clone()].trim_matches(|c: char| !in_word(c)).to_owned();
            self.unknown.retain(|other| *other != range);
            self.lit.push(range);
            let one = singular(&words);
            let names = if one == words { words.clone() } else { format!("{words}, {one}") };
            self.said.lines.push((Ask::Name, names));
            let at = self.lit.last().cloned().unwrap_or_default();
            self.parts.push(Part { at: at.clone(), value: Some(at), what: What::Files(Ask::Name, one.clone()) });
            found.push(one);
        }
        self.parts.sort_by_key(|part| part.at.start);
        self.lit.sort_by_key(|range| range.start);
        found
    }

    /// Whether it says which files, and not only what happens to them.
    pub fn asks(&self) -> bool {
        !self.said.lines.is_empty()
    }
}

/// One of what the word says many of: `invoice` for `invoices`. The name of a file has one more often.
fn singular(words: &str) -> String {
    let lower = words.to_lowercase();
    let end = match () {
        () if lower.ends_with("ies") => return format!("{}y", &words[..words.len() - 3]),
        () if ["ches", "shes", "xes", "sses", "ngen"].iter().any(|end| lower.ends_with(end)) => 2,
        () if lower.ends_with('s') && !lower.ends_with("ss") => 1,
        () => 0,
    };
    let one = &words[..words.len() - end];
    if one.chars().count() < 4 { words.to_owned() } else { one.to_owned() }
}

/// Chinese and Japanese are written without spaces.
fn unspaced(c: char) -> bool {
    matches!(c, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}')
}

fn in_word(c: char) -> bool {
    // The signs of Hindi that aren't letters are still inside a word.
    c.is_alphanumeric() || matches!(c, '\u{0900}'..='\u{0963}' | '_')
}

/// Whether a word can start or end at this place.
fn edge(text: &str, at: usize) -> bool {
    let (before, after) = (text[..at].chars().next_back(), text[at..].chars().next());
    match (before, after) {
        (Some(before), Some(after)) => {
            if unspaced(before) || unspaced(after) {
                return true;
            }
            if !(in_word(before) && in_word(after)) {
                // Not inside `amazon.com`, `report.pdf` or `kebab-case`.
                let joins = |c: char| matches!(c, '.' | '-' | '/' | '~');
                let next = text[at + after.len_utf8()..].chars().next();
                let prior = text[..at - before.len_utf8()].chars().next_back();
                let inside_before = joins(before) && in_word(after) && prior.is_some_and(in_word);
                let inside_after = joins(after) && in_word(before) && next.is_some_and(in_word);
                return !(inside_before || inside_after);
            }
            false
        }
        _ => true,
    }
}

fn skip_spaces(text: &str, at: usize) -> usize {
    at + (text[at..].len() - text[at..].trim_start().len())
}

fn same_char(a: char, b: char) -> bool {
    let plain = |c: char| match c {
        '\u{2019}' => '\'',
        c => c.to_lowercase().next().unwrap_or(c),
    };
    plain(a) == plain(b)
}

/// The end of these words if they are at this place, whatever the space between them.
fn literal(text: &str, at: usize, words: &str) -> Option<usize> {
    if words.is_empty() {
        return Some(at);
    }
    let mut here = at;
    for (i, word) in words.split_whitespace().enumerate() {
        if i > 0 {
            let next = skip_spaces(text, here);
            let needs = !word.starts_with(unspaced) && !text[..here].ends_with(unspaced);
            if next == here && needs {
                return None;
            }
            here = next;
        }
        for wanted in word.chars() {
            let found = text[here..].chars().next().filter(|found| same_char(*found, wanted))?;
            here += found.len_utf8();
        }
    }
    edge(text, here).then_some(here)
}

/// The plain form of a full-width letter or sign, and of a Devanagari digit.
fn plain(c: char) -> char {
    let moved = |from: char, to: char| char::from_u32(c as u32 - from as u32 + to as u32).unwrap_or(c);
    match c {
        '\u{ff01}'..='\u{ff5e}' => moved('\u{ff01}', '!'),
        '\u{0966}'..='\u{096f}' => moved('\u{0966}', '0'),
        c => c,
    }
}

/// The number that the text starts with, in digits, as a rule writes it, and how much of the text it is.
fn digits(text: &str, more: &[char]) -> (String, usize) {
    let found = text.chars().take_while(|c| plain(*c).is_ascii_digit() || more.contains(&plain(*c)));
    let len = found.clone().map(char::len_utf8).sum();
    (found.map(plain).collect(), len)
}

/// A number as Chinese and Japanese write it, such as `三十` or `一百二十`, and how much of the text it is.
fn numeral(text: &str) -> Option<(u32, usize)> {
    let (mut total, mut digit, mut len) = (0u32, 0u32, 0);
    for c in text.chars() {
        let unit = match c {
            '十' => 10,
            '百' => 100,
            '千' => 1000,
            _ => {
                let next = match c {
                    '零' | '〇' if len > 0 => 0,
                    '两' => 2,
                    _ => match "一二三四五六七八九".chars().position(|one| one == c) {
                        Some(at) => at as u32 + 1,
                        None => break,
                    },
                };
                // `二三天` is two or three.
                if digit > 0 {
                    return None;
                }
                (digit, len) = (next, len + c.len_utf8());
                continue;
            }
        };
        total = total.saturating_add(digit.max(1) * unit);
        (digit, len) = (0, len + c.len_utf8());
    }
    (len > 0).then(|| (total.saturating_add(digit), len))
}

/// A number, also written as a word, then a unit: `30 days`, `a month`, `two weeks`, `30日`.
fn age(text: &str, at: usize, lang: &words::Lexicon) -> Option<(usize, String)> {
    let rest = &text[at..];
    // Half a year is a whole number of months. Other halves aren't said by any age.
    if rest.starts_with("半年") {
        let age: Age = "6 months".parse().ok()?;
        return Some((at + "半年".len(), age.words()));
    }
    let (number, len) = digits(rest, &[]);
    // Only Chinese and Japanese write numbers so.
    let numeral = numeral(rest).filter(|_| lang.numbers.iter().any(|(word, _)| *word == "十"));
    let (number, after) = if len > 0 {
        (number, at + len)
    } else if let Some((number, len)) = numeral {
        (number.to_string(), at + len)
    } else {
        let found = lang.numbers.iter().find_map(|(word, number)| {
            let end = literal(text, at, word)?;
            Some((number.to_string(), end))
        });
        // `last week` is one week.
        found.unwrap_or_else(|| ("1".to_owned(), at))
    };
    let start = skip_spaces(text, after);
    let unit = lang.units.iter().filter_map(|(word, unit)| Some((literal(text, start, word)?, *unit)));
    let (end, unit) = unit.max_by_key(|(end, _)| *end)?;
    let age: Age = format!("{number} {unit}").parse().ok()?;
    Some((end, age.words()))
}

/// `1,000` and `1.000` are a thousand, and `1,5` is one and a half.
fn plain_number(text: &str) -> String {
    // With both, the last one is before the decimals, as in `1,234.5` and `1.234,5`.
    if let (Some(comma), Some(dot)) = (text.rfind(','), text.rfind('.')) {
        let (thousands, decimal) = if comma > dot { ('.', ",") } else { (',', ".") };
        return text.replace(thousands, "").replace(decimal, ".");
    }
    let mut groups = text.split([',', '.']);
    let first = groups.next().unwrap_or_default();
    let thousands = (1..=3).contains(&first.len()) && !first.starts_with('0');
    if thousands && text.len() > first.len() && groups.all(|group| group.len() == 3) {
        return text.replace([',', '.'], "");
    }
    text.replace(',', ".")
}

fn size(text: &str, at: usize) -> Option<(usize, String)> {
    let rest = &text[at..];
    // Also as Chinese, Japanese and Hindi write digits.
    let marked = |text: &str| digits(text, &['.', ',']).1;
    let mut len = marked(rest);
    // French writes a thousand as `1 000`, with a space of any width.
    let whole = |text: &str| digits(text, &[]).1;
    if (1..=3).contains(&len) && whole(rest) == len {
        let mut grouped = false;
        while let Some(group) = rest[len..].strip_prefix([' ', '\u{a0}', '\u{202f}'])
            && whole(group) == 3
        {
            (len, grouped) = (rest.len() - group.len() + 3, true);
        }
        if grouped {
            len += marked(&rest[len..]);
        }
    }
    let mut number: String = rest[..len].chars().map(plain).filter(|c| !c.is_whitespace()).collect();
    if len == 0
        && let Some((value, taken)) = numeral(rest)
    {
        (number, len) = (value.to_string(), taken);
    }
    if len == 0 {
        return None;
    }
    let start = skip_spaces(text, at + len);
    /// Units in other letters.
    const UNITS: [(&str, &str); 11] = [
        ("メガバイト", "MB"),
        ("ギガバイト", "GB"),
        ("キロバイト", "KB"),
        ("メガ", "MB"),
        ("ギガ", "GB"),
        ("兆", "MB"),
        ("एमबी", "MB"),
        ("जीबी", "GB"),
        ("केबी", "KB"),
        ("एम बी", "MB"),
        ("जी बी", "GB"),
    ];
    let own = UNITS.iter().find(|(own, _)| text[start..].starts_with(own));
    let letters = text[start..].chars().take_while(|c| plain(*c).is_ascii_alphabetic()).map(char::len_utf8).sum();
    let end = start + own.map_or(letters, |(own, _)| own.len());
    if !edge(text, end) {
        return None;
    }
    let number = plain_number(&number);
    let written: String = text[start..end].chars().map(plain).collect();
    let unit = match own.map_or(written.as_str(), |(_, unit)| unit) {
        // As French writes them.
        unit @ ("Ko" | "Mo" | "Go" | "To") => format!("{}B", &unit[..1]),
        unit @ ("ko" | "mo") => format!("{}B", &unit[..1]),
        unit => unit.to_owned(),
    };
    let size: Size = format!("{number} {unit}").parse().ok()?;
    Some((end, size.to_string()))
}

/// A website such as `amazon.com` or `github.com/acme`, or after `from` also just `github`.
fn site(text: &str, at: usize, bare: bool) -> Option<(usize, String)> {
    let rest = &text[at..];
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || ".-/:".contains(c))).unwrap_or(rest.len());
    let found = rest[..end].trim_end_matches(['.', '-', ':']);
    let address = found.to_ascii_lowercase();
    let host = address.trim_start_matches("https://").trim_start_matches("http://");
    let name = host.split('/').next().unwrap_or_default();
    let ending = name.rsplit_once('.').map(|(_, ending)| ending);
    const ENDS: [&str; 24] = [
        "com", "in", "org", "net", "io", "dev", "app", "co", "uk", "de", "eu", "us", "fr", "es", "br", "jp", "cn",
        "ai", "edu", "gov", "me", "tv", "info", "pt",
    ];
    let full = ending.is_some_and(|ending| ENDS.contains(&ending.to_ascii_lowercase().as_str()));
    // Not the `Ver` of `Verão`.
    let word = bare && name.len() > 2 && name.chars().all(|c| c.is_ascii_alphabetic() || c == '-');
    let word = word && edge(text, at + found.len());
    (full || word).then(|| (at + found.len(), host.to_lowercase()))
}

/// One phrase found in the text.
#[derive(Debug, Clone)]
struct Found {
    tag: Tag,
    at: Range<usize>,
    /// What the `{}` holds, if it is known already.
    value: Option<Range<usize>>,
    /// An age, a size or a website as it is written in a rule.
    read: Option<String>,
    /// A `{}` that still needs its text: after the phrase, or before it.
    takes: Option<Side>,
    /// The folders that it names.
    places: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    After,
    Before,
}

fn is_target(tag: Tag) -> bool {
    matches!(tag, Tag::To | Tag::CopyTo | Tag::CompressTo)
}

fn separator_chars(c: char) -> bool {
    matches!(c, ',' | '、' | '，' | '；' | '。')
}

/// Whether the word is what files are called, such as `photos` or `PDFs`.
fn names_a_kind(text: &str, at: usize, end: usize, known: &Known) -> bool {
    let word = &text[at..end];
    ending_at(word, 0).is_some_and(|(stop, _)| stop == word.len())
        || known.langs.iter().flat_map(|lang| lang.phrases).any(|(tag, all)| {
            matches!(tag, Tag::Kind(_) | Tag::Types(_) | Tag::Screenshots | Tag::Copies)
                && all.split('|').any(|one| literal(word, 0, one) == Some(word.len()))
        })
}

/// The longest phrase at this place.
fn phrase_at(text: &str, at: usize, known: &Known, inside: bool) -> Option<Found> {
    let mut best: Option<Found> = None;
    let mut offer = |found: Found| {
        let len = |found: &Found| found.at.end - found.at.start;
        let place = |found: &Found| found.tag.value() == Value::Place;
        // `from Downloads` is about the folder, though a website could be called that.
        let better =
            |best: &Found| len(&found) > len(best) || len(&found) == len(best) && place(&found) && !place(best);
        if best.as_ref().is_none_or(better) {
            best = Some(found);
        }
    };
    for lang in &known.langs {
        for (tag, patterns) in lang.phrases {
            let tag = *tag;
            if tag == Tag::In && known.puts {
                continue;
            }
            for pattern in patterns.split('|') {
                // `last week` says its age itself: `last week{=1 week}`.
                if let Some((words, value)) = pattern.split_once("{=") {
                    let read = value.trim_end_matches('}').parse::<Age>().ok();
                    if let Some((end, read)) = literal(text, at, words).zip(read) {
                        offer(Found {
                            tag,
                            at: at..end,
                            value: None,
                            read: Some(read.words()),
                            takes: None,
                            places: Vec::new(),
                        });
                    }
                    continue;
                }
                let Some((before, after)) = pattern.split_once("{}") else {
                    if let Some(end) = literal(text, at, pattern) {
                        offer(Found { tag, at: at..end, value: None, read: None, takes: None, places: Vec::new() });
                    }
                    continue;
                };
                let (before, after) = (before.trim(), after.trim());
                let Some(start) = literal(text, at, before) else { continue };
                // `to My Papers` is a folder's whole name, and `to my Papers` isn't.
                let own = before.rsplit_once(' ').filter(|(_, last)| matches!(*last, "my" | "the"));
                if tag == Tag::To
                    && own.is_some_and(|(_, last)| {
                        !text[at..start].ends_with(last) && text[at..].starts_with(char::is_lowercase)
                    })
                {
                    continue;
                }
                let start = if before.is_empty() { at } else { skip_spaces(text, start) };
                if tag.value() == Value::Free {
                    match (before.is_empty(), after.is_empty()) {
                        (false, true) => {
                            // A folder that is there is meant whole, whatever words are in its name.
                            if let Some(stop) = known.folder_at(text, start).filter(|_| is_target(tag)) {
                                offer(Found {
                                    tag,
                                    at: at..stop,
                                    value: Some(start..stop),
                                    read: None,
                                    takes: None,
                                    places: Vec::new(),
                                });
                            }
                            let end = literal(text, at, before).unwrap_or(start);
                            offer(Found {
                                tag,
                                at: at..end,
                                value: None,
                                read: None,
                                takes: Some(Side::After),
                                places: Vec::new(),
                            });
                        }
                        (true, false) => {
                            if let Some(end) = literal(text, at, after) {
                                offer(Found {
                                    tag,
                                    at: at..end,
                                    value: None,
                                    read: None,
                                    takes: Some(Side::Before),
                                    places: Vec::new(),
                                });
                            }
                        }
                        // Both sides are known, so the text is between them.
                        // A search for a phrase inside one doesn't look for more of these.
                        _ if inside => {}
                        _ => {
                            let closes = text[start..].char_indices().map(|(i, _)| start + i).skip(1);
                            let closes = closes.filter(|i| edge(text, *i));
                            let mut found = closes.filter_map(|i| Some((i, literal(text, i, after)?)));
                            let mut first = found.next();
                            // In `名称包含目的的`, the first `的` is a part of the word.
                            if after.chars().count() == 1 && after.starts_with(unspaced) {
                                let ends = |(_, end): &(usize, usize)| {
                                    let next = skip_spaces(text, *end);
                                    next == text.len()
                                        || separates(text, next)
                                        || !text[next..].starts_with(after)
                                            && phrase_at(text, next, known, true).is_some()
                                        || ending_at(text, next).is_some()
                                };
                                if first.as_ref().is_some_and(|first| !ends(first)) {
                                    let later = found.find(|one| one.0 - start <= 80 && ends(one));
                                    let here = first.map_or(0, |(close, _)| close);
                                    // Only past what goes on the same word, as `目的` and `目的地`.
                                    first = later
                                        .filter(|(close, _)| !text[here..*close].contains(separator_chars))
                                        .or(first);
                                }
                            }
                            if let Some((close, end)) = first {
                                let mut value = start..start + text[start..close].trim_end().len();
                                if let Some((inside, stop)) = quoted_at(text, value.start)
                                    && stop == value.end
                                {
                                    value = inside;
                                }
                                let held = text[value.clone()].char_indices().map(|(i, _)| value.start + i);
                                // What is in quotes breaks nothing.
                                let quotes: Vec<Range<usize>> =
                                    held.clone().filter_map(|i| Some(i..quoted_at(text, i)?.1)).collect();
                                let held = held.filter(|i| !quotes.iter().any(|quote| quote.contains(i)));
                                let mut held = held.filter(|i| edge(text, *i));
                                let breaks = |i| {
                                    // `放到Work里` has no `Work里` in it.
                                    phrase_at(text, i, known, true).is_some_and(|found| {
                                        let past = found.tag.value() == Value::Place && found.at.end > value.end;
                                        // `the Bin folder` is a folder of that name.
                                        let bin =
                                            !after.is_empty() && text[found.at.clone()].eq_ignore_ascii_case("bin");
                                        found.tag.breaks() && !past && !bin
                                    })
                                };
                                // `移到高中` is no `移到…中`.
                                let cut = after == "中"
                                    && text[value.clone()].chars().count() == 1
                                    && text[value.clone()].starts_with(unspaced);
                                let longer = is_target(tag)
                                    && known.folder_at(text, value.start).is_some_and(|stop| stop > value.end);
                                let target = matches!(tag, Tag::To | Tag::CopyTo | Tag::CompressTo);
                                let again = target && {
                                    let name = &text[value.clone()];
                                    let held = pieces(name, known);
                                    files_after(name, &held, &(0..held.len())).is_some()
                                };
                                if value.len() <= 80 && !again && !cut && !longer && !held.any(breaks) {
                                    offer(Found {
                                        tag,
                                        at: at..end,
                                        value: Some(value),
                                        read: None,
                                        takes: None,
                                        places: Vec::new(),
                                    });
                                }
                            }
                        }
                    }
                    continue;
                }
                if tag.value() == Value::Place {
                    // `from Work` can be a folder inside one of the sidebar, though `my work` isn't.
                    let from =
                        |(other, all): &(Tag, &str)| *other == Tag::From && all.split('|').any(|one| one == pattern);
                    let saved = tag == Tag::InSaved && !lang.phrases.iter().any(from);
                    let Some((stop, places)) = known.places_at(text, start, saved) else { continue };
                    let next = skip_spaces(text, stop);
                    let Some(end) = (if after.is_empty() { Some(stop) } else { literal(text, next, after) }) else {
                        continue;
                    };
                    // `Work में` is where to look, but `Work में ले जाएँ` is where to put it.
                    let longer = |found: Found| found.takes == Some(Side::Before) && found.at.end > end;
                    if before.is_empty() && !inside && phrase_at(text, next, known, true).is_some_and(longer) {
                        continue;
                    }
                    let value = Some(start..stop);
                    offer(Found { tag, at: at..end, value, read: None, takes: None, places });
                    continue;
                }
                let value = match tag.value() {
                    Value::Age => age(text, start, lang),
                    Value::Size => size(text, start),
                    // A bare `de {}` is also in names, as in `Contas de Casa`, so it takes a whole address.
                    Value::Site => site(text, start, !matches!(before, "" | "de") || !after.is_empty())
                        // `from March` isn't about a website, and neither is `from PDFs`.
                        .filter(|(end, name)| {
                            !known.is_small(name) && (name.contains('.') || !names_a_kind(text, start, *end, known))
                        }),
                    Value::Place | Value::Free => None,
                };
                let Some((value_end, read)) = value else { continue };
                let end =
                    if after.is_empty() { Some(value_end) } else { literal(text, skip_spaces(text, value_end), after) };
                if let Some(end) = end {
                    offer(Found {
                        tag,
                        at: at..end,
                        value: Some(start..value_end),
                        read: Some(read),
                        takes: None,
                        places: Vec::new(),
                    });
                }
            }
        }
    }
    // `除了发票外`. A bare `外` is a part of many words, as of `户外`, so it takes `除` before it.
    if text[at..].starts_with('外') && known.langs.iter().any(|lang| lang.numbers.iter().any(|(word, _)| *word == "两"))
    {
        let next = at + '外'.len_utf8();
        let ends = next == text.len()
            || separates(text, next)
            || ["的", "删", "移", "把", "所有", "全部", "其"].iter().any(|word| text[next..].starts_with(word));
        let clause = text[..at].rsplit(separator_chars).next().unwrap_or_default();
        if ends && clause.contains('除') {
            let found = Found {
                tag: Tag::NotName,
                at: at..next,
                value: None,
                read: None,
                takes: Some(Side::Before),
                places: Vec::new(),
            };
            if best.as_ref().is_none_or(|best| best.at.end < next) {
                best = Some(found);
            }
        }
    }
    best
}

/// `pdf`, `PDFs` or `.psd`.
fn ending_at(text: &str, at: usize) -> Option<(usize, String)> {
    let dot = text[at..].starts_with('.') || text[at..].starts_with("*.");
    let start = at + text[at..].find(|c: char| c != '.' && c != '*').unwrap_or(0);
    let rest = &text[start..];
    let end = start + rest.find(|c: char| !plain(c).is_ascii_alphanumeric()).unwrap_or(rest.len());
    let word: String = text[start..end].chars().map(plain).collect::<String>().to_ascii_lowercase();
    if word.is_empty() || !edge(text, end) {
        return None;
    }
    if dot {
        return (word.len() <= 8).then(|| (end, format!(".{word}")));
    }
    let known = |word: &str| is_known_type(&format!(".{word}"));
    if known(&word) {
        return Some((end, format!(".{word}")));
    }
    let single = word.strip_suffix('s').filter(|single| known(single))?;
    Some((end, format!(".{single}")))
}

/// What is inside quotes that open at this place.
fn quoted_at(text: &str, at: usize) -> Option<(Range<usize>, usize)> {
    let open = text[at..].chars().next()?;
    // An apostrophe is inside a word, as in `haven't` and `the kids' photos`.
    let single = matches!(open, '\'' | '\u{2018}');
    let in_a_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    if single && in_a_word(text[..at].chars().next_back()) {
        return None;
    }
    let close = match open {
        '\'' => '\'',
        '\u{2018}' => '\u{2019}',
        '"' => '"',
        '\u{201c}' => '\u{201d}',
        '\u{201e}' => '\u{201c}',
        '\u{ab}' => '\u{bb}',
        // German turns them around.
        '\u{bb}' => '\u{ab}',
        '\u{300c}' => '\u{300d}',
        '『' => '』',
        '《' => '》',
        '【' => '】',
        _ => return None,
    };
    let start = at + open.len_utf8();
    let mut closes = text[start..].match_indices(close).map(|(i, _)| start + i);
    let end = closes.find(|end| !single || !in_a_word(text[end + close.len_utf8()..].chars().next()))?;
    let mut inside = start..end;
    // French puts spaces inside its quotes, as in `« Factures »`.
    if open == '\u{ab}' && !text[inside.clone()].trim().is_empty() {
        let held = &text[inside.clone()];
        inside.start += held.len() - held.trim_start().len();
        inside.end = inside.start + text[inside.start..end].trim_end().len();
    }
    Some((inside, end + close.len_utf8()))
}

#[derive(Debug, Clone)]
enum Piece {
    Phrase(Found),
    /// An ending such as `.pdf`.
    Ending(Range<usize>, String),
    Quoted(Range<usize>, Range<usize>),
    /// Words that are in no phrase.
    Other(Range<usize>),
}

impl Piece {
    fn at(&self) -> Range<usize> {
        match self {
            Piece::Phrase(found) => found.at.clone(),
            Piece::Ending(at, _) | Piece::Quoted(at, _) | Piece::Other(at) => at.clone(),
        }
    }

    fn breaks(&self) -> bool {
        matches!(self, Piece::Phrase(found) if found.tag.breaks())
    }

    fn is(&self, tags: &[Tag]) -> bool {
        matches!(self, Piece::Phrase(found) if tags.contains(&found.tag))
    }
}

/// Commas, and the marks of Chinese and Japanese that end a part of a sentence. What a name takes stops at them.
fn separates(text: &str, at: usize) -> bool {
    let Some(c) = text[at..].chars().next() else { return false };
    let beside = || {
        let next = text[at + c.len_utf8()..].chars().next();
        text[..at].chars().next_back().is_some_and(unspaced) || next.is_some_and(unspaced)
    };
    matches!(c, ',' | '、' | '，' | '；' | '。' | '：' | '！' | '？' | '（' | '）')
        || matches!(c, ';' | '(' | ')') && beside()
}

/// Whether a piece is one of those.
fn is_comma(text: &str, at: &Range<usize>) -> bool {
    separates(text, at.start)
}

fn pieces(text: &str, known: &Known) -> Vec<Piece> {
    let mut pieces: Vec<Piece> = Vec::new();
    let mut other: Option<usize> = None;
    let mut at = 0;
    // The folders that are there and are named where files go, as in `旅行の写真に移動`.
    let folders: Vec<(usize, usize)> = text
        .char_indices()
        .filter(|_| !text.is_ascii())
        .filter_map(|(start, _)| Some((start, known.folder_at(text, start)?)))
        .filter(|(start, end)| {
            edge(text, *start)
                && phrase_at(text, *end, known, false)
                    .is_some_and(|found| found.takes == Some(Side::Before) && is_target(found.tag))
        })
        .collect();
    while at < text.len() {
        let c = text[at..].chars().next().unwrap_or(' ');
        let here = if c.is_whitespace() || !edge(text, at) {
            None
        } else if let Some((inside, end)) = quoted_at(text, at) {
            Some(Piece::Quoted(at..end, inside))
        } else if separates(text, at) {
            Some(Piece::Phrase(Found {
                tag: Tag::And,
                at: at..at + c.len_utf8(),
                value: None,
                read: None,
                takes: None,
                places: Vec::new(),
            }))
        } else if let Some(&(_, end)) = folders.iter().find(|(start, _)| *start == at) {
            other.get_or_insert(at);
            at = end;
            continue;
        } else {
            // Right after `を` there is nothing for `に` to take, as in `をにもつに移動`.
            let bare =
                |found: &Found| found.takes == Some(Side::Before) && other.is_none() && text[..at].ends_with('を');
            // `を削除` isn't in `を削除済みに移動`, with a folder called `削除済み`.
            let limit = folders.iter().map(|(start, _)| *start).find(|start| *start > at).unwrap_or(text.len());
            let phrase = phrase_at(&text[..limit], at, known, false).filter(|found| !bare(found));
            let ending = ending_at(text, at);
            match (phrase, ending) {
                (Some(found), Some((end, ending))) if end > found.at.end => Some(Piece::Ending(at..end, ending)),
                (Some(found), _) => Some(Piece::Phrase(found)),
                (None, Some((end, ending))) => Some(Piece::Ending(at..end, ending)),
                // A website on its own.
                (None, None) => site(text, at, false).map(|(end, read)| {
                    let found = Found {
                        tag: Tag::From,
                        at: at..end,
                        value: Some(at..end),
                        read: Some(read),
                        takes: None,
                        places: Vec::new(),
                    };
                    Piece::Phrase(found)
                }),
            }
        };
        match here {
            Some(piece) => {
                if let Some(start) = other.take() {
                    pieces.push(Piece::Other(start..start + text[start..at].trim_end().len()));
                }
                at = piece.at().end;
                pieces.push(piece);
            }
            None => {
                if !c.is_whitespace() {
                    other.get_or_insert(at);
                }
                at += c.len_utf8();
            }
        }
    }
    if let Some(start) = other {
        pieces.push(Piece::Other(start..start + text[start..].trim_end().len()));
    }
    pieces
}

/// Words that join others, at either end of what a `{}` took.
fn trim_joins(pieces: &[Piece], mut range: Range<usize>) -> Range<usize> {
    while range.start < range.end && pieces[range.end - 1].is(&[Tag::And, Tag::Or]) {
        range.end -= 1;
    }
    while range.start < range.end && pieces[range.start].is(&[Tag::And, Tag::Or]) {
        range.start += 1;
    }
    range
}

/// A folder's name can have `和` or `と` in it, which join nothing there. Takes in the rest of a name that was cut
/// at one of them, without going back past `floor`.
fn whole_name(text: &str, pieces: &[Piece], mut range: Range<usize>, floor: usize) -> Range<usize> {
    let join = |j: usize| {
        let mut found = text[pieces[j].at()].chars();
        let one = found.next().is_some_and(|c| unspaced(c) && !matches!(c, '、' | '，')) && found.next().is_none();
        one && pieces[j].is(&[Tag::And, Tag::Or])
    };
    let other = |j: usize| matches!(pieces[j], Piece::Other(_));
    let glued = |j: usize| pieces[j].at().end == pieces[j + 1].at().start;
    if range.is_empty() {
        return range;
    }
    while range.start > floor && glued(range.start - 1) {
        let before = range.start - 1;
        // After `PDF`, as in `PDFと写真`, it joins two things.
        let lists = join(before)
            && before > 0
            && glued(before - 1)
            && matches!(&pieces[before - 1], Piece::Ending(..) | Piece::Phrase(Found { tag: Tag::Kind(_), .. }));
        if !(join(before) && !lists || other(before) && join(range.start)) {
            break;
        }
        range.start = before;
    }
    while range.end < pieces.len() && glued(range.end - 1) {
        if !(join(range.end) || other(range.end) && join(range.end - 1)) {
            break;
        }
        range.end += 1;
    }
    range
}

/// The pieces that a `{}` takes after the phrase at `i`. It takes at least one, whatever that is.
fn taken_after(pieces: &[Piece], i: usize) -> Range<usize> {
    let mut end = i + 1;
    while end < pieces.len() && (end == i + 1 || !pieces[end].breaks()) {
        end += 1;
    }
    trim_joins(pieces, i + 1..end)
}

/// One word, and more after `or` or a comma.
fn words_after(pieces: &[Piece], i: usize) -> Range<usize> {
    let mut end = (i + 2).min(pieces.len());
    while end + 1 < pieces.len() && pieces[end].is(&[Tag::Or, Tag::And]) && matches!(pieces[end + 1], Piece::Other(_)) {
        end += 2;
    }
    (i + 1).min(pieces.len())..end
}

/// The pieces that a `{}` takes before the phrase at `i`, without what was used already.
fn taken_before(text: &str, pieces: &[Piece], used: &[bool], i: usize) -> Range<usize> {
    let mut start = i;
    let target =
        matches!(&pieces[i], Piece::Phrase(found) if matches!(found.tag, Tag::To | Tag::CopyTo | Tag::CompressTo));
    let other = |j: usize| matches!(pieces[j], Piece::Other(_) | Piece::Quoted(..));
    // A name in Japanese or Chinese can have a particle such as `の` in the middle.
    let particle = |j: usize| {
        pieces[j].is(&[Tag::Filler, Tag::And]) && text[pieces[j].at()].starts_with(unspaced)
        // What is before `を` are the files, not the folder.
        && &text[pieces[j].at()] != "を"
    };
    // `書類箱` is one name, though it starts with a word for documents.
    let joined = |j: usize| {
        let (at, next) = (pieces[j].at(), pieces[j + 1].at());
        let weak = matches!(&pieces[j], Piece::Phrase(found) if !found.tag.breaks() && found.tag != Tag::Filler);
        weak && at.end == next.start && text[at].ends_with(unspaced) && text[next].starts_with(unspaced)
    };
    // Japanese particles are also just syllables, as `の` and `り` in `のりもの`.
    let kana = |j: usize| {
        !used[j]
            && pieces[j].is(&[Tag::Filler, Tag::And, Tag::Or])
            && text[pieces[j].at()].chars().all(|c| matches!(c, '\u{3041}'..='\u{309f}'))
            && &text[pieces[j].at()] != "を"
    };
    let glued = |j: usize| pieces[j].at().end == pieces[j + 1].at().start;
    // Where the word starts that these particles are the start of, if they are one.
    let word_start = |start: usize| {
        let mut run = start;
        while run > 0 && glued(run - 1) && kana(run - 1) {
            run -= 1;
        }
        if run == start {
            return None;
        }
        let Some(before) = run.checked_sub(1).filter(|before| glued(*before)) else { return Some(run) };
        let at = pieces[before].at();
        if other(before) || &text[at.clone()] == "を" || is_comma(text, &at) {
            return Some(run);
        }
        // In `PDFはのりもの`, the first one only ends what is before it.
        (run + 1 < start).then_some(run + 1)
    };
    loop {
        while start > 0
            && !used[start - 1]
            && (other(start - 1)
                || (start < i && joined(start - 1))
                || (start > 1
                    && (start < i || &text[pieces[start - 1].at()] == "の")
                    && particle(start - 1)
                    && other(start - 2)))
        {
            start -= 1;
            // `"a" or "b"`.
            if start > 1 && pieces[start - 1].is(&[Tag::Or]) && !used[start - 2] {
                start -= 1;
            }
        }
        // A folder can be called `PDFs`, and a name can end in such a word, as `家族写真` does.
        if start == i && i > 0 && !used[i - 1] && !pieces[i - 1].breaks() && !pieces[i - 1].is(&[Tag::Filler]) {
            start -= 1;
            let compound = start > 0 && glued(start - 1) && text[pieces[start].at()].starts_with(unspaced);
            // `旅行の写真に移動` goes to one folder.
            if compound && (other(start - 1) && !used[start - 1] || target && particle(start - 1)) {
                continue;
            }
        }
        // In `を音楽の思い出に`, nothing before `の` says which files.
        if target
            && start > 2
            && start < i
            && &text[pieces[start - 1].at()] == "の"
            && matches!(&pieces[start - 2], Piece::Phrase(Found { tag: Tag::Kind(_), .. }))
            && &text[pieces[start - 3].at()] == "を"
            && !used[start - 2]
            && glued(start - 2)
            && glued(start - 1)
        {
            start -= 2;
        }
        match word_start(start) {
            Some(first) if start > 0 => start = first,
            _ => break,
        }
    }
    start..i
}

/// Takes in what is joined to the words that a phrase takes before it, as both `画像` and `PDF` in `画像とPDF以外`.
fn with_list_before(text: &str, pieces: &[Piece], used: &[bool], mut range: Range<usize>) -> Range<usize> {
    let kind = |piece: &Piece| matches!(piece, Piece::Phrase(Found { tag: Tag::Kind(_), .. }));
    let ending = |piece: &Piece| matches!(piece, Piece::Ending(..));
    while !range.is_empty() && range.start > 1 && !used[range.start - 1] && !used[range.start - 2] {
        let (item, join, next) = (&pieces[range.start - 2], &pieces[range.start - 1], &pieces[range.start]);
        let comma = is_comma(text, &join.at());
        // `画像、PNG以外` can be about the PNGs among the images, and `画像、PDF以外` can't.
        let within = match (item, next) {
            (Piece::Phrase(Found { tag: Tag::Kind(kind), .. }), Piece::Ending(_, ending)) => {
                let name = format!("a{ending}");
                Matcher::types(kind).is_ok_and(|types| types.iter().any(|one| one.matches(&name, &name)))
            }
            _ => false,
        };
        let listed = !comma || (kind(next) || ending(next)) && !within;
        let is_item = kind(item) || ending(item) || matches!(item, Piece::Other(_) | Piece::Quoted(..));
        if !(join.is(&[Tag::And, Tag::Or]) && listed && is_item) {
            break;
        }
        range.start -= 2;
    }
    range
}

/// Whether the piece at `i` is ruled out with the one before it, which `join` joins it to.
fn goes_on(text: &str, pieces: &[Piece], i: usize, join: Tag, known: &Known) -> bool {
    match &pieces[i] {
        Piece::Ending(..) | Piece::Quoted(..) => true,
        Piece::Other(at) => {
            let words = &text[at.clone()];
            words.chars().any(in_word)
                && !words.split(|c: char| !in_word(c) && c != '\'').any(|word| known.is_small(word))
        }
        Piece::Phrase(found) => match found.tag {
            Tag::Kind(_) | Tag::Types(_) | Tag::Screenshots | Tag::From | Tag::Name | Tag::Text | Tag::Tagged => true,
            // `not older than a week and bigger than 5 MB` asks for the size.
            // `except PDFs and those of today` leaves out both too.
            Tag::Older | Tag::Newer | Tag::Unused | Tag::Larger | Tag::Smaller => {
                join == Tag::Or || i > 0 && stands_for_files(&text[pieces[i - 1].at()])
            }
            _ => false,
        },
    }
}

/// A word for the files that aren't named again, as in `and those of today`.
fn stands_for_files(word: &str) -> bool {
    const WORDS: &str = "lo|los|las|todo|todos|aquellos|alles|die|das|ceux|celles|tout|o|os|as|tudo|aqueles";
    let word = word.to_lowercase();
    WORDS.split('|').any(|one| one == word)
}

/// Words that can follow where files go, and aren't part of its name.
fn is_politeness(text: &str, piece: &Piece) -> bool {
    const AFTER: &str = "please|now|right now|thanks|thank you|for me|if|por favor|gracias|ahora|obrigado|obrigada|agora|bitte|danke|jetzt|sofort|merci|maintenant|svp|s'il te plaît|s’il te plaît|s'il vous plaît|s’il vous plaît|si tienen|si tiene|si son|cuando tengan|cuando tienen|cuando son|que tengan|que tienen|wenn sie|falls sie|se tiverem|se forem|quando tiverem|quando forem|que tenham|s'ils ont|s’ils ont|s'ils sont|s’ils sont|quand ils ont|quand ils sont|qui ont";
    let word = text[piece.at()].to_lowercase();
    piece.is(&[Tag::Filler]) && (AFTER.split('|').any(|one| one == word) || word == "when")
}

/// Where the files are said again after a folder, as in `a Trabajo todas las fotos`: the name ends before.
fn files_after(text: &str, pieces: &[Piece], range: &Range<usize>) -> Option<usize> {
    // Only as typed in small letters, and no `de`: `Copia de documentos` is a folder.
    const STARTS: &str = "the|my|all|these|el|la|los|las|mis|todos|todas|estos|estas|le|les|mes|tous|toutes|ces|die|der|das|meine|alle|diese|os|meus|minhas|bitte|por";
    let files = |piece: &Piece| {
        matches!(
            piece,
            Piece::Ending(..)
                | Piece::Phrase(Found { tag: Tag::Kind(_) | Tag::Types(_) | Tag::Screenshots | Tag::Copies, .. })
        )
    };
    (range.start + 1..range.end).find(|j| {
        let word = text[pieces[*j].at()].split_whitespace().next().unwrap_or_default();
        // In `Trabajo de mis documentos` they are a folder.
        let of = ["de", "da", "do", "of", "von"].contains(&&text[pieces[j - 1].at()]);
        let next = pieces[*j + 1..range.end].iter().find(|piece| !piece.is(&[Tag::Filler]));
        !of && pieces[*j].is(&[Tag::Filler, Tag::Every])
            && STARTS.split('|').any(|one| one == word)
            && next.is_some_and(files)
    })
}

/// Words that can be between `and` and what it joins.
fn is_article(text: &str, piece: &Piece) -> bool {
    const ARTICLES: [&str; 52] = [
        "lo",
        "aquellos",
        "aquellas",
        "aqueles",
        "aquelas",
        "ceux",
        "celles",
        "celui",
        "celle",
        "the",
        "my",
        "any",
        "a",
        "an",
        "all",
        "also",
        "el",
        "la",
        "los",
        "las",
        "mis",
        "un",
        "una",
        "le",
        "les",
        "mes",
        "mon",
        "une",
        "des",
        "du",
        "die",
        "der",
        "das",
        "den",
        "dem",
        "meine",
        "meinen",
        "alle",
        "ein",
        "eine",
        "einen",
        "os",
        "as",
        "o",
        "meus",
        "minhas",
        "um",
        "uma",
        "मेरी",
        "मेरे",
        "的",
        "の",
    ];
    piece.is(&[Tag::Filler]) && ARTICLES.contains(&text[piece.at()].to_lowercase().as_str())
}

/// Whether the `but` at `i` only joins an age or a size to what is before it. `everything but` is still `except`.
fn is_only_but(text: &str, pieces: &[Piece], i: usize) -> bool {
    let but = ["but", "pero", "aber", "mais", "mas"].contains(&text[pieces[i].at()].to_lowercase().as_str());
    let compares = [Tag::Older, Tag::Newer, Tag::Larger, Tag::Smaller, Tag::Unused];
    let every = |i: usize| pieces[i].is(&[Tag::Every]);
    // `keep PDFs but trash the rest`.
    let acts = pieces.get(i + 1).is_some_and(|next| next.is(&[Tag::Trash]));
    but && (acts || pieces.get(i + 1).is_some_and(|next| next.is(&compares))) && !(i > 0 && every(i - 1))
}

fn text_of<'a>(text: &'a str, pieces: &[Piece], range: &Range<usize>) -> Option<&'a str> {
    if range.is_empty() {
        return None;
    }
    if range.len() == 1
        && let Piece::Quoted(_, inside) = &pieces[range.start]
    {
        return Some(&text[inside.clone()]);
    }
    let (start, end) = (pieces[range.start].at().start, pieces[range.end - 1].at().end);
    Some(text[start..end].trim())
}

/// What a `{}` in the middle of a phrase holds, as it stands and as words with commas between them.
fn held_words(value: &str, tag: Tag, known: &Known) -> (Option<String>, Option<String>) {
    let mut value = value.to_owned();
    // `without a ni b` leaves out both, though `ni` alone is no `or`.
    if matches!(tag, Tag::NotName | Tag::NotText) {
        for nor in [" nor ", " ni ", " nem ", " noch "] {
            value = value.replace(nor, ", ");
        }
    }
    // `the word draft` is about `draft`.
    let said = ["the word ", "la palabra ", "das wort ", "le mot ", "a palavra "];
    let lower = value.to_lowercase();
    if let Some(said) = said.iter().find(|said| lower.starts_with(*said))
        && matches!(tag, Tag::Name | Tag::NotName)
    {
        value.drain(..said.len());
    }
    let value = value.as_str();
    let inner = pieces(value, known);
    let all = 0..inner.len();
    let free = text_of(value, &inner, &all).map(str::to_owned);
    let quoted = inner.iter().any(|piece| matches!(piece, Piece::Quoted(..)));
    let words = match tag {
        Tag::Name | Tag::NotName => Some(list(value, &inner, &all)),
        Tag::Text | Tag::NotText if quoted && inner.len() > 1 => Some(list(value, &inner, &all)),
        // A single one in quotes is the text as it stands.
        Tag::Text | Tag::NotText if !quoted => free.as_ref().map(|free| free.replace(" or ", ", ")),
        _ => free.clone(),
    };
    (free, words.filter(|words| !words.is_empty()))
}

/// Words with commas between them, from `invoice or receipt`.
fn list(text: &str, pieces: &[Piece], range: &Range<usize>) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut from = None;
    let mut flush = |from: &mut Option<usize>, to: usize| {
        if let Some(start) = from.take() {
            let words = text_of(text, pieces, &(start..to));
            out.extend(words.map(str::to_owned));
        }
    };
    for i in range.clone() {
        if pieces[i].is(&[Tag::Or, Tag::And]) {
            flush(&mut from, i);
        } else {
            from.get_or_insert(i);
        }
    }
    flush(&mut from, range.end);
    out.join(", ")
}

/// How much an age or a size is, such as `2 weeks` or `1500 MB`, to tell which of two is more.
fn amount(text: &str) -> f64 {
    let (number, unit) = text.split_once(' ').unwrap_or((text, ""));
    let unit = match unit {
        "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        "hour" | "hours" => 60.0,
        "day" | "days" => 1440.0,
        "week" | "weeks" => 10_080.0,
        "month" | "months" => 43_830.0,
        "year" | "years" => 525_960.0,
        _ => 1.0,
    };
    number.parse::<f64>().unwrap_or_default() * unit
}

fn add_line(lines: &mut Vec<(Ask, String)>, ask: Ask, text: String) {
    // No file has two types or comes from two sites, so another one joins the line that is there.
    let joins = matches!(ask, Ask::Type | Ask::NotType | Ask::From | Ask::NotFrom | Ask::Mostly);
    match lines.iter_mut().find(|(other, _)| *other == ask) {
        Some((_, old)) if joins => {
            if !old.split(", ").any(|word| word == text) {
                *old = format!("{old}, {text}");
            }
        }
        // An age or a size is asked once. Of two, both have to fit, so the narrower one counts: `older than a year
        // but not from last month` is older than a year.
        Some((_, old)) if matches!(ask, Ask::OlderThan | Ask::Unused | Ask::LargerThan) => {
            if amount(&text) > amount(old) {
                *old = text;
            }
        }
        Some((_, old)) if matches!(ask, Ask::NewerThan | Ask::SmallerThan) => {
            if amount(&text) < amount(old) {
                *old = text;
            }
        }
        Some((_, old)) if old.is_empty() => *old = text,
        _ => lines.push((ask, text)),
    }
}

const SPLITS: [Tag; 3] = [Tag::Split(Split::Year), Tag::Split(Split::Month), Tag::Split(Split::Day)];

/// The letter case that these words are the name of.
fn case_called(words: &str, known: &Known) -> Option<Case> {
    let phrases = known.langs.iter().flat_map(|lang| lang.phrases);
    phrases.into_iter().find_map(|(tag, all)| {
        let Tag::Case(case) = tag else { return None };
        all.split('|').any(|one| literal(words, 0, one) == Some(words.len())).then_some(*case)
    })
}

/// Whether the new name is rather what to do with the name, as in `include the date`.
fn instructs(name: &str) -> bool {
    const VERBS: [&str; 12] =
        ["include", "have", "has", "add", "use", "start", "begin", "end", "be", "by", "with", "contain"];
    let first = name.split_whitespace().next().unwrap_or_default().to_lowercase();
    VERBS.contains(&first.as_str()) && name.contains(' ')
}

/// `date name` and `{date} {name}` both mean the parts.
fn pattern(text: &str) -> String {
    if text.contains('{') {
        return text.to_owned();
    }
    const PARTS: [&str; 8] = ["date", "name", "time", "year", "month", "day", "title", "folder"];
    let word = |word: &str| {
        let lower = word.to_lowercase();
        if PARTS.contains(&lower.as_str()) { format!("{{{lower}}}") } else { word.to_owned() }
    };
    text.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

/// How the app's language asks this of an age, such as `newer than {}`.
pub fn phrase(ask: Ask, value: &str) -> Option<String> {
    let tag = match ask {
        Ask::OlderThan => Tag::Older,
        Ask::NewerThan => Tag::Newer,
        Ask::Unused => Tag::Unused,
        _ => return None,
    };
    let lang = words::of(language());
    let mut patterns = lang.phrases.iter().filter(|(other, _)| *other == tag).flat_map(|(_, all)| all.split('|'));
    let pattern = patterns.find(|pattern| pattern.contains("{}"))?;
    Some(pattern.replace("{}", value))
}

/// What the text says, in the app's language and in English.
#[cfg(test)]
pub fn read(text: &str) -> Reading {
    read_with(text, &[])
}

/// The same for a text that can also say in which of these folders to look.
pub fn read_with(text: &str, places: &[Place]) -> Reading {
    read_in(text, language(), sorta_core::HAS_TAGS, places)
}

/// The folders of the sidebar that these words are the whole name of, in the app's language or in English.
pub fn place_called(words: &str, places: &[Place]) -> Option<Vec<usize>> {
    Known::new(language(), places).place_called(words, true)
}

/// `tags` says whether this computer has tags on files.
fn read_in(text: &str, lang: Lang, tags: bool, places: &[Place]) -> Reading {
    let mut known = Known::new(lang, places);
    let reading = read_once(text, lang, tags, &known);
    let puts = || {
        let starts = text.char_indices().map(|(at, _)| at).filter(|at| edge(text, *at));
        let verbs = || known.langs.iter().flat_map(|lang| lang.puts.split('|')).filter(|verb| !verb.is_empty());
        starts.into_iter().any(|at| verbs().any(|verb| literal(text, at, verb).is_some()))
    };
    let only_splits = reading.said.split.is_some() && !Said { split: None, ..reading.said.clone() }.acts();
    if !reading.places.is_empty() && (only_splits || !reading.said.acts() && puts()) {
        known.puts = true;
        let other = read_once(text, lang, tags, &known);
        if other.said.folder.is_some() {
            return other;
        }
    }
    reading
}

/// `keep` says nothing in `keep PDFs in Work`. Next to the Trash, or after what else happens, it rules out.
fn leave_kept(text: &str, pieces: &mut [Piece], known: &Known) {
    let trashes = pieces.iter().any(|piece| piece.is(&[Tag::Trash]));
    let mut acted = false;
    for i in 0..pieces.len() {
        let after_comma = i > 0 && pieces[i - 1].is(&[Tag::And]);
        acted |= pieces[i].is(&[Tag::Trash, Tag::To, Tag::CopyTo]);
        let Piece::Phrase(found) = &mut pieces[i] else { continue };
        // In some languages the word for keeping also says to leave files alone.
        if !matches!(found.tag, Tag::Filler | Tag::Leave) || !(trashes || after_comma && acted) {
            continue;
        }
        let word = text[found.at.clone()].to_lowercase();
        let among = |all: &str| all.split('|').any(|one| one == word);
        // In Chinese, `把PDF留下` keeps what was said before it, and `保留PDF` what comes after.
        let looks_back = word.starts_with(unspaced)
            && pieces.get(i + 1).is_none_or(|next| next.is(&[Tag::And, Tag::Every, Tag::Trash]));
        let Piece::Phrase(found) = &mut pieces[i] else { continue };
        if known.langs.iter().any(|lang| among(lang.keeps)) {
            found.tag = if looks_back { Tag::Refuse } else { Tag::Not };
        } else if known.langs.iter().any(|lang| among(lang.kept_after)) {
            found.tag = Tag::Refuse;
        }
    }
}

/// In `supprime pas les PDF` and `lösche nicht die PDFs` the verb is what is ruled out, as in `don't delete`.
fn refuse_negated_verb(text: &str, pieces: &mut [Piece]) {
    let Some(not) = pieces.iter().position(|piece| piece.is(&[Tag::Not])) else { return };
    let plain = ["pas", "nicht", "no", "n\u{e3}o"].contains(&text[pieces[not].at()].to_lowercase().as_str());
    let verb = |piece: &Piece| piece.is(&[Tag::Trash, Tag::Filler]) && !is_article(text, piece);
    if plain
        && not > 0
        && pieces[..not].iter().all(verb)
        && let Piece::Phrase(found) = &mut pieces[not]
    {
        found.tag = Tag::Refuse;
    }
}

/// Whether it says how many, and isn't a number that a name can have, such as `2024`.
fn is_count(word: &str, known: &Known) -> bool {
    let word = word.to_lowercase();
    !word.is_empty() && word.len() <= 3 && word.bytes().all(|b| b.is_ascii_digit())
        || known.langs.iter().any(|lang| lang.numbers.iter().any(|(number, _)| *number == word))
}

/// What is left out by these words, which must not say something about files, as `the newest` does. The one of many
/// is left out too: `except invoices` is also about `invoice.pdf`. A count, as in `all but 3 files`, is no name.
fn left_out(words: &str, known: &Known) -> Option<String> {
    let words = words.split(", ");
    // Nor is a size a name, as in `menos 5 MB`.
    let sized = |word: &str| size(word, 0).is_some_and(|(end, _)| end == word.len());
    let one =
        words.map(|word| (!known.says_small(word) && !sized(word) && !is_count(word, known)).then(|| singular(word)));
    one.collect::<Option<Vec<_>>>().map(|words| words.join(", "))
}

fn read_once(text: &str, lang: Lang, tags: bool, known: &Known) -> Reading {
    let mut pieces = pieces(text, known);
    leave_kept(text, &mut pieces, known);
    refuse_negated_verb(text, &mut pieces);
    let mut used = vec![false; pieces.len()];
    let mut reading = Reading::default();
    let said = &mut reading.said;
    // Whether the next condition is ruled out, and whether `or` came after the last one.
    let (mut not, mut or) = (None::<usize>, false);
    let mut last_ask: Option<Ask> = None;
    // How often another question came after one, and how often `or` was between them.
    let (mut turns, mut ors) = (0, 0);
    // The last condition was ruled out, and what joins the next one to it.
    let mut ruling = false;
    let mut joined: Option<Tag> = None;
    // `rename … to …` and `copy … to …`.
    let mut renaming: Option<usize> = None;
    let mut copying: Option<usize> = None;
    let mut converting: Option<usize> = None;
    // The folders that were named, and whether that was right after where files go.
    let mut places: Vec<(Vec<usize>, bool)> = Vec::new();
    let mut to_ends: Option<usize> = None;
    // `in Work`, which was taken for where files go because no folder to look in is called that.
    let mut loose: Option<(usize, Range<usize>)> = None;
    // The words of a `{}` that comes before its phrase belong to it, whatever else they could mean.
    let mut claimed = vec![false; pieces.len()];
    let mut held: Vec<Range<usize>> = vec![0..0; pieces.len()];
    for (i, piece) in pieces.iter().enumerate() {
        if matches!(piece, Piece::Phrase(found) if found.takes == Some(Side::Before)) {
            held[i] = taken_before(text, &pieces, &claimed, i);
            if matches!(piece, Piece::Phrase(found) if found.tag == Tag::NotName) {
                held[i] = with_list_before(text, &pieces, &claimed, held[i].clone());
            }
            if matches!(piece, Piece::Phrase(found) if matches!(found.tag, Tag::To | Tag::CopyTo | Tag::CompressTo)) {
                held[i] = whole_name(text, &pieces, held[i].clone(), 0);
            }
            claimed[held[i].clone()].fill(true);
        }
    }
    let mut parts: Vec<Part> = Vec::new();
    let span = |range: &Range<usize>| {
        (!range.is_empty()).then(|| pieces[range.start].at().start..pieces[range.end - 1].at().end)
    };
    // Where the `not` that a part began with is. A verb such as `copy` is no part of the files after it.
    let mut lead: Option<usize> = None;
    let mut i = 0;
    while i < pieces.len() {
        let here = i;
        i += 1;
        if used[here] || claimed[here] {
            continue;
        }
        if let Some(tag) = joined
            && not.is_none()
            && goes_on(text, &pieces, here, tag, known)
        {
            // `except PDFs and images` leaves out both.
            (not, or) = (Some(here - 1), false);
        }
        match &pieces[here] {
            Piece::Phrase(found) if matches!(found.tag, Tag::And | Tag::Or) => {
                let comma = is_comma(text, &found.at);
                // In `not drafts, invoices to Bills` nothing else says which files.
                // `screenshots and PDFs` are both, though the first are known by their names.
                let beside = |tag: fn(&Piece) -> bool| (tag(&pieces[here - 1]), pieces.get(here + 1).is_some_and(tag));
                let shot = |piece: &Piece| piece.is(&[Tag::Screenshots]);
                let kind = |piece: &Piece| {
                    matches!(piece, Piece::Ending(..) | Piece::Phrase(Found { tag: Tag::Kind(_) | Tag::Types(_), .. }))
                };
                if here > 0
                    && !ruling
                    && matches!((beside(shot), beside(kind)), ((true, _), (_, true)) | ((_, true), (true, _)))
                {
                    or = true;
                }
                if ruling && !(comma && said.lines.len() < 2 && !said.acts()) {
                    joined = Some(found.tag);
                }
            }
            piece if joined.is_some() && (is_article(text, piece) || stands_for_files(&text[piece.at()])) => {}
            _ => (ruling, joined) = (false, None),
        }
        let before = said.clone();
        let mut added: Vec<(Ask, String)> = Vec::new();
        let mut add = |said: &mut Said, ask: Ask, value: String| {
            added.push((ask, value.clone()));
            let same = |last: Ask| last == ask || last.field() == "Type" && ask.field() == "Type";
            // Every file fits, whatever else is asked.
            if ask != Ask::Every {
                if last_ask.is_some_and(|last| !same(last)) {
                    turns += 1;
                    ors += usize::from(or);
                }
                if or
                    && last_ask == Some(ask)
                    && matches!(ask, Ask::Name | Ask::Text | Ask::Starts | Ask::Ends | Ask::Tagged)
                    && let Some((_, last)) = said.lines.iter_mut().rfind(|(other, _)| *other == ask)
                {
                    // `named tax or named bill` is one question.
                    *last = format!("{last}, {value}");
                    or = false;
                    return;
                }
                (last_ask, or) = (Some(ask), false);
            }
            add_line(&mut said.lines, ask, value);
        };
        match &pieces[here] {
            Piece::Ending(_, ending) => {
                ruling = not.is_some();
                let ask = if not.take().is_some() { Ask::NotType } else { Ask::Type };
                add(said, ask, ending.clone());
                used[here] = true;
                reading.pieces += 1;
                let at = pieces[here].at();
                let start = lead.take().unwrap_or(at.start);
                parts.push(Part { at: start..at.end, value: Some(at), what: What::Files(ask, ending.clone()) });
            }
            Piece::Quoted(_, inside) => {
                ruling = not.is_some();
                let ask = if not.take().is_some() { Ask::NotName } else { Ask::Name };
                add(said, ask, text[inside.clone()].to_owned());
                used[here] = true;
                reading.pieces += 1;
                let start = lead.take().unwrap_or(pieces[here].at().start);
                let what = What::Files(ask, text[inside.clone()].to_owned());
                parts.push(Part { at: start..pieces[here].at().end, value: Some(inside.clone()), what });
            }
            Piece::Other(_) => {
                // `not draft`.
                if not.take().is_some() {
                    ruling = true;
                    // The words can be after an article, as in `except my invoices`.
                    let mut range = words_after(&pieces, here - 1);
                    if said.lines.is_empty() && !said.acts() {
                        // `not drafts, invoices to Bills` wants the invoices.
                        let comma = (range.start..range.end).find(|j| is_comma(text, &pieces[*j].at()));
                        range.end = comma.unwrap_or(range.end);
                    }
                    let words = list(text, &pieces, &range);
                    let mut places_out = Vec::new();
                    let mut names_out = Vec::new();
                    for word in words.split(", ") {
                        match known.place_called(word, true) {
                            Some(found) => places_out.extend(found),
                            None => names_out.push(word),
                        }
                    }
                    let names = match names_out.is_empty() {
                        true => Some(String::new()),
                        false => left_out(&names_out.join(", "), known),
                    };
                    // `except the newest` is no name, so nothing is made of it.
                    // `except the ones I sent` says something about them, and `sent` is no name.
                    let clause = text[pieces[here - 1].at().start..pieces[here].at().start]
                        .split(|c: char| !in_word(c) && c != '\'')
                        .any(|word| ["i", "we", "you", "i've", "we've"].contains(&word.to_lowercase().as_str()));
                    let Some(names) = names.filter(|_| !clause) else { continue };
                    for name in names.split(", ").filter(|name| !name.is_empty()) {
                        add(said, Ask::NotName, name.to_owned());
                    }
                    if let Some(value) = span(&range) {
                        let what = match places_out.is_empty() {
                            true => What::Files(Ask::NotName, names),
                            false => What::Places(places_out.clone(), true),
                        };
                        let at = lead.take().unwrap_or(value.start)..value.end;
                        parts.push(Part { at, value: Some(value), what });
                    }
                    reading.not_places.extend(places_out);
                    used[range].fill(true);
                    reading.pieces += 1;
                }
            }
            Piece::Phrase(found) => {
                let value = found.value.clone().map(|value| text[value].to_owned());
                // The text of the `{}`, and the pieces that it took.
                let (free, took) = match found.takes {
                    Some(side) => {
                        let range = match side {
                            Side::Before => held[here].clone(),
                            Side::After => match found.tag {
                                Tag::Name
                                | Tag::NotName
                                | Tag::Starts
                                | Tag::Ends
                                | Tag::Tagged
                                | Tag::NotTagged
                                | Tag::Label
                                | Tag::Untag
                                | Tag::Mostly => words_after(&pieces, here),
                                Tag::To | Tag::CopyTo => {
                                    let mut range = whole_name(text, &pieces, taken_after(&pieces, here), here + 1);
                                    if let Some(end) = files_after(text, &pieces, &range) {
                                        range.end = end;
                                    }
                                    // `to Work please` goes to Work.
                                    // The comma before it isn't part of the name either.
                                    while range.len() > 1
                                        && (is_politeness(text, &pieces[range.end - 1])
                                            || pieces[range.end - 1].is(&[Tag::And]))
                                    {
                                        range.end -= 1;
                                    }
                                    range
                                }
                                _ => taken_after(&pieces, here),
                            },
                        };
                        (text_of(text, &pieces, &range).map(str::to_owned), range)
                    }
                    None => (value.clone(), here..here),
                };
                // Words between the two ends of a phrase can be in quotes, or a list: `with “a” or b in the name`.
                let held = found.value.clone().filter(|_| found.takes.is_none() && found.tag.value() == Value::Free);
                let held = held.map(|range| held_words(&text[range], found.tag, known));
                let between = held.is_some();
                let (free, words) = match held {
                    Some((free, words)) => (free, words),
                    None if found.takes.is_some() => {
                        (free, Some(list(text, &pieces, &took)).filter(|words| !words.is_empty()))
                    }
                    None => (free, value.clone()),
                };
                // In Spanish, `pasa` converts and also moves: without a kind of picture, it moves.
                if found.tag == Tag::To
                    && let Some(verb) = converting
                    && free.as_deref().and_then(format_named).is_none()
                    && known.also_moves(&text[pieces[verb].at()])
                {
                    converting = None;
                    used[verb] = true;
                }
                // `除了发票以外` says it twice.
                if found.tag == Tag::NotName && not.is_some_and(|j| matches!(&text[pieces[j].at()], "除" | "除了")) {
                    not = None;
                    lead = None;
                }
                let mut understood = true;
                let ruled = not.is_some() && !matches!(found.tag, Tag::Filler | Tag::And | Tag::Or | Tag::Not);
                // `not everything` or `not to Work` can't be said by a rule.
                let can_be_ruled = matches!(
                    found.tag,
                    Tag::Kind(_)
                        | Tag::Types(_)
                        | Tag::Screenshots
                        | Tag::Older
                        | Tag::Newer
                        | Tag::Larger
                        | Tag::Smaller
                        | Tag::From
                        | Tag::NotFrom
                        | Tag::Name
                        | Tag::Text
                        | Tag::Tagged
                        | Tag::NotTagged
                        | Tag::In
                        | Tag::InSaved
                        | Tag::Subfolders
                );
                match found.tag {
                    Tag::Refuse => understood = false,
                    _ if ruled && !can_be_ruled => understood = false,
                    Tag::Label | Tag::Untag | Tag::Tagged | Tag::NotTagged if !tags => understood = false,
                    Tag::Filler => {
                        reading.talks = true;
                        used[here] = true;
                        continue;
                    }
                    Tag::And => {
                        used[here] = true;
                        continue;
                    }
                    Tag::Or => {
                        (or, used[here]) = (true, true);
                        continue;
                    }
                    // `older than 2 weeks but newer than a month` has two conditions.
                    Tag::Not if is_only_but(text, &pieces, here) => {
                        used[here] = true;
                        continue;
                    }
                    Tag::Not => {
                        (not, used[here]) = (Some(here), true);
                        lead = Some(found.at.start);
                        continue;
                    }
                    Tag::Kind(kind) => {
                        let ask = if ruled { Ask::NotType } else { Ask::Type };
                        add(said, ask, kind_word(kind));
                    }
                    Tag::Types(endings) => {
                        for ending in endings.split(", ") {
                            add(said, if ruled { Ask::NotType } else { Ask::Type }, ending.to_owned());
                        }
                    }
                    Tag::Screenshots => {
                        let ask = if ruled { Ask::NotName } else { Ask::Name };
                        add(said, ask, screenshot_names(lang));
                    }
                    Tag::Copies => add(said, Ask::ExtraCopy, String::new()),
                    Tag::Every => add(said, Ask::Every, String::new()),
                    Tag::Folders => said.folders = true,
                    Tag::Mostly => match words.filter(|words| Matcher::types(words).is_ok()) {
                        Some(words) => {
                            said.folders = true;
                            add(said, Ask::Mostly, words);
                        }
                        None => understood = false,
                    },
                    Tag::Empty => {
                        said.folders = true;
                        add(said, Ask::Empty, String::new());
                    }
                    Tag::In | Tag::InSaved if ruled => reading.not_places.extend(&found.places),
                    Tag::In | Tag::InSaved => places.push((found.places.clone(), to_ends == Some(here))),
                    Tag::Everywhere => {}
                    Tag::Subfolders => said.subfolders = Some(!ruled),
                    Tag::NoSubfolders => said.subfolders = Some(false),
                    Tag::Older | Tag::Newer | Tag::Unused | Tag::Larger | Tag::Smaller => {
                        let ask = match (found.tag, ruled) {
                            (Tag::Older, false) | (Tag::Newer, true) => Ask::OlderThan,
                            (Tag::Newer, false) | (Tag::Older, true) => Ask::NewerThan,
                            (Tag::Larger, false) | (Tag::Smaller, true) => Ask::LargerThan,
                            (Tag::Smaller, false) | (Tag::Larger, true) => Ask::SmallerThan,
                            _ => Ask::Unused,
                        };
                        add(said, ask, found.read.clone().unwrap_or_default());
                    }
                    Tag::From | Tag::NotFrom => {
                        let ask = if ruled != (found.tag == Tag::NotFrom) { Ask::NotFrom } else { Ask::From };
                        add(said, ask, found.read.clone().unwrap_or_default());
                    }
                    // `about a week old` is an age that no rule can ask, and not text inside.
                    Tag::Text
                        if text[found.at.clone()].eq_ignore_ascii_case("about")
                            && free
                                .as_deref()
                                .is_some_and(|words| known.langs.iter().any(|lang| age(words, 0, lang).is_some())) =>
                    {
                        understood = false;
                    }
                    Tag::Name | Tag::NotName | Tag::Starts | Tag::Ends | Tag::Text | Tag::NotText => {
                        let ask = match found.tag {
                            Tag::Name if ruled => Ask::NotName,
                            Tag::Text if ruled => Ask::NotText,
                            Tag::Name => Ask::Name,
                            Tag::NotName => Ask::NotName,
                            Tag::Starts => Ask::Starts,
                            Tag::Ends => Ask::Ends,
                            Tag::Text => Ask::Text,
                            _ => Ask::NotText,
                        };
                        let words = match ask {
                            // Text can have `and` in it.
                            // In quotes, it is the text to look for as it stands.
                            Ask::Text | Ask::NotText
                                if !between && !matches!(pieces.get(took.start), Some(Piece::Quoted(..))) =>
                            {
                                free.clone().map(|text| text.replace(" or ", ", "))
                            }
                            _ => words,
                        };
                        // `except gif`, said after the word, can mean a type.
                        let kind = (ask == Ask::NotName && took.len() == 1).then(|| match &pieces[took.start] {
                            Piece::Ending(_, ending) => Some(ending.clone()),
                            Piece::Phrase(Found { tag: Tag::Kind(kind), .. }) => Some(kind_word(kind)),
                            _ => None,
                        });
                        // `not named Work` is about names, and not about the folder that `except Work` means.
                        let place = words.as_ref().filter(|_| ask == Ask::NotName && found.takes == Some(Side::Before));
                        if ask == Ask::NotName && found.takes == Some(Side::Before) && took.len() > 1 {
                            // `画像とPDF以外` leaves out both.
                            for item in pieces[took.clone()].split(|piece| piece.is(&[Tag::And, Tag::Or])) {
                                match item {
                                    [Piece::Ending(_, ending)] => add(said, Ask::NotType, ending.clone()),
                                    [Piece::Phrase(Found { tag: Tag::Kind(kind), .. })] => {
                                        add(said, Ask::NotType, kind_word(kind));
                                    }
                                    [Piece::Quoted(_, inside)] => add(said, ask, text[inside.clone()].to_owned()),
                                    [first, .., last] => {
                                        match left_out(text[first.at().start..last.at().end].trim(), known) {
                                            Some(words) => add(said, ask, words),
                                            None => understood = false,
                                        }
                                    }
                                    [one] => match left_out(text[one.at()].trim(), known) {
                                        Some(words) => add(said, ask, words),
                                        None => understood = false,
                                    },
                                    [] => {}
                                }
                            }
                        } else {
                            match (kind.flatten(), words.clone()) {
                                _ if let Some(found) = place.and_then(|words| known.place_called(words, true)) => {
                                    reading.not_places.extend(found);
                                }
                                (Some(kind), _) => add(said, Ask::NotType, kind),
                                (None, Some(words)) if ask == Ask::NotName && found.takes == Some(Side::Before) => {
                                    match left_out(&words, known) {
                                        Some(words) => add(said, ask, words),
                                        None => understood = false,
                                    }
                                }
                                // `名称不含发票和合同的` leaves out both. Each on its own only leaves out more.
                                (None, Some(words)) if ask == Ask::NotName && words.starts_with(unspaced) => {
                                    let joins = ['和', '与', '及', '或', '、', '，', ',', 'と', 'や'];
                                    for word in words.split(joins).filter(|word| !word.trim().is_empty()) {
                                        add(said, ask, word.trim().to_owned());
                                    }
                                }
                                // `not named invoices`.
                                (None, Some(words)) if ask == Ask::NotName => {
                                    let one: Vec<String> = words.split(", ").map(singular).collect();
                                    add(said, ask, one.join(", "));
                                }
                                (None, Some(words)) => add(said, ask, words),
                                (None, None) => understood = false,
                            }
                        }
                    }
                    Tag::Tagged | Tag::NotTagged => match words {
                        Some(words) => {
                            let ask = if ruled != (found.tag == Tag::NotTagged) { Ask::NotTagged } else { Ask::Tagged };
                            add(said, ask, words);
                        }
                        None => understood = false,
                    },
                    Tag::Trash if said.folder.is_none() => said.trash = true,
                    Tag::Compress => said.compress = true,
                    Tag::Leave => said.leave = true,
                    Tag::Untag => match free.clone().filter(|_| said.untags.is_none()) {
                        Some(tag) => said.untags = Some(tag),
                        None => understood = false,
                    },
                    Tag::CompressTo => match free.clone().filter(|_| said.folder.is_none() && !said.trash) {
                        Some(folder) => {
                            said.compress = true;
                            said.folder = Some(folder.trim_end_matches(['.', '。', '।']).to_owned());
                            to_ends = Some(took.end.max(here + 1));
                        }
                        None => understood = false,
                    },
                    Tag::Rename => {
                        renaming = Some(here);
                        continue;
                    }
                    Tag::Copy => {
                        copying = Some(here);
                        continue;
                    }
                    Tag::Convert => {
                        converting = Some(here);
                        continue;
                    }
                    // `convert heic to jpg`, or a phrase that says it in one.
                    Tag::ConvertTo | Tag::To if found.tag == Tag::ConvertTo || converting.is_some() => {
                        let verb = converting.take();
                        match free.as_deref().and_then(format_named).filter(|_| said.convert.is_none()) {
                            Some(format) => {
                                said.convert = Some(format);
                                used[verb.unwrap_or(here)] = true;
                            }
                            // `convert the PDFs to Documents` isn't something Sorta does.
                            None => understood = false,
                        }
                    }
                    // `tag pdfs` doesn't name a tag.
                    Tag::Label
                        if pieces.get(took.start).is_some_and(|piece| {
                            matches!(piece, Piece::Ending(..)) || matches!(piece, Piece::Phrase(f) if !f.tag.breaks())
                        }) =>
                    {
                        understood = false;
                    }
                    Tag::To | Tag::CopyTo | Tag::Label | Tag::RenameTo => {
                        let tag = match renaming.take() {
                            Some(verb) if found.tag == Tag::To => {
                                used[verb] = true;
                                Tag::RenameTo
                            }
                            other => {
                                renaming = other;
                                match copying.take() {
                                    Some(verb) if found.tag == Tag::To => {
                                        used[verb] = true;
                                        Tag::CopyTo
                                    }
                                    other => {
                                        copying = other;
                                        found.tag
                                    }
                                }
                            }
                        };
                        let word = text[found.at.clone()].to_lowercase();
                        let is_loose = known.langs.iter().any(|lang| lang.loose.split('|').any(|one| one == word));
                        // `PDFs in Recipts to Work`: what it called `in` was meant to be where to look.
                        if tag == Tag::To
                            && !is_loose
                            && let Some((was, held)) = loose.take()
                        {
                            reading.no_place = text_of(text, &pieces, &held).map(str::to_owned);
                            used[was] = false;
                            used[held].fill(false);
                            said.folder = None;
                        }
                        let free = free.map(|free| free.trim_end_matches(['.', '。', '।']).to_owned());
                        let free = free.filter(|free| !free.is_empty());
                        let trash = said.trash;
                        let target = match tag {
                            Tag::CopyTo => &mut said.copy_to,
                            Tag::Label => &mut said.tags,
                            Tag::RenameTo => &mut said.rename,
                            _ => &mut said.folder,
                        };
                        // `rename to lowercase` is about the letters, and `rename to have the date` is no name.
                        let quoted = took.len() == 1 && matches!(pieces[took.start], Piece::Quoted(..));
                        if let Some(new) = free.as_deref().filter(|_| tag == Tag::RenameTo && !quoted) {
                            if let Some(case) = case_called(new, known) {
                                said.case = Some(case);
                                used[here] = true;
                                used[took.clone()].fill(true);
                                reading.pieces += 1;
                                let start = lead.take().unwrap_or(found.at.start);
                                let end = span(&took).map_or(found.at.end, |held| held.end);
                                parts.push(Part { at: start..end, value: span(&took), what: What::Case(case) });
                                continue;
                            }
                            if pieces[took.start].is(&SPLITS) || instructs(new) {
                                continue;
                            }
                        }
                        match free {
                            // Only one of each.
                            Some(free) if target.is_none() && !(tag == Tag::To && trash) => {
                                *target = Some(if tag == Tag::RenameTo { pattern(&free) } else { free });
                                to_ends = Some(took.end.max(here + 1));
                                if tag == Tag::To && is_loose && !known.places.is_empty() {
                                    loose = Some((here, took.clone()));
                                }
                            }
                            _ => understood = false,
                        }
                    }
                    Tag::Replace => {
                        let with = (here + 1..pieces.len()).find(|j| pieces[*j].is(&[Tag::With]));
                        let old = match with {
                            Some(with) => text_of(text, &pieces, &(here + 1..with)),
                            None => None,
                        };
                        match (with, old) {
                            (Some(with), Some(old)) => {
                                let range = taken_after(&pieces, with);
                                let new = text_of(text, &pieces, &range).unwrap_or_default();
                                said.replace = Some((old.to_owned(), new.to_owned()));
                                let end = range.end.max(with + 1);
                                used[here + 1..end].fill(true);
                            }
                            _ => understood = false,
                        }
                    }
                    Tag::With => {
                        used[here] = true;
                        continue;
                    }
                    Tag::Clean => said.clean = true,
                    Tag::Case(case) => said.case = Some(case),
                    Tag::Split(split) => said.split = Some(split),
                    Tag::Trash | Tag::ConvertTo => understood = false,
                }
                if understood {
                    // What the phrase added to the rule, which is what it is shown as.
                    let mut whats: Vec<What> = added.drain(..).map(|(ask, value)| What::Files(ask, value)).collect();
                    if said.folders && !before.folders && whats.is_empty() {
                        whats.push(What::Folders);
                    }
                    if said.subfolders != before.subfolders {
                        whats.extend(said.subfolders.map(What::Subfolders));
                    }
                    if said.trash && !before.trash {
                        whats.push(What::Trash);
                    }
                    let new = |now: &Option<String>, was: &Option<String>| now.clone().filter(|_| now != was);
                    if said.compress && !before.compress {
                        whats.push(What::Compress);
                    }
                    if said.leave && !before.leave {
                        whats.push(What::Leave);
                    }
                    whats.extend(new(&said.untags, &before.untags).map(What::Untag));
                    whats.extend(new(&said.folder, &before.folder).map(What::MoveTo));
                    whats.extend(new(&said.copy_to, &before.copy_to).map(What::CopyTo));
                    if said.convert != before.convert {
                        whats.extend(said.convert.map(What::ConvertTo));
                    }
                    whats.extend(new(&said.tags, &before.tags).map(What::TagWith));
                    whats.extend(new(&said.rename, &before.rename).map(What::RenameTo));
                    if said.replace != before.replace {
                        whats.extend(said.replace.clone().map(|(old, new)| What::Replace(old, new)));
                    }
                    if said.clean && !before.clean {
                        whats.push(What::Clean);
                    }
                    if said.case != before.case {
                        whats.extend(said.case.map(What::Case));
                    }
                    if said.split != before.split {
                        whats.extend(said.split.map(What::Split));
                    }
                    if matches!(found.tag, Tag::In | Tag::InSaved) {
                        whats.push(What::Places(found.places.clone(), ruled));
                    }
                    let held = span(&took);
                    let value = held.clone().or_else(|| found.value.clone());
                    let start = found.at.start.min(held.as_ref().map_or(usize::MAX, |held| held.start));
                    let end = found.at.end.max(held.map_or(0, |held| held.end));
                    let start = lead.take().map_or(start, |lead| lead.min(start));
                    if let Some(what) = whats.pop() {
                        parts.push(Part { at: start..end, value, what });
                    }
                    used[here] = true;
                    used[took].fill(true);
                    reading.pieces += 1;
                    ruling = ruled || matches!(found.tag, Tag::NotName | Tag::NotFrom | Tag::NotText | Tag::NotTagged);
                    if ruled {
                        not = None;
                    }
                }
                continue;
            }
        }
        if used[here] {
            not = None;
        }
    }
    for (i, piece) in pieces.iter().enumerate() {
        let Piece::Other(at) = piece else { continue };
        if used[i] {
            continue;
        }
        let words = &text[at.clone()];
        if let Some(found) = known.place_called(words, true) {
            // `downloads older than a year`.
            let what = What::Places(found.clone(), false);
            parts.push(Part { at: at.clone(), value: Some(at.clone()), what });
            places.push((found, false));
            reading.pieces += 1;
            used[i] = true;
        } else if words.chars().all(|c| ".:;!?\u{2026}。！？।".contains(c)) {
            used[i] = true;
        } else if ![i.wrapping_sub(1), i + 1].iter().any(|j| pieces.get(*j).is_some_and(|piece| piece.is(&[Tag::Or])))
            // With `or`, they would have to add files.
            && words.chars().filter(|c| in_word(*c)).count() > 1
            && !known.says_small(words)
            && !is_count(words, known)
            // What a `not` couldn't rule out is never looked for instead.
            && !pieces[..i].iter().rev().find(|piece| !piece.is(&[Tag::Filler])).is_some_and(|piece| piece.is(&[Tag::Not]))
            // The `6 months` of `1 year and 6 months` is no name.
            && !known.langs.iter().any(|lang| age(text, at.start, lang).is_some())
            && size(text, at.start).is_none()
        {
            reading.names.push(at.clone());
        }
    }
    // With more than one, the one right after where files go is part of that.
    if places.len() > 1 && places.iter().filter(|(_, after)| *after).count() == 1 {
        let at = places.iter().position(|(_, after)| *after).unwrap_or_default();
        reading.inside = places.remove(at).0;
    }
    // `In Downloads, PDFs on my Desktop`: the bar writes the first by itself, and what is said after it counts.
    let place = |piece: &Piece| matches!(piece, Piece::Phrase(found) if found.tag.value() == Value::Place);
    let next = pieces.iter().skip(1).find(|piece| !piece.is(&[Tag::And]));
    if places.len() > 1 && pieces.first().is_some_and(place) && !next.is_some_and(place) {
        places.remove(0);
    }
    if pieces.iter().any(|piece| piece.is(&[Tag::Everywhere])) {
        places.clear();
    }
    reading.places = places.into_iter().flat_map(|(found, _)| found).collect();
    // Everything that did something is lit, with the words that join it, and the rest is not understood.
    reading.lit.clear();
    for (i, piece) in pieces.iter().enumerate() {
        let joins = piece.is(&[Tag::Filler, Tag::And, Tag::Or, Tag::With]);
        // A `not` that found nothing to rule out did nothing.
        let idle = piece.is(&[Tag::Not]) && not.is_some_and(|start| start == i);
        if (used[i] || joins) && !idle { &mut reading.lit } else { &mut reading.unknown }.push(piece.at());
    }
    if ors > 0 {
        reading.said.any = true;
        reading.said.lines.retain(|(ask, _)| *ask != Ask::Every);
    }
    folder_words(&mut reading.said);
    for part in &mut parts {
        if let What::Files(ask, _) = &mut part.what
            && reading.said.folders
        {
            *ask = match *ask {
                Ask::Type => Ask::Mostly,
                Ask::NotType => Ask::HasNoType,
                ask => ask,
            };
        }
    }
    parts.sort_by_key(|part| part.at.start);
    // A rule only asks how long ago, so `yesterday` takes today's files too. None of those may go to the Trash.
    let vague = |part: &&Part| {
        let words = text[part.at.clone()].to_lowercase();
        matches!(part.what, What::Files(Ask::NewerThan, _))
            && known.langs.iter().any(|lang| lang.vague.split('|').any(|one| one == words))
    };
    if let Some(part) = parts.iter().find(vague).filter(|_| reading.said.trash) {
        return Reading { unknown: vec![part.at.clone()], ..Reading::default() };
    }
    reading.parts = parts;
    // Where one part rules out another, leaving either away could take far more files than was said.
    // `PDFs older than a month or bigger than 1 GB` is both too, as a rule asks for all of it or for one of it.
    if !reading.said.fits_together() || ors > 0 && ors < turns {
        let all = text.len() - text.trim_start().len()..text.trim_end().len();
        return Reading { unknown: vec![all], ..Reading::default() };
    }
    reading
}

/// The kind of picture that someone means by the words where one goes, such as `JPG files`.
fn format_named(words: &str) -> Option<Format> {
    let words = words.trim().trim_end_matches(['.', '。', '।']).to_lowercase();
    // What can be around it: `jpg files`, `jpg format`, German's `um`, and the word for a format elsewhere.
    let around = [" files", " images", " format", " um", "格式", "形式", " फ़ाइल"];
    let words = around.iter().fold(words.as_str(), |words, end| words.strip_suffix(end).unwrap_or(words).trim_end());
    Format::parse(words).or_else(|| Format::parse(words.strip_suffix('s')?))
}

/// A rule about folders asks what is in them, and not what type they are.
fn folder_words(said: &mut Said) {
    if !said.folders {
        return;
    }
    for (ask, _) in &mut said.lines {
        *ask = match *ask {
            Ask::Type => Ask::Mostly,
            Ask::NotType => Ask::HasNoType,
            ask => ask,
        };
    }
}

/// What screenshots are called: in English on most computers, and in their own language on a Mac that has one.
fn screenshot_names(lang: Lang) -> String {
    let own = match lang {
        Lang::English => "",
        Lang::Spanish => ", captura de pantalla",
        Lang::German => ", bildschirmfoto",
        Lang::French => ", capture d\u{2019}\u{e9}cran",
        Lang::Portuguese => ", captura de tela, captura de ecr\u{e3}",
        Lang::Hindi => ", \u{938}\u{94d}\u{915}\u{94d}\u{930}\u{940}\u{928}\u{936}\u{949}\u{91f}",
        Lang::Japanese => ", \u{30b9}\u{30af}\u{30ea}\u{30fc}\u{30f3}\u{30b7}\u{30e7}\u{30c3}\u{30c8}",
        Lang::Chinese => ", \u{622a}\u{5c4f}, \u{5c4f}\u{5e55}\u{622a}\u{56fe}",
    };
    format!("screenshot, screen shot{own}")
}

/// The folder, website or tag that the text ends in the middle of, and where what there is of it starts.
pub fn unfinished(text: &str) -> Option<(Slot, usize)> {
    let langs = Known::new(language(), &[]).langs;
    let slot = |tag: Tag| match tag {
        Tag::To | Tag::CopyTo | Tag::CompressTo => Some(Slot::Folder),
        Tag::From | Tag::NotFrom => Some(Slot::Site),
        Tag::Label | Tag::Untag | Tag::Tagged | Tag::NotTagged => Some(Slot::Tag),
        _ => None,
    };
    let mut found = None;
    let starts = text.char_indices().map(|(at, _)| at).filter(|at| edge(text, *at));
    for at in starts {
        for lang in &langs {
            for (tag, patterns) in lang.phrases {
                let Some(slot) = slot(*tag) else { continue };
                // Only phrases that start the words of someone's own can be finished.
                let before = patterns.split('|').filter_map(|pattern| pattern.strip_suffix("{}"));
                for before in before.map(str::trim).filter(|before| !before.is_empty()) {
                    let Some(end) = literal(text, at, before) else { continue };
                    let start = skip_spaces(text, end);
                    let spaced = start > end || text[..end].ends_with(unspaced);
                    let later = found.is_some_and(|(_, last)| last >= start);
                    if spaced && start < text.len() && !later {
                        found = Some((slot, start));
                    }
                }
            }
        }
    }
    found
}

#[cfg(test)]
mod tests;
