use std::path::{Path, PathBuf};

use clap::Subcommand;
use serde_json::json;
use sorta_core::case::Case;
use sorta_core::conditions::{Age, Conditions, Size};
use sorta_core::config::{Config, Matcher, Rule};
use sorta_core::names::{Pattern, Recipe, Replace};
use sorta_core::{ConfigDocument, Error, Extras, Result, Rules, Sorta};

use crate::Global;
use crate::output::Output;

#[derive(Subcommand)]
// Read once from the command line, so its size doesn't matter.
#[allow(clippy::large_enum_variant)]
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
        /// Also put a copy into this folder
        #[arg(long, value_name = "FOLDER")]
        copy_to: Option<String>,
        /// Also unzip each .zip into a folder next to it
        #[arg(long)]
        unzip: bool,
        /// Then run this on each file, which is in $SORTA_FILE
        #[arg(long, value_name = "COMMAND", conflicts_with = "trash")]
        run: Option<String>,
        /// Only rename the files, and leave them in their folder. Write the rule without a folder, such as "IMG_"
        #[arg(long, conflicts_with_all = ["trash", "copy_to", "unzip", "run"])]
        stay: bool,
        /// Also take files from the folders inside
        #[arg(long)]
        subfolders: bool,
        /// Replace this text in the names
        #[arg(long, value_name = "TEXT", conflicts_with = "trash")]
        find: Option<String>,
        /// What comes in its place, or nothing
        #[arg(long, value_name = "TEXT", requires = "find")]
        replace: Option<String>,
        /// The text to replace is a regular expression
        #[arg(long, requires = "find")]
        regex: bool,
        /// The letter case of the names, such as "snake" or "title"
        #[arg(long, value_name = "CASE", conflicts_with = "trash")]
        case: Option<Case>,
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
    /// Save the rules to a file, to keep or to give to someone
    Export { file: PathBuf },
    /// Add the rules from a file on top of yours. Commands in it don't run until you allow them
    Import { file: PathBuf },
    /// See the commands that rules run, and allow them to run on this computer
    Allow,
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
    /// Only files that arrived or changed in this time, such as "7 days"
    #[arg(long, value_name = "AGE")]
    newer_than: Option<Age>,
    /// Only files that nobody opened or changed for this long, such as "2 days". Not every system notes
    /// every opening
    #[arg(long, value_name = "AGE")]
    not_used_for: Option<Age>,
    /// Only files larger than this, such as "100 MB"
    #[arg(long, value_name = "SIZE")]
    larger_than: Option<Size>,
    /// Only files smaller than this
    #[arg(long, value_name = "SIZE")]
    smaller_than: Option<Size>,
    /// Only files downloaded from this site. Use it again for another one
    #[arg(long, value_name = "SITE")]
    from: Vec<String>,
    /// Not files downloaded from this site
    #[arg(long, value_name = "SITE")]
    not_from: Vec<String>,
    /// Only files with this in their text, also in scans and pictures. Use it again for another one
    #[arg(long, value_name = "WORDS")]
    text: Vec<String>,
    /// Not files with this in their text
    #[arg(long, value_name = "WORDS")]
    not_text: Vec<String>,
    /// Only files with the same content as another one, which stays
    #[arg(long)]
    extra_copy: bool,
    /// One of the words or conditions is enough, instead of all of them
    #[arg(long)]
    any: bool,
}

impl From<OnlyIf> for Conditions {
    fn from(only_if: OnlyIf) -> Self {
        let OnlyIf {
            older_than,
            newer_than,
            not_used_for,
            larger_than,
            smaller_than,
            from,
            not_from,
            text,
            not_text,
            extra_copy,
            any,
        } = only_if;
        let words = |list: Vec<String>| list.iter().map(|w| w.trim().to_owned()).filter(|w| !w.is_empty()).collect();
        let (from, not_from, text, not_text) = (words(from), words(not_from), words(text), words(not_text));
        Conditions {
            any,
            older_than,
            newer_than,
            unused_for: not_used_for,
            larger_than,
            smaller_than,
            from,
            not_from,
            text,
            not_text,
            extra_copy,
        }
    }
}

pub fn run(command: Command, dir: &Path, sorta: &Sorta, rules: &Rules, global: &Global, output: &Output) -> Result<()> {
    let current = || sorta.config(Some(dir), rules);
    match command {
        Command::List => show(&current()?, sorta, output),
        Command::Check { file } => show(&sorta.config(None, &Rules::File(file))?, sorta, output),
        Command::Add {
            rule,
            name,
            and,
            only_if,
            trash,
            rename,
            clean,
            copy_to,
            unzip,
            run,
            stay,
            subfolders,
            find,
            replace,
            regex,
            case,
        } => {
            let replace = find.map(|find| Replace { find, with: replace.unwrap_or_default(), regex });
            let names = Recipe { clean, replace, pattern: rename, case, ..Recipe::default() };
            let document = current()?;
            let mut config = document.config.clone();
            if let Some(pattern) = rule.trim().strip_prefix('!') {
                if trash
                    || stay
                    || subfolders
                    || !names.changes_nothing()
                    || name.is_some()
                    || !and.is_empty()
                    || copy_to.is_some()
                    || unzip
                    || run.is_some()
                    || Conditions::from(*only_if) != Conditions::default()
                {
                    return Err(Error::new("usage", "a pattern for files to leave alone takes no options"));
                }
                config.ignore.push(pattern.trim().to_owned());
            } else {
                let (folder, words) = match rule.split_once('=') {
                    None if trash || stay => ("", rule.as_str()),
                    Some(_) if trash => return Err(Error::new("usage", "a rule for the Trash has no folder")),
                    Some(_) if stay => return Err(Error::new("usage", "a rule with --stay has no folder")),
                    parts => parts.ok_or_else(|| Error::new("usage", "write a rule as \"Folder = word, .ext\""))?,
                };
                let words = [words].into_iter().chain(and.iter().map(String::as_str)).map(Matcher::list);
                let rule = Rule {
                    name,
                    folder: folder.to_owned(),
                    trash,
                    stay,
                    subfolders,
                    words: words.collect::<Result<_>>()?,
                    only_if: (*only_if).into(),
                    names,
                    also: Extras { copy_to, unzip, run },
                    ..Rule::default()
                };
                let rule = rule.checked()?;
                // Typing a command at a terminal is allowing it. A script or an agent has to say so.
                if let Some(command) = &rule.also.run
                    && output.can_ask()
                {
                    sorta.allow_command(command, true)?;
                }
                config.add(rule);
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
        Command::Export { file } => {
            if file.exists() && !global.yes {
                return Err(Error::new("file_exists", format!("{} exists. Add --yes to replace it", file.display())));
            }
            let config = current()?.config;
            sorta_core::write_atomic(&file, config.to_yaml().as_bytes()).map_err(|e| Error::io(&file, &e))?;
            output.result(json!({"path": file}), || format!("Saved {}", file.display()));
        }
        Command::Import { file } => {
            let from = sorta.config(None, &Rules::File(file))?;
            let document = current()?;
            let mut config = document.config.clone();
            let added = config.import(from.config.clone());
            let waiting: Vec<_> = from.config.commands().into_iter().filter(|c| !sorta.command_allowed(c)).collect();
            if added > 0 && !global.dry_run {
                sorta.save_rules(&document, &config)?;
            }
            let value = json!({"added": added, "commands_to_allow": waiting, "warnings": from.warnings});
            output.result(value, || {
                let done = if global.dry_run { "Would add" } else { "Added" };
                let mut text = format!("{done} {added} from the file.\n");
                for warning in &from.warnings {
                    text += &format!("Note: {warning}\n");
                }
                if !waiting.is_empty() {
                    text += "These commands came with it and don't run yet:\n";
                    text += &waiting.iter().map(|command| format!("  {}\n", visible(command))).collect::<String>();
                    text += "Read them, then allow the ones you trust with: sorta config allow\n";
                }
                text
            });
        }
        Command::Allow => allow(&current()?.config, sorta, global, output)?,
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
            show(&sorta.config(None, &Rules::File(path))?, sorta, output);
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

fn allow(config: &Config, sorta: &Sorta, global: &Global, output: &Output) -> Result<()> {
    let waiting: Vec<_> = config.commands().into_iter().filter(|command| !sorta.command_allowed(command)).collect();
    let mut allowed = Vec::new();
    for command in &waiting {
        if !global.yes {
            if !output.can_ask() {
                let message = "there is no terminal to ask in. Show the person the commands, then add --yes";
                return Err(Error::new("not_interactive", message));
            }
            eprint!("Rules run this on your files:\n  {}\nAllow it? [y/N] ", visible(command));
            let mut answer = String::new();
            let read = std::io::stdin().read_line(&mut answer);
            if read.is_err() || !answer.trim().eq_ignore_ascii_case("y") {
                continue;
            }
        }
        if !global.dry_run {
            sorta.allow_command(command, true)?;
        }
        allowed.push(*command);
    }
    output.result(json!({"allowed": allowed, "waiting": waiting.len() - allowed.len()}), || match waiting.len() {
        0 => "No command is waiting to be allowed.".to_owned(),
        total => format!("Allowed {} of {total}.", allowed.len()),
    });
    Ok(())
}

/// Shows every character of a command, so that none can hide a part of it on the screen.
fn visible(command: &str) -> String {
    let hidden = |c: char| {
        c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    command.chars().map(|c| if hidden(c) { c.escape_default().to_string() } else { c.to_string() }).collect()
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

fn show(document: &ConfigDocument, sorta: &Sorta, output: &Output) {
    let sorta_allows = |command: &str| sorta.command_allowed(command);
    let all_of = |rule: &Rule| -> Vec<Vec<String>> {
        rule.words.iter().map(|words| words.iter().map(Matcher::text).collect()).collect()
    };
    let rules = document.config.rules.iter().map(|rule| {
        json!({
            "name": rule.name, "folder": rule.folder, "trash": rule.trash, "words": all_of(rule).concat(), "all_of": all_of(rule), "only_if": rule.only_if.describe(), "off": rule.off,
            "match": if rule.words.len() > 1 && !rule.only_if.any { "all" } else { "any" }, "any": rule.only_if.any,
            "stay": rule.stay, "subfolders": rule.subfolders, "case": rule.names.case.map(Case::as_str),
            "replace": rule.names.replace.as_ref().map(|replace| json!({"find": replace.find, "with": replace.with, "regex": replace.regex})),
            "clean": rule.names.clean, "copy_to": rule.also.copy_to, "unzip": rule.also.unzip, "run": rule.also.run, "rename": rule.names.pattern.as_ref().map(|pattern| pattern.as_str()),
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
            let joined = all_of(rule).iter().map(|words| words.join(", ")).collect::<Vec<_>>();
            let any = rule.only_if.any;
            let joined = joined.join(if any { " or " } else { " and " });
            let what = if rule.is_fallback() { "everything else".to_owned() } else { joined };
            let only_if = rule.only_if.describe().join(if any { " or " } else { ", " });
            let what = [what, only_if].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>();
            let what = what.join(if any { " or " } else { ", " });
            let names = match &rule.names {
                Recipe { pattern: Some(pattern), .. } => format!("  (named {pattern})"),
                Recipe { replace: Some(replace), .. } => format!("  ({:?} becomes {:?})", replace.find, replace.with),
                Recipe { clean: true, .. } => "  (names cleaned up)".to_owned(),
                Recipe { case: Some(case), .. } => format!("  (names in {} case)", case.as_str()),
                _ => String::new(),
            };
            let to = rule.name.as_ref().map(|_| format!("  (to {})", rule.place())).unwrap_or_default();
            let mut also = if rule.subfolders { "  (with the folders inside)".to_owned() } else { String::new() };
            if rule.also.unzip {
                also += "  (unzipped)";
            }
            if let Some(folder) = &rule.also.copy_to {
                also += &format!("  (copy to {folder})");
            }
            if let Some(command) = &rule.also.run {
                let waits = if sorta_allows(command) { "" } else { ", not allowed yet" };
                also += &format!("  (runs {}{waits})", visible(command));
            }
            let off = if rule.off { "  (off)" } else { "" };
            text += &format!("  {:<width$}  {what}{to}{names}{also}{off}\n", rule.title());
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
