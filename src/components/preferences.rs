use super::{
    cache::CacheDialog,
    diagnostic::DiagnosticExport,
    font_picker::FontPicker,
    proxy::ProxyEditor,
    removal::{self, LocalMail},
    rule,
    send_buffer::SendBuffer,
    space::SpacePanel,
};
use crate::{
    account::Account,
    outbox::{Error, Result, Store},
    settings::Settings,
    storage::Usage,
};
use cpui::{Color, FileDialogOutcome, IconName as I, Key, Ui};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver},
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    General,
    Accounts,
    Privacy,
    Organize,
    Reminders,
    Writing,
    Notifications,
    Data,
}

impl Page {
    const ALL: [Self; 8] = [
        Self::General,
        Self::Accounts,
        Self::Privacy,
        Self::Organize,
        Self::Reminders,
        Self::Writing,
        Self::Notifications,
        Self::Data,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::General => crate::i18n::label!("general"),
            Self::Accounts => crate::i18n::label!("account-settings"),
            Self::Privacy => crate::i18n::label!("reading-privacy"),
            Self::Organize => crate::i18n::label!("organize-settings"),
            Self::Reminders => crate::i18n::label!("reminder-settings"),
            Self::Writing => crate::i18n::label!("writing-settings"),
            Self::Notifications => crate::i18n::label!("notifications"),
            Self::Data => crate::i18n::label!("network-data"),
        }
    }

    fn icon(self) -> I {
        match self {
            Self::General => I::Monitor,
            Self::Accounts => I::User,
            Self::Privacy => I::Shield,
            Self::Organize => I::Tag,
            Self::Reminders => I::Clock,
            Self::Writing => I::Send,
            Self::Notifications => I::Bell,
            Self::Data => I::Database,
        }
    }
}

pub(super) fn group(ui: &mut Ui<'_>, content: impl FnOnce(&mut Ui<'_>)) {
    let theme = ui.theme();
    ui.column()
        .w_fill()
        .gap(10)
        .px(16)
        .py(12)
        .rounded(11)
        .border(1, theme.border)
        .bg(theme.surface)
        .children(content);
}

pub(super) fn section(ui: &mut Ui<'_>, title: &str) {
    ui.text(title).font_semibold().text_size(15.);
}

fn general(
    ui: &mut Ui<'_>,
    settings: &mut Settings,
    quick: &mut super::quick::QuickSettings,
    font: &mut FontPicker,
) {
    section(ui, crate::i18n::label!("appearance"));
    group(ui, |ui| {
        quick.fields(ui, settings);
        ui.text(crate::i18n::label!("density")).text_sm().muted();
        ui.segmented(&mut settings.compact)
            .aria_label(crate::i18n::label!("density"))
            .small()
            .w_fill()
            .children(|s| {
                s.item(false, crate::i18n::label!("comfortable-rows"));
                s.item(true, crate::i18n::label!("compact-rows"));
            });
        ui.row().w_fill().items_center().children(|ui| {
            ui.text(crate::i18n::label!("default-zoom")).w_fill();
            ui.select(
                &mut settings.zoom,
                &[
                    (-2, "80%"),
                    (-1, "90%"),
                    (0, "100%"),
                    (1, "110%"),
                    (2, "120%"),
                    (3, "130%"),
                    (4, "140%"),
                    (5, "150%"),
                    (6, "160%"),
                ],
            )
            .aria_label(crate::i18n::label!("default-zoom"));
        });
        rule(ui);
        font.show(ui, &mut settings.font);
    });
    section(ui, crate::i18n::label!("startup"));
    group(ui, |ui| {
        ui.row().w_fill().items_center().children(|ui| {
            ui.text(crate::i18n::label!("when-closing-the-main-window"))
                .w_fill();
            ui.select(
                &mut settings.to_tray,
                &[
                    (false, crate::i18n::label!("quit")),
                    (true, crate::i18n::label!("minimize-to-tray")),
                ],
            )
            .aria_label(crate::i18n::label!("when-closing-the-main-window"));
        });
        rule(ui);
        if let Some(issue) = settings.startup_issue {
            ui.text(issue).muted();
        } else {
            ui.switch(
                &mut settings.autostart,
                crate::i18n::label!("login-startup"),
            );
            if settings.autostart {
                ui.switch(&mut settings.silent, crate::i18n::label!("startup-silent"));
            }
        }
    });
}

fn privacy(
    ui: &mut Ui<'_>,
    settings: &mut Settings,
    diagnostic: &mut DiagnosticExport,
    busy: bool,
) {
    group(ui, |ui| {
        ui.row().w_fill().items_center().children(|ui| {
            ui.text(crate::i18n::label!("auto-read")).w_fill();
            ui.select(
                &mut settings.auto_read,
                &[
                    (255, crate::i18n::label!("close")),
                    (0, crate::i18n::label!("immediately")),
                    (2, crate::i18n::label!("after-2-seconds")),
                ],
            )
            .aria_label(crate::i18n::label!("auto-read"));
        });
        rule(ui);
        ui.text(crate::i18n::label!("view-mode")).text_sm().muted();
        ui.segmented(&mut settings.prefer_plain)
            .aria_label(crate::i18n::label!("view-mode"))
            .small()
            .w_fill()
            .children(|s| {
                s.item(false, crate::i18n::label!("html-first"));
                s.item(true, crate::i18n::label!("plain-first"));
            });
        rule(ui);
        ui.switch(
            &mut settings.block_remote,
            crate::i18n::label!("block-remote"),
        );
        ui.text(if settings.block_remote {
            crate::i18n::label!("remote-policy")
        } else {
            crate::i18n::label!("remote-auto")
        })
        .w_fill()
        .muted()
        .text_sm();
        rule(ui);
        ui.text(crate::i18n::label!("receipt-policy"))
            .text_sm()
            .muted();
    });
    section(ui, crate::i18n::label!("local-privacy"));
    group(ui, |ui| {
        ui.text(crate::i18n::label!("local-privacy-help"));
        rule(ui);
        diagnostic.row(ui, busy, true);
    });
}

const ASSOCIATIONS: &str = "default-apps";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Association {
    Mailto,
    Eml,
}

#[derive(Default)]
struct AssociationGuide {
    example: Option<Association>,
    error: Option<&'static str>,
}

impl AssociationGuide {
    fn row(&mut self, ui: &mut Ui<'_>, item: Association) {
        let (name, description, button, example) = match item {
            Association::Mailto => (
                "MAILTO",
                crate::i18n::label!("mailto-help"),
                crate::i18n::label!("mailto-preview"),
                crate::i18n::label!("mailto-sample"),
            ),
            Association::Eml => (
                ".eml",
                crate::i18n::label!("eml-help"),
                crate::i18n::label!("eml-preview"),
                crate::i18n::label!("eml-sample"),
            ),
        };
        let expanded = self.example == Some(item);
        ui.row().w_fill().gap(10).items_center().children(|ui| {
            ui.column().w_fill().gap(3).children(|ui| {
                ui.text(name).font_semibold();
                ui.text(description).text_sm().muted();
            });
            let label = if expanded {
                crate::i18n::label!("hide-example")
            } else {
                crate::i18n::label!("view-example")
            };
            if ui
                .button(label)
                .aria_label(if expanded {
                    crate::i18n::label!("hide-example")
                } else {
                    button
                })
                .ghost()
                .clicked()
            {
                self.example = (!expanded).then_some(item);
                ui.request_repaint();
            }
        });
        if expanded {
            let tint = super::Palette::for_theme(ui.theme()).tint;
            ui.column()
                .w_fill()
                .bg(tint)
                .rounded(8)
                .px(12)
                .py(10)
                .children(|ui| {
                    ui.text(example).w_fill().text_sm();
                });
        }
    }

    fn show(&mut self, ui: &mut Ui<'_>) {
        ui.dialog(ASSOCIATIONS)
            .title(crate::i18n::label!("default-mail-app"))
            .children(|ui| {
                ui.column().w_fill().gap(12).children(|ui| {
                    self.row(ui, Association::Mailto);
                    rule(ui);
                    self.row(ui, Association::Eml);
                    ui.text(crate::i18n::label!("association-guide"))
                        .w_fill()
                        .muted();
                    if let Some(error) = self.error {
                        ui.alert(error).danger();
                    }
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.spacer();
                        if ui.button(crate::i18n::label!("cancel")).clicked() {
                            ui.close_dialog(ASSOCIATIONS);
                        }
                        if ui
                            .button(crate::i18n::label!("open-default-apps"))
                            .primary()
                            .clicked()
                        {
                            match crate::platform::open_default_apps() {
                                Ok(()) => ui.close_dialog(ASSOCIATIONS),
                                Err(error) => self.error = Some(error),
                            }
                        }
                    });
                });
            });
    }
}

const MAINTENANCE: &str = "account-maintenance";

#[derive(Clone, Copy)]
pub(super) enum DataAction {
    Clean,
    Reindex,
    Export,
    Diagnostic,
}

pub(super) fn data_size(bytes: i64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / 1048576.)
    } else {
        format!("{:.2} GB", bytes as f64 / 1073741824.)
    }
}

pub enum PreferencesAction {
    MoveUp(usize),
    Outbox(String),
    Remove(String, Usage),
    Configure(Option<usize>),
    Pause(usize),
    Sort(i32),
    Tags,
    Reminders,
    Close,
}

pub enum PreferenceResult {
    Status(crate::i18n::Notice),
    Export(std::path::PathBuf),
}

impl From<crate::i18n::Notice> for PreferenceResult {
    fn from(value: crate::i18n::Notice) -> Self {
        Self::Status(value)
    }
}

impl std::fmt::Display for PreferenceResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Status(notice) => write!(f, "{notice}"),
            Self::Export(path) => write!(
                f,
                "{}",
                crate::i18n::message("exported-to").arg("path", path.display().to_string())
            ),
        }
    }
}

#[derive(Default)]
pub struct Preferences {
    pub quick: super::quick::QuickSettings,
    pub font: FontPicker,
    pub open: bool,
    pub focus_add: bool,
    suspended: bool,
    page: Page,
    pub sort: i32,
    pub busy: Option<Receiver<Result<PreferenceResult>>>,
    selected: String,
    buffer: Option<SendBuffer>,
    proxy: Option<ProxyEditor>,
    associations: AssociationGuide,
    diagnostic: DiagnosticExport,
    maintenance: Option<(String, DataAction)>,
    cache_dialog: CacheDialog,
    space: SpacePanel,
    pub cleaning_account: Option<String>,
    local_mail: Option<LocalMail>,
    pub message: Option<PreferenceResult>,
}

impl Preferences {
    pub fn reset_after_account_removal(&mut self) {
        // The running window owns the active fonts, even when the form has a pending choice.
        *self = Self {
            font: std::mem::take(&mut self.font),
            ..Self::default()
        };
    }

    fn default_sender(&mut self, ui: &mut Ui<'_>, accounts: &mut [Account], db: &Store) {
        if accounts.len() < 2 {
            return;
        }
        let mut selected = accounts.iter().find(|a| a.primary).map(|a| a.id.clone());
        let mut options: Vec<_> = accounts
            .iter()
            .map(|account| (Some(account.id.clone()), account.sender_label()))
            .collect();
        options.push((None, crate::i18n::label!("ask-each-time").into()));
        ui.text(crate::i18n::label!("default-sender"))
            .text_sm()
            .muted();
        if ui
            .select(&mut selected, &options)
            .aria_label(crate::i18n::label!("default-sender"))
            .w_fill()
            .changed()
            && let Err(error) = Account::set_default_sender(accounts, db, selected.as_deref())
        {
            self.message = Some(crate::i18n::Notice::Error(error).into());
        }
    }

    fn apply_account(&mut self, accounts: &mut [Account], db: &Store) -> bool {
        let Some(account) = accounts.iter_mut().find(|a| a.id == self.selected) else {
            return true;
        };
        let mut changed = account.clone();
        if let Some(buffer) = &self.buffer {
            let Some(seconds) = buffer.value() else {
                return false;
            };
            changed.undo = seconds;
        }
        if let Some(proxy) = &self.proxy
            && *proxy != ProxyEditor::new(&account.incoming.proxy)
        {
            let Some(value) = proxy.value() else {
                return false;
            };
            changed.incoming.proxy.clone_from(&value);
            changed.outgoing.proxy = value;
        }
        if changed != *account {
            if let Err(e) = changed.update(db) {
                self.message = Some(crate::i18n::Notice::Error(e).into());
                return false;
            }
            *account = changed;
        }
        true
    }

    fn clear_fields(&mut self) {
        self.buffer = None;
        self.proxy = None;
        self.space = SpacePanel::default();
        self.font.clear_notice();
        self.message = None;
    }

    pub fn suspend(&mut self) {
        if self.open {
            self.suspended = true;
            self.open = false;
        }
    }

    pub fn resume(&mut self) {
        if std::mem::take(&mut self.suspended) {
            self.open = true;
        }
    }

    pub fn enter(&mut self, sort: i32) {
        self.open = true;
        if std::mem::take(&mut self.suspended) {
            return;
        }
        self.page = Page::General;
        self.sort = sort;
        self.clear_fields();
        self.local_mail = None;
    }

    fn notifications(
        &mut self,
        ui: &mut Ui<'_>,
        settings: &mut Settings,
        accounts: &mut [Account],
        db: &Store,
        desktop: Option<&mut crate::platform::Desktop>,
    ) {
        group(ui, |ui| {
            ui.switch(
                &mut settings.notify,
                crate::i18n::label!("windows-notifications"),
            );
            ui.switch(&mut settings.due_notify, crate::i18n::label!("due-notify"));
            if let Some(desktop) = desktop {
                ui.row().w_fill().gap(8).children(|ui| {
                    if ui.button(crate::i18n::label!("notice")).small().clicked() {
                        self.message = desktop
                            .notify(ui.waker())
                            .err()
                            .map(|_| crate::i18n::Notice::NotifyFailed.into());
                    }
                    if ui.button(crate::i18n::label!("hide")).small().clicked() {
                        if desktop.has_tray() {
                            ui.hide_window();
                        } else {
                            self.message = Some(crate::i18n::Notice::TrayFailed.into());
                        }
                    }
                });
            }
        });
        section(ui, crate::i18n::label!("per-account-settings"));
        group(ui, |ui| {
            for (index, account) in accounts.iter_mut().enumerate() {
                if index > 0 {
                    rule(ui);
                }
                let mut notify = account.notify;
                let mut preview = account.preview;
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    ui.text(&account.email)
                        .truncate()
                        .w_fill()
                        .tooltip(&account.email);
                    ui.select(
                        &mut preview,
                        &[
                            (false, crate::i18n::label!("account-and-count")),
                            (true, crate::i18n::label!("sender-and-subject")),
                        ],
                    )
                    .aria_label(
                        crate::i18n::message("preview-for")
                            .arg("email", &account.email)
                            .to_string(),
                    );
                    ui.switch(&mut notify, crate::i18n::label!("new-mail-switch"))
                        .aria_label(format!(
                            "{}{}",
                            account.label,
                            crate::i18n::label!("new-mail-switch")
                        ));
                });
                if (notify, preview) != (account.notify, account.preview) {
                    let mut changed = account.clone();
                    changed.notify = notify;
                    changed.preview = preview;
                    match changed.update(db) {
                        Ok(()) => *account = changed,
                        Err(error) => self.message = Some(crate::i18n::Notice::Error(error).into()),
                    }
                }
            }
        });
    }

    fn accounts_page(
        &mut self,
        ui: &mut Ui<'_>,
        accounts: &mut [Account],
        db: &Store,
    ) -> Option<PreferencesAction> {
        if accounts.len() > 1 {
            group(ui, |ui| self.default_sender(ui, accounts, db));
        }
        section(ui, crate::i18n::label!("mailboxes"));
        if accounts.is_empty() {
            group(ui, |ui| {
                ui.text(crate::i18n::label!("empty-mailbox"))
                    .font_semibold();
                ui.text(crate::i18n::label!("empty-accounts-help")).muted();
            });
            return None;
        }
        let palette = super::Palette::for_theme(ui.theme());
        let mut action = None;
        group(ui, |ui| {
            for (index, account) in accounts.iter().enumerate() {
                if index > 0 {
                    rule(ui);
                }
                let label = account.short_name(accounts);
                let color = account.color.unwrap_or(index) % palette.accounts.len();
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    ui.row()
                        .size(8, 8)
                        .rounded_full()
                        .bg(palette.accounts[color]);
                    ui.column().w_fill().gap(2).children(|ui| {
                        ui.text(&account.label).font_semibold().truncate();
                        let protocol = if account.pop { "POP3" } else { "IMAP" };
                        ui.text(format!("{} · {protocol}", account.email))
                            .text_sm()
                            .muted()
                            .truncate()
                            .tooltip(&account.email);
                    });
                    let pause = if account.paused {
                        crate::i18n::label!("tray-resume")
                    } else {
                        crate::i18n::label!("pause")
                    };
                    if ui
                        .button(pause)
                        .small()
                        .ghost()
                        .aria_label(format!("{pause}{label}"))
                        .clicked()
                    {
                        action = Some(PreferencesAction::Pause(index));
                    }
                    if super::action(
                        ui,
                        I::Edit,
                        &format!("{}{label}", crate::i18n::label!("edit-account")),
                    ) {
                        action = Some(PreferencesAction::Configure(Some(index)));
                    }
                    let name = format!("{}{label}", crate::i18n::label!("move-account-up"));
                    if ui
                        .button(&name)
                        .icon(I::ChevronUp)
                        .icon_only()
                        .ghost()
                        .tooltip(&name)
                        .disabled(index == 0 || self.busy.is_some())
                        .clicked()
                    {
                        action = Some(PreferencesAction::MoveUp(index));
                    }
                    let remove = crate::i18n::message("remove-account-label")
                        .arg("label", label)
                        .to_string();
                    if ui
                        .button(&remove)
                        .icon(I::Trash)
                        .icon_only()
                        .ghost()
                        .tooltip(&remove)
                        .disabled(self.busy.is_some())
                        .clicked()
                    {
                        match db.usage(&account.id) {
                            Ok(usage) => {
                                self.local_mail =
                                    Some(LocalMail::new(account.id.clone(), usage, true));
                                ui.open_dialog(removal::DIALOG);
                            }
                            Err(e) => self.message = Some(crate::i18n::Notice::Error(e).into()),
                        }
                    }
                });
            }
        });
        ui.text(crate::i18n::label!("account-order-help"))
            .text_sm()
            .muted();
        action
    }

    fn select_account(&mut self, ui: &mut Ui<'_>, accounts: &mut [Account], db: &Store) {
        let mut selected = self.selected.clone();
        let choices: Vec<_> = accounts
            .iter()
            .map(|a| (a.id.clone(), a.sender_label()))
            .collect();
        if ui
            .select(&mut selected, &choices)
            .aria_label(crate::i18n::label!("accounts"))
            .w_fill()
            .disabled(self.busy.is_some())
            .changed()
            && self.apply_account(accounts, db)
        {
            self.selected = selected;
            self.clear_fields();
            ui.request_repaint();
        }
    }

    fn network_and_data(
        &mut self,
        ui: &mut Ui<'_>,
        accounts: &mut [Account],
        db: &Store,
        root: &Path,
    ) -> Option<DataAction> {
        let mut action = None;

        self.space.update(ui, root);
        if self.space.details {
            self.space.breakdown(ui, accounts);
            return self.space.actions(ui, accounts, self.busy.is_some());
        }
        if !accounts.is_empty() {
            self.select_account(ui, accounts, db);
        }
        if let Some(account) = accounts.iter().find(|a| a.id == self.selected) {
            section(ui, crate::i18n::label!("network-proxy"));
            group(ui, |ui| {
                let proxy = self
                    .proxy
                    .get_or_insert_with(|| ProxyEditor::new(&account.incoming.proxy));
                proxy.show(ui);
                if *proxy != ProxyEditor::new(&account.incoming.proxy)
                    && ui
                        .button(crate::i18n::label!("reset-proxy"))
                        .small()
                        .ghost()
                        .clicked()
                {
                    *proxy = ProxyEditor::new(&account.incoming.proxy);
                    self.message = None;
                    ui.request_repaint();
                }
            });
        }
        section(ui, crate::i18n::label!("local-data"));
        if !crate::storage::enough_space(root) {
            ui.text(crate::i18n::label!("low-space")).text_sm();
        }
        group(ui, |ui| {
            if !accounts.is_empty() {
                action = self
                    .space
                    .summary(ui, root, &self.selected, self.busy.is_some());
                rule(ui);
            }
            self.diagnostic.row(ui, self.busy.is_some(), false);
            rule(ui);
            ui.row().w_fill().items_center().gap(12).children(|ui| {
                ui.column().w_fill().gap(3).children(|ui| {
                    ui.text(crate::i18n::label!("associations")).font_semibold();
                    ui.text("mailto: · .eml").muted().text_sm();
                });
                if ui.button(crate::i18n::label!("default-apps")).clicked() {
                    self.associations = AssociationGuide::default();
                    ui.open_dialog(ASSOCIATIONS);
                }
            });
        });

        action
    }

    fn navigation(&self, ui: &mut Ui<'_>, narrow: bool, next: &mut Page) -> bool {
        let mut theme = ui.theme();
        let palette = super::Palette::for_theme(theme);
        theme.secondary = palette.nav;
        theme.background = palette.side;
        theme.font_size = theme.text_size(13.0);
        ui.with_theme(theme, |ui| {
            if narrow {
                return ui
                    .row()
                    .w_fill()
                    .h(45)
                    .px(6)
                    .items_center()
                    .gap(6)
                    .bg(palette.side)
                    .children(|ui| {
                        let back = ui
                            .button(crate::i18n::label!("return-mail"))
                            .icon(I::ArrowLeft)
                            .ghost()
                            .clicked();
                        ui.scroll().flex_row().h(33).w_fill().gap(3).children(|ui| {
                            for page in Page::ALL {
                                let button = ui.button(page.label());
                                let button = if page == self.page {
                                    button
                                } else {
                                    button.ghost()
                                };
                                if button.clicked() {
                                    *next = page;
                                }
                            }
                        });
                        back
                    });
            }
            let side = if ui.window_size().0 < 1080. { 192 } else { 216 };
            ui.column()
                .w(side)
                .h_fill()
                .bg(palette.side)
                .px(10)
                .py(12)
                .gap(3)
                .children(|ui| {
                    let back = ui
                        .button(crate::i18n::label!("return-mail"))
                        .icon(I::ArrowLeft)
                        .ghost()
                        .clicked();
                    ui.row().px(10).py(8).children(|ui| {
                        ui.text(crate::i18n::label!("settings"))
                            .text_size(18.)
                            .font_semibold();
                    });
                    for page in Page::ALL {
                        ui.sidebar_item(next, page, page.label()).icon(page.icon());
                    }
                    back
                })
        })
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        settings: &mut Settings,
        accounts: &mut [Account],
        db: &Store,
        root: &Path,
        desktop: Option<&mut crate::platform::Desktop>,
    ) -> Result<Option<PreferencesAction>> {
        if !(accounts.is_empty() && self.selected.is_empty())
            && !accounts.iter().any(|a| a.id == self.selected)
        {
            self.clear_fields();
            self.selected = accounts.first().map(|a| a.id.clone()).unwrap_or_default();
        }
        let mut job = None;
        let mut action = None;
        let mut destination = None;
        let old = (settings.autostart, settings.silent);
        let width = ui.window_size().0;
        let narrow = width < 760.;
        let theme = ui.theme();
        let background = if theme.foreground == theme.muted_foreground {
            theme.background
        } else if theme.is_dark() {
            Color::hex(0x121315)
        } else {
            Color::hex(0xf1f2f5)
        };
        let mut next = self.page;
        let mut close = false;
        let layout = if narrow { ui.column() } else { ui.row() };
        layout.fill().bg(background).children(|ui| {
            close = self.navigation(ui, narrow, &mut next);
            if next != self.page && self.apply_account(accounts, db) {
                self.page = next;
                self.clear_fields();
            }
            let padding = if narrow {
                14.
            } else {
                (width * 0.042).clamp(20., 56.)
            };
            ui.scroll().fill().items_center().children(|ui| {
                ui.column()
                    .max_w(920)
                    .w_fill()
                    .px(padding)
                    .py(if narrow { 18 } else { 20 })
                    .gap(10)
                    .children(|ui| {
                        ui.row().w_fill().items_center().children(|ui| {
                            let title = if self.space.details {
                                crate::i18n::label!("storage-details")
                            } else {
                                self.page.label()
                            };
                            ui.text(title).text_size(22.).font_semibold().w_fill();
                            if self.page == Page::Accounts {
                                let add = ui
                                    .button(crate::i18n::label!("add-account"))
                                    .icon(I::Plus)
                                    .primary()
                                    .response();
                                if std::mem::take(&mut self.focus_add) {
                                    ui.focus(&add);
                                }
                                if add.clicked() {
                                    action = Some(PreferencesAction::Configure(None));
                                }
                            } else if ui
                                .button(crate::i18n::label!("save-settings"))
                                .primary()
                                .disabled(
                                    self.buffer.as_ref().is_some_and(|b| b.value().is_none())
                                        || self.proxy.as_ref().is_some_and(|p| p.value().is_none()),
                                )
                                .clicked()
                            {
                                close = true;
                            }
                        });
                        match self.page {
                            Page::General => general(ui, settings, &mut self.quick, &mut self.font),
                            Page::Accounts => {
                                action = self.accounts_page(ui, accounts, db).or(action.take())
                            }
                            Page::Privacy => {
                                privacy(ui, settings, &mut self.diagnostic, self.busy.is_some())
                            }
                            Page::Organize => group(ui, |ui| {
                                let mut sort = self.sort;
                                ui.row().w_fill().items_center().children(|ui| {
                                    ui.text(crate::i18n::label!("current-sort")).w_fill();
                                    if ui
                                        .select(
                                            &mut sort,
                                            &[
                                                (0, crate::i18n::label!("newest-first")),
                                                (1, crate::i18n::label!("starred-first")),
                                                (2, crate::i18n::label!("highest-priority-first")),
                                            ],
                                        )
                                        .aria_label(crate::i18n::label!("current-sort"))
                                        .changed()
                                    {
                                        action = Some(PreferencesAction::Sort(sort));
                                    }
                                });
                                if accounts.is_empty() {
                                    return;
                                }
                                rule(ui);
                                if ui
                                    .button(crate::i18n::label!("manage-tags"))
                                    .icon(I::Tag)
                                    .ghost()
                                    .clicked()
                                {
                                    action = Some(PreferencesAction::Tags);
                                }
                            }),
                            Page::Reminders => group(ui, |ui| {
                                ui.switch(
                                    &mut settings.due_notify,
                                    crate::i18n::label!("due-notify"),
                                );
                                ui.text(crate::i18n::label!("due-notify-help"))
                                    .muted()
                                    .text_sm();
                                rule(ui);
                                ui.switch(&mut settings.to_tray, crate::i18n::label!("to-tray"));
                                if !accounts.is_empty()
                                    && ui
                                        .button(crate::i18n::label!("go-reminders"))
                                        .icon(I::Clock)
                                        .ghost()
                                        .clicked()
                                {
                                    action = Some(PreferencesAction::Reminders);
                                }
                            }),
                            Page::Writing => {
                                section(ui, crate::i18n::label!("local-drafts"));
                                group(ui, |ui| {
                                    ui.text(crate::i18n::label!("draft-autosave-help"));
                                });
                                if !accounts.is_empty() {
                                    section(ui, crate::i18n::label!("undo-send-settings"));
                                    group(ui, |ui| {
                                        self.select_account(ui, accounts, db);
                                        if let Some(account) =
                                            accounts.iter().find(|a| a.id == self.selected)
                                        {
                                            self.buffer
                                                .get_or_insert_with(|| {
                                                    SendBuffer::new(account.undo)
                                                })
                                                .show(ui);
                                        }
                                    });
                                }
                            }
                            Page::Notifications => {
                                self.notifications(ui, settings, accounts, db, desktop)
                            }
                            Page::Data => match self.network_and_data(ui, accounts, db, root) {
                                Some(task @ (DataAction::Clean | DataAction::Reindex)) => {
                                    let id = if matches!(task, DataAction::Clean) {
                                        self.cache_dialog.start(root, self.space.target.clone());
                                        self.space.target.clone()
                                    } else {
                                        self.selected.clone()
                                    };
                                    self.maintenance = Some((id, task));
                                    ui.open_dialog(MAINTENANCE);
                                }
                                Some(DataAction::Export) => {
                                    let id = self.space.target.clone();
                                    match db.usage(&id) {
                                        Ok(usage) => {
                                            self.local_mail =
                                                Some(LocalMail::new(id, usage, false));
                                            ui.open_dialog(removal::DIALOG);
                                        }
                                        Err(e) => {
                                            self.message =
                                                Some(crate::i18n::Notice::Error(e).into())
                                        }
                                    }
                                }
                                Some(DataAction::Diagnostic) | None => {}
                            },
                        }
                        if self.busy.is_some() {
                            ui.text(crate::i18n::label!("processing-local-data"))
                                .text_sm();
                        }
                        if let Some(message) = &self.message {
                            ui.text(message).w_fill().text_sm();
                        }
                    });
            });
        });
        if self.diagnostic.is_open(ui) {
            if let Some(folder) = self.diagnostic.show(ui) {
                destination = Some(folder);
                job = Some((String::new(), DataAction::Diagnostic));
            }
        } else if ui.is_dialog_open(ASSOCIATIONS) {
            self.associations.show(ui);
        } else if ui.is_dialog_open(MAINTENANCE) {
            if let Some((id, task)) = &self.maintenance
                && let Some(account) = accounts.iter().find(|a| a.id == *id)
            {
                let title = account.sender_label();
                let confirmed = match task {
                    DataAction::Clean => self.cache_dialog.show(ui, MAINTENANCE, &title),
                    DataAction::Reindex => ui
                        .alert_dialog(MAINTENANCE, crate::i18n::label!("reindex-title"))
                        .description(format!(
                            "{title}\n\n{}",
                            crate::i18n::label!("reindex-help")
                        ))
                        .cancel(crate::i18n::label!("cancel"))
                        .confirm(crate::i18n::label!("reindex-confirm"))
                        .confirmed(),
                    _ => return Err(Error::Conflict),
                };
                if confirmed {
                    job = self.maintenance.take();
                }
            } else {
                self.maintenance = None;
                ui.close_dialog(MAINTENANCE);
                self.message = Some(crate::i18n::Notice::Error(Error::Conflict).into());
            }
        } else if ui.is_dialog_open(removal::DIALOG) {
            if let Some(mail) = &mut self.local_mail
                && let Some(profile) = accounts.iter().find(|a| a.id == mail.account)
            {
                match mail.show(ui, profile) {
                    Some(removal::Action::Remove) => {
                        action = Some(PreferencesAction::Remove(
                            mail.account.clone(),
                            mail.usage.clone(),
                        ))
                    }
                    Some(removal::Action::Outbox) => {
                        action = Some(PreferencesAction::Outbox(mail.account.clone()))
                    }
                    Some(removal::Action::Export(folder)) => {
                        destination = Some(folder);
                        job = Some((mail.account.clone(), DataAction::Export));
                    }
                    Some(removal::Action::Pick) | None => {}
                }
            } else {
                ui.close_dialog(removal::DIALOG);
                self.message = Some(crate::i18n::Notice::Error(Error::Conflict).into());
            }
        } else if ui.input().preedit.is_empty()
            && ui.key_pressed(Key::Escape)
            && ui.take_key(Key::Escape)
        {
            if self.space.details {
                self.space.details = false;
                ui.request_repaint();
            } else {
                close = true;
            }
        }
        if close && self.apply_account(accounts, db) {
            action = Some(PreferencesAction::Close);
        }
        if old != (settings.autostart, settings.silent)
            && crate::platform::startup::set(settings.autostart, settings.silent).is_err()
        {
            (settings.autostart, settings.silent) = old;
            settings.apply_startup(crate::platform::startup::current());
            self.message = Some(
                settings
                    .startup_issue
                    .unwrap_or(crate::i18n::Notice::StartupWriteFailed)
                    .into(),
            );
        }
        let mut path = None;
        if let Some(outcome) = ui.file_dialog_outcome(removal::PICKER) {
            let id = self
                .local_mail
                .as_ref()
                .ok_or(Error::Conflict)?
                .account
                .clone();
            match outcome {
                FileDialogOutcome::Chosen(dirs) => {
                    path = dirs.first().cloned();
                    job = Some((id, DataAction::Export));
                }
                FileDialogOutcome::Unavailable => {
                    self.message = Some(crate::i18n::Notice::PickFailed.into())
                }
                _ => {}
            }
        }
        match ui.file_dialog_outcome("diagnostic") {
            Some(FileDialogOutcome::Chosen(dirs)) => {
                path = dirs.first().cloned();
                job = Some((String::new(), DataAction::Diagnostic));
            }
            Some(FileDialogOutcome::Unavailable) => {
                self.message = Some(crate::i18n::Notice::PickFailed.into())
            }
            _ => {}
        }
        if let Some((id, task)) = job {
            let selected = self.cache_dialog.selected;
            let export = self
                .local_mail
                .as_ref()
                .map(|m| (m.selected, m.selected.count(&m.usage)));
            self.cleaning_account = (matches!(task, DataAction::Clean)
                && (selected.body || selected.attachments))
                .then(|| id.clone());
            let root = root.to_owned();
            let (tx, rx) = mpsc::channel();
            self.message = None;
            self.busy = Some(rx);
            std::thread::spawn(move || {
                let result = Store::open(&root).and_then(|mut db| {
                    match task {
                        DataAction::Clean => db.clear_cache(&id, selected)?,
                        DataAction::Reindex => db.reindex(Some(&id))?,
                        DataAction::Export | DataAction::Diagnostic => {
                            let directory = path
                                .or_else(|| destination.and_then(|folder| folder.path()))
                                .ok_or(Error::Storage)?;
                            let saved = if matches!(task, DataAction::Export) {
                                let (selection, count) = export.ok_or(Error::Conflict)?;
                                db.export_account(&id, &directory, selection, count)?
                            } else {
                                crate::diagnostics::export(&db, &directory)?
                            };
                            return Ok(PreferenceResult::Export(saved));
                        }
                    }
                    Ok(crate::i18n::Notice::Completed.into())
                });
                let _ = tx.send(result);
            });
        }
        Ok(action)
    }

    pub fn update(&mut self) -> bool {
        self.font.poll();
        if let Some(rx) = &self.busy {
            match rx.try_recv() {
                Ok(done) => {
                    self.message =
                        Some(done.unwrap_or_else(|e| crate::i18n::Notice::Error(e).into()));
                }
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(_) => self.message = Some(crate::i18n::Notice::Interrupted.into()),
            }
            self.busy = None;
            self.space.refresh();
            return true;
        }
        false
    }
}
