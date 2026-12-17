use super::{Artwork, Palette, action, proxy::ProxyEditor, rule, send_buffer::SendBuffer};
use crate::{
    account::{Account, Endpoint, MailSocket},
    diagnostics::{self, Phase},
    outbox::{Error, Result, Store},
    platform::vault,
};
use cpui::{FileDialog, IconName, Ui};
use std::{
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver},
    },
    thread,
    time::Duration,
};
use zeroize::Zeroizing;

const PROVIDERS: [(&str, &str); 9] = [
    ("QQ 邮箱", "qq.com"),
    ("网易 163", "163.com"),
    ("网易 126", "126.com"),
    ("网易 yeah", "yeah.net"),
    ("阿里邮箱", "aliyun.com"),
    ("腾讯企业邮", ""),
    ("iCloud", "icloud.com"),
    ("Fastmail", "fastmail.com"),
    ("Gmail", "gmail.com"),
];

#[derive(PartialEq, Clone, Copy)]
enum Stage {
    Welcome,
    Setup,
    Testing,
    Results,
}

type Report = (Result<Option<usize>>, Result<Option<usize>>);

// Cancellation may race a blocking connect. Register each socket before authenticating.
#[derive(Default)]
struct ProbeState {
    cancelled: bool,
    active: Option<MailSocket>,
}

struct ConnectionTest {
    reports: Receiver<Report>,
    state: Arc<Mutex<ProbeState>>,
}

impl ConnectionTest {
    fn start(account: Account, secret: Zeroizing<String>, root: std::path::PathBuf) -> Self {
        let (tx, reports) = mpsc::channel();
        let state = Arc::new(Mutex::new(ProbeState::default()));
        let probe = Arc::clone(&state);
        thread::spawn(move || {
            let open = |endpoint: &Endpoint| -> Result<MailSocket> {
                if probe.lock().unwrap().cancelled {
                    return Err(Error::Conflict);
                }
                let socket = endpoint.connect()?;
                let mut state = probe.lock().unwrap();
                if state.cancelled {
                    return Err(Error::Conflict);
                }
                state.active = Some(socket.clone());
                Ok(socket)
            };
            let incoming = &account.incoming;
            let receive = open(incoming).and_then(|socket| {
                if account.pop {
                    crate::pop::probe(incoming, &secret, socket).map(Some)
                } else {
                    let mut session = incoming.imap_socket(&secret, socket)?;
                    let _ = session.logout();
                    Ok(None)
                }
            });
            probe.lock().unwrap().active = None;
            let send = open(&account.outgoing).and_then(|socket| {
                let (mut smtp, limit) = account.outgoing.smtp_socket(&secret, socket)?;
                let _ = smtp.command("QUIT");
                Ok(limit)
            });
            if !probe.lock().unwrap().cancelled {
                let phase = if account.pop {
                    Phase::PopTest
                } else {
                    Phase::ImapTest
                };
                for (phase, result) in [(phase, receive), (Phase::SmtpTest, send)] {
                    if let Err(error) = result {
                        diagnostics::record(&root, &account.id, phase, error, None);
                    }
                }
                let _ = tx.send((receive, send));
            }
        });
        Self { reports, state }
    }
}

impl Drop for ConnectionTest {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap();
        state.cancelled = true;
        if let Some(socket) = state.active.take() {
            socket.stop();
        }
    }
}

pub struct Wizard {
    profile: Account,
    password: Zeroizing<String>,
    remember: bool,
    existing: bool,
    stage: Stage,
    ports: [String; 2],
    buffer: SendBuffer,
    order: String,
    manual: bool,
    enterprise: bool,
    proxy: ProxyEditor,
    results: Option<Report>,
    testing: Option<ConnectionTest>,
    details: bool,
    error: Option<Error>,
}

pub enum Outcome {
    Close,
    Ready(String, Zeroizing<String>),
}

fn field(ui: &mut Ui<'_>, label: &str, value: &mut String) {
    ui.column().w_fill().gap(4).children(|ui| {
        ui.text(label).muted().text_sm();
        ui.text_input(value).aria_label(label).w_fill();
    });
}

fn server(ui: &mut Ui<'_>, name: &str, endpoint: &mut Endpoint, port: &mut String) {
    ui.column().w_fill().gap(5).children(|ui| {
        ui.text(name).font_semibold();
        ui.row().w_fill().gap(8).children(|ui| {
            ui.text_input(&mut endpoint.host)
                .aria_label(format!("{name} 主机"))
                .placeholder("服务器地址")
                .w_fill();
            ui.text_input(port).aria_label(format!("{name} 端口")).w(76);
        });
        ui.row().w_fill().gap(8).children(|ui| {
            ui.text_input(&mut endpoint.user)
                .aria_label(format!("{name} 用户名"))
                .placeholder("登录用户名")
                .w_fill();
            if ui
                .segmented(&mut endpoint.starttls)
                .small()
                .children(|tabs| {
                    tabs.item(false, "TLS");
                    tabs.item(true, "STARTTLS");
                })
            {
                *port = match (name, endpoint.starttls) {
                    ("POP3", true) => "110",
                    ("POP3", false) => "995",
                    ("SMTP", true) => "587",
                    ("SMTP", false) => "465",
                    (_, true) => "143",
                    _ => "993",
                }
                .into();
            }
        });
    });
}

fn provider(ui: &mut Ui<'_>, name: &str, index: usize) -> bool {
    use cpui::{Color, Key, Sizing, accesskit::Role};
    let theme = ui.theme();
    let initials = ["Q", "163", "126", "Y", "A", "企", "☁", "F", "G"];
    let colors = [
        0x1964a7, 0xb82d36, 0xb63d34, 0xb7333e, 0xa34f0b, 0x246696, 0x1d6998, 0x196893, 0xb6392d,
    ];
    let palette = Palette::for_theme(theme);
    ui.stack().w_fill().h(62).children(|ui| {
        let hit = ui
            .canvas(Sizing::Grow(1.), Sizing::Grow(1.))
            .aria_role(Role::Button)
            .aria_label(name)
            .keys(&[Key::Enter, Key::Space])
            .paint(|_| {});
        let progress = ui.animate_with(
            "hover",
            if hit.hovered() { 1. } else { 0. },
            super::transition(),
        );
        let color = if theme.is_dark() {
            palette.accent
        } else {
            Color::hex(colors[index])
        };
        ui.column()
            .fill()
            .rounded(9)
            .border(
                1,
                if hit.focused() {
                    palette.accent
                } else {
                    theme.border
                },
            )
            .bg(theme.surface.mix(palette.tint, progress))
            .center()
            .gap(3)
            .children(|ui| {
                ui.text(initials[index])
                    .text_size(17)
                    .font_bold()
                    .text_color(color);
                ui.text(name).text_size(13.5);
            });
        hit.clicked() || ui.key_pressed_on(&hit, Key::Enter) || ui.key_pressed_on(&hit, Key::Space)
    })
}

impl Wizard {
    pub fn new(existing: Option<&Account>) -> Self {
        let profile = existing.cloned().unwrap_or_else(|| Account::preset(""));
        let password = profile
            .vault
            .as_deref()
            .and_then(vault::read)
            .unwrap_or_default();
        Self {
            password,
            existing: existing.is_some(),
            remember: existing.is_none() || profile.vault.is_some(),
            stage: if existing.is_some() {
                Stage::Setup
            } else {
                Stage::Welcome
            },
            order: profile.position.to_string(),
            ports: [
                profile.incoming.port.to_string(),
                profile.outgoing.port.to_string(),
            ],
            buffer: SendBuffer::new(profile.undo),
            manual: existing.is_some(),
            enterprise: false,
            proxy: ProxyEditor::new(&profile.incoming.proxy),
            profile,
            testing: None,
            results: None,
            error: None,
            details: false,
        }
    }

    fn configure(&mut self, manual: bool) {
        let email = self.profile.email.trim();
        if email.parse::<lettre::Address>().is_err() && !manual {
            self.error = Some(Error::Invalid);
            return;
        }
        self.profile = Account::preset(email);
        if self.enterprise {
            self.profile.incoming.host = "imap.exmail.qq.com".into();
            self.profile.outgoing.host = "smtp.exmail.qq.com".into();
        }
        self.error = if matches!(
            self.profile.label.as_str(),
            "outlook.com" | "hotmail.com" | "live.com"
        ) {
            Some(Error::OAuth)
        } else {
            None
        };
        self.ports = [
            self.profile.incoming.port.to_string(),
            self.profile.outgoing.port.to_string(),
        ];
        self.manual = manual || self.profile.incoming.host.is_empty();
        self.stage = Stage::Setup;
    }

    fn test(&mut self, store: &Store) -> Result<()> {
        let profile = &mut self.profile;
        if profile.email.parse::<lettre::Address>().is_err()
            || self.password.is_empty()
            || self.password.contains(['\r', '\n', '\0'])
        {
            return Err(Error::Invalid);
        }
        if profile.label.trim().is_empty() {
            profile.label = profile.email.clone();
        }
        let proxy = self.proxy.value().ok_or(Error::Proxy)?;
        for (endpoint, port) in [
            (&mut profile.incoming, &self.ports[0]),
            (&mut profile.outgoing, &self.ports[1]),
        ] {
            endpoint.port = port
                .parse::<u16>()
                .ok()
                .filter(|n| *n != 0)
                .ok_or(Error::Invalid)?;
            if endpoint.user.trim().is_empty() {
                endpoint.user = profile.email.clone();
            }
            if endpoint.user.contains(['\r', '\n', '\0']) {
                return Err(Error::Invalid);
            }
            endpoint.proxy.clone_from(&proxy);
        }
        profile.undo = self.buffer.value().ok_or(Error::Invalid)?;
        profile.position = self.order.parse().map_err(|_| Error::Invalid)?;
        self.testing = Some(ConnectionTest::start(
            profile.clone(),
            self.password.clone(),
            store.root().to_owned(),
        ));
        self.stage = Stage::Testing;
        self.results = None;
        self.error = None;
        Ok(())
    }

    fn setup(&mut self, ui: &mut Ui<'_>) {
        let profile = &mut self.profile;
        ui.text(if self.manual {
            "手动配置"
        } else {
            "连接邮箱"
        })
        .text_size(23)
        .font_semibold();
        if self.existing {
            ui.text(&profile.email).font_semibold();
        } else if self.manual {
            field(ui, "邮箱地址", &mut profile.email);
        } else {
            ui.text(&profile.email);
        }
        field(ui, "账户短名", &mut profile.label);
        ui.text("账户识别色").muted().text_sm();
        ui.segmented(&mut profile.color)
            .small()
            .w_fill()
            .children(|tabs| {
                tabs.item(None, "自动");
                tabs.item(Some(0), "绿色");
                tabs.item(Some(1), "蓝色");
                tabs.item(Some(2), "橙色");
            });
        ui.text("授权码或应用专用密码").muted().text_sm();
        ui.text_input(&mut self.password)
            .password()
            .aria_label("授权码或应用专用密码")
            .w_fill();
        if self.manual {
            if !self.existing
                && ui.segmented(&mut profile.pop).small().children(|s| {
                    s.item(false, "IMAP");
                    s.item(true, "POP3");
                })
            {
                profile.incoming.starttls = false;
                self.ports[0] = if profile.pop { "995" } else { "993" }.into();
                profile.incoming.host = if profile.pop {
                    profile.incoming.host.replacen("imap.", "pop.", 1)
                } else {
                    profile.incoming.host.replacen("pop.", "imap.", 1)
                };
            }
            server(
                ui,
                if profile.pop { "POP3" } else { "IMAP" },
                &mut profile.incoming,
                &mut self.ports[0],
            );
            server(ui, "SMTP", &mut profile.outgoing, &mut self.ports[1]);
        } else {
            ui.text("请先在邮箱网页端开启 IMAP 和 SMTP 服务，再生成授权码或应用专用密码。")
                .muted();
            if ui.button("手动配置").ghost().clicked() {
                self.manual = true;
            }
        }
        ui.checkbox(&mut self.remember, "保存到 Windows 凭据管理器");
        if !self.remember {
            ui.text("仅本次使用，下次启动需要重新输入。")
                .muted()
                .text_sm();
        }
        rule(ui);
        ui.text(crate::zh::NETWORK_PROXY).font_semibold();
        self.proxy.show(ui);
        field(ui, "账户排序（数字小的在前）", &mut self.order);
        field(ui, "发件显示名", &mut profile.display);
        field(ui, "签名", &mut profile.signature);
        ui.checkbox(&mut profile.sign_new, "新邮件自动附加签名");
        ui.checkbox(&mut profile.sign_reply, "回复和转发自动附加签名");
        ui.checkbox(&mut profile.primary, "设为默认发件账户");
        ui.checkbox(&mut profile.notify, "接收新邮件通知");
        if profile.notify {
            ui.checkbox(&mut profile.preview, "在通知中预览发件人和主题");
        }
        ui.text("自动收取").muted();
        ui.segmented(&mut profile.interval).small().children(|s| {
            s.item(0, if profile.pop { "5 分钟" } else { "即时" });
            s.item(1, "1 分钟");
            if !profile.pop {
                s.item(5, "5 分钟");
            }
            s.item(15, "15 分钟");
            s.item(30, "30 分钟");
            s.item(u32::MAX, "仅手动");
        });
        ui.checkbox(&mut profile.auto_sent, "服务器自动保存已发送副本");
        if !profile.auto_sent {
            field(ui, "已发送文件夹", &mut profile.sent);
        }
        self.buffer.show(ui);
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, art: &Artwork, store: &Store) -> Option<Outcome> {
        if let Some(test) = &self.testing {
            match test.reports.try_recv() {
                Ok(report) => {
                    self.results = Some(report);
                    self.stage = Stage::Results;
                    self.testing = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.request_repaint_after(Duration::from_millis(100))
                }
                Err(_) => {
                    self.testing = None;
                    self.stage = Stage::Setup;
                    self.error = Some(Error::Network);
                }
            }
        }
        let mut outcome = None;
        let (w, h) = ui.window_size();
        let theme = ui.theme();
        let palette = Palette::for_theme(theme);
        let height = match self.stage {
            Stage::Welcome => 482.,
            Stage::Setup => 710.,
            _ => 452.,
        };
        ui.column().fill().bg(palette.side).children(|ui| {
            ui.row()
                .w_fill()
                .h(42)
                .px(10)
                .drag_window()
                .items_center()
                .children(|ui| {
                    ui.spacer();
                    if action(ui, IconName::Minus, "最小化") {
                        ui.minimize_window();
                    }
                    if action(ui, IconName::Close, "关闭") {
                        ui.request_close();
                    }
                });
            ui.column().fill().pb(28).center().children(|ui| {
                ui.column()
                    .w((w - 40.).min(600.))
                    .h((h - 80.).min(height))
                    .rounded(13)
                    .bg(theme.surface)
                    .bordered()
                    .shadow_lg()
                    .children(|ui| {
                        ui.row()
                            .w_fill()
                            .px(26)
                            .pt(18)
                            .items_center()
                            .gap(9)
                            .children(|ui| {
                                ui.image(&art.logo).size(26, 26);
                                ui.text("Posta").text_size(19).font_semibold();
                                ui.spacer();
                                if self.stage != Stage::Welcome {
                                    ui.text(if self.stage == Stage::Setup {
                                        "1 / 2"
                                    } else {
                                        "2 / 2"
                                    })
                                    .muted();
                                }
                            });
                        ui.key(self.stage as u8, |ui| {
                            ui.scroll().fill().px(26).pt(16).pb(14).gap(10).children(
                                |ui| match self.stage {
                                    Stage::Welcome => {
                                        ui.text("添加邮箱").text_size(24).font_semibold();
                                        ui.text("选择你的邮箱服务商，或直接输入邮箱地址。").muted();
                                        ui.text("邮箱地址").font_semibold();
                                        ui.text_input(&mut self.profile.email)
                                            .aria_label("邮箱地址")
                                            .placeholder("name@example.com")
                                            .w_fill();
                                        let columns = if w < 560. { 2 } else { 3 };
                                        for (row_index, row) in
                                            PROVIDERS.chunks(columns).enumerate()
                                        {
                                            ui.row().w_fill().gap(8).children(|ui| {
                                                for (col, &(name, domain)) in row.iter().enumerate()
                                                {
                                                    let index = row_index * columns + col;
                                                    if ui.key(index, |ui| provider(ui, name, index))
                                                    {
                                                        self.enterprise = domain.is_empty();
                                                        let input = &self.profile.email;
                                                        let local = input
                                                            .split('@')
                                                            .next()
                                                            .unwrap_or_default()
                                                            .to_owned();
                                                        if self.enterprise {
                                                            self.configure(true);
                                                        } else {
                                                            self.profile.email =
                                                                format!("{local}@{domain}");
                                                            if !local.is_empty() {
                                                                self.configure(false);
                                                            }
                                                        }
                                                    }
                                                }
                                            });
                                        }
                                    }
                                    Stage::Setup => self.setup(ui),
                                    Stage::Testing => {
                                        ui.text("正在测试连接").text_size(23).font_semibold();
                                        ui.text("正在验证收信和发信身份，仅测试连接与认证。")
                                            .muted();
                                        ui.text(&self.profile.email);
                                    }
                                    Stage::Results => {
                                        if let Some((receive, send)) = self.results {
                                            ui.text(if receive.is_err() {
                                                "收信连接失败"
                                            } else if send.is_err() {
                                                "收信已连接"
                                            } else {
                                                "邮箱已就绪"
                                            })
                                            .text_size(23)
                                            .font_semibold();
                                            for (name, endpoint, result) in [
                                                (
                                                    if self.profile.pop {
                                                        "收信 · POP3"
                                                    } else {
                                                        "收信 · IMAP"
                                                    },
                                                    &self.profile.incoming,
                                                    receive.map(|_| ()),
                                                ),
                                                (
                                                    "发信 · SMTP",
                                                    &self.profile.outgoing,
                                                    send.map(|_| ()),
                                                ),
                                            ] {
                                                ui.text(name).font_semibold();
                                                ui.text(
                                                    result
                                                        .err()
                                                        .map(Error::message)
                                                        .unwrap_or("加密连接与认证通过"),
                                                );
                                                if self.details {
                                                    ui.text(format!(
                                                        "{} · {} · {:?}",
                                                        endpoint.host, endpoint.port, result
                                                    ))
                                                    .text_sm()
                                                    .muted();
                                                }
                                            }
                                            if ui.button("脱敏技术详情").ghost().clicked() {
                                                self.details = !self.details;
                                            }
                                            if let Ok(Some(count)) = receive {
                                                ui.text(format!(
                                                    "服务器待取 {count} 封 · 保留服务器副本"
                                                ))
                                                .font_semibold();
                                                ui.text(
                                                    "POP3 将完整下载邮件，整理和删除仅在本机生效。",
                                                )
                                                .muted();
                                            } else if receive.is_ok() {
                                                ui.text("同步范围").muted();
                                                ui.segmented(&mut self.profile.days)
                                                    .small()
                                                    .children(|s| {
                                                        s.item(30, "近 30 天");
                                                        s.item(90, "近 90 天");
                                                        s.item(365, "近 1 年");
                                                        s.item(0, "全部");
                                                    });
                                            }
                                            if receive.is_ok() && send.is_err() {
                                                ui.text(
                                                    "可先保存收信，之后从账户设置补全发信配置。",
                                                )
                                                .muted();
                                            }
                                        }
                                    }
                                },
                            );
                        });
                        if let Some(error) = self.error {
                            ui.text(error.message()).text_sm();
                        }
                        rule(ui);
                        ui.row()
                            .w_fill()
                            .px(18)
                            .h(58)
                            .gap(8)
                            .items_center()
                            .children(|ui| match self.stage {
                                Stage::Welcome => {
                                    if let Ok(accounts) = Account::load(store)
                                        && !accounts.is_empty()
                                        && ui.button("取消").ghost().clicked()
                                    {
                                        outcome = Some(Outcome::Close);
                                    }
                                    if ui.button("打开本地邮件").ghost().clicked() {
                                        ui.show_file_dialog(
                                            "eml",
                                            FileDialog::open_file().filter("EML", &["eml"]),
                                        );
                                    }
                                    ui.spacer();
                                    if ui.button("手动配置").outline().clicked() {
                                        self.configure(true);
                                    }
                                    if ui.button("继续").primary().clicked() {
                                        self.configure(false);
                                    }
                                }
                                Stage::Setup => {
                                    ui.spacer();
                                    if ui
                                        .button(if self.existing { "取消" } else { "上一步" })
                                        .clicked()
                                    {
                                        if self.existing {
                                            outcome = Some(Outcome::Close);
                                        } else {
                                            self.stage = Stage::Welcome;
                                            self.error = None;
                                            self.enterprise = false;
                                        }
                                    }
                                    if ui
                                        .button("测试连接")
                                        .primary()
                                        .disabled(self.proxy.value().is_none())
                                        .clicked()
                                    {
                                        self.error = self.test(store).err();
                                    }
                                }
                                Stage::Testing => {
                                    ui.spacer();
                                    if ui.button("取消测试").clicked() {
                                        self.testing = None;
                                        self.stage = Stage::Setup;
                                    }
                                }
                                Stage::Results => {
                                    ui.spacer();
                                    if ui.button("返回修改").clicked() {
                                        self.stage = Stage::Setup;
                                        self.error = None;
                                    }
                                    if let Some((Ok(_), send)) = self.results {
                                        let session = self.error == Some(Error::Vault);
                                        if ui
                                            .button(if session {
                                                "仅本次使用"
                                            } else if send.is_ok() {
                                                "保存并同步"
                                            } else {
                                                "仅保存收信"
                                            })
                                            .primary()
                                            .clicked()
                                        {
                                            self.profile.can_send = send.is_ok();
                                            self.profile.size = send.ok().flatten();
                                            match self.profile.save(
                                                store,
                                                &self.password,
                                                self.remember && !session,
                                            ) {
                                                Ok(()) => {
                                                    outcome = Some(Outcome::Ready(
                                                        self.profile.id.clone(),
                                                        self.password.clone(),
                                                    ))
                                                }
                                                Err(e) => self.error = Some(e),
                                            }
                                        }
                                    }
                                }
                            });
                    });
            });
        });
        outcome
    }
}
