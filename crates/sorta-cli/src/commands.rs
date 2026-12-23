use std::collections::BTreeMap;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};

use jiff::tz::TimeZone;
use serde_json::json;
use sorta_core::names::{FileType, Recipe, Replace};
use sorta_core::{Error, Job, Record, Request, Result, Rules, Sorta, Status};

use crate::output::{Output, print_line, size};
use crate::run::{apply, review};
use crate::{Command, Global, Names, Preset, config, update};

pub fn run(command: Command, global: &Global, output: &Output) -> Result<()> {
    let sorta = Sorta::from_env()?;
    let job = Job::default();
    let request = |dir: PathBuf, look_deep: bool| Request {
        root: dir,
        rules: rules(global),
        max_depth: global.recurse_level.unwrap_or(if global.recursive || look_deep { usize::MAX } else { 0 }),
        anyway: global.anyway,
        ..Request::default()
    };
    match command {
        Command::Sort { dir, inline } => {
            let mut request = request(dir, false);
            if let Some(text) = inline {
                // Lets one line hold several rules.
                let text = text.replace("\\n", "\n");
                let is_yaml = text.lines().any(|line| line.trim_start().starts_with("rules:"));
                request.rules = Rules::Text(if is_yaml { text } else { text.replace(';', "\n") });
            }
            review(&sorta, &sorta.plan_sort(&request, &job)?, global, output)?;
        }
        Command::Duplicates { dir, keep, trash, nuke } => {
            let mut request = request(dir, true);
            for choice in keep {
                let (group, path) = choice
                    .split_once('=')
                    .ok_or_else(|| Error::new("usage", format!("--keep needs GROUP=PATH, not {choice:?}")))?;
                request.keepers.insert(group.to_owned(), path.to_owned());
            }
            let plan = sorta.plan_duplicates(&request, &job)?;
            let plan = if trash { plan.with_copies_in_trash() } else { plan };
            if nuke && !global.yes && !global.dry_run && !output.can_ask() {
                return Err(Error::new(
                    "confirmation_required",
                    "--nuke deletes files for good. Add --yes to go ahead",
                ));
            }
            if nuke && global.yes && !plan.operations.is_empty() {
                // Report only the deletion.
                let record = sorta.apply(&plan, None, &job)?;
                return delete(&sorta, &record, output);
            }
            if let Some(record) = review(&sorta, &plan, global, output)?
                && nuke
            {
                delete(&sorta, &record, output)?;
            }
        }
        Command::Rename { dir, names } => {
            let mut plan = sorta.plan_rename(&request(dir, false), &recipe(names)?, &job)?;
            // Only what changes is news here, and a folder can have thousands of other files.
            plan.unmatched.clear();
            review(&sorta, &plan, global, output)?;
        }
        Command::Move { dir, list } => {
            let moves = read_moves(list.as_deref())?;
            review(&sorta, &sorta.plan_moves(&request(dir, true), &moves, &job)?, global, output)?;
        }
        Command::Apply { token, only } => {
            let plan = sorta.load_preview(&token)?;
            apply(&sorta, &plan, only.map(|ids| ids.into_iter().collect()).as_ref(), output)?;
        }
        Command::Undo { dir, id } => {
            let record = match (id, dir) {
                (Some(id), _) => sorta.find(&id)?,
                (None, dir) => {
                    let dir = dir.unwrap_or_else(|| PathBuf::from("."));
                    sorta
                        .last_to_undo(&dir)?
                        .ok_or_else(|| Error::new("nothing_to_undo", format!("nothing to undo in {}", dir.display())))?
                }
            };
            review(&sorta, &sorta.undo_plan(&record.id)?, global, output)?;
        }
        Command::History { dir, oneline } => history(&sorta, dir.as_deref(), oneline, output)?,
        Command::Recover { dismiss } => recover(&sorta, dismiss, output)?,
        Command::Config { within, command } => config::run(command, &within, &sorta, &rules(global), global, output)?,
        Command::Large { dir, count } => {
            let files = sorta.largest(&request(dir, true), count, &job)?;
            let value = files.iter().map(|(path, size)| json!({"path": path, "size": size})).collect();
            output
                .result(value, || files.iter().map(|(path, bytes)| format!("{:>8}  {path}\n", size(*bytes))).collect());
        }
        Command::CheckIgnore { paths } => check_ignore(&sorta, &paths, &rules(global), output)?,
        Command::Guide => print_line(include_str!("guide.txt").trim_end()),
        Command::Skill => print_line(include_str!("skill.txt").trim_end()),
        Command::Update => update::run(output)?,
        Command::FinishUpdate { app, setup, version, args } => {
            sorta_update::finish(sorta.data_dir(), &app, &setup, &version, &args)?;
        }
        Command::Version => {
            let version = env!("CARGO_PKG_VERSION");
            output.result(json!({"version": version}), || format!("sorta {version}"));
        }
    }
    Ok(())
}

fn recipe(names: Names) -> Result<Recipe> {
    let preset = names.preset.map(|preset| match preset {
        Preset::Photos => FileType::Photos,
        Preset::Music => FileType::Music,
        Preset::Documents => FileType::Documents,
    });
    let recipe = Recipe {
        files: names.files.or(preset),
        clean: names.clean,
        replace: names.find.map(|find| Replace { find, with: names.replace.unwrap_or_default(), regex: names.regex }),
        pattern: names.pattern.or_else(|| preset.map(FileType::pattern)),
        case: names.case,
    };
    if recipe.changes_nothing() {
        return Err(Error::new("usage", "say how to rename: --clean, --find, --pattern, --preset or --case"));
    }
    Ok(recipe)
}

fn rules(global: &Global) -> Rules {
    global.config_path.clone().map_or(Rules::Automatic, Rules::File)
}

fn read_moves(list: Option<&Path>) -> Result<BTreeMap<String, String>> {
    let text = match list {
        Some(path) => std::fs::read_to_string(path).map_err(|e| Error::io(path, &e))?,
        None if io::stdin().is_terminal() => {
            return Err(Error::new("usage", "say which file has the list, or send it to standard input"));
        }
        None => io::read_to_string(io::stdin()).map_err(|e| Error::io(Path::new("standard input"), &e))?,
    };
    serde_json::from_str(&text).map_err(|e| {
        Error::new("invalid_list", format!("the list must be JSON like {{\"old path\": \"new path\"}}: {e}"))
    })
}

fn delete(sorta: &Sorta, record: &Record, output: &Output) -> Result<()> {
    let freed = sorta.delete_set_aside(record, &Job::default())?;
    let count = record.operations.len();
    let value = json!({"status": "deleted", "root": record.root, "count": count, "freed": freed});
    output.result(value, || format!("Deleted {count} extra copies and freed {}.", size(freed)));
    Ok(())
}

fn history(sorta: &Sorta, dir: Option<&Path>, oneline: bool, output: &Output) -> Result<()> {
    let records = sorta.records(dir)?;
    let value = records
        .iter()
        .map(|record| {
            json!({
                "id": record.id, "root": record.root, "mode": record.mode, "status": record.status,
                "created_at": record.created_at, "summary": record.summary(), "count": record.operations.len(),
                "can_undo": record.can_undo(), "undo_of": record.undo_of, "undone_by": record.undone_by,
            })
        })
        .collect();
    output.result(value, || {
        if records.is_empty() {
            return "No changes yet.".into();
        }
        let line = |record: &Record| {
            if oneline {
                let count = record.operations.len();
                return format!("{} {} {count} {}\n", record.id, record.mode.as_str(), record.root);
            }
            let time = record.created_at.to_zoned(TimeZone::system()).strftime("%Y-%m-%d %H:%M");
            let state = match record.status {
                Status::Done if record.undone_by.is_some() => "  (undone)",
                Status::Done => "",
                Status::Applying => "  (interrupted)",
                Status::RolledBack => "  (put back)",
                Status::NeedsAttention => "  (needs attention)",
            };
            format!("{time}  {:<20}  {}{state}\n", record.summary(), record.root)
        };
        records.iter().map(line).collect()
    });
    Ok(())
}

fn recover(sorta: &Sorta, dismiss: bool, output: &Output) -> Result<()> {
    let mut results = Vec::new();
    let mut text = String::new();
    for record in sorta.interrupted()? {
        let job = Job::default();
        let result = if dismiss { sorta.dismiss(&record.id, &job) } else { sorta.recover(&record.id, &job) };
        match result {
            Ok(done) => {
                let warnings = if dismiss { Vec::new() } else { done.warnings };
                text += &match (dismiss, warnings.is_empty()) {
                    (true, _) => format!("{}: left as it is\n", done.root),
                    (false, true) => format!("{}: every file is back\n", done.root),
                    (false, false) => {
                        let lines: String = warnings.iter().map(|warning| format!("  {warning}\n")).collect();
                        format!("{}: some files need a look\n{lines}", done.root)
                    }
                };
                results.push(json!({"id": done.id, "root": done.root, "status": done.status, "warnings": warnings}));
            }
            // One missing disk shouldn't stop the others.
            Err(error) => {
                text += &format!("{}: {error}\n", record.root);
                results.push(json!({"id": record.id, "root": record.root, "error": error}));
            }
        }
    }
    output.result(json!(results), || if text.is_empty() { "Nothing to recover.".into() } else { text });
    Ok(())
}

fn check_ignore(sorta: &Sorta, given: &[PathBuf], rules: &Rules, output: &Output) -> Result<()> {
    let (dir, path) = match given {
        [dir, path] => (dir.clone(), path.clone()),
        [path, ..] => (PathBuf::from("."), path.clone()),
        [] => return Err(Error::new("usage", "a path is required")),
    };
    let absolute = |path: &Path| std::path::absolute(path).map_err(|e| Error::io(path, &e));
    let dir = absolute(&dir)?;
    let path = if path.is_absolute() { path } else { dir.join(path) };
    let outside = || Error::new("invalid_path", format!("{} is not inside {}", path.display(), dir.display()));
    let rel = path.strip_prefix(&dir).ok().and_then(Path::to_str).ok_or_else(outside)?.replace('\\', "/");
    let rel = rel.strip_prefix("./").unwrap_or(&rel);
    sorta_core::paths::validate(rel)?;
    let rule = sorta.explain_ignore(&dir, rel, rules)?;
    let value = json!({
        "path": rel, "ignored": rule.is_some(),
        "pattern": rule.as_ref().map(|rule| &rule.pattern), "source": rule.as_ref().map(|rule| &rule.source),
    });
    output.result(value, || match &rule {
        Some(rule) if rule.source.starts_with("a ") || rule.source.starts_with("an ") => {
            format!("{rel} is left alone: {} is {}", rule.pattern, rule.source)
        }
        Some(rule) => format!("{rel} is ignored by {:?} from {}", rule.pattern, rule.source),
        None => format!("{rel} is not ignored"),
    });
    Ok(())
}
