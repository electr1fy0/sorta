//! The choices above the list in the Rename tab, and the lines in it.

use std::ops::Range;

use rune::{El, Icon, Key, PillStyle, Span, Tx, col, icon, row, text};
use rune_kit::{
    Button, ButtonVariant, Checkbox, IconButton, IconButtonVariant, Kit, Select, SelectAppearance, SelectOption,
    TextInput, glyphs,
};
use sorta_core::Operation;
use sorta_core::case::Case;
use sorta_core::names::Block;

use super::{ChildIf, files, label, small};
use crate::rename::{Kind, Way, title};
use crate::rows::file_name;
use crate::state::{App, Tab};

const CASES: [(Case, &str); 7] = [
    (Case::Lower, "my file"),
    (Case::Title, "My File"),
    (Case::Kebab, "my-file"),
    (Case::Snake, "my_file"),
    (Case::Camel, "myFile"),
    (Case::Pascal, "MyFile"),
    (Case::Upper, "MY_FILE"),
];

pub fn options(app: &App, k: &Kit) -> El {
    let rename = &app.rename;
    let mut ways = row().w_full().gap(6.0).flex_wrap();
    for way in Way::ALL {
        let chosen = rename.way == way;
        let button = Button::new(way.label())
            .variant(if chosen { ButtonVariant::Contrast } else { ButtonVariant::Outline })
            .pressed(chosen)
            .on_press(move |app: &mut App| app.set_way(way));
        ways = ways.child(button.build(k).key(way.key()));
    }
    let details = match rename.way {
        Way::CleanUp => clean_up(app, k),
        Way::Replace => replace(app, k),
        Way::Build => build(app, k),
    };
    col().w_full().gap(12.0).child(ways).child(details.key(format!("details:{}", rename.way.key())))
}

/// The open menu of a choice above the list.
pub fn menus(app: &App, k: &Kit, layer: &mut Vec<El>) {
    if app.folder.tab != Tab::Rename {
        return;
    }
    if app.rename.way != Way::Replace {
        case_select(app).build_overlay(k, layer);
    }
    if app.rename.way == Way::Build {
        kind_select(app).build_overlay(k, layer);
    }
}

const AS_IT_IS: &str = "same";

fn case_select(app: &App) -> Select {
    let cases = CASES.map(|(case, example)| SelectOption::new(case.as_str(), example));
    Select::options("letter-case", [SelectOption::new(AS_IT_IS, "As it is")].into_iter().chain(cases))
        .label("Letter case")
        .appearance(SelectAppearance::Field)
        .width(124.0)
        .current(Some(app.rename.case.map_or(AS_IT_IS, Case::as_str)))
        .open_state(&app.rename.case_menu, |app: &mut App| &mut app.rename.case_menu)
        .on_choose(|app: &mut App, id, _| {
            app.set_case(CASES.iter().map(|(case, _)| *case).find(|case| case.as_str() == id));
        })
}

fn letter_case(app: &App, k: &Kit) -> El {
    let trigger = case_select(app).build_trigger(k);
    row().gap(8.0).center_y().child(label(k, "Letter case")).child(trigger)
}

fn kind_select(app: &App) -> Select {
    let kinds = Kind::ALL.map(|kind| SelectOption::new(kind.label(), kind.label()));
    Select::options("kind", kinds)
        .label("Which files")
        .appearance(SelectAppearance::Field)
        .width(168.0)
        .current(Some(app.rename.kind.label()))
        .open_state(&app.rename.kind_menu, |app: &mut App| &mut app.rename.kind_menu)
        .on_choose(|app: &mut App, id, _| {
            if let Some(kind) = Kind::ALL.into_iter().find(|kind| kind.label() == id) {
                app.set_kind(kind);
            }
        })
}

fn clean_up(app: &App, k: &Kit) -> El {
    let leftovers = Checkbox::new(app.rename.leftovers)
        .label("Take out leftovers like (1) and copy, and write dates like 2026-12-22")
        .on_toggle(|app: &mut App| {
            app.rename.leftovers = !app.rename.leftovers;
            app.preview();
        })
        .build(k)
        .key("leftovers");
    col().w_full().gap(12.0).child(row().child(leftovers)).child(letter_case(app, k))
}

static PENCIL: Icon = Icon {
    name: "sorta-pencil",
    view: 16.0,
    body: r#"<path d="M2.5 13.5L3.2 10.6L10.9 2.9A1.5 1.5 0 0 1 13.1 5.1L5.4 12.8L2.5 13.5ZM9.6 4.2L11.8 6.4" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

fn rename_mistake(app: &App, k: &Kit) -> Option<El> {
    app.rename.error.as_ref().map(|error| mistake(k, error).key("rename-error"))
}

pub fn mistake(k: &Kit, error: &str) -> El {
    text(error.to_owned()).font(k.ty.small).color(k.c.danger.fg).wrap().role("alert")
}

/// Colours the blocks, so they stand out from what is written as it is.
pub fn block_spans(k: &Kit, pattern: &str) -> Vec<Span> {
    let starts = pattern.match_indices('{').map(|(start, _)| start);
    let blocks = starts.filter_map(|start| Some((start, start + pattern[start..].find('}')? + 1)));
    blocks.map(|(start, end)| Span::new(start, end).color(k.c.text_accent)).collect()
}

/// Buttons that put a block in a pattern.
pub fn block_buttons(k: &Kit, key: &str, blocks: &[Block], add: fn(&mut App, Block, &mut Tx)) -> El {
    let mut buttons = row().w_full().gap(4.0).flex_wrap().center_y().child(small(k, "Add").mr(4.0));
    for block in blocks.iter().copied() {
        let word = block.word();
        let button = Button::new(title(word))
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |app: &mut App, tx: &mut Tx| add(app, block, tx));
        buttons = buttons.child(button.build(k).key(format!("{key}:{word}")));
    }
    buttons
}

/// The new name as pieces, with a switch for each part it can have.
fn build(app: &App, k: &Kit) -> El {
    let field = app.rename.field();
    let key = format!("name:{}", app.rename.kind.label());
    // A part that is used looks the same here and in the name.
    let (tint, muted) = (k.c.text_base.alpha(0.1), k.c.text_muted);
    let piece = PillStyle::new().bg(tint).fg(k.c.text_base).radius(5.0).pad_x(6.0).margin_x(1.0);
    let input = TextInput::new(&field.edit)
        .label("New name")
        .placeholder("Pick the parts below, or type")
        .pill_style(move |_| piece)
        .pill_copy_text(|block| Some(block.to_owned()))
        .invalid(app.rename.error.is_some())
        .width(None)
        .on_edit(|app: &mut App| &mut app.rename.field_mut().edit)
        .on_change(|app: &mut App, _| app.name_changed())
        .build(k)
        .key(key.clone());
    let mut parts = row().w_full().gap(6.0).flex_wrap();
    for block in app.rename.kind.blocks().iter().copied() {
        let used = field.has(block);
        let focus = key.clone();
        let button = Button::new(title(block.word()))
            .variant(ButtonVariant::Outline)
            .skin_with(move |skin| if used { skin.fill(tint).ring(None) } else { skin.ink(muted) })
            .pressed(used)
            .on_press(move |app: &mut App, tx: &mut Tx| {
                app.toggle_block(block);
                tx.focus(focus.clone(), true);
            });
        parts = parts.child(button.build(k).key(format!("part:{}", block.word())));
    }
    let clean = field.uses_name().then(|| {
        Checkbox::new(app.rename.clean)
            .label("Clean up the old name")
            .on_toggle(|app: &mut App| {
                app.rename.clean = !app.rename.clean;
                app.preview();
            })
            .build(k)
            .key("clean-too")
    });
    col()
        .w_full()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(kind_select(app).build_trigger(k))
                .child(input.grow(1.0).flex_basis(0.0).min_w(0.0)),
        )
        .child_if(rename_mistake(app, k))
        .child(parts)
        .child(row().w_full().gap(24.0).center_y().flex_wrap().child(letter_case(app, k)).child_if(clean))
}

fn replace(app: &App, k: &Kit) -> El {
    let find = TextInput::new(&app.rename.find)
        .label("Find")
        .placeholder("Find")
        .invalid(app.rename.error.is_some())
        .width(None)
        .on_edit(|app: &mut App| &mut app.rename.find)
        .on_change(|app: &mut App, _| app.preview())
        .build(k)
        .key("find");
    let with = TextInput::new(&app.rename.with)
        .label("Replace with")
        .placeholder("Replace with")
        .width(None)
        .on_edit(|app: &mut App| &mut app.rename.with)
        .on_change(|app: &mut App, _| app.preview())
        .build(k)
        .key("replace-with");
    let regex = Checkbox::new(app.rename.regex)
        .label("Regular expression")
        .on_toggle(|app: &mut App| {
            app.rename.regex = !app.rename.regex;
            app.preview();
        })
        .build(k)
        .key("regex")
        .help("(\\d+) finds a number, and ${1} puts it in the new name.");
    let side = |input: El| row().grow(1.0).flex_basis(0.0).min_w(0.0).child(input);
    col()
        .w_full()
        .gap(8.0)
        .child(row().w_full().gap(8.0).child(side(find)).child(side(with)))
        .child_if(rename_mistake(app, k))
        .child(row().child(regex))
}

/// The old and new name of a file, side by side.
pub fn line(app: &App, k: &Kit, i: usize, op: &Operation) -> El {
    let (old, new) = (file_name(&op.source).to_owned(), file_name(&op.destination).to_owned());
    let checked = !app.folder.unchecked.contains(&op.id);
    let check = Checkbox::new(checked)
        .label(format!("{old} becomes {new}"))
        .hide_label()
        .on_toggle(move |app: &mut App| app.check(&[i]))
        .build(k)
        .key(format!("check:{}", op.source))
        .tab_index(-1);
    let half = || row().grow(1.0).flex_basis(0.0).min_w(0.0).gap(8.0).center_y();
    // A faint tint and no other ink, so the new names stay what the eye goes to. It also shows spaces.
    let mark = |range: Range<usize>| Span::new(range.start, range.end).bg(k.c.text_base.alpha(0.08), 0.0);
    let found: Vec<Span> = app.rename.found(&old).into_iter().map(mark).collect();
    let old = text(old).font(k.ty.ui).color(k.c.text_muted).spans(found).truncate_middle().shrink();
    let line = row().w_full().h_full().gap(8.0).center_y().child(check);
    let line = line.child(files::thumbnail(app, k, &op.source)).child(half().child(old));
    let line = line.child(icon(&glyphs::ARROW_RIGHT, 14.0).color(k.c.icon_muted));

    if let Some(typed) = app.rename.typing.as_ref().filter(|typed| typed.path == op.source) {
        let input = TextInput::new(&typed.text)
            .label(format!("New name for {}", file_name(&op.source)))
            .placeholder("The proposed name")
            .width(None)
            .select_all_on_focus(true)
            .on_edit_opt(|app: &mut App| app.rename.typing.as_mut().map(|typed| &mut typed.text))
            .on_change(|app: &mut App, _| app.folder.version += 1)
            .on_submit(|app: &mut App, _| app.use_typed_name())
            .on_blur(|app: &mut App, _| app.use_typed_name())
            .on_key_preview(|app: &mut App, event, _| {
                let escape = event.key == Key::Escape;
                if escape {
                    app.stop_typing();
                }
                escape
            })
            .build(k)
            .key("typed-name");
        return line.child(half().child(input.grow(1.0).min_w(0.0)).child(small(k, typed.ending.clone())));
    }
    let new = label(k, new).truncate_middle().shrink();
    let new = if checked { new } else { new.color(k.c.text_faint) };
    let typed = app.rename.names.contains_key(&op.source).then(|| small(k, "Typed"));
    let edit = IconButton::new(&PENCIL)
        .variant(IconButtonVariant::GhostMuted)
        .help("Type another name")
        .on_press(move |app: &mut App, tx: &mut Tx| app.type_name(i, tx))
        .build(k)
        .key(format!("type:{}", op.source));
    line.child(half().child(new).child_if(typed).child(row().grow(1.0)).child(edit))
}
