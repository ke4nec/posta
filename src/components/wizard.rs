use super::{Palette, logo, proxy::ProxyEditor, rule, send_buffer::SendBuffer, window_controls};
use crate::{
    account::{Account, Endpoint, MailPreset, MailSocket},
    diagnostics::{self, Phase},
    outbox::{Error, Result, Store},
    platform::vault,
    zh,
};
use cpui::{FileDialog, IconName, Key, Ui};
use std::{
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver},
    },
    thread,
    time::Duration,
};

const PROVIDERS: [(&str, &str); 8] = [
    ("QQ 邮箱", "qq.com"),
    ("网易 163", "163.com"),
    ("网易 126", "126.com"),
    ("网易 yeah", "yeah.net"),
    ("阿里邮箱", "aliyun.com"),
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
    received: Option<Result<Option<usize>>>,
}

struct ConnectionTest {
    reports: Receiver<Report>,
    state: Arc<Mutex<ProbeState>>,
}

impl ConnectionTest {
    fn start(account: Account, passwords: vault::Passwords, root: std::path::PathBuf) -> Self {
        let (tx, reports) = mpsc::channel();
        let state = Arc::new(Mutex::new(ProbeState::default()));
        let probe = Arc::clone(&state);
        thread::spawn(move || {
            let open = |endpoint: &Endpoint| -> Result<MailSocket> {
                if probe.lock().unwrap().cancelled {
                    return Err(Error::Conflict);
                }
                let socket = endpoint.connect(&account.id)?;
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
                    crate::pop::probe(incoming, &passwords.incoming, socket).map(Some)
                } else {
                    let mut session = incoming.imap_socket(&passwords.incoming, socket)?;
                    let _ = session.logout();
                    Ok(None)
                }
            });
            {
                let mut state = probe.lock().unwrap();
                state.active = None;
                state.received = Some(receive);
            }
            let send = open(&account.outgoing).and_then(|socket| {
                let (mut smtp, limit) = account.outgoing.smtp_socket(passwords.smtp(), socket)?;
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

#[derive(PartialEq, Eq)]
enum Origin {
    New,
    Existing,
    FromPop,
}

pub struct Wizard {
    first_run: bool,
    pub pending_mailto: Option<crate::platform::Mailto>,
    invalid_field: Option<AddressField>,
    focus_invalid: bool,
    domain_menu_open: bool,
    profile: Account,
    username: String,
    domain: String,
    domains: Vec<String>,
    passwords: vault::Passwords,
    remember: bool,
    origin: Origin,
    stage: Stage,
    ports: [String; 2],
    buffer: SendBuffer,
    custom_login: [bool; 2],
    custom_label: bool,
    custom_auto_sent: bool,
    order: String,
    manual: bool,
    proxy: ProxyEditor,
    results: Option<Report>,
    testing: Option<ConnectionTest>,
    details: bool,
    error: Option<Error>,
}

#[derive(Clone, Copy, PartialEq)]
enum AddressField {
    Username,
    Domain,
}

pub enum Outcome {
    Skip,
    Close,
    Ready(String, vault::Passwords),
}

fn field(ui: &mut Ui<'_>, label: &str, value: &mut String) -> bool {
    ui.column().w_fill().gap(4).children(|ui| {
        ui.text(label).muted().text_sm();
        ui.text_input(value).aria_label(label).w_fill().changed()
    })
}

fn address_hint(email: &str) -> Option<Error> {
    let (_, domain) = email.rsplit_once('@')?;
    ["outlook.com", "hotmail.com", "live.com"]
        .iter()
        .any(|name| name.eq_ignore_ascii_case(domain))
        .then_some(Error::OAuth)
}

fn sync_security_port(port: &mut String, starttls: bool, (tls, upgrade): (u16, u16)) {
    let trimmed = port.trim();
    if trimmed.is_empty() || trimmed == tls.to_string() || trimmed == upgrade.to_string() {
        *port = if starttls { upgrade } else { tls }.to_string();
    }
}

fn server(
    ui: &mut Ui<'_>,
    title: &str,
    endpoint: &mut Endpoint,
    port: &mut String,
    custom_login: &mut bool,
    (tls, upgrade): (u16, u16),
) {
    ui.text(title).font_semibold();
    ui.row().w_fill().gap(10).children(|ui| {
        ui.column().w_fill().gap(4).children(|ui| {
            ui.text(crate::i18n::label!("server-name"))
                .muted()
                .text_sm();
            ui.text_input(&mut endpoint.host)
                .aria_label(format!("{title} · {}", crate::i18n::label!("server-name")))
                .w_fill();
        });
        ui.column().w(84).gap(4).children(|ui| {
            ui.text(crate::i18n::label!("server-port"))
                .muted()
                .text_sm();
            ui.text_input(port)
                .aria_label(format!("{title} · {}", crate::i18n::label!("server-port")))
                .w_fill();
        });
    });
    ui.row().w_fill().gap(10).children(|ui| {
        ui.column().w(204).gap(4).children(|ui| {
            ui.text(crate::i18n::label!("server-security"))
                .muted()
                .text_sm();
            if ui
                .select(
                    &mut endpoint.starttls,
                    &[
                        (false, crate::i18n::label!("implicit-tls")),
                        (true, crate::i18n::label!("require-starttls")),
                    ],
                )
                .aria_label(format!(
                    "{title} · {}",
                    crate::i18n::label!("server-security")
                ))
                .w_fill()
                .changed()
            {
                sync_security_port(port, endpoint.starttls, (tls, upgrade));
            }
        });
        ui.column().w_fill().gap(4).children(|ui| {
            ui.text(crate::i18n::label!("server-login"))
                .muted()
                .text_sm();
            if ui
                .text_input(&mut endpoint.user)
                .aria_label(format!("{title} · {}", crate::i18n::label!("server-login")))
                .placeholder(crate::i18n::label!("account-email"))
                .w_fill()
                .changed()
            {
                *custom_login = !endpoint.user.trim().is_empty();
            }
        });
    });
}

fn connection_row(
    ui: &mut Ui<'_>,
    icon: IconName,
    name: &str,
    result: Option<Result<()>>,
    waiting: bool,
    outgoing: bool,
) {
    let palette = Palette::for_theme(ui.theme());
    let (label, color, description) = match result {
        Some(Ok(())) => (
            crate::i18n::label!("connected"),
            palette.success,
            if outgoing {
                crate::i18n::label!("smtp-verified")
            } else {
                crate::i18n::label!("receive-verified")
            },
        ),
        Some(Err(Error::Uidl)) => (
            crate::i18n::label!("uidl-short"),
            palette.warning,
            crate::i18n::label!("uidl-reason"),
        ),
        Some(Err(error)) => (
            if outgoing {
                crate::i18n::label!("smtp-pending")
            } else {
                crate::i18n::label!("connection-failed")
            },
            palette.danger,
            error.message(),
        ),
        None if waiting => (
            crate::i18n::label!("waiting-to-test"),
            ui.theme().muted_foreground,
            "",
        ),
        None => (
            crate::i18n::label!("testing-connection"),
            palette.accent,
            if outgoing {
                crate::i18n::label!("checking-smtp")
            } else {
                crate::i18n::label!("checking-receive")
            },
        ),
    };
    ui.column().w_fill().gap(4).py(4).children(|ui| {
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.icon(icon).size(16);
            ui.text(name).font_semibold();
            ui.spacer();
            ui.text(label).font_semibold().text_color(color);
        });
        if !description.is_empty() {
            ui.text(description).text_sm().muted().w_fill();
        }
    });
}

fn normalize_domain(value: &str) -> String {
    value
        .trim()
        .trim_start_matches('@')
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

fn split_email(email: &str) -> (String, String) {
    match email.trim().rsplit_once('@') {
        Some((username, domain)) => (username.to_owned(), normalize_domain(domain)),
        None => (email.trim().to_owned(), String::new()),
    }
}

fn compose_address(username: &str, domain: &str) -> String {
    let username = username.trim();
    let domain = normalize_domain(domain);
    if domain.is_empty() {
        username.to_owned()
    } else {
        format!("{username}@{domain}")
    }
}

fn domain_field(
    ui: &mut Ui<'_>,
    domain: &mut String,
    domains: &[String],
    focus: bool,
    menu_open: &mut bool,
) -> (bool, bool) {
    let mut changed = false;
    let mut submitted = false;
    let mut chosen = None;
    ui.row().w(196.).gap(0).items_center().children(|ui| {
        let input = ui
            .text_input(domain)
            .aria_label(crate::i18n::label!("account-domain"))
            .placeholder(crate::i18n::label!("choose-domain"))
            .w_fill()
            .response();
        if focus {
            ui.focus(&input);
        }
        changed = input.changed();
        submitted = input.submitted();
        if input.pasted() || input.lost_focus() || submitted {
            *domain = normalize_domain(domain);
        }
        let trigger = ui
            .button(crate::i18n::label!("choose-domain"))
            .ghost()
            .icon(IconName::ChevronDown)
            .icon_only()
            .tooltip(crate::i18n::label!("choose-domain"))
            .response();
        let was_open = *menu_open;
        *menu_open = ui
            .dropdown_menu(&trigger)
            .align(cpui::Align::End)
            .children(|ui| {
                for option in domains {
                    if ui.menu_item(option).clicked() {
                        chosen = Some(option.clone());
                    }
                }
            })
            .is_some();
        if was_open && !*menu_open && ui.take_key(Key::Escape) {
            ui.focus(&trigger);
        }
    });
    if let Some(choice) = chosen
        && *domain != choice
    {
        *domain = choice;
        changed = true;
    }
    (changed, submitted)
}

impl Wizard {
    pub fn edits_account(&self, id: &str) -> bool {
        self.origin == Origin::Existing && self.profile.id == id
    }

    pub fn first_run() -> Self {
        Self {
            first_run: true,
            ..Self::new(None)
        }
    }

    pub fn new(existing: Option<&Account>) -> Self {
        let profile = existing.cloned().unwrap_or_else(|| Account::preset(""));
        let (username, domain) = split_email(&profile.email);
        let mut domains: Vec<String> = PROVIDERS
            .iter()
            .map(|&(_, domain)| domain.to_owned())
            .collect();
        if !domain.is_empty() && !domains.iter().any(|d| d.eq_ignore_ascii_case(&domain)) {
            domains.push(domain.clone());
        }
        let passwords = profile
            .vault
            .as_deref()
            .and_then(vault::read)
            .unwrap_or_default();
        Self {
            first_run: false,
            pending_mailto: None,
            invalid_field: None,
            focus_invalid: false,
            domain_menu_open: false,
            username,
            domain,
            domains,
            passwords,
            origin: if existing.is_some() {
                Origin::Existing
            } else {
                Origin::New
            },
            remember: existing.is_none() || profile.vault.is_some(),
            stage: if existing.is_some() {
                Stage::Setup
            } else {
                Stage::Welcome
            },
            order: profile.position.to_string(),
            custom_login: [false; 2],
            custom_label: false,
            custom_auto_sent: false,
            ports: [
                profile.incoming.port.to_string(),
                profile.outgoing.port.to_string(),
            ],
            buffer: SendBuffer::new(profile.undo),
            manual: existing.is_some(),
            proxy: ProxyEditor::new(&profile.incoming.proxy),
            profile,
            testing: None,
            results: None,
            error: None,
            details: false,
        }
    }

    pub fn imap_from_pop(account: &Account) -> Self {
        let mut wizard = Self::new(Some(account));
        wizard.switch_to_imap();
        wizard
    }

    fn switch_to_imap(&mut self) {
        if self.origin == Origin::Existing {
            // UIDLs, downloaded mail, drafts and pending sends belong to the POP account ID.
            self.profile.id = uuid::Uuid::new_v4().to_string();
            self.profile.vault = None;
            self.profile.primary = false;
            self.profile.paused = false;
            self.profile.label.push_str(" · IMAP");
            self.origin = Origin::FromPop;
        }
        self.set_protocol(false);
        self.manual = true;
        self.stage = Stage::Setup;
        self.results = None;
        self.details = false;
        self.error = None;
    }

    fn set_protocol(&mut self, pop: bool) {
        self.profile.pop = pop;
        let endpoint = &mut self.profile.incoming;
        endpoint.starttls = false;
        endpoint.port = if pop { 995 } else { 993 };
        self.ports[0] = endpoint.port.to_string();
        let host = endpoint.host.trim().to_ascii_lowercase();
        endpoint.host = if pop {
            if let Some(domain) = host.strip_prefix("imap.") {
                format!("pop.{domain}")
            } else if host.split('.').any(|label| label == "imap") {
                String::new()
            } else {
                host
            }
        } else if let Some(domain) = host
            .strip_prefix("pop.")
            .or_else(|| host.strip_prefix("pop3."))
        {
            format!("imap.{domain}")
        } else if host.split('.').any(|label| matches!(label, "pop" | "pop3")) {
            String::new()
        } else {
            host
        };
    }

    fn remember_domain(&mut self, domain: &str) {
        if !domain.is_empty() && !self.domains.iter().any(|d| d.eq_ignore_ascii_case(domain)) {
            self.domains.push(domain.to_owned());
        }
    }

    fn sync_address_parts(&mut self) {
        let (username, domain) = split_email(&self.profile.email);
        self.username = username;
        self.domain = domain.clone();
        if self.profile.email.parse::<lettre::Address>().is_ok() {
            self.remember_domain(&domain);
        }
    }

    fn address_inputs(&mut self, ui: &mut Ui<'_>) -> (bool, bool) {
        let mut changed = false;
        let mut submitted = false;
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            let username = ui
                .text_input(&mut self.username)
                .aria_label(crate::i18n::label!("account-username"))
                .placeholder("name")
                .w_fill()
                .response();
            if self.focus_invalid && self.invalid_field == Some(AddressField::Username) {
                ui.focus(&username);
            }
            changed = username.changed();
            // Wait for a complete edit so typing the first domain character
            // doesn't move the rest of the address into the local part.
            if (username.pasted() || username.lost_focus() || username.submitted())
                && self.username.trim().parse::<lettre::Address>().is_ok()
            {
                (self.username, self.domain) = split_email(&self.username);
                changed = true;
            }
            ui.text("@").muted().font_semibold();
            let (domain_changed, domain_submitted) = domain_field(
                ui,
                &mut self.domain,
                &self.domains,
                self.focus_invalid && self.invalid_field == Some(AddressField::Domain),
                &mut self.domain_menu_open,
            );
            self.focus_invalid = false;
            changed |= domain_changed;
            submitted = (username.submitted() || domain_submitted) && ui.input().preedit.is_empty();
        });
        (changed, submitted)
    }

    fn welcome(&mut self, ui: &mut Ui<'_>) {
        ui.text(crate::i18n::label!("add-mailbox"))
            .text_size(24)
            .font_semibold();
        ui.text(crate::i18n::label!("welcome-hint")).muted();
        ui.text(crate::i18n::label!("account-email"))
            .font_semibold();
        let (changed, submitted) = self.address_inputs(ui);
        if changed {
            self.error = None;
            self.invalid_field = None;
        }
        if submitted {
            self.welcome_continue(false);
        }
        if let Some(field) = self.invalid_field {
            ui.text(match field {
                AddressField::Username => crate::i18n::label!("invalid-username"),
                AddressField::Domain => crate::i18n::label!("invalid-domain"),
            })
            .text_sm();
        }
    }

    fn welcome_continue(&mut self, manual: bool) {
        let email = compose_address(&self.username, &self.domain);
        if !manual && email.parse::<lettre::Address>().is_err() {
            self.focus_invalid = true;
            self.invalid_field = Some(
                if format!("{}@example.org", self.username.trim())
                    .parse::<lettre::Address>()
                    .is_err()
                {
                    AddressField::Username
                } else {
                    AddressField::Domain
                },
            );
            return;
        }
        self.invalid_field = None;
        self.profile = Account::preset(&email);
        self.sync_address_parts();
        self.custom_login = [false; 2];
        self.custom_label = false;
        self.custom_auto_sent = false;
        self.error = address_hint(&self.profile.email);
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
            || profile.incoming.host.trim().is_empty()
            || !self.passwords.valid()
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
            self.passwords.clone(),
            store.root().to_owned(),
        ));
        self.stage = Stage::Testing;
        self.details = false;
        self.results = None;
        self.error = None;
        Ok(())
    }

    fn address_field(&mut self, ui: &mut Ui<'_>) {
        let mut changed = false;
        ui.column().w_fill().gap(4).children(|ui| {
            ui.text(crate::i18n::label!("account-email"))
                .muted()
                .text_sm();
            (changed, _) = self.address_inputs(ui);
        });
        if changed {
            self.address_changed();
        }
    }

    fn address_changed(&mut self) {
        let profile = &mut self.profile;
        profile.email = compose_address(&self.username, &self.domain);
        self.error = address_hint(&profile.email);
        if self.manual {
            for (endpoint, custom) in [&mut profile.incoming, &mut profile.outgoing]
                .into_iter()
                .zip(self.custom_login)
            {
                if !custom {
                    endpoint.user.clone_from(&profile.email);
                }
            }
            return;
        }

        let preset = MailPreset::for_email(&profile.email);
        if profile.incoming.host != preset.incoming.host
            || profile.outgoing.host != preset.outgoing.host
        {
            self.passwords = vault::Passwords::default();
        }
        profile.incoming = preset.incoming;
        profile.outgoing = preset.outgoing;
        self.ports = [
            profile.incoming.port.to_string(),
            profile.outgoing.port.to_string(),
        ];
        if !self.custom_label {
            profile.label = preset.domain;
        }
        if !self.custom_auto_sent {
            profile.auto_sent = preset.auto_sent;
        }
    }

    fn preset_fields(&mut self, ui: &mut Ui<'_>) {
        self.address_field(ui);
        if field(
            ui,
            crate::i18n::label!("account-label"),
            &mut self.profile.label,
        ) {
            self.custom_label = !self.profile.label.trim().is_empty();
        }
    }

    fn setup(&mut self, ui: &mut Ui<'_>) {
        let title = if self.manual {
            crate::i18n::label!("manual-setup").to_owned()
        } else if self.profile.incoming.host.is_empty() {
            crate::i18n::label!("add-mailbox").to_owned()
        } else {
            let domain = self
                .profile
                .email
                .rsplit_once('@')
                .map_or("", |(_, domain)| domain);
            let provider = PROVIDERS
                .iter()
                .find(|(_, preset)| preset.eq_ignore_ascii_case(domain))
                .map_or(domain, |&(name, _)| name);
            zh::connect_provider(provider)
        };
        ui.text(title).text_size(23).font_semibold();
        if self.origin == Origin::FromPop {
            ui.text(crate::i18n::label!("pop-keep")).muted().text_sm();
        }
        if self.manual {
            if self.origin == Origin::New {
                ui.column().w(126).gap(4).children(|ui| {
                    ui.text(crate::i18n::label!("receive-protocol"))
                        .muted()
                        .text_sm();
                    let mut pop = self.profile.pop;
                    if ui
                        .select(&mut pop, &[(false, "IMAP"), (true, "POP3")])
                        .aria_label(crate::i18n::label!("receive-protocol"))
                        .w_fill()
                        .changed()
                    {
                        self.set_protocol(pop);
                    }
                });
                self.address_field(ui);
            } else {
                ui.text(&self.profile.email).font_semibold();
            }
            let profile = &mut self.profile;
            let (incoming, ports) = if profile.pop {
                (crate::i18n::label!("pop-receive"), (995, 110))
            } else {
                (crate::i18n::label!("imap-receive"), (993, 143))
            };
            server(
                ui,
                incoming,
                &mut profile.incoming,
                &mut self.ports[0],
                &mut self.custom_login[0],
                ports,
            );
            server(
                ui,
                crate::i18n::label!("smtp-send"),
                &mut profile.outgoing,
                &mut self.ports[1],
                &mut self.custom_login[1],
                (465, 587),
            );
        } else {
            self.preset_fields(ui);
        }
        let password_label = if self.manual {
            crate::i18n::label!("incoming-password")
        } else {
            crate::i18n::label!("preset-password")
        };
        ui.column().w_fill().gap(4).children(|ui| {
            ui.text(password_label).muted().text_sm();
            let input = ui
                .text_input(&mut self.passwords.incoming)
                .password()
                .aria_label(password_label)
                .w_fill();
            if !self.manual {
                input.placeholder(crate::i18n::label!("preset-password-hint"));
            }
        });
        if self.manual {
            ui.column().w_fill().gap(4).children(|ui| {
                ui.text(crate::i18n::label!("smtp-password"))
                    .muted()
                    .text_sm();
                ui.text_input(&mut self.passwords.outgoing)
                    .password()
                    .aria_label(crate::i18n::label!("smtp-password"))
                    .placeholder(crate::i18n::label!("same-as-receive"))
                    .w_fill();
            });
        } else {
            let matched = !self.profile.incoming.host.is_empty();
            if matched {
                ui.alert(crate::i18n::label!("setup-hint")).primary();
            } else {
                ui.alert(crate::i18n::label!("no-preset")).warning();
            }
            ui.row().w_fill().items_center().children(|ui| {
                if matched {
                    ui.column().w_fill().children(|ui| {
                        ui.text("IMAP + SMTP").font_semibold();
                        ui.text(crate::i18n::label!("preset-security"))
                            .text_sm()
                            .muted();
                    });
                } else {
                    ui.spacer();
                }
                if ui
                    .button(crate::i18n::label!("manual-setup"))
                    .link()
                    .clicked()
                {
                    self.manual = true;
                }
            });
        }
        ui.checkbox(&mut self.remember, crate::i18n::label!("remember-password"));
        if !self.remember {
            ui.text(crate::i18n::label!("session-password"))
                .muted()
                .text_sm();
        }
        let profile = &mut self.profile;
        rule(ui);
        if self.manual {
            field(ui, crate::i18n::label!("account-label"), &mut profile.label);
        }
        ui.text(crate::i18n::label!("account-color"))
            .muted()
            .text_sm();
        ui.segmented(&mut profile.color)
            .small()
            .w_fill()
            .children(|tabs| {
                tabs.item(None, crate::i18n::label!("automatic"));
                tabs.item(Some(0), crate::i18n::label!("green"));
                tabs.item(Some(1), crate::i18n::label!("blue"));
                tabs.item(Some(2), crate::i18n::label!("orange"));
            });
        rule(ui);
        ui.text(crate::i18n::label!("network-proxy"))
            .font_semibold();
        self.proxy.show(ui);
        field(
            ui,
            crate::i18n::label!("account-order-lower-numbers-first"),
            &mut self.order,
        );
        field(
            ui,
            crate::i18n::label!("display-name"),
            &mut profile.display,
        );
        field(ui, crate::i18n::label!("signature"), &mut profile.signature);
        ui.checkbox(
            &mut profile.sign_new,
            crate::i18n::label!("add-signature-to-new-messages"),
        );
        ui.checkbox(
            &mut profile.sign_reply,
            crate::i18n::label!("add-signature-to-replies-and-forwards"),
        );
        ui.checkbox(
            &mut profile.notify,
            crate::i18n::label!("notify-me-of-new-mail"),
        );
        if profile.notify {
            ui.checkbox(
                &mut profile.preview,
                crate::i18n::label!("notification-content"),
            );
        }
        if ui
            .checkbox(
                &mut profile.auto_sent,
                crate::i18n::label!("server-saves-sent-copies-automatically"),
            )
            .changed()
        {
            self.custom_auto_sent = true;
        }
        if !profile.auto_sent {
            field(ui, crate::i18n::label!("sent-folder"), &mut profile.sent);
        }
        self.buffer.show(ui);
    }

    fn show_connections(&self, ui: &mut Ui<'_>) -> bool {
        let receive = self
            .results
            .map(|r| r.0)
            .or_else(|| self.testing.as_ref()?.state.lock().unwrap().received);
        let send = self.results.map(|r| r.1);
        let incoming = if self.profile.pop {
            crate::i18n::label!("pop-receive")
        } else {
            crate::i18n::label!("imap-receive")
        };
        let tls_failed = receive == Some(Err(Error::Tls)) || send == Some(Err(Error::Tls));
        let title = match self.results {
            None => crate::i18n::label!("test-connection-title"),
            Some((Err(Error::Uidl), _)) => crate::i18n::label!("uidl-missing"),
            Some(_) if tls_failed => crate::i18n::label!("tls-failed"),
            Some((Err(_), _)) => crate::i18n::label!("receive-failed"),
            Some((Ok(Some(_)), _)) if self.origin == Origin::New => {
                crate::i18n::label!("pop-first")
            }
            Some((Ok(_), Err(_))) => crate::i18n::label!("receive-connected"),
            Some(_) => crate::i18n::label!("mailbox-ready"),
        };
        ui.text(title).text_size(23).font_semibold();
        connection_row(
            ui,
            IconName::Mail,
            incoming,
            receive.map(|r| r.map(|_| ())),
            false,
            false,
        );
        rule(ui);
        connection_row(
            ui,
            IconName::Send,
            crate::i18n::label!("smtp-send"),
            send.map(|r| r.map(|_| ())),
            receive.is_none(),
            true,
        );
        for (name, endpoint, result) in [
            (incoming, &self.profile.incoming, receive),
            (
                crate::i18n::label!("smtp-send"),
                &self.profile.outgoing,
                send,
            ),
        ] {
            if result == Some(Err(Error::Tls)) {
                ui.alert(zh::connection_tls_target(
                    &self.profile.label,
                    name,
                    &endpoint.host,
                    endpoint.port,
                ))
                .danger();
            }
            if self.details
                && let Some(result) = result
            {
                let state = match result {
                    Ok(_) => "OK".to_owned(),
                    Err(error) => format!("{error:?}"),
                };
                ui.text(format!(
                    "{name} · {} · {} · {state}",
                    endpoint.host, endpoint.port
                ))
                .text_sm()
                .muted()
                .w_fill();
            }
        }
        receive.is_some()
    }

    fn sync_options(&mut self, ui: &mut Ui<'_>, first_account: bool, can_send: bool) {
        let profile = &mut self.profile;
        super::preferences::group(ui, |ui| {
            if !profile.pop {
                ui.row().w_fill().items_center().children(|ui| {
                    ui.text(crate::i18n::label!("sync-range")).w_fill();
                    ui.select(&mut profile.days, &zh::sync_ranges())
                        .aria_label(crate::i18n::label!("sync-range"));
                });
                rule(ui);
            }
            ui.row().w_fill().items_center().children(|ui| {
                ui.text(crate::i18n::label!("auto-receive")).w_fill();
                let mut interval = if profile.pop && profile.interval == 0 {
                    5
                } else {
                    profile.interval
                };
                let choices = if profile.pop {
                    &zh::receive_intervals()[1..]
                } else {
                    &zh::receive_intervals()[..]
                };
                if ui
                    .select(&mut interval, choices)
                    .aria_label(crate::i18n::label!("auto-receive"))
                    .changed()
                {
                    profile.interval = interval;
                }
            });
        });
        if can_send {
            ui.checkbox(
                &mut profile.primary,
                crate::i18n::label!("make-default-sender"),
            )
            .disabled(first_account);
        }
    }

    fn connection_results(&mut self, ui: &mut Ui<'_>, first_account: bool) {
        let received = self.show_connections(ui);
        let Some((receive, send)) = self.results else {
            ui.progress(received.then_some(0.5)).w_fill();
            ui.text(crate::i18n::label!("probe-only")).text_sm().muted();
            return;
        };
        if ui
            .button(crate::i18n::label!("connection-details"))
            .ghost()
            .clicked()
        {
            self.details = !self.details;
        }
        if let Ok(count) = receive {
            if let Some(count) = count {
                ui.text(zh::pop_pending(count)).font_semibold();
                ui.text(crate::i18n::label!("pop-local-only"))
                    .muted()
                    .text_sm()
                    .w_fill();
            }
            self.sync_options(ui, first_account, send.is_ok());
        }
        if receive.is_ok() && send.is_err() {
            ui.alert(crate::i18n::label!("save-receive-help")).warning();
        }
    }

    fn finish_test(&mut self, report: Report, accounts: &[Account]) {
        let (_, send) = report;
        // A receive-only save must not apply a hidden sender choice from an earlier test.
        if send.is_err() {
            self.profile.primary = accounts
                .iter()
                .any(|a| a.id == self.profile.id && a.primary);
        } else if accounts.is_empty() {
            self.profile.primary = true;
        }
        self.results = Some(report);
        self.stage = Stage::Results;
        self.testing = None;
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        store: &Store,
        accounts: &[Account],
        quick: &mut super::quick::QuickSettings,
        settings: &crate::settings::Settings,
    ) -> Option<Outcome> {
        let first_account = accounts.is_empty();
        if let Some(test) = &self.testing {
            match test.reports.try_recv() {
                Ok(report) => self.finish_test(report, accounts),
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
        let escape = !quick.active() && !self.domain_menu_open && ui.key_pressed(Key::Escape);
        let (w, h) = ui.window_size();
        let narrow = w < 760.;
        let theme = ui.theme();
        let palette = Palette::for_theme(theme);
        let height = match self.stage {
            Stage::Welcome => 330.,
            Stage::Setup => 710.,
            Stage::Testing => 376.,
            Stage::Results if self.details || matches!(self.results, Some((Ok(_), Err(_)))) => 606.,
            Stage::Results => 508.,
        };
        ui.column().fill().bg(palette.side).children(|ui| {
            ui.row()
                .w_fill()
                .h(42)
                .px(12)
                .gap(5)
                .drag_window()
                .items_center()
                .children(|ui| {
                    logo::draw(ui, 18.0);
                    ui.text(zh::APP).font_semibold();
                    ui.spacer();
                    quick.title_bar(ui, settings);
                    window_controls(ui);
                });
            ui.column().fill().pb(20).center().children(|ui| {
                ui.column()
                    .w((w - if narrow { 24. } else { 40. }).min(600.))
                    .h((h - 80.).min(height))
                    .rounded(13)
                    .bg(theme.surface)
                    .bordered()
                    .shadow_lg()
                    .children(|ui| {
                        ui.row()
                            .w_fill()
                            .px(22)
                            .pt(14)
                            .items_center()
                            .gap(9)
                            .children(|ui| {
                                logo::draw(ui, 26.0);
                                ui.text("Posta").text_size(19).font_semibold();
                                ui.spacer();
                                if self.stage == Stage::Welcome {
                                    let label = if self.first_run {
                                        crate::i18n::label!("skip-onboarding")
                                    } else {
                                        crate::i18n::label!("cancel")
                                    };
                                    if ui.button(label).link().clicked() {
                                        outcome = Some(if self.first_run {
                                            Outcome::Skip
                                        } else {
                                            Outcome::Close
                                        });
                                    } else if escape && !self.first_run {
                                        outcome = Some(Outcome::Close);
                                    }
                                } else {
                                    ui.text(if self.stage == Stage::Setup {
                                        "1 / 2"
                                    } else {
                                        "2 / 2"
                                    })
                                    .muted();
                                }
                            });
                        ui.key(self.stage as u8, |ui| {
                            ui.scroll()
                                .fill()
                                .px(if narrow { 16 } else { 22 })
                                .pt(if narrow { 16 } else { 14 })
                                .pb(if narrow { 16 } else { 12 })
                                .gap(8)
                                .children(|ui| match self.stage {
                                    Stage::Welcome => self.welcome(ui),
                                    Stage::Setup => self.setup(ui),
                                    Stage::Testing | Stage::Results => {
                                        self.connection_results(ui, first_account)
                                    }
                                });
                        });
                        if let Some(error) = self.error {
                            ui.text(error.message()).text_sm();
                        }
                        rule(ui);
                        ui.row()
                            .w_fill()
                            .px(if narrow { 10 } else { 16 })
                            .h(if narrow { 52 } else { 50 })
                            .gap(if narrow { 5 } else { 6 })
                            .items_center()
                            .children(|ui| match self.stage {
                                Stage::Welcome => {
                                    if ui.button(crate::i18n::label!("files")).link().clicked() {
                                        ui.show_file_dialog(
                                            "eml",
                                            FileDialog::open_file().filter("EML", &["eml"]),
                                        );
                                    }
                                    ui.spacer();
                                    if ui.button(zh::MANUAL_PROTOCOLS).outline().clicked() {
                                        self.welcome_continue(true);
                                    }
                                    if ui
                                        .button(crate::i18n::label!("continue"))
                                        .primary()
                                        .clicked()
                                    {
                                        self.welcome_continue(false);
                                    }
                                }
                                Stage::Setup => {
                                    ui.spacer();
                                    if ui
                                        .button(if self.origin != Origin::New {
                                            crate::i18n::label!("cancel")
                                        } else {
                                            crate::i18n::label!("wizard-previous")
                                        })
                                        .clicked()
                                        || escape
                                    {
                                        if self.origin != Origin::New {
                                            outcome = Some(Outcome::Close);
                                        } else {
                                            self.stage = Stage::Welcome;
                                            self.passwords = vault::Passwords::default();
                                            self.error = None;
                                            self.sync_address_parts();
                                        }
                                    }
                                    if ui
                                        .button(crate::i18n::label!("test-connection"))
                                        .primary()
                                        .disabled(
                                            self.proxy.value().is_none()
                                                || (!self.manual
                                                    && self.profile.incoming.host.is_empty()),
                                        )
                                        .clicked()
                                    {
                                        self.error = self.test(store).err();
                                    }
                                }
                                Stage::Testing => {
                                    ui.spacer();
                                    if ui.button(crate::i18n::label!("cancel-test")).clicked()
                                        || escape
                                    {
                                        self.testing = None;
                                        self.stage = Stage::Setup;
                                    }
                                }
                                Stage::Results => {
                                    let uidl_missing =
                                        matches!(self.results, Some((Err(Error::Uidl), _)));
                                    let pop_preview =
                                        matches!(self.results, Some((Ok(Some(_)), _)));
                                    ui.spacer();
                                    if ui
                                        .button(if uidl_missing || pop_preview {
                                            crate::i18n::label!("cancel")
                                        } else {
                                            crate::i18n::label!("back-to-edit")
                                        })
                                        .clicked()
                                        || escape
                                    {
                                        self.stage = Stage::Setup;
                                        self.error = None;
                                    }
                                    if uidl_missing || pop_preview {
                                        let switch = ui.button(crate::i18n::label!("switch-imap"));
                                        let switch = if uidl_missing {
                                            switch.primary()
                                        } else {
                                            switch.outline()
                                        };
                                        if switch.clicked() {
                                            self.switch_to_imap();
                                        }
                                    }
                                    if matches!(
                                        self.results,
                                        Some((Err(_), _)) | Some((_, Err(Error::Tls)))
                                    ) && !uidl_missing
                                        && ui
                                            .button(crate::i18n::label!("retest"))
                                            .outline()
                                            .clicked()
                                    {
                                        self.error = self.test(store).err();
                                    }
                                    if let Some((Ok(_), send)) = self.results {
                                        let session = self.error == Some(Error::Vault);
                                        if ui
                                            .button(if session {
                                                crate::i18n::label!("this-session-only")
                                            } else if pop_preview
                                                && send.is_ok()
                                                && self.origin == Origin::New
                                            {
                                                crate::i18n::label!("start-pop")
                                            } else if send.is_ok() {
                                                crate::i18n::label!("save-and-sync")
                                            } else {
                                                crate::i18n::label!("save-incoming-only")
                                            })
                                            .primary()
                                            .clicked()
                                        {
                                            self.profile.can_send = send.is_ok();
                                            self.profile.size = send.ok().flatten();
                                            match self.profile.save(
                                                store,
                                                (self.remember && !session)
                                                    .then_some(&self.passwords),
                                            ) {
                                                Ok(()) => {
                                                    outcome = Some(Outcome::Ready(
                                                        self.profile.id.clone(),
                                                        self.passwords.clone(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_changes_drop_credentials_before_switching_servers() {
        let mut wizard = Wizard::new(None);
        wizard.username = "me".into();
        wizard.domain = "qq.com".into();
        wizard.welcome_continue(false);
        let id = wizard.profile.id.clone();
        wizard.passwords = vault::Passwords::from("synthetic");
        wizard.username = "new".into();
        wizard.domain = "@QQ.COM.".into();
        wizard.address_changed();
        assert!(wizard.passwords.valid());
        assert_eq!(wizard.profile.email, "new@qq.com");
        assert_eq!(wizard.profile.outgoing.user, "new@qq.com");

        wizard.domain = "icloud.com".into();
        wizard.address_changed();
        assert!(!wizard.passwords.valid());
        assert_eq!(wizard.profile.label, "icloud.com");
        assert!(wizard.profile.outgoing.starttls);
        assert!(!wizard.profile.auto_sent);
        assert_eq!(wizard.profile.id, id);

        wizard.domain = "Outlook.com".into();
        wizard.address_changed();
        assert!(wizard.profile.incoming.host.is_empty());
        assert!(wizard.profile.outgoing.host.is_empty());
        assert!(matches!(wizard.error, Some(Error::OAuth)));
    }

    #[test]
    fn receive_only_save_restores_the_stored_sender_choice_after_retesting() {
        let mut existing = Account::preset("old@example.org");
        existing.primary = true;
        let mut additional = Account::preset("new@example.org");
        additional.primary = false;
        let accounts = [existing, additional];
        for stored in &accounts {
            let mut wizard = Wizard::new(Some(stored));
            wizard.finish_test((Ok(None), Ok(None)), &accounts);
            wizard.profile.primary = !stored.primary;
            wizard.finish_test((Ok(None), Err(Error::Auth)), &accounts);
            assert_eq!(wizard.profile.primary, stored.primary);
        }
    }

    #[test]
    fn switching_protocol_requires_a_fresh_test_and_keeps_local_pop_data() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let mut account = Account::preset("mail@example.org");
        account.pop = true;
        account.paused = true;
        account.incoming = Endpoint::new("pop3.example.org", 110, "login");
        account.incoming.starttls = true;
        account.outgoing = Endpoint::new("mail.example.org", 587, "mail");
        account.outgoing.starttls = true;
        account.save(&store, None).unwrap();
        let (incoming, server) = crate::account::loopback::serve_pop(1, 1);
        let mut online = account.clone();
        online.incoming = incoming;
        store.sync_pop(&online, "synthetic", |_| true).unwrap();
        server.join().unwrap();

        let mut draft = crate::outbox::Draft::default();
        draft.content.account.clone_from(&account.id);
        draft.content.from.clone_from(&account.email);
        draft.content.to = "receiver@example.org".into();
        store.save(&draft, None).unwrap();
        let queued = crate::outbox::Draft {
            content: draft.content.clone(),
            ..Default::default()
        };
        store.save(&queued, Some(0)).unwrap();

        let mut wizard = Wizard::new(Some(&account));
        wizard.profile.vault = Some("synthetic-id".into());
        wizard.results = Some((Ok(Some(1)), Ok(None)));
        wizard.details = true;
        wizard.switch_to_imap();
        assert!(wizard.results.is_none() && !wizard.details);
        assert!(wizard.stage == Stage::Setup);
        assert!(wizard.profile.vault.is_none());
        assert!(!wizard.profile.primary && !wizard.profile.pop && !wizard.profile.paused);
        assert_ne!(wizard.profile.id, account.id);
        assert_eq!(wizard.profile.incoming.host, "imap.example.org");
        assert_eq!(wizard.profile.incoming.user, "login");
        assert_eq!(wizard.ports[0], "993");
        assert!(!wizard.profile.incoming.starttls);
        assert!(wizard.profile.outgoing == account.outgoing);
        wizard.profile.save(&store, None).unwrap();
        drop(store);

        let store = Store::open(dir.path()).unwrap();
        let accounts = Account::load(&store).unwrap();
        assert_eq!(accounts.len(), 2);
        assert!(accounts[0] == account);
        assert_ne!(
            accounts[0].short_name(&accounts),
            accounts[1].short_name(&accounts)
        );
        assert_eq!(accounts[1].email, account.email);
        assert!(!accounts[1].pop && !accounts[1].primary);
        let owner: String = store
            .0
            .query_row(
                "SELECT p.account FROM pop_ids p JOIN messages m ON p.account=m.account",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(owner, account.id);
        assert_eq!(store.draft(&draft.id).unwrap().content.account, account.id);
        assert_eq!(store.ready(&account.id, i64::MAX).unwrap(), Some(queued.id));
        assert_eq!(store.ready(&accounts[1].id, i64::MAX).unwrap(), None);

        let mut first = Wizard::new(None);
        first.username = "me".into();
        first.domain = "163.com".into();
        first.welcome_continue(true);
        let original = first.profile.id.clone();
        first.set_protocol(true);
        assert_eq!(first.profile.incoming.host, "pop.163.com");
        first.results = Some((Ok(Some(3)), Ok(None)));
        first.switch_to_imap();
        assert!(first.results.is_none());
        assert_eq!(first.profile.id, original);
        assert_eq!(first.profile.incoming.host, "imap.163.com");
        first.profile.incoming.host = "mail.example.org".into();
        first.set_protocol(true);
        assert_eq!(first.profile.incoming.host, "mail.example.org");
        assert_eq!(first.ports[0], "995");
        first.switch_to_imap();
        assert_eq!(first.profile.incoming.host, "mail.example.org");
        assert_eq!(first.ports[0], "993");

        first.profile.incoming.host = "private.pop.example.org".into();
        first.switch_to_imap();
        assert!(first.profile.incoming.host.is_empty());

        first.profile.incoming.host = "private.imap.example.org".into();
        first.set_protocol(true);
        assert!(first.profile.incoming.host.is_empty());
    }

    #[test]
    fn security_toggle_preserves_custom_ports_and_updates_standard_ports() {
        let mut port = String::from("465");
        sync_security_port(&mut port, true, (465, 587));
        assert_eq!(port, "587");
        sync_security_port(&mut port, false, (465, 587));
        assert_eq!(port, "465");

        let mut empty = String::from("  ");
        sync_security_port(&mut empty, true, (993, 143));
        assert_eq!(empty, "143");

        let mut custom = String::from("2525");
        sync_security_port(&mut custom, true, (465, 587));
        assert_eq!(custom, "2525");
        sync_security_port(&mut custom, false, (465, 587));
        assert_eq!(custom, "2525");
    }
}
