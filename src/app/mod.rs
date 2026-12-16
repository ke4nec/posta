pub(crate) mod inbox;
mod library;
mod live;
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
    components::{Artwork, Palette, editor::Editor, reader::Reader},
    mail::{self, Letter},
    platform::{self, Activation, Desktop},
    zh,
};
use cpui::{App, AppControl, FontSpec, Key, Options, Shortcut, Ui, Window};
use inbox::{Header, Inbox};

pub fn options() -> Options {
    let mut options = Options::new(zh::APP_TITLE)
        .size(1280, 800)
        .min_size(480, 600)
        .centered()
        .integrated_title_bar(true)
        .icon(platform::logo())
        .app_id("Posta.Desktop")
        .font(FontSpec::Name("Segoe UI".into()))
        .mono_font(FontSpec::Name("Consolas".into()))
        .themes(Palette::theme(false), Palette::theme(true));
    options
        .fonts
        .ui
        .push(FontSpec::Name("Microsoft YaHei UI".into()));
    options.fonts.cjk_language = Some("zh-CN".into());
    options
}

pub struct Posta {
    desktop: Option<Desktop>,
    live: Option<live::Live>,
    settings: crate::settings::Settings,
    save_settings: bool,
    art: Artwork,
    inbox: Option<Inbox>,
    samples: Option<Receiver<Inbox>>,
    incoming: Option<Receiver<Vec<Header>>>,
    loading: Option<Receiver<Result<Letter, &'static str>>>,
    local: Option<Letter>,
    reader: Reader,
    transfers: crate::components::transfer::Transfers,
    editor: Option<Editor>,
    message: Option<&'static str>,
    compact: bool,
    nav: f32,
    list: Option<f32>,
    collapsed: bool,
    reading: bool,
    focus_search: bool,
    jump: Option<usize>,
    focus_row: Option<usize>,
    top: (usize, f32),
    restore_list: bool,
}

impl Default for Posta {
    fn default() -> Self {
        Self {
            desktop: None,
            live: None,
            settings: Default::default(),
            save_settings: false,
            art: Artwork::default(),
            inbox: None,
            samples: None,
            incoming: None,
            loading: None,
            local: None,
            reader: Reader::default(),
            transfers: Default::default(),
            editor: None,
            message: None,
            compact: false,
            nav: 213.5,
            list: None,
            collapsed: false,
            reading: false,
            focus_search: false,
            jump: None,
            focus_row: None,
            top: (0, 0.0),
            restore_list: false,
        }
    }
}

impl Posta {
    pub fn new(desktop: Desktop, settings: std::io::Result<crate::settings::Settings>) -> Self {
        let available = settings.is_ok();
        let settings = settings.unwrap_or_default();
        let mut app = Self {
            desktop: Some(desktop),
            nav: settings.nav,
            list: settings.list,
            collapsed: settings.collapsed,
            compact: settings.compact,
            reader: Reader::new(settings.zoom),
            settings,
            message: (!available).then_some(zh::SETTINGS_FAILED),
            save_settings: available,
            ..Self::default()
        };
        app.setup();
        app
    }

    fn load(&mut self, path: PathBuf) {
        let (tx, rx) = mpsc::channel();
        self.reader = Reader::new(self.settings.zoom);
        self.loading = Some(rx);
        self.local = None;
        self.reading = true;
        self.message = None;
        thread::spawn(move || {
            let _ = tx.send(mail::open(&path));
        });
    }

    fn back(&mut self) {
        self.loading = None;
        self.local = None;
        self.reader = Reader::new(self.settings.zoom);
        self.restore_list = self.reading;
        self.reading = false;
    }

    fn compose(&mut self, mut editor: Editor) {
        if let Some(live) = &mut self.live {
            if let Some(current) = &mut self.editor
                && !current.save(&mut live.store)
            {
                return;
            }
            if editor.draft.content.account.is_empty()
                && let Some(profile) =
                    live.sender(self.inbox.as_ref(), editor.original_account.as_deref())
            {
                editor.bind(profile);
            }
            editor.account = live
                .accounts
                .iter()
                .position(|p| p.id == editor.draft.content.account)
                .unwrap_or_default();
            for entry in live
                .entries
                .iter()
                .filter(|e| e.account == editor.draft.content.account)
            {
                for (address, state, _, _) in &entry.recipients {
                    if state == "submitted"
                        && !editor.recipients.recent.contains(address)
                        && editor.recipients.recent.len() < 100
                    {
                        editor.recipients.recent.push(address.clone());
                    }
                }
            }
            live.queue = None;
            live.refresh_entries();
        } else if let Some(current) = &mut self.editor {
            current.collapsed = false;
            current.restore = true;
            self.message = Some(zh::CONFLICT);
            return;
        }
        self.editor = Some(editor);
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
        if self.inbox.is_none() {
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
                    self.reader = Reader::new(self.settings.zoom);
                    match result {
                        Ok(letter) => self.local = Some(letter),
                        Err(e) => {
                            self.back();
                            self.message = Some(e);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.request_repaint_after(Duration::from_millis(15))
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.back();
                    self.message = Some(zh::READ_FAILED);
                }
            }
        }
        if let (Some(inbox), Some(rx)) = (&mut self.inbox, &self.incoming) {
            for batch in rx.try_iter() {
                inbox.append(batch);
            }
        }
    }

    fn shortcuts(&mut self, ui: &mut Ui<'_>) {
        if !ui.input().preedit.is_empty() {
            return;
        }
        if ui.shortcut_pressed(Shortcut::command('n')) {
            self.compose(Editor::default());
        }
        if self.editor.as_ref().is_some_and(|e| !e.collapsed) {
            return;
        }
        if ui.shortcut_pressed(Shortcut::command('f')) {
            if self.local.is_some()
                || (self.inbox.as_ref().and_then(Inbox::current).is_some()
                    && (self.reading || ui.window_size().0 >= 760.0))
            {
                self.reader.find();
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
        if ui.key_pressed(Key::Escape) && !ui.is_dialog_open("nav") && !self.reader.dismiss() {
            self.back();
        }
        if ui.key_pressed(Key::F5) && self.inbox.is_some() {
            self.toggle_sync(ui);
        }
    }
}

impl App for Posta {
    fn update(&mut self, app: &mut AppControl<'_>) {
        if app.windows().is_empty() {
            app.quit();
            return;
        }
        if let Some(desktop) = &mut self.desktop {
            for event in desktop.poll(app) {
                match event {
                    Activation::Open(path) => self.load(path),
                    Activation::Inbox => self.back(),
                    Activation::Account(id) => {
                        self.back();
                        if let (Some(live), Some(inbox)) = (&mut self.live, &mut self.inbox)
                            && let Some(index) = live.accounts.iter().position(|a| a.id == id)
                        {
                            live.queue = None;
                            inbox.folder = inbox::Folder::Account(index);
                            inbox.filter = Default::default();
                            inbox.query.clear();
                            inbox.refresh();
                            self.jump = Some(0);
                        }
                    }
                    Activation::Compose { to, subject, body } => {
                        self.compose(Editor::mailto(to, subject, body))
                    }
                }
            }
        }
    }

    fn close_requested(&mut self, _: Window) -> bool {
        if let Some(live) = &mut self.live {
            if let Some(editor) = &mut self.editor
                && !editor.save(&mut live.store)
            {
                return false;
            }
            match live.store.holds() {
                Ok(holds) if !holds.is_empty() => {
                    live.exit = true;
                    live.refresh_entries();
                    live.wizard = None;
                    return false;
                }
                Err(e) => {
                    self.message = Some(e.message());
                    return false;
                }
                _ => {}
            }
        } else if let Some(editor) = &mut self.editor {
            editor.collapsed = false;
            editor.discard = true;
            return false;
        }
        if self.transfers.busy() {
            self.message = Some(zh::SAVING);
            return false;
        }
        if self.save_settings
            && let Some(root) = platform::data_root()
            && self.settings.save(&root).is_err()
        {
            self.save_settings = false;
            self.message = Some(zh::SETTINGS_FAILED);
            return false;
        }
        true
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        if let Some(result) = self.transfers.update(ui) {
            self.message = Some(result);
        }
        self.receive(ui);
        if self
            .live
            .as_ref()
            .is_none_or(|l| l.wizard.is_none() || self.local.is_some())
        {
            self.shortcuts(ui);
        }
        if self.editor.as_ref().is_none_or(|e| e.collapsed)
            && let Some(path) = ui.dropped_files().first()
        {
            self.load(path.clone());
        }
        if let Some(path) = ui.file_dialog_result("eml").and_then(|v| v.first()) {
            self.load(path.clone());
        }
        if self.live_frame(ui) {
            return;
        }
        if self.inbox.is_some() {
            self.layout(ui);
            if self.desktop.is_some() {
                self.settings.track(ui);
                self.settings.nav = self.nav;
                self.settings.list = self.list;
                self.settings.collapsed = self.collapsed;
                self.settings.compact = self.compact;
                self.settings.zoom = self.reader.zoom;
            }
        } else {
            ui.column().fill().center().children(|ui| {
                ui.text(zh::OPENING);
            });
        }
        if let Some(editor) = &mut self.editor {
            let close = if let Some(live) = &mut self.live {
                let result = editor.show(ui, Some(&mut live.store), &live.accounts);
                if result {
                    live.refresh_entries();
                }
                result
            } else {
                editor.show(ui, None, &[])
            };
            if close {
                self.editor = None;
            }
        }
    }
}
