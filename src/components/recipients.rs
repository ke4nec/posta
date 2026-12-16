use super::{action, rule};
use crate::{
    outbox::{Content, Entry, addresses},
    zh,
};
use cpui::{IconName, Key, Ui};

const LABELS: [&str; 3] = [zh::TO, "抄送", "密送"];

#[derive(Default)]
pub struct Recipients {
    active: Option<usize>,
    focus: Option<usize>,
    moving: Option<(usize, usize)>,
    account: String,
    recent: Vec<String>,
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

#[test]
fn switching_senders_replaces_recent_addresses_with_successful_deliveries() {
    let entries = ["home", "work"].map(|account| Entry {
        id: account.into(),
        account: account.into(),
        subject: String::new(),
        draft: false,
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
    });
    let mut recipients = Recipients::default();
    recipients.recent_for("home", &entries);
    assert_eq!(recipients.recent, ["alex-home@example.org"]);
    recipients.recent_for("work", &entries);
    assert_eq!(recipients.recent, ["alex-work@example.org"]);
    recipients.recent_for("", &entries);
    assert!(recipients.recent.is_empty());
}
