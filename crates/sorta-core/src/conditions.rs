//! What a rule can ask about a file besides its name: its age, its size, where it was downloaded from
//! and the text in it,
//! which `document.rs` reads.

use std::fmt;
use std::str::FromStr;

use jiff::{Span, Timestamp, Zoned};
use unicode_normalization::UnicodeNormalization;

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
        let count = i64::from(self.count);
        let span = match self.unit {
            Unit::Day => Span::new().try_days(count),
            Unit::Week => Span::new().try_weeks(count),
            Unit::Month => Span::new().try_months(count),
            Unit::Year => Span::new().try_years(count),
        };
        Some(now.checked_sub(span.ok()?).ok()?.timestamp())
    }
}

impl FromStr for Age {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let read = || {
            let (number, unit) = number_and_unit(text)?;
            let unit = match unit.as_str() {
                "" | "d" | "day" | "days" => Unit::Day,
                "w" | "week" | "weeks" => Unit::Week,
                "month" | "months" => Unit::Month,
                "y" | "year" | "years" => Unit::Year,
                _ => return None,
            };
            let count = number.parse().ok().filter(|count| *count > 0)?;
            Some(Age { count, unit })
        };
        read().ok_or_else(|| bad(format!("{text:?} is not an age. Write it like 30 days, 6 months or 1 year")))
    }
}

impl fmt::Display for Age {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let unit = match self.unit {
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
        read().ok_or_else(|| bad(format!("{text:?} is not a size. Write it like 500 KB, 100 MB or 1.5 GB")))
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

/// A file has to meet all of these, whatever its name is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Conditions {
    /// It has been where it is, unchanged, for longer than this.
    pub older_than: Option<Age>,
    pub larger_than: Option<Size>,
    pub smaller_than: Option<Size>,
    /// It was downloaded from any of these sites.
    pub from: Vec<String>,
    /// Any of these is in its text, also the text in a picture or a scan.
    pub text: Vec<String>,
}

impl Conditions {
    pub fn is_empty(&self) -> bool {
        *self == Conditions::default()
    }

    /// Whether answering needs more than what a scan already found out.
    pub(crate) fn read_the_file(&self) -> bool {
        self.older_than.is_some() || !self.from.is_empty() || !self.text.is_empty()
    }

    pub(crate) fn hold(&self, file: &FoundFile, cache: &Cache, now: &Zoned) -> bool {
        self.why_not(file, cache, now).is_none()
    }

    /// The first condition that a file doesn't meet. The quick questions come first, so few files are opened.
    pub(crate) fn why_not(&self, file: &FoundFile, cache: &Cache, now: &Zoned) -> Option<&'static str> {
        let size = file.fingerprint.size;
        if self.larger_than.is_some_and(|limit| size <= limit.0) {
            return Some("too small");
        }
        if self.smaller_than.is_some_and(|limit| size >= limit.0) {
            return Some("too large");
        }
        if let Some(age) = self.older_than {
            let limit = age.before(now).map(|limit| limit.as_nanosecond());
            let arrived = i128::from(platform::arrived(&file.path, file.fingerprint.mod_time));
            if limit.is_none_or(|limit| arrived >= limit) {
                return Some("not old enough yet");
            }
        }
        if !self.from.is_empty() {
            let sources = platform::downloaded_from(&file.path);
            if !self.from.iter().any(|site| sources.iter().any(|source| is_from(source, site))) {
                return Some("from somewhere else");
            }
        }
        if !self.text.is_empty() {
            let text = cache.text(file);
            if !self.text.iter().any(|words| text.squashed.contains(&squash(words))) {
                return Some("without that text");
            }
        }
        None
    }

    /// Each condition the way someone would say it, such as `older than 30 days`.
    pub fn describe(&self) -> Vec<String> {
        let mut out = Vec::new();
        out.extend(self.older_than.map(|age| format!("older than {age}")));
        out.extend(self.larger_than.map(|size| format!("larger than {size}")));
        out.extend(self.smaller_than.map(|size| format!("smaller than {size}")));
        out.extend((!self.from.is_empty()).then(|| format!("from {}", self.from.join(" or "))));
        let quoted: Vec<_> = self.text.iter().map(|words| format!("\u{201c}{words}\u{201d}")).collect();
        out.extend((!quoted.is_empty()).then(|| format!("with {} in the text", quoted.join(" or "))));
        out
    }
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
        Some((domain, start)) => under(domain) && path.starts_with(start),
        None if wanted.contains('.') => under(wanted),
        None => host.contains(wanted),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_and_sizes_are_read_and_written() {
        for (text, clean) in
            [("30", "30 days"), ("1 Day", "1 day"), ("2w", "2 weeks"), ("6 months", "6 months"), ("1y", "1 year")]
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
