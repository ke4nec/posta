use crate::platform::transport::{ManualProxy, ProxyProtocol};
use cpui::Ui;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    System,
    Direct,
    Manual(ProxyProtocol),
}

#[derive(PartialEq, Eq)]
pub(super) struct ProxyEditor {
    mode: Mode,
    host: String,
    port: String,
}

impl ProxyEditor {
    pub(super) fn new(value: &str) -> Self {
        let mode = match value {
            "system" => Mode::System,
            "" => Mode::Direct,
            address => match ManualProxy::parse(address) {
                Ok(proxy) => {
                    return Self {
                        mode: Mode::Manual(proxy.protocol),
                        host: proxy.host,
                        port: proxy.port.to_string(),
                    };
                }
                // Never copy an invalid URI with possible credentials into a visible field.
                Err(_) => Mode::Manual(ProxyProtocol::Http),
            },
        };
        Self {
            mode,
            host: String::new(),
            port: String::new(),
        }
    }

    pub(super) fn value(&self) -> Option<String> {
        match self.mode {
            Mode::System => Some("system".into()),
            Mode::Direct => Some(String::new()),
            Mode::Manual(protocol) => ManualProxy::new(protocol, &self.host, &self.port)
                .ok()
                .map(|proxy| proxy.address()),
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui<'_>) {
        ui.row().w_fill().items_center().children(|ui| {
            ui.text(crate::i18n::label!("connection-mode")).w_fill();
            ui.select(
                &mut self.mode,
                &[
                    (Mode::System, crate::i18n::label!("proxy-system")),
                    (Mode::Direct, crate::i18n::label!("proxy-direct")),
                    (
                        Mode::Manual(ProxyProtocol::Http),
                        crate::i18n::label!("proxy-http"),
                    ),
                    (
                        Mode::Manual(ProxyProtocol::Socks5),
                        crate::i18n::label!("proxy-socks"),
                    ),
                ],
            )
            .aria_label(crate::i18n::label!("connection-mode"));
        });
        if let Mode::Manual(_) = self.mode {
            ui.row().w_fill().gap(10).children(|ui| {
                ui.column().w_fill().gap(4).children(|ui| {
                    ui.text(crate::i18n::label!("proxy-server"))
                        .text_sm()
                        .muted();
                    ui.text_input(&mut self.host)
                        .aria_label(crate::i18n::label!("proxy-server"))
                        .placeholder("proxy.example")
                        .w_fill();
                });
                ui.column().w(96).gap(4).children(|ui| {
                    ui.text(crate::i18n::label!("proxy-port")).text_sm().muted();
                    ui.text_input(&mut self.port)
                        .aria_label(crate::i18n::label!("proxy-port"))
                        .placeholder("1080")
                        .w_fill();
                });
            });
            if self.value().is_none() {
                let danger = ui.theme().danger;
                ui.text(crate::i18n::label!("invalid-proxy"))
                    .text_sm()
                    .text_color(danger);
            }
        }
    }
}
