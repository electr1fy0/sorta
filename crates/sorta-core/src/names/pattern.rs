//! Patterns such as `{date} {place|name}`.

use crate::t;
use std::fmt;

use crate::{Error, Result};

/// Something that a pattern can put in a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Block {
    Name,
    Number,
    Date,
    Time,
    Year,
    Month,
    Day,
    Folder,
    Place,
    Region,
    Country,
    Camera,
    Artist,
    Album,
    Title,
    Track,
    Author,
    /// The first date written in the file.
    FoundDate,
    /// What is written after some words in the file, written `{after:Invoice No}`. The number says which
    /// words of its pattern.
    After(u8),
}

impl Block {
    /// Every block that is a word on its own.
    pub const ALL: [Block; 18] = [
        Block::Name,
        Block::Number,
        Block::Date,
        Block::Time,
        Block::Year,
        Block::Month,
        Block::Day,
        Block::Folder,
        Block::Place,
        Block::Region,
        Block::Country,
        Block::Camera,
        Block::Artist,
        Block::Album,
        Block::Title,
        Block::Track,
        Block::Author,
        Block::FoundDate,
    ];

    /// The word between the braces.
    pub fn word(self) -> &'static str {
        match self {
            Block::Name => "name",
            Block::Number => "number",
            Block::Date => "date",
            Block::Time => "time",
            Block::Year => "year",
            Block::Month => "month",
            Block::Day => "day",
            Block::Folder => "folder",
            Block::Place => "place",
            Block::Region => "region",
            Block::Country => "country",
            Block::Camera => "camera",
            Block::Artist => "artist",
            Block::Album => "album",
            Block::Title => "title",
            Block::Track => "track",
            Block::Author => "author",
            Block::FoundDate => "found date",
            Block::After(_) => "after",
        }
    }

    /// Whether the value comes from the words inside the file.
    pub(crate) fn needs_text(self) -> bool {
        matches!(self, Block::FoundDate | Block::After(_))
    }

    /// Whether the value comes from the file's date.
    pub(crate) fn is_date(self) -> bool {
        matches!(self, Block::Date | Block::Time | Block::Year | Block::Month | Block::Day)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Part {
    Text(String),
    /// The first of these that a file has.
    Blocks(Vec<Block>),
    /// A counter with at least this many digits.
    Number(usize),
}

/// How to make a name. The ending of the file, such as `.pdf`, is not part of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    text: String,
    pub(crate) parts: Vec<Part>,
    /// The words of each [`Block::After`].
    pub(crate) labels: Vec<String>,
}

impl Pattern {
    pub fn parse(text: &str) -> Result<Self> {
        let bad = |message: String| Error::new("invalid_pattern", message);
        let text = text.trim();
        let mut parts = Vec::new();
        let mut labels = Vec::new();
        let mut rest = text;
        while !rest.is_empty() {
            let (plain, after) = rest.split_once('{').map_or((rest, None), |(plain, after)| (plain, Some(after)));
            if plain.contains('}') {
                return Err(bad(t!("there is a } without a { before it").into()));
            }
            if let Some(c) = plain.chars().find(|c| c.is_control() || "/\\:*?\"<>|".contains(*c)) {
                return Err(bad(t!("a file name can't have {character} in it", character = format!("{c:?}"))));
            }
            if !plain.is_empty() {
                parts.push(Part::Text(plain.to_owned()));
            }
            let Some(after) = after else { break };
            let (inside, after) = after.split_once('}').ok_or_else(|| bad(t!("a { needs a } after it").into()))?;
            parts.push(parse_block(inside, &mut labels).map_err(bad)?);
            rest = after;
        }
        if parts.is_empty() {
            return Err(bad(t!("the pattern is empty").into()));
        }
        Ok(Pattern { text: text.to_owned(), parts, labels })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub(crate) fn blocks(&self) -> impl Iterator<Item = Block> {
        self.parts
            .iter()
            .flat_map(|part| match part {
                Part::Text(_) => &[][..],
                Part::Blocks(blocks) => blocks,
                Part::Number(_) => &[Block::Number],
            })
            .copied()
    }

    /// Fills in made-up values, to show what names look like. Where a file could use one of several blocks, the
    /// first counts.
    pub fn sample(&self, value: impl Fn(Block) -> String) -> String {
        let fill = |part: &Part| match part {
            Part::Text(text) => text.clone(),
            Part::Blocks(blocks) => blocks.first().map(|block| value(*block)).unwrap_or_default(),
            Part::Number(digits) => format!("{:0digits$}", 1),
        };
        self.parts.iter().map(fill).collect()
    }

    pub(crate) fn has(&self, block: Block) -> bool {
        self.blocks().any(|other| other == block)
    }
}

impl fmt::Display for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl std::str::FromStr for Pattern {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        Pattern::parse(text)
    }
}

fn parse_block(inside: &str, labels: &mut Vec<String>) -> std::result::Result<Part, String> {
    let inside = inside.trim();
    if let Some(digits) = inside.to_lowercase().strip_prefix("number") {
        let digits = match digits.trim().strip_prefix(':') {
            Some(digits) => digits.trim().parse().ok().filter(|digits| (1..=9).contains(digits)),
            None if digits.trim().is_empty() => Some(3),
            None => None,
        };
        return digits
            .map(Part::Number)
            .ok_or_else(|| t!("write a number as {number}, or {number:2} for 01").to_owned());
    }
    let mut block = |written: &str| {
        let written = written.trim();
        let word = written.to_lowercase();
        if let Some((start, label)) = written.split_once(':')
            && start.trim().eq_ignore_ascii_case("after")
        {
            let label = label.trim();
            if label.is_empty() || label.contains('{') {
                return Err(t!("write the words that come before the value, as in {after:Invoice No}").to_owned());
            }
            let number = u8::try_from(labels.len()).map_err(|_| t!("there are too many {after:} blocks").to_owned())?;
            labels.push(label.to_owned());
            return Ok(Block::After(number));
        }
        Block::ALL.into_iter().find(|block| block.word() == word && *block != Block::Number).ok_or_else(|| {
            let words: Vec<_> = Block::ALL.iter().map(|block| block.word()).collect();
            t!(
                "there is no {block}. You can use {blocks} and after:WORDS",
                block = format!("{{{word}}}"),
                blocks = words.join(", ")
            )
        })
    };
    inside.split('|').map(&mut block).collect::<std::result::Result<_, _>>().map(Part::Blocks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_are_read_and_mistakes_explained() {
        let pattern = Pattern::parse(" {date} { Place | name } - {number:2}").unwrap();
        assert_eq!(pattern.as_str(), "{date} { Place | name } - {number:2}");
        assert_eq!(pattern.parts[2], Part::Blocks(vec![Block::Place, Block::Name]));
        assert_eq!(pattern.parts[4], Part::Number(2));
        assert_eq!(pattern.sample(|block| block.word().to_uppercase()), "DATE PLACE - 01");
        assert!(pattern.has(Block::Number) && !pattern.has(Block::Time));

        for (bad, says) in [
            ("", "empty"),
            ("{nam}", "there is no {nam}. You can use name, number, date"),
            ("{date", "needs a }"),
            ("date}", "without a {"),
            ("{place|}", "there is no {}"),
            ("{number:0}", "{number:2}"),
            ("{numbers}", "{number:2}"),
            ("{artist}/{title}", "can't have '/'"),
        ] {
            let error = Pattern::parse(bad).unwrap_err();
            assert_eq!(error.code, "invalid_pattern");
            assert!(error.message.contains(says), "{bad}: {error}");
        }
    }
}
