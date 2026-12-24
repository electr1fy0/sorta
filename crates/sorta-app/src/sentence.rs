//! A rule typed as a sentence, such as `screenshots older than a month to Trash`.
//!
//! There is no guessing: Sorta knows a list of set phrases in each language (`words.rs`), and a word that is in
//! none of them is left alone and reported. A phrase may leave room for something of the person's own, which is
//! `{}` in it: an age, a size, a website, or any text such as the name of a folder.

mod words;

use std::ops::Range;

use sorta_core::case::Case;
use sorta_core::conditions::{Age, Size};
use sorta_core::config::{Matcher, is_known_type, kind_word};
use sorta_core::i18n::{Lang, language};

use crate::builder::{Ask, Split};

/// What a phrase means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tag {
    /// A word that changes nothing, such as `files`.
    Filler,
    And,
    Or,
    /// What comes next is ruled out.
    Not,
    /// A kind of file, by its English name.
    Kind(&'static str),
    Screenshots,
    Copies,
    Every,
    Folders,
    Empty,
    /// What most files in a folder are.
    Mostly,
    Subfolders,
    NoSubfolders,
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
    Label,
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
    /// Any text.
    Free,
}

impl Tag {
    fn value(self) -> Value {
        match self {
            Tag::Older | Tag::Newer | Tag::Unused => Value::Age,
            Tag::Larger | Tag::Smaller => Value::Size,
            Tag::From | Tag::NotFrom => Value::Site,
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
    pub tags: Option<String>,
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
            || self.tags.is_some()
            || self.rename.is_some()
            || self.replace.is_some()
            || self.clean
            || self.case.is_some()
            || self.split.is_some()
    }
}

impl Said {
    /// Whether a rule can have all of it.
    fn fits_together(&self) -> bool {
        let renames = self.rename.is_some() || self.replace.is_some() || self.clean || self.case.is_some();
        self.lines.iter().all(|(ask, _)| ask.fits(self.folders) || matches!(ask, Ask::Tagged | Ask::NotTagged))
            && !(self.folders && self.copy_to.is_some())
            && !(self.trash && (renames || self.tags.is_some() || self.split.is_some()))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reading {
    pub said: Said,
    /// The parts of the text that were understood, to light them up.
    pub lit: Vec<Range<usize>>,
    /// The parts that weren't, which change nothing.
    pub unknown: Vec<Range<usize>>,
    /// How much was understood, without the words that change nothing.
    pieces: usize,
    /// There were words such as `all` or `files`, which nobody types to find one name.
    talks: bool,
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

    /// Whether it says which files, and not only what happens to them.
    pub fn asks(&self) -> bool {
        !self.said.lines.is_empty()
    }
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

/// A number, also written as a word, then a unit: `30 days`, `a month`, `two weeks`, `30日`.
fn age(text: &str, at: usize, lang: &words::Lexicon) -> Option<(usize, String)> {
    let rest = &text[at..];
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (number, after) = if digits > 0 {
        (rest[..digits].to_owned(), at + digits)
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

fn size(text: &str, at: usize) -> Option<(usize, String)> {
    let rest = &text[at..];
    let number = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ',').len();
    if number == 0 {
        return None;
    }
    let start = skip_spaces(text, at + number);
    let letters = &text[start..];
    let letters = letters.len() - letters.trim_start_matches(|c: char| c.is_ascii_alphabetic()).len();
    let end = start + letters;
    if !edge(text, end) {
        return None;
    }
    let number = rest[..number].replace(',', ".");
    let size: Size = format!("{number} {}", &text[start..end]).parse().ok()?;
    Some((end, size.to_string()))
}

/// A website such as `amazon.com` or `github.com/acme`, or after `from` also just `github`.
fn site(text: &str, at: usize, bare: bool) -> Option<(usize, String)> {
    let rest = &text[at..];
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || ".-/:".contains(c))).unwrap_or(rest.len());
    let found = rest[..end].trim_end_matches(['.', '-', ':']);
    let host = found.trim_start_matches("https://").trim_start_matches("http://");
    let name = host.split('/').next().unwrap_or_default();
    let ending = name.rsplit_once('.').map(|(_, ending)| ending);
    const ENDS: [&str; 24] = [
        "com", "in", "org", "net", "io", "dev", "app", "co", "uk", "de", "eu", "us", "fr", "es", "br", "jp", "cn",
        "ai", "edu", "gov", "me", "tv", "info", "pt",
    ];
    let full = ending.is_some_and(|ending| ENDS.contains(&ending.to_ascii_lowercase().as_str()));
    let word = bare && name.len() > 2 && name.chars().all(|c| c.is_ascii_alphabetic() || c == '-');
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    After,
    Before,
}

/// The longest phrase at this place.
fn phrase_at(text: &str, at: usize, langs: &[words::Lexicon], inside: bool) -> Option<Found> {
    let mut best: Option<Found> = None;
    let mut offer = |found: Found| {
        let len = |found: &Found| found.at.end - found.at.start;
        if best.as_ref().is_none_or(|best| len(&found) > len(best)) {
            best = Some(found);
        }
    };
    for lang in langs {
        for (tag, patterns) in lang.phrases {
            let tag = *tag;
            for pattern in patterns.split('|') {
                // `last week` says its age itself: `last week{=1 week}`.
                if let Some((words, value)) = pattern.split_once("{=") {
                    let read = value.trim_end_matches('}').parse::<Age>().ok();
                    if let Some((end, read)) = literal(text, at, words).zip(read) {
                        offer(Found { tag, at: at..end, value: None, read: Some(read.words()), takes: None });
                    }
                    continue;
                }
                let Some((before, after)) = pattern.split_once("{}") else {
                    if let Some(end) = literal(text, at, pattern) {
                        offer(Found { tag, at: at..end, value: None, read: None, takes: None });
                    }
                    continue;
                };
                let (before, after) = (before.trim(), after.trim());
                let Some(start) = literal(text, at, before) else { continue };
                let start = if before.is_empty() { at } else { skip_spaces(text, start) };
                if tag.value() == Value::Free {
                    match (before.is_empty(), after.is_empty()) {
                        (false, true) => {
                            let end = literal(text, at, before).unwrap_or(start);
                            offer(Found { tag, at: at..end, value: None, read: None, takes: Some(Side::After) });
                        }
                        (true, false) => {
                            if let Some(end) = literal(text, at, after) {
                                offer(Found { tag, at: at..end, value: None, read: None, takes: Some(Side::Before) });
                            }
                        }
                        // Both sides are known, so the text is between them.
                        // A search for a phrase inside one doesn't look for more of these.
                        _ if inside => {}
                        _ => {
                            let closes = text[start..].char_indices().map(|(i, _)| start + i).skip(1);
                            let mut closes = closes.filter(|i| edge(text, *i));
                            let found = closes.find_map(|i| Some((i, literal(text, i, after)?)));
                            if let Some((close, end)) = found {
                                let value = start..start + text[start..close].trim_end().len();
                                let held = text[value.clone()].char_indices().map(|(i, _)| value.start + i);
                                let mut held = held.filter(|i| edge(text, *i));
                                let breaks =
                                    |i| phrase_at(text, i, langs, true).is_some_and(|found| found.tag.breaks());
                                if value.len() <= 80 && !held.any(breaks) {
                                    offer(Found { tag, at: at..end, value: Some(value), read: None, takes: None });
                                }
                            }
                        }
                    }
                    continue;
                }
                let value = match tag.value() {
                    Value::Age => age(text, start, lang),
                    Value::Size => size(text, start),
                    Value::Site => site(text, start, !before.is_empty() || !after.is_empty()),
                    Value::Free => None,
                };
                let Some((value_end, read)) = value else { continue };
                let end =
                    if after.is_empty() { Some(value_end) } else { literal(text, skip_spaces(text, value_end), after) };
                if let Some(end) = end {
                    offer(Found { tag, at: at..end, value: Some(start..value_end), read: Some(read), takes: None });
                }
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
    let end = start + rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
    let word = text[start..end].to_ascii_lowercase();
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
    let close = match open {
        '"' => '"',
        '\u{201c}' => '\u{201d}',
        '\u{201e}' => '\u{201c}',
        '\u{ab}' => '\u{bb}',
        '\u{300c}' => '\u{300d}',
        _ => return None,
    };
    let start = at + open.len_utf8();
    let end = start + text[start..].find(close)?;
    Some((start..end, end + close.len_utf8()))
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

fn pieces(text: &str, langs: &[words::Lexicon]) -> Vec<Piece> {
    let mut pieces: Vec<Piece> = Vec::new();
    let mut other: Option<usize> = None;
    let mut at = 0;
    while at < text.len() {
        let c = text[at..].chars().next().unwrap_or(' ');
        let here = if c.is_whitespace() || !edge(text, at) {
            None
        } else if let Some((inside, end)) = quoted_at(text, at) {
            Some(Piece::Quoted(at..end, inside))
        } else if matches!(c, ',' | '、' | '，') {
            Some(Piece::Phrase(Found {
                tag: Tag::And,
                at: at..at + c.len_utf8(),
                value: None,
                read: None,
                takes: None,
            }))
        } else {
            let phrase = phrase_at(text, at, langs, false);
            let ending = ending_at(text, at);
            match (phrase, ending) {
                (Some(found), Some((end, ending))) if end > found.at.end => Some(Piece::Ending(at..end, ending)),
                (Some(found), _) => Some(Piece::Phrase(found)),
                (None, Some((end, ending))) => Some(Piece::Ending(at..end, ending)),
                // A website on its own.
                (None, None) => site(text, at, false).map(|(end, read)| {
                    let found =
                        Found { tag: Tag::From, at: at..end, value: Some(at..end), read: Some(read), takes: None };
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
    let other = |j: usize| matches!(pieces[j], Piece::Other(_) | Piece::Quoted(..));
    // A name in Japanese or Chinese can have a particle such as `の` in the middle.
    let particle = |j: usize| pieces[j].is(&[Tag::Filler, Tag::And]) && text[pieces[j].at()].starts_with(unspaced);
    // `書類箱` is one name, though it starts with a word for documents.
    let joined = |j: usize| {
        let (at, next) = (pieces[j].at(), pieces[j + 1].at());
        let weak = matches!(&pieces[j], Piece::Phrase(found) if !found.tag.breaks() && found.tag != Tag::Filler);
        weak && at.end == next.start && text[at].ends_with(unspaced) && text[next].starts_with(unspaced)
    };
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
    // A folder can be called `PDFs`.
    if start == i && i > 0 && !used[i - 1] && !pieces[i - 1].breaks() && !pieces[i - 1].is(&[Tag::Filler]) {
        start -= 1;
    }
    start..i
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

fn add_line(lines: &mut Vec<(Ask, String)>, ask: Ask, text: String) {
    // No file has two types or comes from two sites, so another one joins the line that is there.
    let joins = matches!(ask, Ask::Type | Ask::NotType | Ask::From | Ask::NotFrom | Ask::Mostly);
    match lines.iter_mut().find(|(other, _)| *other == ask) {
        Some((_, old)) if joins => {
            if !old.split(", ").any(|word| word == text) {
                *old = format!("{old}, {text}");
            }
        }
        // An age or a size is asked once. The last one said counts.
        Some((_, old))
            if matches!(ask, Ask::OlderThan | Ask::NewerThan | Ask::Unused | Ask::LargerThan | Ask::SmallerThan) =>
        {
            *old = text;
        }
        Some((_, old)) if old.is_empty() => *old = text,
        _ => lines.push((ask, text)),
    }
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

/// What the text says, in the app's language and in English.
pub fn read(text: &str) -> Reading {
    read_in(text, language(), sorta_core::HAS_TAGS)
}

/// `tags` says whether this computer has tags on files.
fn read_in(text: &str, lang: Lang, tags: bool) -> Reading {
    let mut langs = vec![words::of(lang)];
    if lang != Lang::English {
        langs.push(words::of(Lang::English));
    }
    let pieces = pieces(text, &langs);
    let mut used = vec![false; pieces.len()];
    let mut reading = Reading::default();
    let said = &mut reading.said;
    // Whether the next condition is ruled out, and whether `or` came after the last one.
    let (mut not, mut or) = (None::<usize>, false);
    let mut last_field: Option<&str> = None;
    // `rename … to …`.
    let mut renaming: Option<usize> = None;
    // The words of a `{}` that comes before its phrase belong to it, whatever else they could mean.
    let mut claimed = vec![false; pieces.len()];
    let mut held: Vec<Range<usize>> = vec![0..0; pieces.len()];
    for (i, piece) in pieces.iter().enumerate() {
        if matches!(piece, Piece::Phrase(found) if found.takes == Some(Side::Before)) {
            held[i] = taken_before(text, &pieces, &claimed, i);
            claimed[held[i].clone()].fill(true);
        }
    }
    let mut i = 0;
    while i < pieces.len() {
        let here = i;
        i += 1;
        if used[here] || claimed[here] {
            continue;
        }
        let mut add = |said: &mut Said, ask: Ask, value: String| {
            if or && last_field.is_some_and(|last| last != ask.field()) {
                said.any = true;
            }
            (last_field, or) = (Some(ask.field()), false);
            add_line(&mut said.lines, ask, value);
        };
        match &pieces[here] {
            Piece::Ending(_, ending) => {
                let ask = if not.take().is_some() { Ask::NotType } else { Ask::Type };
                add(said, ask, ending.clone());
                used[here] = true;
                reading.pieces += 1;
            }
            Piece::Quoted(_, inside) => {
                let ask = if not.take().is_some() { Ask::NotName } else { Ask::Name };
                add(said, ask, text[inside.clone()].to_owned());
                used[here] = true;
                reading.pieces += 1;
            }
            Piece::Other(_) => {
                // `not draft`.
                if let Some(start) = not.take() {
                    let range = words_after(&pieces, start);
                    let words = list(text, &pieces, &range);
                    for word in words.split(", ") {
                        add(said, Ask::NotName, word.to_owned());
                    }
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
                                | Tag::Mostly => words_after(&pieces, here),
                                _ => taken_after(&pieces, here),
                            },
                        };
                        (text_of(text, &pieces, &range).map(str::to_owned), range)
                    }
                    None => (value.clone(), here..here),
                };
                let words = if found.takes.is_some() {
                    Some(list(text, &pieces, &took)).filter(|words| !words.is_empty())
                } else {
                    value.clone()
                };
                let mut understood = true;
                let ruled = not.is_some() && !matches!(found.tag, Tag::Filler | Tag::And | Tag::Or | Tag::Not);
                match found.tag {
                    Tag::Label | Tag::Tagged | Tag::NotTagged if !tags => understood = false,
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
                    Tag::Not => {
                        (not, used[here]) = (Some(here), true);
                        continue;
                    }
                    Tag::Kind(kind) => {
                        let ask = if ruled { Ask::NotType } else { Ask::Type };
                        add(said, ask, kind_word(kind));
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
                    Tag::Subfolders => said.subfolders = Some(true),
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
                            Ask::Text | Ask::NotText => free.clone().map(|text| text.replace(" or ", ", ")),
                            _ => words,
                        };
                        // `except gif`, said after the word, can mean a type.
                        let kind = (ask == Ask::NotName && took.len() == 1).then(|| match &pieces[took.start] {
                            Piece::Ending(_, ending) => Some(ending.clone()),
                            Piece::Phrase(Found { tag: Tag::Kind(kind), .. }) => Some(kind_word(kind)),
                            _ => None,
                        });
                        match (kind.flatten(), words) {
                            (Some(kind), _) => add(said, Ask::NotType, kind),
                            (None, Some(words)) => add(said, ask, words),
                            (None, None) => understood = false,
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
                    Tag::Rename => {
                        renaming = Some(here);
                        continue;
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
                                found.tag
                            }
                        };
                        let free = free.map(|free| free.trim_end_matches(['.', '。']).to_owned());
                        let free = free.filter(|free| !free.is_empty());
                        let trash = said.trash;
                        let target = match tag {
                            Tag::CopyTo => &mut said.copy_to,
                            Tag::Label => &mut said.tags,
                            Tag::RenameTo => &mut said.rename,
                            _ => &mut said.folder,
                        };
                        match free {
                            // Only one of each.
                            Some(free) if target.is_none() && !(tag == Tag::To && trash) => {
                                *target = Some(if tag == Tag::RenameTo { pattern(&free) } else { free });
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
                    Tag::Trash => understood = false,
                }
                if understood {
                    used[here] = true;
                    used[took].fill(true);
                    reading.pieces += 1;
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
    // Everything that did something is lit, with the words that join it, and the rest is not understood.
    reading.lit.clear();
    for (i, piece) in pieces.iter().enumerate() {
        let joins = piece.is(&[Tag::Filler, Tag::And, Tag::Or, Tag::With]);
        // A `not` that found nothing to rule out did nothing.
        let idle = piece.is(&[Tag::Not]) && not.is_some_and(|start| start == i);
        if (used[i] || joins) && !idle { &mut reading.lit } else { &mut reading.unknown }.push(piece.at());
    }
    folder_words(&mut reading.said);
    // Where one part rules out another, leaving either away could take far more files than was said.
    if !reading.said.fits_together() {
        let all = text.len() - text.trim_start().len()..text.trim_end().len();
        return Reading { unknown: vec![all], ..Reading::default() };
    }
    reading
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
    let lang = language();
    let mut langs = vec![words::of(lang)];
    if lang != Lang::English {
        langs.push(words::of(Lang::English));
    }
    let slot = |tag: Tag| match tag {
        Tag::To | Tag::CopyTo => Some(Slot::Folder),
        Tag::From | Tag::NotFrom => Some(Slot::Site),
        Tag::Label | Tag::Tagged | Tag::NotTagged => Some(Slot::Tag),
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
