//! Turns what someone types into the search box into conditions. This is plain matching of words.

use sorta_core::conditions::{Age, Size};
use sorta_core::config::{is_known_type, kind_word, kinds};
use sorta_core::i18n::tr;
use sorta_core::n;

use sorta_words::Ask;

/// A condition to pick below the search box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Idea {
    pub ask: Ask,
    pub text: String,
    /// How many files it would leave. Nobody counts those that have to be read.
    pub count: Option<usize>,
}

/// The first word, if it is one of these, and the rest.
fn after<'a>(text: &'a str, starts: &[&str]) -> Option<&'a str> {
    starts.iter().find_map(|start| {
        let head = text.get(..start.len())?;
        head.eq_ignore_ascii_case(start).then(|| text[start.len()..].trim()).filter(|rest| !rest.is_empty())
    })
}

/// What is left of the text without the words that the app's language has for `meaning`. They may come first or
/// last, and `|` separates the ways to say it.
fn said<'a>(text: &'a str, meaning: &'static str) -> Option<&'a str> {
    let lower = text.to_lowercase();
    // Cutting by the length of the lowercase words needs them to be as long as the typed ones.
    (lower.len() == text.len()).then_some(())?;
    tr(meaning).split('|').map(str::to_lowercase).filter(|words| !words.is_empty()).find_map(|words| {
        let cut = lower.strip_prefix(&words).map(|_| text.get(words.len()..));
        let cut = cut.or_else(|| lower.strip_suffix(&words).map(|rest| text.get(..rest.len())));
        cut.flatten().map(str::trim).filter(|rest| !rest.is_empty())
    })
}

/// Whether the text is one of the ways that the app's language says `meaning`, or the start of one.
fn says(text: &str, meaning: &'static str) -> bool {
    tr(meaning).split('|').any(|words| words.to_lowercase().starts_with(text))
}

fn is_site(text: &str) -> bool {
    const ENDS: [&str; 12] = ["com", "in", "org", "net", "io", "dev", "app", "co", "uk", "de", "eu", "us"];
    let plain = text.chars().all(|c| c.is_alphanumeric() || ".-/".contains(c));
    let host = text.split('/').next().unwrap_or_default();
    plain && host.rsplit_once('.').is_some_and(|(name, end)| !name.is_empty() && ENDS.contains(&end))
}

/// The best guess comes first.
pub fn ideas(query: &str) -> Vec<Idea> {
    let query = query.trim();
    let mut out: Vec<Idea> = Vec::new();
    if query.is_empty() {
        return out;
    }
    let mut push = |ask: Ask, text: &str| out.push(Idea { ask, text: text.to_owned(), count: None });
    let ending = |text: &str| format!(".{}", text.trim_start_matches(['*', '.']).to_lowercase());
    let is_type = |text: &str| {
        let short = text.starts_with('.') && (2..=7).contains(&text.len());
        let whole = text[usize::from(short)..].chars().all(char::is_alphanumeric);
        whole && (short || is_known_type(&ending(text)))
    };
    // Before the words that rule something out, which start the same way.
    let unused = after(query, &["not used for ", "not opened for ", "unused for ", "unused "]);
    let unused = unused.or_else(|| said(query, n!("not opened for##search")));
    if let Some(Ok(age)) = unused.map(str::parse::<Age>) {
        push(Ask::Unused, &age.words());
        return out;
    }
    if let Some(rest) = after(query, &["not ", "without ", "-"]).or_else(|| said(query, n!("without##search"))) {
        if is_type(rest) {
            push(Ask::NotType, &ending(rest));
        }
        let site = rest.to_lowercase();
        if is_site(&site) {
            push(Ask::NotFrom, &site);
        }
        push(Ask::NotName, rest);
        push(Ask::NotText, rest);
        return out;
    }
    let lower = query.to_lowercase();
    let everything = ["*", "all", "all files", "every", "every file", "everything"];
    if everything.contains(&lower.as_str())
        || tr(n!("everything##search")).split('|').any(|word| word.to_lowercase() == lower)
    {
        push(Ask::Every, "");
    }
    if lower.len() > 3
        && ["extra copy", "extra copies", "copies", "duplicates", "same file"]
            .iter()
            .any(|word| word.starts_with(&lower))
        || lower == "copy"
        || lower.chars().count() > 1 && says(&lower, n!("copies##search"))
    {
        push(Ask::ExtraCopy, "");
    }
    if is_type(query) {
        push(Ask::Type, &ending(query));
    }
    if lower.len() > 2 {
        let fits =
            |kind: &&str| kind.to_lowercase().starts_with(&lower) || kind_word(kind).to_lowercase().starts_with(&lower);
        for kind in kinds().filter(fits) {
            push(Ask::Type, &kind_word(kind));
        }
    }
    let more = after(query, &["older than ", "larger than ", "bigger than ", "over ", ">"]);
    let more =
        more.or_else(|| said(query, n!("older than##search"))).or_else(|| said(query, n!("larger than##search")));
    let less = after(query, &["newer than ", "smaller than ", "under ", "<"]);
    let less =
        less.or_else(|| said(query, n!("newer than##search"))).or_else(|| said(query, n!("smaller than##search")));
    let amount = more.or(less).unwrap_or(query);
    // A number alone could be anything.
    if !amount.chars().all(|c| c.is_ascii_digit()) {
        if let Ok(age) = amount.parse::<Age>() {
            let [older, newer] = [less.is_none(), more.is_none()];
            if older {
                push(Ask::OlderThan, &age.words());
            }
            if newer {
                push(Ask::NewerThan, &age.words());
            }
            if older && newer {
                push(Ask::Unused, &age.words());
            }
        }
        if let Ok(size) = amount.parse::<Size>() {
            let [larger, smaller] = [less.is_none(), more.is_none()];
            if larger {
                push(Ask::LargerThan, &size.to_string());
            }
            if smaller {
                push(Ask::SmallerThan, &size.to_string());
            }
        }
    }
    if is_site(&lower) {
        push(Ask::From, &lower);
    }
    push(Ask::Name, query);
    push(Ask::Starts, query);
    push(Ask::NotName, query);
    push(Ask::Text, query);
    out.truncate(6);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_words_become_conditions() {
        let first = |query: &str| ideas(query).first().map(|idea| (idea.ask, idea.text.clone())).unwrap();
        let is = |ask: Ask, text: &str| (ask, text.to_owned());
        assert_eq!(first("pdf"), is(Ask::Type, ".pdf"));
        assert_eq!(first(".xyz"), is(Ask::Type, ".xyz"));
        assert_eq!(first("imag"), is(Ask::Type, "images"));
        assert_eq!(first("invoice"), is(Ask::Name, "invoice"));
        assert_eq!(first("not draft"), is(Ask::NotName, "draft"));
        assert_eq!(first("-pdf"), is(Ask::NotType, ".pdf"));
        assert_eq!(first("older than 30 days"), is(Ask::OlderThan, "30 days"));
        assert_eq!(first("under 2 weeks"), is(Ask::NewerThan, "2 weeks"));
        assert_eq!(first("not used for 2 days"), is(Ask::Unused, "2 days"));
        assert_eq!(first("not opened for 2 days"), is(Ask::Unused, "2 days"));
        assert_eq!(first("100mb"), is(Ask::LargerThan, "100 MB"));
        assert_eq!(first("< 1 MB"), is(Ask::SmallerThan, "1 MB"));
        assert_eq!(first("amazon.in"), is(Ask::From, "amazon.in"));
        assert_eq!(first("2026"), is(Ask::Name, "2026"));
        assert_eq!(first("everything").0, Ask::Every);
        assert_eq!(ideas("30 days")[1].ask, Ask::NewerThan);
        assert_eq!(ideas("  "), []);
    }
}
