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
        ui.switch(&mut self.enabled, crate::i18n::label!("enable-undo-send"));
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.text(crate::i18n::label!("delay-in-seconds")).w_fill();
            ui.text_input(&mut self.seconds)
                .aria_label(crate::i18n::label!("delay-in-seconds"))
                .disabled(!self.enabled)
                .w(98);
            ui.text(crate::i18n::label!("seconds")).muted();
        });
        if self.value().is_none() {
            let danger = ui.theme().danger;
            ui.text(crate::i18n::label!("enter-a-whole-number-from"))
                .text_sm()
                .text_color(danger);
        } else {
            ui.text(crate::i18n::label!("label-1-60-seconds-messages-are"))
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
    let subject = crate::zh::subject(subject);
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
                ui.text(crate::i18n::message("send-countdown").arg("seconds", left))
                    .font_semibold();
                ui.text(subject).w_fill().truncate().muted();
                clicked = ui.button(crate::i18n::label!("undo-send")).clicked();
            });
        });

    clicked
}

pub struct ExitPrompt {
    pub pending: i64,
    pub paused: usize,
    pub error: Option<crate::i18n::Notice>,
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
            .title(
                crate::i18n::message("pending-send-count")
                    .arg("pending", pending)
                    .to_string(),
            )
            .children(|ui| {
                ui.column().w_fill().gap(12).children(|ui| {
                    if paused > 0 {
                        ui.text(
                            crate::i18n::message("paused-send-count")
                                .arg("paused", paused)
                                .to_string(),
                        )
                        .w_fill();
                    } else {
                        ui.text(crate::i18n::label!("the-outbox-will-resume-processing"))
                            .w_fill();
                    }
                    if let Some(message) = error {
                        ui.alert(message).danger();
                    }
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        ui.spacer();
                        if ui
                            .button(crate::i18n::label!("ui-cancel"))
                            .ghost()
                            .clicked()
                        {
                            choice = Some(ExitChoice::Cancel);
                        }
                        if paused > 0 {
                            if ui.button(crate::i18n::label!("return-to-drafts")).clicked() {
                                choice = Some(ExitChoice::Drafts);
                            }
                            if ui
                                .button(crate::i18n::label!("send-now"))
                                .primary()
                                .clicked()
                            {
                                choice = Some(ExitChoice::Send);
                            }
                        } else if ui
                            .button(crate::i18n::label!("keep-queue-and-quit"))
                            .primary()
                            .clicked()
                        {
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
