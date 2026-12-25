pub(crate) mod inbox;
mod library;
mod live;
mod system;
#[cfg(test)]
mod tests;
mod view;
mod worker;

use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

use crate::{
    components::{
        Artwork, FocusSource, Palette,
        editor::{Editor, SenderChoice, SenderPicker},
        reader::{FindOrigin, Reader},
    },
    mail::{self, Letter},
    platform::{self, Activation, Desktop},
    zh,
};
use cpui::{App, AppControl, Key, Options, Shortcut, Ui, Window};
use inbox::{Header, Inbox};

const MAIL_PANELS: &[&str] = &[
    "nav",
    "advanced",
    "tags",
    "drop-tag",
    "drop-group",
    "contact-files",
    "choose-contact",
    "reminders",
    "delete-mail",
    "folder-name",
    "folder-task",
    "folder-mapping",
    "assign-folder",
    "wrap",
    "sync-status",
];

/// The dialogs of the folder menu. They are declared after the shortcuts run, so the Escape
/// that closes one must not also reach the mail handlers.
const FOLDER_PANELS: [&str; 4] = [
    "folder-name",
    "folder-task",
    "folder-mapping",
    "assign-folder",
];

pub(crate) fn base_options() -> Options {
    Options::new(zh::APP)
        .size(1280, 800)
        .min_size(480, 600)
        .centered()
        // On Windows, CPUI's integrated_title_bar keeps the native title bar;
        // decorations(false) uses our custom title bar while keeping the
        // system sizing frame, shadow, rounded corners, and Snap Layouts.
        .decorations(false)
        .icon(platform::logo())
        .app_id(platform::app_id())
        .themes(Palette::theme(false), Palette::theme(true))
}

#[cfg(test)]
pub fn options() -> Options {
    base_options()
        .fonts(crate::fonts::resolve_current(&crate::settings::FontChoice::Recommended).font_set())
}

struct LocalMail {
    letter: Letter,
    sent_account: Option<String>,
    return_to_reader: bool,
    over_wizard: bool,
}

impl LocalMail {
    fn file(letter: Letter) -> Self {
        Self {
            letter,
            sent_account: None,
            return_to_reader: false,
            over_wizard: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum AddEntry {
    Inbox,
    Sidebar,
    Drawer,
    Settings,
}

#[derive(Default)]
struct SortMenu {
    open: bool,
    was_open: bool,
    closing: bool,
}

pub struct Posta {
    add_entry: Option<AddEntry>,
    focus_nav: bool,
    mailto_prompt: Option<platform::Mailto>,
    desktop: Option<Desktop>,
    live: Option<live::Live>,
    startup_failure: Option<(Option<PathBuf>, crate::outbox::Error)>,
    settings: crate::settings::Settings,
    save_settings: bool,
    saved: crate::settings::SavedSettings,
    art: Artwork,
    inbox: Option<Inbox>,
    /// Set while a thread reads the mailbox at a start.
    opening: Option<live::Opening>,
    /// Mailbox-dependent desktop events wait until the opening thread installs the mailbox.
    pending_activations: Vec<Activation>,
    samples: Option<Receiver<Inbox>>,
    incoming: Option<Receiver<Vec<Header>>>,
    loading: Option<Receiver<Result<Letter, crate::i18n::Notice>>>,
    local: Option<LocalMail>,
    reader: Reader,
    transfers: crate::components::transfer::Transfers,
    contact_transfers: crate::components::transfer::ContactTransfers,
    editor: Option<Editor>,
    sender_picker: Option<SenderPicker>,
    message: Option<crate::i18n::Notice>,
    nav: f32,
    list: Option<f32>,
    collapsed: bool,
    reading: bool,
    focus_search: bool,
    search_editing: bool,
    jump: Option<usize>,
    focus_row: Option<(usize, FocusSource)>,
    top: (usize, f32),
    restore_list: bool,
    dismiss_mail_panels: bool,
    center: crate::components::reminders::Center,
    force_quit: bool,
    hide: bool,
    confirmed: bool,
    timer: bool,
    last_tick: i64,
    visual_check: Option<std::time::Instant>,
    visuals: platform::VisualPreferences,
    preferences: crate::components::preferences::Preferences,
    sort_menu: SortMenu,
}

impl Default for Posta {
    fn default() -> Self {
        Self {
            add_entry: None,
            focus_nav: false,
            mailto_prompt: None,
            desktop: None,
            live: None,
            startup_failure: None,
            settings: Default::default(),
            save_settings: false,
            saved: Default::default(),
            art: Artwork::default(),
            inbox: None,
            opening: None,
            pending_activations: Vec::new(),
            samples: None,
            incoming: None,
            loading: None,
            local: None,
            reader: Reader::default(),
            transfers: Default::default(),
            contact_transfers: Default::default(),
            editor: None,
            sender_picker: None,
            message: None,
            nav: 213.5,
            list: None,
            collapsed: false,
            reading: false,
            focus_search: false,
            search_editing: false,
            jump: None,
            focus_row: None,
            top: (0, 0.0),
            restore_list: false,
            dismiss_mail_panels: false,
            center: Default::default(),
            force_quit: false,
            hide: false,
            confirmed: false,
            timer: false,
            last_tick: 0,
            visual_check: None,
            visuals: Default::default(),
            preferences: Default::default(),
            sort_menu: Default::default(),
        }
    }
}

impl Posta {
    pub fn new(
        desktop: Desktop,
        settings: crate::settings::Settings,
        save_settings: bool,
        active_fonts: crate::fonts::ResolvedFonts,
    ) -> Self {
        let mut preferences = crate::components::preferences::Preferences::default();
        preferences.font = crate::components::font_picker::FontPicker::new(active_fonts);
        let mut app = Self {
            desktop: Some(desktop),
            nav: settings.nav,
            list: settings.list,
            collapsed: settings.collapsed,
            reader: Reader::new(&settings),
            saved: crate::settings::SavedSettings::new(&settings),
            settings,
            message: (!save_settings).then_some(crate::i18n::Notice::SettingsFailed),
            save_settings,
            preferences,
            ..Self::default()
        };
        // The window shows while the mailbox is read; a large one takes a while to index.
        app.open(platform::data_root());
        app
    }

    fn suspend_overlays(&mut self) -> bool {
        self.preferences.suspend();
        self.dismiss_mail_panels = true;
        if let Some(live) = &mut self.live {
            live.actions.dismiss_folder_dialogs();
        }
        self.center.open = false;
        self.center.focus = None;
        if let Some(editor) = &mut self.editor
            && !editor.collapsed
        {
            if let Some(live) = &mut self.live {
                if !editor.save(&mut live.store) {
                    return false;
                }
                live.refresh_entries();
            }
            editor.collapsed = true;
        }
        true
    }

    fn reveal_mail(&mut self) {
        self.suspend_overlays();
        self.loading = None;
        self.focus_search = false;
        self.focus_row = None;
        self.restore_list = false;
        if let Some(live) = &mut self.live {
            live.queue = None;
            live.actions.clear_selection();
        }
    }

    fn open_sent(&mut self, account: String, wire: &[u8]) {
        let letter = match mail::parse(wire) {
            Ok(letter) => letter,
            Err(error) => {
                self.message = Some(error);
                return;
            }
        };
        self.reveal_mail();
        self.reader = Reader::new(&self.settings);
        self.local = Some(LocalMail {
            letter,
            sent_account: Some(account),
            return_to_reader: false,
            over_wizard: false,
        });
        self.reading = true;
    }

    fn load(&mut self, path: PathBuf) {
        let (tx, rx) = mpsc::channel();
        self.loading = Some(rx);
        self.message = None;
        thread::spawn(move || {
            let _ = tx.send(mail::open(&path));
        });
    }

    fn focus_selected_row(&mut self, source: FocusSource) {
        if let Some(inbox) = &self.inbox {
            self.focus_row = inbox
                .selected
                .and_then(|id| inbox.visible.iter().position(|&row| row == id))
                .map(|row| (row, source));
        }
    }

    fn back_to_list(&mut self, source: FocusSource) {
        let return_to_reader = self
            .local
            .as_ref()
            .is_some_and(|mail| mail.return_to_reader);
        if self.reading && !return_to_reader {
            self.focus_selected_row(source);
        }
        self.back();
        if return_to_reader {
            self.reading = true;
            self.restore_list = false;
        }
    }

    fn back(&mut self) {
        if self.local.is_some() {
            self.preferences.resume();
        }
        self.loading = None;
        self.local = None;
        self.reader = Reader::new(&self.settings);
        self.restore_list = self.reading;
        self.reading = false;
    }

    fn file_over_wizard(&self) -> bool {
        self.local.as_ref().is_some_and(|mail| mail.over_wizard)
    }

    fn no_accounts(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|live| live.accounts.is_empty())
    }

    fn open_link(&mut self, link: platform::Mailto) {
        if self.no_accounts() || self.startup_failure.is_some() {
            if let Some(wizard) = self.live.as_mut().and_then(|live| live.wizard.as_mut()) {
                wizard.pending_mailto = None;
            }
            self.mailto_prompt = Some(link);
        } else {
            self.compose_link(link);
        }
    }

    fn compose_link(&mut self, link: platform::Mailto) {
        let mut editor = Editor::mailto(link.to, link.subject, link.body);
        editor.cc = link.cc;
        editor.bcc = link.bcc;
        self.compose(editor);
    }

    fn confirm_link(&mut self, ui: &mut Ui<'_>) {
        const DIALOG: &str = "mailto-add";
        if self.mailto_prompt.is_none() || self.live.is_none() {
            return;
        }
        if !self.no_accounts() {
            if let Some(link) = self.mailto_prompt.take() {
                self.compose_link(link);
            }
            return;
        }
        if !ui.is_dialog_open(DIALOG) {
            ui.open_dialog(DIALOG);
        }
        ui.dialog(DIALOG)
            .title(crate::i18n::label!("mailto-add"))
            .children(|ui| {
                ui.text(crate::i18n::label!("mailto-add-help")).w_fill();
                ui.row().w_fill().gap(8).children(|ui| {
                    ui.spacer();
                    if ui.button(crate::i18n::label!("cancel")).clicked() {
                        self.mailto_prompt = None;
                        ui.close_dialog(DIALOG);
                    }
                    if ui
                        .button(crate::i18n::label!("add-account"))
                        .primary()
                        .clicked()
                    {
                        self.preferences.open = false;
                        self.local = None;
                        self.loading = None;
                        self.reading = false;
                        if let Some(live) = &mut self.live {
                            let wizard = live.wizard.get_or_insert_with(|| {
                                crate::components::wizard::Wizard::new(None)
                            });
                            wizard.pending_mailto = self.mailto_prompt.take();
                        }
                        ui.close_dialog(DIALOG);
                    }
                });
            });
        if ui.dialog_dismissed(DIALOG) {
            self.mailto_prompt = None;
        }
    }

    fn compose(&mut self, mut editor: Editor) {
        if self.no_accounts() || self.startup_failure.is_some() {
            return;
        }
        if self.sender_picker.is_some() {
            self.message = Some(crate::i18n::Notice::Conflict);
            return;
        }
        if let Some(live) = &mut self.live {
            if let Some(current) = &mut self.editor
                && !current.save(&mut live.store)
            {
                return;
            }
            if editor.draft.content.account.is_empty() {
                if let Some(profile) =
                    live.sender(self.inbox.as_ref(), editor.original_account.as_deref())
                {
                    editor.bind(profile);
                } else if live.accounts.len() > 1 && editor.original_account.is_none() {
                    self.sender_picker = Some(SenderPicker::new(editor));
                    return;
                }
            }
            editor.account = live
                .accounts
                .iter()
                .position(|p| p.id == editor.draft.content.account)
                .unwrap_or_default();
            live.queue = None;
            live.refresh_entries();
        } else if let Some(current) = &mut self.editor {
            current.collapsed = false;
            current.restore = true;
            self.message = Some(crate::i18n::Notice::Conflict);
            return;
        }
        self.preferences.suspend();
        self.editor = Some(editor);
    }

    fn handle_activations(&mut self, events: Vec<Activation>, app: &mut AppControl<'_>) {
        let opening = self.opening.is_some();
        let pending = if opening {
            Vec::new()
        } else {
            // Drain earlier requests first, including on failure, when open_link keeps the mailto.
            std::mem::take(&mut self.pending_activations)
        };
        for event in pending.into_iter().chain(events) {
            match event {
                Activation::Open(path) => self.load(path),
                Activation::Quit => {
                    self.force_quit = true;
                    app.request_close(Window::MAIN);
                }
                event if opening => self.pending_activations.push(event),
                Activation::Inbox => self.activate_inbox(None),
                Activation::Account(id) => self.activate_inbox(Some(&id)),
                Activation::Sync | Activation::Pause(_) if self.no_accounts() => {}
                Activation::Sync => {
                    if let Some(live) = &mut self.live {
                        live.refresh();
                    }
                }
                Activation::Pause(paused) => {
                    if let Some(live) = &mut self.live
                        && let Err(error) = live.set_paused(paused)
                    {
                        self.message = Some(crate::i18n::Notice::Error(error));
                        app.show_window(Window::MAIN);
                        app.focus_window(Window::MAIN);
                    }
                }
                Activation::Reminder(token) => {
                    if self.activate_reminder(&token) {
                        app.show_window(Window::MAIN);
                        app.focus_window(Window::MAIN);
                    }
                }
                Activation::NewMessage => self.compose(Editor::default()),
                Activation::Compose(link) => self.open_link(link),
            }
        }
    }

    fn toggle_sync(&mut self, ui: &Ui<'_>) {
        if let Some(live) = &mut self.live {
            live.refresh();
            return;
        }
        if self.desktop.is_some() {
            return;
        }
        if self.incoming.take().is_some() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.incoming = Some(rx);
        let waker = ui.waker();
        let mut next = self.inbox.as_ref().unwrap().headers.len();
        thread::spawn(move || {
            loop {
                let mut batch = Inbox::generate(next..next + 10);
                for header in &mut batch {
                    header.unread = true;
                }
                if tx.send(batch).is_err() {
                    break;
                }
                waker.wake();
                next += 10;
                thread::sleep(Duration::from_millis(500));
            }
        });
    }

    fn receive(&mut self, ui: &mut Ui<'_>) {
        // The thread wakes the loop once the mailbox is read.
        self.poll_opening(ui.waker());
        // Only a desktop without a mailbox shows the bundled sample mail.
        if self.opening.is_none() && self.inbox.is_none() && self.startup_failure.is_none() {
            let samples = self.samples.get_or_insert_with(|| {
                let (tx, rx) = mpsc::channel();
                thread::spawn(move || {
                    let _ = tx.send(Inbox::sample());
                });
                rx
            });
            if let Ok(inbox) = samples.try_recv() {
                self.inbox = Some(inbox);
                self.samples = None;
            } else {
                ui.request_repaint_after(Duration::from_millis(15));
            }
        }
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok(result) => {
                    self.loading = None;
                    match result {
                        Ok(letter) => {
                            self.suspend_overlays();
                            self.reader = Reader::new(&self.settings);
                            if let Some(live) = &mut self.live {
                                live.actions.clear_selection();
                            }
                            let return_to_reader = self
                                .local
                                .as_ref()
                                .map_or(self.reading, |mail| mail.return_to_reader);
                            let over_wizard =
                                self.live.as_ref().is_some_and(|live| live.wizard.is_some());
                            self.local = Some(LocalMail {
                                return_to_reader,
                                over_wizard,
                                ..LocalMail::file(letter)
                            });
                            self.reading = true;
                        }
                        Err(e) => {
                            if self.preferences.open {
                                self.preferences.message = Some(e.into());
                            } else {
                                self.message = Some(e);
                            }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.request_repaint_after(Duration::from_millis(15))
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.loading = None;
                    self.message = Some(crate::i18n::Notice::ReadFailed);
                }
            }
        }
        if let (Some(inbox), Some(rx)) = (&mut self.inbox, &self.incoming) {
            for batch in rx.try_iter() {
                inbox.append(batch);
            }
        }
    }

    fn mail_shortcuts_enabled(&self, ui: &Ui<'_>) -> bool {
        ui.input().preedit.is_empty()
            && !self.sort_menu.open
            && self.sender_picker.is_none()
            && !self.search_editing
            && !self.reader.editing_find()
            && self.editor.as_ref().is_none_or(|editor| editor.collapsed)
            && self
                .live
                .as_ref()
                .is_none_or(|live| live.exit.is_none() && !live.actions.editing_folder)
            && !ui.is_dialog_open("remove-account")
            && !MAIL_PANELS.iter().any(|name| ui.is_dialog_open(*name))
            && !self
                .inbox
                .as_ref()
                .and_then(Inbox::key)
                .is_some_and(|key| ui.is_dialog_open(("mail-actions", key)))
    }

    fn shortcuts(&mut self, ui: &mut Ui<'_>) {
        if self.sender_picker.is_some() || !ui.input().preedit.is_empty() {
            return;
        }
        if self.no_accounts() {
            if self.local.is_some() && !ui.is_dialog_open("nav") && !self.reader.more_open {
                if ui.shortcut_pressed(Shortcut::command('f')) {
                    self.reader.find(FindOrigin::Toolbar);
                }
                if ui.take_key(Key::Escape) && !self.reader.dismiss() {
                    self.back_to_list(FocusSource::Keyboard);
                }
            }
            return;
        }
        if self.mail_shortcuts_enabled(ui) {
            if ui.shortcut_pressed(Shortcut::command('n')) {
                self.compose(Editor::default());
                return;
            }
            if self.local.is_none()
                && let Some(live) = &mut self.live
                && live.queue.is_none()
                && let Some(key) = self.inbox.as_ref().and_then(Inbox::key)
            {
                let read = ui.shortcut_pressed(Shortcut::command('q'));
                if read || ui.shortcut_pressed(Shortcut::command('u')) {
                    live.actions.request =
                        Some((key, crate::components::mail_actions::MailAction::Read(read)));
                }
            }
        }
        if self.editor.as_ref().is_some_and(|e| !e.collapsed) {
            return;
        }
        if ui.shortcut_pressed(Shortcut::command('f')) {
            if self.local.is_some()
                || ((self.reading || ui.window_size().0 >= 760.0)
                    && (self.inbox.as_ref().and_then(Inbox::current).is_some()
                        || self.live.as_ref().is_some_and(|live| {
                            live.queue.is_none()
                                && !live.actions.selecting
                                && live.body.is_some()
                                && live.loaded == self.inbox.as_ref().and_then(Inbox::key)
                        })))
            {
                self.reader.find(if self.search_editing {
                    FindOrigin::Search
                } else if self.local.is_none() && ui.window_size().0 >= 760. {
                    FindOrigin::List
                } else {
                    FindOrigin::Toolbar
                });
            } else {
                self.focus_search = true;
            }
        }
        if ui.shortcut_pressed(Shortcut::command('k'))
            || ui.shortcut_pressed(Shortcut::command('e'))
        {
            self.focus_search = true;
            self.back();
        }
        let folder_panel = FOLDER_PANELS.iter().any(|key| ui.is_dialog_open(*key));
        if ui.key_pressed(Key::Escape)
            && !folder_panel
            && !ui.is_dialog_open("nav")
            && !self.reader.dismiss()
        {
            if self.local.is_some() {
                ui.take_key(Key::Escape);
            }
            if let Some(live) = &mut self.live
                && live.actions.selecting
                && self.local.is_none()
                && live.queue.is_none()
                && !ui.is_dialog_open("tags")
                && !ui.is_dialog_open("delete-mail")
            {
                if live.actions.panel_open && ui.window_size().0 < 760. {
                    live.actions.panel_open = false;
                } else {
                    live.actions.clear_selection();
                    self.focus_selected_row(FocusSource::Keyboard);
                }
                ui.request_repaint();
            } else {
                self.back_to_list(FocusSource::Keyboard);
            }
        }
        if self.reader.restore_after_find(FindOrigin::Search).is_some() {
            self.focus_search = true;
        }
        if ui.window_size().0 >= 760.
            && let Some(source) = self.reader.restore_after_find(FindOrigin::List)
        {
            self.focus_selected_row(source);
        }
        if ui.key_pressed(Key::F5) && self.inbox.is_some() {
            self.toggle_sync(ui);
        }
    }
}

impl App for Posta {
    fn update(&mut self, app: &mut AppControl<'_>) {
        if app.windows().is_empty() {
            self.center.clear_notices(self.desktop.as_ref());
            app.quit();
            return;
        }
        // A window that starts hidden, in the tray, has no frame to take the mailbox from.
        self.poll_opening(app.waker());
        if let Some(desktop) = &mut self.desktop {
            desktop.ensure_tray();
        }
        if let Err(e) = self.system_tick(app) {
            self.message = Some(crate::i18n::Notice::Error(e));
        }
        if let Some(desktop) = &mut self.desktop {
            let events = desktop.poll(app);
            self.handle_activations(events, app);
        }
    }

    fn close_requested(&mut self, _: Window) -> bool {
        if self.transfers.busy() || self.contact_transfers.busy() || self.preferences.busy.is_some()
        {
            self.message = Some(crate::i18n::Notice::Saving);
            self.confirmed = false;
            return false;
        }
        if let Some(live) = &mut self.live {
            if let Some(editor) = &mut self.editor
                && !editor.save(&mut live.store)
            {
                return false;
            }
            if self.settings.to_tray
                && !self.force_quit
                && self.desktop.as_ref().is_some_and(|d| d.has_tray())
            {
                self.hide = true;
                return false;
            }
            if live.exit.is_some() && !self.confirmed {
                return false;
            }
            if !self.confirmed {
                match live.store.pending_letters() {
                    Ok(n) if n > 0 => {
                        let paused = match live.store.pause_holds(crate::outbox::millis()) {
                            Ok(count) => count,
                            Err(e) => {
                                self.message = Some(crate::i18n::Notice::Error(e));
                                return false;
                            }
                        };
                        live.exit = Some(crate::components::send_buffer::ExitPrompt {
                            pending: n,
                            paused,
                            error: None,
                        });
                        live.refresh_entries();
                        live.wizard = None;
                        return false;
                    }
                    Err(e) => {
                        self.message = Some(crate::i18n::Notice::Error(e));
                        return false;
                    }
                    _ => {}
                }
            }
        } else if let Some(editor) = &mut self.editor {
            editor.request_discard();
            return false;
        }
        if self.save_settings
            && let Some(root) = self
                .live
                .as_ref()
                .map(|live| live.root.clone())
                .or_else(platform::data_root)
            && self.saved.save_on_exit(&root, &self.settings).is_err()
        {
            self.confirmed = false;
            self.message = Some(crate::i18n::Notice::SettingsFailed);
            return false;
        }
        if let Some(live) = &mut self.live {
            live.wizard = None;
        }
        self.mailto_prompt = None;
        true
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.preferences.quick.blocked = self.editor.as_ref().is_some_and(|e| e.confirming());
        self.preferences.quick.composing = self.editor.as_ref().is_some_and(|e| !e.collapsed);
        let cancel_menu = self.preferences.quick.active()
            && ui.input().preedit.is_empty()
            && ui.take_key(Key::Escape);
        self.frame(ui);
        self.confirm_link(ui);
        let quick = &mut self.preferences.quick;
        quick.menus(ui, cancel_menu);
        if let Some(choice) = quick.selected.take() {
            use crate::settings::Choice;
            choice.apply(&mut self.settings);
            match choice {
                Choice::Language(language) => {
                    crate::i18n::change(ui, language);
                    if let Some(desktop) = &self.desktop {
                        desktop.refresh_tray_text();
                    }
                }
                Choice::Theme(mode) => ui.set_appearance(mode.appearance()),
            }
            quick.failed = if self.save_settings {
                self.live
                    .as_ref()
                    .is_none_or(|live| self.saved.select(&live.root, choice).is_err())
            } else {
                self.desktop.is_some()
            };
            ui.request_repaint();
        }
        if quick.failed {
            let width = (ui.window_size().0 - 24.).min(520.);
            ui.overlay(cpui::Place::At(12., 54.))
                .w(width)
                .children(|ui| {
                    let background = ui.theme().background;
                    ui.row()
                        .w_fill()
                        .bg(background)
                        .items_center()
                        .children(|ui| {
                            ui.text(crate::i18n::label!("settings-save-failed"))
                                .w_fill();
                            if crate::components::action(
                                ui,
                                cpui::IconName::Close,
                                crate::i18n::label!("close"),
                            ) {
                                quick.failed = false;
                            }
                        });
                });
        }
    }
}

impl Posta {
    fn frame(&mut self, ui: &mut Ui<'_>) {
        // CPUI would blur the focused field or submit a form before the IME finishes.
        if !ui.input().preedit.is_empty() {
            for key in [
                Key::Escape,
                Key::Enter,
                Key::Up,
                Key::Down,
                Key::Home,
                Key::End,
            ] {
                ui.take_key(key);
            }
        }
        if self.desktop.is_some()
            && self
                .visual_check
                .is_none_or(|last| last.elapsed() >= Duration::from_secs(1))
        {
            self.visual_check = Some(std::time::Instant::now());
            let next = platform::visual_preferences();
            if next != self.visuals {
                self.visuals = next;
                let (light, dark) = Palette::themes(next);
                ui.set_themes(light, dark);
            }
        }
        if let Some(result) = self.transfers.update(ui) {
            self.message = Some(result);
        }
        if let Some((refreshed, status)) = self.contact_transfers.update(ui) {
            if let Some(live) = &mut self.live {
                if refreshed
                    && live
                        .body
                        .as_ref()
                        .is_some_and(|mail| mail.missing.is_some())
                {
                    live.invalidate_mail();
                }
                live.reload |= refreshed;
            }
            if !self
                .inbox
                .as_ref()
                .is_some_and(|inbox| inbox.library.files_open)
            {
                self.message = Some(status);
            } else if self.message == Some(crate::i18n::Notice::Saving) {
                self.message = None;
            }
        }
        self.receive(ui);
        // Receiving an external EML can request dismissal in this very frame.
        if std::mem::take(&mut self.dismiss_mail_panels) {
            for &panel in MAIL_PANELS {
                if ui.is_dialog_open(panel) {
                    ui.close_dialog(panel);
                }
            }
            if let Some(inbox) = &mut self.inbox {
                inbox.library.tags_open = false;
                inbox.library.files_open = false;
            }
        }
        if self.preferences.update()
            && let Some(live) = &mut self.live
        {
            if let Some(account) = self.preferences.cleaning_account.take()
                && let Some(key) = live.loaded
                && self.inbox.as_ref().is_some_and(|inbox| {
                    inbox
                        .records
                        .iter()
                        .any(|r| r.key == key && r.account == account)
                })
            {
                live.invalidate_mail();
                if self.local.is_none() {
                    self.reader = Reader::new(&self.settings);
                }
            }
            live.reload = true;
        }
        if self.inbox.is_some()
            && self.mailto_prompt.is_none()
            && !self.preferences.open
            && !self.preferences.quick.active()
            && !self.sort_menu.open
            && self
                .live
                .as_ref()
                .is_none_or(|l| l.exit.is_none() && (l.wizard.is_none() || self.file_over_wizard()))
        {
            self.shortcuts(ui);
        }
        self.sort_menu.was_open = std::mem::take(&mut self.sort_menu.open);
        if !self.preferences.open
            && self.editor.as_ref().is_none_or(|e| e.collapsed)
            && let Some(path) = ui.dropped_files().first()
        {
            self.load(path.clone());
        }
        if let Some(path) = ui.file_dialog_result("eml").and_then(|v| v.first()) {
            self.load(path.clone());
        }
        if self.desktop.is_some() {
            self.settings.track(ui);
        }
        if self.live_frame(ui) {
            return;
        }
        if self.inbox.is_some() {
            self.layout(ui);
            if let Some(live) = &mut self.live {
                match live.actions.trash_notice(ui, &mut live.store) {
                    Ok(Some(restored)) => {
                        live.touch(restored);
                        live.refresh();
                    }
                    Ok(None) => {}
                    Err(error) => self.message = Some(crate::i18n::Notice::Error(error)),
                }
            }
            if self.desktop.is_some() {
                self.settings.nav = self.nav;
                self.settings.list = self.list;
                self.settings.collapsed = self.collapsed;
            }
        } else {
            // The same title bar as the pages it stands in for, which then arrive without a jump.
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
                        crate::components::window_controls(ui);
                    });
                ui.column().fill().center().children(|ui| {
                    if let Some((_, error)) = &self.startup_failure {
                        ui.text(crate::i18n::label!("accounts-unavailable"))
                            .font_semibold();
                        ui.text(error.message()).muted();
                        if ui.button(crate::i18n::label!("retry")).primary().clicked() {
                            let (root, _) = self.startup_failure.take().unwrap();
                            self.open(root.or_else(platform::data_root));
                            ui.request_repaint();
                        }
                    } else {
                        ui.text(crate::i18n::label!("opening-mailbox"));
                    }
                });
            });
        }
        if self.live.as_ref().is_some_and(|live| live.exit.is_some()) {
            self.exit_prompt(ui);
            return;
        }
        if let Some(live) = &mut self.live
            && let Some(mut picker) = self.sender_picker.take()
        {
            match picker.show(ui, &mut live.accounts, &live.store) {
                Some(SenderChoice::Use(index)) => {
                    picker.editor.bind(&live.accounts[index]);
                    self.compose(picker.editor);
                    ui.request_repaint();
                }
                Some(SenderChoice::Cancel) => ui.request_repaint(),
                None => self.sender_picker = Some(picker),
            }
            return;
        }
        if self.preferences.open {
            return;
        }
        if let Some(editor) = &mut self.editor {
            editor.restore |= std::mem::take(&mut self.preferences.quick.return_to_body);
            let close = if let Some(live) = &mut self.live {
                let result = editor.show(ui, Some(&mut live.store), &live.accounts, &live.entries);
                if result {
                    live.refresh_entries();
                }
                result
            } else {
                editor.show(ui, None, &[], &[])
            };
            if close {
                self.editor = None;
                self.preferences.resume();
            }
        }
        self.sync_dialog(ui);
    }
}
