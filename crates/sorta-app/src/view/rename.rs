//! The choices above the list in the Rename tab, and the lines in it.

use rune::{El, Icon, Key, Span, TextEdit, Tx, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, IconButton, IconButtonVariant, Kit, TextInput, glyphs};
use sorta_core::Operation;
use sorta_core::case::Case;
use sorta_core::names::Block;

use super::{ChildIf, files, label, small};
use crate::rename::Way;
use crate::rows::file_name;
use crate::state::App;

const CASES: [(Case, &str); 7] = [
    (Case::Lower, "my file"),
    (Case::Title, "My File"),
    (Case::Kebab, "my-file"),
    (Case::Snake, "my_file"),
    (Case::Camel, "myFile"),
    (Case::Pascal, "MyFile"),
    (Case::Upper, "MY_FILE"),
];

fn choice(k: &Kit, name: &str, chosen: bool, choose: impl Fn(&mut App) + 'static) -> El {
    Button::new(name.to_owned())
        .variant(if chosen { ButtonVariant::Contrast } else { ButtonVariant::Outline })
        .pressed(chosen)
        .on_press(choose)
        .build(k)
}

pub fn options(app: &App, k: &Kit) -> El {
    let rename = &app.rename;
    let mut ways = row().w_full().gap(6.0).flex_wrap();
    for way in Way::ALL {
        ways = ways.child(choice(k, way.label(), rename.way == way, move |app| app.set_way(way)).key(way.key()));
    }
    let details = match rename.way {
        Way::CleanUp => {
            small(k, "Takes out leftovers like (1), copy and final_v3, and writes every date like 2026-12-22.").wrap()
        }
        Way::Replace => replace(app, k),
        Way::Case => {
            let mut cases = row().w_full().gap(6.0).flex_wrap();
            for (case, example) in CASES {
                let button = choice(k, example, rename.case == case, move |app| app.set_case(case));
                cases = cases.child(button.key(format!("case:{}", case.as_str())));
            }
            cases
        }
        _ => pattern(app, k),
    };
    col().w_full().gap(12.0).child(ways).child(details.key("way"))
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
        let name = word[..1].to_uppercase() + &word[1..];
        let button = Button::new(name)
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |app: &mut App, tx: &mut Tx| add(app, block, tx));
        buttons = buttons.child(button.build(k).key(format!("{key}:{word}")));
    }
    buttons
}

fn pattern(app: &App, k: &Kit) -> El {
    let empty = TextEdit::new("");
    let edit = app.rename.pattern().unwrap_or(&empty);
    let input = TextInput::new(edit)
        .label("New name")
        .placeholder("{date} {name}")
        .spans(block_spans(k, &edit.text))
        .invalid(app.rename.error.is_some())
        .width(None)
        .on_edit_opt(|app: &mut App| app.rename.pattern_mut())
        .on_change(|app: &mut App, _| app.preview())
        .build(k)
        .key(format!("pattern:{}", app.rename.way.key()));
    let add = |app: &mut App, block, tx: &mut Tx| {
        app.add_block(block);
        tx.focus(format!("pattern:{}", app.rename.way.key()), true);
    };
    let clean = Checkbox::new(app.rename.clean)
        .label("Clean up names too")
        .on_toggle(|app: &mut App| {
            app.rename.clean = !app.rename.clean;
            app.preview();
        })
        .build(k)
        .key("clean-too");
    let either = edit.text.contains("{place|name}").then(|| small(k, "Without a place, a photo keeps its own name."));
    let either = either.or_else(|| {
        edit.text.contains("{title|name}").then(|| small(k, "Without a title, a file keeps its own name."))
    });
    col()
        .w_full()
        .gap(8.0)
        .child(input)
        .child_if(rename_mistake(app, k))
        .child(block_buttons(k, "block", app.rename.way.blocks(), add))
        .child(row().w_full().gap(16.0).center_y().child(clean).child_if(either))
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
    let old = text(old).font(k.ty.ui).color(k.c.text_muted).truncate_middle().shrink();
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
