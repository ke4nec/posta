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
            self.library.criteria.sort = live
                .store
                .view_sort(&self.view_id(&live.accounts))
                .unwrap_or_default();
        }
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
                if self.save_settings && self.settings.save(&live.root).is_err() {
                    self.message = Some(crate::zh::SETTINGS_FAILED);
                }
                self.preferences.open = false;
                ui.request_repaint();
                return;
            }
            Ok(Some(PreferencesAction::Pause(index))) => {
                if let Err(error) =
                    toggle_pause(&mut live.accounts[index], &live.store, &mut live.workers)
                {
                    self.preferences.message = error.message().into();
                }
                ui.request_repaint();
                return;
            }
            Ok(Some(PreferencesAction::Configure(index))) => {
                self.preferences.open = false;
                self.local = None;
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
                        Err(error) => self.preferences.message = error.message().into(),
                    }
                }
                return;
            }
            Ok(Some(PreferencesAction::MoveUp(index))) => {
                if let Err(error) =
                    crate::account::Account::move_up(&mut live.accounts, &live.store, index)
                {
                    self.preferences.message = error.message().into();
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
                self.message = Some(e.message());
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
            self.preferences.message = "请先关闭编辑器，等待收发或本机操作结束后再移除".into();
            return;
        }
        let Some(profile) = live.accounts.iter().find(|a| a.id == id) else {
            return;
        };
        let tokens = match live.store.reminders() {
            Ok(rows) => rows
                .into_iter()
                .filter(|r| r.account == id)
                .map(|r| r.token())
                .collect::<Vec<_>>(),
            Err(e) => {
                self.message = Some(e.message());
                return;
            }
        };
        if let Err(e) = live.store.remove_account(profile, &usage) {
            self.preferences.open = true;
            self.preferences.message = e.message().into();
            return;
        }
        live.discard_snapshot();
        live.workers.remove(&id);
        if let Some(desktop) = &self.desktop {
            desktop.remove_toast(&id);
            desktop.remove_toast("due");
            for token in tokens {
                desktop.remove_toast(&token);
            }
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
        self.center = Default::default();
        self.preferences = Default::default();
        self.contact_transfers = Default::default();
        self.local = None;
        self.reader = Reader::new(&self.settings);
        self.inbox = Some(
            live.inbox()
                .unwrap_or_else(|_| super::Inbox::live(&live.accounts, vec![], vec![])),
        );
        if live.accounts.is_empty() {
            live.wizard = Some(crate::components::wizard::Wizard::new(None));
        }
        live.refresh_entries();
        ui.request_repaint();
        if let Err(e) = live.store.clean_vault() {
            self.message = Some(e.message());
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
        self.local = None;
        self.reader = Reader::new(&self.settings);
        self.reveal_mail();
    }

    pub(super) fn activate_reminder(&mut self, token: &str) {
        let Some(live) = &self.live else {
            return;
        };
        if let Err(error) = self
            .center
            .refresh_due(&live.store, now(), self.desktop.as_ref())
        {
            self.message = Some(error.message());
            return;
        }
        if token != "due" {
            let Some(reminder) = self.center.due.values().find(|r| r.token() == token) else {
                return;
            };
            if !reminder.missing {
                self.locate_mail(reminder.key);
                return;
            }
        }
        if !self.center.due.is_empty() {
            self.suspend_overlays();
            self.center.open = true;
        }
    }

    pub(super) fn locate_mail(&mut self, key: i64) {
        let (Some(live), Some(inbox)) = (&self.live, &self.inbox) else {
            return;
        };
        if key < 0 {
            match live.store.sent_source(key) {
                Ok((account, wire)) => self.open_sent(account, &wire),
                Err(error) => self.message = Some(error.message()),
            }
            return;
        }
        let Some(i) = inbox
            .headers
            .iter()
            .position(|h| inbox.records[h.sample].key == key)
        else {
            self.message = Some("原邮件待定位");
            return;
        };
        let record = &inbox.records[inbox.headers[i].sample];
        let Some(folder) = Folder::resolve(
            &live.accounts,
            &inbox.folders,
            &record.account,
            &record.folder,
        ) else {
            self.message = Some("原邮件待定位");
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
        let due = live.store.claim_reminders(stamp)?;
        self.center
            .refresh_due(&live.store, stamp, self.desktop.as_ref())?;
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
            if !due.is_empty() && self.settings.notify && self.settings.due_notify {
                let first = &due[0];
                let account = live.accounts.iter().find(|a| a.id == first.account);
                let label = account.map(|a| a.label.as_str()).unwrap_or("Posta");
                let (token, title, body) = if due.len() == 1 {
                    let body = if first.missing {
                        "原邮件待定位".into()
                    } else if account.is_some_and(|a| a.preview) {
                        first.subject.clone()
                    } else {
                        "1 封邮件提醒到期".into()
                    };
                    (first.token(), label, body)
                } else {
                    (
                        "due".to_owned(),
                        "Posta",
                        format!("{} 封邮件提醒到期", due.len()),
                    )
                };
                if desktop.toast(app.waker(), &token, title, &body).is_err() {
                    self.message = Some("系统通知不可用，请在提醒中查看");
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
                if changed {
                    live.reload = true;
                    self.last_tick = 0;
                }
                if let Some(key) = jump {
                    self.locate_mail(key);
                }
            }
            Err(e) => self.message = Some(e.message()),
        }
    }
}
