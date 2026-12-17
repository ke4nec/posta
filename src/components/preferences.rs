use super::send_buffer::SendBuffer;
use crate::{
    account::Account,
    outbox::{Error, Result, Store},
    settings::{Mode, Settings},
    storage::Usage,
    zh,
};
use cpui::{FileDialog, Side, Ui};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver},
};

fn reading_preferences(ui: &mut Ui<'_>, settings: &mut Settings) {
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
    super::rule(ui);
    ui.text(zh::READING_PRIVACY).font_semibold();
    ui.segmented(&mut settings.prefer_plain)
        .aria_label(zh::VIEW_MODE)
        .small()
        .w_fill()
        .children(|s| {
            s.item(false, zh::HTML_FIRST);
            s.item(true, zh::PLAIN_FIRST);
        });
    ui.text(zh::REMOTE_POLICY).text_sm().muted();
    ui.text(zh::RECEIPT_POLICY).text_sm().muted();
}

pub enum AccountAction {
    MoveUp(usize),
    Remove(String, Usage),
}

#[derive(Default)]
pub struct Preferences {
    pub open: bool,
    pub busy: Option<Receiver<Result<()>>>,
    selected: String,
    buffer: Option<SendBuffer>,
    usage: Option<Usage>,
    pending: Option<(String, Usage)>,
    pub message: String,
    pick: Option<String>,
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

    fn apply_buffer(&mut self, accounts: &mut [Account], db: &Store) -> bool {
        let Some(buffer) = &self.buffer else {
            return true;
        };
        let Some(seconds) = buffer.value() else {
            return false;
        };
        let Some(account) = accounts.iter_mut().find(|p| p.id == self.selected) else {
            return false;
        };
        if account.undo != seconds {
            let mut changed = account.clone();
            changed.undo = seconds;
            if let Err(e) = changed.update(db) {
                self.message = e.message().into();
                return false;
            }
            *account = changed;
        }
        true
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        settings: &mut Settings,
        accounts: &mut [Account],
        db: &Store,
        root: &Path,
        desktop: Option<&mut crate::platform::Desktop>,
    ) -> Result<Option<AccountAction>> {
        if self.open {
            self.open = false;
            self.usage = None;
            self.buffer = None;
            self.pending = None;
            ui.open_dialog("preferences");
        }
        if !ui.is_dialog_open("preferences") {
            return Ok(None);
        }
        if !accounts.iter().any(|a| a.id == self.selected) {
            self.buffer = None;
            self.usage = None;
            self.selected = accounts.first().map(|a| a.id.clone()).unwrap_or_default();
        }
        if self.buffer.is_none() {
            self.buffer = accounts
                .iter()
                .find(|a| a.id == self.selected)
                .map(|a| SendBuffer::new(a.undo));
        }
        if self.usage.is_none() && !self.selected.is_empty() {
            self.usage = Some(db.usage(&self.selected)?);
        }
        let mut job = None;
        let mut action = None;
        let mut export = false;
        let mut diagnostic = false;
        let old = (settings.autostart, settings.silent);
        ui.sheet("preferences")
            .side(Side::Right)
            .size(440)
            .title("设置")
            .children(|ui| {
                ui.scroll().fill().gap(9).children(|ui| {
                    ui.text(crate::zh::APPEARANCE).font_semibold();
                    if ui
                        .segmented(&mut settings.mode)
                        .small()
                        .w_fill()
                        .children(|s| {
                            s.item(Mode::Light, crate::zh::LIGHT);
                            s.item(Mode::Dark, crate::zh::DARK);
                            s.item(Mode::System, crate::zh::FOLLOW_SYSTEM);
                        })
                    {
                        ui.set_appearance(settings.mode.appearance());
                    }
                    reading_preferences(ui, settings);
                    ui.text("自动已读").font_semibold();
                    ui.segmented(&mut settings.auto_read)
                        .small()
                        .w_fill()
                        .children(|s| {
                            s.item(255, "关闭");
                            s.item(0, "立即");
                            s.item(2, "2 秒");
                        });
                    super::rule(ui);
                    ui.text("常规与通知").font_semibold();
                    ui.checkbox(&mut settings.to_tray, "关闭窗口时最小化到托盘");
                    ui.checkbox(&mut settings.autostart, "登录 Windows 时启动");
                    if settings.autostart {
                        ui.checkbox(&mut settings.silent, "静默启动到托盘");
                    }
                    ui.checkbox(&mut settings.notify, "系统通知");
                    ui.checkbox(&mut settings.due_notify, "到期提醒通知");
                    if let Some(desktop) = desktop {
                        ui.row().w_fill().gap(8).children(|ui| {
                            if ui.button(crate::zh::NOTICE).small().clicked() {
                                self.message =
                                    desktop.notify(ui.waker()).err().unwrap_or_default().into();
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
                    ui.text("账户与存储").font_semibold();
                    self.default_sender(ui, accounts, db);
                    let mut choose = None;
                    if accounts.len() > 1 {
                        let palette = super::Palette::for_theme(ui.theme());
                        for (index, account) in accounts.iter().enumerate() {
                            let label = account.short_name(accounts);
                            let color = account.color.unwrap_or(index) % palette.accounts.len();
                            ui.row().w_fill().items_center().gap(8).children(|ui| {
                                ui.row()
                                    .size(7, 7)
                                    .rounded_full()
                                    .bg(palette.accounts[color]);
                                let button = ui
                                    .button(account.sender_label())
                                    .aria_label(label)
                                    .tooltip(&account.email)
                                    .w_fill()
                                    .disabled(self.busy.is_some());
                                let button = if self.selected == account.id {
                                    button
                                } else {
                                    button.ghost()
                                };
                                if button.clicked() {
                                    choose = Some(account.id.clone());
                                }
                                let name = format!("{}{}", zh::MOVE_ACCOUNT_UP, label);
                                if ui
                                    .button(&name)
                                    .icon(cpui::IconName::ChevronUp)
                                    .icon_only()
                                    .ghost()
                                    .tooltip(&name)
                                    .disabled(index == 0 || self.busy.is_some())
                                    .clicked()
                                {
                                    action = Some(AccountAction::MoveUp(index));
                                }
                            });
                        }
                    }
                    if let Some(id) = choose
                        && id != self.selected
                        && self.apply_buffer(accounts, db)
                    {
                        self.selected = id;
                        self.buffer = None;
                        self.usage = None;
                        self.message.clear();
                        ui.request_repaint();
                    }
                    if let Some(u) = &self.usage {
                        let label = accounts
                            .iter()
                            .find(|p| p.id == self.selected)
                            .map(|p| p.short_name(accounts))
                            .unwrap_or_default();
                        ui.text(label).font_semibold();
                        if let Some(buffer) = &mut self.buffer {
                            buffer.show(ui);
                        }
                        ui.text(format!(
                            "缓存 {:.2} MB · 本地邮件和草稿 {:.2} MB",
                            u.cache as f64 / 1048576.,
                            u.protected as f64 / 1048576.
                        ))
                        .text_sm();
                        ui.text(format!(
                            "POP3 {} 封 · 草稿 {} 封 · 已发送 {} 封 · 待处理 {} 封",
                            u.local, u.drafts, u.sent, u.pending
                        ))
                        .text_sm();
                        ui.text(format!(
                            "标签关联 {} 条 · 活动提醒 {} 项",
                            u.tags, u.reminders
                        ))
                        .text_sm();
                        if !crate::storage::enough_space(root) {
                            ui.text("空间不足 200 MB，已暂停自动下载").text_sm();
                        }
                        if self.busy.is_none() {
                            ui.row().w_fill().gap(5).children(|ui| {
                                if ui.button("清理缓存").small().clicked() {
                                    job = Some("clean");
                                }
                                if ui.button("重建索引").small().clicked() {
                                    job = Some("index");
                                }
                                if ui.button("导出 EML").small().clicked() {
                                    export = true;
                                }
                            });
                            ui.text(
                                "EML 仅包含邮件和附件。移除账户会删除本机副本、标签关联和提醒。",
                            )
                            .text_sm()
                            .muted();
                            if u.pending > 0 {
                                ui.text("请先在发件箱处理待发任务").text_sm();
                            }
                            if ui
                                .button("移除账户")
                                .danger()
                                .disabled(u.pending > 0)
                                .clicked()
                            {
                                self.pending = Some((self.selected.clone(), u.clone()));
                                ui.open_dialog("remove-account");
                            }
                        }
                    }
                    if self.busy.is_some() {
                        ui.text("正在处理本机数据…").text_sm();
                    }
                    if !self.message.is_empty() {
                        ui.text(&self.message).text_sm();
                    }
                    if ui
                        .button("导出脱敏诊断")
                        .ghost()
                        .disabled(self.busy.is_some())
                        .clicked()
                    {
                        diagnostic = true;
                    }
                    ui.text("安装后可在 Windows 默认应用中为 .eml 和 mailto 选择 Posta。")
                        .muted()
                        .text_sm();
                });
                if ui
                    .button("完成设置")
                    .primary()
                    .w_fill()
                    .disabled(self.buffer.as_ref().is_some_and(|b| b.value().is_none()))
                    .clicked()
                    && self.apply_buffer(accounts, db)
                {
                    ui.close_dialog("preferences");
                }
            });
        if old != (settings.autostart, settings.silent)
            && crate::platform::startup(settings.autostart, settings.silent).is_err()
        {
            (settings.autostart, settings.silent) = old;
            self.message = "设置登录启动失败，请检查当前用户权限".into();
        }
        if let Some((id, usage)) = &self.pending
            && let Some(account) = accounts.iter().find(|p| p.id == *id)
            && ui.alert_dialog("remove-account", format!("移除 {}？", account.email))
                .description(format!("将删除本机 POP3 邮件 {} 封、草稿 {} 封、已发送 {} 封、标签关联 {} 条和活动提醒 {} 项。",
                    usage.local, usage.drafts, usage.sent, usage.tags, usage.reminders))
                .cancel("取消").confirm("移除账户").danger().confirmed()
        {
            action = self.pending.take().map(|(id, usage)| AccountAction::Remove(id, usage));
        }
        if diagnostic || export {
            self.pick = Some(self.selected.clone());
            ui.show_file_dialog(
                if export {
                    "export-account"
                } else {
                    "diagnostic"
                },
                FileDialog::open_folder(),
            );
        }
        let mut path = None;
        for (dialog, task) in [("export-account", "export"), ("diagnostic", "diagnostic")] {
            if let Some(dir) = ui
                .file_dialog_result(dialog)
                .and_then(|v| v.first().cloned())
            {
                path = Some(dir);
                job = Some(task);
            }
        }
        if let Some(task) = job {
            let id = if path.is_some() {
                self.pick.take().ok_or(Error::Conflict)?
            } else {
                self.selected.clone()
            };
            let root = root.to_owned();
            let (tx, rx) = mpsc::channel();
            self.busy = Some(rx);
            std::thread::spawn(move || {
                let result = Store::open(&root).and_then(|mut db| match task {
                    "clean" => db.clear_cache(&id),
                    "index" => db.reindex(Some(&id)),
                    "export" => db.export_account(&id, &path.ok_or(Error::Invalid)?),
                    _ => crate::storage::diagnostic(&root, &path.ok_or(Error::Invalid)?),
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
                    self.message = done.err().map(|e| e.message()).unwrap_or("已完成").into()
                }
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(_) => self.message = "操作中断，请核对本机数据".into(),
            }
            self.busy = None;
            self.usage = None;
            return true;
        }
        false
    }
}
