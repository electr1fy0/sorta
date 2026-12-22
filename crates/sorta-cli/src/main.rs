//! The `sorta` command. `guide.txt` describes it for scripts and agents.

mod commands;
mod config;
mod output;
mod run;
mod update;

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use sorta_core::Error;

use crate::output::Output;

#[derive(Parser)]
#[command(
    name = "sorta",
    version,
    about = "Tidy folders by rule, set aside duplicates and undo it all",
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

#[derive(Args)]
pub struct Ai {
    /// AI model to use
    #[arg(long)]
    model: Option<String>,
    /// More for the AI to know, such as an answer to its question
    #[arg(long = "hint", alias = "names", value_name = "TEXT")]
    hints: Vec<String>,
    /// A file with one hint per line
    #[arg(long = "hints-file", alias = "names-file", value_name = "FILE")]
    hints_file: Option<PathBuf>,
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
    /// Set aside extra copies of identical files
    #[command(visible_aliases = ["dd", "dedupe", "dupl"])]
    Duplicates {
        dir: PathBuf,
        /// Which copy to keep, by group id
        #[arg(long, value_name = "GROUP=PATH")]
        keep: Vec<String>,
        /// Delete the extra copies for good
        #[arg(long)]
        nuke: bool,
    },
    /// Rename files to one letter case, or with AI
    #[command(visible_alias = "rn")]
    Rename {
        dir: PathBuf,
        /// What to tell the AI about the names you want
        instructions: Option<String>,
        /// snake, kebab, camel, pascal, upper, lower or title. Doesn't use AI
        #[arg(long, conflicts_with = "instructions")]
        case: Option<sorta_core::case::Case>,
        #[command(flatten)]
        ai: Ai,
    },
    /// Describe what you want and let AI plan it
    #[command(visible_alias = "goal")]
    Agent {
        dir: PathBuf,
        goal: String,
        #[command(flatten)]
        ai: Ai,
        #[arg(long, hide = true)]
        max_steps: Option<u32>,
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
    /// Show and change the rules
    #[command(visible_aliases = ["conf", "cfg", "settings"])]
    Config {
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
    /// Install the latest version
    Update,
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
