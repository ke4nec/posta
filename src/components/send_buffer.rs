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
