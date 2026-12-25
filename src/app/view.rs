use super::{
    AddEntry, FocusSource, Posta,
    inbox::{Filter, Folder, Inbox},
    worker::Worker,
};
use crate::components::{
    queue::{Folder as LocalFolder, Queue},
    wizard::Wizard,
};
use crate::{
    components::{
        MailLayout, Palette, action,
        editor::Editor,
        library::{NavigationAction, count_label},
        mail_actions::{MailAction, MailActions},
        organizer::{FolderMenuOutcome, FolderTarget, clearable_role, role_label},
        reader::{Command, Reader},
        row::{MailRow, RowAction},
        rule, window_controls,
    },
    platform, zh,
};
use cpui::{Color, FileDialog, FontWeight, IconName as I, Key, Response, Side, Style, Theme, Ui};

// CPUI includes a five-pixel handle in each horizontal split.
const DIVIDER: f32 = 5.0;
const MIN_READER: f32 = 348.0;
const SYNC_DIALOG: &str = "sync-status";

fn needs_credential_update(status: crate::i18n::Notice) -> bool {
    matches!(
        status,
        crate::i18n::Notice::Error(crate::outbox::Error::Auth | crate::outbox::Error::OAuth)
            | crate::i18n::Notice::UpdateCredentials
    )
}

/// Search keeps the previous folder for navigation only. Only an actual folder list can
/// offer to empty the entire folder.
fn folder_target(inbox: &Inbox, accounts: &[crate::account::Account]) -> (FolderTarget, bool) {
    if !inbox.library.active() {
        match inbox.folder {
            Folder::Server(i) => {
                if let Some((owner, name)) = inbox.folders.get(i) {
                    return (
                        FolderTarget {
                            account: owner.clone(),
                            folder: name.clone(),
                        },
                        true,
                    );
                }
                return (FolderTarget::default(), false);
            }
            Folder::Account(i) => {
                let target = accounts
                    .get(i)
                    .map(|a| FolderTarget {
                        account: a.id.clone(),
                        folder: "INBOX".into(),
                    })
                    .unwrap_or_default();
                return (target, false);
            }
            _ => {}
        }
    }
    let first = || {
        accounts
            .first()
            .map_or_else(FolderTarget::default, |account| FolderTarget {
                account: account.id.clone(),
                folder: String::new(),
            })
    };
    let target = inbox
        .selected
        .and_then(|id| inbox.headers.get(id))
        .and_then(|header| inbox.records.get(header.sample))
        .map_or_else(first, |record| FolderTarget {
            account: record.account.clone(),
            folder: record.folder.clone(),
        });
    (target, false)
}

impl Posta {
    pub(super) fn layout(&mut self, ui: &mut Ui<'_>) {
        if self.preferences.open {
            ui.column().fill().children(|ui| {
                ui.row()
                    .w_fill()
                    .h(42)
                    .px(12)
                    .gap(5)
                    .items_center()
                    .drag_window()
                    .children(|ui| {
                        crate::components::logo::draw(ui, 18.0);
                        ui.text(zh::APP).font_semibold();
                        ui.spacer();
                        self.preferences.quick.title_bar(ui, &self.settings);
                        window_controls(ui);
                    });
                rule(ui);
                self.preferences(ui);
                self.buffers(ui);
            });
            return;
        }
        let bar = MailLayout::new(ui.window_size().0, self.collapsed);
        if bar.sidebar {
            let mut nav = self.nav;
            ui.resizable(&mut nav)
                .min(180)
                .max(290)
                .first(|ui| self.navigation(ui, false))
                .second(|ui| self.work(ui, &bar));
            if self.nav != nav {
                self.nav = nav;
                ui.request_repaint();
            }
        } else {
            self.work(ui, &bar);
        }
        let drawer_open = ui.is_dialog_open("nav");
        ui.sheet("nav")
            .side(Side::Left)
            .size(250)
            .children(|ui| self.navigation(ui, true));
        if drawer_open
            && !ui.is_dialog_open("nav")
            && !self.preferences.open
            && self.live.as_ref().is_none_or(|l| l.wizard.is_none())
        {
            self.focus_nav = true;
            ui.request_repaint();
        }
    }

    pub(super) fn sync_dialog(&mut self, ui: &mut Ui<'_>) {
        if !ui.is_dialog_open(SYNC_DIALOG) {
            return;
        }
        let Some(live) = &self.live else {
            ui.close_dialog(SYNC_DIALOG);
            return;
        };
        let palette = Palette::for_theme(ui.theme());
        let mut close = false;
        let mut edit_account = None;
        ui.dialog(SYNC_DIALOG)
            .title(crate::i18n::label!("sync-status"))
            .children(|ui| {
                ui.column().w_fill().gap(8).children(|ui| {
                    for (i, account) in live.accounts.iter().enumerate() {
                        let worker = live.workers.get(&account.id);
                        let status =
                            worker.map_or(crate::i18n::Notice::LocalMail, Worker::display_status);
                        let name = account.short_name(&live.accounts);
                        ui.column().w_fill().gap(2).children(|ui| {
                            ui.row().w_fill().items_center().gap(6).children(|ui| {
                                ui.row()
                                    .size(7, 7)
                                    .rounded_full()
                                    .bg(palette.accounts[account.color.unwrap_or(i) % 3]);
                                ui.text(name)
                                    .font_semibold()
                                    .w_fill()
                                    .truncate()
                                    .tooltip(name);
                                let status_color = match status {
                                    crate::i18n::Notice::Synced => palette.success,
                                    crate::i18n::Notice::Error(_)
                                    | crate::i18n::Notice::UpdateCredentials => palette.warning,
                                    _ => ui.theme().muted_foreground,
                                };
                                ui.text(status.text())
                                    .text_sm()
                                    .text_color(status_color)
                                    .truncate()
                                    .tooltip(status.text());
                            });
                            let last = worker.and_then(|w| w.last_success.as_deref());
                            let needs_update = needs_credential_update(status);
                            if last.is_some() || needs_update {
                                ui.row().w_fill().items_center().gap(8).children(|ui| {
                                    if let Some(last) = last {
                                        ui.text(
                                            crate::i18n::message("last-sync")
                                                .arg("last", last)
                                                .to_string(),
                                        )
                                        .text_sm()
                                        .muted();
                                    }
                                    if needs_update {
                                        ui.spacer();
                                        if ui
                                            .button(crate::i18n::label!("update-credentials"))
                                            .link()
                                            .small()
                                            .clicked()
                                        {
                                            edit_account = Some(i);
                                        }
                                    }
                                });
                            }
                        });
                        if let Some(progress) = worker.and_then(|w| w.progress.as_ref()) {
                            crate::components::sync_progress(ui, progress);
                        }
                    }
                    ui.row().w_fill().items_center().children(|ui| {
                        ui.spacer();
                        if ui.button(crate::i18n::label!("close")).primary().clicked() {
                            close = true;
                        }
                    });
                });
            });
        if let Some(index) = edit_account {
            if let Some(live) = &mut self.live {
                if let Some(editor) = &mut self.editor
                    && !editor.save(&mut live.store)
                {
                    return;
                }
                self.local = None;
                live.wizard = Some(Wizard::new(Some(&live.accounts[index])));
                ui.close_dialog(SYNC_DIALOG);
                ui.close_dialog("nav");
                ui.request_repaint();
            }
        } else if close {
            ui.close_dialog(SYNC_DIALOG);
        }
    }

    fn navigation(&mut self, ui: &mut Ui<'_>, drawer: bool) {
        let mut theme = ui.theme();
        let palette = Palette::for_theme(theme);
        theme.background = palette.side;
        theme.secondary = palette.nav;
        theme.muted = palette.nav;
        theme.font_size = theme.text_size(13.0);
        ui.column().fill().bg(palette.side).children(|ui| {
            ui.row()
                .h(48)
                .w_fill()
                .pl(14)
                .pr(10)
                .items_center()
                .gap(9)
                .drag_window()
                .children(|ui| {
                    crate::components::logo::draw(ui, 26.0);
                    ui.text(zh::APP).font_semibold().text_size(19);
                    ui.spacer();
                    if drawer {
                        if self.live.as_ref().is_some_and(|live| !live.accounts.is_empty())
                            && action(ui, I::Cloud, crate::i18n::label!("sync-status"))
                        {
                            ui.close_dialog("nav");
                            ui.open_dialog(SYNC_DIALOG);
                        }
                        if action(ui, I::Close, crate::i18n::label!("close-nav")) {
                            ui.close_dialog("nav");
                        }
                    } else if action(ui, I::Sidebar, crate::i18n::label!("hide-nav")) {
                        self.collapsed = true;
                    }
                });
            if self.no_accounts() {
                self.empty_navigation(ui, drawer);
                return;
            }
            ui.column().w_fill().px(12).pt(4).pb(8).children(|ui| {
                if crate::components::compose_button(ui, &palette) {
                    ui.close_dialog("nav");
                    self.compose(Editor::default());
                }
            });
            let inbox = self.inbox.as_mut().unwrap();
            let previous = (!inbox.library.active()
                && self.local.is_none()
                && self.live.as_ref().is_none_or(|l| l.queue.is_none()))
            .then_some(inbox.folder);
            let mut current = previous;
            ui.with_theme(theme, |ui| {
                ui.scroll().fill().px(8).pb(8).children(|ui| {
                    ui.sidebar_item(
                        &mut current,
                        Some(Folder::Inbox),
                        crate::i18n::label!("inbox"),
                    )
                    .icon(I::Inbox)
                    .badge(count_label(inbox.unread.iter().sum()));
                    ui.sidebar_item(
                        &mut current,
                        Some(Folder::Starred),
                        crate::i18n::label!("stars"),
                    )
                    .icon(I::Star);
                    if let Some(live) = &mut self.live {
                        let mut reminders = false;
                        ui.sidebar_item(&mut reminders, true, crate::i18n::label!("reminders"))
                            .icon(I::Bell)
                            .badge(count_label(self.center.due.len()));
                        if reminders {
                            self.center.open = true;
                            ui.close_dialog("nav");
                        }
                        let opened = live.queue.as_ref().map(|q| q.folder);
                        let mut target = opened;
                        for (folder, icon) in [
                            (LocalFolder::Drafts, I::FileText),
                            (LocalFolder::Outbox, I::Send),
                            (LocalFolder::Sent, I::Mail),
                        ] {
                            let count = match folder {
                                LocalFolder::Drafts => live
                                    .entries
                                    .iter()
                                    .filter(|entry| entry.draft.is_some())
                                    .count(),
                                LocalFolder::Outbox => {
                                    live.entries.iter().filter(|entry| entry.pending()).count()
                                }
                                LocalFolder::Sent => 0,
                            };
                            ui.sidebar_item(&mut target, Some(folder), folder.label())
                                .icon(icon)
                                .badge(count_label(count));
                        }
                        if target != opened
                            && let Some(folder) = target
                        {
                            if let Some(editor) = &mut self.editor
                                && !editor.save(&mut live.store)
                            {
                                return;
                            }
                            self.editor = None;
                            live.queue = Some(Queue::new(folder));
                            live.refresh_entries();
                            ui.close_dialog("nav");
                        }
                    } else if let Some(editor) = &mut self.editor
                        && ui
                            .button(crate::i18n::label!("draft"))
                            .ghost()
                            .icon(I::FileText)
                            .w_fill()
                            .clicked()
                    {
                        editor.restore = true;
                        editor.collapsed = false;
                        ui.close_dialog("nav");
                    }
                    if let Some(live) = &self.live {
                        inbox.library.pinned_folders(
                            ui,
                            &live.accounts,
                            &inbox.folders,
                            &mut current,
                        );
                    }
                    let origin = inbox.search_origin(self.top);
                    if let Some(live) = &mut self.live
                        && inbox.library.navigation(ui, &mut inbox.query)
                    {
                        live.queue = None;
                        inbox.library.return_to.get_or_insert(origin);
                        inbox.library.validate(&live.accounts, &inbox.folders);
                        if let Some(id) = inbox.library.smart
                            && let Ok(Some(mode)) =
                                rusqlite::OptionalExtension::optional(live.store.0.query_row(
                                    "SELECT mode FROM sorts WHERE view=?1",
                                    [format!("search:{id}")],
                                    |r| r.get::<_, i32>(0),
                                ))
                        {
                            inbox.library.criteria.sort = mode;
                        }
                        inbox.filter = Filter::All;
                        inbox.refresh();
                        self.local = None;
                        self.reading = false;
                        self.jump = Some(0);
                        ui.close_dialog("nav");
                    }
                    let mut add_account = false;
                    ui.row()
                        .w_fill()
                        .pl(8)
                        .pr(2)
                        .pt(8)
                        .pb(4)
                        .items_center()
                        .children(|ui| {
                            ui.text(crate::i18n::label!("accounts"))
                                .text_sm()
                                .muted()
                                .font_bold()
                                .w_fill()
                                .truncate();
                            if self.live.is_some() {
                                let current_theme = ui.theme();
                                let compact = Theme {
                                    control_height: (current_theme.control_height - 10.0)
                                        .max(current_theme.font_size + 6.0),
                                    foreground: current_theme.muted_foreground,
                                    ..current_theme
                                };
                                let add = ui.with_theme(compact, |ui| {
                                    ui.button(crate::i18n::label!("add-account"))
                                        .icon(I::Plus)
                                        .icon_only()
                                        .ghost()
                                        .tooltip(crate::i18n::label!("add-account"))
                                        .response()
                                });
                                if self.add_entry == Some(AddEntry::Sidebar) {
                                    ui.focus(&add);
                                    self.add_entry = None;
                                }
                                add_account = add.clicked();
                            }
                        });
                    if add_account
                        && let Some(live) = &mut self.live
                        && !open_add_account(
                            ui,
                            drawer,
                            &mut self.editor,
                            live,
                            &mut self.add_entry,
                        )
                    {
                        return;
                    }
                    for (i, name) in inbox.labels.iter().enumerate() {
                        let account_id = self
                            .live
                            .as_ref()
                            .map(|live| live.accounts[i].id.clone());
                        let account_open = matches!(current, Some(Folder::Account(index)) if index == i)
                            || account_id.as_deref().is_some_and(|id| {
                                matches!(current, Some(Folder::Server(j)) if inbox.folders.get(j).is_some_and(|(owner, _)| owner == id))
                            });
                        let response = sidebar_account(
                            ui,
                            &mut current,
                            i,
                            account_open,
                            name,
                            &count_label(inbox.unread[i]),
                        );
                        ui.tooltip(&response, name.as_str());
                        if let Some(live) = &mut self.live {
                            let account_id = live.accounts[i].id.clone();
                            let short_name = live.accounts[i].short_name(&live.accounts).to_owned();
                            let pop = live.accounts[i].pop;
                            let outcome = ui.context_menu(&response).children(|ui| {
                                live.actions.account_menu(
                                    ui,
                                    &mut live.store,
                                    &account_id,
                                    &live.accounts,
                                )
                            });
                            apply_folder_menu(
                                ui,
                                outcome,
                                live,
                                Some(&account_id),
                                &mut self.local,
                                &mut self.message,
                            );
                            let (status, last_text, synced, color, paused, can_send) = {
                                let profile = &live.accounts[i];
                                let worker = live.workers.get(&profile.id);
                                let status = worker
                                    .map_or(crate::i18n::Notice::LocalMail, Worker::display_status);
                                let last_text =
                                    worker.and_then(|w| w.last_success.as_deref()).map(|last| {
                                        crate::i18n::message("last-sync")
                                            .arg("last", last)
                                            .to_string()
                                    });
                                (
                                    status,
                                    last_text,
                                    status == crate::i18n::Notice::Synced,
                                    profile.color.unwrap_or(i),
                                    profile.paused,
                                    profile.can_send,
                                )
                            };
                            let primary = if synced {
                                last_text.as_deref().unwrap_or(status.text())
                            } else {
                                status.text()
                            };
                            let status_tip = match (synced, last_text.as_deref()) {
                                (false, Some(last)) => format!("{primary} · {last}"),
                                _ => primary.to_owned(),
                            };
                            let mut edit_account = false;
                            let mut toggle_pause = false;
                            let mut menu_outcome = None;
                            let current_theme = ui.theme();
                            let compact = Theme {
                                control_height: (current_theme.control_height - 10.0)
                                    .max(current_theme.font_size + 6.0),
                                foreground: current_theme.muted_foreground,
                                ..current_theme
                            };
                            ui.row()
                                .w_fill()
                                .pl(10)
                                .pr(2)
                                .pb(2)
                                .items_center()
                                .gap(4)
                                .children(|ui| {
                                    ui.row()
                                        .size(7, 7)
                                        .rounded_full()
                                        .bg(palette.accounts[color % 3]);
                                    let status_label = ui
                                        .text(primary)
                                        .text_size(11.5)
                                        .truncate()
                                        .w_fill()
                                        .tooltip(&status_tip);
                                    if matches!(
                                        status,
                                        crate::i18n::Notice::Error(_)
                                            | crate::i18n::Notice::UpdateCredentials
                                    ) {
                                        status_label.text_color(palette.warning);
                                    } else {
                                        status_label.muted();
                                    }
                                    ui.with_theme(compact, |ui| {
                                        toggle_pause = action(
                                            ui,
                                            if paused { I::Refresh } else { I::Pause },
                                            if paused {
                                                crate::i18n::label!("restore-mail")
                                            } else {
                                                crate::i18n::label!("pause")
                                            },
                                        );
                                        let edit_theme = if needs_credential_update(status) {
                                            Theme {
                                                foreground: palette.warning,
                                                ..compact
                                            }
                                        } else {
                                            compact
                                        };
                                        edit_account = ui.with_theme(edit_theme, |ui| {
                                            action(
                                                ui,
                                                I::Edit,
                                                if needs_credential_update(status) {
                                                    crate::i18n::label!("update-credentials")
                                                } else {
                                                    crate::i18n::label!("edit-account-settings")
                                                },
                                            )
                                        });
                                        let more_label = format!(
                                            "{} · {short_name}",
                                            crate::i18n::label!("manage-folders")
                                        );
                                        let more = crate::components::icon_button(
                                            ui,
                                            I::More,
                                            more_label.as_str(),
                                        );
                                        menu_outcome = ui.dropdown_menu(&more).children(|ui| {
                                            live.actions.account_menu(
                                                ui,
                                                &mut live.store,
                                                &account_id,
                                                &live.accounts,
                                            )
                                        });
                                    });
                                });
                            if toggle_pause
                                && let Err(error) = super::system::toggle_pause(
                                    &mut live.accounts[i],
                                    &live.store,
                                    &mut live.workers,
                                )
                            {
                                self.message = Some(crate::i18n::Notice::Error(error));
                            }
                            apply_folder_menu(
                                ui,
                                menu_outcome,
                                live,
                                Some(&account_id),
                                &mut self.local,
                                &mut self.message,
                            );
                            let worker = live.workers.get(&account_id);
                            let mut switch = false;
                            if worker.is_some_and(|w| w.uidl_missing) {
                                ui.column().w_fill().px(10).gap(3).pb(4).children(|ui| {
                                    ui.text(crate::i18n::label!("uidl-missing"))
                                        .text_sm()
                                        .text_color(palette.warning);
                                    switch = ui
                                        .button(crate::i18n::label!("switch-imap"))
                                        .small()
                                        .outline()
                                        .clicked();
                                });
                            }
                            if !can_send {
                                ui.column()
                                    .w_fill()
                                    .gap(2)
                                    .pl(21)
                                    .pr(2)
                                    .pb(4)
                                    .children(|ui| {
                                        ui.text(crate::i18n::label!("smtp-pending"))
                                            .text_sm()
                                            .text_color(palette.warning);
                                        edit_account |= ui
                                            .button(crate::i18n::label!("finish-smtp"))
                                            .link()
                                            .small()
                                            .clicked();
                                    });
                            }
                            if edit_account || switch {
                                if let Some(editor) = &mut self.editor
                                    && !editor.save(&mut live.store)
                                {
                                    return;
                                }
                                self.local = None;
                                live.wizard = Some(if switch {
                                    Wizard::imap_from_pop(&live.accounts[i])
                                } else {
                                    Wizard::new(Some(&live.accounts[i]))
                                });
                                ui.close_dialog("nav");
                            }
                            if account_open
                                && inbox.folders.iter().any(|(owner, _)| *owner == account_id)
                            {
                                ui.key(("folders", &account_id), |ui| {
                                    ui.column().w_fill().pl(15).gap(1).pb(4).children(|ui| {
                                        for (j, (owner, folder)) in
                                            inbox.folders.iter().enumerate()
                                        {
                                            if *owner == account_id {
                                                let item = ui
                                                    .sidebar_item(
                                                        &mut current,
                                                        Some(Folder::Server(j)),
                                                        zh::folder_name(folder, pop),
                                                    )
                                                    .icon(I::FolderOpen)
                                                    .response();
                                                let item_target = FolderTarget {
                                                    account: owner.clone(),
                                                    folder: folder.clone(),
                                                };
                                                let outcome =
                                                    ui.context_menu(&item).children(|ui| {
                                                        live.actions.folder_menu(
                                                            ui,
                                                            &mut live.store,
                                                            &item_target,
                                                            &live.accounts,
                                                            true,
                                                        )
                                                    });
                                                apply_folder_menu(
                                                    ui,
                                                    outcome,
                                                    live,
                                                    None,
                                                    &mut self.local,
                                                    &mut self.message,
                                                );
                                            }
                                        }
                                    });
                                });
                            }
                        }
                    }
                    if self.live.is_none() {
                        ui.sidebar_label(crate::i18n::label!("demo"));
                        if ui
                            .button(crate::i18n::label!("files"))
                            .icon(I::FolderOpen)
                            .ghost()
                            .w_fill()
                            .clicked()
                        {
                            open_local_mail(ui, true);
                        }
                    }
                });
            });
            rule(ui);
            ui.row().w_fill().h(38).items_center().px(8).children(|ui| {
                if let Some(live) = &mut self.live {
                    let action = crate::components::library::navigation_footer(ui);
                    match action {
                        Some(NavigationAction::Settings) => {
                            if let Some(editor) = &mut self.editor
                                && !editor.save(&mut live.store)
                            {
                                return;
                            }
                            live.actions.interrupt_reading();
                            self.preferences.enter(inbox.library.criteria.sort);
                            ui.request_repaint();
                            ui.close_dialog("nav");
                            return;
                        }
                        Some(NavigationAction::Folder) => {
                            let owner = match inbox.folder {
                                Folder::Account(i) => Some(live.accounts[i].id.clone()),
                                Folder::Server(i) => Some(inbox.folders[i].0.clone()),
                                _ => inbox
                                    .selected
                                    .map(|i| live.accounts[inbox.headers[i].account].id.clone()),
                            };
                            live.actions.new_folder(owner.as_deref());
                        }
                        Some(NavigationAction::Tags) => inbox.library.create_tags = true,
                        Some(NavigationAction::SmartFolder) => inbox.library.new_search(),
                        Some(NavigationAction::AddAccount) => {
                            open_add_account(
                                ui,
                                drawer,
                                &mut self.editor,
                                live,
                                &mut self.add_entry,
                            );
                            return;
                        }
                        Some(NavigationAction::OpenLocal) => {
                            open_local_mail(ui, true);
                            return;
                        }
                        None => return,
                    }
                    live.queue = None;
                    self.local = None;
                    ui.close_dialog("nav");
                    ui.request_repaint();
                }
            });
            if current != previous
                && let Some(folder) = current
            {
                inbox.enter_folder(folder, self.live.as_ref());
                if let Some(live) = &mut self.live {
                    live.queue = None;
                    live.actions.clear_selection();
                    if let Some(editor) = &mut self.editor {
                        editor.save(&mut live.store);
                    }
                }
                inbox.refresh();
                self.back();
                self.jump = Some(0);
                ui.close_dialog("nav");
            }
        });
    }

    fn empty_navigation(&mut self, ui: &mut Ui<'_>, drawer: bool) {
        ui.column().w_fill().px(12).pt(4).pb(8).children(|ui| {
            ui.button(crate::i18n::label!("compose-new"))
                .primary()
                .icon(I::Edit)
                .w_fill()
                .disabled(true)
                .tooltip(crate::i18n::label!("add-to-compose"))
                .aria_description(crate::i18n::label!("add-to-compose"));
        });
        ui.column().fill().px(8).gap(2).children(|ui| {
            if ui
                .button(crate::i18n::label!("inbox"))
                .icon(I::Inbox)
                .outline()
                .w_fill()
                .clicked()
            {
                self.back();
                ui.close_dialog("nav");
            }
            let add = ui
                .button(crate::i18n::label!("add-account"))
                .icon(I::Plus)
                .ghost()
                .w_fill()
                .response();
            if self.add_entry == Some(AddEntry::Sidebar) {
                ui.focus(&add);
                self.add_entry = None;
            }
            if add.clicked() {
                self.add_entry = Some(if drawer {
                    AddEntry::Drawer
                } else {
                    AddEntry::Sidebar
                });
                self.local = None;
                self.loading = None;
                self.live
                    .as_mut()
                    .unwrap()
                    .wizard
                    .get_or_insert_with(|| Wizard::new(None));
                ui.close_dialog("nav");
                ui.request_repaint();
            }
        });
        rule(ui);
        ui.row().w_fill().h(38).items_center().px(8).children(|ui| {
            if ui.button(crate::i18n::label!("settings")).ghost().clicked() {
                self.preferences
                    .enter(self.inbox.as_ref().unwrap().library.criteria.sort);
                self.local = None;
                ui.close_dialog("nav");
                ui.request_repaint();
            }
        });
    }

    fn empty_inbox(&mut self, ui: &mut Ui<'_>) {
        ui.row()
            .w_fill()
            .h(46)
            .px(18)
            .items_center()
            .children(|ui| {
                ui.text(crate::i18n::label!("inbox"))
                    .text_size(17)
                    .font_semibold();
            });
        rule(ui);
        let live = self.live.as_mut().unwrap();
        if live.skip_failed {
            ui.row()
                .w_fill()
                .px(20)
                .py(10)
                .items_center()
                .children(|ui| {
                    let warning = Palette::for_theme(ui.theme()).warning;
                    ui.text(crate::i18n::label!("skip-not-saved"))
                        .w_fill()
                        .text_color(warning);
                    if ui.button(crate::i18n::label!("retry")).link().clicked() {
                        live.skip_failed =
                            crate::storage::complete_onboarding(&live.store.0).is_err();
                    }
                });
        }
        ui.column()
            .fill()
            .px(20)
            .pb(32)
            .center()
            .gap(10)
            .children(|ui| {
                crate::components::logo::draw(ui, 58.);
                ui.text(crate::i18n::label!("empty-mailbox"))
                    .text_size(19)
                    .font_semibold();
                ui.column().w(390).children(|ui| {
                    ui.text(crate::i18n::label!("empty-mailbox-help"))
                        .w_fill()
                        .muted();
                });
                ui.row().gap(10).items_center().children(|ui| {
                    let add = ui
                        .button(crate::i18n::label!("add-account"))
                        .icon(I::Plus)
                        .primary()
                        .response();
                    if live.wizard.is_none() && self.add_entry.take().is_some() {
                        ui.focus(&add);
                    }
                    if add.clicked() {
                        self.add_entry = Some(AddEntry::Inbox);
                        live.wizard = Some(Wizard::new(None));
                        ui.request_repaint();
                    }
                    if ui
                        .button(crate::i18n::label!("files"))
                        .icon(I::FolderOpen)
                        .outline()
                        .clicked()
                    {
                        open_local_mail(ui, false);
                    }
                });
            });
    }

    fn work(&mut self, ui: &mut Ui<'_>, bar: &MailLayout) {
        let width = ui.window_size().0;
        let narrow = width < MailLayout::TWO_PANE_WIDTH;
        let empty = self.no_accounts();
        // CPUI initially measures children against the window. Constrain both
        // splits so wide mail content cannot expand their first layout.
        let available = if bar.sidebar {
            width - self.nav - DIVIDER
        } else {
            width
        };
        ui.column().h_fill().w(available).children(|ui| {
            ui.row()
                .h(MailLayout::TITLE_BAR_HEIGHT)
                .w_fill()
                .items_center()
                .pl(if narrow {
                    MailLayout::NARROW_LEFT_PADDING
                } else {
                    MailLayout::LEFT_PADDING
                })
                .pr(if narrow {
                    MailLayout::NARROW_RIGHT_PADDING
                } else {
                    MailLayout::RIGHT_PADDING
                })
                .gap(if narrow {
                    MailLayout::NARROW_GAP
                } else {
                    MailLayout::GAP
                })
                .drag_window()
                .children(|ui| {
                    if !bar.sidebar {
                        let nav = ui
                            .button(crate::i18n::label!("show-nav"))
                            .ghost()
                            .icon(I::Menu)
                            .icon_only()
                            .tooltip(crate::i18n::label!("show-nav"))
                            .response();
                        if std::mem::take(&mut self.focus_nav)
                            || (!empty && self.add_entry.is_some())
                        {
                            ui.focus(&nav);
                            self.add_entry = None;
                        }
                        if nav.clicked() {
                            if width >= MailLayout::SIDEBAR_WIDTH {
                                self.collapsed = false;
                            } else {
                                ui.open_dialog("nav");
                            }
                        }
                        if empty {
                            ui.button(crate::i18n::label!("compose-new"))
                                .ghost()
                                .icon(I::Edit)
                                .icon_only()
                                .disabled(true)
                                .tooltip(crate::i18n::label!("add-to-compose"))
                                .aria_description(crate::i18n::label!("add-to-compose"));
                        } else if action(ui, I::Edit, crate::i18n::label!("compose-new")) {
                            self.compose(Editor::default());
                        }
                    }
                    let inbox = self.inbox.as_mut().unwrap();
                    let theme = ui.theme();
                    let palette = Palette::for_theme(theme);
                    let contrast = theme.muted_foreground == theme.foreground;
                    let show_advanced = !empty && self.live.is_some();
                    let search_bg = if contrast {
                        theme.surface
                    } else if empty {
                        theme.muted.alpha(0.55)
                    } else {
                        theme.muted
                    };
                    let search_border = if contrast {
                        theme.border
                    } else {
                        palette.accent.alpha(0.0)
                    };
                    ui.row()
                        .w_fill()
                        .items_center()
                        .when(!bar.sidebar && width > 820.0, |row| {
                            row.pr(MailLayout::DRAG_WIDTH)
                        })
                        .children(|ui| {
                            let ((input, advanced_hovered, advanced_left), search_box) = ui
                                .row()
                                .w_fill()
                                .max_w(bar.search_width)
                                .h(theme.control_height)
                                .pl(if narrow { 7 } else { 10 })
                                .pr(if show_advanced {
                                    if narrow { 3 } else { 5 }
                                } else if narrow {
                                    7
                                } else {
                                    10
                                })
                                .gap(if narrow { 4 } else { 6 })
                                .items_center()
                                .rounded(10)
                                .bg(search_bg)
                                .border(1, search_border)
                                .when(!empty, |row| {
                                    row.hover(|s| {
                                        if contrast {
                                            s.border(1, theme.ring)
                                        } else {
                                            s.bg(theme.muted.mix(theme.foreground, 0.03))
                                        }
                                    })
                                    .focus_within(|s| {
                                        if contrast {
                                            s.bg(theme.surface)
                                                .border(1, theme.ring)
                                                .ring(2, theme.ring)
                                        } else {
                                            s.bg(theme.surface)
                                                .border(1, palette.accent)
                                                .ring(2, palette.accent.alpha(0.14))
                                        }
                                    })
                                })
                                .children_with_response(|ui| {
                                    let input = ui
                                        .text_input(&mut inbox.query)
                                        .placeholder(crate::i18n::label!("search"))
                                        .aria_label(crate::i18n::label!("search"))
                                        .icon(I::Search)
                                        .clearable()
                                        .unframed()
                                        .disabled(empty)
                                        .w_fill()
                                        .response();
                                    self.search_editing = input.focused();
                                    if self.focus_search {
                                        ui.focus(&input);
                                        self.focus_search = false;
                                    }
                                    if input.changed() {
                                        if let Some(live) = &self.live {
                                            if inbox.query.is_empty() {
                                                inbox.library.restore = true;
                                            } else if inbox.library.return_to.is_none() {
                                                inbox.library.return_to =
                                                    Some(inbox.search_origin(self.top));
                                                if !inbox.library.active() {
                                                    inbox.scope_current(&live.accounts);
                                                }
                                            }
                                        }
                                        if self.live.is_some() {
                                            // The library updates body matches and filters this frame.
                                            inbox.library.criteria.keyword.clone_from(&inbox.query);
                                        } else {
                                            inbox.refresh();
                                        }
                                        self.jump = Some(0);
                                        self.reading = false;
                                        self.local = None;
                                        self.loading = None;
                                        self.reader = Reader::new(&self.settings);
                                    }
                                    if !empty
                                        && width >= MailLayout::SIDEBAR_WIDTH
                                        && inbox.query.is_empty()
                                    {
                                        let color = if contrast {
                                            theme.muted_foreground
                                        } else {
                                            theme.muted_foreground.alpha(0.75)
                                        };
                                        ui.text("Ctrl K").text_sm().truncate().text_color(color);
                                    }
                                    let mut advanced_hovered = false;
                                    let mut advanced_left = None;
                                    if show_advanced {
                                        let sep = if contrast {
                                            theme.border
                                        } else {
                                            theme.muted_foreground.alpha(0.18)
                                        };
                                        let sep_h = (theme.control_height * 0.44).round().max(12.0);
                                        ui.column().w(1).h(sep_h).mx(1).bg(sep);
                                        let button_size = (theme.control_height - 8.0)
                                            .max(theme.font_size_sm + 6.0);
                                        let compact = Theme {
                                            control_height_sm: button_size,
                                            radius: theme.radius_sm,
                                            foreground: theme.muted_foreground,
                                            muted: if contrast {
                                                theme.secondary
                                            } else {
                                                theme.muted.mix(theme.foreground, 0.07)
                                            },
                                            ..theme
                                        };
                                        let label = crate::i18n::label!("advanced-search");
                                        let advanced = ui.with_theme(compact, |ui| {
                                            ui.button(label)
                                                .ghost()
                                                .small()
                                                .icon(I::Filter)
                                                .icon_only()
                                                .tooltip(label)
                                                .response()
                                        });
                                        if advanced.clicked() {
                                            inbox.library.advanced = true;
                                        }
                                        advanced_hovered = advanced.hovered();
                                        advanced_left = Some(advanced.rect().x);
                                    }
                                    (input, advanced_hovered, advanced_left)
                                });
                            if empty {
                                ui.tooltip_with(&search_box, crate::i18n::label!("add-to-search"))
                                    .focus_trigger(&input);
                            } else {
                                let over_text_area = !advanced_hovered
                                    && ui.pointer().is_some_and(|(x, _)| {
                                        if inbox.query.is_empty() {
                                            advanced_left.is_none_or(|edge| x < edge)
                                        } else {
                                            x < input.rect().right()
                                        }
                                    });
                                if search_box.hovered() && over_text_area {
                                    ui.set_cursor(cpui::CursorIcon::Text);
                                }
                                if search_box.clicked() {
                                    ui.focus(&input);
                                    self.search_editing = true;
                                }
                            }
                        });
                    if empty {
                        if !narrow {
                            ui.button(crate::i18n::label!("mailbox-sync"))
                                .ghost()
                                .icon(I::Refresh)
                                .disabled(true)
                                .tooltip(crate::i18n::label!("add-to-sync"))
                                .aria_description(crate::i18n::label!("add-to-sync"));
                        }
                    } else {
                        ui.key("sync-summary", |ui| {
                            if width > 820.0 {
                                if let Some(live) = &self.live {
                                    if let Some(summary) = live.sync_summary(bar.sidebar) {
                                        let theme = ui.theme();
                                        let palette = Palette::for_theme(theme);
                                        let style = Theme {
                                            foreground: if summary.warn {
                                                palette.warning
                                            } else {
                                                theme.muted_foreground
                                            },
                                            ..theme
                                        };
                                        let button = ui.with_theme(style, |ui| {
                                            ui.button(summary.text.as_str())
                                                .ghost()
                                                .small()
                                                .response()
                                        });
                                        crate::components::text_tooltip(
                                            ui,
                                            &button,
                                            summary.tooltip.as_str(),
                                        );
                                        if button.clicked() {
                                            ui.open_dialog(SYNC_DIALOG);
                                        }
                                    }
                                } else {
                                    let status = crate::i18n::label!("demo");
                                    ui.text(status).truncate().text_sm().muted().tooltip(status);
                                }
                            }
                        });
                        let (icon, label) = if self.live.is_some() {
                            (I::Refresh, crate::i18n::label!("refresh"))
                        } else if self.incoming.is_some() {
                            (I::Pause, crate::i18n::label!("syncing"))
                        } else {
                            (I::Refresh, crate::i18n::label!("sync"))
                        };
                        if action(ui, icon, label) {
                            self.toggle_sync(ui);
                        }
                    }
                    self.preferences.quick.title_bar(ui, &self.settings);
                    window_controls(ui);
                });
            rule(ui);
            if self.contact_transfers.busy()
                && !self
                    .inbox
                    .as_ref()
                    .is_some_and(|inbox| inbox.library.files_open)
            {
                ui.row().w_fill().px(12).items_center().children(|ui| {
                    ui.text(crate::i18n::label!("saving")).w_fill();
                    if ui
                        .button(crate::i18n::label!("cancel-contact-save"))
                        .ghost()
                        .clicked()
                    {
                        self.contact_transfers.cancel();
                    }
                });
            }
            if self.transfers.busy() {
                ui.row().w_fill().px(12).items_center().children(|ui| {
                    ui.text(crate::i18n::label!("saving")).w_fill();
                    if ui.button(crate::i18n::label!("cancel")).ghost().clicked() {
                        self.transfers.cancel();
                    }
                });
            }
            if let Some(text) = self.message {
                ui.row().w_fill().px(12).items_center().children(|ui| {
                    ui.text(text).w_fill();
                    if action(ui, I::Close, crate::i18n::label!("clear")) {
                        self.message = None;
                    }
                });
            }
            if empty {
                if self.local.is_some() || self.loading.is_some() {
                    self.read(ui, true);
                } else {
                    self.empty_inbox(ui);
                }
                return;
            }
            if let Some(live) = &mut self.live
                && let [account] = live.accounts.as_slice()
                && !bar.sidebar
                && !account.can_send
                && self.local.is_none()
                && live.queue.is_none()
            {
                ui.row().w_fill().px(12).items_center().children(|ui| {
                    ui.text(crate::i18n::label!("smtp-pending")).w_fill();
                    if ui
                        .button(crate::i18n::label!("finish-smtp"))
                        .link()
                        .clicked()
                    {
                        if let Some(editor) = &mut self.editor
                            && !editor.save(&mut live.store)
                        {
                            return;
                        }
                        live.wizard = Some(Wizard::new(Some(account)));
                        ui.request_repaint();
                    }
                });
            }
            self.buffers(ui);
            self.library(ui);
            self.reminder_panel(ui);
            let batch_panel = self.local.is_none()
                && self.live.as_ref().is_some_and(|live| {
                    live.queue.is_none()
                        && live.actions.selecting
                        && (!narrow || live.actions.panel_open)
                });
            if !batch_panel {
                self.organize(ui);
            }
            if self.local.is_none() && self.queue_view(ui) {
                return;
            }
            if narrow {
                if batch_panel {
                    self.restore_list = true;
                    self.organize(ui);
                } else if self.local.is_some()
                    || self.loading.is_some()
                    || (self.reading && !self.live.as_ref().is_some_and(|l| l.actions.selecting))
                {
                    self.read(ui, true);
                } else {
                    self.list(ui);
                }
            } else {
                let initial = MailLayout::default_list_width(width) - DIVIDER;
                let preferred = self.list.unwrap_or(initial);
                let mut list = preferred;
                let reading_width = (available - list - DIVIDER).max(MIN_READER);
                ui.resizable(&mut list)
                    .min(290)
                    .min_rest(MIN_READER)
                    .max(510)
                    .first(|ui| self.list(ui))
                    .second(|ui| {
                        ui.column().w(reading_width).h_fill().children(|ui| {
                            if batch_panel {
                                self.organize(ui);
                            } else {
                                self.read(ui, false);
                            }
                        });
                    });
                if list != preferred {
                    self.list = Some(list);
                    ui.request_repaint();
                }
            }
        });
    }

    fn list(&mut self, ui: &mut Ui<'_>) {
        let inbox = self.inbox.as_mut().unwrap();
        let selecting = self.live.as_ref().is_some_and(|l| l.actions.selecting);
        ui.column().fill().children(|ui| {
            let list_width = ui.available_width();
            let max_account = ((list_width - 79.0).max(0.0)) * 0.56;
            ui.row()
                .h(46)
                .w_fill()
                .pl(16)
                .pr(12)
                .items_center()
                .children(|ui| {
                    if let Some(live) = &mut self.live
                        && selecting
                    {
                        ui.text(zh::selected_count(live.actions.keys.len()))
                            .font_semibold()
                            .text_size(17);
                        ui.spacer();
                        if ui.window_size().0 < MailLayout::TWO_PANE_WIDTH
                            && ui
                                .button(crate::i18n::label!("batch-actions"))
                                .primary()
                                .disabled(live.actions.keys.is_empty())
                                .clicked()
                        {
                            live.actions.panel_open = true;
                            ui.request_repaint();
                        }
                        return;
                    }
                    let accounts = self.live.as_ref().map_or(&[][..], |live| &live.accounts);
                    let title = inbox.title(accounts);
                    if matches!(inbox.folder, Folder::Account(_)) {
                        let theme = ui.theme();
                        let (title_response, _) = crate::components::scroll_text(
                            ui,
                            &title,
                            Style::row().w_fill(),
                            17.0,
                            theme.foreground,
                            FontWeight::SEMIBOLD,
                            None,
                        );
                        ui.tooltip(&title_response, &title);
                    } else {
                        ui.text(title).font_semibold().text_size(17).truncate();
                        ui.spacer();
                    }
                    if let Some(live) = &mut self.live {
                        let raw_sort = inbox.library.criteria.sort;
                        let sort = match raw_sort {
                            1 => 1,
                            2 => 2,
                            _ => 0,
                        };
                        let options = [
                            (
                                0,
                                I::Clock,
                                crate::i18n::label!("newest-first"),
                                crate::i18n::label!("sort-newest-desc"),
                            ),
                            (
                                1,
                                I::Star,
                                crate::i18n::label!("starred-first"),
                                crate::i18n::label!("sort-starred-desc"),
                            ),
                            (
                                2,
                                I::ArrowUp,
                                crate::i18n::label!("highest-priority-first"),
                                crate::i18n::label!("sort-priority-desc"),
                            ),
                        ];
                        let current_name = options[sort as usize].2;
                        let sort_label =
                            format!("{} · {current_name}", crate::i18n::label!("sort-by"));
                        let was_open = self.sort_menu.was_open;
                        let closing = std::mem::take(&mut self.sort_menu.closing);
                        let state_key = if was_open && !closing {
                            "menu-expanded"
                        } else {
                            "menu-closed"
                        };
                        let description =
                            crate::i18n::message(state_key).arg("current", current_name);
                        let theme = ui.theme();
                        let palette = Palette::for_theme(theme);
                        let trigger_theme = Theme {
                            spacing: 0.0,
                            foreground: if sort != 0 {
                                palette.accent
                            } else {
                                theme.foreground
                            },
                            ..theme
                        };
                        let trigger = ui.with_theme(trigger_theme, |ui| {
                            ui.button("")
                                .ghost()
                                .icon(I::Sort)
                                .w(theme.control_height)
                                .aria_label(&sort_label)
                                .aria_description(description)
                                .response()
                        });
                        crate::components::text_tooltip(ui, &trigger, &sort_label);
                        if closing {
                            ui.focus(&trigger);
                        } else if was_open
                            && ui.input().preedit.is_empty()
                            && ui.key_pressed(Key::Tab)
                        {
                            ui.focus(&trigger);
                            ui.request_repaint();
                        } else {
                            let opened = ui
                                .dropdown_menu(&trigger)
                                .align(cpui::Align::End)
                                .children(|ui| {
                                    ui.menu_label(crate::i18n::label!("sort-by"));
                                    let mut chosen = None;
                                    let mut focus = None;
                                    let first = ui.take_key(Key::Home);
                                    let last = ui.take_key(Key::End);
                                    for (index, &(mode, icon, label, desc)) in
                                        options.iter().enumerate()
                                    {
                                        let current = mode == sort;
                                        let item = ui
                                            .menu_item(label)
                                            .icon(icon)
                                            .description(desc)
                                            .checked(current)
                                            .response();
                                        if item.clicked() {
                                            chosen = Some(mode);
                                        }
                                        if (!was_open && current)
                                            || (first && index == 0)
                                            || (last && index + 1 == options.len())
                                        {
                                            focus = Some(item);
                                        }
                                    }
                                    (chosen, focus)
                                });
                            if let Some((Some(mode), _)) = opened {
                                if mode != raw_sort
                                    && let Err(error) = inbox.change_sort(live, mode)
                                {
                                    self.message = Some(crate::i18n::Notice::Error(error));
                                }
                                self.sort_menu.closing = true;
                                ui.focus(&trigger);
                                ui.request_repaint();
                            } else if let Some((None, focus)) = opened {
                                self.sort_menu.open = true;
                                if let Some(item) = focus {
                                    ui.focus(&item);
                                }
                            }
                        }
                    }
                    if let Some(live) = &mut self.live {
                        let (target, listed) = folder_target(inbox, &live.accounts);
                        let trigger = ui
                            .button(crate::i18n::label!("folder-actions"))
                            .ghost()
                            .icon(I::Folder)
                            .icon_only()
                            .tooltip(crate::i18n::label!("folder-actions"))
                            .response();
                        let outcome = ui.dropdown_menu(&trigger).children(|ui| {
                            live.actions.folder_menu(
                                ui,
                                &mut live.store,
                                &target,
                                &live.accounts,
                                listed,
                            )
                        });
                        apply_folder_menu(
                            ui,
                            outcome,
                            live,
                            None,
                            &mut self.local,
                            &mut self.message,
                        );
                        let store = &mut live.store;
                        let trigger = ui
                            .button(crate::i18n::label!("list-actions"))
                            .ghost()
                            .icon(I::More)
                            .icon_only()
                            .tooltip(crate::i18n::label!("list-actions"))
                            .response();
                        let outcome = ui.dropdown_menu(&trigger).children(|ui| {
                            live.actions.resume_folder_task();
                            if ui
                                .menu_item(crate::i18n::label!("move-bulk-actions"))
                                .clicked()
                            {
                                live.actions.expanded = true;
                            }
                            // Emptying sits with the list of the trash or junk folder, as designed.
                            if listed && !target.folder.is_empty() {
                                let clear = clearable_role(store, &target.account, &target.folder)?;
                                if let Some(role) = clear {
                                    let reason = if !store.precise(&target.account)? {
                                        Some(crate::i18n::label!("delete-and-empty-unavailable"))
                                    } else if store.folder_task(&target.account)?.is_some() {
                                        Some(crate::i18n::label!("checking-folders"))
                                    } else {
                                        None
                                    };
                                    let mut item = ui
                                        .menu_item(
                                            crate::i18n::message("empty-folder-role")
                                                .arg("name", role_label(role))
                                                .to_string(),
                                        )
                                        .icon(I::Trash)
                                        .danger()
                                        .disabled(reason.is_some());
                                    if let Some(reason) = reason {
                                        item = item.tooltip(reason);
                                    }
                                    if item.clicked() {
                                        store.request_folder(
                                            &target.account,
                                            &target.folder,
                                            "clear",
                                            "",
                                        )?;
                                        return Ok(true);
                                    }
                                }
                            }
                            if ui.menu_item(crate::i18n::label!("tags-priority")).clicked() {
                                inbox.library.tags_open = true;
                                ui.open_dialog("tags");
                            }
                            Ok::<_, crate::outbox::Error>(false)
                        });
                        match outcome {
                            Some(Ok(true)) => {
                                self.local = None;
                                live.refresh_entries();
                                ui.request_repaint();
                            }
                            Some(Err(error)) => {
                                self.message = Some(crate::i18n::Notice::Error(error));
                            }
                            _ => {}
                        }
                    }
                    let (density_icon, density_tip) = if self.settings.compact {
                        (I::AlignJustify, crate::i18n::label!("density-compact-tip"))
                    } else {
                        (I::List, crate::i18n::label!("density-comfortable-tip"))
                    };
                    if action(ui, density_icon, density_tip) {
                        self.settings.compact = !self.settings.compact;
                        self.restore_list = true;
                    }
                });
            ui.row()
                .w_fill()
                .px(14)
                .pb(6)
                .gap(5)
                .items_center()
                .children(|ui| {
                    if let Some(live) = &mut self.live
                        && selecting
                    {
                        let mut theme = ui.theme();
                        theme.foreground = Palette::for_theme(theme).accent;
                        ui.with_theme(theme, |ui| {
                            if ui
                                .button(crate::i18n::label!("select-all"))
                                .small()
                                .ghost()
                                .clicked()
                            {
                                live.actions.keys = (0..inbox.visible.len())
                                    .filter_map(|row| inbox.row_key(row))
                                    .collect();
                                ui.request_repaint();
                            }
                        });
                        ui.spacer();
                        if ui
                            .button(crate::i18n::label!("cancel-selection"))
                            .small()
                            .ghost()
                            .clicked()
                        {
                            live.actions.clear_selection();
                            ui.request_repaint();
                        }
                        return;
                    }
                    if ui
                        .segmented(&mut inbox.filter)
                        .small()
                        .w_fill()
                        .children(|tabs| {
                            tabs.item(Filter::All, crate::i18n::label!("all"));
                            tabs.item(Filter::Unread, crate::i18n::label!("unread"));
                            tabs.item(Filter::Attachment, crate::i18n::label!("with-files"));
                        })
                    {
                        inbox.refresh();
                        self.reader = Reader::new(&self.settings);
                        self.jump = Some(0);
                    }
                    if let Some(live) = &mut self.live
                        && self.local.is_none()
                        && ui
                            .button(crate::i18n::label!("select-mail"))
                            .icon(I::SquareCheck)
                            .icon_only()
                            .tooltip(crate::i18n::label!("select-mail"))
                            .small()
                            .ghost()
                            .clicked()
                    {
                        live.actions.start_selection();
                        self.reading = false;
                        ui.request_repaint();
                    }
                });
            if inbox.pending > 0
                && ui
                    .button(
                        crate::i18n::message("new-message-count")
                            .arg("count", inbox.pending)
                            .to_string(),
                    )
                    .w_fill()
                    .clicked()
            {
                let previous = inbox.selected;
                inbox.reveal_new();
                if previous != inbox.selected {
                    self.reader = Reader::new(&self.settings);
                }
                self.jump = Some(0);
            }
            if inbox.visible.is_empty() {
                ui.text(crate::i18n::label!("empty")).muted().self_center();
                return;
            }
            let mut select = None;
            let mut open_with_keyboard = false;
            let mut previous_plain = false;
            let mut toggle = None;
            let mut move_to = None;
            let list = ui
                .list(inbox.visible.len())
                .estimated_row_height(if self.settings.compact { 54 } else { 72 })
                .fill()
                .row_key(|row| inbox.row_key(row).unwrap_or(inbox.visible[row] as i64))
                .show(|ui, row| {
                    let id = inbox.visible[row];
                    let h = &inbox.headers[id];
                    // Days and times are formatted here, for the rows shown, not for the mailbox.
                    let record = inbox.records.get(h.sample);
                    let day;
                    let clock;
                    let (name, subject, preview, time, portrait, attachment) =
                        if let Some(r) = record {
                            (day, clock) = r.day_time();
                            (
                                &r.name,
                                zh::subject(&r.subject),
                                if r.body_hit {
                                    r.snippet.as_str()
                                } else {
                                    r.preview.as_str()
                                },
                                inbox.library.list_time(&day, &clock),
                                None,
                                r.attachment,
                            )
                        } else {
                            let letter = &inbox.samples[h.sample];
                            (
                                &letter.name,
                                zh::subject(&letter.subject),
                                zh::SAMPLE_PREVIEW[h.sample],
                                h.time,
                                Some(h.sample),
                                !letter.attachments.is_empty(),
                            )
                        };
                    let row_view = MailRow {
                        request_focus: self
                            .focus_row
                            .take_if(|(target, _)| *target == row)
                            .map(|(_, source)| source),
                        reminder: record.and_then(|r| r.reminder),
                        priority: record.map_or(0, |r| r.priority),
                        pending: record.is_some_and(|r| r.pending),
                        tags: record
                            .map(|r| {
                                inbox
                                    .library
                                    .catalog
                                    .tags
                                    .iter()
                                    .filter(|tag| r.tags.contains(&tag.id))
                                    .map(|tag| tag.label.as_str())
                                    .collect()
                            })
                            .unwrap_or_default(),
                        highlight: inbox.query.trim(),
                        name,
                        subject,
                        preview,
                        time,
                        portrait,
                        attachment,
                        color: self
                            .live
                            .as_ref()
                            .and_then(|l| l.accounts[h.account].color)
                            .unwrap_or(h.account),
                        label: &inbox.labels[h.account],
                        max_account,
                        selecting,
                        selected: if let Some(live) = &self.live
                            && live.actions.selecting
                        {
                            live.actions.keys.contains(&inbox.records[h.sample].key)
                        } else {
                            inbox.selected == Some(id) && self.local.is_none()
                        },
                        unread: h.unread,
                        starred: h.starred,
                        star_writable: record.is_none_or(|r| r.star_writable),
                        compact: self.settings.compact,
                    };
                    let (hit, action) = row_view.show(ui, &self.art, &mut previous_plain);
                    if let (Some(record), Some(live)) = (record, &mut self.live)
                        && !live.actions.selecting
                        && let Some(command) = (MailActions {
                            record,
                            pinned: false,
                            due: None,
                        })
                        .context(ui, &hit)
                    {
                        live.request = Some((record.key, command));
                        ui.focus(&hit);
                        select = Some(id);
                        ui.request_repaint();
                        return;
                    }
                    if action == Some(RowAction::Star) {
                        toggle = Some(id);
                    }
                    if !ui.input().preedit.is_empty() {
                        return;
                    }
                    let enter = ui.key_pressed_on(&hit, Key::Enter);
                    if action == Some(RowAction::Select)
                        || (action.is_none() && (hit.clicked() || enter))
                    {
                        open_with_keyboard = enter;
                        ui.focus(&hit);
                        select = Some(id);
                    }
                    if ui.key_pressed_on(&hit, Key::Down) {
                        move_to = Some((row + 1).min(inbox.visible.len() - 1));
                    }
                    if ui.key_pressed_on(&hit, Key::Up) {
                        move_to = Some(row.saturating_sub(1));
                    }
                    if hit.focused()
                        && let Some(live) = &mut self.live
                    {
                        if ui.key_pressed_on(&hit, Key::F8) {
                            inbox.library.next_unread = true;
                            ui.request_repaint();
                        }
                        if ui.key_pressed_on(&hit, Key::Delete)
                            || ui.shortcut_pressed(cpui::Shortcut::new(Key::Delete).shift())
                        {
                            let record = &inbox.records[h.sample];
                            let trash = if live.actions.selecting {
                                !live.actions.keys.is_empty()
                                    && inbox
                                        .records
                                        .iter()
                                        .filter(|r| live.actions.keys.contains(&r.key))
                                        .all(|r| r.trash)
                            } else {
                                record.trash
                            };
                            live.actions.request = Some((
                                record.key,
                                if ui.input().shift || trash {
                                    MailAction::Delete
                                } else {
                                    MailAction::Trash
                                },
                            ));
                            ui.request_repaint();
                        }
                        if ui.shortcut_pressed(cpui::Shortcut::command('a')) {
                            live.actions.start_selection();
                            self.reading = false;
                            live.actions.keys = (0..inbox.visible.len())
                                .filter_map(|row| inbox.row_key(row))
                                .collect();
                        }
                    }
                    if ui.key_pressed_on(&hit, Key::Space)
                        && !self.live.as_ref().is_some_and(|l| l.actions.selecting)
                    {
                        if record.is_some_and(|r| !r.star_writable) {
                            self.message = Some(crate::i18n::Notice::StarLocked);
                        } else {
                            toggle = Some(id);
                        }
                    }
                });
            if let Some(row) = move_to {
                select = Some(inbox.visible[row]);
                self.focus_row = Some((row, FocusSource::Keyboard));
                ui.scroll_to_row(&list, row);
                ui.request_repaint();
            }
            if let Some(row) = self.jump.take() {
                ui.set_top_row(&list, row, 0);
                self.restore_list = false;
            } else if self.restore_list {
                ui.set_top_row(&list, self.top.0, self.top.1);
                self.restore_list = false;
            } else {
                self.top = ui.top_row(&list);
            }
            if let Some(id) = toggle
                && let Some(live) = &mut self.live
            {
                let header = &inbox.headers[id];
                let key = inbox.records[header.sample].key;
                match live
                    .store
                    .change(key, crate::organize::Change::Star(!header.starred))
                {
                    Ok(()) => {
                        let account = live.accounts[header.account].id.clone();
                        live.touch([key]);
                        live.replay_account(&account);
                        ui.request_repaint();
                    }
                    Err(error) => self.message = Some(crate::i18n::Notice::Error(error)),
                }
            } else if let Some(id) = toggle {
                inbox.headers[id].starred = !inbox.headers[id].starred;
                if inbox.folder == Folder::Starred {
                    let previous = inbox.selected;
                    inbox.refresh();
                    if previous != inbox.selected {
                        self.reader = Reader::new(&self.settings);
                    }
                }
            }
            if let Some(id) = select
                && let Some(live) = &mut self.live
                && live.request.is_none()
                && (live.actions.selecting || ui.input().shift || ui.input().command)
            {
                let actions = &mut live.actions;
                let key = inbox.records[inbox.headers[id].sample].key;
                actions.start_selection();
                self.reading = false;
                if ui.input().shift {
                    let anchor = actions.anchor.or_else(|| inbox.key()).unwrap_or(key);
                    actions.anchor = Some(anchor);
                    let position = |key| {
                        inbox
                            .visible
                            .iter()
                            .position(|i| inbox.records[inbox.headers[*i].sample].key == key)
                    };
                    if let (Some(a), Some(b)) = (position(anchor), position(key)) {
                        if !ui.input().command {
                            actions.keys.clear();
                        }
                        actions.keys.extend(
                            inbox.visible[a.min(b)..=a.max(b)]
                                .iter()
                                .map(|i| inbox.records[inbox.headers[*i].sample].key),
                        );
                    }
                } else {
                    if ui.input().command
                        && actions.keys.is_empty()
                        && let Some(previous) = inbox.key()
                    {
                        actions.keys.insert(previous);
                    }
                    actions.anchor = Some(key);
                    if !actions.keys.insert(key) {
                        actions.keys.remove(&key);
                    }
                }
                return;
            }
            if let Some(id) = select {
                inbox.selected = Some(id);
                self.reader = Reader::new(&self.settings);
                self.reader.focus_summary = open_with_keyboard;
                self.reading =
                    move_to.is_none() || ui.window_size().0 >= MailLayout::TWO_PANE_WIDTH;
                ui.request_repaint();
                self.loading = None;
                self.local = None;
            }
        });
    }

    fn read(&mut self, ui: &mut Ui<'_>, narrow: bool) {
        self.reader.no_accounts = self.no_accounts();
        let inbox = self.inbox.as_ref().unwrap();
        if self.loading.is_some() {
            ui.column().fill().center().children(|ui| {
                ui.text(crate::i18n::label!("opening"));
                if ui.button(crate::i18n::label!("cancel")).clicked() {
                    self.loading = None;
                }
            });
            return;
        }
        let queued = self.live.as_mut().and_then(|live| {
            if self.local.is_none() && live.body.is_some() && live.loaded == inbox.key() {
                live.request.take_if(|(key, a)| {
                    Some(*key) == live.loaded
                        && matches!(
                            a,
                            MailAction::Reply | MailAction::ReplyAll | MailAction::Forward
                        )
                })
            } else {
                None
            }
        });
        let live_body = self
            .live
            .as_ref()
            .filter(|l| l.loaded == inbox.key())
            .and_then(|l| l.body.as_ref());
        let Some(mail) = self
            .local
            .as_ref()
            .map(|source| &source.letter)
            .or(live_body)
            .or_else(|| inbox.current())
        else {
            let empty = inbox.selected.is_none();
            let error = self
                .live
                .as_ref()
                .filter(|l| l.loaded == inbox.key())
                .and_then(|l| l.body_error);
            ui.column().fill().center().children(|ui| {
                let hint = match error {
                    Some(crate::outbox::Error::Network) => crate::i18n::label!("body-offline"),
                    Some(error) => error.message(),
                    None if empty => crate::i18n::label!("empty"),
                    None => crate::i18n::label!("opening"),
                };
                ui.text(hint).muted();
                if error.is_some()
                    && let Some(live) = &mut self.live
                    && ui
                        .button(crate::i18n::label!("retry-loading-message"))
                        .clicked()
                {
                    live.loaded = None;
                    ui.request_repaint();
                }
                if narrow && ui.button(crate::i18n::label!("back")).clicked() {
                    self.back_to_list(FocusSource::current(ui));
                }
            });
            return;
        };
        let selected = inbox
            .selected
            .filter(|_| self.local.is_none())
            .map(|id| &inbox.headers[id]);
        let sent_account = self
            .local
            .as_ref()
            .and_then(|source| source.sent_account.as_deref());
        let owner = if let Some(account) = sent_account {
            self.live
                .as_ref()
                .and_then(|live| live.accounts.iter().position(|p| p.id == account))
        } else {
            selected.map(|header| header.account)
        };
        let origin = owner.and_then(|index| {
            if let Some(live) = &self.live {
                let profile = live.accounts.get(index)?;
                Some((
                    None,
                    profile.color.unwrap_or(index),
                    profile.short_name(&live.accounts),
                ))
            } else {
                Some((
                    Some(selected?.sample),
                    index,
                    inbox.labels.get(index)?.as_str(),
                ))
            }
        });
        let junk = self.local.is_none()
            && inbox
                .selected
                .and_then(|i| inbox.records.get(inbox.headers[i].sample))
                .is_some_and(|r| r.junk);
        self.reader
            .set_remote_policy(junk, self.settings.block_remote);
        let actions = inbox
            .selected
            .and_then(|id| inbox.records.get(inbox.headers[id].sample))
            .filter(|_| {
                self.local.is_none()
                    && self
                        .live
                        .as_ref()
                        .is_some_and(|live| !live.actions.selecting)
            })
            .map(|record| MailActions {
                record,
                due: self
                    .center
                    .due
                    .get(&record.key)
                    .filter(|r| record.reminder == Some(r.due()) && !r.missing),
                pinned: inbox
                    .library
                    .catalog
                    .pins
                    .iter()
                    .any(|(id, name)| id == &record.account && name == &record.folder),
            });
        let (mut command, area) = ui.column().fill().children(|ui| {
            if mail.missing.is_some()
                && let Some(error) = self.live.as_ref().and_then(|live| live.body_error)
            {
                ui.alert(error.message()).danger();
            }
            ui.key(
                (inbox.key(), self.local.is_some(), origin.and_then(|o| o.0)),
                |ui| {
                    self.reader.show(
                        ui,
                        &self.art,
                        mail,
                        origin,
                        narrow || self.local.is_some(),
                        actions,
                    )
                },
            )
        });
        self.settings.zoom = self.reader.zoom;
        if let Some((_, a)) = queued {
            command = match a {
                MailAction::Reply => Some(Command::Reply),
                MailAction::ReplyAll => Some(Command::ReplyAll),
                MailAction::Forward => Some(Command::Forward),
                _ => command,
            };
        }
        if self.mail_shortcuts_enabled(ui) {
            Reader::page(ui, &area);
        }
        if !self.reader.no_accounts && self.mail_shortcuts_enabled(ui) {
            if ui.shortcut_pressed(cpui::Shortcut::command('r').shift()) {
                command = Some(Command::ReplyAll);
            } else if ui.shortcut_pressed(cpui::Shortcut::command('r')) {
                command = Some(Command::Reply);
            } else if ui.shortcut_pressed(cpui::Shortcut::command('l')) {
                command = Some(Command::Forward);
            }
        }
        match command {
            Some(Command::Mail(a)) => {
                if let (Some(live), Some(key)) = (&mut self.live, inbox.key()) {
                    live.request = Some((key, a));
                    ui.request_repaint();
                }
            }
            Some(Command::Back) if narrow || self.local.is_some() => {
                self.back_to_list(FocusSource::current(ui))
            }
            Some(Command::Back) => self.back(),
            Some(Command::DownloadComplete) => {
                if let (Some(live), Some(key), Some(owner)) = (&mut self.live, inbox.key(), owner) {
                    if self.message == Some(crate::i18n::Notice::NeedComplete) {
                        self.message = None;
                    }
                    live.download_complete(key, owner, ui.waker());
                    ui.request_repaint();
                }
            }
            Some(Command::Reply | Command::ReplyAll | Command::Forward) => {
                if mail.missing == Some(crate::cache::Missing::Body)
                    || mail.missing.is_some() && matches!(command, Some(Command::Forward))
                {
                    self.message = Some(crate::i18n::Notice::NeedComplete);
                    return;
                }
                let profile = self
                    .live
                    .as_ref()
                    .and_then(|l| owner.and_then(|i| l.accounts.get(i)));
                if sent_account.is_some() && profile.is_none() {
                    self.message = Some(crate::i18n::Notice::NoSender);
                    return;
                }
                let mut editor = Editor::reply(
                    mail,
                    profile,
                    !matches!(command, Some(Command::Forward)),
                    matches!(command, Some(Command::ReplyAll)),
                );
                editor.account = owner.unwrap_or_default();
                self.compose(editor);
            }
            Some(Command::Save(files)) => self.transfers.choose(ui, files),
            Some(Command::Open(file)) => self.transfers.open(file),
            Some(Command::Visit(url)) => {
                self.message = platform::browse(&url)
                    .err()
                    .map(|_| crate::i18n::Notice::BadLink)
            }
            None => {}
        }
    }
}

fn open_local_mail(ui: &mut Ui<'_>, close_nav: bool) {
    if close_nav {
        ui.close_dialog("nav");
    }
    ui.show_file_dialog("eml", FileDialog::open_file().filter("EML", &["eml"]));
}

fn open_add_account(
    ui: &mut Ui<'_>,
    drawer: bool,
    editor: &mut Option<Editor>,
    live: &mut super::live::Live,
    add_entry: &mut Option<AddEntry>,
) -> bool {
    if let Some(draft) = editor
        && !draft.save(&mut live.store)
    {
        return false;
    }
    *add_entry = Some(if drawer {
        AddEntry::Drawer
    } else {
        AddEntry::Sidebar
    });
    live.wizard = Some(Wizard::new(None));
    ui.close_dialog("nav");
    ui.request_repaint();
    true
}

fn apply_folder_menu(
    ui: &mut Ui<'_>,
    outcome: Option<crate::outbox::Result<FolderMenuOutcome>>,
    live: &mut super::live::Live,
    account_id: Option<&str>,
    local: &mut Option<super::LocalMail>,
    message: &mut Option<crate::i18n::Notice>,
) {
    match outcome {
        Some(Ok(FolderMenuOutcome::Changed)) => {
            live.queue = None;
            *local = None;
            live.reload = true;
        }
        Some(Ok(FolderMenuOutcome::Queued)) => {
            live.queue = None;
            *local = None;
            live.refresh_entries();
            ui.request_repaint();
        }
        Some(Ok(FolderMenuOutcome::Opened)) => {
            live.queue = None;
            *local = None;
        }
        Some(Ok(FolderMenuOutcome::Sync)) => {
            if let Some(account) = account_id {
                live.refresh_account(account);
                ui.request_repaint();
            }
        }
        Some(Err(error)) => {
            *message = Some(crate::i18n::Notice::Error(error));
        }
        _ => {}
    }
}

fn sidebar_account(
    ui: &mut Ui<'_>,
    current: &mut Option<Folder>,
    index: usize,
    expanded: bool,
    name: &str,
    unread: &str,
) -> Response {
    const FONT_SIZE: f32 = 12.5;
    let mut theme = ui.theme();
    theme.font_size = theme.text_size(FONT_SIZE);
    theme.row_height = (theme.row_height - 4.0).max(theme.font_size + 6.0);
    let selected = *current == Some(Folder::Account(index));
    ui.stack().w_fill().children(|ui| {
        let hovered: bool = ui.local("hovered", || false);
        let on = ui.animate("selected", if selected { 1.0 } else { 0.0 });
        let hover = ui.animate("hover", if hovered { 1.0 } else { 0.0 });
        let focus: f32 = ui.local("focus-ring", || 0.0);
        let style = Style::item(&theme, on.max(hover * 0.5)).focus_ring(&theme, focus);
        ui.container(style).children(|ui| {
            let color = theme.muted_foreground.mix(theme.foreground, on);
            ui.icon(I::Mail)
                .size(theme.font_size + 2.0)
                .text_color(color);
            crate::components::scroll_text(
                ui,
                name,
                Style::row().w_fill(),
                FONT_SIZE,
                theme.foreground,
                FontWeight::NORMAL,
                Some(hovered),
            );
            if !unread.is_empty() {
                ui.text(unread).text_sm().muted();
            }
        });
        let clear = Color::hex(0).alpha(0.0);
        let hidden = Theme {
            foreground: clear,
            muted: clear,
            ring: clear,
            control_height: theme.row_height,
            ..theme
        };
        let description = if selected {
            if unread.is_empty() {
                crate::i18n::label!("current-page").to_owned()
            } else {
                crate::i18n::message("current-page-unread")
                    .arg("count", unread)
                    .to_string()
            }
        } else {
            unread.to_owned()
        };
        let mut response = ui.with_theme(hidden, |ui| {
            ui.button("")
                .ghost()
                .w_fill()
                .aria_role(cpui::accesskit::Role::Link)
                .aria_label(name)
                .aria_description(description)
                .response()
        });
        if response.clicked() {
            *current = Some(if expanded {
                Folder::Inbox
            } else {
                Folder::Account(index)
            });
            response.mark_changed();
        }
        let hovered_now = response.hovered();
        let hover_changed = ui.local_mut(
            "hovered",
            || false,
            |state| {
                let changed = *state != hovered_now;
                *state = hovered_now;
                changed
            },
        );
        if hover_changed {
            ui.request_repaint();
        }
        let ring = response.focus_ring();
        let ring_changed = ui.local_mut(
            "focus-ring",
            || 0.0,
            |state| {
                let changed = (*state - ring).abs() > 0.001;
                *state = ring;
                changed
            },
        );
        if ring_changed {
            ui.request_repaint();
        }
        response
    })
}
