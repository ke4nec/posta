use super::{action, rule};
use crate::zh;
use cpui::{FileDialog, IconName, Key, Place, Ui};
use std::path::PathBuf;

#[derive(Default)]
pub struct Editor {
    pub to: String,
    pub subject: String,
    pub body: String,
    pub account: usize,
    pub files: Vec<PathBuf>,
    pub collapsed: bool,
    pub discard: bool,
    pub restore: bool,
    pub selection: Option<std::ops::Range<usize>>,
}

impl Editor {
    pub fn show(&mut self, ui: &mut Ui<'_>) -> bool {
        let theme = ui.theme();
        let (width, height) = ui.window_size();
        let full = width < 760.0;
        let w = if full {
            width
        } else if self.collapsed {
            340.0
        } else {
            (width * 0.51).clamp(550.0, 740.0)
        };
        let h = if self.collapsed {
            52.0
        } else if full {
            height - 52.0
        } else {
            (height * 0.78).clamp(454.0, 700.0)
        };
        let right = if full { 0.0 } else { 18.0 };
        let mut remove = false;
        let composing = !ui.input().preedit.is_empty();
        if !composing && ui.key_pressed(Key::Escape) {
            if self.discard {
                self.discard = false;
            } else {
                self.collapsed = true;
            }
        }
        if let Some(paths) = ui.file_dialog_result("attach") {
            self.files.extend_from_slice(paths);
        }
        if !self.collapsed {
            self.files.extend_from_slice(ui.dropped_files());
        }
        ui.overlay(Place::At(width - w - right, height - h))
            .size(w, h)
            .bg(theme.background)
            .rounded_t(13)
            .bordered()
            .shadow_lg()
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(50)
                    .px(14)
                    .items_center()
                    .gap(6)
                    .children(|ui| {
                        ui.icon(IconName::Edit).size(16);
                        ui.text(if self.subject.is_empty() {
                            zh::NEW
                        } else {
                            &self.subject
                        })
                        .font_semibold()
                        .w_fill()
                        .truncate();
                        if self.collapsed {
                            if action(ui, IconName::Expand, zh::RESUME) {
                                self.collapsed = false;
                                self.restore = true;
                            }
                        } else if action(ui, IconName::Minus, zh::MINIMIZE) {
                            self.collapsed = true;
                        }
                        if action(ui, IconName::Trash, zh::DISCARD) {
                            self.discard = true;
                            self.collapsed = false;
                        }
                    });
                if self.collapsed {
                    return;
                }
                rule(ui);
                ui.column().fill().px(18).pb(14).gap(4).children(|ui| {
                    if self.discard {
                        ui.row().w_fill().items_center().gap(5).children(|ui| {
                            ui.text(zh::DISCARD_CONFIRM).w_fill();
                            if ui.button(zh::KEEP).clicked() {
                                self.discard = false;
                            }
                            if ui.button(zh::DISCARD).danger().clicked() {
                                remove = true;
                            }
                        });
                    }
                    ui.row().h(32).w_fill().items_center().children(|ui| {
                        ui.text(zh::FROM).w(64).muted();
                        if ui
                            .button(zh::ADDRESSES[self.account])
                            .ghost()
                            .icon_end(IconName::ChevronDown)
                            .tooltip(zh::CHANGE_ACCOUNT)
                            .clicked()
                        {
                            self.account = (self.account + 1) % zh::ADDRESSES.len();
                            self.restore = true;
                        }
                    });
                    rule(ui);
                    ui.row().w_fill().items_center().children(|ui| {
                        ui.text(zh::TO).w(64).muted();
                        ui.textarea(&mut self.to)
                            .aria_label(zh::TO)
                            .placeholder(zh::PASTE)
                            .multiline(1)
                            .max_rows(3)
                            .unframed()
                            .w_fill();
                    });
                    rule(ui);
                    ui.row().w_fill().items_center().children(|ui| {
                        ui.text(zh::SUBJECT).w(64).muted();
                        ui.text_input(&mut self.subject)
                            .aria_label(zh::SUBJECT)
                            .placeholder(zh::SUBJECT)
                            .unframed()
                            .w_fill();
                    });
                    rule(ui);
                    let edit = ui
                        .textarea(&mut self.body)
                        .aria_label(zh::BODY)
                        .unframed()
                        .h_fill()
                        .w_fill()
                        .response();
                    if self.restore {
                        ui.focus(&edit);
                        if let Some(range) = &self.selection {
                            ui.select_text(&edit, range.clone());
                        }
                        self.restore = false;
                    } else if let Some(selection) = ui.text_selection(&edit) {
                        self.selection = Some(selection.range());
                    }
                    if !self.files.is_empty() {
                        let mut delete = None;
                        ui.scroll().w_fill().max_h(74).children(|ui| {
                            for (i, file) in self.files.iter().enumerate() {
                                ui.row().w_fill().gap(6).items_center().children(|ui| {
                                    ui.icon(IconName::Paperclip).size(14);
                                    ui.text(file.file_name().unwrap_or_default().to_string_lossy())
                                        .w_fill()
                                        .truncate();
                                    if action(ui, IconName::Close, zh::REMOVE) {
                                        delete = Some(i);
                                    }
                                });
                            }
                        });
                        if let Some(index) = delete {
                            self.files.remove(index);
                        }
                    }
                    rule(ui);
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        ui.button(zh::SEND)
                            .primary()
                            .icon(IconName::Send)
                            .disabled(true)
                            .tooltip(zh::NO_ACCOUNT);
                        if action(ui, IconName::Paperclip, zh::ATTACH) {
                            ui.show_file_dialog("attach", FileDialog::open_files());
                        }
                        ui.spacer();
                        ui.text(zh::TEMP).text_sm().muted();
                    });
                });
            });
        remove
    }
}
