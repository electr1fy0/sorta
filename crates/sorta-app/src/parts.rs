//! The parts of a typed sentence, changed where they are shown. Every change is made to the words, and the words are
//! read again, so the two never disagree.

use std::ops::Range;

use rune::TextEdit;
use sorta_core::conditions::{Age, Size};
use sorta_core::config::kind_word;

use crate::state::App;
use sorta_words::Ask;
use sorta_words::sentence::{self, Part, What};

/// Which box the sentence is typed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    Rule,
    Bar,
}

/// The part that is open to be changed.
#[derive(Debug, Default)]
pub struct Picked {
    pub part: Option<usize>,
    pub edit: TextEdit,
}

/// How many choices are offered for a part.
const OFFERED: usize = 6;

/// What a part could be instead.
pub fn choices(what: &What, folders: &[String], sites: &[String], tags: &[String], places: &[String]) -> Vec<String> {
    let ages = || ["1 day", "1 week", "1 month", "3 months", "6 months", "1 year"];
    let known: &[String] = match what {
        What::MoveTo(_) | What::CopyTo(_) => folders,
        What::Places(..) => places,
        What::ConvertTo(_) => return vec!["jpg".to_owned(), "png".to_owned()],
        What::TagWith(_) | What::Untag(_) => tags,
        What::Files(ask, _) => match ask {
            Ask::OlderThan | Ask::NewerThan | Ask::Unused => {
                return ages().iter().filter_map(|age| age.parse::<Age>().ok()).map(|age| age.words()).collect();
            }
            Ask::LargerThan | Ask::SmallerThan => {
                let sizes = ["1 MB", "10 MB", "100 MB", "1 GB"];
                return sizes
                    .iter()
                    .filter_map(|size| size.parse::<Size>().ok())
                    .map(|size| size.to_string())
                    .collect();
            }
            Ask::Type | Ask::NotType | Ask::Mostly | Ask::HasNoType => {
                let kinds = ["Images", "Documents", "Videos", "Music", "Archives", "Installers"];
                return kinds.iter().map(|kind| kind_word(kind)).collect();
            }
            Ask::From | Ask::NotFrom => sites,
            Ask::Tagged | Ask::NotTagged => tags,
            _ => &[],
        },
        _ => &[],
    };
    known.iter().take(OFFERED).cloned().collect()
}

/// Whether what it says can be swapped for something typed.
pub fn swappable(part: &Part) -> bool {
    let age = matches!(part.what, What::Files(Ask::OlderThan | Ask::NewerThan | Ask::Unused, _));
    // `from last week` has its age in the phrase itself, so the whole phrase is swapped.
    part.value.is_some() || age
}

/// The text with this part saying `new` instead. A folder that is there keeps its name as it is, so it goes in quotes
/// if the words would otherwise say something else, as with one called `Trash` or `Pictures by month`.
pub fn changed_to_folder(text: &str, part: &Part, new: &str) -> Option<String> {
    let plain = changed(text, part, new)?;
    if goes_to(&plain, new.trim()) {
        return Some(plain);
    }
    changed(text, part, &in_quotes(new.trim())?)
}

/// Whether the words send files or copies to this folder.
pub fn goes_to(text: &str, folder: &str) -> bool {
    said(text).iter().any(|what| matches!(what, What::MoveTo(f) | What::CopyTo(f) if f == folder))
}

/// In quotes that the name doesn't have itself.
pub fn in_quotes(name: &str) -> Option<String> {
    let quotes = [('"', '"'), ('\u{201c}', '\u{201d}'), ('\'', '\'')];
    let (open, close) = quotes.into_iter().find(|(open, close)| !name.contains([*open, *close]))?;
    Some(format!("{open}{name}{close}"))
}

/// The text with this part saying `new` instead.
pub fn changed(text: &str, part: &Part, new: &str) -> Option<String> {
    let new = new.trim();
    if new.is_empty() {
        return None;
    }
    let (at, words) = match (&part.value, &part.what) {
        (Some(value), _) => (value.clone(), new.to_owned()),
        (None, What::Files(ask, _)) => (part.at.clone(), sentence::phrase(*ask, new)?),
        _ => return None,
    };
    Some(splice(text, at, &words))
}

/// Whether it leaves files or folders out.
fn rules_out(what: &What) -> bool {
    matches!(
        what,
        What::Files(Ask::NotName | Ask::NotType | Ask::NotFrom | Ask::NotText | Ask::NotTagged, _)
            | What::Places(_, true)
    )
}

/// Where the words after the first of a part start. One of these is after its `except`.
fn inner_words(text: &str, at: &Range<usize>) -> impl Iterator<Item = usize> {
    let words = text.get(at.clone()).unwrap_or_default();
    let starts = words.char_indices().zip(words.chars().skip(1));
    starts
        .filter(|((_, c), next)| c.is_whitespace() && !next.is_whitespace())
        .map(move |((i, c), _)| at.start + i + c.len_utf8())
}

/// What the words say, part by part.
fn said(text: &str) -> Vec<What> {
    sentence::read_with(text, &[]).parts.into_iter().map(|part| part.what).collect()
}

/// The text without this part, one of `parts`.
pub fn removed(text: &str, part: &Part, parts: &[Part]) -> String {
    let whole = splice(text, part.at.clone(), "");
    if !rules_out(&part.what) {
        return whole;
    }
    let Some(next) = parts.iter().find(|next| next.at.start >= part.at.end && rules_out(&next.what)) else {
        return whole;
    };
    // In `except PDFs and images` the `except` also counts for what comes next, so it stays.
    let kept = |new: &str| said(new).iter().all(|what| parts.iter().any(|old| old != part && old.what == *what));
    if kept(&whole) {
        return whole;
    }
    let without = inner_words(text, &part.at)
        .filter_map(|from| Some(format!("{}{}", text.get(..from)?, text.get(next.at.start..)?)));
    without.into_iter().find(|new| kept(new)).unwrap_or(whole)
}

/// Whether the part could also be words to look for in names.
pub fn can_be_plain(part: &Part) -> bool {
    matches!(part.what, What::Files(..) | What::Places(..)) && !quoted(part)
}

fn quoted(part: &Part) -> bool {
    matches!(part.what, What::Files(Ask::Name | Ask::NotName, _)) && part.value.as_ref().is_some_and(|v| v != &part.at)
}

/// The text with the words of this part in quotes, which are looked for in names as they are.
pub fn plain(text: &str, part: &Part) -> String {
    let quote = |at: Range<usize>| {
        let words = text.get(at.clone()).unwrap_or_default().replace('"', "");
        splice(text, at, &format!("\"{words}\""))
    };
    if rules_out(&part.what) {
        // What is left out stays left out: the `except` isn't one of the words.
        let left_out = |new: &String| !said(new).iter().any(|what| matches!(what, What::Files(Ask::Name, _)));
        if let Some(new) = inner_words(text, &part.at).map(|from| quote(from..part.at.end)).find(left_out) {
            return new;
        }
    }
    quote(part.at.clone())
}

/// Puts other words in the place of some, and leaves one space where there were two.
fn splice(text: &str, at: Range<usize>, words: &str) -> String {
    let (Some(before), Some(after)) = (text.get(..at.start), text.get(at.end..)) else { return text.to_owned() };
    if !words.is_empty() {
        return format!("{before}{words}{after}");
    }
    let before = before.trim_end();
    let after = after.trim_start().trim_start_matches([',', '、', '，']).trim_start();
    match (before.is_empty(), after.is_empty()) {
        (true, _) => after.to_owned(),
        (_, true) => before.trim_end_matches([',', '、', '，']).to_owned(),
        _ => format!("{before} {after}"),
    }
}

impl App {
    fn picked(&mut self, host: Host) -> &mut Picked {
        match host {
            Host::Rule => &mut self.rule.picked_part,
            Host::Bar => &mut self.jump.picked_part,
        }
    }

    fn typed_text(&self, host: Host) -> &str {
        match host {
            Host::Rule => &self.rule.query.text,
            Host::Bar => &self.jump.query.text,
        }
    }

    /// The parts of what is typed there.
    pub fn parts_of(&self, host: Host) -> &[Part] {
        match host {
            Host::Rule => self.rule.typed.as_ref().map_or(&[], |typed| &typed.reading.parts),
            Host::Bar => &self.jump.read.parts,
        }
    }

    /// Opens a part to change it, or closes the one that is open.
    pub fn open_part(&mut self, host: Host, index: usize) {
        let Some(part) = self.parts_of(host).get(index) else { return };
        let value = part.value.clone().and_then(|value| self.typed_text(host).get(value)).unwrap_or_default();
        let value = value.to_owned();
        let picked = self.picked(host);
        picked.part = (picked.part != Some(index)).then_some(index);
        picked.edit = TextEdit::new(value);
        self.fit_part(host);
    }

    pub fn close_part(&mut self, host: Host) {
        self.picked(host).part = None;
        self.fit_part(host);
    }

    fn fit_part(&mut self, host: Host) {
        if host == Host::Bar {
            self.fit_bar();
        }
    }

    fn retype(&mut self, host: Host, text: Option<String>) {
        self.close_part(host);
        let Some(text) = text else { return };
        match host {
            Host::Rule => {
                self.rule.query = TextEdit::new(text);
                self.search_changed();
            }
            Host::Bar => {
                self.jump.query = TextEdit::new(text);
                self.jump_typed();
            }
        }
    }

    fn part_at(&self, host: Host, index: usize) -> Option<(String, Part)> {
        Some((self.typed_text(host).to_owned(), self.parts_of(host).get(index)?.clone()))
    }

    pub fn change_part(&mut self, host: Host, index: usize, new: &str) {
        let folders = match host {
            Host::Rule => &self.rule.known_folders,
            Host::Bar => &self.jump.folders,
        };
        let there = folders.iter().any(|folder| folder == new);
        let change = if there { changed_to_folder } else { changed };
        let text = self.part_at(host, index).and_then(|(text, part)| change(&text, &part, new));
        self.retype(host, text);
    }

    pub fn remove_part(&mut self, host: Host, index: usize) {
        let text = self.part_at(host, index).map(|(text, part)| removed(&text, &part, self.parts_of(host)));
        self.retype(host, text);
    }

    pub fn plain_part(&mut self, host: Host, index: usize) {
        let text = self.part_at(host, index).map(|(text, part)| plain(&text, &part));
        self.retype(host, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(text: &str, of: impl Fn(&What) -> bool) -> Part {
        sentence::read_with(text, &[]).parts.into_iter().find(|part| of(&part.what)).expect("such a part")
    }

    fn without(text: &str, of: impl Fn(&What) -> bool) -> String {
        removed(text, &first(text, of), &sentence::read_with(text, &[]).parts)
    }

    #[test]
    fn a_part_is_taken_out_and_the_rest_says_the_same() {
        let not_pdf = |what: &What| matches!(what, What::Files(Ask::NotType, kind) if kind == ".pdf");
        let except = "everything except pdfs and images to Trash";
        assert_eq!(without(except, not_pdf), "everything except images to Trash");
        assert_eq!(plain(except, &first(except, not_pdf)), "everything except \"pdfs\" and images to Trash");
        let kind = |what: &What| matches!(what, What::Files(Ask::Type, _));
        assert_eq!(without("copy pdfs to Backup", kind), "copy to Backup");
    }

    #[test]
    fn a_folder_that_is_chosen_keeps_its_name() {
        let text = "pdfs to Work";
        let to = first(text, |what| matches!(what, What::MoveTo(_)));
        for name in ["Trash", "Pictures by month", "Not for me", "my files", "Say \"hi\"", "Old"] {
            let new = changed_to_folder(text, &to, name).unwrap();
            let parts = sentence::read_with(&new, &[]).parts;
            assert!(parts.iter().any(|part| part.what == What::MoveTo(name.to_owned())), "{name}: {new}");
        }
        assert_eq!(changed_to_folder(text, &to, "Old").as_deref(), Some("pdfs to Old"));
    }

    #[test]
    fn a_part_is_changed_in_the_words() {
        let text = "pdfs older than 30 days to Work";
        let age = |what: &What| matches!(what, What::Files(Ask::OlderThan, _));
        assert_eq!(changed(text, &first(text, age), "1 week").as_deref(), Some("pdfs older than 1 week to Work"));
        assert_eq!(without(text, age), "pdfs to Work");
        let to = |what: &What| matches!(what, What::MoveTo(_));
        assert_eq!(changed(text, &first(text, to), "Old").as_deref(), Some("pdfs older than 30 days to Old"));
        assert_eq!(without(text, to), "pdfs older than 30 days");
        let kind = |what: &What| matches!(what, What::Files(Ask::Type, _));
        assert_eq!(plain(text, &first(text, kind)), "\"pdfs\" older than 30 days to Work");
    }

    #[test]
    fn an_age_that_is_in_the_phrase_is_swapped_with_it() {
        let text = "pdfs from last week to Work";
        let part = first(text, |what| matches!(what, What::Files(Ask::NewerThan, _)));
        assert_eq!(changed(text, &part, "1 month").as_deref(), Some("pdfs newer than 1 month to Work"));
    }
}
