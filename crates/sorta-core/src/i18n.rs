//! The words Sorta says, in the language of the person who reads them.
//!
//! The English text is in the code, inside [`t!`](crate::t), and is also the key: `lang/<code>.json` holds what it
//! becomes. A count goes through [`tn!`](crate::tn), which has a form for one and one for many. Text that is kept
//! as a name and translated where it is shown is marked with [`n!`](crate::n) and shown with [`tr`]. A test reads
//! the sources and fails if a language misses a line.
//!
//! Sorta starts in English. Only the app picks another language, so the command always speaks English, which
//! scripts and agents rely on. Rules and history are written in English too.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use serde_json::Value;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    English,
    Spanish,
    German,
    French,
    Portuguese,
    Hindi,
    Japanese,
    Chinese,
}

impl Lang {
    pub const ALL: [Lang; 8] = [
        Lang::English,
        Lang::Spanish,
        Lang::German,
        Lang::French,
        Lang::Portuguese,
        Lang::Hindi,
        Lang::Japanese,
        Lang::Chinese,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Lang::English => "en",
            Lang::Spanish => "es",
            Lang::German => "de",
            Lang::French => "fr",
            Lang::Portuguese => "pt",
            Lang::Hindi => "hi",
            Lang::Japanese => "ja",
            Lang::Chinese => "zh",
        }
    }

    /// What its speakers call it.
    pub fn name(self) -> &'static str {
        match self {
            Lang::English => "English",
            Lang::Spanish => "Español",
            Lang::German => "Deutsch",
            Lang::French => "Français",
            Lang::Portuguese => "Português",
            Lang::Hindi => "हिन्दी",
            Lang::Japanese => "日本語",
            Lang::Chinese => "简体中文",
        }
    }

    /// The language of a locale such as `de-AT` or `zh_Hans_CN.UTF-8`, if Sorta speaks it. Traditional Chinese
    /// is not the Chinese that Sorta has.
    pub fn of(locale: &str) -> Option<Lang> {
        let locale = locale.to_ascii_lowercase().replace('_', "-");
        let mut parts = locale.split(['-', '.', '@']);
        let code = parts.next()?;
        let traditional = parts.any(|part| matches!(part, "hant" | "tw" | "hk" | "mo"));
        if code == "zh" && traditional && !locale.contains("hans") {
            return None;
        }
        Lang::ALL.into_iter().find(|lang| lang.code() == code)
    }

    /// Whether this count takes the form for one.
    fn is_one(self, count: usize) -> bool {
        match self {
            Lang::English | Lang::Spanish | Lang::German => count == 1,
            Lang::French | Lang::Portuguese | Lang::Hindi => count <= 1,
            Lang::Japanese | Lang::Chinese => false,
        }
    }

    fn source(self) -> &'static str {
        match self {
            Lang::English => "{}",
            Lang::Spanish => include_str!("../lang/es.json"),
            Lang::German => include_str!("../lang/de.json"),
            Lang::French => include_str!("../lang/fr.json"),
            Lang::Portuguese => include_str!("../lang/pt.json"),
            Lang::Hindi => include_str!("../lang/hi.json"),
            Lang::Japanese => include_str!("../lang/ja.json"),
            Lang::Chinese => include_str!("../lang/zh.json"),
        }
    }

    /// Its lines, read once. A line with a count has the form for one and the form for many.
    fn lines(self) -> &'static HashMap<String, (String, String)> {
        static LINES: [OnceLock<HashMap<String, (String, String)>>; 8] = [const { OnceLock::new() }; 8];
        LINES[self as usize].get_or_init(|| {
            let read: HashMap<String, Value> = serde_json::from_str(self.source()).unwrap_or_default();
            let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
            let pair = |value: Value| match value {
                Value::Array(forms) if forms.len() == 2 => (text(&forms[0]), text(&forms[1])),
                value => (text(&value), text(&value)),
            };
            read.into_iter().map(|(key, value)| (key, pair(value))).collect()
        })
    }

    /// `english` in this language. What follows `##` in it only says which meaning is meant.
    pub fn say(self, english: &'static str) -> &'static str {
        let found = self.lines().get(english).map(|(_, many)| many.as_str());
        found.filter(|line| !line.is_empty()).unwrap_or_else(|| plain(english))
    }

    /// The form of `one` or `many` that this count takes. `many` is the key.
    pub fn say_count(self, count: usize, one: &'static str, many: &'static str) -> &'static str {
        let fallback = if count == 1 { one } else { many };
        let found = self.lines().get(many).map(|(one, many)| if self.is_one(count) { one } else { many });
        found.map(String::as_str).filter(|line| !line.is_empty()).unwrap_or_else(|| plain(fallback))
    }
}

fn plain(english: &str) -> &str {
    english.split_once("##").map_or(english, |(text, _)| text)
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn set_language(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
}

pub fn language() -> Lang {
    Lang::ALL[usize::from(LANG.load(Ordering::Relaxed))]
}

/// `english` in the current language.
pub fn tr(english: &'static str) -> &'static str {
    language().say(english)
}

/// Puts the values in place of `{name}`, in one pass, so that a value with braces stays as it is.
pub fn fill(line: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(line.len() + 16);
    let mut rest = line;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let found =
            values.iter().find(|(name, _)| rest[1..].strip_prefix(name).is_some_and(|after| after.starts_with('}')));
        match found {
            Some((name, value)) => {
                out.push_str(&value.to_string());
                rest = &rest[name.len() + 2..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

/// A number with the digits in groups of three, as the language writes it.
pub fn number(count: usize) -> String {
    let separator = match language() {
        Lang::Spanish | Lang::German | Lang::Portuguese => ".",
        Lang::French => "\u{202f}",
        _ => ",",
    };
    let digits = count.to_string();
    let mut text = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push_str(separator);
        }
        text.push(digit);
    }
    text
}

/// A line in the current language. With values, `{name}` in it becomes the value of that name.
#[macro_export]
macro_rules! t {
    ($english:literal $(,)?) => {
        $crate::i18n::tr($english)
    };
    ($english:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::fill($crate::i18n::tr($english), &[$((stringify!($name), &$value)),+])
    };
}

/// A line about a count, which is `{n}` in it.
#[macro_export]
macro_rules! tn {
    ($count:expr, $one:literal, $many:literal $(, $name:ident = $value:expr)* $(,)?) => {{
        let count: usize = $count;
        let line = $crate::i18n::language().say_count(count, $one, $many);
        $crate::i18n::fill(line, &[("n", &count) $(, (stringify!($name), &$value))*])
    }};
}

/// Marks a line that is kept in English and translated with [`tr`](crate::i18n::tr) where it is shown.
#[macro_export]
macro_rules! n {
    ($english:literal) => {
        $english
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_names_once() {
        assert_eq!(fill("{a} and {b}, {c}", &[("a", &"{b}"), ("b", &2)]), "{b} and 2, {c}");
    }

    #[test]
    fn knows_locales() {
        assert_eq!(Lang::of("de_AT.UTF-8"), Some(Lang::German));
        assert_eq!(Lang::of("pt-BR"), Some(Lang::Portuguese));
        assert_eq!(Lang::of("zh-Hans-CN"), Some(Lang::Chinese));
        assert_eq!(Lang::of("zh-TW"), None);
        assert_eq!(Lang::of("ko-KR"), None);
    }
}
