use super::{action, file_size, rule};
use crate::zh;
use crate::{
    account::Account,
    mail::{Letter, attachment::Attachment},
    outbox::{Content, Draft, Error, Store},
};
use cpui::{FileDialog, IconName, Key, Place, Side, Ui};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

fn attachment_notice(ui: &mut Ui<'_>, files: &[Attachment], limit: Option<usize>) -> bool {
    let Some(limit) = limit else {
        return false;
    };
    // Each attachment is a separate MIME part with its own Base64 padding.
    let encoded = files
        .iter()
        .map(|file| file.data.len().div_ceil(3) * 4)
        .sum::<usize>();
    if encoded < limit - limit / 10 {
        return false;
    }
    let total = files.iter().map(|file| file.data.len()).sum();
    let exceeded = encoded > limit;
    let mut expected = file_size(encoded);
    let mut maximum = file_size(limit);
    if expected == maximum && encoded != limit {
        expected = format!("{encoded} B");
        maximum = format!("{limit} B");
    }
    let level = match encoded.cmp(&limit) {
        std::cmp::Ordering::Less => crate::i18n::label!("near"),
        std::cmp::Ordering::Equal => crate::i18n::label!("at"),
        std::cmp::Ordering::Greater => crate::i18n::label!("above"),
    };
    let notice = ui.alert(
        crate::i18n::message("size-notice")
            .arg("size", file_size(total))
            .arg("expected", expected)
            .arg("level", level)
            .arg("maximum", maximum)
            .to_string(),
    );
    if exceeded {
        notice.danger();
    } else {
        notice.warning();
    }
    exceeded
}

pub struct SenderPicker {
    pub editor: Editor,
    remember: bool,
    error: Option<&'static str>,
}

pub enum SenderChoice {
    Cancel,
    Use(usize),
}

impl SenderPicker {
    pub fn new(editor: Editor) -> Self {
        Self {
            editor,
            remember: false,
            error: None,
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        accounts: &mut [Account],
        store: &Store,
    ) -> Option<SenderChoice> {
        const KEY: &str = "choose-sender";
        if !ui.is_dialog_open(KEY) {
            ui.open_dialog(KEY);
        }
        let mut choice = None;
        let palette = super::Palette::for_theme(ui.theme());
        ui.dialog(KEY)
            .title(crate::i18n::label!("choose-sender"))
            .children(|ui| {
                ui.text(crate::i18n::label!("no-default-sender")).muted();
                ui.scroll().w_fill().max_h(320).gap(4).children(|ui| {
                    for (index, account) in accounts.iter().enumerate() {
                        let color = account.color.unwrap_or(index) % palette.accounts.len();
                        ui.row().w_fill().items_center().gap(10).children(|ui| {
                            ui.row()
                                .size(8, 8)
                                .rounded_full()
                                .bg(palette.accounts[color]);
                            ui.column().w_fill().gap(2).children(|ui| {
                                if !account.label.is_empty() && account.label != account.email {
                                    ui.text(&account.label).font_semibold().truncate();
                                }
                                ui.text(&account.email)
                                    .text_sm()
                                    .muted()
                                    .truncate()
                                    .tooltip(&account.email);
                            });
                            if ui
                                .button(crate::i18n::label!("use-sender"))
                                .aria_label(format!(
                                    "{} {}",
                                    crate::i18n::label!("use-sender"),
                                    account.email
                                ))
                                .ghost()
                                .clicked()
                            {
                                choice = Some(SenderChoice::Use(index));
                            }
                        });
                    }
                });
                if let Some(error) = self.error {
                    ui.alert(error).danger();
                }
                ui.row().items_center().w_fill().children(|ui| {
                    ui.checkbox(
                        &mut self.remember,
                        crate::i18n::label!("make-default-sender"),
                    );
                    ui.spacer();
                    if ui.button(crate::i18n::label!("cancel")).clicked() {
                        choice = Some(SenderChoice::Cancel);
                    }
                });
            });
        if let Some(SenderChoice::Use(index)) = choice
            && self.remember
        {
            let id = accounts[index].id.clone();
            if let Err(error) = Account::set_default_sender(accounts, store, Some(&id)) {
                self.error = Some(error.message());
                return None;
            }
        }
        if choice.is_some() {
            ui.close_dialog(KEY);
        } else if ui.dialog_dismissed(KEY) {
            choice = Some(SenderChoice::Cancel);
        }
        choice
    }
}

enum Confirmation {
    EmptySubject,
    Switch(String),
    Discard,
}

#[derive(Default)]
pub struct Editor {
    pub draft: Draft,
    pub account: usize,
    pub collapsed: bool,
    from_mailto: bool,
    dirty: Option<Instant>,
    saved: bool,
    editing: bool,
    warning: Option<crate::i18n::Notice>,
    confirmation: Option<Confirmation>,
    recipients: super::recipients::Recipients,
    pub restore: bool,
    pub selection: Option<std::ops::Range<usize>>,
}

impl std::ops::Deref for Editor {
    type Target = Content;
    fn deref(&self) -> &Content {
        &self.draft.content
    }
}

impl std::ops::DerefMut for Editor {
    fn deref_mut(&mut self) -> &mut Content {
        &mut self.draft.content
    }
}

impl Editor {
    pub fn resume(draft: Draft) -> Self {
        Self {
            draft,
            saved: true,
            ..Self::default()
        }
    }

    pub fn mailto(to: String, subject: String, body: String) -> Self {
        Self {
            from_mailto: true,
            draft: Draft {
                content: Content {
                    to,
                    subject,
                    body,
                    ..Content::default()
                },
                ..Draft::default()
            },
            ..Self::default()
        }
    }

    pub fn reply(mail: &Letter, profile: Option<&Account>, reply: bool, all: bool) -> Self {
        let own = profile.map(|p| p.email.as_str()).unwrap_or_default();
        let mut draft = Draft::default();
        if reply {
            let target = if mail.address.eq_ignore_ascii_case(own) {
                &mail.recipient
            } else if mail.reply_to.is_empty() {
                &mail.address
            } else {
                &mail.reply_to
            };
            let mut seen = std::collections::HashSet::from([own.to_ascii_lowercase()]);
            let mut clean = |values: &str| {
                values
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && seen.insert(s.to_ascii_lowercase()))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            draft.content.to = clean(target);
            if all {
                draft.content.cc = clean(&format!("{},{}", mail.recipient, mail.cc));
            }
            draft.content.reply_to = mail.message_id.clone();
            draft.content.references = mail.references.clone();
        } else {
            draft.files = mail.attachments.clone();
        }
        draft.content.original_account = profile.map(|p| p.id.clone());
        let prefix = if reply {
            zh::REPLY_PREFIX
        } else {
            zh::FWD_PREFIX
        };
        draft.content.subject = format!("{prefix}{}", mail.subject);
        draft.content.body = format!("\n\n> {}", mail.plain.replace('\n', "\n> "));
        Self {
            draft,
            restore: reply,
            selection: reply.then_some(0..0),
            ..Self::default()
        }
    }

    pub fn bind(&mut self, profile: &Account) {
        self.draft.content.account = profile.id.clone();
        self.from = profile.sender();
        self.signature = Self::signature_for(profile, self.original_account.is_some());
    }

    fn signature_for(profile: &Account, reply: bool) -> String {
        if (reply && profile.sign_reply) || (!reply && profile.sign_new) {
            profile.signature.clone()
        } else {
            String::new()
        }
    }

    pub fn switch_sender(&mut self, accounts: &[Account], index: usize, confirmed: bool) {
        let Some(next) = accounts.get(index) else {
            return;
        };
        let original = self.original_account.as_deref();
        let edited = accounts
            .iter()
            .find(|a| a.id == self.draft.content.account)
            .is_some_and(|a| self.signature != Self::signature_for(a, original.is_some()));
        if !confirmed && (edited || original.is_some_and(|id| id != next.id)) {
            self.confirmation = Some(Confirmation::Switch(next.id.clone()));
            return;
        }
        self.account = index;
        self.bind(next);
        self.changed();
        self.confirmation = None;
    }

    fn sender_field(&mut self, ui: &mut Ui<'_>, accounts: &[Account], sample: bool) {
        let mut current = if sample {
            Some(self.account)
        } else {
            accounts
                .iter()
                .position(|p| p.id == self.draft.content.account)
        };
        if !sample && accounts.is_empty() {
            ui.text(crate::i18n::label!("no-account")).muted();
            return;
        }
        if let Some(index) = current {
            let color = accounts.get(index).and_then(|p| p.color).unwrap_or(index);
            let palette = super::Palette::for_theme(ui.theme());
            ui.row()
                .size(7, 7)
                .rounded_full()
                .bg(palette.accounts[color % palette.accounts.len()]);
        }
        let mut choices = Vec::new();
        if sample {
            for (index, (label, email)) in zh::ACCOUNT_NAMES.iter().zip(zh::ADDRESSES).enumerate() {
                choices.push((Some(index), format!("{label} · {email}")));
            }
        } else {
            if current.is_none() {
                choices.push((None, crate::i18n::label!("choose-sender").into()));
            }
            for (index, account) in accounts.iter().enumerate() {
                choices.push((Some(index), account.sender_label()));
            }
        }
        if choices.len() == 1 {
            ui.text(&choices[0].1).w_fill().truncate();
        } else if ui
            .select(&mut current, &choices)
            .aria_label(crate::i18n::label!("change-account"))
            .disabled_options(&[None])
            .w_fill()
            .changed()
            && let Some(index) = current
        {
            if sample {
                self.account = index;
                self.restore = true;
            } else {
                self.switch_sender(accounts, index, false);
            }
        }
    }

    pub fn confirming(&self) -> bool {
        self.confirmation.is_some() && !self.collapsed
    }

    pub fn request_discard(&mut self) {
        self.collapsed = false;
        self.confirmation = Some(Confirmation::Discard);
    }

    fn changed(&mut self) {
        self.saved = false;
        self.dirty = Some(Instant::now());
        if matches!(self.confirmation, Some(Confirmation::EmptySubject)) {
            self.confirmation = None;
        }
    }

    pub fn save(&mut self, store: &mut Store) -> bool {
        if self.saved {
            return true;
        }
        match store.save(&self.draft, None) {
            Ok(()) => {
                self.dirty = None;
                self.saved = true;
                self.warning = None;
                true
            }
            Err(error) => {
                self.warning = Some(crate::i18n::Notice::Error(error));
                self.dirty = None;
                self.collapsed = false;
                false
            }
        }
    }

    pub(crate) fn attach_screenshot(&mut self, image: cpui::ClipboardImage) {
        self.draft
            .files
            .push(Attachment::new("截图.png", image.into_png()));
        self.changed();
    }

    fn attach(&mut self, paths: &[PathBuf]) {
        for path in paths {
            match std::fs::read(path) {
                Ok(bytes) => {
                    self.draft.files.push(Attachment::new(
                        &path.file_name().unwrap_or_default().to_string_lossy(),
                        bytes,
                    ));
                    self.changed();
                }
                Err(_) => self.warning = Some(crate::i18n::Notice::AttachmentRead),
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        mut store: Option<&mut Store>,
        accounts: &[Account],
        entries: &[crate::outbox::Entry],
    ) -> bool {
        let profile = accounts.iter().find(|a| a.id == self.draft.content.account);
        let initial = self.draft.content.clone();
        let was_collapsed = self.collapsed;
        let mut save_close = false;
        let mut send = false;
        let theme = ui.theme();
        let (width, height) = ui.window_size();
        let mut remove = false;
        let composing = !ui.input().preedit.is_empty();
        let active = self.editing && !self.collapsed && !composing && self.confirmation.is_none();
        let mut save_requested = active && ui.shortcut_pressed(cpui::Shortcut::command('s'));
        // Consume Ctrl+Enter before a multiline field interprets it as a line break.
        let command_enter = ui
            .input()
            .shortcuts
            .contains(&cpui::Shortcut::command(Key::Enter));
        let enter = self.editing && command_enter && ui.take_key(Key::Enter);
        let send_key = active && enter;
        self.editing = false;
        if !composing
            && !self.collapsed
            && ui.key_pressed(Key::Escape)
            && self.confirmation.take().is_none()
        {
            self.collapsed = true;
        }
        if let Some(paths) = ui.file_dialog_result("attach") {
            self.attach(paths);
        }
        if !self.collapsed {
            self.attach(ui.dropped_files());
            if !composing && ui.shortcut_pressed(cpui::Shortcut::command('v')) {
                let paths = crate::platform::clipboard_files();
                if !paths.is_empty() {
                    self.attach(&paths);
                } else if let Some(image) = ui.clipboard_image() {
                    self.attach_screenshot(image);
                }
            }
            if let Some(path) = ui
                .file_dialog_result("save-draft")
                .and_then(|paths| paths.first())
            {
                self.warning = Some(if self.draft.export(path).is_ok() {
                    crate::i18n::Notice::ExportedDraft
                } else {
                    crate::i18n::Notice::DraftSaveFailed
                });
            }
        }
        let field_width = if crate::i18n::english() { 70. } else { 42. };
        let full = !self.collapsed && width < super::MailLayout::TWO_PANE_WIDTH;
        let right = if full { 0.0 } else { 18.0 };
        let bottom = if full || self.collapsed { 0.0 } else { 16.0 };
        let available_width = width - 2.0 * right;
        // Keep the title bar and window controls accessible on small screens.
        let available_height = height - super::MailLayout::TITLE_BAR_HEIGHT - bottom;
        let (w, h) = if self.collapsed {
            (available_width.min(348.0), 46.0)
        } else if full {
            (width, available_height)
        } else {
            (available_width.min(620.0), available_height.min(552.0))
        };
        ui.overlay(Place::Edge(Side::Bottom))
            .offset(width - w - right, -bottom)
            .size(w, h)
            .bg(theme.background)
            .when(!full, |panel| {
                panel
                    .border(1, theme.border.mix(theme.muted_foreground, 0.16))
                    .shadow_lg()
            })
            .when(self.collapsed, |panel| panel.rounded_t(10))
            .when(!full && !self.collapsed, |panel| panel.rounded(13))
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(46)
                    .px(16)
                    .items_center()
                    .gap(6)
                    .children(|ui| {
                        let icon = if self.collapsed {
                            IconName::FileText
                        } else {
                            IconName::Edit
                        };
                        ui.icon(icon)
                            .size(16)
                            .text_color(super::Palette::for_theme(theme).accent);
                        ui.text(if self.subject.is_empty() {
                            crate::i18n::label!("compose-new")
                        } else {
                            &self.subject
                        })
                        .font_semibold()
                        .w_fill()
                        .truncate();
                        if self.collapsed {
                            if action(ui, IconName::Expand, crate::i18n::label!("resume")) {
                                self.collapsed = false;
                                self.restore = true;
                            }
                        } else if action(ui, IconName::Minus, crate::i18n::label!("minimize")) {
                            self.collapsed = true;
                        }
                        if !self.collapsed
                            && store.is_some()
                            && action(ui, IconName::Close, crate::i18n::label!("save-and-close"))
                        {
                            save_close = true;
                        }
                        if action(ui, IconName::Trash, crate::i18n::label!("discard")) {
                            self.request_discard();
                        }
                    });
                if self.collapsed {
                    return;
                }
                rule(ui);
                let large = ui.column().fill().px(16).pb(12).gap(4).children(|ui| {
                    if self.from_mailto {
                        super::Banner::Info.show(ui, crate::i18n::label!("mailto-notice"), None);
                    }
                    let large =
                        attachment_notice(ui, &self.draft.files, profile.and_then(|p| p.size));
                    if let Some(text) = self.warning {
                        ui.row().w_fill().items_center().gap(5).children(|ui| {
                            ui.text(text).w_fill().text_sm();
                            if ui
                                .button(crate::i18n::label!("save-locally"))
                                .ghost()
                                .clicked()
                            {
                                ui.show_file_dialog("save-draft", FileDialog::open_folder());
                            }
                            if ui.button(crate::i18n::label!("retry-saving")).clicked()
                                && let Some(db) = store.as_deref_mut()
                            {
                                self.save(db);
                            }
                        });
                    }
                    if let Some(Confirmation::Switch(id)) = &self.confirmation {
                        if let Some((index, next)) =
                            accounts.iter().enumerate().find(|(_, p)| p.id == *id)
                        {
                            ui.row().w_fill().items_center().gap(6).children(|ui| {
                                ui.text(
                                    crate::i18n::message("switch-sender-confirm")
                                        .arg("email", &next.email)
                                        .to_string(),
                                )
                                .w_fill();
                                if ui.button(crate::i18n::label!("cancel")).clicked() {
                                    self.confirmation = None;
                                }
                                if ui.button(crate::i18n::label!("confirm-switch")).clicked() {
                                    self.switch_sender(accounts, index, true);
                                }
                            });
                        } else {
                            self.confirmation = None;
                        }
                    }
                    if let Some(p) = profile
                        && (p.paused || !p.can_send)
                    {
                        ui.text(crate::i18n::label!("sender-unavailable-note"))
                            .text_sm();
                    }
                    if matches!(self.confirmation, Some(Confirmation::EmptySubject)) {
                        ui.row().w_fill().items_center().gap(6).children(|ui| {
                            ui.text(crate::i18n::label!("send-without-a-subject"))
                                .w_fill();
                            if ui.button(crate::i18n::label!("cancel")).clicked() {
                                self.confirmation = None;
                            }
                            if ui
                                .button(crate::i18n::label!("confirm-send"))
                                .primary()
                                .disabled(composing || large)
                                .clicked()
                            {
                                send = true;
                            }
                        });
                    }
                    if matches!(self.confirmation, Some(Confirmation::Discard)) {
                        ui.row().w_fill().items_center().gap(5).children(|ui| {
                            ui.text(crate::i18n::label!("discard-confirm")).w_fill();
                            if ui.button(crate::i18n::label!("keep")).clicked() {
                                self.confirmation = None;
                            }
                            if ui.button(crate::i18n::label!("discard")).danger().clicked() {
                                if let Some(db) = store.as_deref_mut()
                                    && let Err(e) = db.discard(&self.draft.id)
                                {
                                    self.warning = Some(crate::i18n::Notice::Error(e));
                                } else {
                                    remove = true;
                                }
                            }
                        });
                    }
                    // Keep confirmation and send actions in view while editing long drafts.
                    ui.scroll().fill().gap(4).children(|ui| {
                        ui.row()
                            .h(34)
                            .w_fill()
                            .items_center()
                            .gap(8)
                            .children(|ui| {
                                ui.text(crate::i18n::label!("from")).w(field_width).muted();
                                self.sender_field(ui, accounts, store.is_none());
                            });
                        rule(ui);
                        if store.is_some() {
                            self.editing |=
                                self.recipients.show(ui, &mut self.draft.content, entries);
                        } else {
                            ui.row().w_fill().items_center().gap(8).children(|ui| {
                                ui.text(crate::i18n::label!("to")).w(field_width).muted();
                                ui.textarea(&mut self.to)
                                    .aria_label(crate::i18n::label!("to"))
                                    .placeholder(crate::i18n::label!("paste"))
                                    .multiline(1)
                                    .max_rows(3)
                                    .w_fill();
                            });
                            rule(ui);
                        }
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            ui.text(crate::i18n::label!("compose-subject"))
                                .w(field_width)
                                .muted();
                            self.editing |= ui
                                .text_input(&mut self.subject)
                                .aria_label(crate::i18n::label!("compose-subject"))
                                .placeholder(crate::i18n::label!("compose-subject"))
                                .w_fill()
                                .response()
                                .focused();
                        });
                        rule(ui);
                        let edit = ui.column().fill().min_h(132).children(|ui| {
                            ui.textarea(&mut self.body)
                                .aria_label(crate::i18n::label!("body"))
                                .h_fill()
                                .w_fill()
                                .response()
                        });
                        self.editing |= edit.focused();
                        if self.restore {
                            ui.focus(&edit);
                            if let Some(range) = &self.selection {
                                ui.select_text(&edit, range.clone());
                            }
                            self.restore = false;
                        } else if let Some(selection) = ui.text_selection(&edit) {
                            self.selection = Some(selection.range());
                        }
                        if store.is_some() {
                            ui.row().w_fill().items_center().gap(8).children(|ui| {
                                ui.text(crate::i18n::label!("signature"))
                                    .w(field_width)
                                    .muted();
                                self.editing |= ui
                                    .text_input(&mut self.signature)
                                    .aria_label(crate::i18n::label!("signature"))
                                    .w_fill()
                                    .response()
                                    .focused();
                            });
                        }
                        if !self.draft.files.is_empty() {
                            let mut delete = None;
                            ui.scroll().w_fill().max_h(74).children(|ui| {
                                for (i, file) in self.draft.files.iter().enumerate() {
                                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                                        ui.icon(IconName::Paperclip).size(14);
                                        ui.text(format!(
                                            "{}  ·  {}",
                                            file.display_name(),
                                            file_size(file.data.len())
                                        ))
                                        .w_fill()
                                        .truncate();
                                        if action(
                                            ui,
                                            IconName::Close,
                                            crate::i18n::label!("remove"),
                                        ) {
                                            delete = Some(i);
                                        }
                                    });
                                }
                            });
                            if let Some(index) = delete {
                                self.draft.files.remove(index);
                                self.changed();
                            }
                        }
                    });
                    large
                });
                rule(ui);
                ui.row()
                    .w_fill()
                    .px(16)
                    .py(9)
                    .gap(6)
                    .items_center()
                    .children(|ui| {
                        let size = self.draft.files.iter().map(|f| f.data.len()).sum::<usize>();
                        let can_send = !composing
                            && !large
                            && self.confirmation.is_none()
                            && profile.is_some_and(|p| {
                                !p.paused && p.can_send && p.id == self.draft.content.account
                            });
                        if ui
                            .button(crate::i18n::label!("send"))
                            .primary()
                            .icon(IconName::Send)
                            .disabled(!can_send)
                            .clicked()
                            || (send_key && can_send)
                        {
                            if self.subject.trim().is_empty() {
                                self.confirmation = Some(Confirmation::EmptySubject);
                            } else {
                                send = true;
                            }
                        }
                        if action(ui, IconName::Paperclip, crate::i18n::label!("attach")) {
                            ui.show_file_dialog("attach", FileDialog::open_files());
                        }
                        ui.spacer();
                        if store.is_some() {
                            if !self.draft.files.is_empty() {
                                ui.text(
                                    crate::i18n::message("attachment-total")
                                        .arg("size", file_size(size))
                                        .to_string(),
                                )
                                .text_sm()
                                .muted();
                            }
                            if ui
                                .button(if self.saved {
                                    crate::i18n::label!("draft-saved")
                                } else {
                                    crate::i18n::label!("save-draft")
                                })
                                .ghost()
                                .clicked()
                            {
                                save_requested = true;
                            }
                        } else {
                            ui.text(crate::i18n::label!("temp")).text_sm().muted();
                        }
                    });
            });
        if self.draft.content != initial {
            self.changed();
        }
        if !remove && let Some(db) = store {
            if send
                && !matches!(
                    self.confirmation,
                    Some(Confirmation::Switch(_) | Confirmation::Discard)
                )
                && !composing
                && let Some(account) = profile
            {
                let result = self.draft.prepare().and_then(|(_, wire)| {
                    if self.draft.content.account != account.id
                        || self.from != account.sender()
                        || account.paused
                        || !account.can_send
                    {
                        return Err(Error::Auth);
                    }
                    if account.size.is_some_and(|max| wire.len() > max) {
                        return Err(Error::TooLarge);
                    }
                    db.save(&self.draft, Some(account.undo))
                });
                match result {
                    Ok(()) => return true,
                    Err(error) => {
                        self.warning = Some(crate::i18n::Notice::Error(error));
                        self.confirmation = None;
                    }
                }
            }
            let delay = Duration::from_secs(2);
            if save_close
                || save_requested
                || (!was_collapsed && self.collapsed)
                || self.dirty.is_some_and(|since| since.elapsed() >= delay)
            {
                remove = self.save(db) && save_close;
            } else if let Some(since) = self.dirty {
                ui.request_repaint_after(delay.saturating_sub(since.elapsed()));
            }
        }
        remove
    }
}
