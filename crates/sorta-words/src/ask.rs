//! What a rule can ask about a file, and how its folder is split up.

use sorta_core::conditions::Conditions;
use sorta_core::config::{Matcher, Place, split_words};
use sorta_core::i18n::tr;
use sorta_core::{Error, Result, n, t};

/// Something a rule can ask about a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    Name,
    NotName,
    Starts,
    Ends,
    Is,
    Pattern,
    Type,
    NotType,
    OlderThan,
    NewerThan,
    Unused,
    LargerThan,
    SmallerThan,
    From,
    NotFrom,
    Text,
    NotText,
    ExtraCopy,
    Mostly,
    OnlyHas,
    HasType,
    HasNoType,
    HasName,
    Empty,
    Tagged,
    NotTagged,
    Every,
}

impl Ask {
    pub const ALL: [Ask; 27] = [
        Ask::Name,
        Ask::NotName,
        Ask::Starts,
        Ask::Ends,
        Ask::Is,
        Ask::Pattern,
        Ask::Type,
        Ask::NotType,
        Ask::OlderThan,
        Ask::NewerThan,
        Ask::Unused,
        Ask::LargerThan,
        Ask::SmallerThan,
        Ask::From,
        Ask::NotFrom,
        Ask::Text,
        Ask::NotText,
        Ask::ExtraCopy,
        Ask::Mostly,
        Ask::OnlyHas,
        Ask::HasType,
        Ask::HasNoType,
        Ask::HasName,
        Ask::Empty,
        Ask::Tagged,
        Ask::NotTagged,
        Ask::Every,
    ];

    /// The first way to ask about each thing.
    pub const FIRST: [Ask; 11] = [
        Ask::Name,
        Ask::Type,
        Ask::OlderThan,
        Ask::LargerThan,
        Ask::From,
        Ask::Text,
        Ask::ExtraCopy,
        Ask::Mostly,
        Ask::Empty,
        Ask::Tagged,
        Ask::Every,
    ];

    /// Whether it can be asked about files, or about folders. Tags are only there on a Mac.
    pub fn fits(self, folders: bool) -> bool {
        match self.field() {
            // Only files are noted as they are opened.
            _ if self == Ask::Unused => !folders,
            "Name" | "Size" | "Age" | "Every file" => true,
            "Files inside" | "Is empty" => folders,
            "Tag" => sorta_core::HAS_TAGS,
            _ => !folders,
        }
    }

    pub fn field(self) -> &'static str {
        match self {
            Ask::Name | Ask::NotName | Ask::Starts | Ask::Ends | Ask::Is | Ask::Pattern => n!("Name"),
            Ask::Type | Ask::NotType => n!("Type"),
            Ask::OlderThan | Ask::NewerThan | Ask::Unused => n!("Age"),
            Ask::LargerThan | Ask::SmallerThan => n!("Size"),
            Ask::From | Ask::NotFrom => n!("Website"),
            Ask::Text | Ask::NotText => n!("Text inside"),
            Ask::ExtraCopy => n!("Is an extra copy"),
            Ask::Every => n!("Every file"),
            Ask::Mostly | Ask::OnlyHas | Ask::HasType | Ask::HasNoType | Ask::HasName => n!("Files inside"),
            Ask::Empty => n!("Is empty"),
            Ask::Tagged | Ask::NotTagged => n!("Tag"),
        }
    }

    /// What it says about the field.
    pub fn words(self) -> &'static str {
        match self {
            Ask::Name | Ask::Text => n!("contains"),
            Ask::NotName | Ask::NotText => n!("doesn't contain"),
            Ask::Starts => n!("starts with"),
            Ask::Ends => n!("ends with"),
            Ask::Is | Ask::Type | Ask::From | Ask::Tagged => n!("is"),
            Ask::Pattern => n!("matches pattern"),
            Ask::NotType | Ask::NotFrom | Ask::NotTagged => n!("is not"),
            Ask::OlderThan => n!("older than"),
            Ask::NewerThan => n!("newer than"),
            Ask::Unused => n!("not opened for"),
            Ask::LargerThan => n!("larger than"),
            Ask::SmallerThan => n!("smaller than"),
            Ask::Mostly => n!("mostly"),
            Ask::OnlyHas => n!("all"),
            Ask::HasType => n!("some"),
            Ask::HasNoType => n!("none"),
            Ask::HasName => n!("named"),
            Ask::ExtraCopy | Ask::Every | Ask::Empty => "",
        }
    }

    /// The ways to ask about the same thing.
    pub fn others(self) -> impl Iterator<Item = Ask> {
        Ask::ALL.into_iter().filter(move |other| other.field() == self.field())
    }

    pub fn placeholder(self) -> &'static str {
        match self {
            Ask::Name | Ask::Starts | Ask::Ends | Ask::Is => t!("invoice, receipt"),
            Ask::NotName => t!("draft"),
            Ask::Pattern => r"^IMG_\d+",
            Ask::Type | Ask::NotType => t!(".pdf, images"),
            Ask::OlderThan | Ask::NewerThan => t!("30 days"),
            Ask::Unused => t!("2 days"),
            Ask::LargerThan => "100 MB",
            Ask::SmallerThan => "1 MB",
            Ask::From | Ask::NotFrom => "example.com",
            Ask::Text | Ask::NotText => t!("account statement"),
            Ask::ExtraCopy | Ask::Every | Ask::Empty => "",
            Ask::OnlyHas => tr(n!("images##kind")),
            Ask::HasType => t!(".psd, videos"),
            Ask::HasNoType => tr(n!("documents##kind")),
            Ask::HasName => t!("invoice"),
            Ask::Mostly => t!("images, videos"),
            Ask::Tagged | Ask::NotTagged => t!("Red, Work"),
        }
    }

    /// Whether there is something to fill in.
    pub fn takes_text(self) -> bool {
        !matches!(self, Ask::ExtraCopy | Ask::Every | Ask::Empty)
    }

    /// Whether it takes words with commas between them. An age or a size is only one.
    pub fn takes_words(self) -> bool {
        let is_one = matches!(self.field(), "Age" | "Size") || self == Ask::Pattern;
        self.takes_text() && !is_one
    }

    /// Where in a name its words have to be, if that matters.
    pub fn place(self) -> Option<Place> {
        match self {
            Ask::Starts => Some(Place::Start),
            Ask::Ends => Some(Place::End),
            Ask::Is => Some(Place::Whole),
            _ => None,
        }
    }
}

/// Whether the folder gets a subfolder for each month, and so on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Split {
    #[default]
    None,
    Year,
    Month,
    Day,
}

impl Split {
    pub const ALL: [Split; 4] = [Split::None, Split::Year, Split::Month, Split::Day];

    pub fn label(self) -> &'static str {
        match self {
            Split::None => n!("All in one folder"),
            Split::Year => n!("A folder for each year"),
            Split::Month => n!("A folder for each month"),
            Split::Day => n!("A folder for each day"),
        }
    }

    /// What it adds to the folder.
    pub fn ending(self) -> &'static str {
        match self {
            Split::None => "",
            Split::Year => "/{year}",
            Split::Month => "/{year}-{month}",
            Split::Day => "/{date}",
        }
    }

    /// Takes the subfolder off a folder. Any other way to write dates stays as it is.
    pub fn of(folder: &str) -> (&str, Split) {
        let found = Split::ALL[1..].iter().find_map(|split| {
            let base = folder.strip_suffix(split.ending())?;
            (!base.is_empty() && !base.contains('{')).then_some((base, *split))
        });
        found.unwrap_or((folder, Split::None))
    }
}

/// What the conditions say. A line that is still empty is a mistake once the rule is finished.
pub fn question(asks: &[(Ask, String)], any: bool, finished: bool) -> Result<(Vec<Vec<Matcher>>, Conditions)> {
    let bad = |message: String| Error::new("invalid_condition", message);
    fn once<T>(slot: &mut Option<T>, value: T, ask: Ask) -> Result<()> {
        if slot.replace(value).is_some() {
            let message = t!("there are two lines for \u{201c}{name}\u{201d}", name = tr(ask.words()));
            return Err(Error::new("invalid_condition", message));
        }
        Ok(())
    }
    let mut words = Vec::new();
    let mut only_if = Conditions { any, ..Conditions::default() };
    let mut ruled_out = 0;
    for (ask, text) in asks {
        let (ask, text) = (*ask, text.trim());
        if ask == Ask::Every {
            words.push(Matcher::list("*")?);
            continue;
        }
        if ask == Ask::ExtraCopy {
            only_if.extra_copy = true;
            continue;
        }
        if ask == Ask::Empty {
            only_if.empty = true;
            continue;
        }
        // Only commas are no words, and without them the line would ask nothing.
        if text.is_empty() || ask.takes_words() && split_words(text).next().is_none() {
            if finished {
                let name = format!("{} {}", tr(ask.field()), tr(ask.words()));
                return Err(bad(t!("fill in \u{201c}{name}\u{201d}, or remove it", name = name)));
            }
            continue;
        }
        let list = || split_words(text).map(str::to_owned);
        match ask {
            Ask::Name => words.push(Matcher::list(text)?),
            Ask::Type => words.push(Matcher::types(text)?),
            Ask::NotName | Ask::NotType => {
                let not = if ask == Ask::NotName { Matcher::list(text)? } else { Matcher::types(text)? };
                if any && not.len() > 1 {
                    let message = t!("with \u{201c}Any of them\u{201d}, a line can only rule out one word or type");
                    return Err(bad(message.to_owned()));
                }
                // On two lines too: one of the two fits every file.
                ruled_out += not.len();
                if any && ruled_out > 1 {
                    let message = t!("with \u{201c}Any of them\u{201d}, only one word or type can be ruled out");
                    return Err(bad(message.to_owned()));
                }
                words.extend(not.into_iter().map(|word| vec![Matcher { negate: true, ..word }]));
            }
            Ask::Starts | Ask::Ends | Ask::Is => {
                let place = ask.place().unwrap_or(Place::Start);
                words.push(split_words(text).map(|word| Matcher::at(place, word)).collect::<Result<_>>()?);
            }
            Ask::Pattern => words.push(vec![Matcher::regex(text)?]),
            Ask::OlderThan => once(&mut only_if.older_than, text.parse()?, ask)?,
            Ask::NewerThan => once(&mut only_if.newer_than, text.parse()?, ask)?,
            Ask::Unused => once(&mut only_if.unused_for, text.parse()?, ask)?,
            Ask::LargerThan => once(&mut only_if.larger_than, text.parse()?, ask)?,
            Ask::SmallerThan => once(&mut only_if.smaller_than, text.parse()?, ask)?,
            Ask::From | Ask::NotFrom | Ask::Text | Ask::NotText => {
                let (words, joins) = match ask {
                    Ask::From => (&mut only_if.from, any),
                    Ask::NotFrom => (&mut only_if.not_from, !any),
                    Ask::Text => (&mut only_if.text, any),
                    _ => (&mut only_if.not_text, !any),
                };
                if !words.is_empty() && !joins {
                    let name = format!("{} {}", tr(ask.field()), tr(ask.words()));
                    return Err(bad(t!("put the words for \u{201c}{name}\u{201d} in one line", name = name)));
                }
                words.extend(list());
            }
            Ask::Mostly => {
                if !only_if.mostly.is_empty() {
                    return Err(bad(t!("put the types for \u{201c}Mostly\u{201d} in one line").to_owned()));
                }
                only_if.mostly = Matcher::types(text)?.iter().map(Matcher::text).collect();
            }
            Ask::OnlyHas => only_if.only_has.extend(Matcher::types(text)?.iter().map(Matcher::text)),
            Ask::HasType => only_if.has_type.extend(Matcher::types(text)?.iter().map(Matcher::text)),
            Ask::HasNoType => only_if.has_no_type.extend(Matcher::types(text)?.iter().map(Matcher::text)),
            Ask::HasName => only_if.has_name.extend(list()),
            Ask::Tagged => only_if.tags.extend(list()),
            Ask::NotTagged => only_if.not_tags.extend(list()),
            Ask::ExtraCopy | Ask::Every | Ask::Empty => {}
        }
    }
    Ok((words, only_if))
}
#[cfg(test)]
mod leftover_tests {
    use super::*;

    #[test]
    fn a_line_of_commas_is_empty_and_two_exclusions_dont_take_everything() {
        for ask in [Ask::Name, Ask::Type, Ask::From, Ask::Text] {
            assert!(question(&[(ask, ", ,".to_owned())], false, true).is_err(), "{ask:?}");
        }
        let not = |word: &str| (Ask::NotName, word.to_owned());
        assert!(question(&[not("a"), not("b")], true, true).is_err());
        assert!(question(&[not("a"), not("b")], false, true).is_ok());
    }
}
