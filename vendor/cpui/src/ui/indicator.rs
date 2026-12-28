// Modified by Posta from cpui 0.4.3 (c0818e7): snap active menu/list row highlights immediately
// instead of sliding over `REVEAL`, preventing pointer-tracking lag across menu items.
//
//! The background behind the active row of a list or menu.

use cpui_render::Rect;

use super::Ui;
use crate::element::Content;
use crate::id::Id;
use crate::style::Style;

/// Draws the background behind the active row of the list in `scope`. `row` is the active row's
/// stable key and its rectangle relative to the current container, whose following children are
/// the rows; `None` while there is no active row.
pub(super) fn show<K: PartialEq + 'static>(ui: &mut Ui<'_>, _scope: Id, row: Option<(K, Rect)>) {
    let Some((_, rect)) = row else {
        return;
    };
    let t = ui.ctx.theme;
    let style = Style::default()
        .absolute()
        .left(rect.x)
        .top(rect.y)
        .w(rect.w)
        .h(rect.h)
        .bg(t.muted)
        .rounded(t.radius_sm);
    ui.leaf(style, (0.0, 0.0), Content::Box);
}
