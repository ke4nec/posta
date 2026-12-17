use crate::{
    platform::transport::{ManualProxy, ProxyProtocol},
    zh,
};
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
            ui.text(zh::CONNECTION_MODE).w_fill();
            ui.select(
                &mut self.mode,
                &[
                    (Mode::System, zh::PROXY_SYSTEM),
                    (Mode::Direct, zh::PROXY_DIRECT),
                    (Mode::Manual(ProxyProtocol::Http), zh::PROXY_HTTP),
                    (Mode::Manual(ProxyProtocol::Socks5), zh::PROXY_SOCKS),
                ],
            )
            .aria_label(zh::CONNECTION_MODE);
        });
        if let Mode::Manual(_) = self.mode {
            ui.row().w_fill().gap(12).children(|ui| {
                ui.column().w_fill().gap(4).children(|ui| {
                    ui.text(zh::PROXY_SERVER).text_sm().muted();
                    ui.text_input(&mut self.host)
                        .aria_label(zh::PROXY_SERVER)
                        .placeholder("proxy.example")
                        .w_fill();
                });
                ui.column().w(96).gap(4).children(|ui| {
                    ui.text(zh::PROXY_PORT).text_sm().muted();
                    ui.text_input(&mut self.port)
                        .aria_label(zh::PROXY_PORT)
                        .placeholder("1080")
                        .w_fill();
                });
            });
            if self.value().is_none() {
                let danger = ui.theme().danger;
                ui.text(zh::INVALID_PROXY).text_sm().text_color(danger);
            }
        }
    }
}
