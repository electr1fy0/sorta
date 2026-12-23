//! Values taken from the words inside a file: the first date, and what follows given words.

use std::sync::LazyLock;

use regex::Regex;

use super::dates;

/// Longer than a name, a number or an amount of money.
const MAX_WORDS: usize = 8;

/// The first date written in the text, as `2026-03-14`.
pub(super) fn date(text: &str) -> Option<String> {
    let first = dates::find(text).into_iter().next()?;
    Some(first.date.to_string())
}

/// What is written after `label`, such as the `INV-204` of `Invoice No: INV-204`. It is a date or the rest
/// of the line, but only the first word of the line if that has a number in it. Capitals and spaces in the
/// label make no difference, as text that was read from a scan has its own.
pub(super) fn after(text: &str, label: &str) -> Option<String> {
    let words: Vec<String> = label.split_whitespace().map(regex::escape).collect();
    let (first, last) = (label.trim().chars().next()?, label.trim().chars().next_back()?);
    // `Total` isn't in `Subtotal`, nor `No` in `November`.
    let start = if first.is_alphanumeric() { r"\b" } else { "" };
    let end = if last.is_alphanumeric() { r"\b" } else { "" };
    let label = Regex::new(&format!("(?i){start}{}{end}", words.join(r"\s*"))).ok()?;
    label.find_iter(text).find_map(|found| value(&text[found.end()..]))
}

fn value(rest: &str) -> Option<String> {
    static GAP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\t| {3,}").expect("a valid regex"));
    let skip = |c: char| c.is_whitespace() || ":#.=-–—|".contains(c);
    // On the same line, or on the next if nothing is left of this one.
    let line = rest.trim_start_matches(skip).lines().next()?;
    // What is far to the right is another column.
    let line = GAP.split(line).next()?.trim();
    if let Some(written) = dates::find(line).into_iter().next().filter(|written| written.range.start == 0) {
        return Some(written.date.to_string());
    }
    let first = line.split_whitespace().next()?;
    let value = if first.chars().any(|c| c.is_ascii_digit()) {
        first.to_owned()
    } else {
        line.split_whitespace().take(MAX_WORDS).collect::<Vec<_>>().join(" ")
    };
    let value = value.trim_end_matches([',', ';', ':', '.']);
    value.chars().any(char::is_alphanumeric).then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_follow_their_words() {
        let text = "ACME Power\nInvoice No: INV-2041/7\tPage 1\nInvoice date:  14 March 2026\nBill to\nAsha Rao\n\
                    Subtotal 900.00\nTotal: 1,284.50 INR\nDue 03/14/2026.";
        for (label, want) in [
            ("Invoice No", "INV-2041/7"),
            ("INVOICE   no", "INV-2041/7"),
            ("Invoice  No.", ""),
            ("Invoice date", "2026-03-14"),
            ("Bill to", "Asha Rao"),
            ("Total", "1,284.50"),
            ("Due", "2026-03-14"),
            ("Invoice N", ""),
            ("Order", ""),
        ] {
            assert_eq!(after(text, label).unwrap_or_default(), want, "{label}");
        }
        assert_eq!(date(text).as_deref(), Some("2026-03-14"));
        assert_eq!(date("no dates here"), None);
    }
}
