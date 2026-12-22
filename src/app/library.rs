use super::{
    FocusSource, Inbox, Posta,
    inbox::{Filter, Folder},
};
use crate::components::mail_actions::MailAction;
use crate::{account::Account, catalog::Criteria, components::reader::Reader};
use cpui::Ui;

impl Inbox {
    pub fn search_origin(&self, top: (usize, f32)) -> crate::components::library::SearchOrigin {
        crate::components::library::SearchOrigin {
            key: self.key(),
            top,
            filter: self.filter,
            sort: self.library.criteria.sort,
        }
    }

    pub fn view_id(&self, accounts: &[Account]) -> String {
        if let Some(id) = self.library.smart {
            return format!("search:{id}");
        }
        match self.folder {
            Folder::Inbox => "inbox".into(),
            Folder::Starred => "starred".into(),
            Folder::Account(i) => format!("account:{}", accounts[i].id),
            Folder::Server(i) => format!("folder:{}:{}", self.folders[i].0, self.folders[i].1),
        }
    }
    pub fn scope_current(&mut self, accounts: &[Account]) {
        let c = &mut self.library.criteria;
        match self.folder {
            Folder::Inbox => c.folder = Some("INBOX".into()),
            Folder::Account(i) => {
                c.folder = Some("INBOX".into());
                c.accounts = vec![accounts[i].id.clone()];
            }
            Folder::Server(i) => {
                c.folder = Some(self.folders[i].1.as_str().into());
                c.accounts = vec![self.folders[i].0.clone()];
            }
            Folder::Starred => c.star = 1,
        }
    }
    fn unread_from(&self, start: usize) -> Option<usize> {
        self.visible
            .iter()
            .enumerate()
            .skip(start)
            .find(|(_, id)| self.headers[**id].unread)
            .map(|(row, _)| row)
    }
}
impl Posta {
    pub(super) fn library(&mut self, ui: &mut Ui<'_>) {
        let (Some(live), Some(inbox)) = (&mut self.live, &mut self.inbox) else {
            return;
        };
        if live.queue.is_some() || self.local.is_some() || live.accounts.is_empty() {
            live.request = None;
            live.actions.request = None;
            return;
        }
        let origin = inbox.search_origin(self.top);
        let key = origin.key;
        let mut refresh = false;
        let mut jump = None;
        let mut show_tags = std::mem::take(&mut inbox.library.create_tags);
        let mut contact = None;
        let mut open_files = false;
        let selected = inbox
            .selected
            .map(|i| &inbox.records[inbox.headers[i].sample]);
        let lib = &mut inbox.library;
        if let Some((target, action)) = live.request.take()
            && let Some(r) = selected.filter(|r| r.key == target)
        {
            match action {
                MailAction::Tags => show_tags = true,
                MailAction::Organize => live.actions.expanded = true,
                MailAction::Remind => {
                    self.center.open = true;
                    self.center.focus = Some(target);
                }
                MailAction::CompleteReminder(due) => {
                    if let Err(error) = live.store.complete_due(target, due) {
                        self.message = Some(crate::i18n::Notice::Error(error));
                    }
                    live.touch([target]);
                    self.last_tick = 0;
                }
                MailAction::Contacts | MailAction::Files => {
                    lib.contact_files = action == MailAction::Files;
                    ui.open_dialog("choose-contact");
                }
                MailAction::Pin(_) | MailAction::PinFirst => {
                    let result = match action {
                        MailAction::Pin(value) => live.store.pin(&r.account, &r.folder, value),
                        _ => live.store.reorder(None, Some((&r.account, &r.folder))),
                    };
                    match result {
                        Ok(()) => live.reload = true,
                        Err(error) => self.message = Some(crate::i18n::Notice::Error(error)),
                    }
                }
                MailAction::Reply | MailAction::ReplyAll | MailAction::Forward => {
                    if live.body_error.is_none() && (self.reading || ui.window_size().0 >= 760.) {
                        live.request = Some((target, action));
                    }
                    // Loading the body schedules the next frame.
                    return;
                }
                _ => live.actions.request = Some((target, action)),
            }
            ui.request_repaint();
        }
        if let Some(r) = selected {
            ui.sheet("choose-contact")
                .side(cpui::Side::Right)
                .size(385)
                .title(if lib.contact_files {
                    crate::i18n::label!("contact-files")
                } else {
                    crate::i18n::label!("contact-mail")
                })
                .children(|ui| {
                    ui.scroll().fill().gap(6).children(|ui| {
                        let mut seen = std::collections::HashSet::new();
                        for address in [&r.address, &r.to, &r.cc]
                            .into_iter()
                            .flat_map(|line| line.split(','))
                            .map(str::trim)
                        {
                            if !address.is_empty()
                                && seen.insert(address.to_lowercase())
                                && ui.button(address).ghost().w_fill().clicked()
                            {
                                contact = Some((r.account.clone(), address.to_owned()));
                                ui.close_dialog("choose-contact");
                            }
                        }
                    });
                });
        }
        if let Some((id, address)) = contact {
            lib.return_to.get_or_insert(origin);
            lib.start(
                Criteria {
                    accounts: vec![id],
                    contact: address,
                    ..Default::default()
                },
                &mut inbox.query,
            );
            inbox.filter = Filter::All;
            open_files = lib.contact_files;
            refresh = true;
        }
        if show_tags {
            lib.tags_open = true;
            ui.open_dialog("tags");
        }
        if lib.tags_open || ui.is_dialog_open("tags") {
            let keys = if live.actions.selecting {
                live.actions.keys.clone()
            } else {
                key.into_iter().collect()
            };
            if let Err(e) = lib.tags(ui, &mut live.store, &inbox.records, &keys) {
                self.message = Some(crate::i18n::Notice::Error(e));
            }
            lib.tags_open = ui.is_dialog_open("tags");
            if std::mem::take(&mut lib.needs_reload) {
                // The catalog holds tags and groups; the mail that was tagged is reread.
                match live.store.catalog() {
                    Ok(catalog) => lib.catalog = catalog,
                    Err(e) => self.message = Some(crate::i18n::Notice::Error(e)),
                }
                lib.validate(&live.accounts, &inbox.folders);
                live.touch(keys);
            }
        }
        if lib.active() || !inbox.query.is_empty() {
            ui.row()
                .w_fill()
                .items_center()
                .px(12)
                .gap(5)
                .children(|ui| {
                    if ui
                        .button(crate::i18n::label!("exit-search"))
                        .small()
                        .ghost()
                        .clicked()
                    {
                        lib.restore = true;
                    }
                    if ui
                        .button(if lib.smart.is_some() {
                            crate::i18n::label!("edit-filters")
                        } else {
                            crate::i18n::label!("save-search")
                        })
                        .small()
                        .clicked()
                    {
                        lib.advanced = true;
                    }
                    if !lib.criteria.contact.is_empty() {
                        if ui
                            .button(crate::i18n::label!("all-accounts"))
                            .small()
                            .clicked()
                        {
                            lib.criteria.accounts.clear();
                            refresh = true;
                        }
                        open_files |= ui
                            .button(crate::i18n::label!("contact-files"))
                            .small()
                            .disabled(self.contact_transfers.busy())
                            .clicked();
                    }
                    if lib.invalid {
                        ui.text(crate::i18n::label!("search-filters-invalid"))
                            .text_sm();
                    } else {
                        let cached = inbox.records.iter().filter(|r| r.cached).count();
                        let incomplete = cached < inbox.records.len()
                            || live.accounts.iter().any(|a| !a.pop && a.days != 0);
                        if incomplete && inbox.visible.is_empty() {
                            ui.text(crate::i18n::label!("search-incomplete-empty"))
                                .muted()
                                .text_sm();
                        }
                        ui.text(
                            crate::i18n::message("index-summary")
                                .arg("matches", inbox.visible.len())
                                .arg("cached", cached)
                                .arg("total", inbox.records.len())
                                .to_string(),
                        )
                        .w_fill()
                        .truncate()
                        .text_sm()
                        .muted();
                        if ui
                            .button(crate::i18n::label!("sync-missing-mail"))
                            .small()
                            .ghost()
                            .clicked()
                        {
                            lib.backfill = true;
                        }
                    }
                });
        }
        if lib.active() && lib.filters(ui, &live.accounts) {
            lib.restore |= !lib.active();
            refresh = true;
        }
        if open_files {
            if self.contact_transfers.busy() {
                self.message = Some(crate::i18n::Notice::Saving);
            } else {
                if self.message == Some(crate::i18n::Notice::PartialSave) {
                    self.message = None;
                }
                self.contact_transfers
                    .prepare(&lib.criteria.contact, &lib.criteria.accounts);
                lib.files_open = true;
                ui.open_dialog("contact-files");
            }
        }
        if lib.advanced {
            lib.advanced = false;
            lib.editing = lib.criteria.clone();
            if !lib.active() {
                match inbox.folder {
                    Folder::Inbox => lib.editing.folder = Some("INBOX".into()),
                    Folder::Account(i) => {
                        lib.editing.accounts = vec![live.accounts[i].id.clone()];
                        lib.editing.folder = Some("INBOX".into());
                    }
                    Folder::Server(i) => {
                        lib.editing.accounts = vec![inbox.folders[i].0.clone()];
                        lib.editing.folder = Some(inbox.folders[i].1.as_str().into());
                    }
                    Folder::Starred => lib.editing.star = 1,
                }
            }
            match inbox.filter {
                Filter::Unread => lib.editing.read = 2,
                Filter::Attachment => lib.editing.attachment = 1,
                Filter::All => {}
            }
            lib.editing.keyword.clone_from(&inbox.query);
            ui.open_dialog("advanced");
        }
        if ui.is_dialog_open("advanced") {
            match lib.advanced(
                ui,
                &mut live.store,
                &live.accounts,
                &inbox.folders,
                &mut inbox.query,
            ) {
                Ok(true) => {
                    if lib.active() && !lib.restore {
                        lib.return_to.get_or_insert(origin);
                        inbox.filter = Filter::All;
                    } else {
                        lib.restore = true;
                    }
                    refresh = true;
                }
                Err(e) => self.message = Some(crate::i18n::Notice::Error(e)),
                _ => {}
            }
        }
        if !ui.is_dialog_open("advanced") {
            lib.create_search = false;
        }
        if std::mem::take(&mut lib.backfill) {
            for a in &live.accounts {
                if !a.pop
                    && !a.paused
                    && (lib.criteria.accounts.is_empty() || lib.criteria.accounts.contains(&a.id))
                    && let Some(worker) = live.workers.get_mut(&a.id)
                {
                    worker.backfill = true;
                    worker.refresh();
                }
            }
        }
        if lib.restore {
            lib.restore = false;
            self.reading = false;
            self.reader = Reader::new(&self.settings);
            let origin = lib.return_to.take();
            lib.reset();
            inbox.query.clear();
            if let Some(origin) = origin {
                jump = origin.key;
                self.top = origin.top;
                inbox.filter = origin.filter;
                lib.criteria.sort = origin.sort;
                self.restore_list = true;
                self.jump = None;
            }
            refresh = true;
        }
        if refresh {
            lib.validate(&live.accounts, &inbox.folders);
        }
        if let Some(notice) = lib.notice
            && !ui.is_dialog_open("advanced")
        {
            ui.text(notice).text_sm().muted();
        }
        match lib.body_search(ui, &live.root, &mut inbox.records) {
            Ok(changed) => refresh |= changed,
            Err(e) => self.message = Some(crate::i18n::Notice::Error(e)),
        }
        if refresh {
            inbox.refresh();
        }
        if inbox.library.files_open {
            let all = inbox.library.criteria.accounts.is_empty();
            let records = inbox
                .visible
                .iter()
                .map(|&i| &inbox.records[inbox.headers[i].sample]);
            jump = inbox.library.files(
                ui,
                &live.root,
                records,
                &live.accounts,
                &mut self.contact_transfers,
                |id| {
                    live.workers
                        .get(id)
                        .and_then(|worker| worker.passwords.as_ref().map(|p| p.incoming.clone()))
                },
            );
            inbox.library.files_open = ui.is_dialog_open("contact-files");
            if all != inbox.library.criteria.accounts.is_empty() {
                inbox.refresh();
                ui.request_repaint();
            }
        }
        if let Some(key) = jump
            && let Some(i) = inbox
                .visible
                .iter()
                .position(|i| inbox.records[inbox.headers[*i].sample].key == key)
        {
            inbox.selected = Some(inbox.visible[i]);
            self.focus_row = Some((i, FocusSource::current(ui)));
            if !self.restore_list {
                self.jump = Some(i);
                self.reading = true;
            }
            self.reader = Reader::new(&self.settings);
        }
        let next = std::mem::take(&mut inbox.library.next_unread);
        let wrap = ui
            .alert_dialog("wrap", crate::i18n::label!("end-of-list"))
            .description(crate::i18n::label!("end-of-list-description"))
            .cancel(crate::i18n::label!("cancel"))
            .confirm(crate::i18n::label!("start-over"))
            .confirmed();
        if next || wrap {
            let start = if wrap {
                0
            } else {
                inbox
                    .visible
                    .iter()
                    .position(|id| Some(*id) == inbox.selected)
                    .map_or(0, |i| i + 1)
            };
            if let Some(row) = inbox.unread_from(start) {
                inbox.selected = Some(inbox.visible[row]);
                self.jump = Some(row);
                self.focus_row = Some((row, FocusSource::current(ui)));
                self.reader = Reader::new(&self.settings);
                self.reading = true;
            } else if inbox.unread_from(0).is_some() {
                ui.open_dialog("wrap");
            } else {
                self.message = Some(crate::i18n::Notice::NoUnread);
            }
        }
    }
}
