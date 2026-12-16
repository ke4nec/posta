use super::{Inbox, Posta, inbox::Folder, worker::Worker};
use crate::{
    account::Account,
    components::{
        editor::Editor,
        queue::{Open, Queue},
        wizard::{Outcome, Wizard},
    },
    mail,
    outbox::{Entry, Error, Result, Store, now},
    platform,
    sync::decode_folder,
};
use cpui::Ui;
use std::collections::HashMap;
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

pub(super) struct Live {
    pub store: Store,
    pub root: PathBuf,
    indexing: Option<Receiver<Result<bool>>>,
    background: Option<Receiver<Result<Vec<crate::sync::Record>>>>,
    pub(super) sync_changed: bool,
    pub(super) arrivals: std::collections::HashSet<i64>,
    pub accounts: Vec<Account>,
    pub wizard: Option<Wizard>,
    pub workers: HashMap<String, Worker>,
    pub queue: Option<Queue>,
    pub request: Option<(i64, crate::components::mail_actions::MailAction)>,
    pub entries: Vec<Entry>,
    next_check: i64,
    pub status: &'static str,
    pub exit: bool,
    pub reload: bool,
    pub actions: crate::components::organizer::Organizer,
    pub loaded: Option<i64>,
    refresh_body_index: bool,
    pub body: Option<mail::Letter>,
    pub body_error: Option<Error>,
    downloading: Option<Receiver<Result<mail::Letter>>>,
}

impl Live {
    pub fn open(root: PathBuf) -> Result<Self> {
        let mut store = Store::open(&root)?;
        store.recover()?;
        let _ = store.clean_vault();
        let accounts = Account::load(&store)?;
        let workers = accounts
            .iter()
            .map(|a| (a.id.clone(), Worker::new(a)))
            .collect();
        let wizard = accounts.is_empty().then(|| Wizard::new(None));
        let entries = store.entries()?;
        let (tx, rx) = mpsc::channel();
        let dir = root.clone();
        thread::spawn(move || {
            let _ = tx.send(Store::open(&dir).and_then(|db| {
                let before = db.0.total_changes();
                db.reindex(None)?;
                Ok(db.0.total_changes() != before)
            }));
        });
        Ok(Self {
            indexing: Some(rx),
            background: None,
            sync_changed: false,
            arrivals: Default::default(),
            store,
            root,
            accounts,
            wizard,
            workers,
            queue: None,
            request: None,
            entries,

            next_check: 0,
            status: "本地邮件",
            exit: false,
            reload: false,
            actions: Default::default(),
            loaded: None,
            refresh_body_index: false,
            body: None,
            body_error: None,
            downloading: None,
        })
    }

    pub(super) fn inbox(&self) -> Result<Inbox> {
        self.with_records(self.store.index()?)
    }

    // Coalesce network updates while one snapshot is loading. Local actions take priority.
    pub(super) fn discard_snapshot(&mut self) {
        self.background = None;
        self.sync_changed = false;
    }

    fn next_inbox(&mut self, local_change: bool, waker: cpui::Waker) -> Result<Option<Inbox>> {
        if local_change {
            self.discard_snapshot();
            return self.inbox().map(Some);
        }
        let mut next = None;
        if let Some(rx) = &self.background {
            match rx.try_recv() {
                Ok(result) => {
                    self.background = None;
                    next = Some(self.with_records(result?)?);
                }
                Err(mpsc::TryRecvError::Empty) => return Ok(None),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.background = None;
                    return Err(Error::Storage);
                }
            }
        }
        if std::mem::take(&mut self.sync_changed) {
            let (tx, rx) = mpsc::channel();
            self.background = Some(rx);
            let root = self.root.clone();
            thread::spawn(move || {
                if tx
                    .send(Store::open(&root).and_then(|db| db.index()))
                    .is_ok()
                {
                    waker.wake();
                }
            });
        }
        Ok(next)
    }

    fn with_records(&self, records: Vec<crate::sync::Record>) -> Result<Inbox> {
        let folders = self
            .store
            .folders()?
            .into_iter()
            .map(|(id, name)| (id, decode_folder(&name)))
            .collect();
        let mut inbox = Inbox::live(&self.accounts, records, folders);
        inbox
            .library
            .load(&self.store, &self.accounts, &inbox.folders)?;
        inbox.library.criteria.sort = self.store.view_sort("inbox")?;
        inbox.refresh();
        Ok(inbox)
    }

    pub fn reading_body(&self) -> bool {
        self.downloading.is_some() || self.indexing.is_some()
    }
    pub fn refresh_entries(&mut self) {
        self.next_check = 0;
    }

    pub fn refresh(&mut self) {
        for worker in self.workers.values_mut() {
            worker.refresh();
        }
        self.next_check = 0;
        if self.body_error.is_some() {
            self.loaded = None;
        }
    }

    pub fn sender(&self, inbox: Option<&Inbox>, original: Option<&str>) -> Option<&Account> {
        if let Some(id) = original {
            return self.accounts.iter().find(|p| p.id == id);
        }
        if let Some(inbox) = inbox {
            match inbox.folder {
                Folder::Account(i) => return self.accounts.get(i),
                Folder::Server(i) => {
                    return self.accounts.iter().find(|p| p.id == inbox.folders[i].0);
                }
                _ => {}
            }
        }
        if self.accounts.len() == 1 {
            self.accounts.first()
        } else {
            self.accounts.iter().find(|p| p.primary)
        }
    }

    fn read(&mut self, key: Option<i64>, account: Option<usize>, ui: &mut Ui<'_>) {
        if key != self.loaded {
            self.loaded = key;
            self.body = None;
            self.body_error = None;
            self.downloading = None;
            if let (Some(key), Some(profile)) =
                (key, account.and_then(|i| self.accounts.get(i)).cloned())
            {
                let root = self.root.clone();
                let secret = if profile.paused || !crate::storage::enough_space(&root) {
                    None
                } else {
                    self.workers.get(&profile.id).and_then(|w| w.secret.clone())
                };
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
                    self.reload |= std::mem::take(&mut self.refresh_body_index);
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

    pub(super) fn poll(
        &mut self,
        waker: cpui::Waker,
        desktop: Option<&mut platform::Desktop>,
        notify: bool,
    ) -> Result<bool> {
        let mut reload = std::mem::take(&mut self.reload);
        if let Some(rx) = &self.indexing
            && let Ok(result) = rx.try_recv()
        {
            self.indexing = None;
            self.sync_changed |= result?;
        }
        let stamp = now();
        if stamp < self.next_check && self.next_check <= stamp + 1 {
            return Ok(reload);
        }
        self.next_check = stamp + 1;
        reload |= self.store.local_trash()?;
        self.actions.issues = self.store.issues()?;
        if self.actions.undo_until != 0 && stamp >= self.actions.undo_until {
            self.actions.undo_until = 0;
            self.refresh();
        }
        self.entries = self.store.entries()?;
        let mut desktop = desktop;
        for account in &self.accounts {
            let worker = self
                .workers
                .entry(account.id.clone())
                .or_insert_with(|| Worker::new(account));
            let before = worker.high_water;
            if worker.poll(&self.root, account, &self.store, self.exit)? {
                self.sync_changed = true;
                let (validity,latest):(i64,i64)=self.store.0.query_row(
                    "SELECT coalesce(max(f.validity),0),coalesce(max(m.uid),0) FROM folders f
                     LEFT JOIN messages m ON m.folder=f.name AND m.account=f.account AND m.validity=f.validity
                     WHERE f.account=?1 AND f.name='INBOX'",[&account.id],|r|Ok((r.get(0)?,r.get(1)?)))?;
                let arrivals = self.store.arrivals(&account.id, before, validity, latest)?;
                let count = arrivals.len();
                self.arrivals.extend(arrivals);
                if count > 0 && account.notify && !account.paused {
                    let preview = if account.preview {
                        self.store.0.query_row(
                            "SELECT sender || ' · ' || subject FROM messages WHERE account=?1 AND folder='INBOX' AND validity=?2 AND uid=?3",
                            rusqlite::params![account.id,validity,latest],
                            |r| r.get(0),
                        )?
                    } else {
                        String::new()
                    };
                    let item = worker.notification.get_or_insert((stamp + 5, 0, preview));
                    item.1 += count;
                }
                if worker.status == "已同步"
                    || before.is_some_and(|(generation, _)| generation == validity)
                {
                    worker.high_water = Some((
                        validity,
                        latest.max(
                            before
                                .filter(|b| b.0 == validity)
                                .map(|b| b.1)
                                .unwrap_or_default(),
                        ),
                    ));
                } else if before.is_some() {
                    worker.high_water = None;
                }
            }
            if worker.notification.as_ref().is_some_and(|n| n.0 <= stamp)
                && let Some((_, count, preview)) = worker.notification.take()
                && notify
                && let Some(desktop) = desktop.as_deref_mut()
                && account.notify
                && !account.paused
            {
                let body = if account.preview && count == 1 {
                    preview
                } else {
                    format!("{count} 封新邮件")
                };
                if desktop
                    .toast(waker.clone(), &account.id, &account.label, &body)
                    .is_err()
                {
                    worker.status = "系统通知不可用";
                }
            }
        }
        self.status = if self.accounts.len() == 1 {
            self.workers[&self.accounts[0].id].status
        } else {
            "全部账户"
        };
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
                Some(Outcome::Ready(id, secret)) => match Account::load(&live.store) {
                    Ok(accounts) => {
                        live.discard_snapshot();
                        live.accounts = accounts;
                        if let Some(account) = live.accounts.iter().find(|p| p.id == id) {
                            let mut worker = Worker::new(account);
                            worker.secret = Some(secret);
                            worker.refresh();
                            live.workers.insert(id, worker);
                        }
                        live.wizard = None;
                        live.next_check = 0;
                        live.loaded = None;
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
        ui.request_repaint_after(Duration::from_millis(450));
        let check_date = now() >= live.next_check;
        let update = live
            .poll(ui.waker(), self.desktop.as_mut(), self.settings.notify)
            .and_then(|local| live.next_inbox(local, ui.waker()));
        match update {
            Ok(Some(mut next)) => {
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
                next.library = std::mem::take(&mut inbox.library);
                if !next.library.criteria.keyword.is_empty()
                    || !next.library.criteria.body.is_empty()
                {
                    let previous: std::collections::HashMap<_, _> = inbox
                        .records
                        .iter_mut()
                        .filter(|r| r.body_hit || r.body_field_hit)
                        .map(|r| {
                            (
                                r.key,
                                (r.body_hit, r.body_field_hit, std::mem::take(&mut r.snippet)),
                            )
                        })
                        .collect();
                    for r in &mut next.records {
                        if let Some((keyword, field, snippet)) = previous.get(&r.key)
                            && r.cached
                        {
                            r.body_hit = *keyword;
                            r.body_field_hit = *field;
                            r.snippet.clone_from(snippet);
                        }
                    }
                }
                if let Err(e) = next
                    .library
                    .load(&live.store, &live.accounts, &next.folders)
                {
                    self.message = Some(e.message());
                }
                next.selected = next
                    .headers
                    .iter()
                    .position(|h| Some(next.records[h.sample].key) == key);
                next.arrivals = std::mem::take(&mut inbox.arrivals);
                next.arrivals.extend(live.arrivals.drain());
                if live.background.is_none() && !next.arrivals.is_empty() {
                    // A snapshot in flight may still contain keys missing from this one.
                    let mut pending = std::mem::take(&mut next.arrivals);
                    for r in &next.records {
                        if r.folder == "INBOX" && pending.remove(&r.key) {
                            next.arrivals.insert(r.key);
                            if pending.is_empty() {
                                break;
                            }
                        }
                    }
                }
                next.refresh();
                if let Some(anchor) = inbox.row_key(self.top.0)
                    && let Some(position) =
                        (0..next.visible.len()).find(|row| next.row_key(*row) == Some(anchor))
                {
                    self.top.0 = position;
                    self.restore_list = true;
                }
                *inbox = next;
            }
            Ok(None) if check_date => match inbox.library.update_calendar(&live.store) {
                Ok(true) => inbox.refresh(),
                Ok(false) => {}
                Err(e) => self.message = Some(e.message()),
            },
            Ok(None) => {}
            Err(e) => self.message = Some(e.message()),
        }
        if self.local.is_none()
            && live.queue.is_none()
            && !inbox.library.files_open
            && !inbox.library.tags_open
            && !ui.is_dialog_open("advanced")
            && (self.reading || ui.window_size().0 >= 760.)
        {
            if inbox.key() != live.loaded {
                live.refresh_body_index = inbox
                    .selected
                    .is_some_and(|i| !inbox.records[inbox.headers[i].sample].cached);
            }
            live.read(
                inbox.key(),
                inbox.selected.map(|id| inbox.headers[id].account),
                ui,
            );
        }
        false
    }

    pub(super) fn organize(&mut self, ui: &mut Ui<'_>) {
        let (Some(live), Some(inbox)) = (&mut self.live, &mut self.inbox) else {
            return;
        };
        if self.local.is_some() || live.queue.is_some() || live.accounts.is_empty() {
            return;
        }
        let selected = inbox
            .selected
            .and_then(|i| inbox.headers.get(i))
            .and_then(|h| inbox.records.get(h.sample));
        let visible = if live.actions.selecting {
            inbox
                .visible
                .iter()
                .map(|i| inbox.records[inbox.headers[*i].sample].key)
                .collect()
        } else {
            Vec::new()
        };
        if live.actions.selecting {
            let valid: std::collections::HashSet<_> = visible.iter().copied().collect();
            live.actions.keys.retain(|key| valid.contains(key));
        }
        let rendered = self.editor.as_ref().is_none_or(|e| e.collapsed)
            && live.body.is_some()
            && live.loaded == inbox.key()
            && (ui.window_size().0 >= 760. || self.reading);
        let result = live.actions.show(
            ui,
            &mut live.store,
            selected,
            &visible,
            rendered,
            &mut self.settings.auto_read,
        );
        match result {
            Ok(true) => {
                live.reload = true;
                live.refresh();
            }
            Err(error) => self.message = Some(error.message()),
            _ => {}
        }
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
                    Open::Remind(key) => {
                        self.center.focus = Some(key);
                        self.center.open = true;
                        ui.request_repaint();
                    }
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
        if live.exit {
            let n = live.store.pending_letters().unwrap_or_default();
            let held: Vec<_> = live
                .store
                .holds()
                .unwrap_or_default()
                .into_iter()
                .filter(|(_, t)| *t <= -2)
                .collect();
            ui.row()
                .w_fill()
                .px(12)
                .items_center()
                .gap(5)
                .children(|ui| {
                    ui.text(if held.is_empty() {
                        format!("还有 {n} 封待处理")
                    } else {
                        format!("{} 封已暂停倒计时", held.len())
                    })
                    .text_sm();
                    if !held.is_empty() && ui.button("退回草稿").small().clicked() {
                        for (id, _) in &held {
                            if let Err(e) = live.store.undo(id) {
                                self.message = Some(e.message());
                                break;
                            }
                        }
                        live.refresh_entries();
                    }
                    if !held.is_empty() && ui.button("立即发出").small().clicked() {
                        for (id, _) in &held {
                            if let Err(e) = live.store.release(id) {
                                self.message = Some(e.message());
                                break;
                            }
                        }
                        live.exit = false;
                        self.force_quit = false;
                        live.refresh();
                    }
                    if ui.button("保留队列并退出").small().clicked() {
                        self.confirmed = true;
                        self.force_quit = true;
                        ui.request_close();
                    }
                    if ui.button("取消退出").small().clicked() {
                        match live.store.resume_holds(crate::outbox::millis()) {
                            Ok(()) => {
                                self.force_quit = false;
                                live.exit = false;
                                live.refresh_entries();
                            }
                            Err(e) => self.message = Some(e.message()),
                        }
                    }
                });
            return;
        }
        let Some(entry) = live.entries.iter().find(|e| e.hold.is_some()) else {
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
            });
        if let Some(draft) = restored {
            self.compose(Editor::resume(draft));
        }
    }
}
