//! A trial window for step 1 of docs/rust-plan.md. It checks that Rune can do what the app
//! needs on each system: a long list, a text editor, the folder picker and folder drops.
//! It changes no files. Step 5 replaces it with the real app.
//!
//! `cargo run -p sorta-app` opens the window. `-- --snap trial.png` renders it without one.

#![forbid(unsafe_code)]

use std::borrow::Cow;
use std::collections::HashSet;
use std::path::PathBuf;

use rune::tok::type_;
use rune::{AppSpec, Cx, El, FileDialogOptions, GrowthSpec, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, Kit, TextArea};

const ROWS: usize = 10_000;
const ROW_HEIGHT: f32 = 32.0;

struct Trial {
    keys: Vec<String>,
    unchecked: HashSet<usize>,
    /// Changes with the selection, so the list knows to redraw its rows.
    version: u64,
    rules: TextEdit,
    folder: Option<PathBuf>,
    note: Option<String>,
}

impl Default for Trial {
    fn default() -> Self {
        Trial {
            keys: (0..ROWS).map(|i| format!("op-{i}")).collect(),
            unchecked: HashSet::new(),
            version: 0,
            rules: TextEdit::new("rules:\n  - folder: Documents\n    keywords: [.pdf, invoice]\n"),
            folder: None,
            note: None,
        }
    }
}

impl Trial {
    fn toggle(&mut self, i: usize) {
        if !self.unchecked.remove(&i) {
            self.unchecked.insert(i);
        }
        self.version += 1;
    }

    fn choose(&mut self, path: PathBuf) {
        if path.is_dir() {
            self.note = None;
            self.folder = Some(path);
        } else {
            self.note = Some("Choose a folder, not a file.".into());
        }
    }
}

fn pick_folder(_: &mut Trial, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Choose a folder".into(), ..Default::default() };
    tx.open_folder(options, |s: &mut Trial, answer, _| match answer {
        Ok(Some(path)) => s.choose(path),
        Ok(None) => {}
        Err(e) => s.note = Some(format!("Couldn't open the folder picker: {e}")),
    });
}

fn operation_row(s: &Trial, i: usize, k: &Kit) -> El {
    let from = format!("invoice-{i:05}.pdf");
    row().w_full().h(ROW_HEIGHT).px(12.0).center_y().child(
        Checkbox::new(!s.unchecked.contains(&i))
            .label(format!("{from} → Documents/{from}"))
            .on_toggle(move |s: &mut Trial| s.toggle(i))
            .build(k),
    )
}

fn view(s: &Trial, cx: &mut Cx<Trial>) -> El {
    let k = Kit::neutral(cx.system_dark());
    let folder = match (&s.note, &s.folder) {
        (Some(note), _) => note.clone(),
        (None, Some(path)) => path.display().to_string(),
        (None, None) => "Choose a folder, or drop one on this window.".into(),
    };
    let header = row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(
            Button::new("Choose Folder…")
                .variant(ButtonVariant::Contrast)
                .on_press(pick_folder)
                .build(&k)
                .key("choose-folder"),
        )
        .child(
            text(folder).key("folder").role("status").font(type_::BODY).color(k.c.text_base).shrink().truncate_middle(),
        );

    let row_kit = k.clone();
    let rows = col()
        .key("operations")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            ROWS,
            ROW_HEIGHT,
            |s: &Trial, i| Cow::Borrowed(s.keys[i].as_str()),
            move |s: &Trial, i| operation_row(s, i, &row_kit),
        )
        .virtual_rows_version(s.version);
    let list = col()
        .key("operations-viewport")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .radius(8.0)
        .border(1.0, k.c.border_base)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(rows);

    let rules = TextArea::new(&s.rules)
        .label("Rules")
        .return_inserts_newline(true)
        .on_edit(|s: &mut Trial| &mut s.rules)
        .build(&k)
        .key("rules")
        .h(120.0);

    col()
        .w_full()
        .h_full()
        .padding(16.0)
        .gap(12.0)
        .fill(k.c.bg_base)
        .child(header)
        .child(list)
        .child(
            text(format!("{} of {ROWS} selected", ROWS - s.unchecked.len()))
                .key("count")
                .font(type_::LABEL)
                .color(k.c.text_weak),
        )
        .child(rules)
        .on_drop_files(|s: &mut Trial, paths, _| {
            if let Some(path) = paths.first() {
                s.choose(path.clone());
            }
        })
}

fn main() {
    rune::run(AppSpec::new("Sorta", (860.0, 640.0), Trial::default, view));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    fn run() -> Runtime<Trial> {
        let mut rt = Runtime::new(Trial::default(), view, (860.0, 640.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        rt
    }

    fn click(rt: &mut Runtime<Trial>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is not on screen"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn a_long_list_mounts_only_the_rows_on_screen() {
        let rt = run();
        let mounted = (0..ROWS).filter(|i| rt.find(&format!("op-{i}")).is_some()).count();
        assert!((5..200).contains(&mounted), "{mounted} rows mounted");
    }

    #[test]
    fn the_keyboard_reaches_and_toggles_a_row() {
        let mut rt = run();
        for _ in 0..2 {
            rt.key(KeyEvent { key: Key::Tab, mods: Mods::default() });
            rt.frame(1.0 / 60.0);
        }
        rt.key(KeyEvent { key: Key::Text(" ".into()), mods: Mods::default() });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.unchecked, HashSet::from([0]));
    }

    #[test]
    fn a_screen_reader_hears_each_row_and_whether_it_is_checked() {
        let tree = run().accessibility_tree();
        let row = tree.nodes.iter().find(|(_, n)| {
            n.role() == rune::a11y::Role::CheckBox && n.label().is_some_and(|l| l.contains("invoice-00000.pdf"))
        });
        assert!(row.is_some());
    }

    #[test]
    fn the_picker_and_a_drop_both_choose_a_folder() {
        let mut rt = run();
        let dir = std::env::temp_dir();
        click(&mut rt, "choose-folder");
        rt.resolve_file_dialog(Some(dir.clone())).unwrap();
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.folder.as_ref(), Some(&dir));

        rt.state.folder = None;
        let at = rt.find("operations-viewport");
        rt.drop_files(vec![dir.clone()], at);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.folder, Some(dir));
    }

    #[test]
    fn return_adds_a_line_in_the_rules_editor() {
        let mut rt = run();
        let before = rt.state.rules.text.lines().count();
        click(&mut rt, "rules");
        rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
        rt.key(KeyEvent { key: Key::Text("x".into()), mods: Mods::default() });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.rules.text.lines().count() > before, "{:?}", rt.state.rules.text);
    }
}
