use std::collections::BTreeMap;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};

use jiff::tz::TimeZone;
use serde_json::json;
use sorta_core::{Error, Job, Record, Request, Result, Rules, Sorta, Status, Verdict};

use crate::output::{Output, print_line, size, visible};
use crate::run::{apply, apply_together, review};
use crate::{Command, Global, rules, say, update, watch};

pub fn run(command: Command, global: &Global, output: &Output) -> Result<()> {
    if global.dry_run
        && matches!(
            command,
            Command::Apply { .. }
                | Command::Recover { .. }
                | Command::Update
                | Command::FinishUpdate { .. }
                // An editor changes the file, and a folder without rules of its own would get one first.
                | Command::Rules { command: Some(rules::Command::Open), .. }
        )
    {
        return Err(Error::new("usage", "this command cannot be run with --dry-run"));
    }
    let sorta = Sorta::from_env()?;
    let job = Job::default();
    let request = |dir: PathBuf| Request { root: dir, anyway: global.anyway, ..Request::default() };
    match command {
        Command::Sort { dir, rules } => {
            let request = Request { rules: rules.map_or(Rules::Automatic, Rules::File), ..request(dir) };
            review(&sorta, &sorta.plan_sort(&request, &job)?, global, output)?;
        }
        Command::Do { dir, flags, keep } => {
            let rule = flags.rule(None)?;
            rules::allow_typed(&rule, &sorta, global, output)?;
            if let Some(command) = &rule.also.run
                && !output.can_ask()
                && !sorta.command_allowed(command)
            {
                let message = "this command isn't allowed on this computer yet. Show it to the person, and if they \
                               agree: sorta rules allow --command 'THE COMMAND' --yes";
                return Err(Error::new("command_not_allowed", message));
            }
            let mut request = request(dir);
            for choice in keep {
                let (group, path) = choice
                    .split_once('=')
                    .ok_or_else(|| Error::new("usage", format!("--keep needs GROUP=PATH, not {choice:?}")))?;
                request.keepers.insert(group.to_owned(), path.to_owned());
            }
            let config = sorta.config(Some(&request.root), &Rules::Automatic)?.config;
            let mut plan = sorta.plan_once(&request, &rule, &config, &job)?;
            // Only what changes is news here, and a folder can have thousands of other files.
            plan.unmatched.clear();
            review(&sorta, &plan, global, output)?;
        }
        Command::Say { words, within } => {
            say::run(&words.join(" "), within.as_deref(), &sorta, global, output)?;
        }
        Command::Rules { within, command } => {
            rules::run(command.unwrap_or(rules::Command::List), &within, &sorta, global, output)?;
        }
        Command::Templates { command } => {
            rules::templates(command.unwrap_or(rules::TemplateCommand::List), &sorta, global, output)?;
        }
        Command::Watch { dir: None } => watch::list(&sorta, output),
        Command::Watch { dir: Some(dir) } => watch::set(&dir, true, &sorta, global, output)?,
        Command::Unwatch { dir } => watch::set(&dir, false, &sorta, global, output)?,
        Command::Move { dir, list } => {
            let moves = read_moves(list.as_deref())?;
            review(&sorta, &sorta.plan_moves(&request(dir), &moves, &job)?, global, output)?;
        }
        Command::Apply { tokens, only } => {
            let plans = tokens.iter().map(|token| sorta.load_preview(token)).collect::<Result<Vec<_>>>()?;
            let only = only.map(|ids| ids.into_iter().collect());
            match plans.as_slice() {
                [plan] => {
                    apply(&sorta, plan, only.as_ref(), output)?;
                }
                plans => apply_together(&sorta, plans, only.as_ref(), output)?,
            }
        }
        Command::Undo { dir, id } => {
            let plan = match (id, dir) {
                (Some(id), _) => sorta.undo_plan(&sorta.find(&id)?.id)?,
                (None, dir) => {
                    let dir = dir.unwrap_or_else(|| PathBuf::from("."));
                    let (record, plan) = sorta.last_undo(&dir)?.ok_or_else(|| {
                        Error::new("nothing_to_undo", format!("nothing to undo in {}", dir.display()))
                    })?;
                    match plan {
                        Some(plan) => plan,
                        None => sorta.undo_plan(&record.id)?,
                    }
                }
            };
            review(&sorta, &plan, global, output)?;
        }
        Command::History { dir } => history(&sorta, dir.as_deref(), output)?,
        Command::Recover { dismiss } => recover(&sorta, dismiss, output)?,
        Command::Large { dir, count } => {
            let request = Request { max_depth: usize::MAX, ..request(dir) };
            let files = sorta.largest(&request, count, &job)?;
            let value = files.iter().map(|(path, size)| json!({"path": path, "size": size})).collect();
            output.result(value, || {
                files.iter().map(|(path, bytes)| format!("{:>8}  {}\n", size(*bytes), visible(path))).collect()
            });
        }
        Command::Why { file, within } => why(&sorta, &file, within.as_deref(), output)?,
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

fn history(sorta: &Sorta, dir: Option<&Path>, output: &Output) -> Result<()> {
    let records = sorta.records(dir)?;
    let value = records
        .iter()
        .map(|record| {
            json!({
                "id": record.id, "root": record.root, "mode": record.mode, "status": record.status,
                "created_at": record.created_at, "summary": record.summary(), "count": record.operations.len(),
                "can_undo": record.can_undo(), "undo_of": record.undo_of, "undone_by": record.undone_by, "batch": record.batch,
            })
        })
        .collect();
    output.result(value, || {
        if records.is_empty() {
            return "No changes yet.".into();
        }
        let line = |record: &Record| {
            let time = record.created_at.to_zoned(TimeZone::system()).strftime("%Y-%m-%d %H:%M");
            let state = match record.status {
                Status::Done if record.undone_by.is_some() => "  (undone)",
                Status::Done => "",
                Status::Applying => "  (interrupted)",
                Status::RolledBack => "  (put back)",
                Status::NeedsAttention => "  (needs attention)",
            };
            format!("{time}  {:<20}  {}{state}\n", record.summary(), visible(&record.root))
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
                let mut warnings = done.warnings.clone();
                if !dismiss {
                    warnings.extend(
                        done.skipped.iter().map(|item| format!("{}: {}", visible(&item.path), visible(&item.reason))),
                    );
                }
                text += &match (dismiss, warnings.is_empty()) {
                    (true, _) => format!("{}: left as it is\n", done.root),
                    (false, true) => format!("{}: every file is back\n", done.root),
                    (false, false) => {
                        let lines: String = warnings.iter().map(|warning| format!("  {warning}\n")).collect();
                        let accept = if done.is_pending() {
                            "Once they are fine as they are: sorta recover --dismiss\n"
                        } else {
                            ""
                        };
                        format!("{}: some files need a look\n{lines}{accept}", done.root)
                    }
                };
                results.push(json!({"id": done.id, "root": done.root, "status": done.status, "warnings": done.warnings, "skipped": done.skipped}));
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

fn why(sorta: &Sorta, file: &Path, within: Option<&Path>, output: &Output) -> Result<()> {
    let absolute = |path: &Path| std::path::absolute(path).map_err(|e| Error::io(path, &e));
    // The real folders, so that a link or `..` on the way makes no difference. A link that is the file stays itself.
    let real = |dir: &Path| dir.canonicalize().map(watch::plain).unwrap_or_else(|_| dir.to_path_buf());
    let file = absolute(file)?;
    let file = match (file.parent(), file.file_name()) {
        (Some(dir), Some(name)) => real(dir).join(name),
        _ => file,
    };
    let folder = match within {
        Some(dir) => real(&absolute(dir)?),
        None => file.parent().map(Path::to_path_buf).unwrap_or_default(),
    };
    let outside = || Error::new("invalid_path", format!("{} is not inside {}", file.display(), folder.display()));
    let rel = file.strip_prefix(&folder).ok().and_then(Path::to_str).ok_or_else(outside)?.replace('\\', "/");
    sorta_core::paths::validate(&rel)?;
    if let Some(ignore) = sorta.explain_ignore(&folder, &rel, &Rules::Automatic)? {
        let value = json!({"path": rel, "ignored": true, "pattern": ignore.pattern, "source": ignore.source});
        output.result(value, || {
            if ignore.source.starts_with("a ") || ignore.source.starts_with("an ") {
                format!("{rel} is left alone: {} is {}", ignore.pattern, ignore.source)
            } else {
                format!("{rel} is ignored by {:?} from {}", ignore.pattern, ignore.source)
            }
        });
        return Ok(());
    }
    let config = sorta.config(Some(&folder), &Rules::Automatic)?.config;
    let trial = sorta.try_rules(&folder, &file, &config)?;
    let takes = trial.verdicts.iter().position(|verdict| *verdict == Verdict::Takes);
    let rules: Vec<_> = config
        .rules
        .iter()
        .zip(&trial.verdicts)
        .enumerate()
        .map(|(i, (rule, verdict))| {
            let (fits, why) = match verdict {
                Verdict::Takes | Verdict::TooLate => (true, None),
                Verdict::No(why) => (false, Some(why.clone())),
            };
            json!({"number": i + 1, "title": rule.title(), "fits": fits, "why_not": why})
        })
        .collect();
    let value = json!({
        "path": rel, "ignored": false, "taken_by": takes.map(|i| i + 1), "goes_to": trial.place,
        "blocked": trial.blocked, "rules": rules, "hidden_or_ignored_by": trial.ignored, "goes_with": trial.with,
    });
    output.result(value, || {
        // `.*` is every hidden file.
        if let Some(pattern) = &trial.ignored {
            return if pattern == ".*" {
                format!("{rel} is left alone: hidden files stay where they are")
            } else {
                format!("{rel} is ignored by {pattern:?}")
            };
        }
        let mut text = match (takes, &trial.place) {
            (Some(i), Some(place)) => {
                let rule = &config.rules[i];
                let to = match () {
                    () if rule.trash => "the Trash".to_owned(),
                    () if rule.leaves() => "where it is, as the rule leaves it alone".to_owned(),
                    () => place.clone(),
                };
                format!("Rule {} ({}) takes it, to {to}\n", i + 1, rule.title())
            }
            _ => "No rule moves it.\n".to_owned(),
        };
        if let Some(leader) = &trial.with {
            text += &format!("It goes where {leader} goes\n");
        }
        if let Some(blocked) = &trial.blocked {
            text += &format!("It can't go there: {blocked}\n");
        }
        for (i, (rule, verdict)) in config.rules.iter().zip(&trial.verdicts).enumerate() {
            let says = match verdict {
                Verdict::Takes => "takes it",
                Verdict::TooLate => "fits, but a rule above takes it",
                Verdict::No(why) => why,
            };
            text += &format!("{:>3}. {}: {says}\n", i + 1, rule.title());
        }
        text
    });
    Ok(())
}
