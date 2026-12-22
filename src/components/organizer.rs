use super::mail_actions::MailAction;
use crate::{
    folders::FolderTask,
    organize::{Change, Location, TrashBatch},
    outbox::{Error, Result, Store, millis},
    settings::Settings,
    sync::{Record, decode_folder},
    zh,
};
use cpui::{Color, Place, Ui};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

pub(super) fn auto_read_options() -> [(u16, &'static str); 3] {
    [
        (Settings::AUTO_READ_OFF, crate::i18n::label!("close")),
        (
            Settings::AUTO_READ_IMMEDIATE,
            crate::i18n::label!("immediately"),
        ),
        (
            Settings::AUTO_READ_DEFAULT_MS,
            crate::i18n::label!("after-300-ms"),
        ),
    ]
}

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

/// The action a user chose in the folder menu.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FolderMenuOutcome {
    None,
    Opened,
    /// Local folder metadata (pins/order) changed; reload the snapshot without syncing.
    Changed,
    /// A folder operation was queued (or prepared for local POP3 confirmation).
    Queued,
    /// Request an immediate sync for the account owning this menu.
    Sync,
}

/// The state change produced by a folder dialog.
#[derive(Clone, PartialEq, Eq)]
pub enum FolderDialogOutcome {
    None,
    /// Local metadata or POP3 mail changed; reload the snapshot without syncing.
    Local,
    /// `folder_ops` changed; refresh task status and start pending folder work immediately.
    Queued,
    /// An IMAP clear was confirmed into `actions`; refresh only that account's worker.
    Replay(String),
}

/// A dialog that an item of the folder menu opened.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FolderDialog {
    New,
    Rename,
    Mapping,
}

/// The account a folder menu acts on and, unless empty, one of its folders as the store names it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct FolderTarget {
    pub account: String,
    pub folder: String,
}

/// The special folders of an account, in the order the design lists them.
const ROLES: [&str; 5] = ["sent", "archive", "junk", "trash", "drafts"];

/// The name of a special folder as the interface shows it.
pub fn role_label(role: &str) -> &'static str {
    match role {
        "trash" => crate::i18n::label!("trash-folder"),
        "archive" => crate::i18n::label!("archive"),
        "junk" => crate::i18n::label!("junk"),
        "drafts" => crate::i18n::label!("draft"),
        _ => crate::i18n::label!("sent"),
    }
}

/// The mappings of an account and the folders a role without one may take.
#[derive(Clone)]
struct Mapping {
    roles: Vec<(&'static str, Option<String>)>,
    candidates: Vec<(String, String)>,
}

pub(crate) fn role_opt(store: &Store, account: &str, role: &str) -> Result<Option<String>> {
    match store.role(account, role) {
        Ok(name) => Ok(Some(name)),
        Err(Error::Rejected) => Ok(None),
        Err(error) => Err(error),
    }
}

fn mapping_of(store: &Store, account: &str) -> Result<Mapping> {
    let mut roles = Vec::with_capacity(ROLES.len());
    for &role in &ROLES {
        roles.push((role, role_opt(store, account, role)?));
    }
    let mut candidates = Vec::new();
    for (owner, folder) in store.folders()? {
        if owner == account && store.can_map(account, &folder)? {
            candidates.push((folder.clone(), decode_folder(&folder).to_owned()));
        }
    }
    Ok(Mapping { roles, candidates })
}

/// The role that makes `folder` clearable from the folder or list menu, if it is trash or junk.
pub(crate) fn clearable_role(
    store: &Store,
    account: &str,
    folder: &str,
) -> Result<Option<&'static str>> {
    for role in ["trash", "junk"] {
        if role_opt(store, account, role)?.as_deref() == Some(folder) {
            return Ok(Some(role));
        }
    }
    Ok(None)
}

fn menu_item(
    ui: &mut Ui<'_>,
    label: impl std::fmt::Display,
    icon: cpui::IconName,
    danger: bool,
    reason: Option<&'static str>,
) -> bool {
    let mut item = ui.menu_item(label).icon(icon).disabled(reason.is_some());
    if danger {
        item = item.danger();
    }
    if let Some(reason) = reason {
        item = item.tooltip(reason);
    }
    item.clicked()
}

/// Opens a dialog of the folder menu. One opened from the drawer leaves the drawer behind.
fn open(ui: &mut Ui<'_>, key: &str) {
    if !ui.is_dialog_open(key) {
        ui.open_dialog(key);
        ui.close_dialog("nav");
    }
}

fn folder_error_text(error: Error) -> &'static str {
    match error {
        Error::Invalid => crate::i18n::label!("folder-name-invalid"),
        Error::Conflict => crate::i18n::label!("folder-name-taken"),
        error => error.message(),
    }
}

impl Selection<'_> {
    fn folder_menu(&self, ui: &mut Ui<'_>, store: &Store) -> Result<Option<Tool>> {
        let Some(first) = self.messages.first() else {
            return Ok(None);
        };
        let pop = self.profiles.iter().any(|p| p.id == first.account && p.pop);
        let sources: HashSet<_> = self.messages.iter().map(|r| r.folder.as_str()).collect();
        let mut available = false;
        let mut target = None;
        for (account, folder) in store.folders()? {
            if account != first.account || sources.contains(folder.as_str()) {
                continue;
            }
            available = true;
            if ui
                .menu_item(
                    crate::i18n::message("move-to-folder")
                        .arg("folder", zh::folder_name(&folder, pop))
                        .to_string(),
                )
                .clicked()
            {
                target = Some(Tool::Move(folder));
            }
        }
        if !available {
            ui.menu_item(crate::i18n::label!("no-target-folder"))
                .disabled(true);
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
            if !batch
                && ui
                    .button(crate::i18n::label!("select-multiple"))
                    .small()
                    .clicked()
            {
                tool = Some(Tool::Select);
            }
            for (label, action) in [
                (
                    if batch {
                        crate::i18n::label!("mark-read")
                    } else {
                        crate::i18n::label!("read")
                    },
                    MailAction::Read(true),
                ),
                (
                    if batch {
                        crate::i18n::label!("mark-unread")
                    } else {
                        crate::i18n::label!("unread")
                    },
                    MailAction::Read(false),
                ),
                (crate::i18n::label!("add-star"), MailAction::Star(true)),
                (crate::i18n::label!("remove-star"), MailAction::Star(false)),
                (crate::i18n::label!("batch-tags"), MailAction::Tags),
                (crate::i18n::label!("mail-priority"), MailAction::Tags),
                (crate::i18n::label!("archive"), MailAction::Archive),
                (crate::i18n::label!("junk"), MailAction::Junk),
                (crate::i18n::label!("move-to-trash"), MailAction::Trash),
                (crate::i18n::label!("move-to-inbox"), MailAction::Restore),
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
                .button(crate::i18n::label!("target-folder"))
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
                .button(crate::i18n::label!("delete-permanently"))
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
            super::Banner::Warning.show(ui, crate::i18n::label!("mixed-move"), None);
        }
        if messages.iter().any(|r| !r.star_writable) {
            ui.text(if can_star {
                crate::i18n::label!("star-selection-locked")
            } else {
                crate::i18n::label!("star-locked")
            })
            .text_sm()
            .muted()
            .w_fill();
        }
        if !empty && !precise {
            ui.text(crate::i18n::label!("no-exact-delete"))
                .text_sm()
                .muted()
                .w_fill();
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
            .pt(if narrow { 18 } else { 20 })
            .gap(7)
            .children(|ui| {
                ui.row().w_fill().items_center().gap(5).children(|ui| {
                    if narrow
                        && ui
                            .button(crate::i18n::label!("back"))
                            .ghost()
                            .small()
                            .clicked()
                    {
                        tool = Some(Tool::Back);
                    }
                    ui.text(zh::batch_title(self.messages.len()))
                        .w_fill()
                        .truncate()
                        .font_semibold()
                        .text_size(if narrow { 18 } else { 22 });
                    if ui
                        .button(crate::i18n::label!("cancel-selection"))
                        .ghost()
                        .clicked()
                    {
                        tool = Some(Tool::Cancel);
                    }
                });
                ui.row().pt(10).children(|ui| {
                    ui.text(crate::i18n::label!("organize-mail"))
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
                                    ui.text(crate::zh::subject(&message.subject))
                                        .w_fill()
                                        .truncate()
                                        .font_semibold()
                                        .tooltip(crate::zh::subject(&message.subject));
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
                                        132.0,
                                        10.5,
                                        None,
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
                        ui.button(crate::i18n::label!("undo-trash"))
                            .aria_label(crate::i18n::label!("undo-trash-label"))
                            .small()
                            .ghost()
                            .clicked()
                    }) {
                        return Some(NoticeAction::Undo);
                    }
                    if ui
                        .button(crate::i18n::label!("dismiss-trash"))
                        .icon(cpui::IconName::Close)
                        .icon_only()
                        .small()
                        .ghost()
                        .tooltip(crate::i18n::label!("dismiss-trash"))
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
    pub editing_folder: bool,
    pub folder_dialog: Option<FolderDialog>,
    /// Set with a dialog so that it opens one frame after the click that chose it.
    folder_wait: bool,
    /// The folder operation of each account, read whenever the mailbox is polled.
    pub folder_tasks: Vec<FolderTask>,
    /// A later poll can put another account's completed scan ahead of the one on screen.
    active_folder_task: Option<FolderTask>,
    /// The mail opened by a reminder and the one decision that it interrupted.
    deferred_folder_task: Option<(i64, i64)>,
    folder_target: FolderTarget,
    folder_name: String,
    folder_error: Option<Error>,
    /// The account and special folder a failed move still needs.
    assign: Option<(String, String)>,
    mapping: Option<Mapping>,
    conflicts: bool,
    confirm: Vec<(i64, Location)>,
    viewing: Option<i64>,
    since: Option<Instant>,
    pub summary: Option<Summary>,
}

impl Organizer {
    /// Returns the keys a dismissal of the notice restored, when the user undid a trash action.
    pub fn trash_notice(&mut self, ui: &mut Ui<'_>, store: &mut Store) -> Result<Option<Vec<i64>>> {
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
            return Ok(None);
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
                let restored = batch.keys().collect();
                let removed = store.undo_trash(batch)?;
                self.summary = Some(Summary::Undone(removed, batch.len()));
                self.trash_notices.pop();
                ui.request_repaint();
                Ok(Some(restored))
            }
            Some(NoticeAction::Dismiss) => {
                notice.dismissed = true;
                ui.request_repaint();
                Ok(None)
            }
            None => Ok(None),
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

    /// Opens the dialog that creates a folder, in `account` when there is one.
    pub fn new_folder(&mut self, account: Option<&str>) {
        self.resume_folder_task();
        self.close_folder_dialog();
        self.folder_target = FolderTarget {
            account: account.unwrap_or_default().to_owned(),
            folder: String::new(),
        };
        self.folder_dialog = Some(FolderDialog::New);
        self.folder_wait = true;
    }

    fn close_folder_dialog(&mut self) {
        self.folder_dialog = None;
        self.editing_folder = false;
        self.folder_wait = false;
        self.folder_error = None;
        self.folder_name.clear();
        self.mapping = None;
    }

    /// An external activation dismisses the editing UI. The scan awaiting a decision
    /// still belongs to the mailbox and resumes with the same task identity.
    pub fn dismiss_folder_dialogs(&mut self) {
        self.close_folder_dialog();
        self.assign = None;
    }

    pub fn defer_folder_task(&mut self, key: i64) {
        if let Some(task) = self.active_folder_task.take() {
            self.deferred_folder_task = Some((key, task.id));
        } else if let Some((mail, _)) = &mut self.deferred_folder_task {
            *mail = key;
        }
    }

    pub fn resume_folder_task(&mut self) {
        self.deferred_folder_task = None;
    }

    fn pinned(store: &Store, target: &FolderTarget) -> Result<bool> {
        Ok(store.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM pins WHERE account=?1 AND name=?2)",
            rusqlite::params![target.account, target.folder],
            |row| row.get(0),
        )?)
    }

    /// The account-level folder menu: creating folders and mapping special roles for `account_id`.
    pub fn account_menu(
        &mut self,
        ui: &mut Ui<'_>,
        store: &mut Store,
        account_id: &str,
        profiles: &[crate::account::Account],
    ) -> Result<FolderMenuOutcome> {
        self.resume_folder_task();
        let Some(profile) = profiles.iter().find(|p| p.id == account_id) else {
            return Ok(FolderMenuOutcome::None);
        };
        let pop = profile.pop;
        let busy = store.folder_task(account_id)?.is_some();
        let pop_reason = pop.then_some(crate::i18n::label!("pop-folders-readonly"));
        let busy_reason = busy.then_some(crate::i18n::label!("checking-folders"));
        ui.menu_label(profile.short_name(profiles));
        let paused_reason = profile.paused.then_some(crate::i18n::label!("paused"));
        if menu_item(
            ui,
            crate::i18n::label!("tray-sync"),
            cpui::IconName::Refresh,
            false,
            paused_reason,
        ) {
            return Ok(FolderMenuOutcome::Sync);
        }
        if menu_item(
            ui,
            crate::i18n::label!("create-folder"),
            cpui::IconName::Plus,
            false,
            pop_reason.or(busy_reason),
        ) {
            self.new_folder(Some(&profile.id));
            return Ok(FolderMenuOutcome::Opened);
        }
        ui.menu_separator();
        ui.menu_label(crate::i18n::label!("system-folders"));
        if menu_item(
            ui,
            crate::i18n::label!("assign-mapping"),
            cpui::IconName::Folder,
            false,
            pop_reason.or(busy_reason),
        ) {
            self.close_folder_dialog();
            self.folder_target = FolderTarget {
                account: profile.id.clone(),
                folder: String::new(),
            };
            self.folder_dialog = Some(FolderDialog::Mapping);
            self.folder_wait = true;
            return Ok(FolderMenuOutcome::Opened);
        }
        ui.menu_item(crate::i18n::label!("rename-system-folder"))
            .icon(cpui::IconName::Lock)
            .disabled(true);
        Ok(FolderMenuOutcome::None)
    }

    /// The menu for a single folder: pinning, renaming, deleting, and (when `show_clear` is set)
    /// emptying trash or junk.
    pub fn folder_menu(
        &mut self,
        ui: &mut Ui<'_>,
        store: &mut Store,
        target: &FolderTarget,
        profiles: &[crate::account::Account],
        show_clear: bool,
    ) -> Result<FolderMenuOutcome> {
        self.resume_folder_task();
        let Some(profile) = profiles.iter().find(|p| p.id == target.account) else {
            return Ok(FolderMenuOutcome::None);
        };
        let pop = profile.pop;
        let name = zh::folder_name(&target.folder, pop);
        ui.menu_label(if name.is_empty() {
            profile.short_name(profiles).to_owned()
        } else {
            format!("{name} · {}", profile.short_name(profiles))
        });
        let busy = store.folder_task(&target.account)?.is_some();
        let selected = !target.folder.is_empty();
        let custom = selected && !store.special(&target.account, &target.folder)?;
        let pinned = selected && Self::pinned(store, target)?;
        let clear = if show_clear && selected {
            clearable_role(store, &target.account, &target.folder)?
        } else {
            None
        };
        let precise = if (!pop && custom) || clear.is_some() {
            store.precise(&target.account)?
        } else {
            false
        };
        let pop_reason = pop.then_some(crate::i18n::label!("pop-folders-readonly"));
        let busy_reason = busy.then_some(crate::i18n::label!("checking-folders"));
        let folder_reason = (!selected)
            .then_some(crate::i18n::label!("select-folder-first"))
            .or_else(|| (!custom).then_some(crate::i18n::label!("system-folder-locked")));
        let pin_reason = (!selected).then_some(crate::i18n::label!("select-folder-first"));
        if menu_item(
            ui,
            if pinned {
                crate::i18n::label!("unpin")
            } else {
                crate::i18n::label!("pin-favorite")
            },
            cpui::IconName::Pin,
            false,
            pin_reason,
        ) {
            store.pin(&target.account, &target.folder, !pinned)?;
            return Ok(FolderMenuOutcome::Changed);
        }
        if pinned
            && ui
                .menu_item(crate::i18n::label!("pin-to-top"))
                .icon(cpui::IconName::Star)
                .clicked()
        {
            store.reorder(None, Some((&target.account, &target.folder)))?;
            return Ok(FolderMenuOutcome::Changed);
        }
        if menu_item(
            ui,
            crate::i18n::label!("rename"),
            cpui::IconName::Edit,
            false,
            pop_reason.or(folder_reason).or(busy_reason),
        ) {
            self.close_folder_dialog();
            self.folder_target = target.clone();
            self.folder_name = name;
            self.folder_dialog = Some(FolderDialog::Rename);
            self.folder_wait = true;
            return Ok(FolderMenuOutcome::Opened);
        }
        let delete_reason = pop_reason
            .or(folder_reason)
            .or_else(|| (!precise).then_some(crate::i18n::label!("delete-and-empty-unavailable")))
            .or(busy_reason);
        if menu_item(
            ui,
            crate::i18n::label!("delete-folder"),
            cpui::IconName::Trash,
            true,
            delete_reason,
        ) {
            store.request_folder(&target.account, &target.folder, "remove", "")?;
            return Ok(FolderMenuOutcome::Queued);
        }
        if let Some(role) = clear {
            let clear_reason = (!precise)
                .then_some(crate::i18n::label!("delete-and-empty-unavailable"))
                .or(busy_reason);
            if menu_item(
                ui,
                crate::i18n::message("empty-folder-role").arg("name", role_label(role)),
                cpui::IconName::Trash,
                true,
                clear_reason,
            ) {
                store.request_folder(&target.account, &target.folder, "clear", "")?;
                return Ok(FolderMenuOutcome::Queued);
            }
        }
        Ok(FolderMenuOutcome::None)
    }

    /// Shows the dialogs the folder menu opened and the decision a folder operation waits for.
    pub fn folder_dialogs(
        &mut self,
        ui: &mut Ui<'_>,
        store: &mut Store,
        profiles: &[crate::account::Account],
        reading: Option<i64>,
    ) -> Result<FolderDialogOutcome> {
        let mut outcome = FolderDialogOutcome::None;
        let mut merge = |next: FolderDialogOutcome| match next {
            FolderDialogOutcome::None => {}
            FolderDialogOutcome::Local => outcome = FolderDialogOutcome::Local,
            FolderDialogOutcome::Replay(account)
                if !matches!(outcome, FolderDialogOutcome::Local) =>
            {
                outcome = FolderDialogOutcome::Replay(account);
            }
            FolderDialogOutcome::Queued if matches!(outcome, FolderDialogOutcome::None) => {
                outcome = FolderDialogOutcome::Queued;
            }
            _ => {}
        };
        self.editing_folder = false;
        if self
            .deferred_folder_task
            .is_some_and(|(mail, _)| Some(mail) != reading)
        {
            // Esc belongs to the reader on the frame that restores the decision.
            ui.take_key(cpui::Key::Escape);
            self.resume_folder_task();
        }
        merge(self.folder_task_dialog(ui, store, profiles)?);
        self.assign_dialog(ui, profiles);
        // The sidebar draws before the content, so a dialog its menu just chose would open in
        // the frame of the click and read that click as one on its scrim.
        if std::mem::take(&mut self.folder_wait) {
            return Ok(outcome);
        }
        match self.folder_dialog {
            Some(FolderDialog::New | FolderDialog::Rename) => {
                open(ui, "folder-name");
                merge(self.folder_name_dialog(ui, store, profiles)?);
                if !ui.is_dialog_open("folder-name") {
                    self.close_folder_dialog();
                }
            }
            Some(FolderDialog::Mapping) => {
                open(ui, "folder-mapping");
                if self.mapping_dialog(ui, store, profiles)? {
                    merge(FolderDialogOutcome::Local);
                }
                if !ui.is_dialog_open("folder-mapping") {
                    self.close_folder_dialog();
                }
            }
            None => {}
        }
        Ok(outcome)
    }

    /// Asks whether a scanned folder may be emptied or removed, or reports an operation that
    /// stopped.
    fn folder_task_dialog(
        &mut self,
        ui: &mut Ui<'_>,
        store: &mut Store,
        profiles: &[crate::account::Account],
    ) -> Result<FolderDialogOutcome> {
        if self.active_folder_task.is_none() {
            let deferred = self.deferred_folder_task.map(|(_, id)| id);
            self.active_folder_task = self
                .folder_tasks
                .iter()
                .find(|task| task.awaits_decision() && Some(task.id) != deferred)
                .cloned();
        }
        let Some(task) = &self.active_folder_task else {
            return Ok(FolderDialogOutcome::None);
        };
        let Some(profile) = profiles
            .iter()
            .find(|p| p.id == task.account)
            .filter(|_| self.folder_tasks.contains(task))
        else {
            // Discard this frame's input along with the obsolete dialog.
            ui.close_dialog("folder-task");
            self.active_folder_task = None;
            ui.request_repaint();
            return Ok(FolderDialogOutcome::None);
        };
        let decision = ui.key(("folder-task", task), |ui| {
            Self::folder_decision(ui, task, profile, profiles)
        });
        let Some(accept) = decision else {
            return Ok(FolderDialogOutcome::None);
        };
        let result = store.confirm_folder(task, accept);
        if let Err(error) = result
            && error != Error::FolderPreviewExpired
        {
            return Err(error);
        }
        ui.close_dialog("folder-task");
        self.folder_tasks.retain(|queued| queued != task);
        let outcome = if !accept {
            FolderDialogOutcome::Queued
        } else if profile.pop {
            FolderDialogOutcome::Local
        } else if task.operation == "remove" {
            FolderDialogOutcome::Queued
        } else {
            FolderDialogOutcome::Replay(task.account.clone())
        };
        self.active_folder_task = None;
        result.map(|()| outcome)
    }

    fn folder_decision(
        ui: &mut Ui<'_>,
        task: &FolderTask,
        profile: &crate::account::Account,
        profiles: &[crate::account::Account],
    ) -> Option<bool> {
        let owner = profile.short_name(profiles).to_owned();
        let name = zh::folder_name(&task.folder, profile.pop);
        open(ui, "folder-task");
        if task.state == "failed" {
            // Keep the failure notice open until the user explicitly acknowledges it.
            let close = ui
                .dialog("folder-task")
                .title(crate::i18n::label!("operation-failed"))
                .children(|ui| {
                    ui.column().w_fill().gap(10).children(|ui| {
                        if !task.folder.is_empty() {
                            ui.text(format!("{owner} · {name}"))
                                .text_sm()
                                .muted()
                                .truncate();
                        }
                        if task.operation == "delete_empty" {
                            ui.text(
                                crate::i18n::message("folder-removal-stopped")
                                    .arg("count", task.count)
                                    .to_string(),
                            )
                            .text_sm();
                        }
                        ui.row().w_fill().justify_end().children(|ui| {
                            ui.button(crate::i18n::label!("got-it"))
                                .small()
                                .primary()
                                .clicked()
                        })
                    })
                })
                == Some(true);
            return close.then_some(false);
        }
        let remove = task.operation == "remove";
        let title = if remove {
            crate::i18n::message("delete-folder-question").arg("name", name)
        } else {
            crate::i18n::message("clear-folder-question").arg("name", name)
        }
        .to_string();
        let description = if remove {
            if task.count == 0 {
                crate::i18n::message("delete-folder-empty")
            } else {
                crate::i18n::message("delete-folder-count").arg("count", task.count)
            }
            .arg("account", owner)
            .to_string()
        } else {
            format!(
                "{} {}",
                crate::i18n::message("clear-folder-count")
                    .arg("account", owner)
                    .arg("count", task.count),
                crate::i18n::label!("clear-folder-warning")
            )
        };
        let accept = ui
            .alert_dialog("folder-task", title)
            .description(description)
            .cancel(crate::i18n::label!("cancel"))
            .confirm(if remove {
                crate::i18n::label!("delete-folder")
            } else {
                crate::i18n::label!("delete-permanently")
            })
            .danger()
            .confirmed();
        (accept || ui.dialog_dismissed("folder-task")).then_some(accept)
    }

    /// Offers to choose the special folder that a failed move still needs.
    fn assign_dialog(&mut self, ui: &mut Ui<'_>, profiles: &[crate::account::Account]) {
        let Some((account, role)) = self.assign.clone() else {
            return;
        };
        let Some(profile) = profiles.iter().find(|p| p.id == account) else {
            self.assign = None;
            return;
        };
        open(ui, "assign-folder");
        let owner = profile.short_name(profiles).to_owned();
        let role = role_label(&role);
        if ui
            .alert_dialog(
                "assign-folder",
                crate::i18n::message("assign-folder-title").arg("role", role),
            )
            .description(
                crate::i18n::message("assign-folder-body")
                    .arg("account", owner)
                    .arg("role", role),
            )
            .cancel(crate::i18n::label!("cancel"))
            .confirm(crate::i18n::label!("assign-folder-confirm"))
            .confirmed()
        {
            self.assign = None;
            self.close_folder_dialog();
            self.folder_target.account = account;
            self.folder_dialog = Some(FolderDialog::Mapping);
            self.folder_wait = true;
        } else if !ui.is_dialog_open("assign-folder") {
            self.assign = None;
        }
    }

    /// Names a new folder, or a new name for the current one.
    fn folder_name_dialog(
        &mut self,
        ui: &mut Ui<'_>,
        store: &mut Store,
        profiles: &[crate::account::Account],
    ) -> Result<FolderDialogOutcome> {
        let rename = self.folder_dialog == Some(FolderDialog::Rename);
        let accounts: Vec<_> = profiles.iter().filter(|p| !p.pop).collect();
        let title = if rename {
            crate::i18n::label!("rename-folder")
        } else {
            crate::i18n::label!("create-folder")
        };
        let Some(&first) = accounts.first() else {
            let close = ui.dialog("folder-name").title(title).children(|ui| {
                ui.column().w_fill().gap(8).children(|ui| {
                    ui.text(crate::i18n::label!("pop-folders-readonly"))
                        .text_sm()
                        .muted();
                    ui.row().w_fill().justify_end().children(|ui| {
                        ui.button(crate::i18n::label!("got-it"))
                            .small()
                            .primary()
                            .clicked()
                    })
                })
            }) == Some(true);
            if close {
                ui.close_dialog("folder-name");
            }
            return Ok(FolderDialogOutcome::None);
        };
        if !accounts.iter().any(|p| p.id == self.folder_target.account) {
            self.folder_target.account = first.id.clone();
        }
        let busy = self
            .folder_tasks
            .iter()
            .any(|task| task.account == self.folder_target.account);
        let mut close = false;
        let mut save = false;
        let danger = ui.theme().danger;
        ui.dialog("folder-name").title(title).children(|ui| {
            ui.column().w_fill().gap(8).children(|ui| {
                if !rename {
                    ui.text(crate::i18n::label!("folder-account"))
                        .text_sm()
                        .muted();
                    let current = accounts
                        .iter()
                        .copied()
                        .find(|p| p.id == self.folder_target.account)
                        .unwrap_or(first);
                    if accounts.len() > 1 {
                        let trigger = ui.button(current.short_name(profiles)).small().response();
                        ui.dropdown_menu(&trigger).children(|ui| {
                            for profile in &accounts {
                                if ui.menu_item(profile.short_name(profiles)).clicked() {
                                    self.folder_target.account = profile.id.clone();
                                    self.folder_error = None;
                                }
                            }
                        });
                    } else {
                        ui.text(current.short_name(profiles)).truncate();
                    }
                }
                let input = ui
                    .text_input(&mut self.folder_name)
                    .placeholder(crate::i18n::label!("folder-name"))
                    .aria_label(crate::i18n::label!("folder-name"))
                    .w_fill()
                    .autofocus()
                    .response();
                self.editing_folder = input.focused();
                save |= input.submitted() && !busy;
                if busy {
                    ui.text(crate::i18n::label!("checking-folders"))
                        .text_sm()
                        .muted();
                } else if let Some(error) = self.folder_error {
                    ui.text(folder_error_text(error))
                        .text_sm()
                        .text_color(danger);
                }
                ui.row().w_fill().gap(6).justify_end().children(|ui| {
                    if ui.button(crate::i18n::label!("cancel")).small().clicked() {
                        close = true;
                    }
                    if ui
                        .button(crate::i18n::label!("save-folder"))
                        .small()
                        .primary()
                        .disabled(busy || self.folder_name.trim().is_empty())
                        .clicked()
                    {
                        save = true;
                    }
                });
            });
        });
        if save && !close {
            match self.save_folder_name(store) {
                Ok(outcome) => {
                    ui.close_dialog("folder-name");
                    return Ok(outcome);
                }
                Err(error) => self.folder_error = Some(error),
            }
        }
        if close {
            ui.close_dialog("folder-name");
        }
        Ok(FolderDialogOutcome::None)
    }

    fn save_folder_name(&mut self, store: &mut Store) -> Result<FolderDialogOutcome> {
        let name = self.folder_name.trim();
        if self.folder_dialog == Some(FolderDialog::Rename) {
            if name == decode_folder(&self.folder_target.folder) {
                return Ok(FolderDialogOutcome::None);
            }
            store.request_folder(
                &self.folder_target.account,
                &self.folder_target.folder,
                "rename",
                name,
            )?;
        } else {
            store.request_folder(&self.folder_target.account, "", "create", name)?;
        }
        Ok(FolderDialogOutcome::Queued)
    }

    /// Lets an unmapped special folder take one of the account's own folders. Returns whether
    /// the mailbox changed.
    fn mapping_dialog(
        &mut self,
        ui: &mut Ui<'_>,
        store: &mut Store,
        profiles: &[crate::account::Account],
    ) -> Result<bool> {
        let accounts: Vec<_> = profiles.iter().filter(|p| !p.pop).collect();
        let Some(&first) = accounts.first() else {
            ui.close_dialog("folder-mapping");
            return Ok(false);
        };
        if !accounts.iter().any(|p| p.id == self.folder_target.account) {
            self.folder_target.account = first.id.clone();
            self.mapping = None;
        }
        let mapping = match &self.mapping {
            Some(cached) => cached.clone(),
            None => {
                let loaded = mapping_of(store, &self.folder_target.account)?;
                self.mapping = Some(loaded.clone());
                loaded
            }
        };
        let account = self.folder_target.account.clone();
        let current = accounts
            .iter()
            .copied()
            .find(|p| p.id == account)
            .unwrap_or(first);
        let mut close = false;
        let mut changed = false;
        let mut failure = None;
        ui.dialog("folder-mapping")
            .title(crate::i18n::label!("folder-mapping"))
            .children(|ui| {
                ui.column().w_fill().gap(8).children(|ui| {
                    ui.text(crate::i18n::label!("folder-account"))
                        .text_sm()
                        .muted();
                    if accounts.len() > 1 {
                        let trigger = ui.button(current.short_name(profiles)).small().response();
                        ui.dropdown_menu(&trigger).children(|ui| {
                            for profile in &accounts {
                                if ui.menu_item(profile.short_name(profiles)).clicked() {
                                    self.folder_target.account = profile.id.clone();
                                    self.mapping = None;
                                }
                            }
                        });
                    } else {
                        ui.text(current.short_name(profiles)).truncate();
                    }
                    ui.text(crate::i18n::label!("mapping-hint"))
                        .text_sm()
                        .muted();
                    for (role, mapped) in mapping.roles {
                        ui.row().w_fill().items_center().gap(6).children(|ui| {
                            ui.text(role_label(role)).w_fill();
                            match mapped {
                                Some(folder) => {
                                    let name = zh::folder_name(&folder, false);
                                    ui.text(&name).truncate().tooltip(&name);
                                }
                                None if mapping.candidates.is_empty() => {
                                    ui.text(crate::i18n::label!("unassigned")).text_sm().muted();
                                }
                                None => {
                                    let trigger = ui
                                        .button(crate::i18n::label!("unassigned"))
                                        .small()
                                        .response();
                                    let outcome = ui.dropdown_menu(&trigger).children(|ui| {
                                        for (folder, name) in &mapping.candidates {
                                            if ui.menu_item(name).clicked() {
                                                return Some(
                                                    store.map_role(&account, folder, role),
                                                );
                                            }
                                        }
                                        None
                                    });
                                    if let Some(result) = outcome.flatten() {
                                        match result {
                                            Ok(()) => {
                                                changed = true;
                                                self.mapping = None;
                                            }
                                            Err(error) => failure = Some(error),
                                        }
                                    }
                                }
                            }
                        });
                    }
                    ui.row().w_fill().justify_end().children(|ui| {
                        if ui
                            .button(crate::i18n::label!("complete"))
                            .small()
                            .primary()
                            .clicked()
                        {
                            close = true;
                        }
                    });
                });
            });
        if let Some(error) = failure {
            return Err(error);
        }
        if close {
            ui.close_dialog("folder-mapping");
        }
        Ok(changed)
    }

    /// `touched` names the mail whose records a change made, which a caller can reread in place.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        store: &mut Store,
        record: Option<&Record>,
        selection: Selection<'_>,
        rendered: bool,
        auto: &mut u16,
        touched: &mut Vec<i64>,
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
            && let Some(delay) = Settings::auto_read_delay(*auto)
            && record.is_some_and(|r| r.unread)
        {
            if since.elapsed() >= delay {
                change = Some(Change::Read(true));
                self.since = None;
            } else {
                ui.request_repaint_after(delay.saturating_sub(since.elapsed()));
            }
        }
        if self.expanded || !self.issues.is_empty() || self.summary.is_some() {
            ui.row()
                .w_fill()
                .items_center()
                .px(12)
                .gap(6)
                .children(|ui| {
                    if self.expanded
                        && ui
                            .button(crate::i18n::label!("hide-organization-tools"))
                            .small()
                            .ghost()
                            .clicked()
                    {
                        self.expanded = false;
                        self.clear_selection();
                        self.summary = None;
                    }
                    if !self.issues.is_empty()
                        && ui
                            .button(
                                crate::i18n::message("sync-conflicts")
                                    .arg("count", self.issues.len())
                                    .to_string(),
                            )
                            .small()
                            .clicked()
                    {
                        self.conflicts = !self.conflicts;
                    }
                    if let Some(summary) = &self.summary {
                        ui.text(summary).w_fill().truncate().text_sm().muted();
                        if super::action(
                            ui,
                            cpui::IconName::Close,
                            crate::i18n::label!("dismiss-action-notice"),
                        ) {
                            self.summary = None;
                        }
                    }
                });
        }
        if self.conflicts {
            ui.scroll().w_fill().max_h(126).px(12).children(|ui| {
                for (id, subject, phase) in &self.issues {
                    ui.row().w_fill().gap(5).items_center().children(|ui| {
                        ui.text(subject).w_fill().truncate();
                        ui.text(match phase.as_str() {
                            "copy_only" => crate::i18n::label!("server-only-supports-copying"),
                            "unsupported" => {
                                crate::i18n::label!("server-cannot-selectively-delete-messages")
                            }
                            "unmapped" => crate::i18n::label!("moved-check-destination"),
                            "copied" => crate::i18n::label!("copied-original-pending"),
                            _ => crate::i18n::label!("outcome-unknown"),
                        })
                        .text_sm();
                        if phase == "copy_only"
                            && ui
                                .button(crate::i18n::label!("copy-and-keep-original"))
                                .small()
                                .clicked()
                        {
                            resolve = Some((*id, true));
                        }
                        if phase == "conflict"
                            && let Some(key) = key
                            && ui
                                .button(crate::i18n::label!("reapply-flag-to-selected-messages"))
                                .small()
                                .clicked()
                        {
                            redo = Some((*id, key));
                        }
                        if phase != "copied"
                            && ui.button(crate::i18n::label!("ignore")).small().clicked()
                        {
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
                    ui.text(crate::i18n::label!("mark-as-read-automatically"))
                        .text_sm();
                    ui.segmented(auto).small().children(|s| {
                        for (value, label) in auto_read_options() {
                            s.item(value, label);
                        }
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
            touched.push(key);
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
                    self.summary = Some(Summary::Unsupported);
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
                    names.push(
                        crate::i18n::message("account-count")
                            .arg("account", profile.short_name(&profiles))
                            .arg("count", count)
                            .to_string(),
                    );
                }
            }
            if ui
                .alert_dialog(
                    "delete-mail",
                    crate::i18n::label!("permanently-delete-selected-messages"),
                )
                .description(names.join("、"))
                .cancel(crate::i18n::label!("cancel"))
                .confirm(crate::i18n::label!("delete-permanently"))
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
        let mut unassigned: Option<(String, &str)> = None;
        if let Some(batch) = &trash {
            touched.extend(batch.keys());
        }
        for (key, location) in targets {
            let account = &location.account;
            let count = counts.entry(account.clone()).or_default();
            if let Some(batch) = &trash {
                if batch.contains(key) {
                    count.0 += 1;
                } else {
                    if unassigned.is_none()
                        && batch.missing_mapping
                        && role_opt(store, account, "trash")?.is_none()
                    {
                        unassigned = Some((account.clone(), "trash"));
                    }
                    count.1 += 1;
                }
                continue;
            }
            let action = if delete {
                Change::Delete(location)
            } else if let Some(role) = role {
                match role_opt(store, account, role)? {
                    Some(name) => Change::Move(name),
                    None => {
                        missing = true;
                        unassigned = Some((account.clone(), role));
                        count.1 += 1;
                        continue;
                    }
                }
            } else {
                change.clone().ok_or(Error::Invalid)?
            };
            if store.change(key, action).is_ok() {
                count.0 += 1;
                touched.push(key);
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
        let total: usize = counts
            .values()
            .map(|(accepted, failed)| accepted + failed)
            .sum();
        let all_succeeded = !missing && counts.values().all(|(_, failed)| *failed == 0);
        let quiet_status = matches!(change, Some(Change::Read(_) | Change::Star(_)))
            && total == 1
            && all_succeeded;
        let automatic = action.is_none()
            && !self.expanded
            && matches!(change, Some(Change::Read(true)))
            && all_succeeded;
        let results = if automatic || show_trash_only || quiet_status {
            Vec::new()
        } else {
            counts
                .into_iter()
                .map(|(id, (accepted, failed))| {
                    let name = profiles
                        .iter()
                        .find(|p| p.id == id)
                        .map(|profile| profile.short_name(&profiles).to_owned())
                        .unwrap_or(id);
                    (name, accepted, failed)
                })
                .collect::<Vec<_>>()
        };
        self.summary =
            (missing || !results.is_empty()).then_some(Summary::Results { missing, results });
        if self.assign.is_none()
            && let Some((account, role)) = unassigned
        {
            self.assign = Some((account, role.to_owned()));
        }
        self.clear_selection();
        Ok(true)
    }
}

pub enum Summary {
    Undone(usize, usize),
    Unsupported,
    Results {
        missing: bool,
        results: Vec<(String, usize, usize)>,
    },
}

impl std::fmt::Display for Summary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Undone(count, total) => f.write_str(&zh::trash_undone(*count, *total)),
            Self::Unsupported => f.write_str(crate::i18n::label!(
                "server-cannot-selectively-expunge-messages"
            )),
            Self::Results { missing, results } => {
                let mut separator = "";
                if *missing {
                    f.write_str(crate::i18n::label!("assign-special-folder-first"))?;
                    separator = " · ";
                }
                for (name, accepted, failed) in results {
                    f.write_str(separator)?;
                    separator = " · ";
                    write!(
                        f,
                        "{}",
                        crate::i18n::message("action-result")
                            .arg("name", name)
                            .arg("ok", *accepted)
                            .arg("failed", *failed)
                    )?;
                }
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn summary_names_the_missing_special_folder_before_the_results() {
        let summary = Summary::Results {
            missing: true,
            results: vec![("归档".to_owned(), 3, 0), ("已发送".to_owned(), 1, 1)],
        };
        assert_eq!(
            summary.to_string(),
            "请先指定特殊文件夹 · 归档 已受理 3 封，失败 0 封 · 已发送 已受理 1 封，失败 1 封"
        );
        let summary = Summary::Results {
            missing: true,
            results: Vec::new(),
        };
        assert_eq!(summary.to_string(), "请先指定特殊文件夹");
    }
}
