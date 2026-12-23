//! The rule editor: which files, where they go and what they are called, with what that does next to it.

use rune::{El, FileDialogOptions, ScrollSpec, TextEdit, TextStyle, Tx, col, icon, row, text};
use rune_kit::{
    Button, ButtonVariant, Checkbox, Dialog, IconButton, IconButtonVariant, Kit, Select, SelectAppearance,
    SelectOption, TextInput, glyphs,
};
use sorta_core::Trial;
use sorta_core::config::Config;

use super::picture::picture;
use super::{ChildIf, files, label, rename, small};
use crate::rows::{self, file_name};
use crate::rule::{Ask, Line, Naming, Preview, Split, new_name, trial_sentence};
use crate::state::{App, sentence};

/// Room for the longest title of a line.
const TITLES: f32 = 112.0;

fn section(k: &Kit, title: &str) -> El {
    let title = text(title.to_owned()).font(k.ty.ui_medium).color(k.c.text_base).role("heading");
    col().w_full().gap(8.0).child(title)
}

/// A title, what goes with it and room for the button that removes it.
fn line(k: &Kit, title: &str, input: El, remove: Option<El>) -> El {
    let title = text(title.to_owned()).font(k.ty.ui).color(k.c.text_muted);
    row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(row().w(TITLES).min_w(TITLES).child(title))
        .child(input.grow(1.0).min_w(0.0))
        .child(row().w(24.0).min_w(24.0).child_if(remove))
}

fn asked(k: &Kit, asked: &Line, again: bool) -> El {
    let (ask, key) = (asked.ask, asked.key.clone());
    let title = if again { "Also has" } else { ask.title() };
    let input = TextInput::new(&asked.edit)
        .label(title)
        .placeholder(if again { "acme" } else { ask.placeholder() })
        .width(None)
        .on_edit_opt({
            let key = key.clone();
            move |app: &mut App| app.rule.line_mut(&key)
        })
        .on_change(move |app: &mut App, _| if ask == Ask::Type { app.types_changed(false) } else { app.try_rule() })
        .on_blur(move |app: &mut App, _| {
            if ask == Ask::Type && app.rule.open {
                app.types_changed(true);
            }
        })
        .on_submit(|app: &mut App, _| app.save_rule());
    // Someone who opens the editor starts with the files, and not with a name.
    let input = if ask == Ask::Type { input.autofocus() } else { input };
    let input = input.build(k).key(key.clone());
    let remove = (!asked.fixed).then(|| {
        let key = key.clone();
        IconButton::new(&glyphs::CLOSE)
            .variant(IconButtonVariant::GhostMuted)
            .help(format!("Remove \u{201c}{title}\u{201d}"))
            .on_press(move |app: &mut App| app.remove_line(&key))
            .build(k)
            .key(format!("remove-{}", asked.key))
    });
    line(k, title, input, remove).key(format!("line:{key}"))
}

fn which_files(app: &App, k: &Kit) -> El {
    let mut names = 0;
    let lines = app.rule.lines.iter().map(|line| {
        names += usize::from(line.ask == Ask::Name);
        asked(k, line, line.ask == Ask::Name && names > 1)
    });
    let lines: Vec<El> = lines.collect();
    let ink = k.c.text_muted;
    let mut more = row().w_full().gap(6.0).flex_wrap().center_y();
    for ask in app.rule.left() {
        let add = move |app: &mut App, tx: &mut Tx| {
            let key = app.add_ask(ask);
            tx.focus(key, true);
        };
        let button = Button::new(ask.short())
            .icon(&glyphs::PLUS)
            .variant(ButtonVariant::Outline)
            .skin_with(move |skin| skin.ink(ink))
            .on_press(add);
        more = more.child(button.build(k).key(format!("add-ask:{}", ask.key())));
    }
    section(k, "Which files")
        .child(small(k, "They have to fit every line. A comma means \u{201c}or\u{201d}.").wrap())
        .children(lines)
        .child(more)
}

/// What a rule can do besides moving.
fn also(app: &App, k: &Kit) -> El {
    let rule = &app.rule;
    let unzip = rename::choice("Unzip", rule.unzip).on_press(|app: &mut App| {
        app.rule.unzip = !app.rule.unzip;
        app.try_rule();
    });
    let copy = rename::choice("Keep a copy", rule.copy_to.is_some()).on_press(|app: &mut App, tx: &mut Tx| {
        app.rule.copy_to = match app.rule.copy_to {
            Some(_) => None,
            None => {
                tx.focus("rule-copy".to_owned(), true);
                Some(TextEdit::default())
            }
        };
        app.try_rule();
    });
    let choices = row().w_full().gap(6.0).flex_wrap().child(copy.build(k).key("also-copy"));
    let mut choices = choices.child(unzip.build(k).key("also-unzip"));
    if !rule.trash {
        let run = rename::choice("Run a command", rule.run.is_some()).on_press(|app: &mut App, tx: &mut Tx| {
            app.rule.run = match app.rule.run {
                Some(_) => None,
                None => {
                    tx.focus("rule-command".to_owned(), true);
                    Some(TextEdit::default())
                }
            };
            app.try_rule();
        });
        choices = choices.child(run.build(k).key("also-run"));
    }
    let mut section = section(k, "Also").child(choices);
    if let Some(folder) = &rule.copy_to {
        let input = TextInput::new(folder)
            .label("Copy to")
            .placeholder("~/Backup")
            .width(None)
            .on_edit(|app: &mut App| app.rule.copy_to.get_or_insert_default())
            .on_change(|app: &mut App, _| app.try_rule())
            .on_submit(|app: &mut App, _| app.save_rule())
            .build(k)
            .key("rule-copy");
        section = section.child(line(k, "Copy to", input, None));
    }
    let section = section.child_if(rule.unzip.then(|| {
        small(k, "Each .zip file is unzipped into a new folder next to it, and the file itself is kept.").wrap()
    }));
    let Some(command) = rule.run.as_ref().filter(|_| !rule.trash) else { return section };
    let input = TextInput::new(command)
        .label("Command")
        .placeholder(if cfg!(windows) { "magick $env:SORTA_FILE out.png" } else { "ocrmypdf \"$1\" \"$1\"" })
        .width(None)
        .on_edit(|app: &mut App| app.rule.run.get_or_insert_default())
        .on_change(|app: &mut App, _| app.try_rule())
        .on_submit(|app: &mut App, _| app.save_rule())
        .build(k)
        .key("rule-command");
    let file = if cfg!(windows) { "$env:SORTA_FILE" } else { "$1" };
    let note =
        format!("It runs on each file after the move, and {file} is the file. Undo can't take back what it did.");
    section.child(line(k, "Command", input, None)).child(small(k, note).wrap())
}

fn split_select(app: &App) -> Select {
    let options = Split::ALL.map(|split| SelectOption::new(split.label(), split.label()));
    Select::options("rule-split", options)
        .label("Subfolders")
        .appearance(SelectAppearance::Field)
        .width(180.0)
        .current(Some(app.rule.split.label()))
        .open_state(&app.rule.split_menu, |app: &mut App| &mut app.rule.split_menu)
        .on_choose(|app: &mut App, id, _| {
            app.rule.split = Split::ALL.into_iter().find(|split| split.label() == id).unwrap_or_default();
            app.try_rule();
        })
}

fn where_to(app: &App, k: &Kit) -> El {
    let to = |trash: bool, name: &str, key: &str| {
        let choose = move |app: &mut App| {
            app.rule.trash = trash;
            app.try_rule();
        };
        rename::choice(name, app.rule.trash == trash).on_press(choose).build(k).key(key.to_owned())
    };
    let choices =
        row().gap(6.0).child(to(false, "A folder", "rule-to-folder")).child(to(true, "The Trash", "rule-trash"));
    let section = section(k, "Where they go").child(choices);
    if app.rule.trash {
        return section;
    }
    let folder = TextInput::new(&app.rule.folder)
        .label("Folder")
        .placeholder("Invoices")
        .width(None)
        .on_edit(|app: &mut App| &mut app.rule.folder)
        .on_change(|app: &mut App, _| app.try_rule())
        .on_submit(|app: &mut App, _| app.save_rule())
        .build(k)
        .key("rule-folder");
    let choose = IconButton::new(&glyphs::FOLDER_OPEN)
        .variant(IconButtonVariant::GhostMuted)
        .help("Choose a folder, here or anywhere else")
        .on_press(|_: &mut App, tx: &mut Tx| {
            let options = FileDialogOptions { title: "Choose where the files go".into(), ..Default::default() };
            tx.open_folder(options, |app: &mut App, answer, _| match answer {
                Ok(Some(path)) => app.choose_place(&path),
                Ok(None) => {}
                Err(e) => app.notice = Some(format!("Couldn't open the folder picker: {e}")),
            });
        })
        .build(k)
        .key("choose-place");
    section.child(line(k, "Folder", folder, Some(choose))).child(line(
        k,
        "Subfolders",
        row().child(split_select(app).build_trigger(k)),
        None,
    ))
}

fn names(app: &App, k: &Kit) -> El {
    let rule = &app.rule;
    let mut ways = row().w_full().gap(6.0).flex_wrap();
    for naming in Naming::ALL {
        let choose = move |app: &mut App| {
            app.rule.naming = naming;
            app.try_rule();
        };
        let button = rename::choice(naming.label(), rule.naming == naming).on_press(choose);
        ways = ways.child(button.build(k).key(naming.key()));
    }
    let section = section(k, "Their names").child(ways);
    match rule.naming {
        Naming::Keep => section,
        Naming::CleanUp => section.child(
            small(k, "\u{201c}Report copy (1)\u{201d} becomes \u{201c}Report\u{201d}, and dates look like 2026-12-22.")
                .wrap(),
        ),
        Naming::Build => {
            let input = rename::pieces(k, &rule.name)
                .invalid(rule.error.is_some())
                .on_edit(|app: &mut App| &mut app.rule.name.edit)
                .on_change(|app: &mut App, _| app.try_rule())
                .on_submit(|app: &mut App, _| app.save_rule())
                .build(k)
                .key("rule-pattern")
                .w_full();
            let clean = rule.name.uses_name().then(|| {
                Checkbox::new(rule.clean)
                    .label(rename::CLEAN_TOO)
                    .on_toggle(|app: &mut App| {
                        app.rule.clean = !app.rule.clean;
                        app.try_rule();
                    })
                    .build(k)
                    .key("rule-clean")
            });
            section
                .child(input)
                .child(rename::parts(k, &rule.name, "rule-pattern", App::toggle_rule_block))
                .child_if(clean.map(|clean| row().child(clean)))
        }
    }
}

/// Some of the files that the rule fits, with the names they get.
fn fitting(app: &App, k: &Kit, preview: &Preview) -> El {
    let here = file_name(&app.folder.path.to_string_lossy()).to_owned();
    let count = preview.count.unwrap_or_default();
    let tried = app.rule.tried.is_some();
    let title = match count {
        _ if tried => {
            return col().w_full().gap(8.0).child(small(k, "It fits this file.")).children(listed(app, k, preview));
        }
        0 => return small(k, format!("Nothing in {here} fits now.")).wrap(),
        count => format!("Fits {} in {here}", rows::files(count)),
    };
    let open = app.rule.listing;
    let more = count.saturating_sub(preview.files.len());
    let more = (open && more > 0).then(|| small(k, format!("and {more} more")).pl(36.0));
    let title = row()
        .gap(4.0)
        .center_y()
        .role("button")
        .label(format!("{title}. {} them", if open { "Hide" } else { "Show" }))
        .key("rule-files")
        .on_press(|app: &mut App| app.rule.listing = !app.rule.listing)
        .child(small(k, title))
        .child(icon(if open { &glyphs::CHEVRON_UP } else { &glyphs::CHEVRON_DOWN }, 16.0).color(k.c.icon_muted));
    let list = if open { listed(app, k, preview) } else { Vec::new() };
    col().w_full().gap(8.0).child(row().child(title)).children(list).child_if(more)
}

fn listed(app: &App, k: &Kit, preview: &Preview) -> Vec<El> {
    let line = |(old, place): &(String, String)| {
        let new = file_name(place).to_owned();
        let was = new_name(old, place).map(|_| small(k, format!("was {}", file_name(old))).truncate_middle().shrink());
        let words = col().grow(1.0).min_w(0.0).child(label(k, new).truncate_middle().shrink()).child_if(was);
        let line = row().w_full().gap(8.0).center_y().child(files::small_picture(app, k, old)).child(words);
        line.key(format!("lands:{old}"))
    };
    preview.files.iter().map(line).collect()
}

pub fn try_button(k: &Kit) -> El {
    Button::new("Try a file\u{2026}")
        .variant(ButtonVariant::Outline)
        .on_press(|_: &mut App, tx: &mut Tx| {
            let options = FileDialogOptions { title: "Choose a file to try".into(), ..Default::default() };
            tx.open_file(options, |app: &mut App, answer, _| match answer {
                Ok(Some(path)) => app.try_file(path),
                Ok(None) => {}
                Err(e) => app.notice = Some(format!("Couldn't open the file picker: {e}")),
            });
        })
        .help("See what happens to a file. You can also drop it here. It stays where it is.")
        .build(k)
        .key("try-file")
}

/// The picture of the rule, and what it does to files.
fn outcome(app: &App, k: &Kit) -> El {
    let mut side = col().w_full().gap(14.0).padding(16.0);
    let rule = app.rule.draft();
    side = match &rule {
        Err(e) if !app.rule.is_blank() => side.child(small(k, sentence(e)).wrap()),
        rule => side.child(picture(app, k, rule.as_ref().ok())),
    };
    if rule.is_err() {
        return side;
    }
    if let Some(why) = &app.rule.misfit {
        let name = app.rule.tried.as_ref().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();
        let words = format!("It doesn't fit {}: {why}.", file_name(&name));
        side = side.child(small(k, words).wrap().key("rule-misfit"));
    } else if let Some(preview) = &app.rule.preview
        && (preview.count.is_some() || app.rule.tried.is_some())
    {
        side = side.child(fitting(app, k, preview).key("rule-matches"));
    }
    let all = app.rule.tried.is_some().then(|| {
        Button::new("Show all")
            .variant(ButtonVariant::GhostMuted)
            .on_press(|app: &mut App| app.stop_trying())
            .build(k)
            .key("stop-trying")
    });
    side.child(row().gap(4.0).child(try_button(k)).child_if(all))
}

/// What the editor is open for.
fn what(app: &App) -> String {
    match app.rule.index {
        _ if app.rule.template => "Change template".to_owned(),
        Some(_) => format!("Change rule for {}", app.rules_owner()),
        None => format!("New rule for {}", app.rules_owner()),
    }
}

/// The name of the rule, in place of a title. Until someone types one, it is the folder's.
fn head(app: &App, k: &Kit, what: String) -> El {
    let rule = &app.rule;
    let folder = if rule.trash { Some("Trash".to_owned()) } else { rule.place().map(|_| rule.usual_title()) };
    let name = TextInput::new(&rule.title)
        .label("Name of the rule")
        .placeholder(folder.unwrap_or_else(|| "Name of the rule".into()))
        .plain()
        .text_style(TextStyle { size: 16.0, ..k.ty.ui_medium }.lh(22.0))
        .width(None)
        .on_edit(|app: &mut App| &mut app.rule.title)
        .on_change(|app: &mut App, _| app.rule.note = None)
        .on_submit(|app: &mut App, _| app.save_rule())
        .build(k)
        .key("rule-name");
    let close = IconButton::new(&glyphs::CLOSE)
        .variant(IconButtonVariant::Ghost)
        .help("Close")
        .on_press(|app: &mut App| app.close_rule())
        .build(k)
        .key("rule-close");
    let pencil = icon(&super::PENCIL, 16.0).color(k.c.icon_muted);
    let line = row().w_full().gap(8.0).center_y().pl(16.0).pr(12.0).py(12.0);
    line.child(pencil).child(name.grow(1.0).min_w(0.0).ml(-8.0)).child(small(k, what)).child(close)
}

pub fn editor(app: &App, k: &Kit, layer: &mut Vec<El>) {
    let rule = &app.rule;
    if !rule.open {
        return;
    }
    let error = rule.error.as_ref().map(|error| {
        text(error.clone()).font(k.ty.small).color(k.c.danger.fg).wrap().shrink().role("alert").key("rule-error")
    });
    let button = |name: &str, variant, key: &str, act: fn(&mut App)| {
        Button::new(name.to_owned()).variant(variant).on_press(act).build(k).key(key.to_owned())
    };
    let footer =
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child_if((!rule.template).then(|| {
                button("Save as template", ButtonVariant::GhostMuted, "save-as-template", App::save_as_template)
            }))
            .child_if(rule.note.filter(|_| error.is_none()).map(|note| small(k, note).role("status").key("rule-note")))
            .child_if(error)
            .child(row().grow(1.0))
            .child(button("Cancel", ButtonVariant::Ghost, "rule-cancel", App::close_rule))
            .child(button("Save", ButtonVariant::Contrast, "rule-save", App::save_rule));
    let form = col().w_full().px(16.0).pb(16.0).gap(20.0).child(which_files(app, k)).child(where_to(app, k));
    let form = form.child_if((!rule.trash).then(|| names(app, k))).child(also(app, k));
    let scroll = || ScrollSpec { stick_bottom: false };
    let form = col().key("rule-form").grow(1.0).flex_basis(0.0).min_w(0.0).h_full().scroll(scroll()).child(form);
    let side = col().key("rule-outcome").w(300.0).min_w(230.0).h_full().fill(k.c.text_base.alpha(0.03));
    let side = side.border_sides([0.0, 0.0, 0.0, 1.0], k.c.border_muted).scroll(scroll()).child(outcome(app, k));
    let what = what(app);
    Dialog::new("rule-editor", what.clone())
        .header(false)
        .open(true)
        .width(820.0)
        .height(620.0)
        .body_padded(false)
        .body_scrollable(false)
        .child(head(app, k, what))
        .child(row().w_full().grow(1.0).min_h(0.0).child(form).child(side).on_drop_files(super::dropped))
        .footer(footer)
        .on_close(|app: &mut App| app.close_rule())
        .build(k, layer);
    if !rule.trash {
        split_select(app).build_overlay(k, layer);
    }
}

/// What the rules do with the file that someone tries.
pub fn trial(app: &App, k: &Kit, trial: &Trial, config: &Config) -> El {
    let path = app.rules.tried.as_ref().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();
    let words = text(trial_sentence(trial, config)).font(k.ty.ui_medium).color(k.c.text_base).wrap();
    let close = IconButton::new(&glyphs::CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .help("Stop trying this file")
        .on_press(|app: &mut App| app.stop_trying())
        .build(k)
        .key("stop-trying");
    let words = row().role("status").grow(1.0).min_w(0.0).child(words);
    row()
        .key("trial")
        .w_full()
        .gap(10.0)
        .center_y()
        .child(files::small_picture(app, k, &path))
        .child(words)
        .child(close)
}
