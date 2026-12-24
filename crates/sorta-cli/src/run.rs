//! Showing a plan, asking about it and applying it.

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use serde_json::{Value, json};
use sorta_core::{Error, Job, Mode, Operation, Plan, Record, Result, Skipped, Sorta};

use crate::Global;
use crate::output::{Output, print_line, size};

/// How many files to list for each folder before saying "and 12 more".
const SHOWN: usize = 8;

/// Previews a plan, then applies it if `--yes` was given or the person agrees.
pub fn review(sorta: &Sorta, plan: &Plan, global: &Global, output: &Output) -> Result<Option<Record>> {
    if global.yes && !plan.operations.is_empty() {
        return apply(sorta, plan, None, output).map(Some);
    }
    let ask = output.can_ask() && !global.dry_run && !plan.operations.is_empty();
    let token = if ask { String::new() } else { sorta.save_preview(plan)? };
    let value = json!({
        "status": "preview",
        "token": token,
        "root": plan.root,
        "mode": plan.mode,
        "summary": plan.summary,
        "changes": changes(&plan.operations),
        "skipped": plan.skipped,
        "unmatched": plan.unmatched,
        "warnings": plan.warnings,
        "duplicate_groups": plan.duplicate_groups.iter().map(|group| {
            json!({"id": group.id, "keep": group.keeper, "members": group.members, "size": group.size})
        }).collect::<Vec<_>>(),
    });
    output.result(value, || {
        let mut text = describe(plan);
        if !ask && !plan.operations.is_empty() {
            text += &format!("\nNothing has changed. To go ahead: sorta apply {token}\n");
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
    let value = json!({
        "status": "applied",
        "id": record.id,
        "root": record.root,
        "mode": record.mode,
        "summary": record.summary(),
        "changes": changes(&record.operations),
        "skipped": record.skipped,
        "notes": record.notes,
    });
    output.result(value, || {
        let mut text = format!("{}.\n{}", record.summary(), skipped(&record.skipped));
        for note in &record.notes {
            text += &format!("Note: {}: {}\n", note.path, note.reason);
        }
        if record.can_undo() {
            text += &format!("To put them back: sorta undo {}\n", quoted(&record.root));
        }
        text
    });
    Ok(record)
}

/// Asks which changes to make. `None` means the person said no.
fn choose(plan: &Plan) -> Result<Option<HashSet<String>>> {
    const CHOOSE: &str = "Let me choose";
    const NO: &str = "No";
    let cancelled = |e| match e {
        inquire::InquireError::OperationCanceled | inquire::InquireError::OperationInterrupted => Ok(None),
        e => Err(Error::new("command_error", e.to_string())),
    };
    let question = format!("{}?", plan.summary.trim_end_matches('.'));
    match inquire::Select::new(&question, vec!["Yes", CHOOSE, NO]).prompt() {
        Ok(CHOOSE) => {}
        Ok(NO) => return Ok(None),
        // Copies that may be there on purpose only go if someone picks them.
        Ok(_) => return Ok(Some(plan.operations.iter().filter(|op| !op.optional).map(|op| op.id.clone()).collect())),
        Err(e) => return cancelled(e),
    }

    struct Choice<'a>(&'a Operation);
    impl fmt::Display for Choice<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "{} → {}", self.0.source, self.0.destination)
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
            "size": op.size, "reason": op.reason,
        })
    };
    operations.iter().map(change).collect()
}

fn describe(plan: &Plan) -> String {
    let mut text = String::new();
    if plan.operations.is_empty() {
        text += match plan.mode {
            Mode::Duplicates => "No duplicates found.\n",
            Mode::Undo => "None of the files can be put back.\n",
            _ => "Nothing to change.\n",
        };
    }

    let mut folders: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for op in &plan.operations {
        let (folder, name) = op.destination.rsplit_once('/').unwrap_or((".", &op.destination));
        let renamed = !op.is_extra_copy() && op.source.rsplit('/').next() != Some(name);
        let line = if renamed { format!("{} → {name}", op.source) } else { op.source.clone() };
        let heading = if op.is_extra_copy() { "Extra copies" } else { folder };
        folders.entry(heading).or_default().push(line);
    }
    for (folder, files) in folders {
        text += &format!("{} ({})\n", sorta_core::shown(folder), files.len());
        text += &list(&files);
    }
    let bytes: u64 = plan.operations.iter().filter(|op| op.is_extra_copy()).map(|op| op.size).sum();
    if bytes > 0 {
        text += &format!("The extra copies take up {}.\n", size(bytes));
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
    let mut text: String = lines.iter().take(SHOWN).map(|line| format!("  {line}\n")).collect();
    if lines.len() > SHOWN {
        text += &format!("  and {} more\n", lines.len() - SHOWN);
    }
    text
}

fn quoted(path: &str) -> String {
    if path.contains(char::is_whitespace) { format!("\"{path}\"") } else { path.to_owned() }
}
