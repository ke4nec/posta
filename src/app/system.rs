use super::{Inbox, Posta, inbox::Folder, live::Live};
use crate::{
    components::{preferences::PreferencesAction, reader::Reader},
    outbox::{Result, now},
};
use cpui::{AppControl, Ui, Window};

impl Inbox {
    pub(super) fn enter_folder(&mut self, folder: Folder, live: Option<&Live>) {
        self.folder = folder;
        self.library.reset();
        self.query.clear();
        if let Some(live) = live {
            self.library.criteria.sort = self.saved_sort(live).unwrap_or_default();
        }
    }

    fn saved_sort(&self, live: &Live) -> Result<i32> {
        if let Some(mode) = live.store.saved_sort(&self.view_id(&live.accounts))? {
            return Ok(mode);
        }
        // Older folder views used the decoded label in their sort key.
        if let Folder::Server(i) = self.folder {
            let (account, name) = &self.folders[i];
            let label = crate::sync::decode_folder(name);
            if label != *name
                && crate::catalog::unique_folder(&self.folders, account, &label).is_some()
            {
                return live.store.view_sort(&format!("folder:{account}:{label}"));
            }
        }
        Ok(0)
    }

    pub(super) fn change_sort(&mut self, live: &Live, mode: i32) -> Result<()> {
        if !self.library.active() || self.library.smart.is_some() {
            live.store.0.execute(
                "INSERT OR REPLACE INTO sorts VALUES(?1,?2)",
                rusqlite::params![self.view_id(&live.accounts), mode],
            )?;
        }
        self.library.criteria.sort = mode;
        self.refresh();
        Ok(())
    }
}

pub(super) fn toggle_pause(
    profile: &mut crate::account::Account,
    store: &crate::outbox::Store,
    workers: &mut std::collections::HashMap<String, super::worker::Worker>,
) -> Result<()> {
    let mut changed = profile.clone();
    changed.paused = !changed.paused;
    changed.update(store)?;
    *profile = changed;
    if let Some(worker) = workers.get_mut(&profile.id) {
        worker.refresh();
    }
    Ok(())
}

impl Posta {
    pub(super) fn preferences(&mut self, ui: &mut Ui<'_>) {
        let Some(live) = &mut self.live else {
            return;
        };
        let compact = self.settings.compact;
        let prefer_plain = self.settings.prefer_plain;
        let block_remote = self.settings.block_remote;
        let result = self.preferences.show(
            ui,
            &mut self.settings,
            &mut live.accounts,
            &live.store,
            &live.root,
            self.desktop.as_mut(),
        );
        self.restore_list |= compact != self.settings.compact;
        self.reader.zoom = self.settings.zoom;
        if block_remote != self.settings.block_remote {
            self.reader.set_block_remote(self.settings.block_remote);
        }
        if prefer_plain != self.settings.prefer_plain {
            self.reader.set_plain(self.settings.prefer_plain);
        }
        let (id, usage) = match result {
            Ok(Some(PreferencesAction::Remove(id, usage))) => (id, usage),
            Ok(Some(PreferencesAction::Outbox(id))) => {
                if let Some(editor) = &mut self.editor
                    && !editor.save(&mut live.store)
                {
                    return;
                }
                self.editor = None;
                self.local = None;
                self.preferences.open = false;
                live.queue = Some(crate::components::queue::Queue::for_account(id));
                live.refresh_entries();
                ui.request_repaint();
                return;
            }
            Ok(Some(PreferencesAction::Close)) => {
                if self.save_settings && self.saved.save_form(&live.root, &self.settings).is_err() {
                    self.message = Some(crate::i18n::Notice::SettingsFailed);
                }
                self.preferences.open = false;
                ui.request_repaint();
                return;
            }
            Ok(Some(PreferencesAction::Pause(index))) => {
                if let Err(error) =
                    toggle_pause(&mut live.accounts[index], &live.store, &mut live.workers)
                {
                    self.preferences.message = Some(crate::i18n::Notice::Error(error).into());
                }
                ui.request_repaint();
                return;
            }
            Ok(Some(PreferencesAction::Configure(index))) => {
                if index.is_none() {
                    self.add_entry = Some(super::AddEntry::Settings);
                }
                self.preferences.open = false;
                if live.accounts.is_empty() || index.is_some() {
                    self.local = None;
                }
                live.wizard = Some(crate::components::wizard::Wizard::new(
                    index.map(|i| &live.accounts[i]),
                ));
                ui.request_repaint();
                return;
            }
            Ok(Some(PreferencesAction::Tags)) => {
                self.preferences.open = false;
                if let Some(inbox) = &mut self.inbox {
                    inbox.library.create_tags = true;
                }
                live.queue = None;
                self.local = None;
                ui.request_repaint();
                return;
            }
            Ok(Some(PreferencesAction::Reminders)) => {
                self.preferences.open = false;
                self.center.open = true;
                ui.request_repaint();
                return;
            }
            Ok(Some(PreferencesAction::Sort(mode))) => {
                if let Some(inbox) = &mut self.inbox {
                    match inbox.change_sort(live, mode) {
                        Ok(()) => self.preferences.sort = mode,
                        Err(error) => {
                            self.preferences.message =
                                Some(crate::i18n::Notice::Error(error).into())
                        }
                    }
                }
                return;
            }
            Ok(Some(PreferencesAction::MoveUp(index))) => {
                if let Err(error) =
                    crate::account::Account::move_up(&mut live.accounts, &live.store, index)
                {
                    self.preferences.message = Some(crate::i18n::Notice::Error(error).into());
                    return;
                }
                if let Some(inbox) = &mut self.inbox {
                    inbox.swap_accounts(index - 1, index);
                }
                if let Some(editor) = &mut self.editor
                    && let Some(sender) = live
                        .accounts
                        .iter()
                        .position(|a| a.id == editor.draft.content.account)
                {
                    editor.account = sender;
                }
                ui.request_repaint();
                return;
            }
            Err(e) => {
                self.message = Some(crate::i18n::Notice::Error(e));
                return;
            }
            _ => return,
        };
        if self.editor.is_some()
            || live.workers.get(&id).is_some_and(|w| w.busy())
            || live.reading_body()
            || self.contact_transfers.busy()
            || self.preferences.busy.is_some()
        {
            self.preferences.message = Some(crate::i18n::Notice::CloseEditor.into());
            return;
        }
        let Some(profile) = live.accounts.iter().find(|a| a.id == id) else {
            return;
        };
        if let Err(e) = live.store.remove_account(profile, &usage) {
            self.preferences.open = true;
            self.preferences.message = Some(crate::i18n::Notice::Error(e).into());
            return;
        }
        live.discard_snapshot();
        live.workers.remove(&id);
        if let Some(desktop) = &self.desktop {
            desktop.remove_toast(&id);
        }
        live.accounts.retain(|p| p.id != id);
        if let Ok(profiles) = crate::account::Account::load(&live.store) {
            live.accounts = profiles;
        }
        live.loaded = None;
        live.body = None;
        live.queue = None;
        live.entries.clear();
        live.actions = Default::default();
        self.center.remove_account(&id, self.desktop.as_ref());
        self.preferences.reset_after_account_removal();
        self.contact_transfers = Default::default();
        self.local = None;
        self.reader = Reader::new(&self.settings);
        self.inbox = Some(
            live.inbox()
                .unwrap_or_else(|_| super::Inbox::live(&live.accounts, vec![], vec![])),
        );
        // An external EML can leave an account wizard suspended under Settings.
        if live.accounts.is_empty()
            || live
                .wizard
                .as_ref()
                .is_some_and(|wizard| wizard.edits_account(&id))
        {
            live.wizard = None;
            self.add_entry = live.accounts.is_empty().then_some(super::AddEntry::Inbox);
            self.reading = false;
        }
        self.last_tick = 0;
        live.refresh_entries();
        ui.request_repaint();
        if let Err(e) = live.store.clean_vault() {
            self.message = Some(crate::i18n::Notice::Error(e));
        }
    }

    pub(super) fn activate_inbox(&mut self, account: Option<&str>) {
        let folder = if let Some(id) = account {
            let Some(live) = &self.live else {
                return;
            };
            let Some(index) = live.accounts.iter().position(|profile| profile.id == id) else {
                return;
            };
            Folder::Account(index)
        } else {
            Folder::Inbox
        };
        self.show_folder(folder, None);
    }

    fn show_folder(&mut self, folder: Folder, selected: Option<usize>) {
        let Some(inbox) = &mut self.inbox else {
            return;
        };
        inbox.enter_folder(folder, self.live.as_ref());
        inbox.filter = Default::default();
        inbox.selected = selected;
        inbox.refresh();
        self.jump = inbox
            .selected
            .and_then(|id| inbox.visible.iter().position(|row| *row == id));
        self.reading = selected.is_some();
        if self.reading
            && let Some(key) = inbox.key()
            && let Some(live) = &mut self.live
        {
            live.actions.defer_folder_task(key);
        }
        self.local = None;
        self.reader = Reader::new(&self.settings);
        self.reveal_mail();
    }

    pub(super) fn activate_reminder(&mut self, token: &str) -> bool {
        let Some(live) = &self.live else {
            return false;
        };
        if let Err(error) = self
            .center
            .refresh_due(&live.store, now(), self.desktop.as_ref())
        {
            self.message = Some(crate::i18n::Notice::Error(error));
            return false;
        }
        let Some(members) = self.center.notice(token) else {
            return false;
        };
        if let [(key, _)] = members
            && !self.center.due[key].missing
        {
            self.locate_mail(*key);
        } else {
            // Keep the editor's retry and export actions reachable if saving failed.
            self.center.open = self.suspend_overlays();
        }
        true
    }

    pub(super) fn locate_mail(&mut self, key: i64) {
        let (Some(live), Some(inbox)) = (&self.live, &self.inbox) else {
            return;
        };
        if key < 0 {
            match live.store.sent_source(key) {
                Ok((account, wire)) => self.open_sent(account, &wire),
                Err(error) => self.message = Some(crate::i18n::Notice::Error(error)),
            }
            return;
        }
        let Some(i) = inbox
            .headers
            .iter()
            .position(|h| inbox.records[h.sample].key == key)
        else {
            self.message = Some(crate::i18n::Notice::MissingMail);
            return;
        };
        let record = &inbox.records[inbox.headers[i].sample];
        let Some(folder) = Folder::resolve(
            &live.accounts,
            &inbox.folders,
            &record.account,
            &record.folder,
        ) else {
            self.message = Some(crate::i18n::Notice::MissingMail);
            return;
        };
        self.show_folder(folder, Some(i));
    }

    pub(super) fn system_tick(&mut self, app: &mut AppControl<'_>) -> Result<()> {
        if self.hide {
            self.hide = false;
            app.hide_window(Window::MAIN);
        }
        let Some(live) = &mut self.live else {
            return Ok(());
        };
        if live.accounts.is_empty() {
            if let Some(desktop) = &mut self.desktop {
                desktop.status(crate::components::tray::TrayStatus {
                    contrast: self.visuals.contrast,
                    ..Default::default()
                });
            }
            return Ok(());
        }
        if !self.timer {
            let wake = app.waker();
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    wake.wake();
                }
            });
            self.timer = true;
        }
        let stamp = now();
        if stamp == self.last_tick {
            return Ok(());
        }
        if self.last_tick != 0 && (stamp - self.last_tick).abs() > 60 {
            live.refresh();
        }
        self.last_tick = stamp;
        if !app.is_window_visible(Window::MAIN) || app.is_window_minimized(Window::MAIN) {
            self.poll_inbox(app.waker());
        }
        let Some(live) = &mut self.live else {
            return Ok(());
        };
        let notice = self.center.poll_due(
            &mut live.store,
            stamp,
            self.desktop.is_some() && self.settings.notify && self.settings.due_notify,
            self.desktop.as_ref(),
        )?;
        if let Some(desktop) = &mut self.desktop {
            desktop.status(crate::components::tray::TrayStatus {
                unread: self
                    .inbox
                    .as_ref()
                    .map(|v| v.unread.iter().sum())
                    .unwrap_or_default(),
                due: self.center.due.len(),
                contrast: self.visuals.contrast,
                ..live.tray_status()
            });
            if let Some((token, due)) = notice {
                let (title, body) = reminder_text(&live.accounts, &due);
                if desktop.toast(app.waker(), &token, title, &body).is_err() {
                    self.message = Some(crate::i18n::Notice::ReminderFailed);
                }
            }
        }
        Ok(())
    }

    pub(super) fn reminder_panel(&mut self, ui: &mut Ui<'_>) {
        let (Some(live), Some(inbox)) = (&mut self.live, &self.inbox) else {
            return;
        };
        let key = inbox.key();
        let allowed = self.local.is_none()
            && live.queue.is_none()
            && inbox.selected.is_some_and(|i| {
                let r = &inbox.records[inbox.headers[i].sample];
                !r.trash && !r.junk
            });
        match self.center.show(
            ui,
            &mut live.store,
            &live.accounts,
            key.filter(|_| allowed),
            &mut self.settings,
            self.desktop.as_ref(),
        ) {
            Ok((changed, jump)) => {
                if let Some(key) = changed {
                    live.touch([key]);
                    self.last_tick = 0;
                }
                if let Some(key) = jump {
                    self.locate_mail(key);
                }
            }
            Err(e) => self.message = Some(crate::i18n::Notice::Error(e)),
        }
    }
}

pub(super) fn reminder_text<'a>(
    accounts: &'a [crate::account::Account],
    due: &[crate::reminders::Reminder],
) -> (&'a str, String) {
    let first = &due[0];
    let account = accounts.iter().find(|a| a.id == first.account);
    let label = account.map(|a| a.label.as_str()).unwrap_or("Posta");
    if due.len() == 1 {
        let body = if first.missing {
            crate::i18n::label!("missing-mail").into()
        } else if account.is_some_and(|a| a.preview) {
            crate::zh::subject(&first.subject).to_owned()
        } else {
            crate::i18n::message("due-reminder-count")
                .arg("count", 1)
                .to_string()
        };
        (label, body)
    } else {
        (
            "Posta",
            crate::i18n::message("due-reminder-count")
                .arg("count", due.len())
                .to_string(),
        )
    }
}
