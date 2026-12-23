//! Draws the list right after a sort, as `crate::show` moves it.

use rune::{El, col, icon, row, text};
use rune_kit::{Checkbox, Kit, glyphs};

use super::{ChildIf, files, folder, label, rename, small};
use crate::show::{Content, End, Line, Picture, ROW_HEIGHT, Show, Ticked};
use crate::state::App;

/// The lines on their way, over the new list. A press ends it.
pub fn stage(app: &App, show: &Show, k: &Kit) -> El {
    let mut stage = col().key("show").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    let mut lines = col().key("lines").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).clip_soft(0.0);
    for line in &show.lines {
        lines = lines.child(on_its_way(app, line, k));
    }
    // Not cut off, because files pass above the first line.
    stage = stage.child(lines);
    for (i, card) in show.cards.iter().enumerate() {
        let side = files::THUMBNAIL;
        let picture = files::picture(app, k, &card.picture.file, card.picture.pixels.as_ref());
        // Its middle is at the offset.
        let card = picture
            .absolute(-side / 2.0, -side / 2.0)
            .live_offset(&card.offset)
            .live_opacity(&card.opacity)
            .live_scale(&card.scale);
        stage = stage.child(card.key(format!("card:{i}")));
    }
    // The message below it says the same in words.
    stage.on_press(|app: &mut App| app.end_show()).tab_index(-1).a11y_hidden()
}

/// Laid out like the lines in `folder.rs` and `rename.rs`, so that nothing jumps.
fn on_its_way(app: &App, line: &Line, k: &Kit) -> El {
    let base = row().pin(Some(16.0), Some(-ROW_HEIGHT / 2.0), Some(16.0), None);
    let base = base.h(ROW_HEIGHT).px(8.0).gap(8.0).center_y().key(format!("line:{}", line.key));
    let base = base.live_offset(&line.offset).live_opacity(&line.opacity);
    let check = |ticked: &Ticked| {
        Checkbox::new(*ticked == Ticked::Yes).indeterminate(*ticked == Ticked::Partly).build(k).key("check")
    };
    let picture = |picture: &Picture| {
        if line.flies {
            return row().w(files::THUMBNAIL).min_w(files::THUMBNAIL);
        }
        files::picture(app, k, &picture.file, picture.pixels.as_ref()).live_scale(&line.scale)
    };
    let named = |name: &str, ticked: Option<Ticked>| {
        let name = label(k, name.to_owned()).truncate_middle().shrink();
        if ticked == Some(Ticked::No) { name.color(k.c.text_faint) } else { name }
    };
    match &line.content {
        Content::Folder { title, detail, hint, ticked, icon: symbol, expanded, open } => {
            // Its files come from there.
            let hint = (!expanded && !hint.is_empty() && !line.catches)
                .then(|| text(hint.clone()).font(k.ty.small).color(k.c.text_faint).truncate().shrink().min_w(0.0));
            base.child(ticked.as_ref().map_or_else(|| row().w(16.0), check))
                .child(
                    icon(if *expanded { &glyphs::CHEVRON_DOWN } else { &glyphs::CHEVRON_RIGHT }, 16.0)
                        .color(k.c.icon_muted),
                )
                .child(icon(folder::symbol(*symbol, *open), 16.0).color(k.c.icon_base).live_scale(&line.scale))
                .child(folder::group_name(title, k))
                .child(small(k, detail.clone()))
                .child_if(hint)
        }
        Content::File { name, reason, ticked, picture: file, end } => base
            .child(row().w(24.0))
            .child_if(ticked.as_ref().map(check))
            .child(picture(file))
            .child(named(name, *ticked))
            .child_if((!reason.is_empty()).then(|| small(k, reason.clone()).truncate().shrink()))
            .child_if((*end != End::Nothing).then(|| row().grow(1.0)))
            .child_if(match end {
                End::Nothing => None,
                End::Kept => Some(folder::kept(k)),
                End::KeepThis => Some(folder::keep_this().build(k)),
                End::AddRule => Some(folder::add_rule().build(k)),
            }),
        Content::Rename { old, new, ticked, picture: file, turn } => {
            let half = || row().grow(1.0).flex_basis(0.0).min_w(0.0).gap(8.0).center_y();
            let old = text(old.clone()).font(k.ty.ui).color(k.c.text_muted).truncate_middle().shrink();
            let (mut old, mut arrow) = (half().child(old), icon(&glyphs::ARROW_RIGHT, 14.0).color(k.c.icon_muted));
            let mut new = half().child(named(new, Some(*ticked)));
            let edit = rename::type_button().build(k);
            let mut edit = row().pin(None, Some(0.0), Some(8.0), Some(0.0)).center_y().child(edit);
            if let Some(turn) = turn {
                (old, arrow) = (old.live_opacity(&turn.old), arrow.live_opacity(&turn.old));
                new = new.live_offset(&turn.new);
                edit = edit.live_opacity(&turn.old);
            }
            base.child(check(ticked)).child(picture(file)).child(old).child(arrow).child(new).child(edit)
        }
    }
}
