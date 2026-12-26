//! Dates written in file names.

use std::ops::Range;
use std::sync::LazyLock;

use jiff::civil::{Date, Time};
use regex::{Captures, Regex};

/// A date in a name, with its time if one follows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Written {
    pub range: Range<usize>,
    pub date: Date,
    pub time: Option<Time>,
    pub has_seconds: bool,
}

impl Written {
    /// The way Sorta writes it, such as `2026-12-22 09.14`. It sorts by time, and works on every system.
    pub fn text(&self) -> String {
        let date = self.date.strftime("%Y-%m-%d");
        match self.time {
            Some(time) if self.has_seconds => format!("{date} {}", time.strftime("%H.%M.%S")),
            Some(time) => format!("{date} {}", time.strftime("%H.%M")),
            None => date.to_string(),
        }
    }
}

fn regex(source: &str) -> Regex {
    Regex::new(source).expect("a valid regex")
}

/// A month, in full or cut short. Its first three letters tell which.
const MONTH: &str = "(?<month>jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|\
                     sep(?:t(?:ember)?)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)";

static DATES: LazyLock<[Regex; 5]> = LazyLock::new(|| {
    [
        // 2026-12-22
        regex(r"(?<y>(?:19|20)\d\d)(?<a>[-_./ ])(?<m>\d\d?)(?<b>[-_./ ])(?<d>\d\d?)"),
        // 20261222
        regex(r"(?<y>(?:19|20)\d\d)(?<m>\d\d)(?<d>\d\d)"),
        // 22-12-2026 or 12-22-2026
        regex(r"(?<first>\d\d?)(?<a>[-_./ ])(?<second>\d\d?)(?<b>[-_./ ])(?<y>(?:19|20)\d\d)"),
        // 22 Dec 2026
        regex(&format!(r"(?i)(?<d>\d\d?)(?:st|nd|rd|th)?[-_./ ]?{MONTH}[-_./, ]*(?<y>(?:19|20)\d\d)")),
        // December 22, 2026
        regex(&format!(r"(?i){MONTH}[-_./ ]?(?<d>\d\d?)(?:st|nd|rd|th)?[-_./, ]+(?<y>(?:19|20)\d\d)")),
    ]
});

/// A time right after a date. Hours and minutes alone need a dot or colon between them, because
/// `2026-12-22 1030` may be something else.
static TIME: LazyLock<Regex> = LazyLock::new(|| {
    regex(concat!(
        r"(?i)^(?:[-_ ]+at[-_ ]+|t|[-_, ]+)(?:",
        r"(?<h>\d\d?)[-_.:](?<min>\d\d)[-_.:](?<s>\d\d)|",
        r"(?<h2>\d\d?)[.:](?<min2>\d\d)|",
        r"(?<h3>\d\d)(?<min3>\d\d)(?<s3>\d\d))",
        // Macs put a narrow space before AM and PM.
        r"(?:[ \x{a0}\x{202f}]?(?<half>[ap])m)?"
    ))
});

fn number(captures: &Captures, names: &[&str]) -> Option<i8> {
    names.iter().find_map(|name| captures.name(name))?.as_str().parse().ok()
}

fn month(name: &str) -> Option<i8> {
    const NAMES: &str = "janfebmaraprmayjunjulaugsepoctnovdec";
    NAMES.find(&name.get(..3)?.to_lowercase()).map(|at| (at / 3 + 1) as i8)
}

fn is_word_edge(text: &str, range: &Range<usize>, inside: fn(char) -> bool) -> bool {
    !text[..range.start].ends_with(inside) && !text[range.end..].starts_with(inside)
}

fn read_date(captures: &Captures) -> Option<Date> {
    let get = |name| captures.name(name).map(|found| found.as_str());
    if get("a") != get("b") {
        return None;
    }
    let year: i16 = get("y")?.parse().ok()?;
    let (month, day) = if let Some(name) = get("month") {
        (month(name)?, number(captures, &["d"])?)
    } else if get("first").is_some() {
        match (number(captures, &["first"])?, number(captures, &["second"])?) {
            // Which one is the month depends on the country, unless one of them can't be.
            (first, second) if first > 12 || first == second => (second, first),
            (first, second) if second > 12 => (first, second),
            _ => return None,
        }
    } else {
        (number(captures, &["m"])?, number(captures, &["d"])?)
    };
    Date::new(year, month, day).ok()
}

fn read_time(rest: &str) -> Option<(usize, Time, bool)> {
    let found = TIME.captures(rest)?;
    let mut end = found.get(0)?.end();
    let mut half = found.name("half");
    // The `am` of `amount` is not a time of day.
    if half.is_some() && rest[end..].starts_with(char::is_alphabetic) {
        let digits =
            found.iter().skip(1).flatten().filter(|one| one.as_str().starts_with(|c: char| c.is_ascii_digit()));
        end = digits.map(|one| one.end()).max()?;
        half = None;
    }
    if rest[end..].starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let mut hour = number(&found, &["h", "h2", "h3"])?;
    match half.map(|half| half.as_str().to_lowercase()) {
        Some(half) if (1..=12).contains(&hour) => hour = hour % 12 + if half == "p" { 12 } else { 0 },
        Some(_) => return None,
        None => {}
    }
    let second = number(&found, &["s", "s3"]);
    let time = Time::new(hour, number(&found, &["min", "min2", "min3"])?, second.unwrap_or(0), 0).ok()?;
    Some((end, time, second.is_some()))
}

/// The dates in a name, in order.
pub(crate) fn find(text: &str) -> Vec<Written> {
    let mut found: Vec<Written> = Vec::new();
    for (i, regex) in DATES.iter().enumerate() {
        for captures in regex.captures_iter(text) {
            let Some(whole) = captures.get(0) else { continue };
            // `120261222` isn't a date, and `Marching 2 2026` isn't in March.
            let inside: fn(char) -> bool =
                if i < 3 { |c| c.is_ascii_digit() } else { |c| c.is_ascii_digit() || c.is_alphabetic() };
            let mut range = whole.range();
            let overlaps = found.iter().any(|other| other.range.start < range.end && range.start < other.range.end);
            if overlaps || !is_word_edge(text, &range, inside) {
                continue;
            }
            let Some(date) = read_date(&captures) else { continue };
            let time = read_time(&text[range.end..]);
            range.end += time.map_or(0, |(length, ..)| length);
            found.push(Written {
                range,
                date,
                time: time.map(|(_, time, _)| time),
                has_seconds: time.is_some_and(|(.., seconds)| seconds),
            });
        }
    }
    found.sort_by_key(|written| written.range.start);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dates(text: &str) -> Vec<String> {
        find(text).iter().map(Written::text).collect()
    }

    #[test]
    fn dates_are_found_however_they_are_written() {
        for (text, want) in [
            ("Screenshot 2026-12-02 at 09.14", "2026-12-02 09.14"),
            ("Screenshot 2026-12-02 at 5.40.12 PM", "2026-12-02 17.40.12"),
            ("Screenshot 2026-12-02 at 12.05.00 AM", "2026-12-02 00.05.00"),
            ("PXL_20261222_103045", "2026-12-22 10.30.45"),
            ("PXL_20261222_103045123", "2026-12-22"),
            ("IMG-20261222-WA0001", "2026-12-22"),
            ("scan 2026_1_9", "2026-01-09"),
            ("22.12.2026", "2026-12-22"),
            ("12-22-2026", "2026-12-22"),
            ("3-3-2026", "2026-03-03"),
            ("invoice 22 Dec 2026", "2026-12-22"),
            ("invoice 1st March 2026", "2026-03-01"),
            ("December 22, 2026 notes", "2026-12-22"),
            ("2026-12-22T10:30:45", "2026-12-22 10.30.45"),
        ] {
            assert_eq!(dates(text), [want], "{text}");
        }
    }

    #[test]
    fn other_numbers_are_not_dates() {
        for text in [
            "03-04-2026",
            "2026-13-01",
            "2026-02-30",
            "120261222",
            "202612225",
            "2026-12_22",
            "Budget 2026",
            "v1.2.2026.1x",
            "Marching 2 2026",
            "order 20269922",
        ] {
            assert_eq!(dates(text), [""; 0], "{text}");
        }
        assert_eq!(dates("2026-12-22 1030 units"), ["2026-12-22"]);
        assert_eq!(dates("2026-01-02 to 2026-01-05"), ["2026-01-02", "2026-01-05"]);
    }

    #[test]
    fn am_and_pm_are_read_only_as_themselves() {
        assert_eq!(dates("Screenshot 2026-12-02 at 5.40.12\u{202f}PM"), ["2026-12-02 17.40.12"]);
        let text = "2026-12-02 12.30 amount";
        assert_eq!(&text[find(text)[0].range.clone()], "2026-12-02 12.30");
        assert_eq!(dates(text), ["2026-12-02 12.30"]);
        assert_eq!(dates("mare 22 2026"), [""; 0]);
        assert_eq!(dates("22 Janust 2026"), [""; 0]);
        assert_eq!(dates("Sept 3 2026 and 4 january 2026"), ["2026-09-03", "2026-01-04"]);
    }
}
