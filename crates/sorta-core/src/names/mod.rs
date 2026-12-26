//! New names for files: tidied, by pattern, with text replaced, or in one letter case.

mod clean;
mod dates;
pub(crate) mod details;
mod found;
mod pattern;
mod places;

use crate::t;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use jiff::Timestamp;
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use regex::{NoExpand, Regex};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

pub(crate) use self::clean::{copy_marks, drops_a_version, without_copy_mark};
pub use self::details::FileType;
pub use self::pattern::{Block, Pattern};

use self::details::{Cache, Details, Text};
use self::pattern::Part;
use crate::case::Case;
use crate::scan::FoundFile;
use crate::sorta::Job;
use crate::{Error, Result, paths};

/// Text to look for in names, and what to put there.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Replace {
    pub find: String,
    pub with: String,
    /// `find` is a regular expression, and `with` may use `$1`. Otherwise capitals make no difference.
    pub regex: bool,
}

impl Replace {
    /// What to look for, or `None` when that is nothing.
    pub fn finder(&self) -> Result<Option<Finder>> {
        if self.find.is_empty() {
            return Ok(None);
        }
        // A Mac and some zip files write `ë` as two characters, which look the same.
        let (one, two) = (self.find.nfc().collect::<String>(), self.find.nfd().collect::<String>());
        let source = match self.regex {
            true => self.find.clone(),
            false if one == two => format!("(?i){}", regex::escape(&one)),
            false => format!("(?i)(?:{}|{})", regex::escape(&one), regex::escape(&two)),
        };
        Regex::new(&source).map(|regex| Some(Finder(regex))).map_err(|e| {
            let why = e.to_string();
            let why = why.lines().last().unwrap_or_default().trim_start_matches("error: ");
            Error::new(
                "invalid_regex",
                t!(
                    "{text} is not a valid regular expression: {reason}",
                    text = format!("{:?}", self.find),
                    reason = why
                ),
            )
        })
    }
}

/// Finds the text of a [`Replace`] in names.
#[derive(Debug, Clone)]
pub struct Finder(Regex);

impl Finder {
    /// Where the text is in a file name. The ending of the name is never searched.
    pub fn find(&self, name: &str) -> Vec<Range<usize>> {
        let name = split(name).0;
        // A match that stops before an accent is only half of a letter.
        let whole = |range: &Range<usize>| !name[range.end..].starts_with(is_combining_mark);
        self.0.find_iter(name).map(|found| found.range()).filter(|range| !range.is_empty() && whole(range)).collect()
    }
}

/// How to rename files. The steps happen in the order of the fields, and none of them changes the
/// ending of a file, such as `.pdf`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recipe {
    /// Only these files.
    pub files: Option<FileType>,
    /// Remove leftovers such as `(1)`, `copy` and `final_v3`, and write dates one way.
    pub clean: bool,
    pub replace: Option<Replace>,
    pub pattern: Option<Pattern>,
    pub case: Option<Case>,
}

impl Recipe {
    /// Whether a name takes something from the text of the file.
    pub(crate) fn needs_text(&self) -> bool {
        self.pattern.as_ref().is_some_and(|pattern| pattern.blocks().any(Block::needs_text))
    }

    pub fn changes_nothing(&self) -> bool {
        !self.clean && self.replace.is_none() && self.pattern.is_none() && self.case.is_none()
    }
}

/// Splits a file name into the part that may change and its ending, as in `photos` and `.tar.gz`.
///
/// `Screenshot at 09.14` has no ending.
pub fn split(name: &str) -> (&str, &str) {
    let Some(dot) = name.rfind('.').filter(|dot| *dot > 0) else { return (name, "") };
    let ending = &name[dot + 1..];
    let plain = (1..=12).contains(&ending.len()) && ending.bytes().all(|b| b.is_ascii_alphanumeric());
    // Parts of a split archive end in `.001`.
    if !plain || (ending.bytes().all(|b| b.is_ascii_digit()) && ending.len() != 3) {
        return (name, "");
    }
    let start = name[..dot].len() - if name[..dot].to_lowercase().ends_with(".tar") { 4 } else { 0 };
    if start == 0 { name.split_at(dot) } else { name.split_at(start) }
}

/// How much of a name's room this takes. Linux counts bytes, and the others count UTF-16.
fn room_for(text: &str) -> usize {
    if cfg!(any(windows, target_os = "macos")) { text.encode_utf16().count() } else { text.len() }
}

const LONGEST: usize = 255;

fn fits_disk(name: &str) -> bool {
    room_for(name) <= LONGEST
}

/// The start of a name that leaves room for `ending`.
pub(crate) fn shortened<'a>(stem: &'a str, ending: &str) -> &'a str {
    let mut stem = stem;
    while !stem.is_empty() && room_for(stem) + room_for(ending) > LONGEST {
        stem = stem[..stem.len() - stem.chars().next_back().map_or(0, char::len_utf8)].trim_end();
    }
    stem
}

/// Why a file can't have this name.
fn problem(name: &str) -> Option<&'static str> {
    if split(name).0.trim().is_empty() {
        Some(t!("nothing would be left of its name"))
    } else if name.starts_with('.') {
        Some(t!("a name that starts with a dot would hide it"))
    } else if !fits_disk(name) {
        Some(t!("its new name would be too long"))
    } else if name.contains('/') || name.contains(char::is_control) || paths::validate(name).is_err() {
        Some(t!("its new name has something in it that names can't have"))
    } else {
        None
    }
}

/// Whether the new name brings in a character that Windows doesn't allow and the old one didn't have.
fn adds_odd_characters(old: &str, new: &str) -> bool {
    ['<', '>', ':', '"', '|', '?', '*', '\\'].iter().any(|c| new.contains(*c) && !old.contains(*c))
}

/// A file to name, and the folder it will be in.
pub(crate) struct Wish<'a> {
    pub file: &'a FoundFile,
    pub folder: Option<&'a str>,
}

/// The new name of a file, or why it can't have one.
pub(crate) type Named = std::result::Result<String, String>;

/// Names files that follow the same recipe. `typed` has names that someone wrote themselves, by path.
/// Files that the recipe isn't for get `None`.
pub(crate) fn name_files(
    root: &Path,
    recipe: &Recipe,
    wishes: &[Wish],
    typed: &BTreeMap<String, String>,
    cache: &Cache,
    job: &Job,
) -> Result<Vec<Option<Named>>> {
    let mut names: Vec<Option<Named>> = vec![None; wishes.len()];
    let mut folders: BTreeMap<Option<&str>, Vec<usize>> = BTreeMap::new();
    for (i, wish) in wishes.iter().enumerate() {
        let old = paths::name(&wish.file.rel);
        if let Some(new) = typed.get(&wish.file.rel) {
            names[i] = Some(problem(new).map_or_else(|| Ok(new.clone()), |why| Err(why.to_owned())));
        } else if recipe.files.is_none_or(|files| files.includes(old)) {
            folders.entry(wish.folder).or_default().push(i);
        }
    }
    let maker = Maker::new(recipe)?;
    for (folder, members) in folders {
        job.check()?;
        let group: Vec<&Wish> = members.iter().map(|i| &wishes[*i]).collect();
        let chosen = wishes.iter().zip(&names).filter(|(wish, _)| wish.folder == folder);
        let chosen = chosen.filter_map(|(_, name)| Some(paths::collision_key(name.as_ref()?.as_ref().ok()?)));
        let made = match &recipe.pattern {
            Some(pattern) => maker.by_pattern(pattern, root, folder, &group, chosen.collect(), cache, job)?,
            None => group.iter().map(|wish| Ok(maker.without_pattern(wish.file))).collect(),
        };
        for (i, name) in members.into_iter().zip(made) {
            names[i] = Some(name.and_then(|name| match problem(&name) {
                Some(why) if name != paths::name(&wishes[i].file.rel) => Err(why.to_owned()),
                // Linux and Macs allow these, and then the file can't go to Windows, a USB stick or a cloud folder.
                _ if adds_odd_characters(paths::name(&wishes[i].file.rel), &name) => {
                    Err(t!("its new name has something in it that names can't have").to_owned())
                }
                _ => Ok(name),
            }));
        }
    }
    Ok(names)
}

/// When a file is from.
#[derive(Clone, Copy)]
struct When {
    date: Date,
    time: Option<Time>,
}

impl From<DateTime> for When {
    fn from(at: DateTime) -> Self {
        When { date: at.date(), time: Some(at.time()) }
    }
}

/// What the camera says, or a date in the name, or when a PDF was made, or when the file last changed.
fn when(stem: &str, details: &Details, file: &FoundFile) -> When {
    if let Some(taken) = details.taken {
        return taken.into();
    }
    if let Some(written) = dates::find(stem).into_iter().next() {
        return When { date: written.date, time: written.time };
    }
    if let Some(created) = details.created {
        return created.into();
    }
    let changed = Timestamp::from_nanosecond(i128::from(file.fingerprint.mod_time)).unwrap_or_default();
    changed.to_zoned(TimeZone::system()).datetime().into()
}

/// The date of a time in nanoseconds since the Unix epoch.
pub(crate) fn date_of_time(nanoseconds: i64) -> Date {
    let time = Timestamp::from_nanosecond(i128::from(nanoseconds)).unwrap_or_default();
    time.to_zoned(TimeZone::system()).date()
}

/// A file's name and its ending. A folder has no ending, so all of it is its name.
pub(crate) fn stem_and_ending(file: &FoundFile) -> (&str, &str) {
    let name = paths::name(&file.rel);
    if file.folder.is_some() { (name, "") } else { split(name) }
}

/// The date that each file is from.
pub(crate) fn dates_of(files: &[&FoundFile], cache: &Cache, job: &Job) -> Result<Vec<Date>> {
    let details = cache.read(files, job)?;
    let date =
        |(file, details): (&&FoundFile, Arc<Details>)| when(split(paths::name(&file.rel)).0, &details, file).date;
    Ok(files.iter().zip(details).map(date).collect())
}

struct Maker<'a> {
    recipe: &'a Recipe,
    find: Option<Finder>,
}

/// A file while its name is being made.
struct Item<'a> {
    stem: &'a str,
    ending: &'a str,
    when: When,
    details: Arc<Details>,
    /// Only read if the pattern asks for it.
    text: Arc<Text>,
    folder: String,
    /// What `{name}` stands for.
    name: String,
    /// The number it already has.
    number: Option<usize>,
}

impl<'a> Maker<'a> {
    fn new(recipe: &'a Recipe) -> Result<Self> {
        let find = recipe.replace.as_ref().map(Replace::finder).transpose()?.flatten();
        Ok(Maker { recipe, find })
    }

    fn tidy(&self, stem: &str) -> String {
        let mut stem = if self.recipe.clean { clean::clean(stem) } else { stem.to_owned() };
        if let (Some(Finder(find)), Some(replace)) = (&self.find, &self.recipe.replace) {
            stem = match replace.regex {
                true => find.replace_all(&stem, replace.with.as_str()),
                false => find.replace_all(&stem, NoExpand(&replace.with)),
            }
            .into_owned();
        }
        stem
    }

    fn cased(&self, stem: String) -> String {
        self.recipe.case.map_or_else(|| stem.clone(), |case| case.apply(&stem))
    }

    fn without_pattern(&self, old: &FoundFile) -> String {
        let (stem, ending) = stem_and_ending(old);
        self.cased(self.tidy(stem)) + ending
    }

    /// `taken` has the names that other files in this folder will have.
    #[allow(clippy::too_many_arguments)]
    fn by_pattern(
        &self,
        pattern: &Pattern,
        root: &Path,
        folder: Option<&str>,
        group: &[&Wish],
        mut taken: HashSet<String>,
        cache: &Cache,
        job: &Job,
    ) -> Result<Vec<Named>> {
        let needs_details = pattern
            .blocks()
            .any(|block| !matches!(block, Block::Name | Block::Number | Block::Folder) && !block.needs_text());
        let details = if needs_details {
            cache.read(&group.iter().map(|wish| wish.file).collect::<Vec<_>>(), job)?
        } else {
            vec![Arc::default(); group.len()]
        };
        let texts = if pattern.blocks().any(Block::needs_text) {
            job.each("text", group, |wish| cache.text(wish.file))?
        } else {
            vec![Arc::default(); group.len()]
        };
        let in_folder = folder.map(|folder| paths::name(folder).to_owned());
        let in_folder =
            in_folder.or_else(|| Some(root.file_name()?.to_string_lossy().into_owned())).unwrap_or_default();
        // Names lose the spaces at their ends, so with those the pattern wouldn't know its own names again.
        let in_folder = in_folder.trim().to_owned();
        let shape = Shape { pattern, loose: self.recipe.case.is_some_and(Case::joins_words), files: group.len() };
        let mut items: Vec<Item> = group
            .iter()
            .zip(details.into_iter().zip(texts))
            .map(|(wish, (details, text))| {
                let (stem, ending) = stem_and_ending(wish.file);
                let when = when(stem, &details, wish.file);
                let (folder, name) = (in_folder.clone(), String::new());
                Item { stem, ending, when, details, text, folder, name, number: None }
            })
            .collect();
        for item in &mut items {
            // A name that the pattern already made must not get the same date twice.
            let captured = |regex: Regex| {
                let found = regex.captures(item.stem)?;
                let number = found.name("number").and_then(|number| number.as_str().parse().ok());
                Some((found.name("name").map(|name| name.as_str()), number))
            };
            let nameless = || Some((Some(""), captured(shape.nameless(item)?)?.1));
            let fits = shape.strict(item).and_then(captured).or_else(nameless);
            let (name, number) = fits.unwrap_or_default();
            item.number = number;
            let name = without_date(&self.tidy(name.unwrap_or(item.stem)), item.when, pattern);
            // `{date}_{name}` for `_draft` would be `2026-12-22__draft`, and something else the next time.
            let bare = name.trim_matches(is_separator);
            item.name = if bare.is_empty() { name.trim().to_owned() } else { bare.to_owned() };
        }

        // Names in the folder that will still be there, and the highest number among them.
        let leaving: HashSet<String> = group
            .iter()
            .filter(|wish| paths::parent(&wish.file.rel) == folder)
            .map(|wish| paths::collision_key(paths::name(&wish.file.rel)))
            .collect();
        let mut last = items.iter().filter_map(|item| item.number).max().unwrap_or(0);
        let others = shape.any();
        for entry in std::fs::read_dir(folder.map_or(root.to_owned(), |folder| root.join(folder))).into_iter().flatten()
        {
            let Ok(entry) = entry else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            let key = paths::collision_key(&name);
            if leaving.contains(&key) {
                continue;
            }
            taken.insert(key);
            let number =
                others.as_ref().and_then(|regex| regex.captures(split(&name).0)?.name("number")?.as_str().parse().ok());
            last = last.max(number.unwrap_or(0));
        }

        let mut names: Vec<Option<Named>> = vec![None; items.len()];
        let numbered = pattern.has(Block::Number);
        let suffix = self.recipe.case.map_or(" ", Case::separator);
        let full = |item: &Item, number: usize| compose(pattern, item, number).map(|stem| self.cased(stem));
        // Files that already have such a name keep it, whatever arrives next to them.
        for (i, item) in items.iter().enumerate() {
            if numbered && item.number.is_none() {
                continue;
            }
            let Ok(stem) = full(item, item.number.unwrap_or(0)) else { continue };
            let extra = item.stem.strip_prefix(&stem).and_then(|rest| rest.strip_prefix(suffix));
            let settled = item.stem == stem || extra.is_some_and(|n| n.parse::<u16>().is_ok_and(|n| n > 1));
            if settled && taken.insert(paths::collision_key(&format!("{}{}", item.stem, item.ending))) {
                names[i] = Some(Ok(format!("{}{}", item.stem, item.ending)));
            }
        }

        let by_date = pattern.blocks().any(Block::is_date);
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by_cached_key(|i| {
            let at = by_date.then(|| (items[*i].when.date, items[*i].when.time));
            // `beach.jpg` comes before `beach (1).jpg`.
            let folder = paths::parent(&group[*i].file.rel).map(natural);
            (at, folder, natural(items[*i].stem), items[*i].ending)
        });
        // The photo and the video of one moment have the same name, and keep having the same one.
        let mut numbers: HashMap<(Option<&str>, &str), usize> = HashMap::new();
        let mut suffixes: HashMap<String, usize> = HashMap::new();
        for i in order {
            if names[i].is_some() {
                continue;
            }
            let item = &items[i];
            let pair = (paths::parent(&group[i].file.rel), item.stem);
            let mut number = item.number.or_else(|| numbers.get(&pair).copied()).unwrap_or(last + 1);
            let named = loop {
                let stem = match full(item, number) {
                    Ok(stem) => stem,
                    Err(missing) => break Err(missing),
                };
                // Words from inside a file can be more than a name has room for.
                let mut name = format!("{}{}", shortened(&stem, item.ending), item.ending);
                if !numbered && !taken.insert(paths::collision_key(&name)) {
                    // Going on from the last one keeps this quick for thousands of files.
                    let n = suffixes.entry(paths::collision_key(&name)).or_insert(1);
                    while *n == 1 || !taken.insert(paths::collision_key(&name)) {
                        *n += 1;
                        let end = format!("{suffix}{n}{}", item.ending);
                        name = format!("{}{end}", shortened(&stem, &end));
                    }
                }
                if !numbered || taken.insert(paths::collision_key(&name)) {
                    break Ok(name);
                }
                number = number.max(last) + 1;
            };
            if named.is_ok() && numbered {
                last = last.max(number);
                numbers.insert(pair, number);
            }
            names[i] = Some(named);
        }
        Ok(names.into_iter().flatten().collect())
    }
}

/// The text of a block. The error says what the file doesn't have.
fn value(block: Block, item: &Item, labels: &[String]) -> std::result::Result<String, &'static str> {
    let (when, details) = (&item.when, &item.details);
    let have = |text: &Option<String>, missing| text.clone().ok_or(missing);
    let place = |part: fn(&places::Place) -> &String| {
        details
            .place
            .as_ref()
            .map(part)
            .filter(|text| !text.is_empty())
            .cloned()
            .ok_or(t!("it doesn't say where it was taken"))
    };
    Ok(match block {
        Block::Name => item.name.clone(),
        Block::Number => String::new(),
        Block::Date => when.date.to_string(),
        Block::Time => when.time.ok_or(t!("it has a date but no time"))?.strftime("%H.%M").to_string(),
        Block::Year => details.year.unwrap_or(when.date.year()).to_string(),
        Block::Month => format!("{:02}", when.date.month()),
        Block::Day => format!("{:02}", when.date.day()),
        Block::Folder => item.folder.clone(),
        Block::Place => place(|place| &place.town)?,
        Block::Region => place(|place| &place.region)?,
        Block::Country => place(|place| &place.country)?,
        Block::Camera => have(&details.camera, t!("it doesn't say which camera took it"))?,
        Block::Artist => have(&details.artist, t!("it doesn't say who the artist is"))?,
        Block::Album => have(&details.album, t!("it doesn't say which album it is from"))?,
        Block::Title => have(&details.title, t!("it has no title inside"))?,
        Block::Track => format!("{:02}", details.track.ok_or(t!("it has no track number"))?),
        Block::Author => have(&details.author, t!("it doesn't say who wrote it"))?,
        Block::FoundDate => found::date(&item.text.written).ok_or(t!("no date was found in it"))?,
        Block::After(label) => labels
            .get(usize::from(label))
            .and_then(|label| found::after(&item.text.written, label))
            .and_then(|value| details::tidy(&value))
            .ok_or(t!("the words before the value weren't found in it"))?,
    })
}

/// What the value of a block looks like, if that is always digits.
fn digits(block: Block) -> Option<&'static str> {
    match block {
        Block::Date | Block::FoundDate => Some(r"\d{4}-\d\d-\d\d"),
        Block::Time => Some(r"\d\d\.\d\d"),
        Block::Year => Some(r"\d{4}"),
        Block::Month | Block::Day => Some(r"\d\d"),
        Block::Track => Some(r"\d{2,3}"),
        _ => None,
    }
}

/// The block that a file uses out of `{place|name}`, with its text.
fn first_value(blocks: &[Block], item: &Item, labels: &[String]) -> std::result::Result<(Block, String), &'static str> {
    let mut missing = t!("it has no name");
    for block in blocks {
        match value(*block, item, labels) {
            Ok(text) if !text.is_empty() || blocks.len() == 1 => return Ok((*block, text)),
            Ok(_) => {}
            Err(why) => missing = why,
        }
    }
    Err(missing)
}

fn compose(pattern: &Pattern, item: &Item, number: usize) -> Named {
    if item.text.failed {
        return Err(t!("couldn't read the text").into());
    }
    let mut stem = String::new();
    let mut any_empty = false;
    for part in &pattern.parts {
        match part {
            Part::Text(text) => stem += text,
            Part::Number(digits) => stem += &format!("{number:0digits$}"),
            Part::Blocks(blocks) => {
                let (_, text) = first_value(blocks, item, &pattern.labels)?;
                any_empty |= text.is_empty();
                stem += &text;
            }
        }
    }
    // `{date} - {name}` must not end in a dash when nothing is left of the name.
    let stem = if any_empty { stem.trim_matches(is_separator).replace("  ", " ") } else { stem };
    Ok(stem.trim().to_owned())
}

fn is_separator(c: char) -> bool {
    matches!(c, ' ' | '-' | '_')
}

/// Takes the date out of a name when the pattern writes it anyway.
fn without_date(name: &str, when: When, pattern: &Pattern) -> String {
    let all = [Block::Year, Block::Month, Block::Day];
    if !pattern.has(Block::Date) && !all.iter().all(|block| pattern.has(*block)) {
        return name.to_owned();
    }
    let same = |written: &dates::Written| written.date == when.date;
    let Some(written) = dates::find(name).into_iter().find(same) else { return name.to_owned() };
    let time = written.time.filter(|time| !(pattern.has(Block::Time) && when.time == Some(*time)));
    let format = if written.has_seconds { "%H.%M.%S" } else { "%H.%M" };
    let time = time.map(|time| time.strftime(format).to_string()).unwrap_or_default();
    let (before, after) = (&name[..written.range.start], &name[written.range.end..]);
    let after = if time.is_empty() && (before.is_empty() || before.ends_with(is_separator)) {
        after.trim_start_matches(is_separator)
    } else {
        after
    };
    let rest = format!("{before}{time}{after}");
    let rest = if before.is_empty() { rest.trim_start_matches(is_separator) } else { &rest };
    if after.is_empty() { rest.trim_end_matches(is_separator).to_owned() } else { rest.to_owned() }
}

/// Recognises names that a pattern already made.
struct Shape<'a> {
    pattern: &'a Pattern,
    /// Whether words run together, as in `myFile`.
    loose: bool,
    files: usize,
}

impl Shape<'_> {
    fn text(&self, text: &str) -> String {
        let between = if self.loose { "[-_ ]*" } else { "[-_ ]+" };
        let mut out = String::new();
        for c in text.chars() {
            if !is_separator(c) {
                out += &regex::escape(&c.to_string());
            } else if !out.ends_with(between) {
                out += between;
            }
        }
        out
    }

    fn regex(&self, mut block: impl FnMut(&[Block]) -> Option<String>) -> Option<Regex> {
        let mut source = String::from("(?i)^");
        let mut has_number = false;
        for part in &self.pattern.parts {
            source += &match part {
                Part::Text(text) => self.text(text),
                Part::Number(_) if has_number => r"\d+".to_owned(),
                Part::Number(digits) => {
                    has_number = true;
                    // `Invoice 2026` has a year and not a number, unless there are that many files.
                    let most = self.files.to_string().len().max(*digits);
                    format!(r"(?<number>\d{{{digits},{most}}})")
                }
                Part::Blocks(blocks) => block(blocks)?,
            };
        }
        Regex::new(&(source + "$")).ok()
    }

    /// Matches only this file's own details.
    fn strict(&self, item: &Item) -> Option<Regex> {
        let mut has_name = false;
        self.regex(|blocks| {
            // The name isn't known yet, and a file always has one.
            let known = blocks
                .iter()
                .take_while(|block| **block != Block::Name)
                .find_map(|block| value(*block, item, &self.pattern.labels).ok().filter(|text| !text.is_empty()));
            if let Some(text) = known {
                return Some(self.text(&text));
            }
            if !blocks.contains(&Block::Name) {
                return None;
            }
            let first = !std::mem::replace(&mut has_name, true);
            Some(if first { "(?<name>.+?)" } else { ".+?" }.to_owned())
        })
    }

    /// Matches what the pattern makes of a file with nothing left of its name, such as `2026-12-22_01` from
    /// `{date}_{number}_{name}`. Only a pattern with something else that tells can know that.
    fn nameless(&self, item: &Item) -> Option<Regex> {
        let mut tells = self
            .pattern
            .parts
            .iter()
            .any(|part| matches!(part, Part::Text(text) if text.chars().any(char::is_alphanumeric)));
        let bare = Shape { pattern: self.pattern, loose: true, files: self.files };
        let regex = bare.regex(|blocks| {
            if blocks.contains(&Block::Name) {
                return Some(String::new());
            }
            tells = true;
            let known = blocks
                .iter()
                .find_map(|block| value(*block, item, &self.pattern.labels).ok().filter(|text| !text.is_empty()))?;
            Some(self.text(&known))
        });
        regex.filter(|_| tells && self.pattern.has(Block::Name) && self.pattern.has(Block::Number))
    }

    /// Matches whatever the pattern could make.
    fn any(&self) -> Option<Regex> {
        self.regex(|_| Some(".+?".to_owned()))
    }
}

impl Recipe {
    /// Matches every name, without its ending, that the pattern could have made.
    pub(crate) fn made(&self) -> Option<Regex> {
        Shape { pattern: self.pattern.as_ref()?, loose: false, files: 1000 }.any()
    }

    /// The same, but only if a name can tell. `{date} {name}` leaves a date behind, and `{place} {name}` could be
    /// any two words.
    pub(crate) fn surely_made(&self) -> Option<Regex> {
        let pattern = self.pattern.as_ref()?;
        let tells = pattern.parts.iter().any(|part| match part {
            Part::Text(text) => text.chars().any(char::is_alphanumeric),
            Part::Number(_) => false,
            Part::Blocks(blocks) => blocks.iter().all(|block| digits(*block).is_some()),
        });
        let shape = Shape { pattern, loose: false, files: 1000 };
        let one = |block: &Block| digits(*block).unwrap_or(".+?");
        let made = shape.regex(|blocks| Some(format!("(?:{})", blocks.iter().map(one).collect::<Vec<_>>().join("|"))));
        made.filter(|_| tells)
    }
}

/// Sorts `IMG_9` before `IMG_10`.
fn natural(text: &str) -> Vec<(u128, String)> {
    let mut parts = Vec::new();
    let text = text.to_lowercase();
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let words = rest[digits..].find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len() - digits);
        parts.push((rest[..digits].parse().unwrap_or(u128::MAX), rest[digits..digits + words].to_owned()));
        rest = &rest[digits + words..];
    }
    parts
}

#[cfg(test)]
mod tests;
