//! `sorta say`: what the app's ⌘K bar does, from a terminal or another launcher. The words are read by the same code.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sorta_core::i18n::{Lang, set_language};
use sorta_core::{Error, Job, Plan, Result, Sorta, apart};
use sorta_words::{Planned, Spots, plan_once, roots, understand_in};

use sorta_words::sentence::{Part, What};

use crate::Global;
use crate::output::{Output, print_line, visible};
use crate::rule::Shown;
use crate::run::{apply_together, changes, describe, review};
use crate::watch::{Settings, plain};

pub fn run(words: &str, within: Option<&Path>, sorta: &Sorta, global: &Global, output: &Output) -> Result<()> {
    let settings = Settings::read(sorta);
    let saved = settings.folders.iter().map(|(path, _)| path.clone()).filter(|path| path.is_dir());
    let mut folders: Vec<PathBuf> = roots(saved).into_iter().map(|(path, _)| path).collect();
    let mut here = None;
    if let Some(dir) = within {
        let real = |path: &Path| path.canonicalize().ok().filter(|path| path.is_dir());
        let full = real(dir).ok_or_else(|| Error::new("invalid_root", format!("{} is not a folder", dir.display())))?;
        let at = folders.iter().position(|path| real(path).as_ref() == Some(&full));
        here = Some(at.unwrap_or_else(|| {
            folders.push(plain(full));
            folders.len() - 1
        }));
    }
    if folders.is_empty() {
        let message = "Sorta has no folders to look in yet. Add one in the app, or say which with --in DIR";
        return Err(Error::new("no_folders", message));
    }

    let (spots, names) = Spots::look(sorta, &folders);
    let here = here.and_then(|at| spots.of_path(&folders[at]));
    // The words can be in the language of the app. What the command says is English.
    set_language(language(&settings));
    let read = understand_in(words, &spots, &names, here);
    set_language(Lang::English);

    let mut said: Vec<&Part> = read.parts.iter().collect();
    // Where to look, then which files, then what happens to them.
    said.sort_by_key(|part| place_in_order(&part.what));
    let parts: Vec<Value> = said
        .iter()
        .map(|part| {
            let (what, value) = spots.says(&part.what);
            let kind = ["place", "files", "action"][place_in_order(&part.what)];
            json!({"words": words.get(part.at.clone()), "kind": kind, "what": what, "value": value})
        })
        .collect();
    let Some(rule) = &read.rule else {
        let why = read.why_not.unwrap_or_default();
        if !output.json || global.yes {
            return Err(Error::new("not_understood", why));
        }
        // Something else can still be typed.
        output.result(
            json!({"status": "unclear", "why": why, "typing": read.typing, "parts": parts, "unknown": read.unknown}),
            String::new,
        );
        return Ok(());
    };
    if rule.also.run.is_some() {
        return Err(Error::new("command_not_allowed", "words can't run a command"));
    }
    let looked_in = spots.paths(&read.places);
    let Planned { mut plans, mut failed } = plan_once(sorta, rule, &looked_in, &folders, &Job::default())?;
    if plans.is_empty()
        && let Some((_, error)) = failed.pop()
    {
        return Err(error);
    }
    // Two folders can send files with one name to the same place.
    apart(&mut plans);
    for plan in &mut plans {
        // Only what changes is news here.
        plan.unmatched.clear();
    }
    let failed: Vec<Value> = failed.iter().map(|(root, error)| json!({"root": root, "error": error})).collect();

    plans.retain(|plan| !plan.operations.is_empty() || !read.finds && !plan.skipped.is_empty());
    if read.finds {
        let files = |plan: &Plan| json!({"root": plan.root, "files": changes(&plan.operations).into_iter().map(found).collect::<Vec<_>>()});
        let value = json!({
            "status": "found", "parts": parts, "looked_in": looked_in,
            "folders": plans.iter().map(files).collect::<Vec<_>>(), "failed": failed,
        });
        output.result(value, || {
            let files = plans.iter().flat_map(|plan| {
                plan.operations
                    .iter()
                    .map(|op| format!("{}\n", visible(&sorta_core::full_path(&plan.root, &op.source))))
            });
            let text: String = files.collect();
            if text.is_empty() {
                "No file fits.".into()
            } else {
                text + "Say what happens to them, such as \"to Work\".\n"
            }
        });
        return Ok(());
    }

    let picked = plans.iter().flat_map(|plan| &plan.operations).any(|op| !op.optional);
    if global.yes && picked {
        return apply_together(sorta, &plans, None, output);
    }
    if !output.json
        && let [plan] = plans.as_slice()
    {
        return review(sorta, plan, global, output).map(|_| ());
    }
    let tokens = plans.iter().map(|plan| sorta.save_preview(plan)).collect::<Result<Vec<_>>>()?;
    let folder = |(plan, token): (&Plan, &String)| {
        json!({
            "token": token, "root": plan.root, "summary": plan.summary,
            "changes": changes(&plan.operations), "skipped": plan.skipped, "warnings": plan.warnings,
        })
    };
    let value = json!({
        "status": "preview", "parts": parts, "rule": Shown::new(0, rule), "looked_in": looked_in,
        "folders": plans.iter().zip(&tokens).map(folder).collect::<Vec<_>>(), "failed": failed,
    });
    let ask = picked && output.can_ask() && !global.dry_run;
    output.result(value, || {
        if plans.is_empty() {
            return "No file fits.".into();
        }
        let mut text: String =
            plans.iter().map(|plan| format!("In {}\n{}\n", visible(&plan.root), describe(plan))).collect();
        if !ask {
            text += &format!("Nothing has changed. To go ahead: sorta apply {}\n", tokens.join(" "));
        }
        text
    });
    if ask {
        match inquire::Confirm::new("Go ahead?").with_default(false).prompt() {
            Ok(true) => apply_together(sorta, &plans, None, output)?,
            _ => print_line("Nothing has changed."),
        }
    }
    Ok(())
}

/// A file that the words found. It goes nowhere.
fn found(change: Value) -> Value {
    json!({"path": change["from"], "size": change["size"], "folder": change["folder"]})
}

/// The language that the app speaks.
fn language(settings: &Settings) -> Lang {
    let chosen = settings.language.as_deref().and_then(Lang::of);
    chosen.or_else(|| sys_locale::get_locales().find_map(|locale| Lang::of(&locale))).unwrap_or_default()
}

fn place_in_order(what: &What) -> usize {
    match what {
        What::Places(..) => 0,
        What::Files(..) | What::Folders | What::Subfolders(_) => 1,
        _ => 2,
    }
}
