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
            Self::Drafts => "草稿箱",
            Self::Outbox => "发件箱",
            Self::Sent => "已发送",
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
                "放弃这封草稿？",
                format!("“{subject}”的正文和草稿中的附件副本将从本机移除。"),
                crate::zh::DISCARD,
            ),
            Confirmation::Resend(address) => (
                "此地址可能收到重复邮件",
                format!("上次发送的最终结果未知。确认再次向 {address} 提交吗？"),
                "确认重发",
            ),
            Confirmation::Cancel(Some(address)) => (
                "取消向此地址发送？",
                format!("将取消向 {address} 发送这封邮件。"),
                "确认取消",
            ),
            Confirmation::Cancel(None) => (
                "取消未提交的发送任务？",
                "仅取消结果明确且尚未提交的地址。已提交和待确认的记录将保留。".to_owned(),
                "确认取消",
            ),
        };
        if !ui.is_dialog_open(KEY) {
            ui.open_dialog(KEY);
        }
        let confirmed = ui
            .alert_dialog(KEY, title)
            .description(detail)
            .cancel("返回")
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
        "submitted" => "已提交",
        "unknown" => "发送结果待确认",
        "cancelled" => "已取消",
        "failed" => "失败",
        "queued" if hold == Some(-1) => "待确认发送",
        "queued" if hold.is_some_and(|end| end > now) => "缓冲中",
        "queued" if recipient.attempts > 0 => "待重试",
        "queued" => "排队中",
        _ => "提交中",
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
        return Some("最终响应丢失，请先核对收件情况。自动重试已暂停。".into());
    }
    if recipient.state == "queued" && recipient.attempts > 0 {
        let seconds = recipient.due.saturating_sub(outbox::now());
        let timing = if seconds > 0 {
            format!("{seconds} 秒后")
        } else {
            "等待".into()
        };
        let code = recipient
            .code
            .map(|n| format!("{n} · 临时拒绝 · "))
            .unwrap_or_default();
        return Some(format!("{code}{timing}第 {}/3 次重试", recipient.attempts));
    }
    if recipient.state != "failed" {
        return None;
    }
    let code = recipient.code?;
    let message = match code {
        400..=499 => "自动重试次数已用完",
        552 => "存储或邮件大小超限",
        550..=553 => "请核对收件地址或邮箱状态",
        _ => "服务器拒绝提交",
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
                    if ui.button(crate::zh::ALL_TASKS).ghost().clicked() {
                        self.account = None;
                        ui.request_repaint();
                    }
                }
                ui.spacer();
                if ui.button("返回邮箱").ghost().clicked() {
                    event = Some(Ok(Open::Back));
                }
            });
        let now = outbox::millis();
        ui.scroll().fill().px(18).gap(10).children(|ui| {
            if count == 0 {
                ui.text(match folder {
                    Folder::Outbox => "没有待处理的发送任务",
                    Folder::Sent => "暂无已发送的邮件",
                    Folder::Drafts => "暂无本机草稿",
                })
                .muted();
                return;
            }
            if folder == Folder::Drafts {
                ui.text(format!("本机草稿 · {count}")).muted();
            }
            if folder == Folder::Outbox {
                let unknown = visible
                    .clone()
                    .flat_map(|entry| &entry.recipients)
                    .filter(|r| r.state == "unknown")
                    .count();
                if unknown > 0 {
                    ui.alert(format!("{unknown} 个地址需要核对，其他待发邮件将继续。"))
                        .warning();
                }
                ui.text(format!("待处理 · {count} 个任务")).muted();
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
                        let subject = if entry.subject.is_empty() {
                            "（无主题）"
                        } else {
                            entry.subject.as_str()
                        };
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
                                &format!("{} · {subject}", crate::zh::DISCARD),
                            ) {
                                self.prompt = Some(Prompt {
                                    id: id.clone(),
                                    action: Confirmation::Discard(subject.to_owned()),
                                });
                            }
                            if ui.button("继续编辑").clicked() {
                                event = Some(store.draft(id).map(Box::new).map(Open::Draft));
                            }
                        } else if ui
                            .button(if expanded {
                                "收起结果"
                            } else {
                                "查看结果"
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
                                "尚未填写收件人"
                            } else {
                                &info.to
                            };
                            ui.text(to).w_fill().truncate().muted();
                            if info.attachments > 0 {
                                ui.icon(cpui::IconName::Paperclip)
                                    .size(14)
                                    .text_color(theme.muted_foreground);
                                ui.text(format!("{} 个附件", info.attachments))
                                    .text_sm()
                                    .muted();
                            }
                        });
                        return;
                    }
                    ui.text(summary(entry, now)).w_fill().muted();
                    if recovering && folder == Folder::Outbox {
                        ui.alert("上次发送前倒计时中断，请确认立即发出或退回编辑。")
                            .warning();
                    }
                    match entry.copy.as_str() {
                        "pending" if entry.retry_copy > 0 => {
                            ui.alert("邮件已提交，已发送副本保存失败。重试仅补存副本。")
                                .warning();
                            if ui.button("重试保存").small().clicked() {
                                event = Some(store.retry_copy(id).map(|_| Open::Updated));
                            }
                        }
                        "pending" | "appending" => {
                            ui.text("本地副本已保存，等待补存到服务器").muted();
                        }
                        "uncertain" => {
                            ui.alert("服务器副本待核对，请检查已发送文件夹。").warning();
                        }
                        _ => {}
                    }
                    if folder == Folder::Sent {
                        ui.row().w_fill().gap(8).children(|ui| {
                            if ui.button("稍后提醒").small().clicked() {
                                event = Some(store.sent_target(id).map(Open::Remind));
                            }
                            if ui.button("打开副本").small().clicked() {
                                event = Some(store.sent(id).map(|wire| Open::Sent {
                                    account: entry.account.clone(),
                                    wire,
                                }));
                            }
                        });
                    }
                    if expanded {
                        if let Some((_, account)) = identity {
                            ui.text(format!("发件人 · {}", account.email))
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
                if held && ui.button("立即发出").primary().small().clicked() {
                    event = Some(store.release(id).map(|_| Open::Updated));
                }
                if has_failed && ui.button("仅重试失败地址").small().clicked() {
                    event = Some(store.retry_failed(id).map(|_| Open::Updated));
                }
                if !busy && ui.button("退回编辑").small().clicked() {
                    event = Some(store.undo(id).map(Box::new).map(Open::Draft));
                }
                if ui.button("取消发送").ghost().small().clicked() {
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
                if ui.button("选择重发").small().clicked() {
                    self.prompt = Some(Prompt {
                        id: entry.id.clone(),
                        action: Confirmation::Resend(r.address.clone()),
                    });
                }
                if ui.button("确认已发").primary().small().clicked() {
                    action = Some(Decision::Confirm);
                }
            } else {
                if r.state == "failed" && ui.button("重试").small().clicked() {
                    action = Some(Decision::Retry);
                }
                if ui.button("取消此地址").small().ghost().clicked() {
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
