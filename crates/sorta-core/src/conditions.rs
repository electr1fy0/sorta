//! What a rule can ask about a file besides its name: its age, its size, where it was downloaded from
//! and the text in it,
//! which `document.rs` reads.

use crate::i18n::tr;
use crate::{n, t, tn};
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use jiff::{Span, Timestamp, Zoned};
use unicode_normalization::UnicodeNormalization;

use crate::duplicates::Copies;
use crate::names::details::Cache;
use crate::platform;
use crate::scan::FoundFile;
use crate::{Error, Result};

fn bad(message: String) -> Error {
    Error::new("invalid_condition", message)
}

/// Splits `30 days` into 30 and `days`.
fn number_and_unit(text: &str) -> Option<(&str, String)> {
    let text = text.trim();
    let end = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    let (number, unit) = text.split_at(end);
    (!number.is_empty()).then(|| (number, unit.trim().to_lowercase()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Minute,
    Hour,
    Day,
    Week,
    Month,
    Year,
}

/// How long ago, such as `30 days`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Age {
    count: u16,
    unit: Unit,
}

impl Age {
    /// The moment this long before `now`. Months follow the calendar.
    fn before(self, now: &Zoned) -> Option<Timestamp> {
        Some(now.checked_sub(self.span()?).ok()?.timestamp())
    }

    /// The moment this long after `then`.
    fn after(self, then: &Zoned) -> Option<Timestamp> {
        Some(then.checked_add(self.span()?).ok()?.timestamp())
    }

    fn span(self) -> Option<Span> {
        let count = i64::from(self.count);
        let span = match self.unit {
            Unit::Minute => Span::new().try_minutes(count),
            Unit::Hour => Span::new().try_hours(count),
            Unit::Day => Span::new().try_days(count),
            Unit::Week => Span::new().try_weeks(count),
            Unit::Month => Span::new().try_months(count),
            Unit::Year => Span::new().try_years(count),
        };
        span.ok()
    }

    /// The age that covers this many seconds, in the largest unit that fits them.
    pub fn of_seconds(seconds: u64) -> Option<Age> {
        let minutes = seconds.div_ceil(60);
        let (count, unit) = match minutes % 60 {
            0 => (minutes / 60, Unit::Hour),
            _ => (minutes, Unit::Minute),
        };
        let count = u16::try_from(count).ok().filter(|count| *count > 0)?;
        Some(Age { count, unit })
    }

    /// Whether it is about files that have been around, and not about some that just came.
    fn is_long(self) -> bool {
        !matches!(self.unit, Unit::Minute | Unit::Hour)
    }
}

impl FromStr for Age {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let read = || {
            let (number, unit) = number_and_unit(text)?;
            let unit = match unit.as_str() {
                // The words of every language that Sorta speaks, so that a rule can be typed in any of them.
                "min" | "mins" | "minute" | "minutes" | "minuto" | "minutos" | "minuten" | "मिनट" | "分" | "分钟"
                | "分鐘" => Unit::Minute,
                "h" | "hour" | "hours" | "hora" | "horas" | "stunde" | "stunden" | "heure" | "heures" | "घंटा"
                | "घंटे" | "時間" | "小时" | "个小时" => Unit::Hour,
                "" | "d" | "day" | "days" | "día" | "días" | "dia" | "dias" | "tag" | "tage" | "tagen" | "jour"
                | "jours" | "दिन" | "日" | "日間" | "天" => Unit::Day,
                "w" | "week" | "weeks" | "semana" | "semanas" | "woche" | "wochen" | "semaine" | "semaines"
                | "हफ़्ता" | "हफ़्ते" | "सप्ताह" | "週間" | "周" | "个星期" => {
                    Unit::Week
                }
                "month" | "months" | "mes" | "meses" | "mês" | "monat" | "monate" | "monaten" | "mois" | "महीना"
                | "महीने" | "か月" | "ヶ月" | "カ月" | "个月" => Unit::Month,
                "y" | "year" | "years" | "año" | "años" | "ano" | "anos" | "jahr" | "jahre" | "jahren" | "an"
                | "ans" | "साल" | "वर्ष" | "年" | "年間" => Unit::Year,
                _ => return None,
            };
            let count = number.parse().ok().filter(|count| *count > 0)?;
            Some(Age { count, unit })
        };
        read().ok_or_else(|| {
            bad(t!("{text} is not an age. Write it like 2 hours, 30 days or 6 months", text = format!("{text:?}")))
        })
    }
}

/// Words joined with "or".
fn or(words: &[String]) -> String {
    let (last, rest) = words.split_last().map_or((None, words), |(last, rest)| (Some(last), rest));
    match last {
        Some(last) if !rest.is_empty() => t!("{some} or {last}", some = rest.join(t!(", ")), last = last),
        _ => words.concat(),
    }
}

/// Kinds of files joined with "or", as they are written in the middle of a sentence.
fn either(kinds: &[String]) -> String {
    let said: Vec<String> = kinds.iter().map(|kind| crate::config::kind_word(kind)).collect();
    or(&said)
}

impl Age {
    /// The age in the language of the app, such as `30 days`. [`Age::from_str`] reads it back.
    pub fn words(&self) -> String {
        let count = self.count as usize;
        match self.unit {
            Unit::Minute => tn!(count, "1 minute", "{n} minutes"),
            Unit::Hour => tn!(count, "1 hour", "{n} hours"),
            Unit::Day => tn!(count, "1 day", "{n} days"),
            Unit::Week => tn!(count, "1 week", "{n} weeks"),
            Unit::Month => tn!(count, "1 month", "{n} months"),
            Unit::Year => tn!(count, "1 year", "{n} years"),
        }
    }
}

impl fmt::Display for Age {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let unit = match self.unit {
            Unit::Minute => "minute",
            Unit::Hour => "hour",
            Unit::Day => "day",
            Unit::Week => "week",
            Unit::Month => "month",
            Unit::Year => "year",
        };
        write!(f, "{} {unit}{}", self.count, if self.count == 1 { "" } else { "s" })
    }
}

/// A file size, such as `100 MB`. A MB is a million bytes, as in the rest of Sorta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size(u64);

const SIZES: [(&str, u64); 4] = [("TB", 1_000_000_000_000), ("GB", 1_000_000_000), ("MB", 1_000_000), ("KB", 1000)];

impl FromStr for Size {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let read = || {
            let (number, unit) = number_and_unit(text)?;
            let bytes = match unit.as_str() {
                "bytes" | "byte" => 1,
                unit => {
                    SIZES
                        .iter()
                        .find(|(name, _)| name.to_lowercase().trim_end_matches('b') == unit.trim_end_matches('b'))?
                        .1
                }
            };
            let size = number.parse::<f64>().ok()? * bytes as f64;
            (1.0..1e18).contains(&size).then(|| Size(size.round() as u64))
        };
        read().ok_or_else(|| {
            bad(t!("{text} is not a size. Write it like 500 KB, 100 MB or 1.5 GB", text = format!("{text:?}")))
        })
    }
}

impl fmt::Display for Size {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match SIZES.iter().find(|(_, bytes)| self.0.is_multiple_of(*bytes)) {
            Some((name, bytes)) => write!(f, "{} {name}", self.0 / bytes),
            None => write!(f, "{} bytes", self.0),
        }
    }
}

/// A file has to meet all of these, whatever its name is, or one of them if `any` is set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Conditions {
    /// One thing that fits is enough, also of what the rule asks about the name.
    pub any: bool,
    /// It has been where it is, unchanged, for longer than this.
    pub older_than: Option<Age>,
    /// It came or changed less than this long ago.
    pub newer_than: Option<Age>,
    /// Nobody has opened or changed it for this long, and it has been where it is for as long. Not every
    /// system notes when a file is opened. See [`platform::Opened`].
    pub unused_for: Option<Age>,
    pub larger_than: Option<Size>,
    pub smaller_than: Option<Size>,
    /// It was downloaded from any of these sites.
    pub from: Vec<String>,
    /// It was downloaded from none of these, or not at all.
    pub not_from: Vec<String>,
    /// Any of these is in its text, also the text in a picture or a scan.
    pub text: Vec<String>,
    /// None of these is.
    pub not_text: Vec<String>,
    /// Another file that stays has the same content. It is never the last one.
    pub extra_copy: bool,
    /// Only for folders: most of the files in it have one of these endings, such as `.jpg`.
    pub mostly: Vec<String>,
    /// Only for folders: every file in it has one of these endings, and there is one.
    pub only_has: Vec<String>,
    /// Only for folders: a file in it has one of these endings.
    pub has_type: Vec<String>,
    /// Only for folders: no file in it has one of these endings.
    pub has_no_type: Vec<String>,
    /// Only for folders: a file in it has one of these in its name.
    pub has_name: Vec<String>,
    /// Only for folders: there is no file in it, only folders with none, if any.
    pub empty: bool,
    /// It has one of these Finder tags. Only a Mac has them, and elsewhere a rule that asks takes nothing.
    pub tags: Vec<String>,
    /// It has none of these.
    pub not_tags: Vec<String>,
}

/// What answers need besides the file.
pub(crate) struct Look<'a> {
    pub cache: &'a Cache,
    pub now: &'a Zoned,
    pub copies: &'a Copies,
    pub opened: platform::Opened,
    /// Don't read inside files. A question that needs text which wasn't read before sets this instead, and
    /// then the answer means nothing.
    pub failed: AtomicBool,
    pub unread: Option<&'a AtomicBool>,
}

impl Conditions {
    pub fn is_empty(&self) -> bool {
        *self == Conditions { any: self.any, ..Conditions::default() }
    }

    /// Whether files have to become old enough, which also happens after they were sorted.
    /// A wait of minutes or hours only holds new files back, so it doesn't count.
    pub(crate) fn by_age(&self) -> bool {
        [self.older_than, self.unused_for].into_iter().flatten().any(Age::is_long) && !self.any
    }

    /// The first moment after now at which a file is old enough for one of these, if it is left alone.
    pub(crate) fn due(&self, file: &FoundFile, look: &Look) -> Option<Timestamp> {
        let after = |age: Age, then: i64| {
            let then = Timestamp::from_nanosecond(i128::from(then)).ok()?;
            age.after(&then.to_zoned(look.now.time_zone().clone()))
        };
        let older = self.older_than.and_then(|age| after(age, arrived(file, look)));
        let unused = self.unused_for.and_then(|age| after(age, look.used(file)));
        [older, unused].into_iter().flatten().filter(|due| *due > look.now.timestamp()).min()
    }

    /// The moment after now from which a file is too old for `newer_than`.
    pub(crate) fn no_longer_new(&self, file: &FoundFile, look: &Look) -> Option<Timestamp> {
        let arrived = Timestamp::from_nanosecond(i128::from(arrived(file, look))).ok()?;
        let due = self.newer_than?.after(&arrived.to_zoned(look.now.time_zone().clone()))?;
        (due > look.now.timestamp()).then_some(due)
    }

    /// Whether it looks for text inside files.
    pub(crate) fn reads_text(&self) -> bool {
        !self.text.is_empty() || !self.not_text.is_empty()
    }

    /// Whether answering needs more than what a scan already found out.
    pub(crate) fn read_the_file(&self) -> bool {
        let ages = self.older_than.is_some() || self.newer_than.is_some() || self.unused_for.is_some();
        let tags = !self.tags.is_empty() || !self.not_tags.is_empty();
        ages || tags || !self.from.is_empty() || !self.not_from.is_empty() || self.reads_text()
    }

    /// The first condition that a file doesn't meet. The quick questions come first, so few files are opened.
    /// Copies in subfolders count if `deep` is set.
    pub(crate) fn why_not(&self, file: &FoundFile, deep: bool, look: &Look) -> Option<&'static str> {
        let size = file.fingerprint.size;
        // Without tags, "not tagged Keep" would be true of every file.
        if !platform::HAS_TAGS && (!self.tags.is_empty() || !self.not_tags.is_empty()) {
            return Some(t!("only a Mac has tags"));
        }
        // Each of these is `None` if nobody asks, and says otherwise if the file fits and why it doesn't.
        type Answer = Option<(bool, &'static str)>;
        let since = |age: Age, then: i64| {
            let limit = age.before(look.now).map(|limit| limit.as_nanosecond());
            limit.is_some_and(|limit| i128::from(then) < limit)
        };
        let past = |age: Age| since(age, arrived(file, look));
        let came_from = |sites: &[String]| {
            let sources = platform::downloaded_from(&file.path);
            sites.iter().any(|site| sources.iter().any(|source| is_from(source, site)))
        };
        let tagged = |wanted: &[String]| {
            let tags = platform::tags(&file.path);
            wanted.iter().any(|wanted| tags.iter().any(|tag| squash(tag) == squash(wanted)))
        };
        let names = || file.folder.as_ref().map(|inside| &inside.names[..]).unwrap_or_default();
        let ends_in = |name: &String, endings: &[String]| endings.iter().any(|end| name.ends_with(&end.to_lowercase()));
        let holds_mostly =
            |endings: &[String]| names().iter().filter(|name| ends_in(name, endings)).count() * 2 > names().len();
        let has_name =
            |words: &[String]| names().iter().any(|name| words.iter().any(|word| squash(name).contains(&squash(word))));
        let says = |list: &[String], wanted: bool| {
            let text = match look.unread {
                Some(unread) => look.cache.known_text(file).unwrap_or_else(|| {
                    unread.store(true, Ordering::Relaxed);
                    Arc::default()
                }),
                None => look.cache.text(file),
            };
            if text.failed {
                look.failed.store(true, Ordering::Relaxed);
                return false;
            }
            list.iter().any(|words| text.squashed.contains(&squash(words))) == wanted
        };
        let asks: [&dyn Fn() -> Answer; 18] = [
            &|| self.larger_than.map(|limit| (size > limit.0, t!("too small"))),
            &|| self.smaller_than.map(|limit| (size < limit.0, t!("too large"))),
            &|| self.extra_copy.then(|| (look.copies.is_extra(&file.rel, deep), t!("not an extra copy"))),
            &|| self.older_than.map(|age| (past(age), t!("not old enough yet"))),
            &|| self.newer_than.map(|age| (!past(age), t!("too old"))),
            &|| self.unused_for.map(|age| (since(age, look.used(file)), t!("used too recently"))),
            &|| (!self.mostly.is_empty()).then(|| (holds_mostly(&self.mostly), t!("mostly other files"))),
            &|| {
                let all = || !names().is_empty() && names().iter().all(|name| ends_in(name, &self.only_has));
                (!self.only_has.is_empty()).then(|| (all(), t!("other files inside too")))
            },
            &|| self.empty.then(|| (file.folder.as_ref().is_some_and(|inside| !inside.has_files), t!("not empty"))),
            &|| {
                let has = || names().iter().any(|name| ends_in(name, &self.has_type));
                (!self.has_type.is_empty()).then(|| (has(), t!("no file of that type inside")))
            },
            &|| {
                let none = || !names().iter().any(|name| ends_in(name, &self.has_no_type));
                (!self.has_no_type.is_empty()).then(|| (none(), t!("has a file of a type it leaves out")))
            },
            &|| (!self.has_name.is_empty()).then(|| (has_name(&self.has_name), t!("no file with that name inside"))),
            &|| (!self.tags.is_empty()).then(|| (tagged(&self.tags), t!("without that tag"))),
            &|| (!self.not_tags.is_empty()).then(|| (!tagged(&self.not_tags), t!("with a tag it leaves out"))),
            &|| (!self.from.is_empty()).then(|| (came_from(&self.from), t!("from somewhere else"))),
            &|| (!self.not_from.is_empty()).then(|| (!came_from(&self.not_from), t!("from a site it leaves out"))),
            &|| (!self.text.is_empty()).then(|| (says(&self.text, true), t!("without that text"))),
            &|| (!self.not_text.is_empty()).then(|| (says(&self.not_text, false), t!("with text it leaves out"))),
        ];
        let mut answers = asks.iter().filter_map(|ask| ask());
        if self.any {
            return (!self.is_empty() && !answers.any(|(fits, _)| fits)).then_some(t!("none of its conditions fit"));
        }
        answers.find(|(fits, _)| !fits).map(|(_, why)| why)
    }

    /// Each condition the way someone would say it, such as `older than 30 days`.
    pub fn describe(&self) -> Vec<String> {
        let mut out = Vec::new();
        out.extend(self.extra_copy.then(|| t!("that are extra copies").to_owned()));
        if !self.only_has.is_empty() {
            let kinds = crate::config::name_types(&self.only_has);
            out.push(t!("that have only {types}", types = either(&kinds)));
        }
        out.extend(self.empty.then(|| t!("that are empty").to_owned()));
        if !self.has_type.is_empty() {
            let kinds = crate::config::name_types(&self.has_type);
            out.push(t!("that have a file of type {types}", types = either(&kinds)));
        }
        if !self.has_no_type.is_empty() {
            let kinds = crate::config::name_types(&self.has_no_type);
            out.push(t!("that have no {types}", types = either(&kinds)));
        }
        if !self.has_name.is_empty() {
            out.push(t!("that have a file named {names}", names = or(&self.has_name)));
        }
        if !self.mostly.is_empty() {
            let kinds = crate::config::name_types(&self.mostly);
            out.push(t!("that hold mostly {types}", types = either(&kinds)));
        }
        out.extend(self.older_than.map(|age| t!("older than {age}", age = age.words())));
        out.extend(self.newer_than.map(|age| t!("newer than {age}", age = age.words())));
        out.extend(self.unused_for.map(|age| t!("not opened for {age}", age = age.words())));
        out.extend(self.larger_than.map(|size| t!("larger than {size}", size = size)));
        out.extend(self.smaller_than.map(|size| t!("smaller than {size}", size = size)));
        let quoted =
            |list: &[String]| -> Vec<String> { list.iter().map(|words| format!("\u{201c}{words}\u{201d}")).collect() };
        let mut say = |words: Vec<String>, line: &'static str| {
            out.extend((!words.is_empty()).then(|| crate::i18n::fill(tr(line), &[("words", &or(&words))])));
        };
        say(self.from.clone(), n!("from {words}"));
        say(self.not_from.clone(), n!("not from {words}"));
        say(quoted(&self.text), n!("with {words} in the text"));
        say(quoted(&self.not_text), n!("without {words} in the text"));
        say(quoted(&self.tags), n!("tagged {words}"));
        say(quoted(&self.not_tags), n!("not tagged {words}"));
        out
    }
}

impl Look<'_> {
    /// When a file came, changed or was opened, whichever was last.
    fn used(&self, file: &FoundFile) -> i64 {
        let arrived = arrived(file, self);
        self.opened.at(&file.path).map_or(arrived, |opened| opened.max(arrived))
    }
}

/// When a file or folder got to where it is, or last changed if that was later.
fn arrived(file: &FoundFile, look: &Look) -> i64 {
    let mod_time = file.fingerprint.mod_time;
    // Something recent keeps a folder, also a time still to come on a file in it.
    if file.folder.is_some() {
        return platform::arrived(&file.path, mod_time);
    }
    let now = i64::try_from(look.now.timestamp().as_nanosecond()).unwrap_or(i64::MAX);
    platform::arrived_by(&file.path, mod_time, now)
}

/// Text to compare. Programs put spaces and line breaks in PDFs where nobody sees any, so none count.
pub(crate) fn squash(text: &str) -> String {
    text.nfkc().flat_map(char::to_lowercase).filter(|c| !c.is_whitespace()).collect()
}

/// Whether a file with this source came from `site`, which is `example.com`, a part of an address such
/// as `example.com/reports`, or a word. A Mac also notes who sent a file, which is not an address.
fn is_from(source: &str, site: &str) -> bool {
    let address = |text: &str| {
        let text = text.trim().to_lowercase();
        let text = text.strip_prefix("blob:").unwrap_or(&text);
        text.split_once("://").map(|(_, rest)| rest.to_owned())
    };
    let wanted = address(site).unwrap_or_else(|| site.trim().to_lowercase());
    let wanted = wanted.strip_prefix("www.").unwrap_or(&wanted).trim_end_matches('/');
    if wanted.is_empty() {
        return false;
    }
    let Some(source) = address(source) else { return source.to_lowercase().contains(wanted) };
    let (host, path) = source.split_once(['/', '?', '#']).unwrap_or((&source, ""));
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    let under = |domain: &str| host == domain || host.strip_suffix(domain).is_some_and(|rest| rest.ends_with('.'));
    match wanted.split_once('/') {
        // `github.com/acme` is not about `github.com/acmecorp`.
        Some((domain, start)) => {
            let ends = |rest: &str| rest.is_empty() || start.ends_with(['/', '=']) || rest.starts_with(['/', '?', '#']);
            under(domain) && path.strip_prefix(start).is_some_and(ends)
        }
        None if wanted.contains('.') => under(wanted),
        None => host.contains(wanted),
    }
}

/// The website of an address, such as `example.com` for `https://www.example.com/a`.
pub(crate) fn host(source: &str) -> Option<String> {
    let (_, rest) = source.trim().split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit('@').next()?.split(':').next()?.to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    host.contains('.').then(|| host.to_owned())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_part_of_an_address_ends_where_it_ends() {
        let from = |source| super::is_from(source, "github.com/acme");
        assert!(from("https://github.com/acme") && from("https://github.com/acme/app"));
        assert!(!from("https://github.com/acmecorp/app"));
    }

    use super::*;

    #[test]
    fn ages_and_sizes_are_read_and_written() {
        for (text, clean) in
            [("30", "30 days"), ("1 Day", "1 day"), ("2w", "2 weeks"), ("6 months", "6 months"), ("1y", "1 year")]
                .into_iter()
                .chain([("5 min", "5 minutes"), ("1 hour", "1 hour"), ("2h", "2 hours")])
        {
            assert_eq!(text.parse::<Age>().unwrap().to_string(), clean);
        }
        for (text, clean) in
            [("100MB", "100 MB"), ("1.5 gb", "1500 MB"), ("20 k", "20 KB"), ("12 bytes", "12 bytes"), ("2 TB", "2 TB")]
        {
            let size: Size = text.parse().unwrap();
            assert_eq!(size.to_string(), clean);
            assert_eq!(clean.parse::<Size>().unwrap(), size);
        }
        // `5 m` could be minutes or months.
        for bad in ["", "days", "0 days", "-1 day", "1.5 days", "5 m", "30 parsecs", "99999999 days"] {
            assert_eq!(bad.parse::<Age>().unwrap_err().code, "invalid_condition", "{bad:?}");
        }
        for bad in ["", "100", "MB", "0 MB", "1.2.3 MB", "5 days", "9999999999 TB"] {
            assert_eq!(bad.parse::<Size>().unwrap_err().code, "invalid_condition", "{bad:?}");
        }
    }

    #[test]
    fn seconds_become_an_age() {
        let age = |seconds| Age::of_seconds(seconds).map(|age| age.to_string());
        assert_eq!(age(60).as_deref(), Some("1 minute"));
        assert_eq!(age(90).as_deref(), Some("2 minutes"));
        assert_eq!(age(3600).as_deref(), Some("1 hour"));
        assert_eq!(age(0), None);
    }

    #[test]
    fn an_age_follows_the_calendar() {
        let now: Zoned = "2026-03-31T12:00:00[UTC]".parse().unwrap();
        let before = |age: &str| age.parse::<Age>().unwrap().before(&now).unwrap().to_string();
        assert_eq!(before("30 days"), "2026-03-01T12:00:00Z");
        assert_eq!(before("1 month"), "2026-02-28T12:00:00Z");
        assert_eq!(before("2 years"), "2024-03-31T12:00:00Z");
        assert!("60000 years".parse::<Age>().unwrap().before(&now).is_none());
    }

    #[test]
    fn sites_match_whole_names() {
        let release = "https://github.com/acme/app/releases/app.dmg";
        for site in ["github.com", "GitHub.com/", "https://www.github.com", "github", "github.com/acme"] {
            assert!(is_from(release, site), "{site}");
        }
        for site in ["hub.com", "gitlab.com", "github.com/other", "acme", "", "/"] {
            assert!(!is_from(release, site), "{site}");
        }
        assert!(is_from("https://objects.github.com:443/x", "github.com"));
        assert!(is_from("https://github.com?x=1", "github.com"));
        assert!(is_from("blob:https://web.whatsapp.com/1-2", "whatsapp.com"));
        assert!(!is_from("https://evil.com/github.com", "github.com"));
        assert!(!is_from("https://github.com@evil.com/", "github.com"));
        assert!(is_from("Dana <dana@acme.com>", "dana@acme.com"));
    }
}
