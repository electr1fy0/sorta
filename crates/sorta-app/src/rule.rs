//! What a rule says in plain words, and trying a file on the rules.

use std::path::PathBuf;

use jiff::Zoned;
use sorta_core::config::{Config, Matcher, Pattern as Word, Place, Rule, kind, name_types};
use sorta_core::names::{Block, Pattern, Recipe};
use sorta_core::{Trial, Verdict};

use crate::builder::Split;
use crate::rename::{Kind, part_name};
use crate::rows::file_name;
use crate::state::{App, Page, sentence};

impl App {
    // Trying a file

    /// Whether a file that is dropped now is meant for the rules on screen.
    pub fn takes_tries(&self) -> bool {
        self.is_building() || self.page == Page::Rules && self.rules.document.is_some()
    }

    /// Shows what the rules on screen would do with a file. It stays where it is.
    pub fn try_file(&mut self, path: PathBuf) {
        if self.is_building() {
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
    if let Some((place, word)) = word.placed() {
        return match place {
            Place::Start => format!("\u{201c}{word}\u{201d} at the start"),
            Place::End => format!("\u{201c}{word}\u{201d} at the end"),
            Place::Whole => format!("only \u{201c}{word}\u{201d}"),
        };
    }
    match &word.pattern {
        Word::Regex(regex) => format!("a match for {regex}"),
        Word::Extension(_) => format!("{text} at the end"),
        _ => format!("\u{201c}{text}\u{201d}"),
    }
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
    let text = |word: &Matcher| if word.placed().is_some() { quoted(word) } else { word.text() };
    let lists = rule.words.iter().map(|words| words.iter().map(text).collect::<Vec<_>>().join(", "));
    lists.chain(rule.only_if.describe()).collect::<Vec<_>>().join("\n")
}

fn describe(rule: &Rule, say_kind: impl Fn(&str) -> String) -> String {
    if rule.is_fallback() {
        return if rule.folders { "Every other folder" } else { "Everything else" }.into();
    }
    let subject = if rule.folders { "Folders" } else { "Files" };
    let mut types = None;
    let (mut with, mut without, mut other) = (Vec::new(), Vec::new(), Vec::new());
    for words in &rule.words {
        match words.as_slice() {
            [Matcher { pattern: Word::CatchAll, negate: false }] => {}
            [one @ Matcher { pattern: Word::Extension(_), negate: true }] => {
                other.push(one.text().trim_start_matches('!').to_owned());
            }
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
        None => subject.into(),
    };
    if rule.only_if.any {
        let mut parts = Vec::new();
        parts.extend(types.is_some().then_some(text));
        parts.extend(with.iter().map(|words| format!("{words} in the name")));
        parts.extend((!without.is_empty()).then(|| format!("no {} in the name", join(&without, "or"))));
        parts.extend((!other.is_empty()).then(|| format!("not {}", join(&other, "or"))));
        parts.extend(rule.only_if.describe());
        return format!("{subject} with any of these: {}", parts.join("; "));
    }
    if !other.is_empty() {
        text += &format!(" that aren't {}", join(&name_types(&other), "or"));
    }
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
        let plain = text == subject;
        text += if plain { " " } else { ", " };
        text += &only_if.join(", ");
    }
    text
}

/// Where a rule puts files, such as `Archive by month`.
pub fn place_of(rule: &Rule) -> String {
    if rule.trash || rule.stay {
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
    rule.name.clone().unwrap_or_else(|| match rule.stay {
        true if rule.names.changes_nothing() && !rule.also.tags.is_empty() => {
            format!("Tag {}", rule.also.tags.join(", "))
        }
        true => "New names".to_owned(),
        false => place_of(rule),
    })
}

/// What else there is to know about the rule, in a few words each, so that nobody is surprised by a copy or a command.
pub fn also_words(rule: &Rule) -> Vec<String> {
    let replace = rule.names.replace.as_ref();
    let also = [
        replace.filter(|replace| !replace.with.is_empty()).map(|r| format!("{} becomes {}", r.find, r.with)),
        replace.filter(|replace| replace.with.is_empty()).map(|r| format!("Without {}", r.find)),
        rule.names.case.map(|case| format!("In {} case", case.as_str())),
        rule.subfolders.then(|| "Includes subfolders".to_owned()),
        rule.also.copy_to.as_ref().map(|folder| format!("Copy in {folder}")),
        rule.also.run.as_ref().map(|_| "Runs a command".to_owned()),
        // A rule that only tags says so in its title.
        (!rule.also.tags.is_empty() && !rule.stay).then(|| format!("Tag {}", rule.also.tags.join(", "))),
    ];
    also.into_iter().flatten().collect()
}

/// The whole rule in one sentence.
pub fn rule_sentence(rule: &Rule) -> String {
    let files = files_of(rule);
    // It is in the middle of the sentence here.
    let files = files.get(..1).map(|first| first.to_lowercase() + &files[1..]).unwrap_or(files);
    let tags = rule.also.tags.join(", ");
    if rule.stay {
        if rule.names.changes_nothing() && !tags.is_empty() {
            return format!("Add the tag {tags} to {files}.");
        }
        return format!("Rename {files}.");
    }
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
        names if !names.changes_nothing() => ", with a new name",
        _ => "",
    };
    let comma = if files.contains(',') { "," } else { "" };
    let copy = rule.also.copy_to.as_ref().map(|folder| format!(", with a copy in {folder}")).unwrap_or_default();
    let then = if rule.also.run.is_some() { ", then run a command on them" } else { "" };
    let tag = if tags.is_empty() { String::new() } else { format!(", with the tag {tags}") };
    format!("Move {files}{comma} to {to}{each}{names}{copy}{tag}{then}.")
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
        (Some(place), Some(rule)) if rule.stay && place == name && !rule.also.tags.is_empty() => {
            format!("{name} gets the tag {}", rule.also.tags.join(", "))
        }
        (Some(place), Some(rule)) if rule.stay => {
            format!("{name} becomes {}", place.rsplit_once('/').map_or(place.as_str(), |(_, new)| new))
        }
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
