use crate::{
    account::Account,
    outbox::{self, Decision, Draft, Entry, Recipient, Result, Store},
};
use cpui::Ui;

#[derive(Clone, Copy, PartialEq)]
pub enum Folder {
    Drafts,
    Outbox,
    Sent,
}

impl Folder {
    pub fn label(self) -> &'static str {
        match self {
            Self::Drafts => crate::i18n::label!("queue-drafts"),
            Self::Outbox => crate::i18n::label!("outbox"),
            Self::Sent => crate::i18n::label!("sent"),
        }
    }

    fn contains(self, entry: &Entry) -> bool {
        match self {
            Self::Drafts => entry.draft.is_some(),
            Self::Outbox => entry.pending(),
            Self::Sent => entry.copy != "none",
        }
    }
}

pub enum Open {
    Draft(Box<Draft>),
    Sent { account: String, wire: Vec<u8> },
    Remind(i64),
    Updated,
    Back,
}

enum Confirmation {
    Discard(String),
    Resend(String),
    Cancel(Option<String>),
}

struct Prompt {
    id: String,
    action: Confirmation,
}

impl Prompt {
    fn show(&self, ui: &mut Ui<'_>) -> Option<bool> {
        const KEY: &str = "queue-confirm";
        let (title, detail, button) = match &self.action {
            Confirmation::Discard(subject) => (
                crate::i18n::label!("discard-this-draft"),
                crate::i18n::message("delete-draft-confirm")
                    .arg("subject", subject)
                    .to_string(),
                crate::i18n::label!("discard"),
            ),
            Confirmation::Resend(address) => (
                crate::i18n::label!("this-recipient-may-get-a"),
                crate::i18n::message("resend-confirm")
                    .arg("address", address)
                    .to_string(),
                crate::i18n::label!("confirm-resend"),
            ),
            Confirmation::Cancel(Some(address)) => (
                crate::i18n::label!("cancel-sending-to-this-address"),
                crate::i18n::message("cancel-address")
                    .arg("address", address)
                    .to_string(),
                crate::i18n::label!("confirm-cancellation"),
            ),
            Confirmation::Cancel(None) => (
                crate::i18n::label!("cancel-unsent-tasks"),
                crate::i18n::label!("only-confirmed-unsent-addresses-will").to_owned(),
                crate::i18n::label!("confirm-cancellation"),
            ),
        };
        if !ui.is_dialog_open(KEY) {
            ui.open_dialog(KEY);
        }
        let confirmed = ui
            .alert_dialog(KEY, title)
            .description(detail)
            .cancel(crate::i18n::label!("ui-back"))
            .confirm(button)
            .danger()
            .confirmed();
        if confirmed {
            Some(true)
        } else if ui.dialog_dismissed(KEY) {
            Some(false)
        } else {
            None
        }
    }

    fn apply(self, store: &mut Store) -> Result<Open> {
        match self.action {
            Confirmation::Discard(_) => store.discard(&self.id)?,
            Confirmation::Resend(address) => store.decide(&self.id, &address, Decision::Resend)?,
            Confirmation::Cancel(address) => store.cancel_pending(&self.id, address.as_deref())?,
        }
        Ok(Open::Updated)
    }
}

fn status(recipient: &Recipient, hold: Option<i64>, now: i64) -> &'static str {
    match recipient.state.as_str() {
        "submitted" => crate::i18n::label!("submitted"),
        "unknown" => crate::i18n::label!("delivery-needs-review"),
        "cancelled" => crate::i18n::label!("canceled"),
        "failed" => crate::i18n::label!("connection-failed"),
        "queued" if hold == Some(-1) => crate::i18n::label!("awaiting-confirmation"),
        "queued" if hold.is_some_and(|end| end > now) => crate::i18n::label!("undo-window"),
        "queued" if recipient.attempts > 0 => crate::i18n::label!("retry-pending"),
        "queued" => crate::i18n::label!("queued"),
        _ => crate::i18n::label!("submitting"),
    }
}

fn summary(entry: &Entry, now: i64) -> String {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for recipient in &entry.recipients {
        let label = status(recipient, entry.hold, now);
        if let Some((_, n)) = counts.iter_mut().find(|(name, _)| *name == label) {
            *n += 1;
        } else {
            counts.push((label, 1));
        }
    }
    counts
        .into_iter()
        .map(|(label, n)| format!("{label} {n}"))
        .collect::<Vec<_>>()
        .join(" · ")
}

fn reason(recipient: &Recipient) -> Option<String> {
    if recipient.state == "unknown" {
        return Some(crate::i18n::label!("final-response-lost-check-delivery").into());
    }
    if recipient.state == "queued" && recipient.attempts > 0 {
        let seconds = recipient.due.saturating_sub(outbox::now());
        let timing = if seconds > 0 {
            crate::i18n::message("retry-delay")
                .arg("seconds", seconds)
                .to_string()
        } else {
            crate::i18n::label!("waiting").into()
        };
        return Some(
            crate::i18n::message("retry-count")
                // 0 stands for no status code.
                .arg("code", recipient.code.unwrap_or(0))
                .arg("timing", timing)
                .arg("attempt", recipient.attempts)
                .to_string(),
        );
    }
    if recipient.state != "failed" {
        return None;
    }
    let code = recipient.code?;
    let message = match code {
        400..=499 => crate::i18n::label!("automatic-retries-exhausted"),
        552 => crate::i18n::label!("storage-or-message-size-limit"),
        550..=553 => crate::i18n::label!("check-the-recipient-address-or"),
        _ => crate::i18n::label!("server-rejected-submission"),
    };
    Some(format!("{code} · {message}"))
}

pub struct Queue {
    pub folder: Folder,
    account: Option<String>,
    expanded: Option<String>,
    prompt: Option<Prompt>,
}

impl Queue {
    pub fn new(folder: Folder) -> Self {
        Self {
            folder,
            expanded: None,
            account: None,
            prompt: None,
        }
    }

    pub fn for_account(account: String) -> Self {
        Self {
            account: Some(account),
            ..Self::new(Folder::Outbox)
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        store: &mut Store,
        entries: &[Entry],
        accounts: &[Account],
    ) -> Result<Option<Open>> {
        let mut event = None;
        let folder = self.folder;
        let account_id = self.account.clone();
        let visible = entries.iter().filter(|entry| {
            folder.contains(entry) && account_id.as_ref().is_none_or(|id| *id == entry.account)
        });
        let count = visible.clone().count();
        ui.row()
            .w_fill()
            .h(54)
            .px(18)
            .gap(12)
            .items_center()
            .children(|ui| {
                ui.text(folder.label()).font_semibold().text_size(18);
                if let Some(account) = accounts
                    .iter()
                    .find(|a| self.account.as_ref() == Some(&a.id))
                {
                    ui.text(account.sender_label()).w_fill().truncate().muted();
                    if ui
                        .button(crate::i18n::label!("all-tasks"))
                        .ghost()
                        .clicked()
                    {
                        self.account = None;
                        ui.request_repaint();
                    }
                }
                ui.spacer();
                if ui
                    .button(crate::i18n::label!("return-mail"))
                    .ghost()
                    .clicked()
                {
                    event = Some(Ok(Open::Back));
                }
            });
        let now = outbox::millis();
        ui.scroll().fill().px(18).gap(10).children(|ui| {
            if count == 0 {
                ui.text(match folder {
                    Folder::Outbox => crate::i18n::label!("no-pending-sends"),
                    Folder::Sent => crate::i18n::label!("no-sent-messages"),
                    Folder::Drafts => crate::i18n::label!("no-local-drafts"),
                })
                .muted();
                return;
            }
            if folder == Folder::Drafts {
                ui.text(
                    crate::i18n::message("local-drafts-count")
                        .arg("count", count)
                        .to_string(),
                )
                .muted();
            }
            if folder == Folder::Outbox {
                let unknown = visible
                    .clone()
                    .flat_map(|entry| &entry.recipients)
                    .filter(|r| r.state == "unknown")
                    .count();
                if unknown > 0 {
                    ui.alert(
                        crate::i18n::message("verify-recipients")
                            .arg("unknown", unknown)
                            .to_string(),
                    )
                    .warning();
                }
                ui.text(
                    crate::i18n::message("pending-tasks")
                        .arg("count", count)
                        .to_string(),
                )
                .muted();
            }
            for entry in visible {
                if let Some(result) = self.card(ui, store, entry, accounts, now) {
                    event = Some(result);
                }
            }
        });
        if let Some(confirmed) = self.prompt.as_ref().and_then(|prompt| prompt.show(ui)) {
            let prompt = self.prompt.take().unwrap();
            if confirmed {
                event = Some(prompt.apply(store));
            }
        }
        event.transpose()
    }

    fn card(
        &mut self,
        ui: &mut Ui<'_>,
        store: &mut Store,
        entry: &Entry,
        accounts: &[Account],
        now: i64,
    ) -> Option<Result<Open>> {
        let mut event = None;
        let folder = self.folder;
        let id = &entry.id;
        let expanded = self.expanded.as_ref() == Some(id);
        let recovering = entry.hold == Some(-1);
        let buffered = entry.hold.is_some_and(|end| end > now);
        let identity = accounts
            .iter()
            .enumerate()
            .find(|(_, account)| account.id == entry.account);
        let theme = ui.theme();
        ui.key(id, |ui| {
            ui.column()
                .w_fill()
                .p(14)
                .rounded(10)
                .bg(theme.surface)
                .bordered()
                .gap(8)
                .children(|ui| {
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        if folder == Folder::Outbox {
                            ui.icon(cpui::IconName::Send)
                                .size(16)
                                .text_color(theme.muted_foreground);
                        }
                        let subject = crate::zh::subject(&entry.subject);
                        ui.text(subject).w_fill().font_semibold().truncate();
                        if let Some((index, account)) = identity {
                            super::account(
                                ui,
                                account.color.unwrap_or(index),
                                account.short_name(accounts),
                            );
                        }
                        if folder == Folder::Drafts {
                            if super::action(
                                ui,
                                cpui::IconName::Trash,
                                &format!("{} · {subject}", crate::i18n::label!("discard")),
                            ) {
                                self.prompt = Some(Prompt {
                                    id: id.clone(),
                                    action: Confirmation::Discard(subject.to_owned()),
                                });
                            }
                            if ui.button(crate::i18n::label!("keep")).clicked() {
                                event = Some(store.draft(id).map(Box::new).map(Open::Draft));
                            }
                        } else if ui
                            .button(if expanded {
                                crate::i18n::label!("hide-results")
                            } else {
                                crate::i18n::label!("view-results")
                            })
                            .small()
                            .ghost()
                            .clicked()
                        {
                            self.expanded = (!expanded).then(|| id.clone());
                        }
                    });
                    if let Some(info) = &entry.draft {
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            let to = if info.to.trim().is_empty() {
                                crate::i18n::label!("no-recipients-yet")
                            } else {
                                &info.to
                            };
                            ui.text(to).w_fill().truncate().muted();
                            if info.attachments > 0 {
                                ui.icon(cpui::IconName::Paperclip)
                                    .size(14)
                                    .text_color(theme.muted_foreground);
                                ui.text(
                                    crate::i18n::message("attachments-count")
                                        .arg("count", info.attachments)
                                        .to_string(),
                                )
                                .text_sm()
                                .muted();
                            }
                        });
                        return;
                    }
                    ui.text(summary(entry, now)).w_fill().muted();
                    if recovering && folder == Folder::Outbox {
                        ui.alert(crate::i18n::label!("countdown-interrupted-send-now-or"))
                            .warning();
                    }
                    match entry.copy.as_str() {
                        "pending" if entry.retry_copy > 0 => {
                            ui.alert(crate::i18n::label!("submitted-but-the-sent-copy"))
                                .warning();
                            if ui
                                .button(crate::i18n::label!("retry-saving"))
                                .small()
                                .clicked()
                            {
                                event = Some(store.retry_copy(id).map(|_| Open::Updated));
                            }
                        }
                        "pending" | "appending" => {
                            ui.text(crate::i18n::label!("local-copy-saved-waiting-to"))
                                .muted();
                        }
                        "uncertain" => {
                            ui.alert(crate::i18n::label!("check-the-sent-folder-for"))
                                .warning();
                        }
                        _ => {}
                    }
                    if folder == Folder::Sent {
                        ui.row().w_fill().gap(8).children(|ui| {
                            if ui
                                .button(crate::i18n::label!("remind-later"))
                                .small()
                                .clicked()
                            {
                                event = Some(store.sent_target(id).map(Open::Remind));
                            }
                            if ui
                                .button(crate::i18n::label!("open-copy"))
                                .small()
                                .clicked()
                            {
                                event = Some(store.sent(id).map(|wire| Open::Sent {
                                    account: entry.account.clone(),
                                    wire,
                                }));
                            }
                        });
                    }
                    if expanded {
                        if let Some((_, account)) = identity {
                            ui.text(
                                crate::i18n::message("queue-sender")
                                    .arg("email", &account.email)
                                    .to_string(),
                            )
                            .w_fill()
                            .muted();
                        }
                        for recipient in &entry.recipients {
                            ui.key(&recipient.address, |ui| {
                                super::rule(ui);
                                if let Some(decision) = self.recipient(ui, entry, recipient, now) {
                                    event = Some(
                                        store
                                            .decide(id, &recipient.address, decision)
                                            .map(|_| Open::Updated),
                                    );
                                }
                            });
                        }
                    }
                    if folder != Folder::Outbox {
                        return;
                    }
                    if expanded || recovering || buffered {
                        event = self
                            .task_actions(ui, store, entry, recovering || buffered)
                            .or(event.take());
                    }
                });
        });

        event
    }

    fn task_actions(
        &mut self,
        ui: &mut Ui<'_>,
        store: &mut Store,
        entry: &Entry,
        held: bool,
    ) -> Option<Result<Open>> {
        let id = &entry.id;
        let mut event = None;
        let has_failed = entry.recipients.iter().any(|r| r.state == "failed");
        let busy = entry
            .recipients
            .iter()
            .any(|r| matches!(r.state.as_str(), "sending" | "finishing"));
        let editable = has_failed || entry.recipients.iter().any(|r| r.state == "queued");
        if editable {
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                if held
                    && ui
                        .button(crate::i18n::label!("send-now"))
                        .primary()
                        .small()
                        .clicked()
                {
                    event = Some(store.release(id).map(|_| Open::Updated));
                }
                if has_failed
                    && ui
                        .button(crate::i18n::label!("retry-failed-addresses"))
                        .small()
                        .clicked()
                {
                    event = Some(store.retry_failed(id).map(|_| Open::Updated));
                }
                if !busy
                    && ui
                        .button(crate::i18n::label!("return-to-editor"))
                        .small()
                        .clicked()
                {
                    event = Some(store.undo(id).map(Box::new).map(Open::Draft));
                }
                if ui
                    .button(crate::i18n::label!("cancel-send"))
                    .ghost()
                    .small()
                    .clicked()
                {
                    self.prompt = Some(Prompt {
                        id: id.clone(),
                        action: Confirmation::Cancel(None),
                    });
                }
            });
        }

        event
    }

    fn recipient(
        &mut self,
        ui: &mut Ui<'_>,
        entry: &Entry,
        r: &Recipient,
        now: i64,
    ) -> Option<Decision> {
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            ui.text(&r.address).w_fill();
            let theme = ui.theme();
            let palette = super::Palette::for_theme(theme);
            let color = match r.state.as_str() {
                "submitted" => palette.success,
                "unknown" => palette.warning,
                "failed" => palette.danger,
                "queued" if r.attempts > 0 || entry.hold == Some(-1) => palette.warning,
                "cancelled" => theme.muted_foreground,
                _ => theme.foreground,
            };
            ui.text(status(r, entry.hold, now))
                .font_semibold()
                .text_color(color);
        });
        if let Some(detail) = reason(r) {
            ui.text(detail).w_fill().muted();
        }
        if self.folder != Folder::Outbox
            || !matches!(r.state.as_str(), "unknown" | "failed" | "queued")
        {
            return None;
        }
        let mut action = None;
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            if r.state == "unknown" {
                if ui
                    .button(crate::i18n::label!("select-for-resend"))
                    .small()
                    .clicked()
                {
                    self.prompt = Some(Prompt {
                        id: entry.id.clone(),
                        action: Confirmation::Resend(r.address.clone()),
                    });
                }
                if ui
                    .button(crate::i18n::label!("mark-as-sent"))
                    .primary()
                    .small()
                    .clicked()
                {
                    action = Some(Decision::Confirm);
                }
            } else {
                if r.state == "failed" && ui.button(crate::i18n::label!("retry")).small().clicked()
                {
                    action = Some(Decision::Retry);
                }
                if ui
                    .button(crate::i18n::label!("cancel-for-this-address"))
                    .small()
                    .ghost()
                    .clicked()
                {
                    self.prompt = Some(Prompt {
                        id: entry.id.clone(),
                        action: Confirmation::Cancel(Some(r.address.clone())),
                    });
                }
            }
        });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reason_keeps_the_code_apart_from_the_timing_and_the_attempt() {
        let mut recipient = Recipient {
            address: "jane@example.org".into(),
            state: "queued".into(),
            code: Some(421),
            attempts: 1,
            due: outbox::now() + 3,
        };
        let text = reason(&recipient).unwrap();
        assert!(text.starts_with("421 · 临时拒绝 · "), "{text}");
        assert!(text.ends_with(" 秒后第 1/3 次重试"), "{text}");
        recipient.code = None;
        recipient.due = 0;
        assert_eq!(reason(&recipient).as_deref(), Some("等待第 1/3 次重试"));
    }
}
