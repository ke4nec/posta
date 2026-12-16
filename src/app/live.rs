use super::{Inbox, Posta};
use crate::{
    account::Account,
    components::{
        editor::Editor,
        queue::{Open, Queue},
        wizard::{Outcome, Wizard},
    },
    mail,
    outbox::{Entry, Error, Result, Store, now},
    platform::{self, vault},
    sync::{decode_folder, encode_folder},
};
use cpui::Ui;
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};
use zeroize::Zeroizing;

pub(super) struct Live {
    pub store: Store,
    root: PathBuf,
    pub accounts: Vec<Account>,
    pub wizard: Option<Wizard>,
    secret: Option<Zeroizing<String>>,
    pub queue: Option<Queue>,
    pub entries: Vec<Entry>,
    sync: Option<Receiver<Result<bool>>>,
    sending: Option<Receiver<Result<()>>>,
    next_sync: i64,
    next_send: i64,
    next_check: i64,
    pub status: &'static str,
    pub exit: bool,
    pub loaded: Option<i64>,
    pub body: Option<mail::Letter>,
    pub body_error: Option<Error>,
    downloading: Option<Receiver<Result<mail::Letter>>>,
}

impl Live {
    pub fn open(root: PathBuf) -> Result<Self> {
        let mut store = Store::open(&root)?;
        store.recover()?;
        let accounts = Account::load(&store)?;
        let secret = accounts
            .first()
            .and_then(|p| p.vault.as_deref())
            .and_then(vault::read);
        let wizard = accounts.is_empty().then(|| Wizard::new(None));
        let entries = store.entries()?;
        Ok(Self {
            store,
            root,
            accounts,
            wizard,
            secret,
            queue: None,
            entries,
            sync: None,
            sending: None,
            next_sync: 0,
            next_send: 0,
            next_check: 0,
            status: "本地邮件",
            exit: false,
            loaded: None,
            body: None,
            body_error: None,
            downloading: None,
        })
    }

    fn inbox(&self) -> Result<Inbox> {
        let folders = self
            .store
            .folders()?
            .into_iter()
            .map(|(id, name)| (id, decode_folder(&name)))
            .collect();
        Ok(Inbox::live(&self.accounts, self.store.index()?, folders))
    }

    pub fn refresh_entries(&mut self) {
        self.next_check = 0;
    }

    pub fn refresh(&mut self) {
        self.next_sync = 0;
        self.next_send = 0;
        self.next_check = 0;
        if self.body_error.is_some() {
            self.loaded = None;
        }
    }

    fn read(&mut self, key: Option<i64>, ui: &mut Ui<'_>) {
        if key != self.loaded {
            self.loaded = key;
            self.body = None;
            self.body_error = None;
            self.downloading = None;
            if let (Some(key), Some(profile)) = (key, self.accounts.first().cloned()) {
                let root = self.root.clone();
                let secret = self.secret.clone();
                let (tx, rx) = mpsc::channel();
                self.downloading = Some(rx);
                thread::spawn(move || {
                    let result = Store::open(&root)
                        .and_then(|db| {
                            db.fetch_body(key, &profile, secret.as_ref().map(|s| s.as_str()))
                        })
                        .and_then(|raw| mail::parse(&raw).map_err(|_| Error::Invalid));
                    let _ = tx.send(result);
                });
            }
        }
        if let Some(rx) = &self.downloading {
            match rx.try_recv() {
                Ok(Ok(letter)) => {
                    self.body = Some(letter);
                    self.downloading = None;
                }
                Ok(Err(e)) => {
                    self.body_error = Some(e);
                    self.downloading = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.request_repaint_after(Duration::from_millis(40))
                }
                Err(_) => {
                    self.body_error = Some(Error::Network);
                    self.downloading = None;
                }
            }
        }
    }

    fn poll(&mut self, ui: &mut Ui<'_>) -> Result<bool> {
        let mut reload = false;
        let stamp = now();
        ui.request_repaint_after(Duration::from_millis(500));
        if let Some(rx) = &self.sync {
            let mut done = false;
            for result in rx.try_iter() {
                match result {
                    Ok(progress) => {
                        reload = true;
                        if !progress {
                            self.status = "已同步";
                            done = true;
                            self.next_sync = stamp + 300;
                        }
                    }
                    Err(e) => {
                        self.status = e.message();
                        done = true;
                        self.next_sync = if e == Error::Auth {
                            i64::MAX
                        } else {
                            stamp + 30
                        };
                    }
                }
            }
            if done {
                self.sync = None;
            }
        }
        if let Some(rx) = &self.sending
            && let Ok(result) = rx.try_recv()
        {
            self.sending = None;
            self.next_send = match result {
                Ok(()) => 0,
                Err(e) => {
                    self.status = e.message();
                    if e == Error::Auth {
                        i64::MAX
                    } else {
                        stamp + 10
                    }
                }
            };
            self.next_check = 0;
        }
        if self.next_check > stamp {
            return Ok(reload);
        }
        self.next_check = stamp + 1;
        self.entries = self.store.entries()?;
        let Some(profile) = self.accounts.first() else {
            return Ok(reload);
        };
        let Some(secret) = self.secret.as_ref() else {
            self.status = "请在账户设置中重新输入授权码";
            return Ok(reload);
        };
        if self.sync.is_none() && stamp >= self.next_sync {
            self.status = "正在同步…";
            let (tx, rx) = mpsc::channel();
            self.sync = Some(rx);
            let (root, profile, secret) = (self.root.clone(), profile.clone(), secret.clone());
            thread::spawn(move || {
                let result = Store::open(&root)
                    .and_then(|mut db| db.sync(&profile, &secret, || tx.send(Ok(true)).is_ok()));
                let _ = tx.send(result.map(|_| false));
            });
        }
        if self.sending.is_none() && profile.can_send && stamp >= self.next_send && !self.exit {
            let task = self.store.ready(&profile.id, stamp)?;
            let copy = self
                .entries
                .iter()
                .any(|e| e.account == profile.id && e.copy == "pending");
            if task.is_some() || copy {
                let (tx, rx) = mpsc::channel();
                self.sending = Some(rx);
                let (root, profile, secret) = (self.root.clone(), profile.clone(), secret.clone());
                thread::spawn(move || {
                    let result = Store::open(&root).and_then(|mut db| {
                        if let Some(id) = task {
                            let (mut smtp, limit) = profile.outgoing.smtp(&secret)?;
                            db.submit(&mut smtp, &id, &profile.id, now(), limit)?;
                        }
                        db.save_copy(&profile.id, |wire| {
                            if profile.auto_sent {
                                return Ok(());
                            }
                            let mut session = profile.incoming.imap(&secret)?;
                            let folder = encode_folder(&profile.sent);
                            session
                                .append(&folder, wire)
                                .flag(imap::types::Flag::Seen)
                                .finish()
                                .map_err(|e| match e {
                                    imap::Error::No(_) | imap::Error::Bad(_) => Error::Rejected,
                                    _ => Error::Conflict,
                                })?;
                            Ok(())
                        })?;
                        Ok(())
                    });
                    let _ = tx.send(result);
                });
            }
        }
        Ok(reload)
    }
}

impl Posta {
    pub(super) fn setup(&mut self) {
        let result = platform::data_root()
            .ok_or(Error::Storage)
            .and_then(Live::open)
            .and_then(|live| {
                self.inbox = Some(live.inbox()?);
                self.live = Some(live);
                Ok(())
            });
        if let Err(e) = result {
            self.message = Some(e.message());
            self.inbox = Some(Inbox::live(&[], vec![], vec![]));
        }
    }

    pub(super) fn live_frame(&mut self, ui: &mut Ui<'_>) -> bool {
        let Some(live) = &mut self.live else {
            return false;
        };
        if let Some(wizard) = &mut live.wizard
            && self.local.is_none()
            && self.loading.is_none()
        {
            match wizard.show(ui, &self.art, &live.store) {
                Some(Outcome::Close) => live.wizard = None,
                Some(Outcome::Ready(secret)) => match Account::load(&live.store) {
                    Ok(accounts) => {
                        live.accounts = accounts;
                        live.secret = Some(secret);
                        live.wizard = None;
                        live.refresh();
                        if let Ok(index) = live.inbox() {
                            self.inbox = Some(index);
                        }
                    }
                    Err(e) => self.message = Some(e.message()),
                },
                None => {}
            }
            return true;
        }
        let inbox = self.inbox.as_mut().unwrap();
        match live.poll(ui) {
            Ok(true) => match live.inbox() {
                Ok(mut next) => {
                    let key = inbox.key();
                    next.folder = match inbox.folder {
                        super::inbox::Folder::Server(i) => inbox
                            .folders
                            .get(i)
                            .and_then(|f| next.folders.iter().position(|v| v == f))
                            .map(super::inbox::Folder::Server)
                            .unwrap_or_default(),
                        folder => folder,
                    };
                    next.query = std::mem::take(&mut inbox.query);
                    next.filter = inbox.filter;
                    next.selected = next
                        .headers
                        .iter()
                        .position(|h| Some(next.records[h.sample].key) == key);
                    next.refresh();
                    *inbox = next;
                }
                Err(e) => self.message = Some(e.message()),
            },
            Ok(false) => {}
            Err(e) => self.message = Some(e.message()),
        }
        if self.local.is_none()
            && live.queue.is_none()
            && (self.reading || ui.window_size().0 >= 760.)
        {
            live.read(inbox.key(), ui);
        }
        false
    }

    pub(super) fn queue_view(&mut self, ui: &mut Ui<'_>) -> bool {
        let Some(live) = &mut self.live else {
            return false;
        };
        let Some(queue) = &mut live.queue else {
            return false;
        };
        match queue.show(ui, &mut live.store, &live.entries) {
            Ok(Some(open)) => {
                live.queue = None;
                live.next_check = 0;
                match open {
                    Open::Draft(draft) => self.compose(Editor::resume(*draft)),
                    Open::Sent(raw) => match mail::parse(&raw) {
                        Ok(mail) => {
                            self.local = Some(mail);
                            self.reading = true;
                        }
                        Err(e) => self.message = Some(e),
                    },
                    Open::Back => {}
                }
            }
            Err(e) => self.message = Some(e.message()),
            _ => {}
        }
        true
    }

    pub(super) fn buffers(&mut self, ui: &mut Ui<'_>) {
        let Some(live) = &mut self.live else {
            return;
        };
        let Some(entry) = live.entries.iter().find(|e| e.hold.is_some()) else {
            live.exit = false;
            return;
        };
        let id = entry.id.clone();
        let left = (entry.hold.unwrap() - crate::outbox::millis())
            .max(0)
            .saturating_add(999)
            / 1000;
        let mut restored = None;
        ui.row()
            .w_fill()
            .gap(8)
            .px(12)
            .items_center()
            .children(|ui| {
                if live.exit {
                    ui.text("还有缓冲待发邮件").w_fill();
                    if ui.button("立即发出").clicked() {
                        for entry in &live.entries {
                            if entry.hold.is_some()
                                && let Err(e) = live.store.release(&entry.id)
                            {
                                self.message = Some(e.message());
                            }
                        }
                        live.exit = false;
                        live.next_check = 0;
                        if self.message.is_none() {
                            ui.request_close();
                        }
                    }
                    if ui.button("退回草稿").clicked() {
                        for entry in &live.entries {
                            if entry.hold.is_some()
                                && let Err(e) = live.store.undo(&entry.id)
                            {
                                self.message = Some(e.message());
                            }
                        }
                        live.exit = false;
                        live.next_check = 0;
                        if self.message.is_none() {
                            ui.request_close();
                        }
                    }
                    if ui.button("取消退出").clicked() {
                        live.exit = false;
                    }
                } else {
                    ui.text(if left > 0 {
                        format!("{left} 秒后发送")
                    } else {
                        "待发邮件".into()
                    })
                    .w_fill();
                    if ui.button("撤销发送").clicked() {
                        match live.store.undo(&id) {
                            Ok(draft) => restored = Some(draft),
                            Err(e) => self.message = Some(e.message()),
                        }
                        live.next_check = 0;
                    }
                }
            });
        if let Some(draft) = restored {
            self.compose(Editor::resume(draft));
        }
    }
}
