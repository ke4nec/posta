use super::Palette;
use super::reader::Body;
use crate::mail::document::Paragraph;
use cpui::Ui;
use std::collections::HashSet;

/// Shows `paragraphs`, those from `first` on in the document, as the quotes `depth` deep group
/// them. Each goes through `body`, laid out or not by how near view it is.
pub(super) fn show(
    ui: &mut Ui<'_>,
    paragraphs: &[Paragraph],
    first: usize,
    expanded: &mut HashSet<usize>,
    depth: usize,
    body: &mut Body,
    render: &mut impl FnMut(&mut Ui<'_>, &Paragraph),
) {
    let mut at = first;
    for group in paragraphs.chunk_by(|a, b| a.quotes.get(depth) == b.quotes.get(depth)) {
        let start = at;
        at += group.len();
        let Some(&id) = group[0].quotes.get(depth) else {
            for (n, paragraph) in group.iter().enumerate() {
                let index = start + n;
                body.paragraph(ui, index, |ui| render(ui, paragraph));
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
                    ui.column().w_fill().gap(10).children(|ui| {
                        show(ui, group, start, expanded, depth + 1, body, render);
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
