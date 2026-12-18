use super::Palette;
use crate::mail::document::Paragraph;
use cpui::Ui;
use std::collections::HashSet;

pub(super) fn show(
    ui: &mut Ui<'_>,
    paragraphs: &[Paragraph],
    expanded: &mut HashSet<usize>,
    depth: usize,
    render: &mut impl FnMut(&mut Ui<'_>, &Paragraph),
) {
    for group in paragraphs.chunk_by(|a, b| a.quotes.get(depth) == b.quotes.get(depth)) {
        let Some(&id) = group[0].quotes.get(depth) else {
            for paragraph in group {
                render(ui, paragraph);
            }
            continue;
        };
        let mut open = expanded.contains(&id);
        let title = if open {
            crate::i18n::label!("unquote")
        } else {
            crate::i18n::label!("quote")
        };
        ui.key(("quote", id), |ui| {
            ui.collapsible(title).open(&mut open).children(|ui| {
                let line = Palette::for_theme(ui.theme()).line;
                ui.row().w_fill().items_stretch().gap(14).children(|ui| {
                    ui.column().w(2).bg(line);
                    ui.column().w_fill().gap(13).children(|ui| {
                        show(ui, group, expanded, depth + 1, render);
                    });
                });
            });
        });
        if open {
            expanded.insert(id);
        } else {
            expanded.remove(&id);
        }
    }
}
