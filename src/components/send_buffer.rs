use cpui::Ui;

pub(super) struct SendBuffer {
    enabled: bool,
    seconds: String,
}

impl SendBuffer {
    pub(super) fn new(seconds: u8) -> Self {
        Self {
            enabled: seconds != 0,
            seconds: if seconds == 0 {
                "5".into()
            } else {
                seconds.to_string()
            },
        }
    }

    pub(super) fn value(&self) -> Option<u8> {
        if !self.enabled {
            return Some(0);
        }
        self.seconds
            .trim()
            .parse()
            .ok()
            .filter(|n| (1..=60).contains(n))
    }

    pub(super) fn show(&mut self, ui: &mut Ui<'_>) {
        ui.switch(&mut self.enabled, "启用发送前撤销缓冲");
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.text("缓冲秒数").w_fill();
            ui.text_input(&mut self.seconds)
                .aria_label("缓冲秒数")
                .disabled(!self.enabled)
                .w(98);
            ui.text("秒").muted();
        });
        if self.value().is_none() {
            let danger = ui.theme().danger;
            ui.text("请输入 1 到 60 之间的整数")
                .text_sm()
                .text_color(danger);
        } else {
            ui.text("1–60 秒，倒计时结束后才会提交邮件。")
                .text_sm()
                .muted();
        }
    }
}

pub enum ExitChoice {
    Cancel,
    Drafts,
    Send,
    KeepQueue,
}

pub fn countdown(ui: &mut Ui<'_>, subject: &str, left: i64) -> bool {
    let mut clicked = false;
    let subject = if subject.is_empty() {
        "（无主题）"
    } else {
        subject
    };
    let (width, height) = ui.window_size();
    let w = (width - 24.).min(460.);
    let theme = ui.theme();
    ui.overlay(cpui::Place::At((width - w) / 2., height - 62.))
        .w(w)
        .h(48)
        .bg(theme.surface)
        .rounded(10)
        .bordered()
        .shadow_lg()
        .children(|ui| {
            ui.row().fill().px(12).gap(8).items_center().children(|ui| {
                ui.text(format!("将在 {left} 秒后发送")).font_semibold();
                ui.text(subject).w_fill().truncate().muted();
                clicked = ui.button("撤销发送").clicked();
            });
        });

    clicked
}

pub struct ExitPrompt {
    pub pending: i64,
    pub paused: usize,
    pub error: Option<&'static str>,
}

impl ExitPrompt {
    pub fn show(&self, ui: &mut Ui<'_>) -> Option<ExitChoice> {
        let Self {
            pending,
            paused,
            error,
        } = *self;
        const KEY: &str = "exit-outbox";
        if !ui.is_dialog_open(KEY) {
            ui.open_dialog(KEY);
        }
        let mut choice = None;
        ui.dialog(KEY)
            .title(format!("还有 {pending} 封邮件等待处理"))
            .children(|ui| {
                ui.column().w_fill().gap(12).children(|ui| {
                    if paused > 0 {
                        ui.text(format!(
                            "{paused} 封邮件的撤销倒计时已暂停。请选择如何处理这些邮件。"
                        ))
                        .w_fill();
                    } else {
                        ui.text("退出后保留发件箱，下次启动时继续处理。").w_fill();
                    }
                    if let Some(message) = error {
                        ui.alert(message).danger();
                    }
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        ui.spacer();
                        if ui.button("取消退出").ghost().clicked() {
                            choice = Some(ExitChoice::Cancel);
                        }
                        if paused > 0 {
                            if ui.button("退回草稿").clicked() {
                                choice = Some(ExitChoice::Drafts);
                            }
                            if ui.button("立即发出").primary().clicked() {
                                choice = Some(ExitChoice::Send);
                            }
                        } else if ui.button("保留队列并退出").primary().clicked() {
                            choice = Some(ExitChoice::KeepQueue);
                        }
                    });
                });
            });
        if ui.dialog_dismissed(KEY) {
            choice = Some(ExitChoice::Cancel);
        }
        if choice.is_some() {
            ui.close_dialog(KEY);
        }
        choice
    }
}
