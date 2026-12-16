use super::{action, rule};
use crate::{
    outbox::{Content, addresses},
    zh,
};
use cpui::{IconName, Key, Ui};

const LABELS: [&str; 3] = [zh::TO, "抄送", "密送"];

#[derive(Default)]
pub struct Recipients {
    active: Option<usize>,
    focus: Option<usize>,
    moving: Option<(usize, usize)>,
    pub recent: Vec<String>,
}

impl Recipients {
    pub fn show(&mut self, ui: &mut Ui<'_>, content: &mut Content) -> bool {
        let mut editing = false;
        let mut add = None;
        for (index, input) in [&mut content.to, &mut content.cc, &mut content.bcc]
            .into_iter()
            .enumerate()
        {
            let label = LABELS[index];
            ui.key(label, |ui| {
                ui.row().w_fill().items_center().gap(5).children(|ui| {
                    ui.text(label).w(58).muted();
                    let parsed = addresses(input);
                    if self.active != Some(index)
                        && let Ok(list) = &parsed
                        && !list.is_empty()
                    {
                        let mut remove = None;
                        ui.scroll().max_h(68).w_fill().gap(2).children(|ui| {
                            for (i, mailbox) in list.iter().enumerate() {
                                ui.row().gap(3).w_fill().items_center().children(|ui| {
                                    if ui
                                        .button(mailbox.to_string())
                                        .small()
                                        .tooltip("移动到其他收件栏")
                                        .clicked()
                                    {
                                        self.moving = Some((index, i));
                                    }
                                    if action(ui, IconName::Close, "移除地址") {
                                        remove = Some(i);
                                    }
                                    if self.moving == Some((index, i)) {
                                        for (target, name) in LABELS.iter().enumerate() {
                                            if target != index && ui.button(name).small().clicked()
                                            {
                                                remove = Some(i);
                                                add = Some((target, mailbox.to_string()));
                                            }
                                        }
                                    }
                                });
                            }
                        });
                        if let Some(n) = remove {
                            *input = list
                                .iter()
                                .enumerate()
                                .filter(|(i, _)| *i != n)
                                .map(|(_, m)| m.to_string())
                                .collect::<Vec<_>>()
                                .join(", ");
                            self.moving = None;
                        }
                        if action(ui, IconName::Edit, "编辑地址") {
                            self.active = Some(index);
                            self.focus = Some(index);
                        }
                    } else {
                        let field = ui
                            .textarea(input)
                            .aria_label(label)
                            .placeholder(if index == 0 { zh::PASTE } else { "" })
                            .multiline(1)
                            .max_rows(3)
                            .unframed()
                            .w_fill()
                            .response();
                        editing |= field.focused();
                        if self.focus == Some(index) {
                            ui.focus(&field);
                            self.focus = None;
                        } else if field.focused() {
                            self.active = Some(index);
                            if ui.input().preedit.is_empty()
                                && ui.key_pressed_on(&field, Key::Enter)
                                && addresses(input).is_ok()
                            {
                                self.active = None;
                            }
                        } else if self.active == Some(index) && !field.changed() {
                            self.active = None;
                        }
                        if parsed.is_err() {
                            ui.text("地址无效")
                                .text_color(cpui::Color::hex(0xd54444))
                                .text_sm();
                        }
                    }
                });
                if self.active == Some(index) {
                    let end = input
                        .rsplit([',', ';', '\n', '，', '；'])
                        .next()
                        .unwrap_or_default()
                        .trim();
                    if !end.is_empty()
                        && let Some(matched) = self.recent.iter().find(|s| {
                            s.to_lowercase().starts_with(&end.to_lowercase()) && *s != end
                        })
                        && ui.button(matched).small().ghost().clicked()
                    {
                        input.truncate(input.trim_end().len() - end.len());
                        input.push_str(matched);
                        self.active = None;
                    }
                }
                rule(ui);
            });
        }
        if let Some((index, address)) = add {
            let input = &mut [&mut content.to, &mut content.cc, &mut content.bcc][index];
            if !input.trim().is_empty() {
                input.push_str(", ");
            }
            input.push_str(&address);
        }
        editing
    }
}
