//! What a rule says in plain words.

use jiff::Zoned;
use sorta_core::config::kind_word;
use sorta_core::config::{Matcher, Pattern as Word, Place, Rule, kind, name_types};
use sorta_core::i18n::{Lang, language};
use sorta_core::names::{Block, Pattern, Recipe};
use sorta_core::{t, tn};

use crate::rename::{Kind, part_name};
use crate::rows::file_name;
use sorta_words::Split;

// In plain words

fn quoted(word: &Matcher) -> String {
    let text = word.bare();
    if let Some((place, word)) = word.placed() {
        return match place {
            Place::Start => t!("\u{201c}{word}\u{201d} at the start", word = word),
            Place::End => t!("\u{201c}{word}\u{201d} at the end", word = word),
            Place::Whole => t!("only \u{201c}{word}\u{201d}", word = word),
        };
    }
    match &word.pattern {
        Word::Regex(regex) => t!("a match for {pattern}", pattern = regex),
        Word::Extension(_) => t!("{kind} at the end", kind = text),
        _ => format!("\u{201c}{text}\u{201d}"),
    }
}

/// Words in a list, the last one after "or" or "and".
fn join(words: &[String], and: bool) -> String {
    match words {
        [some @ .., one] if !some.is_empty() => {
            let some = some.join(t!(", "));
            if and {
                t!("{some} and {last}", some = some, last = one)
            } else {
                t!("{some} or {last}", some = some, last = one)
            }
        }
        _ => words.concat(),
    }
}

/// The start of a text in small letters, to go in the middle of a sentence. German nouns keep their capital.
fn lower_first(text: &str) -> String {
    if language() == Lang::German {
        return text.to_owned();
    }
    let mut chars = text.chars();
    chars.next().map(|first| first.to_lowercase().chain(chars).collect()).unwrap_or_default()
}

fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// Which files a rule is for, such as `.pdf files with “invoice” in the name, older than 30 days`.
fn files_of(rule: &Rule) -> String {
    describe(rule, kind_word)
}

/// The same for the list of rules, where a kind says that it stands for a number of types.
pub fn files_in_list(rule: &Rule) -> String {
    let count = |name: &str| {
        let count = kind(name).map_or(0, <[_]>::len);
        let kind = kind_word(name);
        // The word for the kind has no plural to strip in other languages.
        let kind = if language() == Lang::English { kind.trim_end_matches('s') } else { &kind };
        tn!(count, "{n} {kind} type", "{n} {kind} types", kind = kind)
    };
    let text = describe(rule, count);
    // The other words are enough there.
    let text = match language() {
        Lang::English => text.strip_prefix("Files with ").map(str::to_owned).unwrap_or(text),
        _ => text,
    };
    upper_first(&text)
}

/// Every type and word of a rule.
pub fn exact_words(rule: &Rule) -> String {
    let text = |word: &Matcher| if word.placed().is_some() { quoted(word) } else { word.text() };
    let lists = rule.words.iter().map(|words| words.iter().map(text).collect::<Vec<_>>().join(", "));
    lists.chain(rule.only_if.describe()).collect::<Vec<_>>().join("\n")
}

fn describe(rule: &Rule, say_kind: impl Fn(&str) -> String) -> String {
    if rule.is_fallback() {
        return if rule.folders { t!("Every other folder") } else { t!("Everything else") }.into();
    }
    let subject = if rule.folders { t!("Folders") } else { t!("Files") };
    let mut types = None;
    let (mut with, mut without, mut other) = (Vec::new(), Vec::new(), Vec::new());
    for words in &rule.words {
        match words.as_slice() {
            [Matcher { pattern: Word::CatchAll, negate: false }] => {}
            [one @ Matcher { pattern: Word::Extension(_), negate: true }] => {
                other.push(one.bare());
            }
            [one] if one.negate => without.push(quoted(one)),
            words if types.is_none() && words.iter().all(Matcher::is_type) => types = Some(words),
            words => with.push(join(&words.iter().map(quoted).collect::<Vec<_>>(), false)),
        }
    }
    let other: Vec<String> = name_types(&other)
        .iter()
        .map(|name| if name.starts_with('.') { name.clone() } else { kind_word(name) })
        .collect();
    let mut text = match types {
        Some(types) => {
            let types = name_types(&types.iter().map(Matcher::text).collect::<Vec<_>>());
            let is_kind = |name: &&String| !name.starts_with('.');
            let kinds: Vec<_> = types.iter().filter(is_kind).map(|name| say_kind(name)).collect();
            let endings: Vec<_> = types.iter().filter(|name| !is_kind(name)).cloned().collect();
            let endings = (!endings.is_empty()).then(|| t!("{types} files", types = join(&endings, false)));
            join(&kinds.into_iter().chain(endings).collect::<Vec<_>>(), true)
        }
        None => subject.into(),
    };
    if rule.only_if.any {
        let mut parts = Vec::new();
        parts.extend(types.is_some().then_some(text));
        parts.extend(with.iter().map(|words| t!("{words} in the name", words = words)));
        parts.extend((!without.is_empty()).then(|| t!("no {words} in the name", words = join(&without, false))));
        parts.extend((!other.is_empty()).then(|| t!("not {words}", words = join(&other, false))));
        parts.extend(rule.only_if.describe());
        return t!("{files} with any of these: {conditions}", files = subject, conditions = parts.join(t!("; ")));
    }
    if !other.is_empty() {
        text = t!("{files} that aren't {types}", files = text, types = join(&other, false));
    }
    if !with.is_empty() {
        let mut words = t!("{words} in the name", words = with[0]);
        for more in &with[1..] {
            words = t!("{words}, and also {more}", words = words, more = more);
        }
        text = t!("{files} with {words}", files = text, words = words);
    }
    if !without.is_empty() {
        let words = join(&without, false);
        text = match with.is_empty() {
            true => t!("{files} without {words} in the name", files = text, words = words),
            false => t!("{files}, but not {words}", files = text, words = words),
        };
    }
    let only_if = rule.only_if.describe();
    if !only_if.is_empty() {
        let conditions = only_if.join(t!(", "));
        text = match text == subject {
            true => t!("{files} {conditions}", files = text, conditions = conditions),
            false => t!("{files}, {conditions}", files = text, conditions = conditions),
        };
    }
    text
}

/// Where a rule puts files, such as `Archive by month`.
pub fn place_of(rule: &Rule) -> String {
    if rule.trash {
        return t!("Trash").to_owned();
    }
    if rule.leaves() {
        return t!("Leave alone").to_owned();
    }
    if rule.stay {
        return t!("Same folder").to_owned();
    }
    let (folder, split) = Split::of(&rule.folder);
    let folder = if rule.compress { zip_of(folder) } else { folder.to_owned() };
    match split {
        Split::None => folder.replace(['{', '}'], ""),
        Split::Year => t!("{folder} by year", folder = folder),
        Split::Month => t!("{folder} by month", folder = folder),
        Split::Day => t!("{folder} by day", folder = folder),
    }
}

fn zip_of(folder: &str) -> String {
    let ending = folder.to_lowercase().ends_with(".zip");
    if ending { folder.to_owned() } else { format!("{folder}.zip") }
}

/// The tags that are added and taken off, in a few words.
pub fn tag_words(tags: &[String], untags: &[String]) -> String {
    let add = (!tags.is_empty()).then(|| t!("Tag {tags}", tags = tags.join(", ")));
    let remove = (!untags.is_empty()).then(|| t!("Remove tag {tags}", tags = untags.join(", ")));
    add.into_iter().chain(remove).collect::<Vec<_>>().join(", ")
}

/// What a rule is called: its name, or else where it puts files.
pub fn title_of(rule: &Rule) -> String {
    let also = &rule.also;
    rule.name.clone().unwrap_or_else(|| match rule.stay {
        true if rule.leaves() => t!("Leave alone").to_owned(),
        true if rule.names.changes_nothing() && !(also.tags.is_empty() && also.untags.is_empty()) => {
            tag_words(&also.tags, &also.untags)
        }
        true => match also.convert {
            Some(format) if rule.names.changes_nothing() => t!("Convert to {format}", format = format.name()),
            _ => t!("New names").to_owned(),
        },
        false => place_of(rule),
    })
}

/// What else there is to know about the rule, in a few words each, so that nobody is surprised by a copy or a command.
pub fn also_words(rule: &Rule) -> Vec<String> {
    let replace = rule.names.replace.as_ref();
    let also = [
        replace
            .filter(|replace| !replace.with.is_empty())
            .map(|r| t!("{old} becomes {new}", old = r.find, new = r.with)),
        replace.filter(|replace| replace.with.is_empty()).map(|r| t!("Without {words}", words = r.find)),
        rule.names.case.map(|case| t!("In {case} case", case = case.as_str())),
        rule.subfolders.then(|| t!("Includes subfolders").to_owned()),
        // A rule that only converts says so in its title.
        rule.also
            .convert
            .filter(|_| !(rule.stay && rule.names.changes_nothing()))
            .map(|format| t!("Converts to {format}", format = format.name())),
        rule.also.copy_to.as_ref().map(|folder| t!("Copy in {folder}", folder = folder)),
        rule.also.run.as_ref().map(|_| t!("Runs a command").to_owned()),
        // A rule that only tags says so in its title.
        (!rule.also.tags.is_empty() && !rule.stay).then(|| t!("Tag {tags}", tags = rule.also.tags.join(", "))),
        (!rule.also.untags.is_empty() && !rule.stay)
            .then(|| t!("Remove tag {tags}", tags = rule.also.untags.join(", "))),
    ];
    also.into_iter().flatten().collect()
}

/// The whole rule in one sentence.
pub fn rule_sentence(rule: &Rule) -> String {
    // It is in the middle of the sentence here.
    let files = lower_first(&files_of(rule));
    let tags = rule.also.tags.join(", ");
    let untags = rule.also.untags.join(", ");
    if rule.leaves() {
        return t!("Leave {files} alone.", files = files);
    }
    if rule.stay {
        let renames = !rule.names.changes_nothing() || rule.also.convert.is_some();
        if !renames && !untags.is_empty() {
            return match tags.is_empty() {
                true => t!("Remove the tag {tags} from {files}.", tags = untags, files = files),
                false => t!(
                    "Remove the tag {old} from {files} and add the tag {new}.",
                    old = untags,
                    files = files,
                    new = tags
                ),
            };
        }
        if rule.names.changes_nothing() && !tags.is_empty() {
            return t!("Add the tag {tags} to {files}.", tags = tags, files = files);
        }
        return match rule.also.convert {
            Some(format) if rule.names.changes_nothing() => {
                t!("Convert {files} to {format}.", files = files, format = format.name())
            }
            Some(format) => {
                t!("Rename {files} and convert them to {format}.", files = files, format = format.name())
            }
            None => t!("Rename {files}.", files = files),
        };
    }
    let to = match rule.trash {
        true => t!("the Trash").to_owned(),
        false if rule.compress => zip_of(&Split::of(&rule.folder).0.replace(['{', '}'], "")),
        false => Split::of(&rule.folder).0.replace(['{', '}'], ""),
    };
    let each = match Split::of(&rule.folder).1 {
        Split::None => "",
        _ if rule.trash => "",
        Split::Year if rule.compress => t!(", in a zip for each year"),
        Split::Month if rule.compress => t!(", in a zip for each month"),
        Split::Day if rule.compress => t!(", in a zip for each day"),
        Split::Year => t!(", in a folder for each year"),
        Split::Month => t!(", in a folder for each month"),
        Split::Day => t!(", in a folder for each day"),
    };
    let names = match &rule.names {
        Recipe { pattern: Some(_), .. } => t!(", with a new name"),
        Recipe { clean: true, .. } => t!(", with a clean name"),
        names if !names.changes_nothing() => t!(", with a new name"),
        _ => "",
    };
    let comma = if files.contains(',') { "," } else { "" };
    let copy = rule.also.copy_to.as_ref().map(|folder| t!(", with a copy in {folder}", folder = folder));
    let copy = copy.unwrap_or_default();
    let convert = rule.also.convert.map(|format| t!(", as {format}", format = format.name()));
    let convert = convert.unwrap_or_default();
    let then = if rule.also.run.is_some() { t!(", then run a command on them") } else { "" };
    let tag = if tags.is_empty() { String::new() } else { t!(", with the tag {tags}", tags = tags) };
    // Where a language writes the comma differently, it leaves `{comma}` out of its line.
    let untag = if untags.is_empty() { String::new() } else { t!(", without the tag {tags}", tags = untags) };
    let extras = format!("{each}{convert}{names}{copy}{tag}{untag}{then}");
    if rule.compress {
        return t!(
            "Compress {files}{comma} into {to}{extras}.",
            files = files,
            comma = comma,
            to = to,
            extras = extras
        );
    }
    t!("Move {files}{comma} to {to}{extras}.", files = files, comma = comma, to = to, extras = extras)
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

#[cfg(test)]
mod tests {
    use super::*;
    use sorta_core::config::Config;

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
