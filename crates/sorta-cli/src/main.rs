//! The `sorta` command. `guide.txt` describes it for scripts and agents.

mod commands;
mod output;
mod rule;
mod rules;
mod run;
mod say;
mod update;
mod watch;

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use sorta_core::Error;

use crate::output::Output;
use crate::rule::Flags;

#[derive(Parser)]
#[command(
    name = "sorta",
    version,
    about = "Sort, rename and clean up folders by rule, and undo it all",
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
}

#[derive(Subcommand)]
// Read once from the command line, so its size doesn't matter.
#[allow(clippy::large_enum_variant)]
enum Command {
    /// Sort a folder by its rules
    Sort {
        dir: PathBuf,
        /// Use the rules in this file instead
        #[arg(long, value_name = "FILE")]
        rules: Option<PathBuf>,
    },
    /// Do something once: say which files and what happens to them
    Do {
        dir: PathBuf,
        #[command(flatten)]
        flags: Box<Flags>,
        /// Which of the same files stays, by the id of the group in a preview
        #[arg(long, value_name = "GROUP=PATH")]
        keep: Vec<String>,
    },
    /// Do something once, said in words: sorta say "PDFs in Downloads to Work"
    Say {
        /// Which files, and what happens to them, as in the app's ⌘K bar
        #[arg(required = true)]
        words: Vec<String>,
        /// The folder to look in if the words name none. Without it, that is every folder in Sorta
        #[arg(long = "in", value_name = "DIR")]
        within: Option<PathBuf>,
    },
    /// Show and change the rules of a folder
    Rules {
        /// The folder whose rules these are
        #[arg(long = "in", value_name = "DIR", default_value = ".", global = true)]
        within: PathBuf,
        #[command(subcommand)]
        command: Option<rules::Command>,
    },
    /// Rules to pick from, for any folder
    Templates {
        #[command(subcommand)]
        command: Option<rules::TemplateCommand>,
    },
    /// Sort new files in a folder as they arrive. Without a folder, list what is watched
    Watch { dir: Option<PathBuf> },
    /// Stop watching a folder
    Unwatch { dir: PathBuf },
    /// Move and rename the files you list, as JSON: {"old path": "new path"}
    Move {
        dir: PathBuf,
        /// The file with the list. Without it, the list is read from standard input
        list: Option<PathBuf>,
    },
    /// Apply a preview, or those of several folders together
    Apply {
        #[arg(required = true, value_name = "TOKEN")]
        tokens: Vec<String>,
        /// Only these changes
        #[arg(long, value_name = "ID", value_delimiter = ',')]
        only: Option<Vec<String>>,
    },
    /// Put files back
    Undo {
        /// Undo the last change to this folder
        dir: Option<PathBuf>,
        /// Undo this change
        #[arg(long)]
        id: Option<String>,
    },
    /// Show past changes
    History { dir: Option<PathBuf> },
    /// Put files back after a crash
    Recover {
        /// Leave files where they are and stop asking
        #[arg(long)]
        dismiss: bool,
    },
    /// List the largest files, also of the folders inside
    Large {
        dir: PathBuf,
        #[arg(long, short = 'n', default_value_t = 5)]
        count: usize,
    },
    /// Say what the rules do with a file, and why
    Why {
        file: PathBuf,
        /// The sorted folder. Without it, the folder that the file is in
        #[arg(long = "in", value_name = "DIR")]
        within: Option<PathBuf>,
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
        if is_error && std::env::args_os().any(|arg| arg == "--json") {
            let text = error.to_string();
            let message = text.trim_start_matches("error: ").lines().next().unwrap_or_default();
            Output { json: true }.error(&Error::new("usage", message));
            std::process::exit(2);
        }
        error.exit()
    });
    let output = Output { json: cli.global.json };
    // Clap only sees this conflict when both are written on the same side of the subcommand.
    if cli.global.yes && cli.global.dry_run {
        output.error(&Error::new("usage", "the argument '--yes' cannot be used with '--dry-run'"));
        std::process::exit(2);
    }
    if let Err(error) = commands::run(cli.command, &cli.global, &output) {
        output.error(&error);
        std::process::exit(1);
    }
}
