//! The phrases that a sentence can be made of, for each language. `|` separates them, and `{}` is where someone's
//! own words, an age, a size or a website go.

use sorta_core::case::Case;
use sorta_core::i18n::Lang;

use super::Tag;
use crate::builder::Split;

mod chinese;
mod french;
mod german;
mod hindi;
mod japanese;
mod portuguese;
mod spanish;

pub(super) struct Lexicon {
    pub phrases: &'static [(Tag, &'static str)],
    /// Numbers written as words.
    pub numbers: &'static [(&'static str, u16)],
    /// The words for units of time, and what a rule calls them.
    pub units: &'static [(&'static str, &'static str)],
}

pub(super) fn of(lang: Lang) -> Lexicon {
    match lang {
        Lang::English => ENGLISH,
        Lang::Spanish => spanish::LEXICON,
        Lang::German => german::LEXICON,
        Lang::French => french::LEXICON,
        Lang::Portuguese => portuguese::LEXICON,
        Lang::Hindi => hindi::LEXICON,
        Lang::Japanese => japanese::LEXICON,
        Lang::Chinese => chinese::LEXICON,
    }
}

const ENGLISH: Lexicon = Lexicon {
    phrases: &[
        (
            Tag::Filler,
            "move|sort|put|file|files|all|all the|all my|any|the|my|these|those|them|they|that are|which are|that is|\
             that|which|are|is|please|i want to|a|an|also|i have|send",
        ),
        (Tag::And, "and|and also|and then|then|plus|&"),
        (Tag::Mostly, "mostly {}|that are mostly {}|with mostly {}"),
        (Tag::Or, "or|and/or"),
        (
            Tag::Not,
            "not|except|except for|but not|excluding|other than|but|without|that aren't|that are not|which aren't",
        ),
        (Tag::Kind("Images"), "images|image|pictures|picture|photos|photo|pics"),
        (Tag::Kind("Documents"), "documents|document|docs"),
        (Tag::Kind("Videos"), "videos|video|movies|movie|clips"),
        (Tag::Kind("Music"), "music|songs|song|audio|audio files"),
        (Tag::Kind("Archives"), "archives|archive|zips|zipped files"),
        (Tag::Kind("Installers"), "installers|installer"),
        (Tag::Screenshots, "screenshots|screenshot|screen shots|screen shot"),
        (Tag::Copies, "duplicates|duplicate|duplicate files|extra copies|extra copy|copies"),
        (Tag::Every, "everything|every file|all files|all my files|all of them|anything"),
        (Tag::Folders, "folders|folder"),
        (Tag::Empty, "empty folders|empty folder"),
        (
            Tag::Subfolders,
            "including subfolders|include subfolders|and subfolders|in subfolders|with subfolders|also in subfolders|\
             including folders inside|also in folders inside",
        ),
        (Tag::NoSubfolders, "not in subfolders|without subfolders|not in folders inside"),
        (
            Tag::Older,
            "older than {}|more than {} old|over {} old|{} old|{} or older|older than {} old|from more than {} ago|\
             more than {} ago",
        ),
        (
            Tag::Newer,
            "newer than {}|younger than {}|from last week{=1 week}|last week's{=1 week}|from yesterday{=1 day}|less than {} old|under {} old|from the last {}|from the past {}|\
             in the last {}|in the past {}|from last {}|from this past {}|last {}'s|the last {}|less than {} ago|\
             from the last {} or so",
        ),
        (
            Tag::Unused,
            "not used for {}|not used in {}|not opened for {}|not opened in {}|unused for {}|untouched for {}|\
             not touched for {}|not touched in {}|haven't opened in {}|haven't opened for {}|haven't used in {}|\
             haven't used for {}|i haven't opened in {}|i haven't used in {}|unopened for {}",
        ),
        (
            Tag::Larger,
            "larger than {}|bigger than {}|more than {}|over {}|above {}|at least {}|> {}|{} or larger|{} or bigger|\
             {} or more",
        ),
        (Tag::Smaller, "smaller than {}|less than {}|under {}|below {}|< {}|{} or smaller|{} or less"),
        (Tag::From, "from {}|downloaded from {}|came from {}|from the site {}|from the website {}"),
        (Tag::NotFrom, "not from {}|not downloaded from {}"),
        (
            Tag::Name,
            "named {}|called {}|name contains {}|name has {}|names containing {}|containing {}|that contain {}|\
             that contains {}|matching {}|with {} in the name|with {} in their name|with {} in their names|\
             with {} in name|whose name contains {}|whose name has {}|with name {}|with the name {}|with the word {}",
        ),
        (
            Tag::NotName,
            "not named {}|not called {}|without {} in the name|not containing {}|whose name doesn't contain {}|\
             with no {} in the name",
        ),
        (
            Tag::Starts,
            "starting with {}|starts with {}|that start with {}|beginning with {}|name starts with {}|\
             whose name starts with {}|names starting with {}",
        ),
        (
            Tag::Ends,
            "ending with {}|ending in {}|ends with {}|that end with {}|name ends with {}|whose name ends with {}|\
             names ending with {}",
        ),
        (
            Tag::Text,
            "mentioning {}|that mention {}|which mention {}|that say {}|saying {}|with text {}|containing the text {}|\
             with the text {}|text contains {}|with {} inside|with {} in the text|that have {} inside",
        ),
        (
            Tag::NotText,
            "not mentioning {}|that don't mention {}|without {} inside|without {} in the text|without the text {}",
        ),
        (Tag::Tagged, "tagged {}|with the tag {}|with tag {}|that are tagged {}"),
        (Tag::NotTagged, "not tagged {}|without the tag {}|without tag {}"),
        (
            Tag::Trash,
            "to trash|to the trash|to bin|to the bin|into the trash|in the trash|move to trash|move to the trash|\
             trash them|trash it|bin them|delete them|throw away|throw out|trash|delete|bin",
        ),
        (
            Tag::To,
            "to {}|to folder {}|to the folder {}|to the {} folder|into the {} folder|in the {} folder|\
             move to the {} folder|to a folder called {}|into a folder called {}|to a folder named {}|into {}|into folder {}|into the folder {}|move to {}|put in {}|\
             put into {}|put them in {}|in the folder {}|-> {}|\u{2192} {}|=> {}|goes to {}|go to {}|send to {}|in {}",
        ),
        (
            Tag::CopyTo,
            "copy to {}|and copy to {}|copy into {}|keep a copy in {}|with a copy in {}|back up to {}|backup to {}|\
             copy them to {}|and keep a copy in {}",
        ),
        (
            Tag::Label,
            "tag {}|tag as {}|tag them {}|tag them as {}|tag it {}|add tag {}|add the tag {}|add a tag {}|\
             mark as {}|label {}|label them {}",
        ),
        (Tag::RenameTo, "rename to {}|rename them to {}|rename as {}|rename it to {}|and rename to {}|name them {}"),
        (Tag::Rename, "rename"),
        (Tag::Replace, "replace {}"),
        (Tag::With, "with"),
        (
            Tag::Clean,
            "clean up the names|clean up names|clean the names|clean up their names|clean names|with clean names|\
             with a clean name|tidy up the names|clean up",
        ),
        (Tag::Case(Case::Lower), "lowercase|lower case|in lowercase|in lower case|lowercase names"),
        (Tag::Case(Case::Upper), "uppercase|upper case|in uppercase|in upper case|uppercase names"),
        (Tag::Case(Case::Title), "title case|in title case|title case names"),
        (Tag::Case(Case::Kebab), "kebab case|kebab-case|in kebab case|in kebab-case"),
        (Tag::Case(Case::Snake), "snake case|snake_case|in snake case|in snake_case"),
        (Tag::Case(Case::Camel), "camel case|camelcase|in camel case"),
        (Tag::Case(Case::Pascal), "pascal case|pascalcase|in pascal case"),
        (
            Tag::Split(Split::Year),
            "by year|yearly|in yearly folders|in a folder for each year|in folders by year|a folder for each year",
        ),
        (
            Tag::Split(Split::Month),
            "by month|monthly|in monthly folders|in a folder for each month|in folders by month|\
             a folder for each month",
        ),
        (
            Tag::Split(Split::Day),
            "by day|by date|daily|in daily folders|in a folder for each day|in folders by day|a folder for each day",
        ),
    ],
    numbers: &[
        ("a couple of", 2),
        ("a couple", 2),
        ("a few", 3),
        ("a", 1),
        ("an", 1),
        ("one", 1),
        ("two", 2),
        ("three", 3),
        ("four", 4),
        ("five", 5),
        ("six", 6),
        ("seven", 7),
        ("eight", 8),
        ("nine", 9),
        ("ten", 10),
        ("eleven", 11),
        ("twelve", 12),
    ],
    units: &[
        ("minute", "minutes"),
        ("minutes", "minutes"),
        ("min", "minutes"),
        ("mins", "minutes"),
        ("hour", "hours"),
        ("hours", "hours"),
        ("h", "hours"),
        ("day", "days"),
        ("days", "days"),
        ("d", "days"),
        ("week", "weeks"),
        ("weeks", "weeks"),
        ("w", "weeks"),
        ("month", "months"),
        ("months", "months"),
        ("year", "years"),
        ("years", "years"),
        ("y", "years"),
    ],
};
