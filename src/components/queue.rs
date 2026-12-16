use crate::outbox::{Decision, Draft, Entry, Result, Store};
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
}
pub enum Open {
    Draft(Box<Draft>),
    Sent(Vec<u8>),
    Remind(i64),
    Back,
}

pub struct Queue {
    pub folder: Folder,
    confirm: Option<(String, String)>,
}

impl Queue {
    pub fn new(folder: Folder) -> Self {
        Self {
            folder,
            confirm: None,
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        store: &mut Store,
        entries: &[Entry],
    ) -> Result<Option<Open>> {
        let mut event = None;
        ui.row()
            .w_fill()
            .h(50)
            .px(18)
            .gap(12)
            .items_center()
            .children(|ui| {
                ui.text(self.folder.label()).font_semibold().text_size(18);
                if ui.button("返回邮箱").ghost().clicked() {
                    event = Some(Ok(Open::Back));
                }
            });
        ui.scroll().fill().px(18).gap(10).children(|ui| {
            for entry in entries {
                let id = &entry.id;
                let active = entry.pending();
                let recovering = entry.hold == Some(-1);
                let counting_down = entry
                    .hold
                    .is_some_and(|deadline| deadline > crate::outbox::millis());
                if !match self.folder {
                    Folder::Drafts => entry.draft,
                    Folder::Sent => entry.copy != "none",
                    Folder::Outbox => active,
                } {
                    continue;
                }
                ui.key(id, |ui| {
                    ui.column()
                        .w_fill()
                        .p(12)
                        .rounded(10)
                        .bordered()
                        .gap(6)
                        .children(|ui| {
                            ui.row().w_fill().gap(6).items_center().children(|ui| {
                                ui.text(if entry.subject.is_empty() {
                                    "（无主题）"
                                } else {
                                    &entry.subject
                                })
                                .w_fill()
                                .font_semibold()
                                .truncate();
                                if entry.draft && ui.button("继续编辑").clicked() {
                                    event = Some(store.draft(id).map(Box::new).map(Open::Draft));
                                }
                                if self.folder == Folder::Sent
                                    && ui.button("稍后提醒").small().clicked()
                                {
                                    event = Some(store.sent_target(id).map(Open::Remind));
                                }
                                if self.folder == Folder::Sent && ui.button("打开副本").clicked()
                                {
                                    event = Some(store.sent(id).map(Open::Sent));
                                }
                                if self.folder == Folder::Outbox {
                                    if (counting_down || recovering)
                                        && ui.button("立即发出").clicked()
                                    {
                                        event = Some(store.release(id).map(|_| Open::Back));
                                    }
                                    if ui.button("退回编辑").clicked() {
                                        event = Some(store.undo(id).map(Box::new).map(Open::Draft));
                                    }
                                }
                            });
                            if recovering && self.folder == Folder::Outbox {
                                ui.alert("上次发送前倒计时中断，请确认立即发出或退回编辑。")
                                    .warning();
                            }
                            if entry.copy == "pending" {
                                ui.text("本地副本已保存，等待补存到服务器").muted();
                            }
                            if entry.copy == "uncertain" {
                                ui.text("服务器副本待核对，请检查已发送文件夹");
                            }
                            for (address, state, code, attempts) in &entry.recipients {
                                let label = match state.as_str() {
                                    "submitted" => "已提交",
                                    "failed" => "失败",
                                    "unknown" => "发送结果待确认",
                                    "cancelled" => "已取消",
                                    "queued" if *attempts > 0 => "待重试",
                                    "queued" if recovering => "待确认发送",
                                    "queued" if counting_down => "缓冲中",
                                    "queued" => "排队中",
                                    _ => "提交中",
                                };
                                ui.row().w_fill().items_center().gap(8).children(|ui| {
                                    ui.text(address).w_fill().truncate();
                                    ui.text(label);
                                    if let Some(code) = code {
                                        ui.text(code).muted();
                                    }
                                    if self.folder != Folder::Outbox {
                                        return;
                                    }
                                    let mut decision = None;
                                    match state.as_str() {
                                        "unknown" => {
                                            if ui.button("确认已发").clicked() {
                                                decision = Some(Decision::Confirm);
                                            }
                                            let pair = (id.clone(), address.clone());
                                            if self.confirm.as_ref() == Some(&pair) {
                                                if ui
                                                    .button("可能重复，确认重发")
                                                    .danger()
                                                    .clicked()
                                                {
                                                    decision = Some(Decision::Resend);
                                                    self.confirm = None;
                                                }
                                            } else if ui.button("重发").clicked() {
                                                self.confirm = Some(pair);
                                            }
                                        }
                                        "failed" | "queued" => {
                                            if state == "failed" && ui.button("重试").clicked() {
                                                decision = Some(Decision::Retry);
                                            }
                                            if ui.button("取消").clicked() {
                                                decision = Some(Decision::Cancel);
                                            }
                                        }
                                        _ => {}
                                    }
                                    if let Some(choice) = decision {
                                        event = Some(
                                            store.decide(id, address, choice).map(|_| Open::Back),
                                        );
                                    }
                                });
                            }
                        });
                });
            }
        });
        event.transpose()
    }
}
