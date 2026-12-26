//! Taking the leftovers of copying, downloading and saving again out of a name.

use std::sync::LazyLock;

use regex::Regex;

use super::dates;

fn regex(source: &str) -> Regex {
    Regex::new(source).expect("a valid regex")
}

/// `(1)` to `(9)`, `copy`, `copy 2`, `final` at the end. Other numbers in brackets stay, as in `Catch (22)`.
static LEFTOVER: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)^(?<rest>.*[^-_ ])(?:[-_ ]*\([1-9]\)|[-_ ]+copy(?:[-_ ]+\d{1,2})?|[-_ ]+final(?:[-_ ]?\d{1,2})?)$")
});
/// A version counts as a leftover only next to one, as in `final_v3`. `Contract v2` keeps it.
static VERSION: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)^(?<rest>.*[^-_ ])[-_ ]+v\d+(?:\.\d+)*$"));
static COPY_OF: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)^copy (?:\(\d{1,2}\) )?of (?<rest>.+)$"));
/// What systems add to the name of a copy: `copy`, `copy 2`, `- Copy (2)`, `(1)`, `(copy)`, `(3rd copy)`.
static COPY: LazyLock<Regex> = LazyLock::new(|| {
    regex(concat!(
        r"(?i)^(?<rest>.*[^-_ ])(?:[-_ ]*\(\d{1,2}\)|[-_ ]+copy(?:[-_ ]+\d{1,2})?",
        r"|[-_ ]*\((?:another |\d+(?:st|nd|rd|th) )?copy(?: \d{1,2})?\))$"
    ))
});

/// What cleaning takes off the end that can say which of two versions a file is.
static ENDS_OF_VERSIONS: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)^(?:[-_ ]+(?:final(?:[-_ ]?\d{1,2})?|v\d+(?:\.\d+)*|copy(?:[-_ ]+\d{1,2})?)|[-_ ]*\(\d\))+$")
});

/// Whether the new name is the old one without its `final` or `v3`, which may be all that tells it from another file.
pub(crate) fn drops_a_version(old: &str, new: &str) -> bool {
    let tail = old.to_lowercase().strip_prefix(&new.to_lowercase()).map(str::to_owned);
    tail.is_some_and(|tail| ENDS_OF_VERSIONS.is_match(&tail) && (tail.contains("final") || tail.contains(['v'])))
}

/// How many times a name, without its extension, says that it is a copy.
pub(crate) fn copy_marks(stem: &str) -> usize {
    std::iter::successors(without_copy_mark(stem.trim()), |rest| without_copy_mark(rest)).count()
}

/// The name without the last thing that says it is a copy, if something does.
pub(crate) fn without_copy_mark(stem: &str) -> Option<&str> {
    let found = COPY_OF.captures(stem).or_else(|| COPY.captures(stem))?;
    let rest = found.name("rest")?.as_str();
    (!is_a_kind_of_copy(rest, stem)).then_some(rest)
}

/// Whether `copy` is what the file is, as in `Hard copy` or `Fair Copy`, and not what a system added.
fn is_a_kind_of_copy(rest: &str, stem: &str) -> bool {
    let word = rest.rsplit([' ', '-', '_']).next().unwrap_or_default().to_lowercase();
    // `Hard copy 2` is the second of them.
    let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches([' ', '-', '_']);
    ["hard", "fair", "true", "carbon", "master", "soft"].contains(&word.as_str())
        && stem.to_lowercase().ends_with("copy")
}

/// The name without a leftover at its end, if it has one.
fn without_leftover(text: &str) -> Option<&str> {
    let shorter = LEFTOVER.captures(text)?.name("rest")?.as_str();
    (!is_a_kind_of_copy(shorter, text)).then_some(shorter)
}

/// Removes leftovers and writes dates one way. A name that is nothing else stays as it is.
pub(crate) fn clean(stem: &str) -> String {
    // Macs put a narrow space before AM and PM, and links have `%20`.
    let mut text = stem.replace(['\u{a0}', '\u{202f}'], " ");
    // A name with spaces didn't come from a link, so `Save 50%2026` means what it says.
    if !text.contains(' ') {
        text = text.replace("%20", " ");
    }
    let mut rest = text.trim();
    while let Some(found) = COPY_OF.captures(rest).and_then(|found| found.name("rest")) {
        rest = found.as_str();
    }
    let version = |text| Some(VERSION.captures(text)?.name("rest")?.as_str());
    let mut found_any = false;
    loop {
        rest = match (without_leftover(rest), version(rest)) {
            (Some(shorter), _) => shorter,
            (None, Some(shorter)) if found_any || without_leftover(shorter).is_some() => shorter,
            _ => break,
        };
        found_any = true;
    }

    let mut clean = String::new();
    let mut done = 0;
    for written in dates::find(rest) {
        clean += &rest[done..written.range.start];
        clean += &written.text();
        done = written.range.end;
    }
    clean += &rest[done..];
    while clean.contains("  ") {
        clean = clean.replace("  ", " ");
    }
    if clean.trim().is_empty() { stem.to_owned() } else { clean.trim().to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leftovers_go_and_the_rest_stays() {
        for (name, want) in [
            ("beach (1)", "beach"),
            ("beach copy", "beach"),
            ("beach copy 2", "beach"),
            ("beach - Copy (2)", "beach"),
            ("Copy of Copy of beach", "beach"),
            ("report_final_FINAL_v3", "report"),
            ("report v3 final", "report"),
            ("report-final2", "report"),
            ("  two   spaces ", "two spaces"),
            ("My%20File", "My File"),
            ("Screenshot 2026-12-02 at 09.14", "Screenshot 2026-12-02 09.14"),
            ("Screenshot 2026-12-02 at 5.40.12\u{202f}PM (2)", "Screenshot 2026-12-02 17.40.12"),
            ("Invoice 22 Dec 2026", "Invoice 2026-12-22"),
        ] {
            assert_eq!(clean(name), want, "{name}");
            assert_eq!(clean(want), want, "cleaning again changes nothing");
        }
    }

    #[test]
    fn words_that_only_look_like_leftovers_stay() {
        for name in ["Hard copy 2", "Save 50%2026"] {
            assert_eq!(without_copy_mark(name).unwrap_or(name), name, "{name}");
        }
        assert_eq!(clean("Hard copy 2"), "Hard copy 2");
        assert_eq!(clean("Save 50%2026"), "Save 50%2026");
    }

    #[test]
    fn copies_are_told_by_their_names() {
        for (name, want) in [
            ("beach", 0),
            ("copy", 0),
            ("(1)", 0),
            ("photocopy", 0),
            ("Dune (2021)", 0),
            ("beach final", 0),
            ("beach 2", 0),
            ("beach (1)", 1),
            ("beach copy", 1),
            ("beach_copy_2", 1),
            ("beach (copy)", 1),
            ("beach (another copy)", 1),
            ("beach (3rd copy)", 1),
            ("Copy of beach", 1),
            ("beach - Copy (2)", 2),
            ("Copy of Copy of beach", 2),
        ] {
            assert_eq!(copy_marks(name), want, "{name}");
        }
    }

    #[test]
    fn names_that_only_look_untidy_are_left_alone() {
        for name in [
            "Contract v2",
            "Dune (1984)",
            "Dune (2021)",
            "Catch (22)",
            "Hard copy",
            "Fair Copy",
            "final",
            "copy",
            "(1)",
            "__init__",
            "Finalists",
            "photocopy",
            "poster-draft",
            "beach 2",
            "Semifinal",
        ] {
            assert_eq!(clean(name), name);
        }
    }
}
