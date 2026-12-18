use crate::mail::document::{Table, TableCell};
use cpui::{Font, FontWeight, Ui};

const HEADER_SIZE: f32 = 12.;
const BODY_SIZE: f32 = 13.;
const PADDING: f32 = 10.;

fn column_widths(ui: &mut Ui<'_>, table: &Table, scale: f32) -> Vec<f32> {
    let theme = ui.theme();
    let header = Font::ui(theme.text_size(HEADER_SIZE * scale))
        .weight(FontWeight::MEDIUM)
        .tabular_nums();
    let body = Font::ui(theme.text_size(BODY_SIZE * scale)).tabular_nums();
    let fonts = ui.font_system().clone();
    let key = (
        table.content_key,
        fonts.revision(),
        theme.text_scale.to_bits(),
        scale.to_bits(),
    );
    let mut widths = ui.local(key, || {
        let mut widths = vec![0_f32; table.rows[0].len()];
        for row in &table.rows {
            for (width, cell) in widths.iter_mut().zip(row) {
                let font = if cell.header { header } else { body };
                let text = fonts.measure(font, &cell.text);
                *width = width.max(text.ceil() + 2. * PADDING);
            }
        }
        widths
    });
    let extra = (ui.available_width() - widths.iter().sum::<f32>()).max(0.) / widths.len() as f32;
    for width in &mut widths {
        *width += extra;
    }
    widths
}

// CPUI's table reserves the first row for non-selectable titles. In mail,
// both ordinary cells and headings can contain values the reader needs to copy.
pub(super) fn show(ui: &mut Ui<'_>, table: &Table, scale: f32) {
    let rows = &table.rows;
    let widths = column_widths(ui, table, scale);
    let row_height = 36. * scale + 1.;
    let visible_rows = rows.len().min(8);
    let header_rows = usize::from(rows[0].iter().all(|cell| cell.header));
    let body = &rows[header_rows..];
    ui.scroll()
        .w_fill()
        .h(visible_rows as f32 * row_height + 12.)
        .both_axes()
        .children(|ui| {
            ui.column().w(widths.iter().sum::<f32>()).children(|ui| {
                if header_rows == 1 {
                    table_row(ui, &rows[0], &widths, scale);
                }
                ui.list(body.len())
                    .estimated_row_height(row_height)
                    .h((visible_rows - header_rows) as f32 * row_height)
                    .show(|ui, index| {
                        ui.column().w_fill().children(|ui| {
                            table_row(ui, &body[index], &widths, scale);
                        });
                    });
            });
        });
}

fn table_row(ui: &mut Ui<'_>, cells: &[TableCell], widths: &[f32], scale: f32) {
    let theme = ui.theme();
    ui.row().w_fill().items_center().children(|ui| {
        for (cell, &width) in cells.iter().zip(widths) {
            ui.column()
                .w(width)
                .px(PADDING)
                .py(9. * scale)
                .when(cell.header, |s| s.bg(theme.surface.mix(theme.muted, 0.65)))
                .children(|ui| {
                    let text = ui
                        .text(&cell.text)
                        .line_height(18. * scale)
                        .tabular_nums(true);
                    let text = if cell.header {
                        text.text_size(HEADER_SIZE * scale).font_medium().muted()
                    } else {
                        text.text_size(BODY_SIZE * scale)
                    };
                    text.w_fill().selectable();
                });
        }
    });
    super::rule(ui);
}
