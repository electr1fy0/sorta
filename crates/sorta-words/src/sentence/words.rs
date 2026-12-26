//! The phrases that a sentence can be made of, for each language. `|` separates them, and `{}` is where someone's
//! own words, an age, a size or a website go.

use sorta_core::case::Case;
use sorta_core::i18n::Lang;

use super::Tag;
use crate::Split;

mod chinese;
mod french;
mod german;
mod hindi;
mod japanese;
mod portuguese;
mod spanish;

pub(super) struct Lexicon {
    pub phrases: &'static [(Tag, &'static str)],
    /// What the system calls its own folders, and what they are called on disk.
    pub places: &'static [(&'static str, &'static str)],
    /// The verbs after which `in {}` says where files go.
    pub puts: &'static str,
    /// Words that say something about files that Sorta doesn't know, and so aren't looked for in names.
    pub small: &'static str,
    /// Verbs that leave files where they are when the others go to the Trash, as in `keep invoices`.
    pub keeps: &'static str,
    /// The same, said after the files.
    pub kept_after: &'static str,
    /// Ways to say a time that a rule can't ask exactly, so that nothing goes to the Trash by them.
    pub vague: &'static str,
    /// What can be before a folder to look in as well as before one to move to.
    pub loose: &'static str,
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
            Tag::In,
            "in {}|in my {}|in the {}|in the {} folder|in my {} folder|in folder {}|in the folder {}|inside {}|inside my {}|inside the {} folder|inside of {}|within {}|on {}|on my {}|on the {}|sitting in {}|sitting on my {}|located in {}|that are in {}|that are on my {}|{} only|only in {}|only on {}|just in {}",
        ),
        (
            Tag::InSaved,
            "from {}|from my {}|from the {}|from the {} folder|from my {} folder|from folder {}|from the folder {}|out of {}|out of my {}|off {}|off my {}|off the {}|{} folder|my {} folder|the {} folder|my {}|{}'s|under {}",
        ),
        (
            Tag::Everywhere,
            "everywhere|anywhere|in all folders|in all my folders|in every folder|in any folder|across all folders|across all my folders|from all folders|from all my folders|from every folder|from everywhere|in all of my folders",
        ),
        (Tag::Copy, "copy|back up"),
        (Tag::Refuse, "do not|don't|dont|never|please don't|not move|not sort|not put|not copy|not rename|doesn't"),
        (
            Tag::Every,
            "the rest|everything else|anything else|all else|all the rest|all others|all the others|the others",
        ),
        (Tag::Subfolders, "subfolders|subfolder|from subfolders|from the subfolders"),
        (Tag::NoSubfolders, "no subfolders|no sub-folders"),
        (Tag::Empty, "empty subfolders|empty subfolder"),
        (Tag::Not, "outside|outside of"),
        (
            Tag::Filler,
            "keeping|leave|leaving|spare|sparing|now|right now|if|when|thanks|thank you|for me|move|sort|put|file|files|all|all the|all my|any|the|my|these|those|them|they|that are|which are|that is|\
             that|which|are|is|please|i want to|a|an|also|i have|send|of|added|group|where is|where is my|where's|where's my|find my|organize|organise|gather|collect|transfer|relocate|shift|take|grab|get|get all|show|show me|find|find me|list|search|search for|look for|where are|where are my|what|every|each|can you|could you|let's|we|you|i|i've|just|only|stuff|things|items|ones|there|here|here's|saved|downloaded|i downloaded|that i downloaded|i saved|that i saved|have|some|over|now|again|keep|store|stick|place|drop|toss|dump|file away|also move",
        ),
        (Tag::And, "and|and also|and then|then|plus|&|as well as|and please|and move them|and put them"),
        (Tag::Mostly, "mostly {}|that are mostly {}|with mostly {}"),
        (Tag::Or, "or|and/or"),
        (
            Tag::Not,
            "not|except|except for|but not|but keep|but leave|excluding|other than|but|without|that aren't|that are not|which aren't|don't include|leave out|ignore|ignoring|minus|skip|apart from|besides|that isn't|which isn't",
        ),
        (Tag::Kind("Images"), "images|image|pictures|picture|photos|photo|pics|image files|photo files|pic"),
        (Tag::Kind("Documents"), "documents|document|docs"),
        (Tag::Kind("Videos"), "videos|video|movies|movie|clips|video files|clip|films|film"),
        (Tag::Kind("Music"), "music|songs|song|audio|audio files|mp3 files|music files|tracks"),
        (Tag::Kind("Archives"), "archives|archive|zips|zipped files|compressed files"),
        (Tag::Kind("Installers"), "installers|installer"),
        (Tag::Types(".docx, .doc, .pages, .odt"), "word documents|word docs|word files"),
        (
            Tag::Types(".xlsx, .xls, .csv, .numbers, .ods"),
            "spreadsheets|spreadsheet|excel files|excel sheets|excel spreadsheets",
        ),
        (
            Tag::Types(".pptx, .ppt, .key, .odp"),
            "presentations|presentation|slides|slide decks|powerpoints|powerpoint files|powerpoint presentations",
        ),
        (Tag::Types(".txt, .md, .rtf"), "text files|text documents"),
        (Tag::Types(".epub, .mobi, .azw3"), "ebooks|ebook|e-books"),
        (Tag::Screenshots, "screenshots|screenshot|screen shots|screen shot"),
        (
            Tag::Copies,
            "duplicates|duplicate|duplicate files|extra copies|extra copy|copies|duplicated files|double files",
        ),
        (Tag::Every, "everything|every file|all files|all my files|all of them|anything"),
        (Tag::Folders, "folders|folder"),
        (Tag::Empty, "empty folders|empty folder"),
        (
            Tag::Subfolders,
            "including subfolders|include subfolders|and subfolders|in subfolders|with subfolders|also in subfolders|\
             including folders inside|also in folders inside|and its subfolders|and their subfolders|and folders inside|even in subfolders",
        ),
        (Tag::NoSubfolders, "not in subfolders|without subfolders|not in folders inside"),
        (
            Tag::Older,
            "older than {}|more than {} old|over {} old|{} old|{} or older|older than {} old|from more than {} ago|\
             more than {} ago|over {} ago|from over {} ago|older then {}|more than {} ago|past {} old|at least {} old|not modified in {}|not changed in {}|before last week{=1 week}|older than last week{=1 week}|older than last month{=1 month}|older than last year{=1 year}|older than yesterday{=1 day}",
        ),
        (
            Tag::Newer,
            "newer than {}|younger than {}|from last week{=1 week}|last week's{=1 week}|from yesterday{=1 day}|less than {} old|under {} old|from the last {}|from the past {}|\
             in the last {}|in the past {}|from last {}|from this past {}|last {}'s|the last {}|less than {} ago|\
             from the last {} or so|today{=1 day}|from today{=1 day}|today's{=1 day}|yesterday{=1 day}|yesterday's{=1 day}|this week{=1 week}|from this week{=1 week}|this week's{=1 week}|last week{=1 week}|this month{=1 month}|from this month{=1 month}|this month's{=1 month}|last month{=1 month}|last month's{=1 month}|from last month{=1 month}|this year{=1 year}|from this year{=1 year}|this year's{=1 year}|within the last {}|within {}|added in the last {}|newer then {}|since yesterday{=1 day}|since last week{=1 week}|since last month{=1 month}|in the last week{=1 week}|in the past week{=1 week}",
        ),
        (
            Tag::Unused,
            "not used for {}|not used in {}|not opened for {}|not opened in {}|unused for {}|untouched for {}|\
             not touched for {}|not touched in {}|haven't opened in {}|haven't opened for {}|haven't used in {}|\
             haven't used for {}|i haven't opened in {}|i haven't used in {}|unopened for {}|i haven't touched in {}|haven't touched in {}|not opened since {}|i haven't opened for {}|that i haven't opened in {}|that i haven't used in {}|that i haven't touched in {}|never opened in {}",
        ),
        (
            Tag::Larger,
            "larger than {}|bigger than {}|more than {}|over {}|above {}|at least {}|> {}|{} or larger|{} or bigger|\
             {} or more|heavier than {}|larger then {}|bigger then {}|of at least {}|greater than {}|{} and up|{} and larger|{}+",
        ),
        (
            Tag::Smaller,
            "smaller than {}|less than {}|under {}|below {}|< {}|{} or smaller|{} or less|tinier than {}|smaller then {}|up to {}|at most {}|{} and smaller",
        ),
        (Tag::From, "from {}|downloaded from {}|came from {}|from the site {}|from the website {}"),
        (Tag::NotFrom, "not from {}|not downloaded from {}"),
        (
            Tag::Name,
            "named {}|called {}|name contains {}|name has {}|names containing {}|containing {}|that contain {}|\
             that contains {}|matching {}|with {} in the name|with {} in their name|with {} in their names|\
             with {} in name|whose name contains {}|whose name has {}|with name {}|with the name {}|with the word {}|that say {} in the name|that have {} in the name|having {} in the name|which contain {}|that are called {}|that are named {}|titled {}|with {} in the title|with {} in the filename|with {} in the file name",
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
             with the text {}|text contains {}|with {} inside|with {} in the text|that have {} inside|with {} in it|with {} in them|with {} inside|that have {} in them|about {}|that talk about {}|with the words {}|that contain the text {}|that contain the words {}",
        ),
        (
            Tag::NotText,
            "not mentioning {}|that don't mention {}|without {} inside|without {} in the text|without the text {}",
        ),
        (Tag::Tagged, "tagged {}|with the tag {}|with tag {}|that are tagged {}"),
        (Tag::NotTagged, "not tagged {}|without the tag {}|without tag {}"),
        (
            Tag::Trash,
            "to trash|to the trash|to trash folder|to the trash folder|to my trash|to bin|to the bin|into the trash|in the trash|move to trash|move to the trash|\
             trash them|trash it|bin them|delete them|throw away|throw out|trash|delete|bin|get rid of|remove|erase|clear out|chuck|bin all|send to trash|send to the trash|move them to trash|move them to the trash|put in the trash|put them in the trash|into trash|in trash|to the recycle bin|to recycle bin|to garbage|to the garbage",
        ),
        (
            Tag::To,
            "to {}|to folder {}|to the folder {}|to the {} folder|into the {} folder|in the {} folder|\
             move to the {} folder|to a folder called {}|into a folder called {}|to a folder named {}|into {}|into folder {}|into the folder {}|move to {}|put in {}|\
             put into {}|put them in {}|in the folder {}|-> {}|\u{2192} {}|=> {}|goes to {}|go to {}|send to {}|in {}|to my {} folder|into my {} folder|to {} folder|into {} folder|to my {}|into my {}|into the {}|to the {}|put them into {}|over to {}|onto {}|onto my {}|onto the {}|to a new folder {}|to a new folder called {}|into a new folder called {}|to a folder {}|in a folder called {}|in a folder named {}|in a new folder called {}|under {}|inside {}",
        ),
        (
            Tag::CopyTo,
            "copy to {}|and copy to {}|copy into {}|keep a copy in {}|with a copy in {}|back up to {}|backup to {}|\
             copy them to {}|and keep a copy in {}|copy them into {}|and copy them to {}|and back up to {}|and save a copy in {}|save a copy to {}",
        ),
        (
            Tag::ConvertTo,
            "convert to {}|convert them to {}|convert it to {}|and convert to {}|and convert them to {}|convert into {}|convert them into {}|turn into {}|turn them into {}|and turn them into {}|converted to {}",
        ),
        (Tag::Convert, "convert|turn"),
        (
            Tag::CompressTo,
            "compress into {}|compress to {}|compress them into {}|compress them to {}|compressed into {}|zip into {}|zip to {}|zip them into {}|zip up into {}",
        ),
        (Tag::Compress, "compress|compress them|compressed|zip up|zip them up|zip them"),
        (
            Tag::Leave,
            "leave|leave alone|alone|leave them alone|leave it alone|stay|stays|stay put|stays put|where they are|where it is|don't touch|do not touch",
        ),
        (
            Tag::Untag,
            "remove the tag {} from|remove tag {} from|remove the {} tag from|untag {} from|remove the tag {}|remove tag {}|remove the {} tag|untag {}|take off the tag {}|take off the {} tag",
        ),
        (
            Tag::Label,
            "tag {}|tag as {}|tag them {}|tag them as {}|tag it {}|add tag {}|add the tag {}|add a tag {}|\
             mark as {}|label {}|label them {}|and tag as {}|and tag them {}|and tag them as {}|and tag it {}|and tag it as {}|tag with {}|tag them with {}|and tag them with {}",
        ),
        (
            Tag::RenameTo,
            "rename to {}|rename them to {}|rename as {}|rename it to {}|and rename to {}|name them {}|and rename them to {}|and rename them {}|rename them {}|and name them {}",
        ),
        (Tag::Rename, "rename"),
        (Tag::Replace, "replace {}"),
        (Tag::With, "with"),
        (
            Tag::Clean,
            "clean up the names|clean up names|clean the names|clean up their names|clean names|with clean names|\
             with a clean name|tidy up the names",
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
            "by year|yearly|in yearly folders|in a folder for each year|in folders by year|a folder for each year|per year|sorted by year|grouped by year|for each year|split by year",
        ),
        (
            Tag::Split(Split::Month),
            "by month|monthly|in monthly folders|in a folder for each month|in folders by month|\
             a folder for each month|per month|sorted by month|grouped by month|for each month|split by month",
        ),
        (
            Tag::Split(Split::Day),
            "by day|by date|daily|in daily folders|in a folder for each day|in folders by day|a folder for each day|per day|sorted by date|grouped by date|sorted by day|split by day",
        ),
    ],
    places: &[],
    keeps: "keep|keeping|leave|leaving|spare|sparing",
    kept_after: "",
    vague: "yesterday|from yesterday|yesterday's|yesterday’s|last year|from last year|last year's|last year’s|last week|from last week|last week's|last week’s|since last week|last month|from last month|last month's|last month’s|since last month|since yesterday|this week|from this week|this week's|this week’s|this month|from this month|this month's|this month’s|this year|from this year|this year's|this year’s",
    puts: "put|stick|place|drop|store|keep|save|dump|file|file away|toss",
    small: "do|does|modified|created|changed|edited|updated|opened|dated|taken|received|make|makes|give|turn|set|change|lower|upper|save|names|include|includes|today|today's|yesterday|yesterday's|last|past|this|week|the|rest|else|outside|clean|tidy|declutter|fix|clear|empty|from|on|in|at|already|which|who|why|how|to|for|by|with|than|then|when|if|into|until|since|before|after|between|during|except|not|no|never|don't|doesn't|didn't|won't|old|older|oldest|new|newer|newest|recent|recently|latest|big|bigger|biggest|huge|large|larger|largest|heavy|small|smaller|smallest|tiny|unused|useless|unopened|first|second|half|size|age|date|name|rename|copy|convert|compress|zip up|unzip|email|share|print|open|play|edit|january|february|march|april|may|june|july|august|september|october|november|december|monday|tuesday|wednesday|thursday|friday|saturday|sunday|morning|evening|tonight|summer|winter|spring|autumn|me|him|her|someone|non|none|nothing|neither|nor|unless|most|exactly|need|want|use|wanted|used|should|did|does|undo",
    loose: "in|on|inside|under",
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
