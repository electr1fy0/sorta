//! `sorta rules` and `sorta templates`: the lists that the app's Rules page and templates show.

use std::path::{Path, PathBuf};

use clap::Subcommand;
use serde_json::json;
use sorta_core::config::{Config, Rule};
use sorta_core::{ConfigDocument, Error, Result, Rules, Sorta, Template};

use crate::Global;
use crate::output::{Output, visible};
use crate::rule::{Flags, Part, Shown};
use crate::watch;

/// RULE is the number that the list shows, the title of a rule, or the folder that it moves to.
#[derive(Subcommand)]
pub enum Command {
    /// Show the rules, from the one that wins
    List,
    /// Add a rule at the top, where it wins from the others that fit a file
    Add {
        /// What to call it. Without a title it goes by its folder
        #[arg(long)]
        title: Option<String>,
        #[command(flatten)]
        flags: Box<Flags>,
    },
    /// Change a rule. Each flag replaces that part of it
    Edit {
        rule: String,
        #[arg(long)]
        title: Option<String>,
        #[command(flatten)]
        flags: Box<Flags>,
        /// Take these parts out, such as "older-than,copy-to"
        #[arg(long, value_delimiter = ',', value_name = "PARTS")]
        without: Vec<Part>,
    },
    /// Move a rule to another number
    Move { rule: String, to: usize },
    /// Remove rules
    Remove { rule: String },
    /// Turn rules off. They keep their place and take no files
    Off { rule: String },
    /// Turn rules on again
    On { rule: String },
    /// Leave files alone that match a pattern, such as "*.iso"
    Ignore { pattern: String },
    /// No longer leave them alone
    Unignore { pattern: String },
    /// See the commands that rules run, and allow them to run on this computer
    Allow {
        /// Allow this exact command, such as one for `sorta do --run`
        #[arg(long)]
        command: Option<String>,
    },
    /// Print where the rules are
    Path,
    /// Open the rules file in your editor
    Open,
}

/// T is the number that the list shows, or the title of a template.
#[derive(Subcommand)]
pub enum TemplateCommand {
    /// Show the templates and their rules
    List,
    /// Make a template with one rule from flags, or add the rule to a template that is there
    Add {
        /// What to call the new template. Without a title it goes by its rule
        #[arg(long, conflicts_with = "into")]
        title: Option<String>,
        /// The template that gets the rule, on top of its others
        #[arg(long, value_name = "T")]
        into: Option<String>,
        #[command(flatten)]
        flags: Box<Flags>,
    },
    /// Keep a folder's rules as a template: the ones you name, or else all of them
    Save {
        rules: Vec<String>,
        /// The folder that has the rules
        #[arg(long = "in", value_name = "DIR", default_value = ".")]
        within: PathBuf,
        /// What to call it. Several rules need a title
        #[arg(long)]
        title: Option<String>,
    },
    /// Give a folder the rules of templates that it lacks, on top
    Use {
        #[arg(required = true, value_name = "T")]
        templates: Vec<String>,
        /// The folder that gets them
        #[arg(long = "in", value_name = "DIR", default_value = ".")]
        within: PathBuf,
    },
    /// Remove a template
    Remove {
        #[arg(value_name = "T")]
        template: String,
    },
}

/// The rules that `text` means: by title, else by folder, else by number.
fn find(config: &Config, text: &str) -> Result<Vec<usize>> {
    let text = text.trim();
    let having = |fits: &dyn Fn(&Rule) -> bool| -> Vec<usize> {
        config.rules.iter().enumerate().filter(|(_, rule)| fits(rule)).map(|(i, _)| i).collect()
    };
    let mut found = having(&|rule| rule.name.as_deref() == Some(text));
    if found.is_empty() {
        found = having(&|rule| rule.place() == text);
    }
    if found.is_empty() {
        let number = text.parse::<usize>().ok().filter(|n| (1..=config.rules.len()).contains(n));
        found.extend(number.map(|n| n - 1));
    }
    if found.is_empty() {
        return Err(Error::new("rule_not_found", format!("there is no rule {text:?}. The list shows their numbers")));
    }
    Ok(found)
}

/// The same, for what only works on one rule.
fn find_one(config: &Config, text: &str) -> Result<usize> {
    match find(config, text)?.as_slice() {
        [one] => Ok(*one),
        several => {
            let numbers: Vec<String> = several.iter().map(|i| (i + 1).to_string()).collect();
            let message = format!("{} rules are {text:?}. Say which by number: {}", several.len(), numbers.join(", "));
            Err(Error::new("rule_ambiguous", message))
        }
    }
}

/// Typing a command at a terminal is allowing it. A script or an agent has to say so.
pub fn allow_typed(rule: &Rule, sorta: &Sorta, global: &Global, output: &Output) -> Result<()> {
    if let Some(command) = &rule.also.run
        && output.can_ask()
        && !global.dry_run
    {
        sorta.allow_command(command, true)?;
    }
    Ok(())
}

pub fn run(command: Command, dir: &Path, sorta: &Sorta, global: &Global, output: &Output) -> Result<()> {
    // Several commands can run at once, such as from an agent. No lock is held while one waits for a person.
    let waits = matches!(command, Command::List | Command::Path | Command::Allow { .. } | Command::Open);
    let _lock = if waits { None } else { sorta.lock_list("rules") };
    let current = || sorta.config(Some(dir), &Rules::Automatic);
    let change = |change: &dyn Fn(&mut Config) -> Result<()>| -> Result<()> {
        let document = current()?;
        let mut config = document.config.clone();
        change(&mut config)?;
        save(sorta, &document, &config, global, output)
    };
    match command {
        Command::List => show(&current()?, sorta, output),
        Command::Add { title, flags } => {
            let rule = flags.rule(title)?;
            refuse(Some(dir), &rule)?;
            allow_typed(&rule, sorta, global, output)?;
            change(&|config| {
                config.add(rule.clone());
                Ok(())
            })?;
        }
        Command::Edit { rule, title, flags, without } => {
            let document = current()?;
            let mut config = document.config.clone();
            let index = find_one(&config, &rule)?;
            let mut old = config.rules[index].clone();
            old.name = title.or(old.name);
            let new = flags.change(old, &without)?;
            refuse(Some(dir), &new)?;
            if new.also.run != config.rules[index].also.run {
                allow_typed(&new, sorta, global, output)?;
            }
            config.replace(index, new);
            save(sorta, &document, &config, global, output)?;
        }
        Command::Move { rule, to } => change(&|config| {
            let from = find_one(config, &rule)?;
            let movable = config.movable();
            if from >= movable || !(1..=movable).contains(&to) {
                let message =
                    format!("rules for every file stay at the bottom. The others have numbers 1 to {movable}");
                return Err(Error::new("usage", message));
            }
            config.move_rule(from, to - 1);
            Ok(())
        })?,
        Command::Remove { rule } => change(&|config| {
            for index in find(config, &rule)?.into_iter().rev() {
                config.rules.remove(index);
            }
            Ok(())
        })?,
        Command::Off { rule } => change(&|config| switch(config, &rule, true))?,
        Command::On { rule } => change(&|config| switch(config, &rule, false))?,
        Command::Ignore { pattern } => change(&|config| {
            if !config.ignore.contains(&pattern) {
                config.ignore.push(pattern.clone());
            }
            Ok(())
        })?,
        Command::Unignore { pattern } => change(&|config| {
            let before = config.ignore.len();
            config.ignore.retain(|item| *item != pattern);
            if config.ignore.len() == before {
                return Err(Error::new("rule_not_found", format!("{pattern:?} is not among the ignored patterns")));
            }
            Ok(())
        })?,
        Command::Allow { command: Some(command) } => {
            ask_to_allow(&[command.as_str()], sorta, global, output)?;
        }
        Command::Allow { command: None } => ask_to_allow(&current()?.config.commands(), sorta, global, output)?,
        Command::Path => {
            let path = current()?.path;
            let value = json!({"path": path, "exists": path.is_some()});
            let none = || "Built-in rules. The first change gives the folder its own".to_owned();
            output.result(value, || path.as_ref().map_or_else(none, |path| path.display().to_string()));
        }
        Command::Open => {
            if !output.can_ask() {
                let message = "there is no terminal to edit in. Use `sorta rules add` and `sorta rules edit`";
                return Err(Error::new("not_interactive", message));
            }
            let document =
                if sorta.has_own_rules(dir) { current()? } else { sorta.give_own_rules(dir, &Rules::Automatic)? };
            let path = document.path.ok_or_else(|| Error::new("usage", "these rules are not in a file"))?;
            open(&path)?;
            show(&sorta.config(None, &Rules::File(path))?, sorta, output);
        }
    }
    Ok(())
}

/// The template that `text` means: by title, else by number.
fn template(list: &[Template], text: &str) -> Result<usize> {
    let wanted = text.trim().to_lowercase();
    let titled = list.iter().position(|template| template.title().to_lowercase() == wanted);
    let numbered = || wanted.parse::<usize>().ok().filter(|n| (1..=list.len()).contains(n)).map(|n| n - 1);
    titled.or_else(numbered).ok_or_else(|| {
        Error::new("template_not_found", format!("there is no template {text:?}. `sorta templates` lists them"))
    })
}

/// A new template, which can't have the title of another one.
fn new_template(list: &[Template], name: Option<String>, rules: Vec<Rule>) -> Result<Template> {
    let name = name.map(|name| name.trim().to_owned()).filter(|name| !name.is_empty());
    if name.is_none() && rules.len() > 1 {
        return Err(Error::new("usage", "a template with several rules needs a --title"));
    }
    let new = Template { name, rules };
    let title = new.title().to_lowercase();
    if list.iter().any(|other| other.title().to_lowercase() == title) {
        return Err(Error::new("template_exists", format!("there is already a template {:?}", new.title())));
    }
    Ok(new)
}

pub fn templates(command: TemplateCommand, sorta: &Sorta, global: &Global, output: &Output) -> Result<()> {
    // Held from reading the lists to saving them, so that commands run at once don't drop each other's change.
    let _lock = if matches!(command, TemplateCommand::List) { None } else { sorta.lock_list("rules") };
    let mut list = sorta.templates()?;
    match command {
        TemplateCommand::List => {
            show_templates(&list, sorta, output);
            return Ok(());
        }
        TemplateCommand::Add { title, into: None, flags } => {
            let rule = flags.rule(None)?;
            refuse(None, &rule)?;
            let new = new_template(&list, title, vec![rule])?;
            list.push(new);
        }
        TemplateCommand::Add { into: Some(into), flags, .. } => {
            let index = template(&list, &into)?;
            let rule = flags.rule(None)?;
            refuse(None, &rule)?;
            let into = &mut list[index];
            if into.rules.iter().any(|own| own.same_as(&rule)) {
                return Err(Error::new("template_exists", "that rule is in the template already"));
            }
            // Several rules go by a name.
            into.name.get_or_insert_with(|| into.rules.first().map(Rule::title).unwrap_or_default().to_owned());
            let mut rules = Config { rules: std::mem::take(&mut into.rules), ..Config::default() };
            rules.add(rule);
            into.rules = rules.rules;
        }
        TemplateCommand::Save { rules, within, title } => {
            let own = sorta.config(Some(&within), &Rules::Automatic)?.config;
            let mut picked: Vec<usize> = if rules.is_empty() { (0..own.rules.len()).collect() } else { Vec::new() };
            for rule in &rules {
                picked.extend(find(&own, rule)?);
            }
            // They keep the order in which they win.
            picked.sort_unstable();
            picked.dedup();
            let rules = picked.into_iter().map(|i| Rule { off: false, ..own.rules[i].clone() }).collect();
            let new = new_template(&list, title, rules)?;
            list.push(new);
        }
        TemplateCommand::Use { templates, within } => {
            let mut wanted = Vec::new();
            for text in &templates {
                wanted.extend(list[template(&list, text)?].rules.clone());
            }
            let document = sorta.config(Some(&within), &Rules::Automatic)?;
            let mut config = document.config.clone();
            // A rule that only differs in looking into subfolders is there.
            let plain = |rule: &Rule| Rule { subfolders: false, ..rule.clone() };
            // Each goes on top, and the first one should end up highest.
            for rule in wanted.into_iter().rev() {
                if !config.rules.iter().any(|own| plain(own).same_as(&plain(&rule))) {
                    // A template's commands weren't typed here, so someone has to allow them.
                    config.add(rule);
                }
            }
            return save(sorta, &document, &config, global, output);
        }
        TemplateCommand::Remove { template: text } => {
            list.remove(template(&list, &text)?);
        }
    }
    if !global.dry_run {
        sorta.save_templates(&list)?;
    }
    show_templates(&list, sorta, output);
    Ok(())
}

fn show_templates(list: &[Template], sorta: &Sorta, output: &Output) {
    let shown: Vec<_> =
        list.iter().enumerate().map(|(i, one)| (i + 1, one.title(), shown(&one.rules, sorta))).collect();
    let value: Vec<_> =
        shown.iter().map(|(number, title, rules)| json!({"number": number, "title": title, "rules": rules})).collect();
    output.result(json!({"templates": value}), || {
        let mut text = String::new();
        for (number, title, rules) in &shown {
            text += &format!("{number:>3}. {}\n", visible(title));
            for rule in rules {
                text += &format!("       {}\n", rule.flags());
            }
        }
        if text.is_empty() { "There are no templates.".into() } else { text }
    });
}

fn shown(rules: &[Rule], sorta: &Sorta) -> Vec<Shown> {
    let one = |(i, rule): (usize, &Rule)| {
        let mut shown = Shown::new(i + 1, rule);
        shown.run_allowed = rule.also.run.as_deref().map(|command| sorta.command_allowed(command));
        shown
    };
    rules.iter().enumerate().map(one).collect()
}

fn switch(config: &mut Config, rule: &str, off: bool) -> Result<()> {
    for index in find(config, rule)? {
        config.rules[index].off = off;
    }
    Ok(())
}

/// Saves changed rules and shows them, so that whoever asked can see what came of it.
/// A rule that could never do anything isn't saved.
fn refuse(root: Option<&Path>, rule: &Rule) -> Result<()> {
    let root = root.and_then(|root| std::path::absolute(root).ok());
    sorta_core::refused_rule(root.as_deref(), rule).map_or(Ok(()), |why| Err(Error::new("refused_folder", why)))
}

fn save(sorta: &Sorta, old: &ConfigDocument, config: &Config, global: &Global, output: &Output) -> Result<()> {
    if global.dry_run {
        let value = json!({"saved": false});
        list(config, old.root.as_deref(), sorta, "Nothing is saved. The rules would be", value, output);
        return Ok(());
    }
    let saved = sorta.save_rules(old, config)?;
    let mut heading = format!("Saved {}", saved.path.as_deref().unwrap_or(Path::new("")).display());
    let mut value = json!({"saved": true, "path": saved.path});
    if let Some(root) = &saved.root {
        // Rules alone move nothing, which is easy to take for granted.
        let watching = watch::has_rules(sorta, root)?;
        value["watching"] = watching.into();
        heading += if watching {
            "\nSorta watches this folder, so new files are sorted by these rules."
        } else {
            "\nNothing is sorted by itself: Sorta doesn't watch this folder. `sorta watch` turns that on."
        };
    }
    list(&saved.config, saved.root.as_deref(), sorta, &heading, value, output);
    Ok(())
}

fn show(document: &ConfigDocument, sorta: &Sorta, output: &Output) {
    let heading = match &document.path {
        Some(path) => format!("Rules from {}", path.display()),
        None => "Built-in rules".to_owned(),
    };
    let value = json!({"path": document.path, "warnings": document.warnings});
    let heading = document.warnings.iter().fold(heading, |text, warning| format!("{text}\nNote: {warning}"));
    list(&document.config, document.root.as_deref(), sorta, &heading, value, output);
}

fn list(
    config: &Config,
    root: Option<&Path>,
    sorta: &Sorta,
    heading: &str,
    mut value: serde_json::Value,
    output: &Output,
) {
    let ignore = &config.ignore;
    let rules = shown(&config.rules, sorta);
    value["rules"] = json!(rules);
    value["ignore"] = json!(ignore);
    output.result(value, || {
        if rules.is_empty() {
            return format!(
                "{heading}\nThere are no rules. To start with some: sorta templates use \"By type\" --in DIR"
            );
        }
        let width = rules.iter().map(|rule| rule.title.chars().count()).max().unwrap_or(0);
        let mut text = format!("{heading}\n");
        for rule in &rules {
            let off = if rule.off { "  (off)" } else { "" };
            let waits = if rule.run_allowed == Some(false) { "  (command not allowed yet)" } else { "" };
            let refused = config.rules.get(rule.number - 1).and_then(|rule| sorta_core::refused_rule(root, rule));
            let waits = refused.map_or_else(|| waits.to_owned(), |why| format!("  (does nothing: {why})"));
            let (number, title) = (rule.number, visible(&rule.title));
            text += &format!("{number:>3}. {title:<width$}  {}{off}{waits}\n", rule.flags());
        }
        if !ignore.is_empty() {
            text += &format!("Left alone: {}\n", ignore.join(", "));
        }
        text
    });
}

fn ask_to_allow(commands: &[&str], sorta: &Sorta, global: &Global, output: &Output) -> Result<()> {
    let waiting: Vec<_> = commands.iter().filter(|command| !sorta.command_allowed(command)).collect();
    let mut allowed = Vec::new();
    for command in &waiting {
        if !global.yes {
            if !output.can_ask() {
                let message = "there is no terminal to ask in. Show the person the commands, then add --yes";
                return Err(Error::new("not_interactive", message));
            }
            eprint!("This would run on your files:\n  {}\nAllow it? [y/N] ", visible(command));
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

fn open(path: &Path) -> Result<()> {
    let editor = ["VISUAL", "EDITOR"].iter().find_map(|name| std::env::var(name).ok().filter(|v| !v.trim().is_empty()));
    let editor = editor.unwrap_or_else(|| if cfg!(windows) { "notepad".into() } else { "vi".into() });
    let words = editor_command(&editor);
    let program = words.first().map_or("vi", String::as_str);
    let status = std::process::Command::new(program).args(words.iter().skip(1)).arg(path).status();
    let status = status.map_err(|e| Error::new("editor_failed", format!("cannot start {program}: {e}")))?;
    if status.success() { Ok(()) } else { Err(Error::new("editor_failed", format!("{program} stopped with an error"))) }
}

/// The program and arguments in `VISUAL` or `EDITOR`. `code --wait` is one program and an argument, and quotes keep a
/// path with spaces together, as does a value that is the path of a program.
fn editor_command(editor: &str) -> Vec<String> {
    if Path::new(editor).is_file() {
        return vec![editor.to_owned()];
    }
    let mut words = Vec::new();
    let (mut word, mut quote) = (None::<String>, None);
    for c in editor.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            None if c.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_editor_can_have_arguments_and_spaces_in_its_path() {
        assert_eq!(editor_command("code  --wait"), ["code", "--wait"]);
        assert_eq!(editor_command(r#""/My Apps/ed" -w"#), ["/My Apps/ed", "-w"]);
        assert_eq!(editor_command(r"'C:\Program Files\ed.exe'"), [r"C:\Program Files\ed.exe"]);
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("my editor");
        std::fs::write(&program, "").unwrap();
        let program = program.to_str().unwrap();
        assert_eq!(editor_command(program), [program]);
    }
}
