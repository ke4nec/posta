use super::{
    cache::CacheDialog,
    diagnostic::DiagnosticExport,
    proxy::ProxyEditor,
    removal::{self, LocalMail},
    rule,
    send_buffer::SendBuffer,
    space::SpacePanel,
};
use crate::{
    account::Account,
    outbox::{Error, Result, Store},
    settings::{Mode, Settings},
    storage::Usage,
    zh,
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
            Self::General => zh::GENERAL,
            Self::Accounts => zh::ACCOUNT_SETTINGS,
            Self::Privacy => zh::READING_PRIVACY,
            Self::Organize => zh::ORGANIZE_SETTINGS,
            Self::Reminders => zh::REMINDER_SETTINGS,
            Self::Writing => zh::WRITING_SETTINGS,
            Self::Notifications => zh::NOTIFICATIONS,
            Self::Data => zh::NETWORK_DATA,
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
        .gap(12)
        .px(18)
        .py(16)
        .rounded(11)
        .border(1, theme.border)
        .bg(theme.surface)
        .children(content);
}

pub(super) fn section(ui: &mut Ui<'_>, title: &str) {
    ui.text(title).font_semibold().text_size(15.);
}

fn general(ui: &mut Ui<'_>, settings: &mut Settings) {
    section(ui, zh::APPEARANCE);
    group(ui, |ui| {
        ui.text("主题").text_sm().muted();
        if ui
            .segmented(&mut settings.mode)
            .aria_label("主题")
            .w_fill()
            .children(|s| {
                s.item(Mode::System, zh::FOLLOW_SYSTEM);
                s.item(Mode::Light, zh::LIGHT);
                s.item(Mode::Dark, zh::DARK);
            })
        {
            ui.set_appearance(settings.mode.appearance());
        }
        ui.text(zh::DENSITY).text_sm().muted();
        ui.segmented(&mut settings.compact)
            .aria_label(zh::DENSITY)
            .small()
            .w_fill()
            .children(|s| {
                s.item(false, zh::COMFORTABLE_ROWS);
                s.item(true, zh::COMPACT_ROWS);
            });
        ui.row().w_fill().items_center().children(|ui| {
            ui.text(zh::DEFAULT_ZOOM).w_fill();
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
            .aria_label(zh::DEFAULT_ZOOM);
        });
    });
    section(ui, zh::STARTUP);
    group(ui, |ui| {
        ui.row().w_fill().items_center().children(|ui| {
            ui.text("关闭主窗口时").w_fill();
            ui.select(
                &mut settings.to_tray,
                &[(false, "直接退出"), (true, "最小化到系统托盘")],
            )
            .aria_label("关闭主窗口时");
        });
        rule(ui);
        if let Some(issue) = settings.startup_issue {
            ui.text(issue).muted();
        } else {
            ui.switch(&mut settings.autostart, zh::LOGIN_STARTUP);
            if settings.autostart {
                ui.switch(&mut settings.silent, zh::STARTUP_SILENT);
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
            ui.text(zh::AUTO_READ).w_fill();
            ui.select(
                &mut settings.auto_read,
                &[(255, "关闭"), (0, "立即"), (2, "完整显示 2 秒后")],
            )
            .aria_label(zh::AUTO_READ);
        });
        rule(ui);
        ui.text(zh::VIEW_MODE).text_sm().muted();
        ui.segmented(&mut settings.prefer_plain)
            .aria_label(zh::VIEW_MODE)
            .small()
            .w_fill()
            .children(|s| {
                s.item(false, zh::HTML_FIRST);
                s.item(true, zh::PLAIN_FIRST);
            });
        rule(ui);
        ui.switch(&mut settings.block_remote, zh::BLOCK_REMOTE);
        ui.text(if settings.block_remote {
            zh::REMOTE_POLICY
        } else {
            zh::REMOTE_AUTO
        })
        .w_fill()
        .muted()
        .text_sm();
        rule(ui);
        ui.text(zh::RECEIPT_POLICY).text_sm().muted();
    });
    section(ui, "本地隐私");
    group(ui, |ui| {
        ui.text("已保存的凭据由当前用户的 Windows 凭据管理器保管。");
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
                zh::MAILTO_HELP,
                zh::MAILTO_PREVIEW,
                zh::MAILTO_SAMPLE,
            ),
            Association::Eml => (".eml", zh::EML_HELP, zh::EML_PREVIEW, zh::EML_SAMPLE),
        };
        let expanded = self.example == Some(item);
        ui.row().w_fill().gap(10).items_center().children(|ui| {
            ui.column().w_fill().gap(3).children(|ui| {
                ui.text(name).font_semibold();
                ui.text(description).text_sm().muted();
            });
            let label = if expanded {
                zh::HIDE_EXAMPLE
            } else {
                zh::VIEW_EXAMPLE
            };
            if ui
                .button(label)
                .aria_label(if expanded { zh::HIDE_EXAMPLE } else { button })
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
            .title(zh::DEFAULT_MAIL_APP)
            .children(|ui| {
                ui.column().w_fill().gap(12).children(|ui| {
                    self.row(ui, Association::Mailto);
                    rule(ui);
                    self.row(ui, Association::Eml);
                    ui.text(zh::ASSOCIATION_GUIDE).w_fill().muted();
                    if let Some(error) = self.error {
                        ui.alert(error).danger();
                    }
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.spacer();
                        if ui.button(zh::CANCEL).clicked() {
                            ui.close_dialog(ASSOCIATIONS);
                        }
                        if ui.button(zh::OPEN_DEFAULT_APPS).primary().clicked() {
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

#[derive(Default)]
pub struct Preferences {
    pub open: bool,
    suspended: bool,
    page: Page,
    pub sort: i32,
    pub busy: Option<Receiver<Result<String>>>,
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
    pub message: String,
}

impl Preferences {
    fn default_sender(&mut self, ui: &mut Ui<'_>, accounts: &mut [Account], db: &Store) {
        if accounts.len() < 2 {
            return;
        }
        let mut selected = accounts.iter().find(|a| a.primary).map(|a| a.id.clone());
        let mut options: Vec<_> = accounts
            .iter()
            .map(|account| (Some(account.id.clone()), account.sender_label()))
            .collect();
        options.push((None, zh::ASK_EACH_TIME.into()));
        ui.text(zh::DEFAULT_SENDER).text_sm().muted();
        if ui
            .select(&mut selected, &options)
            .aria_label(zh::DEFAULT_SENDER)
            .w_fill()
            .changed()
            && let Err(error) = Account::set_default_sender(accounts, db, selected.as_deref())
        {
            self.message = error.message().into();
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
                self.message = e.message().into();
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
        self.message.clear();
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
            ui.switch(&mut settings.notify, "Windows 系统通知");
            ui.switch(&mut settings.due_notify, zh::DUE_NOTIFY);
            if let Some(desktop) = desktop {
                ui.row().w_fill().gap(8).children(|ui| {
                    if ui.button(crate::zh::NOTICE).small().clicked() {
                        self.message = desktop.notify(ui.waker()).err().unwrap_or_default().into();
                    }
                    if ui.button(crate::zh::HIDE).small().clicked() {
                        if desktop.has_tray() {
                            ui.hide_window();
                        } else {
                            self.message = crate::zh::TRAY_FAILED.into();
                        }
                    }
                });
            }
        });
        section(ui, "按账户设置");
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
                        &[(false, "仅账户与数量"), (true, "发件人与主题")],
                    )
                    .aria_label(format!("{}通知预览", account.email));
                    ui.switch(&mut notify, zh::NEW_MAIL_SWITCH)
                        .aria_label(format!("{}{}", account.label, zh::NEW_MAIL_SWITCH));
                });
                if (notify, preview) != (account.notify, account.preview) {
                    let mut changed = account.clone();
                    changed.notify = notify;
                    changed.preview = preview;
                    match changed.update(db) {
                        Ok(()) => *account = changed,
                        Err(error) => self.message = error.message().into(),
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
        section(ui, zh::MAILBOXES);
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
                        "恢复同步"
                    } else {
                        "暂停"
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
                    if super::action(ui, I::Edit, &format!("{}{label}", zh::EDIT_ACCOUNT)) {
                        action = Some(PreferencesAction::Configure(Some(index)));
                    }
                    let name = format!("{}{label}", zh::MOVE_ACCOUNT_UP);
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
                    let remove = format!("移除账户{label}");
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
                            Err(e) => self.message = e.message().into(),
                        }
                    }
                });
            }
        });
        ui.text("账户排序同步应用到导航区。暂停后仍可阅读和检索本机邮件。")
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
            .aria_label(zh::ACCOUNTS)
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
        self.select_account(ui, accounts, db);
        if let Some(account) = accounts.iter().find(|a| a.id == self.selected) {
            section(ui, zh::NETWORK_PROXY);
            group(ui, |ui| {
                let proxy = self
                    .proxy
                    .get_or_insert_with(|| ProxyEditor::new(&account.incoming.proxy));
                proxy.show(ui);
                if *proxy != ProxyEditor::new(&account.incoming.proxy)
                    && ui.button(zh::RESET_PROXY).small().ghost().clicked()
                {
                    *proxy = ProxyEditor::new(&account.incoming.proxy);
                    self.message.clear();
                    ui.request_repaint();
                }
            });
        }
        section(ui, zh::LOCAL_DATA);
        if !crate::storage::enough_space(root) {
            ui.text(zh::LOW_SPACE).text_sm();
        }
        group(ui, |ui| {
            action = self
                .space
                .summary(ui, root, &self.selected, self.busy.is_some());
            rule(ui);
            self.diagnostic.row(ui, self.busy.is_some(), false);
            rule(ui);
            ui.row().w_fill().items_center().gap(12).children(|ui| {
                ui.column().w_fill().gap(3).children(|ui| {
                    ui.text(zh::ASSOCIATIONS).font_semibold();
                    ui.text("mailto: · .eml").muted().text_sm();
                });
                if ui.button(zh::DEFAULT_APPS).clicked() {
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
        theme.row_height = 34.;
        ui.with_theme(theme, |ui| {
            if narrow {
                return ui
                    .row()
                    .w_fill()
                    .h(44)
                    .px(6)
                    .items_center()
                    .gap(6)
                    .bg(palette.side)
                    .children(|ui| {
                        let back = ui
                            .button(zh::RETURN_MAIL)
                            .icon(I::ArrowLeft)
                            .ghost()
                            .clicked();
                        ui.scroll().flex_row().h(36).w_fill().gap(3).children(|ui| {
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
                .px(12)
                .py(16)
                .gap(4)
                .children(|ui| {
                    let back = ui
                        .button(zh::RETURN_MAIL)
                        .icon(I::ArrowLeft)
                        .ghost()
                        .clicked();
                    ui.row().px(10).py(12).children(|ui| {
                        ui.text(zh::SETTINGS).text_size(18.).font_semibold();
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
                (width * 0.045).clamp(20., 64.)
            };
            ui.scroll().fill().items_center().children(|ui| {
                ui.column()
                    .max_w(920)
                    .w_fill()
                    .px(padding)
                    .py(if narrow { 18 } else { 26 })
                    .gap(14)
                    .children(|ui| {
                        ui.row().w_fill().items_center().children(|ui| {
                            let title = if self.space.details {
                                zh::STORAGE_DETAILS
                            } else {
                                self.page.label()
                            };
                            ui.text(title).text_size(22.).font_semibold().w_fill();
                            if self.page == Page::Accounts {
                                if ui.button(zh::ADD_ACCOUNT).icon(I::Plus).primary().clicked() {
                                    action = Some(PreferencesAction::Configure(None));
                                }
                            } else if ui
                                .button(zh::SAVE_SETTINGS)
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
                            Page::General => general(ui, settings),
                            Page::Accounts => {
                                action = self.accounts_page(ui, accounts, db).or(action.take())
                            }
                            Page::Privacy => {
                                privacy(ui, settings, &mut self.diagnostic, self.busy.is_some())
                            }
                            Page::Organize => group(ui, |ui| {
                                let mut sort = self.sort;
                                ui.row().w_fill().items_center().children(|ui| {
                                    ui.text(zh::CURRENT_SORT).w_fill();
                                    if ui
                                        .select(
                                            &mut sort,
                                            &[
                                                (0, "时间倒序"),
                                                (1, "星标优先"),
                                                (2, "优先级从高到低"),
                                            ],
                                        )
                                        .aria_label(zh::CURRENT_SORT)
                                        .changed()
                                    {
                                        action = Some(PreferencesAction::Sort(sort));
                                    }
                                });
                                rule(ui);
                                if ui.button(zh::MANAGE_TAGS).icon(I::Tag).ghost().clicked() {
                                    action = Some(PreferencesAction::Tags);
                                }
                            }),
                            Page::Reminders => group(ui, |ui| {
                                ui.switch(&mut settings.due_notify, zh::DUE_NOTIFY);
                                ui.text("错过的提醒在下次启动或唤醒时补发一次。")
                                    .muted()
                                    .text_sm();
                                rule(ui);
                                ui.switch(&mut settings.to_tray, zh::TO_TRAY);
                                if ui.button(zh::GO_REMINDERS).icon(I::Clock).ghost().clicked() {
                                    action = Some(PreferencesAction::Reminders);
                                }
                            }),
                            Page::Writing => {
                                section(ui, "本机草稿");
                                group(ui, |ui| {
                                    ui.text("停顿 2 秒或收起写信面板时自动保存草稿。");
                                });
                                section(ui, "发送前撤销");
                                group(ui, |ui| {
                                    self.select_account(ui, accounts, db);
                                    if let Some(account) =
                                        accounts.iter().find(|a| a.id == self.selected)
                                    {
                                        self.buffer
                                            .get_or_insert_with(|| SendBuffer::new(account.undo))
                                            .show(ui);
                                    }
                                });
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
                                        Err(e) => self.message = e.message().into(),
                                    }
                                }
                                Some(DataAction::Diagnostic) | None => {}
                            },
                        }
                        if self.busy.is_some() {
                            ui.text("正在处理本机数据…").text_sm();
                        }
                        if !self.message.is_empty() {
                            ui.text(&self.message).w_fill().text_sm();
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
                        .alert_dialog(MAINTENANCE, zh::REINDEX_TITLE)
                        .description(format!("{title}\n\n{}", zh::REINDEX_HELP))
                        .cancel(zh::CANCEL)
                        .confirm(zh::REINDEX_CONFIRM)
                        .confirmed(),
                    _ => return Err(Error::Conflict),
                };
                if confirmed {
                    job = self.maintenance.take();
                }
            } else {
                self.maintenance = None;
                ui.close_dialog(MAINTENANCE);
                self.message = Error::Conflict.message().into();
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
                self.message = Error::Conflict.message().into();
            }
        } else if ui.input().preedit.is_empty() && ui.take_key(Key::Escape) {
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
            self.message = settings
                .startup_issue
                .unwrap_or(zh::STARTUP_WRITE_FAILED)
                .into();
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
                FileDialogOutcome::Unavailable => self.message = zh::PICK_FAILED.into(),
                _ => {}
            }
        }
        match ui.file_dialog_outcome("diagnostic") {
            Some(FileDialogOutcome::Chosen(dirs)) => {
                path = dirs.first().cloned();
                job = Some((String::new(), DataAction::Diagnostic));
            }
            Some(FileDialogOutcome::Unavailable) => self.message = zh::PICK_FAILED.into(),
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
            self.message.clear();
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
                            return Ok(format!("已导出到 {}", saved.display()));
                        }
                    }
                    Ok("已完成".to_owned())
                });
                let _ = tx.send(result);
            });
        }
        Ok(action)
    }

    pub fn update(&mut self) -> bool {
        if let Some(rx) = &self.busy {
            match rx.try_recv() {
                Ok(done) => {
                    self.message = done.unwrap_or_else(|e| e.message().into());
                }
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(_) => self.message = "操作中断，请核对本机数据".into(),
            }
            self.busy = None;
            self.space.refresh();
            return true;
        }
        false
    }
}
