use std::path::{Path, PathBuf};

use clap::Subcommand;
use serde_json::json;
use sorta_core::conditions::{Age, Conditions, Size};
use sorta_core::config::{Matcher, Rule};
use sorta_core::names::{Pattern, Recipe};
use sorta_core::{ConfigDocument, Error, Result, Rules, Sorta};

use crate::output::Output;

#[derive(Subcommand)]
pub enum Command {
    /// Show the rules in use
    #[command(visible_aliases = ["ls", "show"])]
    List,
    /// Add a rule, such as "Images = .jpg, .png", or "!*.tmp" to leave files alone
    ///
    /// It goes to the top, where it wins from the others that fit a file.
    /// With one of the conditions below, "Archive =" is a rule for every file that meets them.
    #[command(visible_aliases = ["a", "new"])]
    Add {
        rule: String,
        /// What to call the rule. Without a name it goes by its folder
        #[arg(long)]
        name: Option<String>,
        /// Only files that also have one of these in the name, such as "acme, globex" or ".pdf". Use it again
        /// for more
        #[arg(long, value_name = "WORDS")]
        and: Vec<String>,
        #[command(flatten)]
        only_if: Box<OnlyIf>,
        /// Move the files to the Trash. Write the rule without a folder, such as ".dmg, .pkg"
        #[arg(long, conflicts_with_all = ["rename", "clean"])]
        trash: bool,
        /// Name the files it moves, such as "{year}-{month} {name}"
        #[arg(long, value_name = "PATTERN")]
        rename: Option<Pattern>,
        /// Clean up the names of the files it moves
        #[arg(long)]
        clean: bool,
    },
    /// Remove the rules with a name, for a folder or for "Trash", or an ignore pattern such as "!*.tmp"
    #[command(visible_aliases = ["rm", "del", "delete"])]
    Remove { folder: String },
    /// Turn off the rules with a name, for a folder or for "Trash". They keep their place and take no files
    Off { folder: String },
    /// Turn rules on again, by name or folder
    On { folder: String },
    /// Check a rules file for mistakes
    Check { file: PathBuf },
    /// Print where the rules are
    Path,
    /// Give a folder its own copy of the rules that it goes by now
    #[command(visible_aliases = ["setup", "create", "initialize"])]
    Init { dir: PathBuf },
    /// Open the rules in your editor
    #[command(visible_aliases = ["e", "open"])]
    Edit,
}

#[derive(clap::Args)]
pub struct OnlyIf {
    /// Only files that arrived and last changed longer ago than this, such as "30 days"
    #[arg(long, value_name = "AGE")]
    older_than: Option<Age>,
    /// Only files larger than this, such as "100 MB"
    #[arg(long, value_name = "SIZE")]
    larger_than: Option<Size>,
    /// Only files smaller than this
    #[arg(long, value_name = "SIZE")]
    smaller_than: Option<Size>,
    /// Only files downloaded from this site. Use it again for another one
    #[arg(long, value_name = "SITE")]
    from: Vec<String>,
    /// Only files with this in their text, also in scans and pictures. Use it again for another one
    #[arg(long, value_name = "WORDS")]
    text: Vec<String>,
}

impl From<OnlyIf> for Conditions {
    fn from(only_if: OnlyIf) -> Self {
        let OnlyIf { older_than, larger_than, smaller_than, from, text } = only_if;
        let words = |list: Vec<String>| list.iter().map(|w| w.trim().to_owned()).filter(|w| !w.is_empty()).collect();
        Conditions { older_than, larger_than, smaller_than, from: words(from), text: words(text) }
    }
}

pub fn run(command: Command, dir: &Path, sorta: &Sorta, rules: &Rules, output: &Output) -> Result<()> {
    let current = || sorta.config(Some(dir), rules);
    match command {
        Command::List => show(&current()?, output),
        Command::Check { file } => show(&sorta.config(None, &Rules::File(file))?, output),
        Command::Add { rule, name, and, only_if, trash, rename, clean } => {
            let document = current()?;
            let mut config = document.config.clone();
            if let Some(pattern) = rule.trim().strip_prefix('!') {
                if trash
                    || clean
                    || name.is_some()
                    || !and.is_empty()
                    || rename.is_some()
                    || Conditions::from(*only_if) != Conditions::default()
                {
                    return Err(Error::new("usage", "a pattern for files to leave alone takes no options"));
                }
                config.ignore.push(pattern.trim().to_owned());
            } else {
                let (folder, words) = match rule.split_once('=') {
                    None if trash => ("", rule.as_str()),
                    Some(_) if trash => return Err(Error::new("usage", "a rule for the Trash has no folder")),
                    parts => parts.ok_or_else(|| Error::new("usage", "write a rule as \"Folder = word, .ext\""))?,
                };
                let words = [words].into_iter().chain(and.iter().map(String::as_str)).map(Matcher::list);
                let rule = Rule {
                    name,
                    folder: folder.to_owned(),
                    trash,
                    words: words.collect::<Result<_>>()?,
                    only_if: (*only_if).into(),
                    names: Recipe { clean, pattern: rename, ..Recipe::default() },
                    ..Rule::default()
                };
                config.add(rule.checked()?);
            }
            saved(&sorta.save_rules(&document, &config)?, output);
        }
        Command::Remove { folder } => {
            let document = current()?;
            let mut config = document.config.clone();
            let before = config.rules.len() + config.ignore.len();
            match folder.trim().strip_prefix('!') {
                Some(pattern) => config.ignore.retain(|item| item != pattern.trim()),
                None => {
                    let named = named(&config.rules, &folder);
                    config.rules.retain(|rule| !named(rule));
                }
            }
            if config.rules.len() + config.ignore.len() == before {
                return Err(no_rule(&folder));
            }
            saved(&sorta.save_rules(&document, &config)?, output);
        }
        Command::Off { folder } => switch(&current()?, &folder, true, sorta, output)?,
        Command::On { folder } => switch(&current()?, &folder, false, sorta, output)?,
        Command::Path => {
            let document = current()?;
            let value = json!({"path": document.path, "exists": document.path.is_some()});
            let none = || "Built-in rules. The first change gives the folder its own".to_owned();
            output.result(value, || document.path.as_ref().map_or_else(none, |path| path.display().to_string()));
        }
        Command::Init { dir } => {
            saved(&sorta.give_own_rules(&dir, rules)?, output);
        }
        Command::Edit => {
            if !output.can_ask() {
                let message = "there is no terminal to edit in. Change the file from `sorta config path` instead";
                return Err(Error::new("not_interactive", message));
            }
            let document = match rules {
                Rules::Automatic if !sorta.has_own_rules(dir) => sorta.give_own_rules(dir, rules)?,
                _ => current()?,
            };
            let path = document.path.ok_or_else(|| Error::new("usage", "these rules are not in a file"))?;
            edit(&path)?;
            show(&sorta.config(None, &Rules::File(path))?, output);
        }
    }
    Ok(())
}

/// Finds the rules that someone means: the ones with this name, or else the ones for this folder.
fn named(rules: &[Rule], text: &str) -> impl Fn(&Rule) -> bool + use<> {
    let text = text.trim().to_owned();
    let by_name = rules.iter().any(|rule| rule.name.as_ref() == Some(&text));
    move |rule| if by_name { rule.name.as_ref() == Some(&text) } else { rule.place() == text }
}

fn switch(document: &ConfigDocument, folder: &str, off: bool, sorta: &Sorta, output: &Output) -> Result<()> {
    let mut config = document.config.clone();
    let named = named(&config.rules, folder);
    let rules: Vec<_> = config.rules.iter_mut().filter(|rule| named(rule)).collect();
    if rules.is_empty() {
        return Err(no_rule(folder));
    }
    for rule in rules {
        rule.off = off;
    }
    saved(&sorta.save_rules(document, &config)?, output);
    Ok(())
}

fn no_rule(folder: &str) -> Error {
    Error::new("rule_not_found", format!("there is no rule for {folder:?}"))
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
    let all_of = |rule: &Rule| -> Vec<Vec<String>> {
        rule.words.iter().map(|words| words.iter().map(Matcher::text).collect()).collect()
    };
    let rules = document.config.rules.iter().map(|rule| {
        json!({
            "name": rule.name, "folder": rule.folder, "trash": rule.trash, "words": all_of(rule).concat(), "all_of": all_of(rule), "only_if": rule.only_if.describe(), "off": rule.off,
            "match": if rule.words.len() > 1 { "all" } else { "any" },
            "clean": rule.names.clean, "rename": rule.names.pattern.as_ref().map(|pattern| pattern.as_str()),
        })
    });
    let value = json!({
        "path": document.path, "rules": rules.collect::<Vec<_>>(),
        "ignore": document.config.ignore, "warnings": document.warnings,
    });
    output.result(value, || {
        let width = document.config.rules.iter().map(|rule| rule.title().chars().count()).max().unwrap_or(0);
        let mut text = match &document.path {
            Some(path) => format!("Rules from {}\n", path.display()),
            None => "Built-in rules\n".to_owned(),
        };
        for rule in &document.config.rules {
            let joined = all_of(rule).iter().map(|words| words.join(", ")).collect::<Vec<_>>().join(" and ");
            let what = if rule.is_fallback() { "everything else".to_owned() } else { joined };
            let only_if = rule.only_if.describe().join(", ");
            let what = [what, only_if].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ");
            let names = match &rule.names {
                Recipe { pattern: Some(pattern), .. } => format!("  (named {pattern})"),
                Recipe { clean: true, .. } => "  (names cleaned up)".to_owned(),
                _ => String::new(),
            };
            let to = rule.name.as_ref().map(|_| format!("  (to {})", rule.place())).unwrap_or_default();
            text +=
                &format!("  {:<width$}  {what}{to}{names}{}\n", rule.title(), if rule.off { "  (off)" } else { "" });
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
