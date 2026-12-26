//! A rule as flags: which files it is for and what happens to them. `do`, `rules` and `templates` take the same
//! ones, and the lists print them under the same names.

use clap::{Args, ValueEnum};
use serde::Serialize;
use sorta_core::case::Case;
use sorta_core::conditions::{Age, Size};
use sorta_core::config::{Matcher, Pattern as Word, Place, Rule, name_types, split_words};
use sorta_core::names::{Pattern, Replace};
use sorta_core::{Error, Format, Result};

use crate::output::visible;

/// Which files a rule is for.
#[derive(Args, Default)]
#[command(next_help_heading = "Which files")]
pub struct Which {
    /// Only these types, such as "pdf, images"
    #[arg(long = "type", value_name = "TYPES")]
    types: Vec<String>,
    /// Not these types
    #[arg(long, value_name = "TYPES")]
    not_type: Vec<String>,
    /// Names with one of these words, such as "invoice, receipt". Use it again to ask for another word too
    #[arg(long, value_name = "WORDS")]
    name: Vec<String>,
    /// Names without any of these
    #[arg(long, value_name = "WORDS")]
    not_name: Vec<String>,
    /// Names that start with one of these
    #[arg(long, value_name = "WORDS")]
    starts_with: Vec<String>,
    /// Names that end with one of these, before or after the type
    #[arg(long, value_name = "WORDS")]
    ends_with: Vec<String>,
    /// Names that are one of these, with or without the type
    #[arg(long, value_name = "NAMES")]
    named: Vec<String>,
    /// Names that match this regular expression
    #[arg(long, value_name = "REGEX")]
    name_regex: Vec<String>,
    /// Arrived and last changed longer ago than this, such as "30 days"
    #[arg(long, value_name = "AGE")]
    older_than: Option<Age>,
    /// Arrived or changed in this time, such as "7 days"
    #[arg(long, value_name = "AGE")]
    newer_than: Option<Age>,
    /// Nobody opened or changed them for this long. Not every system notes every opening
    #[arg(long, value_name = "AGE")]
    not_used_for: Option<Age>,
    /// Larger than this, such as "100 MB"
    #[arg(long, value_name = "SIZE")]
    larger_than: Option<Size>,
    /// Smaller than this
    #[arg(long, value_name = "SIZE")]
    smaller_than: Option<Size>,
    /// Downloaded from one of these sites
    #[arg(long, value_name = "SITES")]
    from: Vec<String>,
    /// Not downloaded from these sites
    #[arg(long, value_name = "SITES")]
    not_from: Vec<String>,
    /// With one of these in the text, also in scans and pictures
    #[arg(long, value_name = "WORDS")]
    text: Vec<String>,
    /// Without these in the text
    #[arg(long, value_name = "WORDS")]
    not_text: Vec<String>,
    /// The same content as another file, which stays
    #[arg(long)]
    extra_copy: bool,
    /// Every file
    #[arg(long)]
    every: bool,
    /// One condition is enough, instead of all of them
    #[arg(long)]
    any: bool,
    /// Also files in the folders inside
    #[arg(long)]
    subfolders: bool,
    /// Whole folders, each moved as one piece with what is in it, and not files
    #[arg(long, conflicts_with = "subfolders")]
    folders: bool,
    /// For folders: most files in it are of these types, such as "images"
    #[arg(long, value_name = "TYPES")]
    mostly: Vec<String>,
    /// For folders: every file in it is of these types, such as "images"
    #[arg(long, value_name = "TYPES")]
    only_has: Vec<String>,
    /// For folders: a file in it is of one of these types, such as ".psd"
    #[arg(long, value_name = "TYPES")]
    has_type: Vec<String>,
    /// For folders: no file in it is of these types
    #[arg(long, value_name = "TYPES")]
    has_no_type: Vec<String>,
    /// For folders: a file in it has one of these in its name
    #[arg(long, value_name = "WORDS")]
    has_name: Vec<String>,
    /// For folders: there is no file in it
    #[arg(long)]
    empty: bool,
    /// With one of these Finder tags (Mac only)
    #[arg(long, value_name = "TAGS")]
    tag: Vec<String>,
    /// With none of these Finder tags
    #[arg(long, value_name = "TAGS")]
    not_tag: Vec<String>,
}

fn format(text: &str) -> std::result::Result<Format, String> {
    Format::parse(text).ok_or_else(|| "it is jpg or png".to_owned())
}

/// What happens to the files.
#[derive(Args, Default)]
#[command(next_help_heading = "What happens")]
pub struct What {
    /// Move them to this folder, such as "Bills" or "Photos/{year}-{month}" or "~/Archive"
    #[arg(long = "move", value_name = "FOLDER", conflicts_with = "trash")]
    folder: Option<String>,
    /// Move them to the system's Trash
    #[arg(long)]
    trash: bool,
    /// Put them into a zip with this name, such as "Old" or "Archive/{year}". The files go to the Trash
    #[arg(long, value_name = "FOLDER", conflicts_with_all = ["folder", "trash", "convert", "run", "add_tag"])]
    compress: Option<String>,
    /// Leave them as they are. The rules below don't get them
    #[arg(long, conflicts_with_all = ["folder", "trash", "compress", "convert", "copy_to", "run", "add_tag", "remove_tag", "clean", "find", "rename", "case"])]
    leave: bool,
    /// Take these Finder tags off (Mac only). Without --move they stay where they are
    #[arg(long, value_name = "TAGS", conflicts_with_all = ["trash", "compress"])]
    remove_tag: Vec<String>,
    /// Clean up the names: no "(1)", "copy" or "final_v3", and dates as 2026-12-22
    #[arg(long)]
    clean: bool,
    /// Text to replace in the names
    #[arg(long, value_name = "TEXT")]
    find: Option<String>,
    /// What to put there. Without it, the text is removed
    #[arg(long, value_name = "TEXT")]
    replace: Option<String>,
    /// Read --find as a regular expression. --replace may use ${1}
    #[arg(long)]
    regex: bool,
    /// Build the names from blocks, such as "{date} {name}". `sorta guide` lists them
    #[arg(long, value_name = "PATTERN")]
    rename: Option<Pattern>,
    /// snake, kebab, camel, pascal, upper, lower or title
    #[arg(long, value_name = "CASE")]
    case: Option<Case>,
    /// Turn pictures into jpg or png. The first ones go to the Trash
    #[arg(long, value_name = "FORMAT", value_parser = format, conflicts_with = "trash")]
    convert: Option<Format>,
    /// Also put a copy into this folder
    #[arg(long, value_name = "FOLDER")]
    copy_to: Option<String>,
    /// Then run this on each file, which is in $SORTA_FILE
    #[arg(long, value_name = "COMMAND", conflicts_with = "trash")]
    run: Option<String>,
    /// Put these Finder tags on them (Mac only). Without --move they stay where they are
    #[arg(long, value_name = "TAGS", conflicts_with = "trash")]
    add_tag: Vec<String>,
}

#[derive(Args, Default)]
pub struct Flags {
    #[command(flatten)]
    which: Which,
    #[command(flatten)]
    what: What,
}

/// A part that `edit` can take out of a rule.
#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Part {
    Type,
    NotType,
    Name,
    NotName,
    StartsWith,
    EndsWith,
    Named,
    NameRegex,
    OlderThan,
    NewerThan,
    NotUsedFor,
    LargerThan,
    SmallerThan,
    From,
    NotFrom,
    Text,
    NotText,
    ExtraCopy,
    Every,
    Any,
    Subfolders,
    Move,
    Trash,
    Compress,
    Leave,
    RemoveTag,
    Clean,
    Find,
    Rename,
    Case,
    Convert,
    CopyTo,
    Run,
    AddTag,
    Folders,
    Mostly,
    OnlyHas,
    HasType,
    HasNoType,
    HasName,
    Empty,
    Tag,
    NotTag,
    Title,
}

/// What one list of words in a rule asks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    Every,
    Type,
    NotType,
    Name,
    NotName,
    StartsWith,
    EndsWith,
    Named,
    NameRegex,
}

fn ask_of(words: &[Matcher]) -> Ask {
    let place = |place| words.iter().all(|word| word.placed().is_some_and(|(other, _)| other == place));
    match words {
        [Matcher { pattern: Word::CatchAll, negate: false }] => Ask::Every,
        [Matcher { pattern: Word::Extension(_), negate: true }] => Ask::NotType,
        [Matcher { negate: true, .. }] => Ask::NotName,
        _ if words.iter().all(Matcher::is_type) => Ask::Type,
        _ if place(Place::Start) => Ask::StartsWith,
        _ if place(Place::End) => Ask::EndsWith,
        _ if place(Place::Whole) => Ask::Named,
        [word @ Matcher { pattern: Word::Regex(_), negate: false }] if word.placed().is_none() => Ask::NameRegex,
        _ => Ask::Name,
    }
}

/// The values of a flag that can be used several times, or hold several words with commas between them.
fn split(values: &[String]) -> Vec<String> {
    values.iter().flat_map(|value| split_words(value)).map(str::to_owned).collect()
}

fn usage(message: &str) -> Error {
    Error::new("usage", message)
}

impl Flags {
    /// A new rule that does what these say.
    pub fn rule(self, title: Option<String>) -> Result<Rule> {
        let blank = Rule { name: title, ..Rule::default() };
        self.change(blank, &[])
    }

    /// `rule` with the parts in `without` taken out, and with those that have a flag replaced.
    pub fn change(self, mut rule: Rule, without: &[Part]) -> Result<Rule> {
        let Flags { which, what } = self;
        let drop = |part: Part| without.contains(&part);
        let replaced = [
            (Ask::Type, !which.types.is_empty() || drop(Part::Type)),
            (Ask::NotType, !which.not_type.is_empty() || drop(Part::NotType)),
            (Ask::Name, !which.name.is_empty() || drop(Part::Name)),
            (Ask::NotName, !which.not_name.is_empty() || drop(Part::NotName)),
            (Ask::StartsWith, !which.starts_with.is_empty() || drop(Part::StartsWith)),
            (Ask::EndsWith, !which.ends_with.is_empty() || drop(Part::EndsWith)),
            (Ask::Named, !which.named.is_empty() || drop(Part::Named)),
            (Ask::NameRegex, !which.name_regex.is_empty() || drop(Part::NameRegex)),
        ];
        let narrows = replaced.iter().any(|(_, replaced)| *replaced)
            || which.older_than.is_some()
            || which.newer_than.is_some()
            || which.not_used_for.is_some()
            || which.larger_than.is_some()
            || which.smaller_than.is_some()
            || !which.from.is_empty()
            || !which.not_from.is_empty()
            || !which.text.is_empty()
            || !which.not_text.is_empty()
            || which.extra_copy
            || !which.mostly.is_empty()
            || !which.only_has.is_empty()
            || !which.has_type.is_empty()
            || !which.has_no_type.is_empty()
            || !which.has_name.is_empty()
            || which.empty
            || !which.tag.is_empty()
            || !which.not_tag.is_empty();
        rule.words.retain(|words| {
            let ask = ask_of(words);
            // A rule for every file stops being one as soon as it asks for something.
            let every = ask == Ask::Every && (narrows || which.every || drop(Part::Every));
            !every && !replaced.contains(&(ask, true))
        });

        let any = which.any || rule.only_if.any && !drop(Part::Any);
        for name in &which.name {
            rule.words.push(Matcher::list(name)?);
        }
        for (values, place) in
            [(&which.starts_with, Place::Start), (&which.ends_with, Place::End), (&which.named, Place::Whole)]
        {
            for value in values {
                rule.words.push(split_words(value).map(|word| Matcher::at(place, word)).collect::<Result<_>>()?);
            }
        }
        for source in &which.name_regex {
            rule.words.push(vec![Matcher::regex(source)?]);
        }
        if !which.types.is_empty() {
            // A file has one type, so all of these are one question.
            rule.words.push(Matcher::types(&which.types.join(","))?);
        }
        for (values, types) in [(&which.not_name, false), (&which.not_type, true)] {
            if values.is_empty() {
                continue;
            }
            let joined = values.join(",");
            let not = if types { Matcher::types(&joined)? } else { Matcher::list(&joined)? };
            if any && not.len() > 1 {
                return Err(usage("with --any, --not-name and --not-type take only one word or type"));
            }
            rule.words.extend(not.into_iter().map(|word| vec![Matcher { negate: true, ..word }]));
        }
        let negated = |words: &&Vec<Matcher>| words.iter().any(|word| word.negate);
        // A rule that someone wrote that way can still be changed in other ways.
        let adds = !which.not_name.is_empty() || !which.not_type.is_empty();
        if any && adds && rule.words.iter().filter(negated).count() > 1 {
            return Err(usage("with --any, only one word or type can be ruled out"));
        }
        if which.every {
            rule.words.push(Matcher::list("*")?);
        }

        let only_if = &mut rule.only_if;
        only_if.any = any;
        only_if.older_than = which.older_than.or(only_if.older_than.filter(|_| !drop(Part::OlderThan)));
        only_if.newer_than = which.newer_than.or(only_if.newer_than.filter(|_| !drop(Part::NewerThan)));
        only_if.unused_for = which.not_used_for.or(only_if.unused_for.filter(|_| !drop(Part::NotUsedFor)));
        only_if.larger_than = which.larger_than.or(only_if.larger_than.filter(|_| !drop(Part::LargerThan)));
        only_if.smaller_than = which.smaller_than.or(only_if.smaller_than.filter(|_| !drop(Part::SmallerThan)));
        for (list, values, part) in [
            (&mut only_if.from, &which.from, Part::From),
            (&mut only_if.not_from, &which.not_from, Part::NotFrom),
            (&mut only_if.text, &which.text, Part::Text),
            (&mut only_if.not_text, &which.not_text, Part::NotText),
            (&mut only_if.tags, &which.tag, Part::Tag),
            (&mut only_if.not_tags, &which.not_tag, Part::NotTag),
        ] {
            if !values.is_empty() || drop(part) {
                *list = split(values);
            }
        }
        only_if.extra_copy = which.extra_copy || only_if.extra_copy && !drop(Part::ExtraCopy);
        if !which.mostly.is_empty() {
            only_if.mostly = Matcher::types(&which.mostly.join(","))?.iter().map(Matcher::text).collect();
        } else if drop(Part::Mostly) {
            only_if.mostly.clear();
        }
        if !which.only_has.is_empty() {
            only_if.only_has = Matcher::types(&which.only_has.join(","))?.iter().map(Matcher::text).collect();
        } else if drop(Part::OnlyHas) {
            only_if.only_has.clear();
        }
        if !which.has_type.is_empty() {
            only_if.has_type = Matcher::types(&which.has_type.join(","))?.iter().map(Matcher::text).collect();
        } else if drop(Part::HasType) {
            only_if.has_type.clear();
        }
        if !which.has_no_type.is_empty() {
            only_if.has_no_type = Matcher::types(&which.has_no_type.join(","))?.iter().map(Matcher::text).collect();
        } else if drop(Part::HasNoType) {
            only_if.has_no_type.clear();
        }
        if !which.has_name.is_empty() {
            let words = which.has_name.iter().flat_map(|words| words.split(','));
            only_if.has_name = words.map(str::trim).filter(|w| !w.is_empty()).map(str::to_owned).collect();
        } else if drop(Part::HasName) {
            only_if.has_name.clear();
        }
        only_if.empty = which.empty || only_if.empty && !drop(Part::Empty);
        rule.folders = which.folders || rule.folders && !drop(Part::Folders);
        rule.subfolders = which.subfolders || rule.subfolders && !drop(Part::Subfolders);

        if drop(Part::Title) {
            rule.name = None;
        }
        if drop(Part::Move) {
            rule.folder.clear();
        }
        if drop(Part::Trash) {
            rule.trash = false;
        }
        if drop(Part::Compress) && rule.compress {
            (rule.compress, rule.folder) = (false, String::new());
        }
        if drop(Part::Leave) && rule.leaves() {
            rule.stay = false;
        }
        if !what.remove_tag.is_empty() || drop(Part::RemoveTag) {
            rule.also.untags = split(&what.remove_tag);
        }
        if drop(Part::Clean) {
            rule.names.clean = false;
        }
        if drop(Part::Find) {
            rule.names.replace = None;
        }
        if drop(Part::Rename) {
            rule.names.pattern = None;
        }
        if drop(Part::Case) {
            rule.names.case = None;
        }
        if drop(Part::Convert) {
            rule.also.convert = None;
        }
        if drop(Part::CopyTo) {
            rule.also.copy_to = None;
        }
        if drop(Part::Run) {
            rule.also.run = None;
        }
        if !what.add_tag.is_empty() || drop(Part::AddTag) {
            rule.also.tags = split(&what.add_tag);
        }
        rule.names.clean |= what.clean;
        rule.names.pattern = what.rename.or(rule.names.pattern);
        rule.names.case = what.case.or(rule.names.case);
        if let Some(find) = what.find {
            rule.names.replace = Some(Replace { find, with: String::new(), regex: false });
        }
        match &mut rule.names.replace {
            Some(replace) => {
                replace.with = what.replace.unwrap_or_else(|| std::mem::take(&mut replace.with));
                replace.regex |= what.regex;
            }
            None if what.replace.is_some() || what.regex => return Err(usage("--replace and --regex need --find")),
            None => {}
        }
        rule.also.convert = what.convert.or(rule.also.convert);
        rule.also.copy_to = what.copy_to.or(rule.also.copy_to);
        rule.also.run = what.run.or(rule.also.run);
        let was_left = rule.leaves() && !(rule.words.is_empty() && rule.only_if.is_empty());
        if let Some(folder) = what.folder {
            (rule.folder, rule.trash, rule.compress) = (folder, false, false);
        }
        if let Some(folder) = what.compress {
            (rule.folder, rule.trash, rule.compress) = (folder, false, true);
            (rule.also.run, rule.also.convert) = (None, None);
            rule.also.tags.clear();
            rule.also.untags.clear();
            rule.names = Default::default();
        }
        if what.trash {
            // Nothing else makes sense for files that are on their way out.
            (rule.folder, rule.trash, rule.compress, rule.also.run) = (String::new(), true, false, None);
            rule.also.convert = None;
            rule.also.tags.clear();
            rule.also.untags.clear();
            rule.names = Default::default();
        }
        if what.leave {
            (rule.folder, rule.trash, rule.compress) = (String::new(), false, false);
            (rule.names, rule.also) = Default::default();
        }
        let also = &rule.also;
        let in_place =
            !rule.names.changes_nothing() || !also.tags.is_empty() || !also.untags.is_empty() || also.convert.is_some();
        // A rule that leaves files alone goes on doing so until it is told something else.
        let goes = rule.trash || !rule.folder.trim().is_empty();
        rule.stay = !goes && (what.leave || was_left || in_place);

        if rule.words.is_empty() && rule.only_if.is_empty() {
            return Err(usage("say which files, such as --type pdf, --name invoice or --every"));
        }
        if !rule.trash && !rule.stay && rule.folder.trim().is_empty() {
            let all =
                "--move FOLDER, --compress FOLDER, --trash, --leave, a new name, --convert, --add-tag or --remove-tag";
            return Err(usage(&format!("say what happens to them: {all}")));
        }
        rule.checked()
    }
}

/// A rule the way the flags say it, for lists.
#[derive(Serialize, Default)]
pub struct Shown {
    pub number: usize,
    pub title: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    #[serde(rename = "type", skip_serializing_if = "Vec::is_empty")]
    types: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    not_type: Vec<String>,
    /// One word of each list has to be in the name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    name: Vec<Vec<String>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    not_name: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    starts_with: Vec<Vec<String>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    ends_with: Vec<Vec<String>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    named: Vec<Vec<String>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    name_regex: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    older_than: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    newer_than: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    not_used_for: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    larger_than: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    smaller_than: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    from: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    not_from: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    text: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    not_text: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    extra_copy: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    every: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    any: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    subfolders: bool,
    #[serde(rename = "move", skip_serializing_if = "Option::is_none")]
    folder: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    trash: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    compress: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    leave: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    remove_tag: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    clean: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    find: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    replace: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    regex: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    rename: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    case: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    convert: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    copy_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    run: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    add_tag: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    folders: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    mostly: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    only_has: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    has_type: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    has_no_type: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    has_name: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    empty: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tag: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    not_tag: Vec<String>,
    /// Whether the command may run on this computer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_allowed: Option<bool>,
}

impl Shown {
    pub fn new(number: usize, rule: &Rule) -> Self {
        let only_if = &rule.only_if;
        let mut shown = Shown {
            number,
            title: rule.title().to_owned(),
            off: rule.off,
            older_than: only_if.older_than.map(|age| age.to_string()),
            newer_than: only_if.newer_than.map(|age| age.to_string()),
            not_used_for: only_if.unused_for.map(|age| age.to_string()),
            larger_than: only_if.larger_than.map(|size| size.to_string()),
            smaller_than: only_if.smaller_than.map(|size| size.to_string()),
            from: only_if.from.clone(),
            not_from: only_if.not_from.clone(),
            text: only_if.text.clone(),
            not_text: only_if.not_text.clone(),
            extra_copy: only_if.extra_copy,
            any: only_if.any,
            subfolders: rule.subfolders,
            folder: (!rule.trash && !rule.stay && !rule.compress).then(|| rule.folder.clone()),
            trash: rule.trash,
            compress: rule.compress.then(|| rule.folder.clone()),
            leave: rule.leaves(),
            remove_tag: rule.also.untags.clone(),
            clean: rule.names.clean,
            find: rule.names.replace.as_ref().map(|replace| replace.find.clone()),
            replace: rule.names.replace.as_ref().map(|replace| replace.with.clone()),
            regex: rule.names.replace.as_ref().is_some_and(|replace| replace.regex),
            rename: rule.names.pattern.as_ref().map(|pattern| pattern.as_str().to_owned()),
            case: rule.names.case.map(Case::as_str),
            convert: rule.also.convert.map(Format::ending),
            copy_to: rule.also.copy_to.clone(),
            run: rule.also.run.clone(),
            add_tag: rule.also.tags.clone(),
            folders: rule.folders,
            only_has: name_types(&only_if.only_has)
                .iter()
                .map(|name| name.trim_start_matches('.').to_lowercase())
                .collect(),
            has_type: name_types(&only_if.has_type)
                .iter()
                .map(|name| name.trim_start_matches('.').to_lowercase())
                .collect(),
            has_no_type: name_types(&only_if.has_no_type)
                .iter()
                .map(|name| name.trim_start_matches('.').to_lowercase())
                .collect(),
            has_name: only_if.has_name.clone(),
            empty: only_if.empty,
            mostly: name_types(&only_if.mostly)
                .iter()
                .map(|name| name.trim_start_matches('.').to_lowercase())
                .collect(),
            tag: only_if.tags.clone(),
            not_tag: only_if.not_tags.clone(),
            ..Shown::default()
        };
        for words in &rule.words {
            let texts: Vec<String> = words.iter().map(Matcher::text).collect();
            let placed = || words.iter().filter_map(|word| word.placed()).map(|(_, word)| word).collect();
            let bare = || words.iter().map(Matcher::bare);
            match ask_of(words) {
                Ask::Every => shown.every = true,
                Ask::Type => {
                    let named = name_types(&texts).into_iter();
                    shown.types.extend(named.map(|name| name.trim_start_matches('.').to_lowercase()));
                }
                Ask::NotType => shown.not_type.extend(bare().map(|name| name.trim_start_matches('.').to_owned())),
                Ask::Name => shown.name.push(texts.clone()),
                Ask::NotName => shown.not_name.extend(bare()),
                Ask::StartsWith => shown.starts_with.push(placed()),
                Ask::EndsWith => shown.ends_with.push(placed()),
                Ask::Named => shown.named.push(placed()),
                Ask::NameRegex => {
                    shown.name_regex.extend(texts.iter().map(|text| text[6..text.len() - 1].to_owned()));
                }
            }
        }
        shown
    }

    /// The flags that make this rule, as someone would type them.
    pub fn flags(&self) -> String {
        let mut out = Vec::new();
        let value = serde_json::to_value(self).unwrap_or_default();
        const ORDER: [&str; 44] = [
            "folders",
            "every",
            "mostly",
            "only_has",
            "has_type",
            "has_no_type",
            "has_name",
            "empty",
            "tag",
            "not_tag",
            "add_tag",
            "type",
            "not_type",
            "name",
            "not_name",
            "starts_with",
            "ends_with",
            "named",
            "name_regex",
            "older_than",
            "newer_than",
            "not_used_for",
            "larger_than",
            "smaller_than",
            "from",
            "not_from",
            "text",
            "not_text",
            "extra_copy",
            "any",
            "subfolders",
            "move",
            "trash",
            "compress",
            "leave",
            "remove_tag",
            "clean",
            "find",
            "replace",
            "regex",
            "rename",
            "case",
            "convert",
            "copy_to",
        ];
        for key in ORDER.into_iter().chain(["run"]) {
            let flag = format!("--{}", key.replace('_', "-"));
            match value.get(key) {
                None => {}
                Some(serde_json::Value::Bool(_)) => out.push(flag),
                Some(serde_json::Value::String(text)) => out.push(format!("{flag} {}", quoted(text))),
                Some(serde_json::Value::Array(items)) => {
                    let join = |items: &[serde_json::Value]| {
                        let words: Vec<&str> = items.iter().filter_map(|item| item.as_str()).collect();
                        quoted(&words.join(", "))
                    };
                    if items.first().is_some_and(serde_json::Value::is_array) {
                        let lists = items.iter().filter_map(|item| item.as_array());
                        out.extend(lists.map(|list| format!("{flag} {}", join(list))));
                    } else {
                        out.push(format!("{flag} {}", join(items)));
                    }
                }
                Some(_) => {}
            }
        }
        out.join(" ")
    }
}

/// Quotes a value that a shell would split or read as something else.
fn quoted(value: &str) -> String {
    let value = visible(value);
    let plain = !value.is_empty() && value.chars().all(|c| c.is_alphanumeric() || "._-/".contains(c));
    if plain {
        value
    } else if cfg!(windows) || !value.contains(['"', '$', '`', '\\', '!']) {
        format!("\"{value}\"")
    } else {
        // Double quotes would let the shell change it.
        format!("'{}'", value.replace('\'', r"'\''"))
    }
}
