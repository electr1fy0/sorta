use std::path::{Path, PathBuf};

use clap::Subcommand;
use serde_json::json;
use sorta_core::config::Rule;
use sorta_core::names::{Pattern, Recipe};
use sorta_core::{ConfigDocument, Error, Result, Rules, Sorta};

use crate::output::Output;

#[derive(Subcommand)]
pub enum Command {
    /// Show the rules in use
    #[command(visible_aliases = ["ls", "show"])]
    List,
    /// Add a rule, such as "Images = .jpg, .png", or "!*.tmp" to leave files alone
    #[command(visible_aliases = ["a", "new"])]
    Add {
        rule: String,
        /// Name the files it moves, such as "{year}-{month} {name}"
        #[arg(long, value_name = "PATTERN")]
        rename: Option<Pattern>,
        /// Clean up the names of the files it moves
        #[arg(long)]
        clean: bool,
    },
    /// Remove the rules for a folder, or an ignore pattern such as "!*.tmp"
    #[command(visible_aliases = ["rm", "del", "delete"])]
    Remove { folder: String },
    /// Check a rules file for mistakes
    Check { file: PathBuf },
    /// Print where the rules are
    Path,
    /// Give a folder its own copy of the rules
    #[command(visible_aliases = ["setup", "create", "initialize"])]
    Init { dir: PathBuf },
    /// Open the rules in your editor
    #[command(visible_aliases = ["e", "open"])]
    Edit,
}

pub fn run(command: Command, sorta: &Sorta, rules: &Rules, output: &Output) -> Result<()> {
    let current = || sorta.config(Some(Path::new(".")), rules);
    match command {
        Command::List => show(&current()?, output),
        Command::Check { file } => show(&sorta.config(None, &Rules::File(file))?, output),
        Command::Add { rule, rename, clean } => {
            let document = current()?;
            let mut config = document.config.clone();
            if let Some(pattern) = rule.trim().strip_prefix('!') {
                if clean || rename.is_some() {
                    return Err(Error::new("usage", "files that are left alone keep their names"));
                }
                config.ignore.push(pattern.trim().to_owned());
            } else {
                let (folder, words) = rule
                    .split_once('=')
                    .ok_or_else(|| Error::new("usage", "write a rule as \"Folder = word, .ext\""))?;
                let names = Recipe { clean, pattern: rename, ..Recipe::default() };
                config.rules.push(Rule { names, ..Rule::new(folder, &words.split(',').collect::<Vec<_>>())? });
            }
            saved(&sorta.save_rules(&document, &config)?, output);
        }
        Command::Remove { folder } => {
            let document = current()?;
            let mut config = document.config.clone();
            let before = config.rules.len() + config.ignore.len();
            match folder.trim().strip_prefix('!') {
                Some(pattern) => config.ignore.retain(|item| item != pattern.trim()),
                None => config.rules.retain(|rule| rule.folder != folder.trim()),
            }
            if config.rules.len() + config.ignore.len() == before {
                return Err(Error::new("rule_not_found", format!("there is no rule for {folder:?}")));
            }
            saved(&sorta.save_rules(&document, &config)?, output);
        }
        Command::Path => {
            let document = current()?;
            let path = document.path.clone().unwrap_or_else(|| sorta.global_config_path());
            let value = json!({"path": path, "exists": document.path.is_some()});
            output.result(value, || path.display().to_string());
        }
        Command::Init { dir } => {
            let path = dir.join(".sorta").join("config");
            if path.exists() {
                return Err(Error::new("already_exists", format!("{} already exists", path.display())));
            }
            if !dir.is_dir() {
                return Err(Error::new("invalid_root", format!("{} is not a folder", dir.display())));
            }
            let text = sorta.config(None, rules)?.text;
            saved(&sorta.save_config(&path, &text)?, output);
        }
        Command::Edit => {
            if !output.can_ask() {
                let message = "there is no terminal to edit in. Change the file from `sorta config path` instead";
                return Err(Error::new("not_interactive", message));
            }
            let mut document = current()?;
            if document.path.is_none() {
                document = sorta.save_config(&sorta.global_config_path(), &document.text)?;
            }
            let path = document.path.unwrap_or_else(|| sorta.global_config_path());
            edit(&path)?;
            show(&sorta.config(None, &Rules::File(path))?, output);
        }
    }
    Ok(())
}

fn edit(path: &Path) -> Result<()> {
    let editor = ["VISUAL", "EDITOR"].iter().find_map(|name| std::env::var(name).ok().filter(|v| !v.trim().is_empty()));
    let editor = editor.unwrap_or_else(|| if cfg!(windows) { "notepad".into() } else { "vi".into() });
    // `code --wait` is one program and an argument.
    let mut words = editor.split_whitespace();
    let program = words.next().unwrap_or("vi");
    let status = std::process::Command::new(program).args(words).arg(path).status();
    let status = status.map_err(|e| Error::new("editor_failed", format!("cannot start {program}: {e}")))?;
    if status.success() { Ok(()) } else { Err(Error::new("editor_failed", format!("{program} stopped with an error"))) }
}

fn show(document: &ConfigDocument, output: &Output) {
    let words = |rule: &Rule| rule.matchers.iter().map(|matcher| matcher.text()).collect::<Vec<_>>();
    let rules = document.config.rules.iter().map(|rule| {
        json!({
            "folder": rule.folder, "words": words(rule), "priority": rule.priority,
            "match": if rule.match_all { "all" } else { "any" },
            "clean": rule.names.clean, "rename": rule.names.pattern.as_ref().map(|pattern| pattern.as_str()),
        })
    });
    let value = json!({
        "path": document.path, "rules": rules.collect::<Vec<_>>(),
        "ignore": document.config.ignore, "warnings": document.warnings,
    });
    output.result(value, || {
        let width = document.config.rules.iter().map(|rule| rule.folder.chars().count()).max().unwrap_or(0);
        let mut text = match &document.path {
            Some(path) => format!("Rules from {}\n", path.display()),
            None => "Built-in rules\n".to_owned(),
        };
        for rule in &document.config.rules {
            let joined = words(rule).join(if rule.match_all { " and " } else { ", " });
            let what = if rule.is_fallback() { "everything else".to_owned() } else { joined };
            let names = match &rule.names {
                Recipe { pattern: Some(pattern), .. } => format!("  (named {pattern})"),
                Recipe { clean: true, .. } => "  (names cleaned up)".to_owned(),
                _ => String::new(),
            };
            text += &format!("  {:<width$}  {what}{names}\n", rule.folder);
        }
        if !document.config.ignore.is_empty() {
            text += &format!("Left alone: {}\n", document.config.ignore.join(", "));
        }
        for warning in &document.warnings {
            text += &format!("Note: {warning}\n");
        }
        text
    });
}

fn saved(document: &ConfigDocument, output: &Output) {
    let path = document.path.as_deref().unwrap_or(Path::new(""));
    output.result(json!({"path": path}), || format!("Saved {}", path.display()));
}
