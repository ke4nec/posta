use super::{Artwork, Palette, account, action, rule};
use crate::{
    mail::{
        Letter,
        document::{Block, Image},
    },
    zh,
};
use cpui::{IconName, Ui};
use url::Url;

#[derive(Default)]
pub struct Reader {
    details: bool,
    quoted: bool,
    plain: bool,
    destination: Option<Url>,
}

pub enum Command {
    Back,
    Reply,
    Forward,
    Visit(Url),
}

impl Reader {
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        art: &Artwork,
        mail: &Letter,
        origin: Option<(usize, usize)>,
        narrow: bool,
    ) -> Option<Command> {
        let mut command = None;
        let width = ui.available_width();
        let tight = width < 560.0;
        let theme = ui.theme();
        let palette = Palette::new(theme.is_dark());
        ui.row()
            .w_fill()
            .px(12)
            .h(45)
            .gap(3)
            .items_center()
            .children(|ui| {
                if (narrow || origin.is_none()) && action(ui, IconName::ArrowLeft, zh::BACK) {
                    command = Some(Command::Back);
                }
                if ui.button(zh::REPLY).ghost().icon(IconName::Undo).clicked() {
                    command = Some(Command::Reply);
                }
                if ui
                    .button(zh::FORWARD)
                    .ghost()
                    .icon(IconName::Redo)
                    .clicked()
                {
                    command = Some(Command::Forward);
                }
                ui.spacer();
                if action(ui, IconName::Copy, zh::COPY) {
                    if self.plain {
                        ui.copy_text(&mail.plain);
                    } else {
                        ui.copy_text(mail.document.text(self.quoted));
                    }
                }
                if action(
                    ui,
                    IconName::Text,
                    if self.plain { zh::RICH } else { zh::SOURCE },
                ) {
                    self.plain = !self.plain;
                }
            });
        rule(ui);
        if let Some(url) = self.destination.clone() {
            ui.column().w_fill().p(12).bg(palette.tint).children(|ui| {
                ui.text(url.as_str()).w_fill().selectable();
                ui.row().gap(8).children(|ui| {
                    if ui.button(zh::OPEN_LINK).primary().clicked() {
                        command = Some(Command::Visit(url));
                        self.destination = None;
                    }
                    if ui.button(zh::CANCEL).clicked() {
                        self.destination = None;
                    }
                });
            });
        }
        let pad = (ui.window_size().0 * 0.028).clamp(24.0, 48.0);
        ui.scroll()
            .fill()
            .px(pad)
            .pt(22)
            .pb(28)
            .items_center()
            .children(|ui| {
                ui.column().w_fill().max_w(620).children(|ui| {
                    if origin.is_none() {
                        ui.text(zh::LOCAL).text_sm().text_color(palette.accent);
                    }
                    ui.text(&mail.subject)
                        .text_size(22)
                        .line_height(30)
                        .font_semibold()
                        .w_fill()
                        .selectable();
                    ui.row()
                        .w_fill()
                        .pt(14)
                        .pb(13)
                        .gap(11)
                        .items_start()
                        .children(|ui| {
                            art.portrait(ui, origin.map(|o| o.0), &mail.name, 38);
                            ui.column().w_fill().gap(2).children(|ui| {
                                ui.row().w_fill().items_center().gap(8).children(|ui| {
                                    ui.text(&mail.name)
                                        .font_semibold()
                                        .text_size(14.5)
                                        .truncate();
                                    if let Some((_, index)) = origin {
                                        account(ui, index);
                                    }
                                    if !tight {
                                        ui.text(&mail.address)
                                            .text_sm()
                                            .muted()
                                            .truncate()
                                            .selectable();
                                    }
                                });
                                if tight {
                                    ui.text(&mail.address)
                                        .text_sm()
                                        .muted()
                                        .w_fill()
                                        .selectable();
                                }
                                if ui
                                    .button(format_args!("{}  {}", zh::TO, mail.recipient))
                                    .small()
                                    .ghost()
                                    .icon_end(if self.details {
                                        IconName::ChevronUp
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .aria_label(zh::DETAILS)
                                    .clicked()
                                {
                                    self.details = !self.details;
                                }
                                if self.details {
                                    ui.text(&mail.date).w_fill().muted().text_sm().selectable();
                                }
                            });
                            if !tight {
                                let date = mail.date.split_whitespace().nth(4).unwrap_or("");
                                ui.text(date.get(..5).unwrap_or(date)).muted().text_sm();
                            }
                        });
                    rule(ui);
                    ui.column().pt(18).w_fill().gap(13).children(|ui| {
                        if self.plain {
                            ui.text(&mail.plain)
                                .text_size(16)
                                .line_height(29)
                                .w_fill()
                                .selectable();
                            return;
                        }
                        let mut seen_quote = false;
                        for paragraph in &mail.document.0 {
                            if paragraph.quote > 0 {
                                if !seen_quote
                                    && ui
                                        .button(if self.quoted { zh::UNQUOTE } else { zh::QUOTE })
                                        .ghost()
                                        .icon(IconName::Quote)
                                        .clicked()
                                {
                                    self.quoted = !self.quoted;
                                }
                                seen_quote = true;
                                if !self.quoted {
                                    continue;
                                }
                            }
                            match &paragraph.block {
                                Block::Text { heading, runs } => {
                                    let size = match heading {
                                        0 => 16,
                                        1 => 22,
                                        2 => 20,
                                        _ => 18,
                                    };
                                    ui.column()
                                        .w_fill()
                                        .pl(paragraph.quote.min(4) as f32 * 14.0)
                                        .children(|ui| {
                                            let (clicked, response) = ui
                                                .rich_text(|rich| {
                                                    for (i, run) in runs.iter().enumerate() {
                                                        let mut span = if run.style.link.is_some() {
                                                            rich.link(&run.text, i)
                                                                .text_color(palette.accent)
                                                                .underline()
                                                        } else {
                                                            rich.text(&run.text)
                                                        };
                                                        if run.style.bold {
                                                            span = span.font_bold();
                                                        }
                                                        if run.style.italic {
                                                            span = span.italic();
                                                        }
                                                        if paragraph.quote > 0 {
                                                            span.muted();
                                                        }
                                                    }
                                                })
                                                .text_size(size)
                                                .line_height(29)
                                                .w_fill()
                                                .selectable()
                                                .key_with_response();
                                            if let Some(i) = clicked {
                                                self.destination = runs[i].style.link.clone();
                                            }
                                            if response.hovered() {
                                                let urls: Vec<_> = runs
                                                    .iter()
                                                    .filter_map(|r| {
                                                        r.style.link.as_ref().map(Url::as_str)
                                                    })
                                                    .collect();
                                                if !urls.is_empty() {
                                                    ui.tooltip(&response, urls.join("\n"));
                                                }
                                            }
                                        });
                                }
                                Block::Picture { source, alt } => match source {
                                    Image::Embedded(id) => {
                                        if let Some(bitmap) = mail.images.get(id) {
                                            let (w, h) = bitmap.size();
                                            let display = ui.available_width().min(w as f32);
                                            ui.image(bitmap)
                                                .size(display, display * h as f32 / w as f32)
                                                .alt(alt);
                                        } else {
                                            ui.text(alt).muted();
                                        }
                                    }
                                    Image::Remote(url) => {
                                        ui.row()
                                            .w_fill()
                                            .rounded_md()
                                            .p(12)
                                            .bg(theme.muted)
                                            .gap(8)
                                            .children(|ui| {
                                                ui.icon(IconName::Shield).size(17);
                                                ui.text(format_args!("{} · {}", zh::REMOTE, alt))
                                                    .w_fill()
                                                    .tooltip(url.as_str());
                                            });
                                    }
                                },
                            }
                        }
                    });
                    if !mail.attachments.is_empty() {
                        ui.column().w_fill().pt(22).gap(12).children(|ui| {
                            rule(ui);
                            for name in &mail.attachments {
                                ui.row()
                                    .w_fill()
                                    .items_center()
                                    .p(12)
                                    .gap(10)
                                    .rounded(9)
                                    .bg(theme.background.mix(theme.muted, 0.58))
                                    .children(|ui| {
                                        ui.icon(IconName::FileText)
                                            .size(26)
                                            .text_color(theme.danger);
                                        ui.text(name).w_fill().truncate().tooltip(name);
                                    });
                            }
                        });
                    }
                });
            });
        command
    }
}
