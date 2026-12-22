//! Renaming files to a letter case, such as `My File.txt` to `my_file.txt`.

use std::str::FromStr;

use crate::Error;
use crate::paths::split_extension;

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

    /// Changes the name and keeps the extension.
    pub fn apply(self, filename: &str) -> String {
        let (stem, extension) = split_extension(filename);
        let words = words(stem);
        if words.is_empty() {
            return filename.to_owned();
        }
        let lower = |w: &String| w.to_lowercase();
        let upper = |w: &String| w.to_uppercase();
        let join = |each: &dyn Fn(&String) -> String, with: &str| words.iter().map(each).collect::<Vec<_>>().join(with);
        let stem = match self {
            Case::Snake => join(&lower, "_"),
            Case::Kebab => join(&lower, "-"),
            Case::Lower => join(&lower, " "),
            Case::Upper => join(&upper, "_"),
            Case::Title => join(&capitalize, " "),
            Case::Pascal => join(&capitalize, ""),
            Case::Camel => words[0].to_lowercase() + &words[1..].iter().map(capitalize).collect::<String>(),
        };
        stem + extension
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
    let mut chars = word.chars();
    chars
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase())
}

/// Splits at `_`, `-`, spaces and capitals: `parseHTTPRequest` is `parse`, `HTTP`, `Request`.
fn words(stem: &str) -> Vec<String> {
    let chars: Vec<char> = stem.chars().collect();
    let mut words = Vec::new();
    let mut word = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let separator = matches!(c, '_' | '-' | ' ');
        let starts_word = c.is_uppercase()
            && i > 0
            && (chars[i - 1].is_lowercase() || chars.get(i + 1).is_some_and(|next| next.is_lowercase()));
        if (separator || starts_word) && !word.is_empty() {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_case_keeps_the_extension() {
        let name = "My-File nameV2.PDF";
        for (case, want) in [
            (Case::Snake, "my_file_name_v2.PDF"),
            (Case::Kebab, "my-file-name-v2.PDF"),
            (Case::Camel, "myFileNameV2.PDF"),
            (Case::Pascal, "MyFileNameV2.PDF"),
            (Case::Upper, "MY_FILE_NAME_V2.PDF"),
            (Case::Lower, "my file name v2.PDF"),
            (Case::Title, "My File Name V2.PDF"),
        ] {
            assert_eq!(case.apply(name), want);
        }
    }

    #[test]
    fn a_run_of_capitals_is_one_word() {
        assert_eq!(Case::Snake.apply("parseHTTPRequest.go"), "parse_http_request.go");
    }

    #[test]
    fn names_without_words_are_left_alone() {
        assert_eq!(Case::Snake.apply("---.txt"), "---.txt");
    }

    #[test]
    fn letters_outside_ascii_work() {
        assert_eq!(Case::Snake.apply("ÉcoleNormale.txt"), "école_normale.txt");
        assert_eq!(Case::Pascal.apply("école normale.txt"), "ÉcoleNormale.txt");
    }
}
