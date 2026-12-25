//! Showing a plan, asking about it and applying it.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::path::Path;

use serde_json::{Value, json};
use sorta_core::{Error, Job, Kind, Mode, Operation, Plan, Record, Result, Rules, Skipped, Sorta, count_files};

use crate::Global;
use crate::output::{Output, print_line, quoted_path, size, visible};
use crate::rule::Shown;

/// How many files to list for each folder before saying "and 12 more".
const SHOWN: usize = 8;

/// The rules of the folder that take files in this plan, numbered as `sorta rules` numbers them.
fn rules_of(sorta: &Sorta, plan: &Plan) -> Vec<Shown> {
    let used: BTreeSet<usize> = plan.operations.iter().filter_map(|op| op.rule).collect();
    if plan.mode != Mode::Sort || used.is_empty() {
        return Vec::new();
    }
    let document = sorta.config(Some(Path::new(&plan.root)), &Rules::Automatic).ok();
    let rules = document.map(|document| document.config.rules).unwrap_or_default();
    used.into_iter().filter_map(|at| Some(Shown::new(at + 1, rules.get(at)?))).collect()
}

/// Previews a plan, then applies it if `--yes` was given or the person agrees.
pub fn review(sorta: &Sorta, plan: &Plan, global: &Global, output: &Output) -> Result<Option<Record>> {
    // Copies that may be there on purpose only go if someone picks them.
    if global.yes && plan.operations.iter().any(|op| !op.optional) {
        return apply(sorta, plan, None, output).map(Some);
    }
    let ask = output.can_ask() && !global.dry_run && !plan.operations.is_empty();
    let token = if ask { String::new() } else { sorta.save_preview(plan)? };
    let rules = rules_of(sorta, plan);
    let value = json!({
        "status": "preview",
        "token": token,
        "root": plan.root,
        "mode": plan.mode,
        "summary": plan.summary,
        "changes": changes(&plan.operations),
        "skipped": plan.skipped,
        "unmatched": plan.unmatched,
        "folder_copies": plan.folder_copies,
        "warnings": plan.warnings,
        "rules": rules,
        "duplicate_groups": plan.duplicate_groups.iter().map(|group| {
            json!({"id": group.id, "keep": group.keeper, "members": group.members, "size": group.size})
        }).collect::<Vec<_>>(),
    });
    output.result(value, || {
        let mut text = describe(plan);
        if !ask && !plan.operations.is_empty() {
            text += &format!("\nNothing has changed. To go ahead: sorta apply {token}\n");
            if plan.operations.iter().any(|op| op.optional) {
                text += "With --only ID,ID it makes just those changes, also ones that are not picked.\n";
            }
        }
        text
    });
    if !ask {
        return Ok(None);
    }
    let Some(selected) = choose(plan)? else {
        print_line("Nothing has changed.");
        return Ok(None);
    };
    apply(sorta, plan, Some(&selected), output).map(Some)
}

pub fn apply(sorta: &Sorta, plan: &Plan, selected: Option<&HashSet<String>>, output: &Output) -> Result<Record> {
    let record = sorta.apply(plan, selected, &Job::default())?;
    output.result(applied(&record), || {
        let mut text = format!("{}.\n{}", record.summary(), skipped(&record.skipped));
        for note in &record.notes {
            text += &format!("Note: {}: {}\n", visible(&note.path), note.reason);
        }
        if record.can_undo() {
            text += &format!("To put them back: sorta undo {}\n", quoted_path(&record.root));
        }
        text
    });
    Ok(record)
}

/// Applies plans of several folders, which are one change in the app's history.
pub fn apply_together(sorta: &Sorta, plans: &[Plan], only: Option<&HashSet<String>>, output: &Output) -> Result<()> {
    let batch = format!("{}-{}", jiff::Timestamp::now().as_nanosecond(), std::process::id());
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    for plan in plans {
        let picked = |op: &&Operation| only.map_or(!op.optional, |only| only.contains(&op.id));
        let ids: HashSet<String> = plan.operations.iter().filter(picked).map(|op| op.id.clone()).collect();
        if ids.is_empty() {
            continue;
        }
        // One folder that can't be changed doesn't keep the others from being sorted.
        match sorta.apply_in_batch(plan, &ids, &batch, &Job::default()) {
            Ok(record) => done.push(record),
            Err(error) => failed.push((plan.root.clone(), error)),
        }
    }
    if done.is_empty()
        && let Some((_, error)) = failed.pop()
    {
        return Err(error);
    }
    let folders: Vec<Value> = done.iter().map(applied).collect();
    let errors: Vec<Value> = failed.iter().map(|(root, error)| json!({"root": root, "error": error})).collect();
    output.result(json!({"status": "applied", "folders": folders, "failed": errors}), || {
        let mut text = String::new();
        for record in &done {
            text += &format!("{}: {}.\n{}", visible(&record.root), record.summary(), skipped(&record.skipped));
            for note in &record.notes {
                text += &format!("Note: {}: {}\n", visible(&note.path), note.reason);
            }
            if record.can_undo() {
                text += &format!("To put them back: sorta undo {}\n", quoted_path(&record.root));
            }
        }
        for (root, error) in &failed {
            text += &format!("{}: {error}\n", visible(root));
        }
        text
    });
    Ok(())
}

fn applied(record: &Record) -> Value {
    json!({
        "status": "applied",
        "id": record.id,
        "root": record.root,
        "mode": record.mode,
        "summary": record.summary(),
        "changes": changes(&record.operations),
        "skipped": record.skipped,
        "notes": record.notes,
    })
}

/// Asks which changes to make. `None` means the person said no.
fn choose(plan: &Plan) -> Result<Option<HashSet<String>>> {
    const CHOOSE: &str = "Let me choose";
    const NO: &str = "No";
    let cancelled = |e| match e {
        inquire::InquireError::OperationCanceled | inquire::InquireError::OperationInterrupted => Ok(None),
        e => Err(Error::new("command_error", e.to_string())),
    };
    let picked: HashSet<String> = plan.operations.iter().filter(|op| !op.optional).map(|op| op.id.clone()).collect();
    // With nothing picked there is nothing to say yes to, only files to choose from.
    if !picked.is_empty() {
        let question = format!("{}?", plan.summary.trim_end_matches('.'));
        match inquire::Select::new(&question, vec!["Yes", CHOOSE, NO]).prompt() {
            Ok(CHOOSE) => {}
            Ok(NO) => return Ok(None),
            Ok(_) => return Ok(Some(picked)),
            Err(e) => return cancelled(e),
        }
    }

    struct Choice<'a>(&'a Operation);
    impl fmt::Display for Choice<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "{} → {}", visible(&self.0.source), visible(&self.0.destination))
        }
    }
    let all: Vec<usize> = (0..plan.operations.len()).filter(|i| !plan.operations[*i].optional).collect();
    let choices = plan.operations.iter().map(Choice).collect();
    match inquire::MultiSelect::new("Which files?", choices).with_default(&all).with_page_size(15).prompt() {
        Ok(chosen) if chosen.is_empty() => Ok(None),
        Ok(chosen) => Ok(Some(chosen.into_iter().map(|choice| choice.0.id.clone()).collect())),
        Err(e) => cancelled(e),
    }
}

pub fn changes(operations: &[Operation]) -> Vec<Value> {
    let change = |op: &Operation| {
        json!({
            "id": op.id, "kind": op.kind, "from": op.source, "to": op.destination,
            "size": op.size, "reason": op.reason, "rule": op.rule.map(|at| at + 1), "optional": op.optional, "folder": op.folder, "tags": op.tags,
        })
    };
    operations.iter().map(change).collect()
}

pub fn describe(plan: &Plan) -> String {
    let mut text = String::new();
    if plan.operations.is_empty() {
        text += match plan.mode {
            Mode::Duplicates => "No duplicates found.\n",
            Mode::Undo => "None of the files can be put back.\n",
            _ => "Nothing to change.\n",
        };
    }

    // A copied folder is one line, not one for each of its files.
    let in_copy: HashSet<&str> =
        plan.folder_copies.iter().flat_map(|copy| copy.files.iter().map(String::as_str)).collect();
    for copy in &plan.folder_copies {
        let (folder, original) = (visible(&copy.folder), visible(&copy.original));
        text += &match copy.differ.len() {
            0 => format!("{folder} is the same as {original} ({})\n", count_files(copy.files.len())),
            differ => format!(
                "{folder} is a copy of {original} ({} the same). These stay, as they differ:\n{}",
                count_files(copy.files.len()),
                list(&copy.differ[..differ])
            ),
        };
    }

    let mut folders: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for op in plan.operations.iter().filter(|op| !op.optional && !in_copy.contains(op.source.as_str())) {
        let (folder, name) = op.destination.rsplit_once('/').unwrap_or((".", &op.destination));
        let renamed = !op.is_extra_copy() && op.source.rsplit('/').next() != Some(name);
        let slash = if op.folder { "/" } else { "" };
        let mut line =
            if renamed { format!("{}{slash} → {name}{slash}", op.source) } else { format!("{}{slash}", op.source) };
        let tags = op.tags.join(", ");
        if !tags.is_empty() && op.kind != Kind::Tag {
            line += &format!("  (tag {tags})");
        }
        let heading = match op.kind {
            _ if op.is_extra_copy() => "Extra copies".to_owned(),
            Kind::Tag if op.untag.is_empty() => format!("Gets the tag {tags}"),
            Kind::Tag => format!("Loses the tag {}", op.untag.join(", ")),
            _ => sorta_core::shown(folder),
        };
        folders.entry(heading).or_default().push(line);
    }
    for (folder, files) in folders {
        text += &format!("{} ({})\n", visible(&folder), files.len());
        text += &list(&files);
    }
    let extra = plan.operations.iter().filter(|op| op.is_extra_copy() && !op.optional);
    let bytes: u64 = extra.map(|op| op.size).sum();
    if bytes > 0 {
        text += &format!("The extra copies take up {}.\n", size(bytes));
    }
    // Every one of these has its id, or nobody could pick it.
    let optional: Vec<&Operation> = plan.operations.iter().filter(|op| op.optional).collect();
    if !optional.is_empty() {
        text += &format!("Also identical, not picked ({})\n", optional.len());
        for op in optional {
            text += &format!("  {}  {}\n", op.id, visible(&op.source));
        }
    }
    text += &skipped(&plan.skipped);
    if !plan.unmatched.is_empty() {
        text += &format!("No rule for these ({})\n{}", plan.unmatched.len(), list(&plan.unmatched));
    }
    for warning in &plan.warnings {
        text += &format!("Note: {warning}\n");
    }
    text
}

fn skipped(skipped: &[Skipped]) -> String {
    if skipped.is_empty() {
        return String::new();
    }
    let lines: Vec<_> = skipped.iter().map(|item| format!("{}: {}", item.path, item.reason)).collect();
    format!("Left alone ({})\n{}", lines.len(), list(&lines))
}

fn list(lines: &[String]) -> String {
    let mut text: String = lines.iter().take(SHOWN).map(|line| format!("  {}\n", visible(line))).collect();
    if lines.len() > SHOWN {
        text += &format!("  and {} more\n", lines.len() - SHOWN);
    }
    text
}
