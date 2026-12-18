use super::{Palette, action, rule};
use crate::{
    outbox::{Content, Entry, address_parts, addresses},
    zh,
};
use cpui::{Font, IconName, Key, Ui};

fn labels() -> [&'static str; 3] {
    [
        crate::i18n::label!("to"),
        crate::i18n::label!("cc"),
        crate::i18n::label!("bcc"),
    ]
}

#[derive(Default)]
pub struct Recipients {
    active: Option<usize>,
    focus: Option<usize>,
    account: String,
    recent: Vec<String>,
}

enum ChipAction {
    Remove,
    Move(usize),
}

fn recipient_chip(
    ui: &mut Ui<'_>,
    address: &str,
    field: usize,
    max_width: f32,
) -> Option<ChipAction> {
    let theme = ui.theme();
    let palette = Palette::for_theme(theme);
    let invalid = addresses(address).is_err();
    let (color, background) = if invalid {
        (palette.danger, theme.surface.mix(palette.danger, 0.1))
    } else {
        (palette.accent, palette.tint)
    };
    let width = ui.font_system().measure(Font::ui(12.), address).ceil();
    let warning = invalid && theme.foreground == theme.muted_foreground;
    // Left inset, gap, and the close button, plus the high-contrast warning if present.
    let controls = if warning { 54. } else { 36. };
    let label_width = width.min((max_width - controls).max(40.));
    let (trigger, remove) = ui
        .row()
        .items_center()
        .pl(8)
        .gap(4)
        .bg(background)
        .rounded(6)
        .children(|ui| {
            if warning {
                ui.icon(IconName::Warning).size(14);
            }
            let trigger = ui.stack().w(label_width).min_h(24).children(|ui| {
                // CPUI buttons have fixed heights. Use the layout of the wrapped label.
                let (_, label) = ui.column().w_fill().py(3).children_with_response(|ui| {
                    ui.text(address)
                        .text_size(12.)
                        .line_height(18)
                        .text_color(color)
                        .w_fill();
                });
                let mut button_theme = theme;
                button_theme.control_height_sm = label.rect().h.max(24.);
                button_theme.radius = 6.;
                button_theme.muted = color.alpha(0.09);
                ui.with_theme(button_theme, |ui| {
                    ui.button("")
                        .small()
                        .ghost()
                        .w_fill()
                        .aria_label(address)
                        .aria_description(if invalid {
                            crate::i18n::label!("invalid-address")
                        } else {
                            crate::i18n::label!("move-address")
                        })
                        .tooltip(address)
                        .response()
                })
            });
            let mut close_theme = theme;
            close_theme.foreground = color;
            close_theme.control_height_sm = 24.;
            let remove = ui.with_theme(close_theme, |ui| {
                ui.button(format!(
                    "{} {address}",
                    crate::i18n::label!("remove-address")
                ))
                .small()
                .ghost()
                .icon(IconName::Close)
                .icon_only()
                .tooltip(crate::i18n::label!("remove-address"))
                .clicked()
            });
            (trigger, remove)
        });
    let mut result = remove.then_some(ChipAction::Remove);
    ui.dropdown_menu(&trigger).children(|ui| {
        for (target, label) in labels().iter().enumerate() {
            if target != field && ui.menu_item(zh::move_address_to(label)).clicked() {
                result = Some(ChipAction::Move(target));
            }
        }
    });
    result
}

impl Recipients {
    fn recent_for(&mut self, account: &str, entries: &[Entry]) {
        if self.account == account {
            return;
        }
        self.account = account.to_owned();
        self.recent.clear();
        for entry in entries.iter().filter(|e| e.account == account) {
            for recipient in &entry.recipients {
                if recipient.state == "submitted" && !self.recent.contains(&recipient.address) {
                    self.recent.push(recipient.address.clone());
                    if self.recent.len() == 100 {
                        return;
                    }
                }
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, content: &mut Content, entries: &[Entry]) -> bool {
        self.recent_for(&content.account, entries);
        let mut editing = false;
        let mut add = None;
        for (index, input) in [&mut content.to, &mut content.cc, &mut content.bcc]
            .into_iter()
            .enumerate()
        {
            let label = labels()[index];
            ui.key(label, |ui| {
                let mut blur = false;
                let field_width = ui.available_width();
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    let field_label = if crate::i18n::english() { 70. } else { 44. };
                    ui.text(label).w(field_label).muted();
                    let parts: Vec<_> = address_parts(input).collect();
                    if self.active != Some(index) && !parts.is_empty() {
                        let mut change = None;
                        ui.scroll().max_h(74).w_fill().children(|ui| {
                            ui.row()
                                .w_fill()
                                .flex_wrap()
                                .gap(4)
                                .items_center()
                                .children(|ui| {
                                    // Field label, edit button, and the two row gaps.
                                    let max_width = field_width - field_label - 32. - 2. * 8.;
                                    for (i, address) in parts.iter().enumerate() {
                                        ui.key(i, |ui| {
                                            if let Some(operation) =
                                                recipient_chip(ui, address, index, max_width)
                                            {
                                                change = Some((i, operation));
                                            }
                                        });
                                    }
                                });
                        });
                        if let Some((i, operation)) = change {
                            let mut remaining = parts;
                            let address = remaining.remove(i);
                            if let ChipAction::Move(target) = operation {
                                add = Some((target, address.to_owned()));
                            }
                            *input = remaining.join(", ");
                        }
                        if action(ui, IconName::Edit, crate::i18n::label!("edit-address")) {
                            self.active = Some(index);
                            self.focus = Some(index);
                        }
                    } else {
                        let danger = Palette::for_theme(ui.theme()).danger;
                        let invalid = parts
                            .iter()
                            .filter(|part| addresses(part).is_err())
                            .map(|part| {
                                let start = part.as_ptr().addr() - input.as_ptr().addr();
                                start..start + part.len()
                            })
                            .collect::<Vec<_>>();
                        let mut field = ui
                            .textarea(input)
                            .aria_label(label)
                            .placeholder(if index == 0 {
                                crate::i18n::label!("paste")
                            } else {
                                ""
                            })
                            .multiline(1)
                            .max_rows(3)
                            .unframed()
                            .w_fill();
                        for range in invalid {
                            field = field.highlight(range, danger.alpha(0.18));
                        }
                        let field = field.response();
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
                            blur = true;
                        }
                        if addresses(input).is_err() {
                            ui.text(crate::i18n::label!("invalid-address"))
                                .text_color(danger)
                                .text_sm();
                        }
                    }
                });
                if self.active == Some(index) {
                    let end = address_parts(input).last().unwrap_or_default();
                    if !end.is_empty()
                        && input.trim_end().ends_with(end)
                        && let Some(matched) = self.recent.iter().find(|s| {
                            s.to_lowercase().starts_with(&end.to_lowercase()) && *s != end
                        })
                    {
                        let suggestion = ui.button(matched).small().ghost().response();
                        // A pointer press transfers focus before the release commits the choice.
                        if suggestion.clicked() {
                            input.truncate(input.trim_end().len() - end.len());
                            input.push_str(matched);
                            self.active = None;
                        }
                        blur &= !suggestion.pressed() && !suggestion.focused();
                    }
                    if blur {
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

#[cfg(test)]
fn recent_entries() -> [Entry; 2] {
    ["home", "work"].map(|account| Entry {
        id: account.into(),
        account: account.into(),
        subject: String::new(),
        draft: None,
        hold: None,
        copy: String::new(),
        retry_copy: 0,
        recipients: vec![
            crate::outbox::Recipient {
                address: "alex-rejected@example.org".into(),
                state: "failed".into(),
                code: Some(550),
                attempts: 1,
                due: 0,
            },
            crate::outbox::Recipient {
                address: format!("alex-{account}@example.org"),
                state: "submitted".into(),
                code: Some(250),
                attempts: 1,
                due: 0,
            },
        ],
    })
}

#[test]
fn switching_senders_replaces_recent_addresses_with_successful_deliveries() {
    let entries = recent_entries();
    let mut recipients = Recipients::default();
    recipients.recent_for("home", &entries);
    assert_eq!(recipients.recent, ["alex-home@example.org"]);
    recipients.recent_for("work", &entries);
    assert_eq!(recipients.recent, ["alex-work@example.org"]);
    recipients.recent_for("", &entries);
    assert!(recipients.recent.is_empty());
}

#[test]
fn recent_completion_preserves_preceding_quoted_name() {
    use cpui_test::{Harness, Role};

    #[derive(Default)]
    struct Form {
        recipients: Recipients,
        content: Content,
    }

    impl cpui::App for Form {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.recipients
                .show(ui, &mut self.content, &recent_entries());
        }
    }

    let mut form = Form::default();
    form.content.account = "work".into();
    let mut h = Harness::new(form);
    h.settle();
    h.click(Role::MultilineTextInput, crate::i18n::label!("to"));
    h.type_text("\"Chen, Jane\" <jane@example.org>；alex");
    h.settle();
    h.click(Role::Button, "alex-work@example.org");
    h.settle();
    assert_eq!(
        h.app.content.to,
        "\"Chen, Jane\" <jane@example.org>；alex-work@example.org"
    );
}
