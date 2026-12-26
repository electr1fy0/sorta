//! Sorting rules, read from YAML or from the one-line-per-folder format v0.7.0 used.

use crate::i18n::tr;
use crate::{n, t};
use std::borrow::Cow;
use std::str::FromStr;
use std::sync::LazyLock;

use jiff::civil::Date;
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use unicode_normalization::{UnicodeNormalization, is_nfc};

use crate::actions::Extras;
use crate::case::Case;
use crate::conditions::{Age, Conditions, Look};
use crate::names::{Pattern as NamePattern, Recipe, Replace};
use crate::scan::FoundFile;
use crate::{Error, Result, paths};
use sorta_convert::Format;

/// The ready-made rules by kind of file.
pub const DEFAULT: &str = include_str!("default_config.yaml");

#[derive(Debug, Clone)]
pub enum Pattern {
    /// Matches every file.
    CatchAll,
    /// Found anywhere in the name, ignoring case.
    Keyword(String),
    /// Found at the end of the name, ignoring case.
    Extension(String),
    /// Found in the name as written.
    Regex(Regex),
}

#[derive(Debug, Clone)]
pub struct Matcher {
    pub pattern: Pattern,
    pub negate: bool,
}

/// Where in a name a word has to be. A rules file has these as regular expressions, which every version reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Start,
    /// The end of the name, with or without its ending.
    End,
    /// The whole name, with or without its ending.
    Whole,
}

impl Place {
    const ALL: [Place; 3] = [Place::Whole, Place::Start, Place::End];

    fn around(self) -> (&'static str, &'static str) {
        const ENDING: &str = r"(\.[^.]+)?$";
        match self {
            Place::Start => ("(?i)^", ""),
            Place::End => ("(?i)", ENDING),
            Place::Whole => ("(?i)^", ENDING),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Rule {
    /// What someone calls it. Without a name it goes by its folder.
    pub name: Option<String>,
    /// It can have the file's date in it, as in `Archive/{year}-{month}`. Not used if `trash` is set.
    pub folder: String,
    /// Its files go to the system's Trash.
    pub trash: bool,
    /// Its files go into a zip with the folder's name, and the files themselves to the system's Trash.
    pub compress: bool,
    /// Its files stay in the folder they are in, and only get new names.
    pub stay: bool,
    /// It also takes files from the folders inside.
    pub subfolders: bool,
    /// It is about the folders directly inside, each moved as one piece, and not about files.
    pub folders: bool,
    /// It keeps its place and takes no files. A file says so with a priority below zero, which every version knows.
    pub off: bool,
    /// What to look for in names. One word of each of these lists has to fit, or of any list if the conditions
    /// say that one is enough. Without any, every name fits.
    pub words: Vec<Vec<Matcher>>,
    /// What else has to be true.
    pub only_if: Conditions,
    /// How to name its files. Rules don't use `files`.
    pub names: Recipe,
    /// What else it does with them.
    pub also: Extras,
}

#[derive(Debug, Clone, Default)]
pub struct Config {
    /// The first one that fits a file wins, whatever the order in the file means.
    pub rules: Vec<Rule>,
    pub ignore: Vec<String>,
    pub warnings: Vec<String>,
}

impl Matcher {
    fn new(pattern: Pattern) -> Self {
        Matcher { pattern, negate: false }
    }

    /// Reads words with commas between them, such as `invoice, .pdf`. Empty ones are left out.
    pub fn list(text: &str) -> Result<Vec<Self>> {
        split_words(text).map(|word| Matcher::parse(word).map_err(|e| Error::new("invalid_config", e))).collect()
    }

    /// Reads the types of files: endings such as `.pdf` or `pdf`, and kinds such as `images`, which stand for all
    /// of their endings.
    pub fn types(text: &str) -> Result<Vec<Self>> {
        let mut endings: Vec<String> = Vec::new();
        for word in split_words(text) {
            let plain = word.trim_start_matches('*').to_lowercase();
            let plain = plain.strip_prefix('.').unwrap_or(&plain);
            // A kind, also as the app's language says it.
            if let Some(known) = kind(plain) {
                for ending in known {
                    if !endings.contains(ending) {
                        endings.push(ending.clone());
                    }
                }
                continue;
            }
            if plain.is_empty() || plain.contains(|c: char| !c.is_alphanumeric() && !"._-+~".contains(c)) {
                return Err(Error::new(
                    "invalid_config",
                    t!("{word} is not a type of file, such as .pdf", word = format!("{word:?}")),
                ));
            }
            let ending = format!(".{plain}");
            if !endings.contains(&ending) {
                endings.push(ending);
            }
        }
        Ok(endings.into_iter().map(|ending| Matcher::new(Pattern::Extension(ending))).collect())
    }

    /// Finds a word at one place in the name, ignoring case.
    pub fn at(place: Place, word: &str) -> Result<Self> {
        let (before, after) = place.around();
        Matcher::regex(&format!("{before}{}{after}", regex::escape(word)))
    }

    pub fn regex(source: &str) -> Result<Self> {
        compile(source).map(|regex| Matcher::new(Pattern::Regex(regex))).map_err(|e| Error::new("invalid_config", e))
    }

    /// The word and its place, if this is one that [`Matcher::at`] made.
    pub fn placed(&self) -> Option<(Place, String)> {
        let Matcher { pattern: Pattern::Regex(regex), negate: false } = self else { return None };
        Place::ALL.into_iter().find_map(|place| {
            let (before, after) = place.around();
            let escaped = regex.as_str().strip_prefix(before)?.strip_suffix(after)?;
            let mut chars = escaped.chars();
            let mut word = String::new();
            while let Some(c) = chars.next() {
                word.push(if c == '\\' { chars.next()? } else { c });
            }
            (regex::escape(&word) == escaped && !word.is_empty()).then_some((place, word))
        })
    }

    /// Whether this is an ending that a file must have.
    pub fn is_type(&self) -> bool {
        !self.negate && matches!(self.pattern, Pattern::Extension(_))
    }

    fn parse(text: &str) -> std::result::Result<Self, String> {
        let text = text.trim();
        let (negate, text) = match text.strip_prefix('!') {
            Some(rest) => (true, rest.trim()),
            None => (false, text),
        };
        let pattern = if let Some(rest) = text.strip_prefix("regex(") {
            let source = rest.strip_suffix(')').ok_or_else(|| format!("malformed regex matcher {text:?}"))?;
            Pattern::Regex(compile(source)?)
        } else if text == "*" {
            Pattern::CatchAll
        } else if text.starts_with('.') {
            Pattern::Extension(text.to_owned())
        } else {
            Pattern::Keyword(text.to_owned())
        };
        Ok(Matcher { pattern, negate })
    }

    /// The way it is written in a rules file, such as `.pdf`, `invoice` or `!regex(^IMG)`.
    pub fn text(&self) -> String {
        let text = self.bare();
        if self.negate { format!("!{text}") } else { text }
    }

    /// The same without the `!` of a word that a name must not have. A `!` of the word itself stays.
    pub fn bare(&self) -> String {
        match &self.pattern {
            Pattern::CatchAll => "*".to_owned(),
            Pattern::Keyword(text) | Pattern::Extension(text) => text.clone(),
            Pattern::Regex(regex) => format!("regex({regex})"),
        }
    }

    pub fn matches(&self, filename: &str, lower: &str) -> bool {
        // A Mac and some zip files write `ë` as two characters, which look the same.
        if !filename.is_ascii() && !is_nfc(filename) {
            let filename: String = filename.nfc().collect();
            return self.matches(&filename, &filename.to_lowercase());
        }
        let hit = match &self.pattern {
            Pattern::CatchAll => true,
            Pattern::Keyword(word) => lower.contains(&*small(word)),
            Pattern::Extension(extension) => lower.ends_with(&*small(extension)),
            Pattern::Regex(regex) => regex.is_match(filename),
        };
        hit != self.negate
    }
}

/// A word as names are compared with it. Most are small already, and this runs for every file and word.
fn small(text: &str) -> Cow<'_, str> {
    match text.bytes().all(|b| b.is_ascii() && !b.is_ascii_uppercase()) {
        true => Cow::Borrowed(text),
        false => Cow::Owned(text.to_lowercase().nfc().collect()),
    }
}

/// Splits text at its commas, but not inside `regex(…)`.
pub fn split_words(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    let words = std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let word = rest.trim_start_matches(['!', ' ']);
        let end = if word.starts_with("regex(") {
            // It goes on to the bracket that is followed by a comma or by nothing.
            let ends = rest.match_indices(')').map(|(at, _)| at + 1);
            ends.into_iter().find(|end| matches!(rest[*end..].trim_start().chars().next(), None | Some(',')))
        } else {
            None
        };
        let from = end.unwrap_or(0);
        let comma = rest[from..].find(',').map(|at| from + at);
        let (word, next) = comma.map_or((rest, ""), |at| (&rest[..at], &rest[at + 1..]));
        rest = next;
        Some(word.trim())
    });
    words.filter(|word| !word.is_empty())
}

/// The kinds of files that Sorta's own rules know, by the name of their folder, with the endings of each.
static KINDS: LazyLock<Vec<(String, Vec<String>)>> = LazyLock::new(|| {
    let rules = Config::parse(DEFAULT).map(|config| config.rules).unwrap_or_default();
    let endings = |rule: &Rule| rule.words.iter().flatten().map(Matcher::text).collect();
    rules.iter().map(|rule| (rule.folder.clone(), endings(rule))).collect()
});

/// The kinds that a rule can name, such as `Images`.
pub fn kinds() -> impl Iterator<Item = &'static str> {
    KINDS.iter().filter(|(_, endings)| endings.len() > 1).map(|(name, _)| name.as_str())
}

/// Whether Sorta knows files with this ending, such as `.pdf`.
pub fn is_known_type(ending: &str) -> bool {
    KINDS.iter().flat_map(|(_, endings)| endings).any(|known| known.eq_ignore_ascii_case(ending))
}

/// The words for the kinds in a sentence, by the English name of their folder.
const KIND_WORDS: [(&str, &str); 6] = [
    ("Images", n!("images##kind")),
    ("Documents", n!("documents##kind")),
    ("Videos", n!("videos##kind")),
    ("Music", n!("music##kind")),
    ("Archives", n!("archives##kind")),
    ("Installers", n!("installers##kind")),
];

/// A kind such as `Images`, the way the app's language writes it in the middle of a sentence.
pub fn kind_word(name: &str) -> String {
    let found = KIND_WORDS.iter().find(|(english, _)| *english == name);
    found.map_or_else(|| name.to_lowercase(), |(_, word)| tr(word).to_owned())
}

/// The endings that a word such as `images` stands for, in English or in the app's language.
pub fn kind(name: &str) -> Option<&'static [String]> {
    let plain = |name: &str| name.to_lowercase().trim_end_matches('s').to_owned();
    let said = name.to_lowercase();
    let english =
        KIND_WORDS.iter().find(|(_, word)| tr(word).to_lowercase() == said).map_or(name, |(english, _)| english);
    KINDS.iter().find(|(kind, _)| plain(kind) == plain(english)).map(|(_, endings)| endings.as_slice())
}

/// Says `Images` instead of the endings of images, but only if every one of them is there. The others stay as
/// they are.
pub fn name_types(endings: &[String]) -> Vec<String> {
    let has = |ending: &String| endings.iter().any(|other| other.eq_ignore_ascii_case(ending));
    let whole: Vec<_> = KINDS.iter().filter(|(_, all)| all.iter().all(has)).collect();
    let named = |ending: &String| whole.iter().any(|(_, all)| all.iter().any(|one| one.eq_ignore_ascii_case(ending)));
    let rest = endings.iter().filter(|ending| !named(ending)).cloned();
    whole.iter().map(|(name, _)| name.clone()).chain(rest).collect()
}

fn compile(source: &str) -> std::result::Result<Regex, String> {
    Regex::new(source).map_err(|e| t!("invalid regex {pattern}: {error}", pattern = format!("{source:?}"), error = e))
}

/// Whether `folder` is what `template`, such as `Archive/{year}`, comes to for some date.
fn is_dated(template: &str, folder: &str) -> bool {
    let clean = paths::clean(template);
    // Most disks on a Mac and on Windows take `archive` and `Archive` for one folder.
    let any_case = cfg!(any(windows, target_os = "macos"));
    if !clean.contains('{') {
        return clean == folder || any_case && paths::collision_key(&clean) == paths::collision_key(folder);
    }
    let source = regex::escape(&clean)
        .replace(r"\{date\}", r"\d{4}-\d\d-\d\d")
        .replace(r"\{year\}", r"\d{4}")
        .replace(r"\{month\}", r"\d\d")
        .replace(r"\{day\}", r"\d\d");
    let case = if any_case { "(?i)" } else { "" };
    Regex::new(&format!("{case}^{source}$")).is_ok_and(|regex| regex.is_match(folder))
}

impl Rule {
    /// Makes sure that a rule someone wrote can work.
    pub fn checked(mut self) -> Result<Self> {
        if self.trash || self.stay {
            self.folder.clear();
        } else {
            self.folder = crate::sorta::rule_folder(self.folder.trim())?;
            check_dates(&self.folder).map_err(|e| Error::new("invalid_config", e))?;
        }
        let name = self.name.take().map(|name| name.trim().to_owned());
        self.name = name.filter(|name| !name.is_empty() && name != self.place());
        self.words.retain(|words| !words.is_empty());
        let tidy = |tags: &mut Vec<String>| {
            let clean = |tag: &String| tag.split_whitespace().collect::<Vec<_>>().join(" ");
            *tags = tags.iter().map(clean).filter(|tag| !tag.is_empty()).collect();
        };
        [&mut self.only_if.tags, &mut self.only_if.not_tags, &mut self.also.tags, &mut self.also.untags]
            .into_iter()
            .for_each(tidy);
        if self.trash {
            self.also.tags.clear();
            self.also.convert = None;
        }
        if self.trash {
            self.also.untags.clear();
        }
        if self.compress {
            if self.trash || self.stay {
                return Err(Error::new("invalid_config", t!("a rule that compresses needs a folder for the zip")));
            }
            if self.also.run.as_ref().is_some_and(|command| !command.trim().is_empty()) {
                return Err(Error::new("invalid_config", t!("a rule that compresses can't run a command")));
            }
            (self.also.convert, self.names) = (None, Recipe::default());
            self.also.tags.clear();
            self.also.untags.clear();
        }
        if self.folders {
            self.subfolders = false;
        }
        if let Some(problem) = self.folder_problem() {
            return Err(Error::new("invalid_config", problem));
        }
        self.also.run = self.also.run.take().filter(|command| !command.trim().is_empty());
        if let Some(folder) = self.also.copy_to.take().filter(|folder| !folder.trim().is_empty()) {
            let folder = crate::sorta::rule_folder(folder.trim())?;
            check_dates(&folder).map_err(|e| Error::new("invalid_config", e))?;
            self.also.copy_to = Some(folder);
        }
        if self.stay && self.trash {
            return Err(Error::new("invalid_config", t!("a rule can't both leave its files and trash them")));
        }
        if self.stay && (self.also.copy_to.is_some() || self.also.run.is_some()) {
            let message = t!("a rule that copies or runs a command also has to move its files");
            return Err(Error::new("invalid_config", message));
        }
        if let Some(replace) = &self.names.replace {
            replace.finder()?;
        }
        if self.trash && self.also.run.is_some() {
            return Err(Error::new("invalid_config", t!("a rule for the Trash can't run a command")));
        }
        if self.words.is_empty() && self.only_if.is_empty() {
            let name = self.title();
            return Err(Error::new("invalid_config", t!("{name} needs at least one word or condition", name = name)));
        }
        Ok(self)
    }

    /// What it asks or does that doesn't work for what it is about.
    fn folder_problem(&self) -> Option<&'static str> {
        let only_if = &self.only_if;
        if !self.folders {
            let inside = only_if.empty
                || !only_if.mostly.is_empty()
                || !only_if.only_has.is_empty()
                || !only_if.has_type.is_empty()
                || !only_if.has_no_type.is_empty()
                || !only_if.has_name.is_empty();
            return inside.then_some(t!("only a rule for folders can ask what is in them"));
        }
        let types = self.words.iter().flatten().any(|word| matches!(word.pattern, Pattern::Extension(_)));
        if types {
            return Some(t!("folders have no type. Ask what they hold mostly instead"));
        }
        let about_files = only_if.unused_for.is_some()
            || !only_if.from.is_empty()
            || !only_if.not_from.is_empty()
            || only_if.reads_text()
            || only_if.extra_copy;
        if about_files {
            return Some(t!("a rule for folders can ask their name, size, age, tags and what they hold"));
        }
        if self.compress {
            return Some(t!("a rule for folders can't compress them"));
        }
        if self.also.convert.is_some() {
            return Some(t!("a rule for folders can't convert them"));
        }
        let extras = self.also.copy_to.is_some() || self.also.run.is_some();
        extras.then_some(t!("a rule for folders can't copy them or run a command"))
    }

    /// Whether it does the same. One of the two can be off, and they can have other names.
    pub fn same_as(&self, other: &Rule) -> bool {
        let on = |rule: &Rule| format!("{:?}", Rule { name: None, off: false, ..rule.clone() });
        on(self) == on(other)
    }

    /// Its files stay just as they are, and the rules below don't get them.
    pub fn leaves(&self) -> bool {
        self.stay && self.changes_nothing()
    }

    /// Whether it says nothing that would change a file where it is.
    fn changes_nothing(&self) -> bool {
        let also = &self.also;
        self.names.changes_nothing() && also.tags.is_empty() && also.untags.is_empty() && also.convert.is_none()
    }

    /// Whether this path, from the sorted folder, is a zip that the rule fills. No rule takes those.
    pub(crate) fn is_its_zip(&self, rel: &str) -> bool {
        self.compress && crate::folders::is_dated_path(&crate::actions::zip_of(&self.folder), rel)
    }

    /// What to call it: its name, or else where its files go.
    pub fn title(&self) -> &str {
        self.name.as_deref().unwrap_or(self.place())
    }

    /// Where its files go, to show to people.
    pub fn place(&self) -> &str {
        match self {
            Rule { trash: true, .. } => tr(TRASH),
            _ if self.leaves() => tr(LEAVE),
            Rule { stay: true, .. } => tr(STAY),
            _ => &self.folder,
        }
    }

    /// The folder for the copy of a file from this date.
    pub(crate) fn copy_folder_on(&self, date: Date) -> Option<String> {
        self.also.copy_to.as_deref().map(|folder| dated(folder, date))
    }

    /// The folder for a file from this date.
    pub fn folder_on(&self, date: Date) -> String {
        dated(&self.folder, date)
    }

    pub fn has_dates(&self) -> bool {
        self.folder.contains('{')
    }

    /// Whether a file's date is needed, for the folder or for that of the copy.
    pub(crate) fn needs_date(&self) -> bool {
        self.has_dates() || self.also.copy_to.as_ref().is_some_and(|folder| folder.contains('{'))
    }

    /// Whether the name of a file that stays is as the rule wants it, so that it never gets a part of it twice.
    pub(crate) fn has_named(&self, rel: &str) -> bool {
        let stem = crate::names::split(paths::name(rel)).0;
        if self.names.pattern.is_some() {
            return self.names.surely_made().is_some_and(|made| made.is_match(stem));
        }
        // Such as the second time that `Goa IMG` takes the place of `IMG`.
        let Some(replace) = &self.names.replace else { return false };
        let (with, name) = (replace.with.to_lowercase(), stem.to_lowercase());
        let again = replace.finder().ok().flatten().is_some_and(|find| !find.find(&replace.with).is_empty());
        again && name.contains(&with)
    }

    /// Whether files with this rule go into `folder`, for some date.
    pub(crate) fn could_fill(&self, folder: &str) -> bool {
        !self.trash && !self.stay && is_dated(&self.folder, folder)
    }

    /// Whether it puts copies of files into `folder`, for some date.
    pub(crate) fn could_copy_to(&self, folder: &str) -> bool {
        self.also.copy_to.as_ref().is_some_and(|template| is_dated(template, folder))
    }

    /// Whether a file with this name can still fit, whatever else is asked.
    fn matches(&self, filename: &str, lower: &str) -> bool {
        if self.only_if.any {
            // The other conditions can be enough.
            return !self.only_if.is_empty() || self.has_one(filename, lower);
        }
        self.missing(filename, lower).is_none()
    }

    /// Whether one of the questions about the name is enough. What a name must not have counts as one question for
    /// all types, and as one for all words.
    fn has_one(&self, filename: &str, lower: &str) -> bool {
        let fits = |words: &&Vec<Matcher>| words.iter().any(|word| word.matches(filename, lower));
        let (nots, others): (Vec<_>, Vec<_>) =
            self.words.iter().partition(|words| matches!(words.as_slice(), [one] if one.negate));
        let (types, names): (Vec<_>, Vec<_>) =
            nots.into_iter().partition(|words| matches!(words[0].pattern, Pattern::Extension(_)));
        let none_of = |nots: Vec<&Vec<Matcher>>| !nots.is_empty() && nots.iter().all(fits);
        others.iter().any(fits) || none_of(types) || none_of(names)
    }

    /// Whether the name is enough, so that nobody has to ask about the rest.
    fn is_settled(&self, filename: &str, lower: &str) -> bool {
        self.only_if.is_empty() || self.only_if.any && self.has_one(filename, lower)
    }

    /// The first list of words that a name has none of.
    fn missing(&self, filename: &str, lower: &str) -> Option<&[Matcher]> {
        let missing = self.words.iter().find(|words| !words.iter().any(|word| word.matches(filename, lower)));
        missing.map(Vec::as_slice)
    }

    /// Whether it may also take files from folders that rules fill, if it looks into subfolders.
    pub(crate) fn goes_anywhere(&self) -> bool {
        self.stay || self.only_if.extra_copy && !self.only_if.any
    }

    /// Whether a file meets everything besides what the rule asks about its name.
    pub(crate) fn holds(&self, file: &FoundFile, look: &Look) -> bool {
        self.only_if.why_not(file, self.subfolders, look).is_none()
    }

    /// Why [`Config::rule_for`] wouldn't take a file with this name, or `None` if it would. With `fit: any` the
    /// name or the other conditions can be enough.
    pub(crate) fn why_not_file(&self, file: &FoundFile, name: &str, look: &Look) -> Option<String> {
        let lower = name.to_lowercase();
        if !self.matches(name, &lower) {
            return self.why_not(name);
        }
        let asks = !self.is_settled(name, &lower);
        asks.then(|| self.only_if.why_not(file, self.subfolders, look).map(str::to_owned)).flatten()
    }

    /// Why a name doesn't fit, or `None` if it does.
    pub(crate) fn why_not(&self, filename: &str) -> Option<String> {
        if self.only_if.any {
            return (!self.has_one(filename, &filename.to_lowercase()))
                .then(|| t!("none of its conditions fit").into());
        }
        let words = self.missing(filename, &filename.to_lowercase())?;
        let quoted = |word: &Matcher| format!("\u{201c}{}\u{201d}", word.bare());
        Some(match words {
            [one] if one.is_type() => t!("not {kind}", kind = one.text()),
            [one] if one.negate => t!("{word} is in its name", word = quoted(one)),
            [one] => t!("no {word} in its name", word = quoted(one)),
            words if words.iter().all(Matcher::is_type) => t!("another type of file").into(),
            [one, two] if !one.negate && !two.negate => {
                t!("no {first} or {second} in its name", first = quoted(one), second = quoted(two))
            }
            _ => t!("none of the words in its name").into(),
        })
    }

    /// Only catches what no other rule wants.
    pub fn is_fallback(&self) -> bool {
        self.only_if.is_empty()
            && matches!(self.words.as_slice(), [words]
                if matches!(words.as_slice(), [Matcher { pattern: Pattern::CatchAll, negate: false }]))
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Self> {
        Ok(if is_shorthand(text) { parse_shorthand(text) } else { parse_yaml(text)? })
    }

    /// The commands that rules run, each once.
    pub fn commands(&self) -> Vec<&str> {
        let mut commands: Vec<&str> = self.rules.iter().filter_map(|rule| rule.also.run.as_deref()).collect();
        commands.sort_unstable();
        commands.dedup();
        commands
    }

    /// Writes the rules as YAML. Comments and unknown fields from the original file are lost.
    pub fn to_yaml(&self) -> String {
        let list = |items: Vec<String>| items.iter().map(|item| scalar(item)).collect::<Vec<_>>().join(", ");
        let mut out = format!("{TOP_RULE_WINS}: true\n\nrules:\n");
        for rule in &self.rules {
            if rule.trash {
                out += "  - trash: true\n";
            } else if rule.stay {
                out += "  - stay: true\n";
            } else {
                out += &format!("  - folder: {}\n", scalar(&rule.folder));
            }
            if rule.compress {
                out += "    compress: true\n";
            }
            if let Some(name) = &rule.name {
                out += &format!("    name: {}\n", scalar(name));
            }
            if rule.is_fallback() {
                out += "    catch_all: true\n";
            } else if let [words] = rule.words.as_slice() {
                out += &format!("    keywords: [{}]\n", list(texts_of(words)));
            } else if rule.words.iter().all(|words| words.len() == 1) && !rule.words.is_empty() {
                out += &format!(
                    "    keywords: [{}]\n    match: all\n",
                    list(rule.words.iter().flat_map(|words| texts_of(words)).collect())
                );
            } else if !rule.words.is_empty() {
                out += "    all_of:\n";
                for words in &rule.words {
                    out += &format!("      - [{}]\n", list(texts_of(words)));
                }
            }
            let only_if = &rule.only_if;
            // An older version knows none of these words, and leaves out the whole rule.
            let fit: Vec<&str> = [
                (only_if.any, "any"),
                (rule.folders, "folders"),
                (!only_if.tags.is_empty() || !only_if.not_tags.is_empty(), "tags"),
            ]
            .into_iter()
            .filter_map(|(on, word)| on.then_some(word))
            .collect();
            if !fit.is_empty() {
                out += &format!("    fit: {}\n", fit.join(" "));
            }
            // An older version that knows no `not` leaves out the whole rule, instead of taking more files.
            let ages: Vec<String> = [
                only_if.older_than.map(|age| age.to_string()),
                only_if.newer_than.map(|age| format!("not({age})")),
                only_if.unused_for.map(|age| format!("unused({age})")),
            ]
            .into_iter()
            .flatten()
            .collect();
            match ages.as_slice() {
                [] => {}
                [one] => out += &format!("    older_than: {one}\n"),
                several => out += &format!("    older_than: [{}]\n", several.join(", ")),
            }
            if let Some(size) = only_if.larger_than {
                out += &format!("    larger_than: {size}\n");
            }
            if let Some(size) = only_if.smaller_than {
                out += &format!("    smaller_than: {size}\n");
            }
            if !only_if.mostly.is_empty() {
                let kinds = name_types(&only_if.mostly).into_iter().map(|kind| kind.to_lowercase());
                out += &format!("    mostly: [{}]\n", list(kinds.collect()));
            }
            if !only_if.only_has.is_empty() {
                let kinds = name_types(&only_if.only_has).into_iter().map(|kind| kind.to_lowercase());
                out += &format!("    only_has: [{}]\n", list(kinds.collect()));
            }
            if !only_if.has_type.is_empty() {
                let kinds = name_types(&only_if.has_type).into_iter().map(|kind| kind.to_lowercase());
                out += &format!("    has_type: [{}]\n", list(kinds.collect()));
            }
            if !only_if.has_no_type.is_empty() {
                let kinds = name_types(&only_if.has_no_type).into_iter().map(|kind| kind.to_lowercase());
                out += &format!("    has_no_type: [{}]\n", list(kinds.collect()));
            }
            if !only_if.has_name.is_empty() {
                out += &format!("    has_name: [{}]\n", list(only_if.has_name.clone()));
            }
            if only_if.empty {
                out += "    empty: true\n";
            }
            for (name, words, not) in [
                ("from", &only_if.from, &only_if.not_from),
                ("text", &only_if.text, &only_if.not_text),
                ("tag", &only_if.tags, &only_if.not_tags),
            ] {
                let not = not.iter().map(|word| format!("not({word})"));
                let words: Vec<String> = words.iter().cloned().chain(not).collect();
                if !words.is_empty() {
                    out += &format!("    {name}: [{}]\n", list(words));
                }
            }
            if only_if.extra_copy {
                out += "    extra_copy: true\n";
            }
            if rule.subfolders {
                out += "    subfolders: true\n";
            }
            if rule.names.clean {
                out += "    clean: true\n";
            }
            if let Some(replace) = &rule.names.replace {
                out += &format!("    replace: {}\n", scalar(&replace.find));
                out += &format!("    replace_with: {}\n", serde_json::Value::from(replace.with.as_str()));
                if replace.regex {
                    out += "    replace_regex: true\n";
                }
            }
            if let Some(case) = rule.names.case {
                out += &format!("    case: {}\n", case.as_str());
            }
            if let Some(pattern) = &rule.names.pattern {
                out += &format!("    rename: {}\n", scalar(pattern.as_str()));
            }
            if let Some(format) = rule.also.convert {
                out += &format!("    convert: {}\n", format.ending());
            }
            if let Some(folder) = &rule.also.copy_to {
                out += &format!("    copy_to: {}\n", scalar(folder));
            }
            if let Some(command) = &rule.also.run {
                out += &format!("    run: {}\n", scalar(command));
            }
            if !rule.also.tags.is_empty() {
                out += &format!("    add_tag: [{}]\n", list(rule.also.tags.clone()));
            }
            if !rule.also.untags.is_empty() {
                out += &format!("    remove_tag: [{}]\n", list(rule.also.untags.clone()));
            }
            if rule.off {
                out += "    priority: -1\n";
            }
            out.push('\n');
        }
        if self.ignore.is_empty() {
            out.pop();
        } else {
            out += "ignore:\n";
            for pattern in &self.ignore {
                out += &format!("  - {}\n", scalar(pattern));
            }
        }
        out
    }

    /// Puts the rules, which come with their priorities, in the order in which they win.
    ///
    /// The highest priority comes first. In a file that doesn't say that the top rule wins, a specific
    /// rule then beats a catch-all, and the lower of two rules wins. Up to v0.9.1 every file meant that.
    fn arrange(&mut self, mut rules: Vec<(i64, Rule)>, top_wins: bool) {
        if !top_wins {
            rules.reverse();
        }
        rules.sort_by_key(|(priority, rule)| {
            // One that is off stays where it is.
            (std::cmp::Reverse(*priority.max(&0)), !top_wins && rule.is_fallback())
        });
        self.rules = rules.into_iter().map(|(_, rule)| rule).collect();
        // Up to v0.10.0, rules that are off were written below everything else, where they could never win again.
        let last = self.rules.iter().rposition(|rule| !rule.off && !rule.is_fallback()).map_or(0, |last| last + 1);
        self.rules[last..].sort_by_key(Rule::is_fallback);
    }

    /// How many rules can change places. Below them are only rules for everything else.
    pub fn movable(&self) -> usize {
        self.rules.iter().rposition(|rule| !rule.is_fallback()).map_or(0, |last| last + 1)
    }

    /// Adds a rule at the top, where it wins. One for everything else goes below the others.
    pub fn add(&mut self, rule: Rule) {
        let place = if rule.is_fallback() { self.movable() } else { 0 };
        self.rules.insert(place, rule);
    }

    /// Changes a rule. It keeps its place, unless it now is for everything else, or no longer is.
    pub fn replace(&mut self, index: usize, rule: Rule) {
        if self.rules[index].is_fallback() == rule.is_fallback() {
            self.rules[index] = rule;
        } else {
            self.rules.remove(index);
            self.rules.insert(self.movable(), rule);
        }
    }

    /// Moves a rule to another place among those that can change places.
    pub fn move_rule(&mut self, from: usize, to: usize) {
        let movable = self.movable();
        if from < movable && to < movable {
            let rule = self.rules.remove(from);
            self.rules.insert(to, rule);
        }
    }

    /// The rule that wants a file, by index: the first that fits. `holds` is asked about as few rules as
    /// possible, because it can be slow.
    pub(crate) fn rule_for(&self, filename: &str, holds: impl Fn(&Rule) -> bool) -> Option<usize> {
        self.winner(self.fits(filename), filename, holds)
    }

    /// The same for a folder, among the rules for folders.
    pub(crate) fn folder_rule_for(&self, name: &str, holds: impl Fn(&Rule) -> bool) -> Option<usize> {
        self.winner(self.fits_as(name, true), name, holds)
    }

    fn winner(
        &self,
        mut fits: impl Iterator<Item = usize>,
        filename: &str,
        holds: impl Fn(&Rule) -> bool,
    ) -> Option<usize> {
        let lower = filename.to_lowercase();
        let winner = fits.find(|i| {
            let rule = &self.rules[*i];
            rule.is_settled(filename, &lower) || holds(rule)
        })?;
        let rule = &self.rules[winner];
        (rule.trash || rule.stay || !rule.folder.is_empty()).then_some(winner)
    }

    /// The rules that a file's name fits, the winning one first.
    pub(crate) fn fits(&self, filename: &str) -> impl Iterator<Item = usize> {
        self.fits_as(filename, false)
    }

    pub(crate) fn fits_as(&self, filename: &str, folders: bool) -> impl Iterator<Item = usize> {
        let lower = filename.to_lowercase();
        let rules = self.rules.iter().enumerate();
        let fits =
            move |(_, rule): &(usize, &Rule)| !rule.off && rule.folders == folders && rule.matches(filename, &lower);
        rules.filter(fits).map(|(i, _)| i)
    }
}

fn dated(folder: &str, date: Date) -> String {
    let (year, month, day) = (date.year(), date.month(), date.day());
    folder
        .replace("{date}", &date.to_string())
        .replace("{year}", &format!("{year:04}"))
        .replace("{month}", &format!("{month:02}"))
        .replace("{day}", &format!("{day:02}"))
}

/// The field that says how to read the order of the rules. Without it, the lower rule wins.
const TOP_RULE_WINS: &str = "top_rule_wins";

/// How the Trash is called, on every system.
pub(crate) const TRASH: &str = n!("Trash");

/// The same for the folder that files are in anyway.
const STAY: &str = n!("Same folder");
const LEAVE: &str = n!("Leave alone");

/// Checks the dates in a folder such as `Archive/{year}-{month}`.
fn check_dates(folder: &str) -> std::result::Result<(), String> {
    let mut rest = folder.to_owned();
    for block in ["{date}", "{year}", "{month}", "{day}"] {
        rest = rest.replace(block, "");
    }
    if rest.contains(['{', '}']) {
        return Err(format!(
            "the folder {folder:?} can only have {{year}}, {{month}}, {{day}} or {{date}} between braces"
        ));
    }
    Ok(())
}

fn texts_of(words: &[Matcher]) -> Vec<String> {
    words.iter().map(Matcher::text).collect()
}

/// Quotes text that YAML would read as something else.
fn scalar(text: &str) -> String {
    const WORDS: [&str; 11] = ["true", "false", "null", "yes", "no", "on", "off", "y", "n", ".inf", ".nan"];
    let plain = text.starts_with(|c: char| c.is_alphabetic() || c == '.')
        && text.chars().all(|c| c.is_alphanumeric() || " ._-/".contains(c))
        && !text.ends_with(' ')
        && !text.chars().nth(1).is_some_and(|c| c.is_ascii_digit() || c == '.')
        && !WORDS.contains(&text.to_lowercase().as_str());
    if plain { text.to_owned() } else { serde_json::Value::from(text).to_string() }
}

/// Whether rewriting this text from the parsed rules would lose something someone wrote.
pub fn has_extras(text: &str) -> bool {
    text.lines().any(|line| line.contains('#') || line.trim_start().starts_with("//"))
        || is_shorthand(text)
        || has_unknown_fields(text)
}

#[derive(Deserialize)]
struct YamlConfig {
    #[serde(default)]
    top_rule_wins: Option<bool>,
    #[serde(default)]
    rules: Option<Vec<YamlRule>>,
    #[serde(default)]
    ignore: Option<Vec<Option<String>>>,
}

#[derive(Deserialize)]
struct YamlRule {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    folder: Option<String>,
    #[serde(default)]
    keywords: Option<Vec<Option<String>>>,
    #[serde(default)]
    regex: Option<Vec<Option<String>>>,
    #[serde(default)]
    priority: Option<i64>,
    #[serde(default)]
    all_of: Option<Vec<Words>>,
    #[serde(default, rename = "match")]
    match_mode: Option<String>,
    #[serde(default)]
    catch_all: Option<bool>,
    #[serde(default)]
    clean: Option<bool>,
    #[serde(default)]
    rename: Option<String>,
    #[serde(default)]
    copy_to: Option<String>,
    convert: Option<String>,
    #[serde(default)]
    compress: Option<bool>,
    #[serde(default)]
    remove_tag: Option<Words>,
    #[serde(default)]
    run: Option<String>,
    #[serde(default)]
    trash: Option<bool>,
    #[serde(default)]
    stay: Option<bool>,
    #[serde(default)]
    subfolders: Option<bool>,
    #[serde(default)]
    fit: Option<String>,
    #[serde(default)]
    replace: Option<String>,
    #[serde(default)]
    replace_with: Option<String>,
    #[serde(default)]
    replace_regex: Option<bool>,
    #[serde(default)]
    case: Option<String>,
    #[serde(default)]
    older_than: Option<Value>,
    #[serde(default)]
    larger_than: Option<Value>,
    #[serde(default)]
    smaller_than: Option<Value>,
    #[serde(default)]
    from: Option<Words>,
    #[serde(default)]
    text: Option<Words>,
    #[serde(default)]
    extra_copy: Option<bool>,
    #[serde(default)]
    mostly: Option<Words>,
    #[serde(default)]
    only_has: Option<Words>,
    #[serde(default)]
    has_type: Option<Words>,
    #[serde(default)]
    has_no_type: Option<Words>,
    #[serde(default)]
    has_name: Option<Words>,
    #[serde(default)]
    empty: Option<bool>,
    #[serde(default)]
    tag: Option<Words>,
    #[serde(default)]
    add_tag: Option<Words>,
}

/// One text, or a list of them.
#[derive(Deserialize)]
#[serde(untagged)]
enum Words {
    One(String),
    Many(Vec<Option<String>>),
}

const RULE_FIELDS: [&str; 37] = [
    "has_no_type",
    "only_has",
    "has_type",
    "has_name",
    "empty",
    "mostly",
    "tag",
    "add_tag",
    "stay",
    "subfolders",
    "fit",
    "replace",
    "replace_with",
    "replace_regex",
    "case",
    "name",
    "folder",
    "keywords",
    "all_of",
    "regex",
    "priority",
    "match",
    "catch_all",
    "clean",
    "rename",
    "copy_to",
    "convert",
    "compress",
    "remove_tag",
    "run",
    "trash",
    "older_than",
    "larger_than",
    "smaller_than",
    "from",
    "text",
    "extra_copy",
];

fn condition<T: FromStr<Err = Error>>(value: Option<Value>) -> std::result::Result<Option<T>, String> {
    let text = match value {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(text)) => text,
        Some(other) => other.to_string(),
    };
    text.parse().map(Some).map_err(|e: Error| e.to_string())
}

/// Reads the words of a condition. One that was started and has no words is a mistake, not a yes.
fn condition_words(name: &str, words: Option<Words>) -> std::result::Result<Vec<String>, String> {
    let words: Vec<String> = match words {
        None => return Ok(Vec::new()),
        Some(Words::One(text)) => texts(Some(vec![Some(text)])).collect(),
        Some(Words::Many(list)) => texts(Some(list)).collect(),
    };
    if words.is_empty() { Err(format!("{name} has no words")) } else { Ok(words) }
}

/// Takes the word out of `not(word)`.
fn without_not(word: &str) -> Option<&str> {
    word.strip_prefix("not(")?.strip_suffix(')').map(str::trim)
}

/// Reads ages: `7 days` for more than that, `not(7 days)` for less, and `unused(7 days)` for a file nobody
/// used for that long. They are all one field, so that a version that doesn't know one leaves out the rule.
type Ages = (Option<Age>, Option<Age>, Option<Age>);

fn ages(value: Option<Value>) -> std::result::Result<Ages, String> {
    let list = match value {
        // Someone started a condition and left it empty. Without it the rule would take files of every age.
        Some(Value::Array(list)) if list.iter().all(Value::is_null) => return Err("older_than has no ages".into()),
        Some(Value::Array(list)) => list,
        one => one.into_iter().collect(),
    };
    let (mut older, mut newer, mut unused) = (None, None, None);
    for value in list {
        let text = value.as_str();
        if let Some(age) = text.and_then(without_not) {
            newer = condition(Some(age.into()))?;
        } else if let Some(age) = text.and_then(|text| text.strip_prefix("unused(")?.strip_suffix(')')) {
            unused = condition(Some(age.trim().into()))?;
        } else {
            older = condition(Some(value))?.or(older);
        }
    }
    Ok((older, newer, unused))
}

/// Splits words into those that someone wants and those in `not(…)`.
fn wanted_and_not(words: Vec<String>) -> (Vec<String>, Vec<String>) {
    let (not, wanted): (Vec<_>, Vec<_>) = words.into_iter().partition(|word| without_not(word).is_some());
    (wanted, not.iter().filter_map(|word| without_not(word)).map(str::to_owned).collect())
}

/// The conditions of a rule. If one can't be read the rule must not run, because it would take more files
/// than it should.
fn conditions(rule: &mut YamlRule) -> std::result::Result<Conditions, String> {
    let mut any = false;
    for word in rule.fit.take().unwrap_or_default().to_lowercase().split_whitespace() {
        match word {
            "any" => any = true,
            "all" | "tags" => {}
            // Read before this.
            "folders" => {}
            other => return Err(format!("unknown fit {other:?}. Write any or all")),
        }
    }
    let (older_than, newer_than, unused_for) = ages(rule.older_than.take())?;
    let (from, not_from) = wanted_and_not(condition_words("from", rule.from.take())?);
    let (text, not_text) = wanted_and_not(condition_words("text", rule.text.take())?);
    let (tags, not_tags) = wanted_and_not(condition_words("tag", rule.tag.take())?);
    let mostly = condition_words("mostly", rule.mostly.take())?.join(",");
    let mostly = Matcher::types(&mostly).map_err(|e| e.to_string())?;
    let has_type = condition_words("has_type", rule.has_type.take())?.join(",");
    let has_type = Matcher::types(&has_type).map_err(|e| e.to_string())?;
    let only_has = condition_words("only_has", rule.only_has.take())?.join(",");
    let only_has = Matcher::types(&only_has).map_err(|e| e.to_string())?;
    let has_no_type = condition_words("has_no_type", rule.has_no_type.take())?.join(",");
    let has_no_type = Matcher::types(&has_no_type).map_err(|e| e.to_string())?;
    Ok(Conditions {
        has_no_type: has_no_type.iter().map(Matcher::text).collect(),
        only_has: only_has.iter().map(Matcher::text).collect(),
        has_type: has_type.iter().map(Matcher::text).collect(),
        has_name: condition_words("has_name", rule.has_name.take())?,
        empty: rule.empty.take().unwrap_or_default(),
        mostly: mostly.iter().map(Matcher::text).collect(),
        tags,
        not_tags,
        any,
        older_than,
        newer_than,
        unused_for,
        larger_than: condition(rule.larger_than.take())?,
        smaller_than: condition(rule.smaller_than.take())?,
        from,
        not_from,
        text,
        not_text,
        extra_copy: rule.extra_copy.take().unwrap_or_default(),
    })
}

fn parse_yaml(text: &str) -> Result<Config> {
    let failed = |e: serde_saphyr::Error| Error::new("invalid_config", format!("failed to parse config: {e}"));
    let yaml: Option<YamlConfig> = serde_saphyr::from_str(text).map_err(failed)?;
    let yaml = yaml.unwrap_or(YamlConfig { top_rule_wins: None, rules: None, ignore: None });
    let mut config = Config::default();
    if has_unknown_fields(text) {
        config.warnings.push("Config has fields Sorta doesn't know. They are ignored and kept in the file".into());
    }

    let unknown = unknown_in_rules(text);
    let mut rules = Vec::new();
    for (n, mut rule) in yaml.rules.unwrap_or_default().into_iter().enumerate() {
        let trash = rule.trash.unwrap_or_default();
        // A misspelled condition must never send more files to the Trash.
        let misspelled = trash && unknown.as_ref().is_none_or(|unknown| unknown.get(n).copied().unwrap_or_default());
        let n = n + 1;
        if misspelled {
            config.warnings.push(format!("rule {n}: it is for the Trash and has a field Sorta doesn't know, skipping"));
            continue;
        }
        let folder = rule.folder.take().filter(|_| !trash).unwrap_or_default();
        let fit = rule.fit.as_deref().unwrap_or_default().to_lowercase();
        let folders = fit.split_whitespace().any(|word| word == "folders");
        let checked = conditions(&mut rule).and_then(|only_if| check_dates(&folder).map(|()| only_if));
        let only_if = match checked {
            Ok(only_if) => only_if,
            Err(e) => {
                config.warnings.push(format!("rule {n} ({folder:?}): {e}, skipping"));
                continue;
            }
        };
        let match_all = match rule.match_mode.unwrap_or_default().to_lowercase().as_str() {
            "all" => true,
            "any" | "" => false,
            other => {
                config.warnings.push(format!("rule {n}: unknown match {other:?}, using 'any'"));
                false
            }
        };
        let mut matchers = Vec::new();
        if rule.catch_all.unwrap_or_default() {
            matchers.push(Matcher::new(Pattern::CatchAll));
        }
        let (mut broken, mut broke_a_not) = (false, false);
        let not = |text: &String| text.starts_with('!');
        let written = texts(rule.keywords.clone()).chain(texts(rule.regex.clone())).filter(not).count();
        let keywords = texts(rule.keywords).map(|text| Matcher::parse(&text));
        let regexes = texts(rule.regex).map(|text| {
            let (negate, source) = match text.strip_prefix('!') {
                Some(rest) => (true, rest.trim()),
                None => (false, text.as_str()),
            };
            Ok(Matcher { pattern: Pattern::Regex(compile(source)?), negate })
        });
        for matcher in keywords.chain(regexes) {
            match matcher {
                Ok(matcher) => matchers.push(matcher),
                Err(e) => {
                    config.warnings.push(format!("rule {n}: {e}"));
                    broken = true;
                }
            }
        }
        if broken {
            broke_a_not = matchers.iter().filter(|matcher| matcher.negate).count() < written;
        }
        let mut words: Vec<_> = match match_all {
            true => matchers.into_iter().map(|matcher| vec![matcher]).collect(),
            false => vec![matchers],
        };
        words.retain(|words| !words.is_empty());
        // A rule can have only conditions, but losing a word must not make it take every file.
        // Nor when it loses one of the words that all have to fit, or one that keeps files out.
        let mut lost = broken && (trash || match_all || broke_a_not || words.is_empty());
        for list in rule.all_of.unwrap_or_default() {
            let list = condition_words("all_of", Some(list));
            let list = list.and_then(|list| list.iter().map(|text| Matcher::parse(text)).collect());
            match list {
                Ok(list) => words.push(list),
                Err(e) => {
                    config.warnings.push(format!("rule {n}: {e}"));
                    lost = true;
                }
            }
        }
        if lost || words.is_empty() && only_if.is_empty() {
            config.warnings.push(format!("rule {n} ({folder:?}): no valid matchers, skipping"));
            continue;
        }
        let pattern = rule.rename.filter(|text| !text.trim().is_empty()).and_then(|text| {
            let pattern = NamePattern::parse(&text);
            pattern.map_err(|e| config.warnings.push(format!("rule {n}: rename {text:?}: {e}"))).ok()
        });
        let stay = rule.stay.unwrap_or_default() && !trash;
        let replace = rule.replace.filter(|find| !find.is_empty()).map(|find| Replace {
            find,
            with: rule.replace_with.unwrap_or_default(),
            regex: rule.replace_regex.unwrap_or_default(),
        });
        let case = rule.case.map(|case| case.parse::<Case>()).transpose();
        let (case, replace) = match (case, replace.as_ref().map(Replace::finder).transpose()) {
            (Ok(case), Ok(_)) => (case, replace),
            (Err(e), _) | (_, Err(e)) => {
                config.warnings.push(format!("rule {n}: {e}, skipping"));
                continue;
            }
        };
        let names = Recipe { clean: rule.clean.unwrap_or_default(), replace, pattern, case, files: None };
        let tags = match condition_words("add_tag", rule.add_tag) {
            Ok(tags) => tags.into_iter().filter(|_| !trash).collect::<Vec<_>>(),
            Err(e) => {
                config.warnings.push(format!("rule {n}: {e}, skipping"));
                continue;
            }
        };
        let convert = rule.convert.filter(|format| !format.trim().is_empty() && !trash);
        let format = convert.as_deref().and_then(Format::parse);
        if convert.is_some() && format.is_none() {
            config.warnings.push(format!("rule {n}: it can only convert to jpg or png, skipping"));
            continue;
        }
        let untags = match condition_words("remove_tag", rule.remove_tag) {
            Ok(tags) => tags.into_iter().filter(|_| !trash).collect::<Vec<_>>(),
            Err(e) => {
                config.warnings.push(format!("rule {n}: {e}, skipping"));
                continue;
            }
        };
        let compress = rule.compress.unwrap_or_default();
        // A rule that was to pack files away must not do something else with them.
        if compress && (trash || stay || folders) {
            config.warnings.push(format!("rule {n}: it can only compress files into a folder's zip, skipping"));
            continue;
        }
        let folder = if stay { String::new() } else { folder };
        let subfolders = rule.subfolders.unwrap_or_default() && !folders;
        let priority = rule.priority.unwrap_or_default();
        let name = rule.name.map(|name| name.trim().to_owned()).filter(|name| !name.is_empty());
        let mut run = rule.run.filter(|command| !command.trim().is_empty());
        if trash && run.take().is_some() {
            config.warnings.push(format!("rule {n}: a rule for the Trash can't run a command"));
        }
        let copy_to = rule.copy_to.filter(|folder| !folder.trim().is_empty());
        // Without its copy a rule must not run, least of all one for the Trash.
        if let Some(Err(e)) = copy_to.as_deref().map(check_dates) {
            config.warnings.push(format!("rule {n}: {e}, skipping"));
            continue;
        }
        let mut also = Extras { convert: format, copy_to, run, tags, untags };
        let mut names = names;
        if compress {
            if also.run.take().is_some() {
                config.warnings.push(format!("rule {n}: a rule that compresses can't run a command"));
            }
            (also.convert, names) = (None, Recipe::default());
            also.tags.clear();
            also.untags.clear();
        }
        if stay && (also.copy_to.is_some() || also.run.is_some()) {
            config.warnings.push(format!("rule {n}: its files stay, so it doesn't copy or run anything"));
            (also.copy_to, also.run) = (None, None);
        }
        let off = priority < 0;
        let read = Rule { name, folder, trash, compress, stay, subfolders, folders, off, words, only_if, names, also };
        if let Some(problem) = read.folder_problem() {
            config.warnings.push(format!("rule {n}: {problem}, skipping"));
            continue;
        }
        rules.push((priority, read));
    }
    config.arrange(rules, yaml.top_rule_wins.unwrap_or_default());
    config.ignore = texts(yaml.ignore).collect();
    Ok(config)
}

fn texts(list: Option<Vec<Option<String>>>) -> impl Iterator<Item = String> {
    list.unwrap_or_default().into_iter().flatten().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

fn has_unknown_fields(text: &str) -> bool {
    let Ok(serde_json::Value::Object(top)) = serde_saphyr::from_str(text) else {
        return false;
    };
    top.keys().any(|key| ![TOP_RULE_WINS, "rules", "ignore"].contains(&key.as_str()))
        || unknown_in_rules(text).is_some_and(|rules| rules.contains(&true))
}

/// Which rules have a field that Sorta doesn't know, or nothing if the fields can't be told.
fn unknown_in_rules(text: &str) -> Option<Vec<bool>> {
    let unknown =
        |rule: &Value| rule.as_object().is_some_and(|rule| rule.keys().any(|key| !RULE_FIELDS.contains(&key.as_str())));
    let file: Value = serde_saphyr::from_str(text).ok()?;
    let rules = file.get("rules").and_then(Value::as_array);
    Some(rules.map(|rules| rules.iter().map(unknown).collect()).unwrap_or_default())
}

fn is_comment(line: &str) -> bool {
    line.trim().is_empty() || line.starts_with('#') || line.starts_with("//")
}

fn is_shorthand(text: &str) -> bool {
    let is_yaml = |line: &str| line.starts_with("rules:") || line.starts_with("ignore:");
    // JSON is YAML too, and can have `=` in a word.
    !text.trim_start().starts_with('{')
        && !text.lines().any(is_yaml)
        && text.lines().any(|line| !is_comment(line) && line.contains('='))
}

/// Reads `Documents = .pdf, invoice` and `!ignored`, with the meaning they had in v0.7.0:
/// the first matching line wins, `*` catches the rest, and every other word is a keyword.
fn parse_shorthand(text: &str) -> Config {
    let mut config = Config::default();
    for (n, line) in text.lines().enumerate().filter(|(_, line)| !is_comment(line)) {
        let n = n + 1;
        if let Some(pattern) = line.strip_prefix('!') {
            config.ignore.push(pattern.trim().to_owned());
            continue;
        }
        let Some((folder, words)) = line.split_once('=') else {
            config.warnings.push(format!("line {n} ignored: missing '='"));
            continue;
        };
        let folder = folder.trim();
        if folder.is_empty() {
            config.warnings.push(format!("line {n} ignored: empty folder name"));
            continue;
        }
        let rule = |words| Rule { folder: folder.to_owned(), words: vec![words], ..Rule::default() };
        let mut matchers = Vec::new();
        let mut parts = words.split(',');
        let words = std::iter::from_fn(|| {
            let mut word = parts.next()?.to_owned();
            // A regex can have commas, as in `regex(a{1,2})`. It ends with its bracket.
            while word.trim_start().starts_with("regex(") && !word.trim_end().ends_with(')') {
                let Some(more) = parts.next() else { break };
                word = format!("{word},{more}");
            }
            Some(word)
        });
        for word in words {
            let word = word.trim();
            if word.is_empty() {
                config.warnings.push(format!("line {n}: empty matcher in folder {folder:?}"));
            } else if word == "*" {
                config.rules.push(rule(vec![Matcher::new(Pattern::CatchAll)]));
            } else if word.starts_with("regex(") {
                match Matcher::parse(word) {
                    Ok(matcher) => matchers.push(matcher),
                    Err(e) => config.warnings.push(format!("line {n}: {e}")),
                }
            } else {
                matchers.push(Matcher::new(Pattern::Keyword(word.to_owned())));
            }
        }
        if !matchers.is_empty() {
            config.rules.push(rule(matchers));
        }
    }
    // The last `*` won.
    let (mut fallbacks, specific): (Vec<_>, Vec<_>) = config.rules.drain(..).partition(Rule::is_fallback);
    fallbacks.reverse();
    config.rules = specific.into_iter().chain(fallbacks).collect();
    config
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder<'a>(config: &'a Config, name: &str) -> &'a str {
        config.rule_for(name, |_| false).map_or("-", |i| &config.rules[i].folder)
    }

    #[test]
    fn letters_with_accents_fit_however_they_are_written() {
        let two = |text: &str| text.nfd().collect::<String>();
        for (word, name) in [("Zoë".to_owned(), two("Brief an ZOË.pdf")), (two("Zoë"), "Brief an Zoë.pdf".to_owned())]
        {
            let config = Config::parse(&format!("rules:\n  - {{folder: Post, keywords: ['{word}']}}\n")).unwrap();
            assert_eq!(folder(&config, &name), "Post", "{word} {name}");
        }
        let config = Config::parse("rules:\n  - {folder: Post, keywords: ['regex(^Zoë)']}\n").unwrap();
        assert_eq!(folder(&config, &two("Zoë.pdf")), "Post");
    }

    #[test]
    fn extras_are_written_and_read_again() {
        let text = "top_rule_wins: true\n\nrules:\n  - folder: Zips\n    keywords: [.zip]\n    \
                    run: \"say \\\"hi\\\"\\nsay: bye #1\"\n\n  - trash: true\n    keywords: [.dmg]\n    run: rm\n";
        let config = Config::parse(text).unwrap();
        assert_eq!(config.commands(), ["say \"hi\"\nsay: bye #1"]);
        assert_eq!(config.warnings.len(), 1, "{:?}", config.warnings);
        let again = Config::parse(&config.to_yaml()).unwrap();
        assert_eq!(again.rules[0].also, config.rules[0].also);
    }

    /// Rules could do that up to 0.12.0. One for the Trash may only have thrown away what it had unzipped.
    #[test]
    fn a_rule_that_unzipped_still_moves_but_trashes_nothing() {
        let text = "rules:\n  - {folder: Zips, keywords: [.zip], unzip: true}\n  - {trash: true, keywords: [.zip], unzip: true}\n";
        let config = Config::parse(text).unwrap();
        assert_eq!((config.rules.len(), folder(&config, "a.zip")), (1, "Zips"));
        assert!(!config.warnings.is_empty());
    }

    #[test]
    fn the_default_rules_work() {
        let config = Config::parse(DEFAULT).unwrap();
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
        assert_eq!(folder(&config, "Invoice.TXT"), "Documents");
        assert_eq!(folder(&config, "a.tar.gz"), "Archives");
        assert_eq!(folder(&config, "unknown.xyz"), "-");
        assert_eq!(config.to_yaml().lines().count(), DEFAULT.lines().count(), "written the way Sorta writes it");
    }

    #[test]
    fn files_from_before_keep_their_meaning() {
        let config = Config::parse(
            "rules:
  - {folder: Low, keywords: [.pdf]}
  - {folder: High, keywords: [tax], priority: 5}
  - {folder: Later, keywords: [.pdf]}
  - {folder: Rest, catch_all: true}
  - {folder: Never, keywords: [.pdf], priority: -1}",
        )
        .unwrap();
        assert_eq!(folder(&config, "tax.pdf"), "High");
        assert_eq!(folder(&config, "a.pdf"), "Later");
        assert_eq!(folder(&config, "a.txt"), "Rest");
    }

    /// How v0.9.1 chose a rule, given the rules in the order of the file.
    fn v0_9_1(rules: &[(i64, Rule)], name: &str) -> Option<String> {
        let lower = name.to_lowercase();
        let fits =
            rules.iter().enumerate().filter(|(_, (priority, rule))| *priority >= 0 && rule.matches(name, &lower));
        let winner = &fits.max_by_key(|(i, (priority, rule))| (*priority, !rule.is_fallback(), *i))?.1.1;
        (winner.trash || !winner.folder.is_empty()).then(|| winner.place().to_owned())
    }

    #[test]
    fn every_order_sorts_as_in_v0_9_1_and_after_saving() {
        let kinds = [
            "{folder: A, keywords: [tax]}",
            "{folder: B, keywords: [.pdf]}",
            "{folder: C, keywords: [tax, .pdf], match: all, priority: 2}",
            "{folder: D, catch_all: true}",
            "{folder: E, catch_all: true, priority: 1}",
            "{folder: F, keywords: [a], priority: -1}",
            "{folder: '', keywords: [none]}",
            "{trash: true, keywords: [a]}",
        ];
        for number in 0..kinds.len().pow(4) {
            let chosen = (0..4).map(|place| kinds[number / kinds.len().pow(place) % kinds.len()]);
            let lines: Vec<String> = chosen.map(|rule| format!("  - {rule}\n")).collect();
            let text = format!("rules:\n{}", lines.concat());
            let one = |line: &String| {
                let priority = line.split_once("priority: ").map(|(_, rest)| rest.trim_end().trim_end_matches('}'));
                let rule = Config::parse(&format!("rules:\n{line}")).unwrap().rules.remove(0);
                (priority.map_or(0, |priority| priority.parse().unwrap()), rule)
            };
            let rules: Vec<_> = lines.iter().map(one).collect();
            let config = Config::parse(&text).unwrap();
            let saved = Config::parse(&config.to_yaml()).unwrap();
            for name in ["tax.pdf", "tax.txt", "b.pdf", "a.x", "none", "z"] {
                let before = v0_9_1(&rules, name);
                for config in [&config, &saved] {
                    let now = config.rule_for(name, |_| true).map(|i| config.rules[i].place().to_owned());
                    assert_eq!(now, before, "{name} with\n{text}");
                }
            }
        }
    }

    #[test]
    fn the_top_rule_wins_and_rules_change_places() {
        let text = "top_rule_wins: true
rules:
  - {folder: First, keywords: [.pdf]}
  - {folder: Second, keywords: [.pdf, .txt]}
  - {folder: Urgent, keywords: [now], priority: 1}
  - {folder: Rest, catch_all: true}
  - {folder: Off, keywords: [.pdf], priority: -1}";
        let mut config = Config::parse(text).unwrap();
        assert!(config.warnings.is_empty() && !has_extras(text));
        let places =
            |config: &Config| config.rules.iter().map(|rule| rule.folder.clone()).collect::<Vec<_>>().join(" ");
        assert_eq!(places(&config), "Urgent First Second Off Rest");
        assert_eq!((folder(&config, "a.pdf"), config.movable()), ("First", 4));

        config.move_rule(2, 0);
        config.move_rule(0, 4);
        config.move_rule(4, 0);
        assert_eq!(places(&config), "Second Urgent First Off Rest", "nothing goes below the rest");
        config.add(rule("New", &[".pdf"]).unwrap());
        config.add(rule("Others", &["*"]).unwrap());
        assert_eq!(places(&config), "New Second Urgent First Off Others Rest");
        assert_eq!((folder(&config, "a.pdf"), folder(&config, "z")), ("New", "Others"));

        config.replace(0, rule("New", &["*"]).unwrap());
        assert_eq!(places(&config), "Second Urgent First Off New Others Rest");
        config.replace(4, rule("New", &["z"]).unwrap());
        assert_eq!((config.movable(), folder(&config, "z"), folder(&config, "y")), (5, "New", "Others"));
        assert_eq!(places(&Config::parse(&config.to_yaml()).unwrap()), places(&config));
    }

    #[test]
    fn a_rule_that_is_off_keeps_its_place() {
        let text = "top_rule_wins: true
rules:
  - {folder: Bills, keywords: [invoice]}
  - {folder: Papers, keywords: [.pdf]}
  - {folder: Rest, catch_all: true}";
        let mut config = Config::parse(text).unwrap();
        config.rules[0].off = true;
        config.rules[1].name = Some("Old: #1".into());
        assert_eq!(folder(&config, "invoice.pdf"), "Papers", "the next one that fits takes it");
        config.rules[1].off = true;
        assert_eq!(folder(&config, "invoice.pdf"), "Rest");
        config.rules[2].off = true;
        assert_eq!(folder(&config, "invoice.pdf"), "-");

        let mut again = Config::parse(&config.to_yaml()).unwrap();
        assert_eq!(format!("{:?}", again.rules), format!("{:?}", config.rules));
        again.move_rule(1, 0);
        for rule in &mut again.rules {
            rule.off = false;
        }
        assert_eq!(folder(&again, "invoice.pdf"), "Papers");
        assert!(!again.to_yaml().contains("priority"));
    }

    #[test]
    fn match_all_negation_and_regex() {
        let config = Config::parse(
            "rules:
  - {folder: Tax, keywords: [tax, 2025, .pdf, '!draft'], match: all}
  - {folder: Go, regex: ['\\.go$']}
  - {folder: Img, keywords: ['regex(^IMG_\\d+)']}",
        )
        .unwrap();
        assert_eq!(folder(&config, "Tax-2025.pdf"), "Tax");
        assert_eq!(folder(&config, "tax-2025-draft.pdf"), "-");
        assert_eq!(folder(&config, "main.go"), "Go");
        assert_eq!(folder(&config, "main.GO"), "-");
        assert_eq!(folder(&config, "IMG_12.x"), "Img");
    }

    #[test]
    fn every_list_of_words_has_to_fit() {
        let text = "top_rule_wins: true
rules:
  - {folder: Acme, all_of: [[.pdf, .docx], [invoice, bill], acme, '!draft']}
  - {folder: Old, keywords: [invoice, .pdf]}
  - {folder: Lost, keywords: [note], all_of: [['regex(']]}
  - {folder: Empty, keywords: [note], all_of: [[]]}";
        let config = Config::parse(text).unwrap();
        assert!(!has_extras(text));
        assert_eq!((config.rules.len(), config.warnings.len()), (2, 4), "{:?}", config.warnings);
        for (name, want) in [
            ("Acme invoice.pdf", "Acme"),
            ("BILL acme.docx", "Acme"),
            ("Acme invoice draft.pdf", "Old"),
            ("Acme invoice.txt", "Old"),
            ("Acme.pdf", "Old"),
            ("Acme note.txt", "-"),
        ] {
            assert_eq!(folder(&config, name), want, "{name}");
        }
        let why = |name: &str| config.rules[0].why_not(name).unwrap_or_default();
        assert_eq!(why("a.txt"), "another type of file");
        assert_eq!(why("a.pdf"), "no \u{201c}invoice\u{201d} or \u{201c}bill\u{201d} in its name");
        assert_eq!(why("bill.pdf"), "no \u{201c}acme\u{201d} in its name");
        assert_eq!(why("acme bill draft.pdf"), "\u{201c}draft\u{201d} is in its name");
        assert_eq!(why("acme bill.pdf"), "");
        assert_eq!(config.rules[1].words.len(), 1, "written with commas, either is enough");
    }

    #[test]
    fn types_have_names_only_when_all_are_there() {
        let read = |text: &str| -> Vec<String> { Matcher::types(text).unwrap().iter().map(Matcher::text).collect() };
        assert_eq!(read("pdf, .DOCX, *.md, .pdf"), [".pdf", ".docx", ".md"]);
        let images = read("Images");
        assert!(images.len() == 10 && images == read("image"));
        assert_eq!(name_types(&read(".psd, images, .pdf")), ["Images", ".psd", ".pdf"]);
        assert_eq!(name_types(&images[1..]), images[1..]);
        assert_eq!(name_types(&[".PNG".to_owned()]), [".PNG"]);
        assert!(Matcher::types("invoice march").is_err() && Matcher::types("!.pdf").is_err());
    }

    #[test]
    fn commas_in_a_regular_expression_stay() {
        let split = |text| split_words(text).collect::<Vec<_>>();
        assert_eq!(split("a, regex(^x{1,2}(y)), !regex(b,c) ,, d"), ["a", "regex(^x{1,2}(y))", "!regex(b,c)", "d"]);
        assert_eq!(split("regex(a, b"), ["regex(a", "b"]);
        assert_eq!(split(" beach (1, x"), ["beach (1", "x"]);
    }

    #[test]
    fn a_broken_rule_is_a_warning_and_a_broken_file_is_an_error() {
        let config = Config::parse(
            "color: red
rules:
  - {folder: A, keywords: ['regex(']}
  - {folder: B, keywords: [b], match: some, rename: '{nam}'}",
        )
        .unwrap();
        assert_eq!(config.rules.len(), 1);
        assert_eq!(config.warnings.len(), 5, "{:?}", config.warnings);

        for bad in ["rules: [", "rules: 3"] {
            assert_eq!(Config::parse(bad).unwrap_err().code, "invalid_config", "{bad:?}");
        }
    }

    #[test]
    fn conditions_are_read_and_a_mistake_never_widens_a_rule() {
        let config = Config::parse(
            "top_rule_wins: true
rules:
  - {trash: true, keywords: [.dmg], older_than: 30 days}
  - {folder: 'Archive/{year}-{month}', keywords: [Screenshot], older_than: 1 month}
  - {folder: Bank, from: bank.com, text: [account statement, IBAN]}
  - {folder: Big, larger_than: 1.5 GB, smaller_than: 2 TB, catch_all: true}",
        )
        .unwrap();
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
        assert_eq!(config.rules[0].place(), "Trash");
        assert_eq!(config.rules[2].only_if.from, ["bank.com"]);
        let said: Vec<_> = config.rules.iter().flat_map(|rule| rule.only_if.describe()).collect();
        assert_eq!(said[0], "older than 30 days");
        assert_eq!(said[3], "with “account statement” or “IBAN” in the text");
        let text = config.to_yaml();
        assert_eq!(format!("{:?}", Config::parse(&text).unwrap().rules), format!("{:?}", config.rules), "{text}");

        // The conditions decide, and the next rule gets a file that they turn away.
        let wins = |name: &str, yes: bool| config.rule_for(name, |_| yes);
        assert_eq!((wins("a.dmg", true), wins("a.dmg", false)), (Some(0), None));

        for bad in [
            "{trash: true, keywords: [.dmg], older_then: 30 days}",
            "{trash: true, keywords: [.dmg], older_than: soon}",
            "{trash: true, keywords: [.dmg, 'regex(']}",
            "{trash: true}",
            "{folder: A, keywords: [a], larger_than: 100}",
            "{folder: A, keywords: [a], from: []}",
            "{folder: A, keywords: ['regex('], older_than: 3}",
            "{folder: 'A/{yaer}', keywords: [a]}",
        ] {
            let config = Config::parse(&format!("rules:\n  - {bad}\n  - {{folder: B, keywords: [b]}}")).unwrap();
            assert_eq!(config.rules.len(), 1, "{bad}");
            assert!(config.warnings.iter().any(|warning| warning.contains("skipping")), "{bad}");
        }
    }

    #[test]
    fn empty_yaml_values_are_treated_as_missing() {
        let config = Config::parse("rules:\n  - folder: A\n    keywords: [a, ~]\n    regex:\nignore:\n").unwrap();
        assert_eq!(folder(&config, "a"), "A");
    }

    fn rule(folder: &str, words: &[&str]) -> Result<Rule> {
        Rule { folder: folder.into(), words: vec![Matcher::list(&words.join(","))?], ..Rule::default() }.checked()
    }

    #[test]
    fn written_rules_read_back_the_same() {
        let mut config = Config::parse(
            "rules:
  - {folder: 'Q: a', keywords: [.pdf, 'yes', '1.5', 'a, b', '!draft', 'regex(^\\d+ \"x\")', .7z, '']}
  - {folder: Ünï, regex: ['a$'], match: all, priority: 3}
  - {folder: Bills, keywords: [invoice], clean: true, rename: '{year}-{month} {name}'}
  - {folder: Acme, keywords: [.pdf, .docx], all_of: [[invoice, bill], acme, ['!draft']]}
  - {folder: Tax, keywords: [tax, .pdf, '!draft'], match: all}
  - {folder: Rest, catch_all: true}
ignore: ['*.tmp', '#x']",
        )
        .unwrap();
        config.rules.push(rule("New/Sub", &[" word ", "", ".md"]).unwrap());
        let text = config.to_yaml();
        let again = Config::parse(&text).unwrap();
        assert_eq!(
            format!("{:?}{:?}", config.rules, config.ignore),
            format!("{:?}{:?}", again.rules, again.ignore),
            "{text}"
        );
        assert!(!has_extras(DEFAULT) && has_extras("A = b") && has_extras("# hi\nrules: []"));
        assert!(rule("../x", &["a"]).is_err() && rule("x", &[" "]).is_err() && rule("x/{name}", &["a"]).is_err());
    }

    #[test]
    fn v0_7_0_files_keep_their_meaning() {
        let config = Config::parse(
            "# comment
// comment
Documents=.pdf, invoice
Pictures = .png, regex(^IMG_)
Late = .pdf
Others = *
!node_modules
nonsense
",
        )
        .unwrap();
        assert_eq!(folder(&config, "a.PDF"), "Documents", "the first line wins");
        assert_eq!(folder(&config, "a.pdf.bak"), "Documents", "words match anywhere");
        assert_eq!(folder(&config, "IMG_1"), "Pictures");
        assert_eq!(folder(&config, "zzz"), "Others");
        assert_eq!(config.ignore, ["node_modules"]);
        assert_eq!(config.warnings.len(), 1);
    }

    #[test]
    fn saving_keeps_the_tags_a_rule_removes() {
        let config = Config::parse("rules:\n  - {stay: true, keywords: [.pdf], remove_tag: [Red]}").unwrap();
        let again = Config::parse(&config.to_yaml()).unwrap();
        assert_eq!(again.rules[0].also.untags, ["Red"]);
    }

    #[test]
    fn a_rule_that_lost_a_word_never_takes_more_files() {
        for rule in [
            "{folder: A, keywords: [.pdf, 'regex(('], match: all}",
            "{folder: A, keywords: [.pdf, '!regex((']}",
            "{folder: A, keywords: [.pdf], regex: ['!(']}",
        ] {
            let config = Config::parse(&format!("rules:\n  - {rule}")).unwrap();
            assert!(config.rules.is_empty(), "{rule}");
        }
        // Losing one of several words that are each enough only takes fewer.
        let config = Config::parse("rules:\n  - {folder: A, keywords: [.pdf, 'regex((']}").unwrap();
        assert_eq!(config.rules.len(), 1);
    }

    #[test]
    fn a_trash_rule_is_skipped_when_its_fields_cannot_be_checked() {
        let config = Config::parse("rules:\n  - {trash: true, keywords: [.pdf], 1: x}").unwrap();
        assert!(config.rules.is_empty(), "{:?}", config.rules);
    }

    #[test]
    fn an_empty_list_of_ages_does_not_send_every_age_to_the_trash() {
        let config = Config::parse("rules:\n  - {trash: true, keywords: [.pdf], older_than: []}").unwrap();
        assert!(config.rules.is_empty(), "{:?}", config.rules);
    }

    #[test]
    fn an_old_style_line_keeps_a_regex_with_a_comma_whole() {
        let config = Config::parse("Docs = regex(^a{1,2}b), note").unwrap();
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
        assert_eq!(config.rules[0].words[0].len(), 2);
    }

    #[test]
    fn rules_written_as_json_are_not_taken_for_the_old_style() {
        let config = Config::parse(r#"{"rules": [{"folder": "Sums", "keywords": ["a=b"]}]}"#).unwrap();
        assert_eq!(config.rules.len(), 1, "{:?}", config.warnings);
        assert_eq!(config.rules[0].folder, "Sums");
    }
}
