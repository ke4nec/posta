use super::mail_actions::MailAction;
use crate::{
    organize::{Change, Location, TrashBatch},
    outbox::{Error, Result, Store, millis},
    sync::{Record, decode_folder},
    zh,
};
use cpui::{Color, Place, Ui};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

pub struct Selection<'a> {
    pub messages: Vec<&'a Record>,
    pub profiles: &'a [crate::account::Account],
}

enum Tool {
    Mail(MailAction),
    Move(String),
    Select,
    Cancel,
    Back,
}

impl Selection<'_> {
    fn folder_menu(&self, ui: &mut Ui<'_>, store: &Store) -> Result<Option<Tool>> {
        let Some(first) = self.messages.first() else {
            return Ok(None);
        };
        let sources: HashSet<_> = self.messages.iter().map(|r| r.folder.as_str()).collect();
        let mut available = false;
        let mut target = None;
        for (account, folder) in store.folders()? {
            if account != first.account || sources.contains(folder.as_str()) {
                continue;
            }
            available = true;
            if ui
                .menu_item(format!("移至 {}", decode_folder(&folder)))
                .clicked()
            {
                target = Some(Tool::Move(folder));
            }
        }
        if !available {
            ui.menu_item(zh::NO_TARGET_FOLDER).disabled(true);
        }
        Ok(target)
    }

    fn controls(&self, ui: &mut Ui<'_>, store: &Store, batch: bool) -> Result<Option<Tool>> {
        let messages = &self.messages;
        let accounts: HashSet<_> = messages.iter().map(|r| r.account.as_str()).collect();
        let can_star = messages.iter().any(|r| r.star_writable);
        let can_restore = messages.iter().all(|r| r.junk || r.trash);
        let can_trash = messages.iter().all(|r| !r.trash);
        let empty = messages.is_empty();
        let mixed = accounts.len() > 1;
        let mut precise = !empty;
        for account in &accounts {
            precise &= store.precise(account)?;
        }
        let mut tool = None;
        ui.flow().w_fill().gap(5).items_center().children(|ui| {
            if !batch && ui.button("多选").small().clicked() {
                tool = Some(Tool::Select);
            }
            for (label, action) in [
                (
                    if batch { zh::MARK_READ } else { "已读" },
                    MailAction::Read(true),
                ),
                (
                    if batch { zh::MARK_UNREAD } else { "未读" },
                    MailAction::Read(false),
                ),
                (zh::ADD_STAR, MailAction::Star(true)),
                (zh::REMOVE_STAR, MailAction::Star(false)),
                (zh::BATCH_TAGS, MailAction::Tags),
                (zh::MAIL_PRIORITY, MailAction::Tags),
                ("归档", MailAction::Archive),
                ("垃圾邮件", MailAction::Junk),
                ("移至回收站", MailAction::Trash),
                ("移回收件箱", MailAction::Restore),
            ] {
                if (!batch && matches!(action, MailAction::Tags))
                    || (action == MailAction::Restore && (!can_restore || empty))
                    || (action == MailAction::Junk && can_restore && !empty)
                    || (action == MailAction::Trash && !can_trash)
                {
                    continue;
                }
                let disabled = empty || (!can_star && matches!(action, MailAction::Star(_)));
                let button = ui.button(label).disabled(disabled);
                let button = if batch {
                    button.outline()
                } else {
                    button.small()
                };
                if button.clicked() {
                    tool = Some(Tool::Mail(action));
                }
            }
            let button = ui
                .button(zh::TARGET_FOLDER)
                .icon(cpui::IconName::Folder)
                .disabled(empty || mixed);
            let trigger = if batch {
                button.outline()
            } else {
                button.small()
            }
            .response();
            if !mixed
                && !empty
                && let Some(folder) = ui
                    .dropdown_menu(&trigger)
                    .children(|ui| self.folder_menu(ui, store))
                    .transpose()?
                    .flatten()
            {
                tool = Some(folder);
            }
            if ui
                .button("永久删除")
                .small()
                .danger()
                .disabled(!precise)
                .clicked()
            {
                tool = Some(Tool::Mail(MailAction::Delete));
            }
            Ok::<_, Error>(())
        })?;
        if mixed {
            super::Banner::Warning.show(ui, zh::MIXED_MOVE, None);
        }
        if messages.iter().any(|r| !r.star_writable) {
            ui.text(if can_star {
                zh::STAR_SELECTION_LOCKED
            } else {
                zh::STAR_LOCKED
            })
            .text_sm()
            .muted()
            .w_fill();
        }
        if !empty && !precise {
            ui.text(zh::NO_EXACT_DELETE).text_sm().muted().w_fill();
        }
        Ok(tool)
    }

    fn panel(&self, ui: &mut Ui<'_>, store: &Store) -> Result<Option<Tool>> {
        let narrow = ui.window_size().0 < 760.;
        let padding = if narrow {
            14.
        } else {
            (ui.window_size().0 * 0.032).min(50.)
        };
        let mut tool = None;
        ui.column()
            .fill()
            .px(padding)
            .pt(if narrow { 18 } else { 24 })
            .gap(8)
            .children(|ui| {
                ui.row().w_fill().items_center().gap(5).children(|ui| {
                    if narrow && ui.button(zh::BACK).ghost().small().clicked() {
                        tool = Some(Tool::Back);
                    }
                    ui.text(zh::batch_title(self.messages.len()))
                        .w_fill()
                        .truncate()
                        .font_semibold()
                        .text_size(if narrow { 18 } else { 22 });
                    if ui.button(zh::CANCEL_SELECTION).ghost().clicked() {
                        tool = Some(Tool::Cancel);
                    }
                });
                ui.row().pt(12).children(|ui| {
                    ui.text(zh::ORGANIZE_MAIL)
                        .text_size(13)
                        .font_semibold()
                        .muted();
                });
                let action = self.controls(ui, store, true)?;
                if action.is_some() {
                    tool = action;
                }
                ui.list(self.messages.len())
                    .row_height(64)
                    .fill()
                    .row_key(|row| self.messages[row].key)
                    .show(|ui, row| {
                        let message = self.messages[row];
                        ui.column().fill().children(|ui| {
                            ui.row().fill().items_center().gap(12).children(|ui| {
                                ui.column().w_fill().gap(3).children(|ui| {
                                    ui.text(&message.subject)
                                        .w_fill()
                                        .truncate()
                                        .font_semibold()
                                        .tooltip(&message.subject);
                                    ui.text(&message.name).w_fill().truncate().text_sm().muted();
                                });
                                if let Some((index, profile)) = self
                                    .profiles
                                    .iter()
                                    .enumerate()
                                    .find(|(_, a)| a.id == message.account)
                                {
                                    super::account(
                                        ui,
                                        profile.color.unwrap_or(index),
                                        profile.short_name(self.profiles),
                                    );
                                }
                            });
                            super::rule(ui);
                        });
                    });
                Ok(tool)
            })
    }
}

enum NoticeAction {
    Undo,
    Dismiss,
}

fn undo_notice(ui: &mut Ui<'_>, count: usize, seconds: i64, shown: f32) -> Option<NoticeAction> {
    let (width, height) = ui.window_size();
    let narrow = width < 760.;
    let extra_digits = count.ilog10() as f32;
    let preferred = if narrow {
        274. + extra_digits * 8.
    } else {
        304. + extra_digits * 9.
    };
    let w = (width * 0.95).min(preferred);
    let h = if narrow { 42. } else { 46. };
    let mut theme = ui.theme();
    let contrast = theme.muted_foreground == theme.foreground;
    let dark = theme.is_dark();
    let mut background = theme.surface;
    let mut border = theme.foreground;
    let mut link = theme.foreground;
    if !contrast {
        background = Color::hex(if dark { 0x38383a } else { 0x303032 });
        border = Color::hex(0x525255);
        theme.foreground = Color::hex(0xffffff);
        theme.secondary = Color::hex(0x464649);
        link = Color::hex(0x9acbff);
    }
    ui.with_theme(theme, |ui| {
        ui.overlay(Place::At(
            (width - w) / 2.,
            height - h - 26. + (1. - shown) * 6.,
        ))
        .size(w, h)
        .opacity(shown)
        .bg(background)
        .rounded(10)
        .when(dark || contrast, |bar| bar.border(1, border))
        .shadow_lg()
        .children(|ui| {
            ui.row()
                .fill()
                .items_center()
                .px(if narrow { 8 } else { 15 })
                .gap(6)
                .children(|ui| {
                    ui.icon(cpui::IconName::Check).size(17);
                    ui.text(zh::trash_countdown(count, seconds))
                        .text_size(if narrow { 12 } else { 14 })
                        .w_fill()
                        .truncate();
                    let mut action_theme = theme;
                    action_theme.foreground = link;
                    if ui.with_theme(action_theme, |ui| {
                        ui.button(zh::UNDO_TRASH)
                            .aria_label(zh::UNDO_TRASH_LABEL)
                            .small()
                            .ghost()
                            .clicked()
                    }) {
                        return Some(NoticeAction::Undo);
                    }
                    if ui
                        .button(zh::DISMISS_TRASH)
                        .icon(cpui::IconName::Close)
                        .icon_only()
                        .small()
                        .ghost()
                        .tooltip(zh::DISMISS_TRASH)
                        .clicked()
                    {
                        return Some(NoticeAction::Dismiss);
                    }
                    None
                })
        })
    })
}

struct TrashNotice {
    batch: TrashBatch,
    dismissed: bool,
}

#[derive(Default)]
pub struct Organizer {
    pub selecting: bool,
    pub panel_open: bool,
    pub keys: HashSet<i64>,
    trash_notices: Vec<TrashNotice>,
    pub issues: Vec<(i64, String, String)>,
    pub expanded: bool,
    pub anchor: Option<i64>,
    pub request: Option<(i64, MailAction)>,
    folder_panel: bool,
    pub editing_folder: bool,
    account: String,
    folder: String,
    name: String,
    conflicts: bool,
    confirm: Vec<(i64, Location)>,
    viewing: Option<i64>,
    since: Option<Instant>,
    pub summary: String,
}

impl Organizer {
    pub fn trash_notice(&mut self, ui: &mut Ui<'_>, store: &mut Store) -> Result<bool> {
        let stamp = millis();
        let notice = self
            .trash_notices
            .last_mut()
            .filter(|notice| !notice.dismissed && notice.batch.deadline_ms > stamp);
        let shown = ui.animate_with(
            "trash-notice",
            if notice.is_some() { 1. } else { 0. },
            super::transition(),
        );
        let Some(notice) = notice else {
            return Ok(false);
        };
        let batch = &notice.batch;
        let remaining = batch.deadline_ms - stamp;
        let seconds = (remaining + 999) / 1000;
        ui.request_repaint_after(Duration::from_millis(((remaining - 1) % 1000 + 1) as u64));
        let event = ui.key(("trash", batch.deadline_ms), |ui| {
            undo_notice(ui, batch.len(), seconds, shown)
        });
        match event {
            Some(NoticeAction::Undo) => {
                let removed = store.undo_trash(batch)?;
                self.summary = zh::trash_undone(removed, batch.len());
                self.trash_notices.pop();
                ui.request_repaint();
                Ok(true)
            }
            Some(NoticeAction::Dismiss) => {
                notice.dismissed = true;
                ui.request_repaint();
                Ok(false)
            }
            None => Ok(false),
        }
    }

    pub fn expire_trash(&mut self, stamp: i64) -> bool {
        let before = self.trash_notices.len();
        self.trash_notices
            .retain(|notice| notice.batch.due() > stamp);
        self.trash_notices.len() != before
    }

    pub fn start_selection(&mut self) {
        self.expanded = false;
        self.selecting = true;
        self.interrupt_reading();
    }

    pub fn clear_selection(&mut self) {
        self.panel_open = false;
        self.selecting = false;
        self.keys.clear();
        self.anchor = None;
    }

    pub fn interrupt_reading(&mut self) {
        self.viewing = None;
        self.since = None;
    }

    pub fn create_folder(&mut self, account: Option<&str>) {
        self.folder_panel = true;
        self.account = account.unwrap_or_default().to_owned();
        self.folder.clear();
        self.name.clear();
    }

    pub fn toggle_folders(&mut self, record: Option<&Record>) {
        self.folder_panel = !self.folder_panel;
        if let Some(r) = record {
            self.account.clone_from(&r.account);
            self.folder.clone_from(&r.folder);
        }
    }

    fn folders(&mut self, ui: &mut Ui<'_>, store: &mut Store) -> Result<bool> {
        let profiles = crate::account::Account::load(store)?;
        let folders = store.folders()?;
        let mut request = None;
        let mut confirmation = None;
        let mut map = None;
        if !profiles.iter().any(|p| p.id == self.account)
            && let Some(first) = profiles.first()
        {
            self.account.clone_from(&first.id);
            self.folder.clear();
        }
        ui.row().w_fill().px(12).gap(5).children(|ui| {
            for p in &profiles {
                if ui.button(p.short_name(&profiles)).ghost().small().clicked() {
                    self.account = p.id.clone();
                    self.folder.clear();
                    self.name.clear();
                }
            }
        });
        let Some(profile) = profiles.iter().find(|p| p.id == self.account) else {
            return Ok(false);
        };
        let account = &self.account;
        let precise = store.precise(account)?;
        if let Some(task) = store.folder_task(account)? {
            ui.row()
                .w_fill()
                .px(12)
                .gap(6)
                .items_center()
                .children(|ui| {
                    ui.text(format!(
                        "{} · {}",
                        profile.short_name(&profiles),
                        decode_folder(&task.folder)
                    ))
                    .truncate();
                    match task.state.as_str() {
                        "preview" => {
                            let suffix = if task.operation == "remove" {
                                " 并移除文件夹"
                            } else {
                                ""
                            };
                            ui.text(format!("永久删除 {} 封{suffix}？", task.count))
                                .text_sm();
                            if ui.button("取消").small().clicked() {
                                confirmation = Some(false);
                            }
                            if ui.button("核对并删除").small().danger().clicked() {
                                ui.open_dialog("clear-folder");
                            }
                            if ui
                                .alert_dialog(
                                    "clear-folder",
                                    format!("永久删除 {} 封{suffix}？", task.count),
                                )
                                .description(format!(
                                    "{} · {}",
                                    profile.short_name(&profiles),
                                    decode_folder(&task.folder)
                                ))
                                .cancel("取消")
                                .confirm("永久删除")
                                .danger()
                                .confirmed()
                            {
                                confirmation = Some(true);
                            }
                        }
                        "failed" => {
                            ui.text("操作中断，请同步后核对").text_sm();
                            if ui.button("知道了").small().clicked() {
                                confirmation = Some(false);
                            }
                        }
                        _ => {
                            ui.text("正在核对文件夹…").text_sm();
                        }
                    }
                });
            if let Some(accept) = confirmation {
                store.confirm_folder(account, accept)?;
                return Ok(true);
            }
            return Ok(false);
        }
        ui.scroll().w_fill().max_h(86).px(12).children(|ui| {
            if ui.button("收件箱").small().ghost().clicked() {
                self.folder = "INBOX".into();
            }
            for (a, name) in &folders {
                if a == account && ui.button(decode_folder(name)).small().ghost().clicked() {
                    self.folder = name.clone();
                }
            }
        });
        let folder = &self.folder;
        if !folder.is_empty() {
            let pinned: bool = store.0.query_row(
                "SELECT EXISTS(SELECT 1 FROM pins WHERE account=?1 AND name=?2)",
                rusqlite::params![account, folder],
                |row| row.get(0),
            )?;
            let change = ui.row().w_fill().px(12).gap(4).children(|ui| {
                if ui
                    .button(if pinned {
                        "取消固定"
                    } else {
                        "固定文件夹"
                    })
                    .small()
                    .ghost()
                    .clicked()
                {
                    return Some(store.pin(account, folder, !pinned));
                }
                if pinned && ui.button("置顶").small().ghost().clicked() {
                    return Some(store.reorder(None, Some((account, folder))));
                }
                None
            });
            if let Some(result) = change {
                result?;
                return Ok(true);
            }
        }
        let selected = !folder.is_empty() && folder != "INBOX";
        let custom = selected && !store.special(account, folder)?;
        let clearable = ["junk", "trash"]
            .iter()
            .any(|r| store.role(account, r).is_ok_and(|n| n == *folder));
        ui.row()
            .w_fill()
            .px(12)
            .gap(6)
            .items_center()
            .children(|ui| {
                ui.text(format!(
                    "{} · {}",
                    profile.short_name(&profiles),
                    decode_folder(folder)
                ))
                .truncate()
                .text_sm();
                if !profile.pop {
                    self.editing_folder = ui
                        .text_input(&mut self.name)
                        .placeholder("文件夹名称")
                        .w_fill()
                        .response()
                        .focused();
                    if ui.button("新建").small().clicked() {
                        request = Some("create");
                    }
                    if custom {
                        if ui.button("重命名").small().clicked() {
                            request = Some("rename");
                        }
                        if ui.button("删除文件夹").small().disabled(!precise).clicked() {
                            request = Some("remove");
                        }
                    }
                }
                if clearable && ui.button("清空").small().disabled(!precise).clicked() {
                    request = Some("clear");
                }
            });
        if !precise {
            ui.text("服务器缺少精确清除能力，已停用永久删除和清空")
                .text_sm()
                .muted();
        }
        if custom {
            ui.row().w_fill().px(12).gap(6).children(|ui| {
                for (role, label) in [
                    ("trash", "回收站"),
                    ("archive", "归档"),
                    ("junk", "垃圾邮件"),
                    ("drafts", "草稿"),
                    ("sent", "已发送"),
                ] {
                    if store.role(account, role).is_err()
                        && ui.button(format!("设为{label}")).small().clicked()
                    {
                        map = Some(role);
                    }
                }
            });
        }
        if let Some(role) = map {
            store.map_role(account, folder, role)?;
            return Ok(true);
        }
        if let Some(operation) = request {
            store.request_folder(account, folder, operation, &self.name)?;
            self.name.clear();
            return Ok(true);
        }
        Ok(false)
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        store: &mut Store,
        record: Option<&Record>,
        selection: Selection<'_>,
        rendered: bool,
        auto: &mut u8,
    ) -> Result<bool> {
        let mut changed = false;
        let mut change = None;
        let mut role = None;
        let request = self.request.take();
        let mut action = request.map(|(_, action)| action);
        let mut delete = false;
        let mut resolve = None;
        let mut redo = None;
        let key = record.map(|r| r.key);
        if self.viewing != key || !rendered || self.selecting {
            self.viewing = if rendered && !self.selecting {
                key
            } else {
                None
            };
            self.since = self.viewing.map(|_| Instant::now());
        }
        if request.is_none()
            && self.confirm.is_empty()
            && let Some(since) = self.since
            && *auto != 255
            && record.is_some_and(|r| r.unread)
        {
            let delay = Duration::from_secs(u64::from(*auto));
            if since.elapsed() >= delay {
                change = Some(Change::Read(true));
                self.since = None;
            } else {
                ui.request_repaint_after(delay.saturating_sub(since.elapsed()));
            }
        }
        self.editing_folder = false;
        if self.expanded || self.folder_panel || !self.issues.is_empty() || !self.summary.is_empty()
        {
            ui.row()
                .w_fill()
                .items_center()
                .px(12)
                .gap(6)
                .children(|ui| {
                    if self.expanded && ui.button("收起整理").small().ghost().clicked() {
                        self.expanded = false;
                        self.clear_selection();
                        self.summary.clear();
                    }
                    if self.folder_panel && ui.button("收起文件夹").small().ghost().clicked() {
                        self.folder_panel = false;
                    }
                    if !self.issues.is_empty()
                        && ui
                            .button(format!("同步冲突 {}", self.issues.len()))
                            .small()
                            .clicked()
                    {
                        self.conflicts = !self.conflicts;
                    }
                    if !self.summary.is_empty() {
                        ui.text(&self.summary).w_fill().truncate().text_sm().muted();
                        if super::action(ui, cpui::IconName::Close, "关闭操作提示") {
                            self.summary.clear();
                        }
                    }
                });
        }
        if self.folder_panel {
            changed |= self.folders(ui, store)?;
        }
        if self.conflicts {
            ui.scroll().w_fill().max_h(126).px(12).children(|ui| {
                for (id, subject, phase) in &self.issues {
                    ui.row().w_fill().gap(5).items_center().children(|ui| {
                        ui.text(subject).w_fill().truncate();
                        ui.text(match phase.as_str() {
                            "copy_only" => "服务器仅支持复制",
                            "unsupported" => "服务器无法精确删除",
                            "unmapped" => "已移动，目标位置待核对",
                            "copied" => "已复制，原件待处理",
                            _ => "原信或操作结果待核对",
                        })
                        .text_sm();
                        if phase == "copy_only" && ui.button("仅复制，保留原件").small().clicked()
                        {
                            resolve = Some((*id, true));
                        }
                        if phase == "conflict"
                            && let Some(key) = key
                            && ui.button("对选中邮件重做标记").small().clicked()
                        {
                            redo = Some((*id, key));
                        }
                        if phase != "copied" && ui.button("忽略").small().clicked() {
                            resolve = Some((*id, false));
                        }
                    });
                }
            });
        }
        let tool = if self.selecting {
            if self.panel_open || ui.window_size().0 >= 760. {
                selection.panel(ui, store)?
            } else {
                None
            }
        } else if self.expanded {
            ui.column().w_fill().px(12).pb(6).gap(4).children(|ui| {
                let tool = selection.controls(ui, store, false)?;
                ui.row().w_fill().gap(6).items_center().children(|ui| {
                    ui.text("自动已读").text_sm();
                    ui.segmented(auto).small().children(|s| {
                        s.item(255, "关闭");
                        s.item(0, "立即");
                        s.item(2, "2 秒");
                    });
                });
                Ok::<_, Error>(tool)
            })?
        } else {
            None
        };
        if let Some(tool) = tool {
            match tool {
                Tool::Select => {
                    self.start_selection();
                    change = None;
                }
                Tool::Back => self.panel_open = false,
                Tool::Cancel => self.clear_selection(),
                Tool::Move(folder) => change = Some(Change::Move(folder)),
                Tool::Mail(MailAction::Tags) => ui.open_dialog("tags"),
                Tool::Mail(command) => action = Some(command),
            }
            ui.request_repaint();
        }
        if let Some(action) = action {
            match action {
                MailAction::Read(v) => change = Some(Change::Read(v)),
                MailAction::Star(v) => change = Some(Change::Star(v)),
                MailAction::Archive => role = Some("archive"),
                MailAction::Restore => change = Some(Change::Move("INBOX".into())),
                MailAction::Trash => change = Some(Change::Trash),
                MailAction::Delete => delete = true,
                MailAction::Junk => role = Some("junk"),
                _ => return Err(Error::Invalid),
            }
        }
        if let Some((id, key)) = redo {
            store.reapply(id, key)?;
            changed = true;
        }
        if let Some((id, copy)) = resolve {
            store.resolve(id, copy)?;
            changed = true;
        }
        if change.is_none() && role.is_none() && !delete && self.confirm.is_empty() {
            return Ok(changed);
        }
        let mut targets = Vec::new();
        if self.confirm.is_empty() {
            let keys = if self.selecting {
                self.keys.iter().copied().collect()
            } else {
                request
                    .map(|(key, _)| key)
                    .or(key)
                    .into_iter()
                    .collect::<Vec<_>>()
            };
            for key in keys {
                let location = store.locate(key)?;
                if delete && !store.precise(&location.account)? {
                    self.summary = "服务器不支持精确清除".into();
                    return Ok(changed);
                }
                targets.push((key, location));
            }
            if delete {
                self.confirm = std::mem::take(&mut targets);
                if !self.confirm.is_empty() {
                    ui.open_dialog("delete-mail");
                }
            }
        }
        if !self.confirm.is_empty() {
            let mut names = Vec::new();
            let profiles = crate::account::Account::load(store)?;
            for profile in &profiles {
                let count = self
                    .confirm
                    .iter()
                    .filter(|(_, a)| a.account == profile.id)
                    .count();
                if count > 0 {
                    names.push(format!("{} {count} 封", profile.short_name(&profiles)));
                }
            }
            if ui
                .alert_dialog("delete-mail", "永久删除所选邮件？")
                .description(names.join("、"))
                .cancel("取消")
                .confirm("永久删除")
                .danger()
                .confirmed()
            {
                targets = std::mem::take(&mut self.confirm);
                delete = true;
            } else if !ui.is_dialog_open("delete-mail") {
                self.confirm.clear();
            }
        }
        if targets.is_empty() {
            return Ok(changed);
        }
        if matches!(&change, Some(Change::Move(folder)) if folder != "INBOX")
            && targets.iter().any(|t| t.1.account != targets[0].1.account)
        {
            return Err(Error::Invalid);
        }
        if matches!(change, Some(Change::Read(_))) {
            self.since = None;
        }
        let mut counts = std::collections::BTreeMap::<String, (usize, usize)>::new();
        let profiles = crate::account::Account::load(store)?;
        let trash = if matches!(change, Some(Change::Trash)) {
            Some(store.trash_batch(&targets)?)
        } else {
            None
        };
        let mut missing = trash.as_ref().is_some_and(|batch| batch.missing_mapping);
        for (key, location) in targets {
            let account = &location.account;
            let count = counts.entry(account.clone()).or_default();
            if let Some(batch) = &trash {
                if batch.contains(key) {
                    count.0 += 1;
                } else {
                    count.1 += 1;
                }
                continue;
            }
            let action = if delete {
                Change::Delete(location)
            } else if let Some(role) = role {
                match store.role(account, role) {
                    Ok(name) => Change::Move(name),
                    Err(_) => {
                        missing = true;
                        count.1 += 1;
                        continue;
                    }
                }
            } else {
                change.clone().ok_or(Error::Invalid)?
            };
            if store.change(key, action).is_ok() {
                count.0 += 1;
            } else {
                count.1 += 1;
            }
        }
        let show_trash_only =
            trash.is_some() && counts.len() == 1 && counts.values().all(|(_, failed)| *failed == 0);
        if let Some(batch) = trash
            && batch.len() > 0
        {
            self.trash_notices.push(TrashNotice {
                batch,
                dismissed: false,
            });
        }
        let automatic = action.is_none()
            && !self.expanded
            && matches!(change, Some(Change::Read(true)))
            && counts.values().all(|(_, failed)| *failed == 0);
        self.summary = counts
            .iter()
            .map(|(id, (ok, failed))| {
                let name = profiles
                    .iter()
                    .find(|p| p.id == *id)
                    .map(|p| p.short_name(&profiles))
                    .unwrap_or(id);
                format!("{name} 已受理 {ok} 封，失败 {failed} 封")
            })
            .collect::<Vec<_>>()
            .join(" · ");
        if automatic || show_trash_only {
            self.summary.clear();
        }
        if missing {
            self.folder_panel = true;
            self.summary.insert_str(0, "请先指定特殊文件夹 · ");
        }
        self.clear_selection();
        Ok(true)
    }
}
