//! Renaming files to a letter case, such as `My File.txt` to `my_file.txt`.

use std::str::FromStr;

use crate::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
    Snake,
    Kebab,
    Camel,
    Pascal,
    Upper,
    Lower,
    Title,
}

impl Case {
    pub fn as_str(self) -> &'static str {
        match self {
            Case::Snake => "snake",
            Case::Kebab => "kebab",
            Case::Camel => "camel",
            Case::Pascal => "pascal",
            Case::Upper => "upper",
            Case::Lower => "lower",
            Case::Title => "title",
        }
    }

    /// Changes a name, which must not have its ending, such as `.pdf`.
    pub fn apply(self, stem: &str) -> String {
        let words = words(stem);
        if words.is_empty() {
            return stem.to_owned();
        }
        let lower = |w: &String| w.to_lowercase();
        let upper = |w: &String| w.to_uppercase();
        let join = |each: &dyn Fn(&String) -> String, with: &str| words.iter().map(each).collect::<Vec<_>>().join(with);
        match self {
            Case::Snake => join(&lower, "_"),
            Case::Kebab => join(&lower, "-"),
            Case::Lower => join(&lower, " "),
            Case::Upper => join(&upper, "_"),
            Case::Title => join(&capitalize, " "),
            Case::Pascal => join(&capitalize, ""),
            Case::Camel => words[0].to_lowercase() + &words[1..].iter().map(capitalize).collect::<String>(),
        }
    }

    /// What goes between two words.
    pub(crate) fn separator(self) -> &'static str {
        match self {
            Case::Snake | Case::Upper => "_",
            Case::Kebab => "-",
            Case::Lower | Case::Title => " ",
            Case::Camel | Case::Pascal => "",
        }
    }

    pub(crate) fn joins_words(self) -> bool {
        self.separator().is_empty()
    }
}

impl FromStr for Case {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Error> {
        Ok(match s.trim().to_lowercase().as_str() {
            "snake" => Case::Snake,
            "kebab" => Case::Kebab,
            "camel" => Case::Camel,
            "pascal" => Case::Pascal,
            "upper" => Case::Upper,
            "lower" => Case::Lower,
            "title" => Case::Title,
            _ => {
                return Err(Error::new(
                    "invalid_request",
                    format!(
                        "unknown case type {s:?}: valid options are snake, kebab, camel, pascal, upper, lower, title"
                    ),
                ));
            }
        })
    }
}

// Takes `&String` so it can be passed straight to `map`.
#[allow(clippy::ptr_arg)]
fn capitalize(word: &String) -> String {
    if let Some(rest) = word.strip_prefix("Mc").filter(|rest| rest.starts_with(char::is_uppercase)) {
        return format!("Mc{}", capitalize(&rest.to_owned()));
    }
    // `iPhone` and `eBay` are written that way.
    let mut start = word.chars();
    if start.next().is_some_and(char::is_lowercase) && start.next().is_some_and(char::is_uppercase) {
        return word.clone();
    }
    let mut out = String::new();
    for (i, c) in word.chars().enumerate() {
        // The `A` of `Q&A` stays.
        if i == 0 || out.ends_with('&') && c.is_uppercase() {
            out.extend(c.to_uppercase());
        } else {
            out.extend(c.to_lowercase());
        }
    }
    out
}

/// Splits at `_`, `-`, spaces and capitals: `parseHTTPRequest` is `parse`, `HTTP`, `Request`.
/// A date such as `2026-12-22` is one word.
fn words(stem: &str) -> Vec<String> {
    let chars: Vec<char> = stem.chars().collect();
    let mut words = Vec::new();
    let mut word = String::new();
    let mut date_end = 0;
    for (i, &c) in chars.iter().enumerate() {
        if i >= date_end && starts_date(&chars[i..]) && (i == 0 || !chars[i - 1].is_ascii_digit()) {
            date_end = i + 10;
        }
        if i < date_end {
            word.push(c);
            continue;
        }
        let separator = matches!(c, '_' | '-' | ' ');
        let starts_word = c.is_uppercase()
            && i > 0
            && (chars[i - 1].is_lowercase() || chars.get(i + 1).is_some_and(|next| next.is_lowercase()));
        // Not in `McDonald` or `iPhone`, which are one word each.
        let first = word == "Mc" || word.len() == 1 && word.starts_with(|c: char| "ie".contains(c));
        if (separator || starts_word && !first) && !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
        if !separator {
            word.push(c);
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

fn starts_date(chars: &[char]) -> bool {
    let shape = "dddd-dd-dd".chars();
    chars.len() >= 10
        && shape.zip(chars).all(|(want, c)| if want == 'd' { c.is_ascii_digit() } else { *c == want })
        && !chars.get(10).is_some_and(char::is_ascii_digit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_case_joins_words_its_own_way() {
        let name = "My-File nameV2";
        for (case, want) in [
            (Case::Snake, "my_file_name_v2"),
            (Case::Kebab, "my-file-name-v2"),
            (Case::Camel, "myFileNameV2"),
            (Case::Pascal, "MyFileNameV2"),
            (Case::Upper, "MY_FILE_NAME_V2"),
            (Case::Lower, "my file name v2"),
            (Case::Title, "My File Name V2"),
        ] {
            assert_eq!(case.apply(name), want);
        }
    }

    #[test]
    fn a_run_of_capitals_is_one_word() {
        assert_eq!(Case::Snake.apply("parseHTTPRequest"), "parse_http_request");
    }

    #[test]
    fn names_that_have_a_capital_inside_stay_one_word() {
        assert_eq!(Case::Title.apply("McDonald's receipt"), "McDonald's Receipt");
        assert_eq!(Case::Title.apply("iPhone photos"), "iPhone Photos");
        assert_eq!(Case::Title.apply("Q&A notes"), "Q&A Notes");
        assert_eq!(Case::Kebab.apply("McDonald's iPhone"), "mcdonald's-iphone");
    }

    #[test]
    fn names_without_words_are_left_alone() {
        assert_eq!(Case::Snake.apply("---"), "---");
    }

    #[test]
    fn a_date_stays_in_one_piece() {
        assert_eq!(Case::Title.apply("2026-12-22 my trip"), "2026-12-22 My Trip");
        assert_eq!(Case::Snake.apply("trip-2026-12-22"), "trip_2026-12-22");
        assert_eq!(Case::Lower.apply("12026-12-22"), "12026 12 22");
    }

    #[test]
    fn letters_outside_ascii_work() {
        assert_eq!(Case::Snake.apply("ÉcoleNormale"), "école_normale");
        assert_eq!(Case::Pascal.apply("école normale"), "ÉcoleNormale");
    }
}
