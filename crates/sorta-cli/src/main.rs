//! The `sorta` command. `guide.txt` describes it for scripts and agents.

mod commands;
mod config;
mod output;
mod run;
mod update;

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use sorta_core::Error;
use sorta_core::case::Case;
use sorta_core::names::{FileType, Pattern};

use crate::output::Output;

#[derive(Parser)]
#[command(
    name = "sorta",
    version,
    about = "Sort folders by rule, set aside duplicates and undo it all",
    after_help = "Agents and scripts: run `sorta guide`."
)]
struct Cli {
    #[command(flatten)]
    global: Global,
    #[command(subcommand)]
    command: Command,
}

#[derive(Args, Clone)]
pub struct Global {
    /// Print one line of JSON and never ask anything
    #[arg(long, global = true)]
    json: bool,
    /// Go ahead without asking
    #[arg(long, short, global = true)]
    yes: bool,
    /// Only show what would change
    #[arg(long, global = true, conflicts_with = "yes")]
    dry_run: bool,
    /// Go ahead in a project or an app, which Sorta otherwise leaves alone
    #[arg(long, global = true)]
    anyway: bool,
    /// Use this rules file
    #[arg(long, global = true, value_name = "FILE")]
    config_path: Option<PathBuf>,
    /// Also look into subfolders
    #[arg(long, short, global = true)]
    recursive: bool,
    /// How many levels of subfolders to look into
    #[arg(long, global = true, value_name = "N", conflicts_with = "recursive")]
    recurse_level: Option<usize>,
}

/// The steps happen in this order: clean, find, pattern, case.
#[derive(Args)]
#[group(required = true, multiple = true)]
struct Names {
    /// Remove leftovers such as "(1)", "copy" and "final_v3", and write dates as 2026-12-22
    #[arg(long)]
    clean: bool,
    /// Text to look for in names
    #[arg(long, value_name = "TEXT")]
    find: Option<String>,
    /// What to put there. Without it, the text is removed
    #[arg(long, value_name = "TEXT", requires = "find")]
    replace: Option<String>,
    /// Read --find as a regular expression. --replace may use ${1}
    #[arg(long, requires = "find")]
    regex: bool,
    /// Such as "{date} {name}". `sorta guide` lists the blocks
    #[arg(long, value_name = "PATTERN")]
    pattern: Option<Pattern>,
    /// A pattern that suits these files, for these files only
    #[arg(long, value_enum, conflicts_with = "pattern")]
    preset: Option<Preset>,
    /// snake, kebab, camel, pascal, upper, lower or title
    #[arg(long)]
    case: Option<Case>,
    /// Only photos (and videos), music or documents
    #[arg(long = "type", value_name = "TYPE")]
    files: Option<FileType>,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Preset {
    /// "{date} {place|name}"
    Photos,
    /// "{artist} - {title}"
    Music,
    /// "{date} {title|name}"
    Documents,
}

#[derive(Subcommand)]
enum Command {
    /// Move files into folders by rule
    #[command(visible_aliases = ["s", "organize"])]
    Sort {
        dir: PathBuf,
        /// Use these rules, such as "Images = .jpg, .png; Docs = .pdf"
        #[arg(long, value_name = "RULES")]
        inline: Option<String>,
    },
    /// Set aside extra copies of identical files, or move them to the Trash
    #[command(visible_aliases = ["dd", "dedupe", "dupl"])]
    Duplicates {
        dir: PathBuf,
        /// Which copy to keep, by group id
        #[arg(long, value_name = "GROUP=PATH")]
        keep: Vec<String>,
        /// Move the extra copies to the Trash instead of setting them aside
        #[arg(long)]
        trash: bool,
        /// Delete the extra copies for good
        #[arg(long, conflicts_with = "trash")]
        nuke: bool,
    },
    /// Rename files by pattern, by their details, or by cleaning up their names
    #[command(visible_alias = "rn")]
    Rename {
        dir: PathBuf,
        #[command(flatten)]
        names: Names,
    },
    /// Move and rename the files you list, as JSON: {"old path": "new path"}
    #[command(visible_alias = "mv")]
    Move {
        dir: PathBuf,
        /// The file with the list. Without it, the list is read from standard input
        list: Option<PathBuf>,
    },
    /// Apply a preview
    Apply {
        token: String,
        /// Only these changes
        #[arg(long, value_name = "ID", value_delimiter = ',')]
        only: Option<Vec<String>>,
    },
    /// Put files back
    #[command(visible_aliases = ["u", "revert"])]
    Undo {
        /// Undo the last change to this folder
        dir: Option<PathBuf>,
        /// Undo this change
        #[arg(long)]
        id: Option<String>,
    },
    /// Show past changes
    #[command(visible_aliases = ["log", "ls"])]
    History {
        dir: Option<PathBuf>,
        /// One plain line per change
        #[arg(long)]
        oneline: bool,
    },
    /// Put files back after a crash
    Recover {
        /// Leave files where they are and stop asking
        #[arg(long)]
        dismiss: bool,
    },
    /// Show and change the rules of a folder
    #[command(visible_aliases = ["conf", "cfg", "settings"])]
    Config {
        /// The folder whose rules these are
        #[arg(long = "in", value_name = "DIR", default_value = ".", global = true)]
        within: PathBuf,
        #[command(subcommand)]
        command: config::Command,
    },
    /// List the largest files
    #[command(visible_aliases = ["lrg", "top", "big"])]
    Large {
        dir: PathBuf,
        #[arg(long, short = 'n', default_value_t = 5)]
        count: usize,
    },
    /// Explain why a file is left alone
    CheckIgnore {
        #[arg(value_names = ["DIR", "PATH"], num_args = 1..=2, required = true)]
        paths: Vec<PathBuf>,
    },
    /// Explain this tool to an agent
    Guide,
    /// Print the skill that teaches an agent to use this tool, to save as sorta/SKILL.md
    Skill,
    /// Install the latest version, also of the app if this came with it
    Update,
    /// The app runs this on Windows to replace itself
    #[command(hide = true)]
    FinishUpdate {
        app: PathBuf,
        setup: PathBuf,
        version: semver::Version,
        #[arg(last = true)]
        args: Vec<std::ffi::OsString>,
    },
    /// Print the version
    Version,
}

fn main() {
    let cli = Cli::try_parse().unwrap_or_else(|error| {
        let is_error = error.use_stderr();
        if is_error && std::env::args().any(|arg| arg == "--json") {
            let text = error.to_string();
            let message = text.trim_start_matches("error: ").lines().next().unwrap_or_default();
            Output { json: true }.error(&Error::new("usage", message));
            std::process::exit(2);
        }
        error.exit()
    });
    let output = Output { json: cli.global.json };
    if let Err(error) = commands::run(cli.command, &cli.global, &output) {
        output.error(&error);
        std::process::exit(1);
    }
}
