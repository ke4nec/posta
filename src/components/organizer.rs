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

fn account_button(ui: &mut Ui<'_>, name: &str, width: f32) -> cpui::Response {
    let mut theme = ui.theme();
    let font = cpui::Font::ui(theme.font_size_sm);
    let padding = theme.spacing * 1.25; // CPUI small button inset.
    let line = width - 2. * padding;
    if ui.font_system().measure(font, name).ceil() <= line {
        return ui.button(name).ghost().small().response();
    }

    // Like recipient chips, let the wrapped label set the button height.
    ui.stack().w(width).children(|ui| {
        let (_, label) = ui.column().px(padding).py(4).children_with_response(|ui| {
            ui.text(name).text_sm().w(line);
        });
        theme.control_height_sm = label.rect().h.max(theme.control_height_sm);
        // The ghost button paints its hover color over the label.
        theme.muted = theme.foreground.alpha(0.09);
        ui.with_theme(theme, |ui| {
            ui.button("")
                .ghost()
                .small()
                .w_fill()
                .aria_label(name)
                .response()
        })
    })
}

fn account_picker(ui: &mut Ui<'_>, profiles: &[crate::account::Account]) -> Option<String> {
    let mut selected = None;
    ui.flow().w_fill().px(12).gap(5).children(|ui| {
        let width = ui.available_width();
        for profile in profiles {
            let name = profile.short_name(profiles);
            let button = account_button(ui, name, width);
            super::full_name_tooltip(ui, &button, name);
            if button.clicked() {
                selected = Some(profile.id.clone());
            }
        }
    });
    selected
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
                        .arg("folder", zh::folder_name(&decode_folder(&folder), pop))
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
            .pt(if narrow { 18 } else { 24 })
            .gap(8)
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
                ui.row().pt(12).children(|ui| {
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
    folder_panel: bool,
    pub editing_folder: bool,
    account: String,
    folder: String,
    name: String,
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
        if let Some(account) = account_picker(ui, &profiles) {
            self.account = account;
            self.folder.clear();
            self.name.clear();
        }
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
                        zh::folder_name(&decode_folder(&task.folder), profile.pop)
                    ))
                    .truncate();
                    match task.state.as_str() {
                        "preview" => {
                            // The question is asked in the row and again in its dialog.
                            let id = if task.operation == "remove" {
                                "delete-count-remove-folder"
                            } else {
                                "delete-count"
                            };
                            let question = crate::i18n::message(id)
                                .arg("count", task.count)
                                .to_string();
                            ui.text(question.clone()).text_sm();
                            if ui.button(crate::i18n::label!("cancel")).small().clicked() {
                                confirmation = Some(false);
                            }
                            if ui
                                .button(crate::i18n::label!("review-and-delete"))
                                .small()
                                .danger()
                                .clicked()
                            {
                                ui.open_dialog("clear-folder");
                            }
                            if ui
                                .alert_dialog("clear-folder", question)
                                .description(format!(
                                    "{} · {}",
                                    profile.short_name(&profiles),
                                    zh::folder_name(&decode_folder(&task.folder), profile.pop)
                                ))
                                .cancel(crate::i18n::label!("cancel"))
                                .confirm(crate::i18n::label!("delete-permanently"))
                                .danger()
                                .confirmed()
                            {
                                confirmation = Some(true);
                            }
                        }
                        "failed" => {
                            ui.text(crate::i18n::label!("operation-failed")).text_sm();
                            if ui.button(crate::i18n::label!("got-it")).small().clicked() {
                                confirmation = Some(false);
                            }
                        }
                        _ => {
                            ui.text(crate::i18n::label!("checking-folders")).text_sm();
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
            if ui
                .button(crate::i18n::label!("folder-inbox"))
                .small()
                .ghost()
                .clicked()
            {
                self.folder = "INBOX".into();
            }
            for (a, name) in &folders {
                if a == account
                    && ui
                        .button(zh::folder_name(&decode_folder(name), profile.pop))
                        .small()
                        .ghost()
                        .clicked()
                {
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
                        crate::i18n::label!("unpin")
                    } else {
                        crate::i18n::label!("pin-folder")
                    })
                    .small()
                    .ghost()
                    .clicked()
                {
                    return Some(store.pin(account, folder, !pinned));
                }
                if pinned
                    && ui
                        .button(crate::i18n::label!("pin-to-top"))
                        .small()
                        .ghost()
                        .clicked()
                {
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
                    zh::folder_name(&decode_folder(folder), profile.pop)
                ))
                .truncate()
                .text_sm();
                if !profile.pop {
                    self.editing_folder = ui
                        .text_input(&mut self.name)
                        .placeholder(crate::i18n::label!("folder-name"))
                        .w_fill()
                        .response()
                        .focused();
                    if ui.button(crate::i18n::label!("create")).small().clicked() {
                        request = Some("create");
                    }
                    if custom {
                        if ui.button(crate::i18n::label!("rename")).small().clicked() {
                            request = Some("rename");
                        }
                        if ui
                            .button(crate::i18n::label!("delete-folder"))
                            .small()
                            .disabled(!precise)
                            .clicked()
                        {
                            request = Some("remove");
                        }
                    }
                }
                if clearable
                    && ui
                        .button(crate::i18n::label!("empty-folder"))
                        .small()
                        .disabled(!precise)
                        .clicked()
                {
                    request = Some("clear");
                }
            });
        if !precise {
            ui.text(crate::i18n::label!("delete-and-empty-unavailable"))
                .text_sm()
                .muted();
        }
        if custom {
            ui.row().w_fill().px(12).gap(6).children(|ui| {
                for (role, label) in [
                    ("trash", crate::i18n::label!("trash-folder")),
                    ("archive", crate::i18n::label!("archive")),
                    ("junk", crate::i18n::label!("junk")),
                    ("drafts", crate::i18n::label!("draft")),
                    ("sent", crate::i18n::label!("sent")),
                ] {
                    if store.role(account, role).is_err()
                        && ui
                            .button(
                                crate::i18n::message("assign-role")
                                    .arg("label", label)
                                    .to_string(),
                            )
                            .small()
                            .clicked()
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

    /// `touched` names the mail whose records a change made, which a caller can reread in place.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        store: &mut Store,
        record: Option<&Record>,
        selection: Selection<'_>,
        rendered: bool,
        auto: &mut u8,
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
        if self.expanded || self.folder_panel || !self.issues.is_empty() || self.summary.is_some() {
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
                    if self.folder_panel
                        && ui
                            .button(crate::i18n::label!("collapse-folders"))
                            .small()
                            .ghost()
                            .clicked()
                    {
                        self.folder_panel = false;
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
        if self.folder_panel {
            changed |= self.folders(ui, store)?;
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
                        s.item(255, crate::i18n::label!("close"));
                        s.item(0, crate::i18n::label!("immediately"));
                        s.item(2, crate::i18n::label!("label-2-seconds"));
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
        let automatic = action.is_none()
            && !self.expanded
            && matches!(change, Some(Change::Read(true)))
            && counts.values().all(|(_, failed)| *failed == 0);
        let results = if automatic || show_trash_only {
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
        self.folder_panel |= missing;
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
    use cpui::{App, Ui};
    use cpui_test::{Harness, Role, Setup};

    struct AccountPickerFixture {
        profiles: Vec<crate::account::Account>,
        selected: Option<String>,
    }

    impl App for AccountPickerFixture {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if let Some(account) = account_picker(ui, &self.profiles) {
                self.selected = Some(account);
            }
        }
    }

    #[test]
    fn long_account_choices_wrap_and_remain_clickable() {
        let profiles = [
            "first.very.long.account.address.for.organizer@example.org",
            "second.very.long.account.address.for.organizer@example.org",
            "third.very.long.account.address.for.organizer@example.org",
        ]
        .map(crate::account::Account::preset)
        .to_vec();
        let first_email = profiles[0].email.clone();
        let target = profiles[2].email.clone();
        let target_id = profiles[2].id.clone();
        let mut h = Harness::with(
            Setup::new().size(360, 240),
            AccountPickerFixture {
                profiles,
                selected: None,
            },
        );
        h.settle();

        let buttons = h.all(Role::Button);
        assert_eq!(buttons.len(), 3);
        let first = h.get(Role::Button, &first_email).rect();
        let last = h.get(Role::Button, &target).rect();
        assert!(
            last.y > first.y && last.x >= 0.0 && last.x < 360.0,
            "long account buttons should wrap onto following lines within the viewport: first={first:?}, last={last:?}"
        );
        h.click(Role::Button, &target);
        h.settle();
        assert_eq!(h.app.selected.as_deref(), Some(target_id.as_str()));
    }

    #[test]
    fn account_choices_wider_than_a_line_fit_and_identify_each_account() {
        let profiles = ["org", "net"].map(|suffix| {
            crate::account::Account::preset(&format!(
                "warehouse.west.warehouse.west.warehouse.west.warehouse.west@regional-mail.example.{suffix}"
            ))
        });
        let mut h = Harness::with(
            Setup::new().size(480, 600),
            AccountPickerFixture {
                profiles: profiles.to_vec(),
                selected: None,
            },
        );
        for width in [480, 360] {
            h.resize(width, 600);
            h.settle();
            for profile in &profiles {
                let button = h.get(Role::Button, &profile.email).rect();
                assert!(
                    button.x >= 12. && button.right() <= width as f32 - 12.,
                    "{button:?}"
                );
                let label = h.get(Role::Label, &profile.email).rect();
                assert!(label.right() <= button.right() && label.bottom() <= button.bottom());
                assert!(
                    label.h > 24.,
                    "the entire email should wrap inside the button"
                );
                h.hover(Role::Button, &profile.email);
                h.advance(Duration::from_secs(1));
                h.settle();
                let frame = h.snapshot();
                let mut last_line = (label.y + label.h / 2.) as usize..label.bottom() as usize;
                assert!(
                    last_line.any(|y| {
                        let start = y * frame.width as usize + label.x as usize;
                        let line = &frame.pixels[start..start + label.w as usize];
                        line.iter().any(|&pixel| pixel != line[0])
                    }),
                    "hover must keep the distinguishing suffix visible"
                );
                let tooltip = h.only(Role::Tooltip).rect();
                assert!(h.all(Role::Label).iter().any(|label| {
                    label.name() == Some(profile.email.as_str())
                        && label.rect().y >= tooltip.y
                        && label.rect().bottom() <= tooltip.bottom()
                        && label.rect().right() <= tooltip.right()
                }));
                h.click(Role::Button, &profile.email);
                h.settle();
                assert_eq!(h.app.selected.as_ref(), Some(&profile.id));
            }
        }
    }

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
