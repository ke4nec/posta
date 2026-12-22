use super::{
    Inbox, Posta,
    inbox::Folder,
    worker::{PendingNotice, Worker},
};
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
};
use cpui::Ui;
use std::collections::HashMap;
use std::{
    path::PathBuf,
    sync::{
        Arc, OnceLock,
        mpsc::{self, Receiver},
    },
    thread,
    time::Duration,
};

struct BodyDownload {
    rx: Receiver<Result<mail::Letter>>,
    cancel: Option<crate::account::SocketCancel>,
}

impl Drop for BodyDownload {
    fn drop(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SyncSummary {
    pub text: String,
    pub tooltip: String,
    pub warn: bool,
}

pub(super) struct Live {
    pub store: Store,
    pub root: PathBuf,
    indexing: Option<Receiver<Result<bool>>>,
    background: Option<Receiver<Result<Vec<crate::sync::Record>>>>,
    /// A snapshot of the mailbox is wanted; one loads while none is in flight.
    pub(super) snapshot: bool,
    /// Records a local change touched, reread in place before the next frame is laid out.
    patch: Vec<i64>,
    pub(super) arrivals: std::collections::HashSet<i64>,
    pub accounts: Vec<Account>,
    pub wizard: Option<Wizard>,
    pub skip_failed: bool,
    pub workers: HashMap<String, Worker>,
    pub queue: Option<Queue>,
    pub request: Option<(i64, crate::components::mail_actions::MailAction)>,
    pub entries: Vec<Entry>,
    next_check: i64,
    pub exit: Option<crate::components::send_buffer::ExitPrompt>,
    pub reload: bool,
    pub actions: crate::components::organizer::Organizer,
    pub loaded: Option<i64>,
    refresh_body_index: bool,
    pub body: Option<mail::Letter>,
    pub body_error: Option<Error>,
    downloading: Option<BodyDownload>,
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
        let wizard = if accounts.is_empty() && !store.onboarding_complete()? {
            Some(Wizard::first_run())
        } else {
            None
        };
        let entries = store.entries()?;
        let indexing = (!accounts.is_empty()).then(|| {
            let (tx, rx) = mpsc::channel();
            let dir = root.clone();
            thread::spawn(move || {
                let _ = tx.send(Store::open(&dir).and_then(|db| {
                    let before = db.0.total_changes();
                    db.reindex(None)?;
                    Ok(db.0.total_changes() != before)
                }));
            });
            rx
        });
        Ok(Self {
            indexing,
            background: None,
            snapshot: false,
            patch: Vec::new(),
            arrivals: Default::default(),
            store,
            root,
            accounts,
            wizard,
            skip_failed: false,
            workers,
            queue: None,
            request: None,
            entries,

            next_check: 0,
            exit: None,
            reload: false,
            actions: Default::default(),
            loaded: None,
            refresh_body_index: false,
            body: None,
            body_error: None,
            downloading: None,
        })
    }

    pub(super) fn sync_summary(&self, sidebar_visible: bool) -> Option<SyncSummary> {
        if self.accounts.is_empty() {
            return None;
        }
        if let [profile] = self.accounts.as_slice() {
            let notice = self
                .workers
                .get(&profile.id)
                .map_or(crate::i18n::Notice::LocalMail, Worker::display_status);
            if sidebar_visible && notice == crate::i18n::Notice::Synced {
                return None;
            }
            if matches!(
                notice,
                crate::i18n::Notice::Error(_) | crate::i18n::Notice::UpdateCredentials
            ) {
                return Some(SyncSummary {
                    text: crate::i18n::message("accounts-attention")
                        .arg("count", 1usize)
                        .to_string(),
                    tooltip: notice.text().to_owned(),
                    warn: true,
                });
            }
            let text = notice.text().to_owned();
            return Some(SyncSummary {
                tooltip: text.clone(),
                text,
                warn: false,
            });
        }
        let (mut attention, mut paused, mut synced, mut notify_failed) = (0, 0, 0, 0);
        let mut syncing = false;
        for profile in &self.accounts {
            let worker = self.workers.get(&profile.id);
            match worker.map_or(crate::i18n::Notice::LocalMail, Worker::display_status) {
                crate::i18n::Notice::Synced => synced += 1,
                crate::i18n::Notice::NotifyFailed => {
                    synced += 1;
                    notify_failed += 1;
                }
                crate::i18n::Notice::LocalMail => {}
                crate::i18n::Notice::Syncing => syncing = true,
                crate::i18n::Notice::Paused => paused += 1,
                crate::i18n::Notice::Error(_) | crate::i18n::Notice::UpdateCredentials => {
                    attention += 1;
                }
                _ => {}
            }
        }
        let (text, warn) = if attention > 0 {
            (
                crate::i18n::message("accounts-attention")
                    .arg("count", attention)
                    .to_string(),
                true,
            )
        } else if syncing {
            (crate::i18n::label!("notice-syncing").to_owned(), false)
        } else if paused > 0 {
            (
                crate::i18n::message("accounts-paused")
                    .arg("count", paused)
                    .to_string(),
                false,
            )
        } else if synced == self.accounts.len() {
            (crate::i18n::label!("all-synced").to_owned(), false)
        } else {
            (crate::i18n::label!("local-mail").to_owned(), false)
        };
        let tooltip = if !warn && !syncing && paused == 0 && notify_failed > 0 {
            format!("{text} · {}", crate::i18n::Notice::NotifyFailed.text())
        } else {
            text.clone()
        };
        Some(SyncSummary {
            tooltip,
            text,
            warn,
        })
    }

    pub(super) fn inbox(&self) -> Result<Inbox> {
        self.with_records(self.store.index()?)
    }

    // Coalesce network updates while one snapshot is loading. Local actions take priority.
    pub(super) fn discard_snapshot(&mut self) {
        self.background = None;
        self.snapshot = false;
    }

    /// A snapshot is wanted or the thread reading it has not handed it over yet.
    #[cfg(test)]
    pub(super) fn reading(&self) -> bool {
        self.snapshot || self.background.is_some()
    }

    /// Names records a local change touched. Their rows are reread before the next frame is laid
    /// out, so the list shows the change at once without indexing the mailbox again.
    pub fn touch(&mut self, keys: impl IntoIterator<Item = i64>) {
        self.patch.extend(keys);
    }

    /// Reread the changed rows. A snapshot already in flight may still contain their old values.
    fn refresh_records(&mut self, inbox: &mut Inbox, keys: &[i64]) -> Result<()> {
        self.reload |= self.background.is_some();
        let mut fresh = HashMap::with_capacity(keys.len());
        for key in keys {
            fresh.insert(*key, self.store.record(*key)?);
        }
        let mut unread = vec![0; self.accounts.len()];
        let mut complete = true;
        for h in &mut inbox.headers {
            let r = &mut inbox.records[h.sample];
            if let Some(record) = fresh.get_mut(&r.key) {
                match record.take() {
                    // Body matches are found by the library, not stored.
                    Some(mut record) => {
                        (record.body_hit, record.body_field_hit) = (r.body_hit, r.body_field_hit);
                        record.snippet = std::mem::take(&mut r.snippet);
                        *r = record;
                    }
                    None => complete = false,
                }
            }
            (h.unread, h.starred) = (r.unread, r.starred);
            unread[h.account] += usize::from(r.unread && r.folder == "INBOX");
        }
        if !complete {
            self.reload = true;
            return Ok(());
        }
        inbox.unread = unread;
        inbox.refresh();
        Ok(())
    }

    // A snapshot never loads on the interface thread: indexing a large mailbox would freeze it.
    fn next_inbox(&mut self, waker: cpui::Waker) -> Result<Option<Inbox>> {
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
        if std::mem::take(&mut self.snapshot) {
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
        let mut inbox = Inbox::live(&self.accounts, records, self.store.folders()?);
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

    pub(super) fn tray_status(&self) -> crate::components::tray::TrayStatus {
        use crate::components::tray::{SyncMode, TrayStatus};

        let mut status = TrayStatus::default();
        for account in &self.accounts {
            if !account.paused {
                status.sync = SyncMode::Running;
                if self
                    .workers
                    .get(&account.id)
                    .is_some_and(Worker::sync_failed)
                {
                    status.failed += 1;
                }
            } else if status.sync == SyncMode::NoAccounts {
                status.sync = SyncMode::Paused;
            }
        }
        status
    }

    pub(super) fn set_paused(&mut self, paused: bool) -> Result<()> {
        let tx = self.store.0.unchecked_transaction()?;
        for profile in self.accounts.iter().filter(|p| p.paused != paused) {
            let mut changed = profile.clone();
            changed.paused = paused;
            changed.update(&self.store)?;
        }
        tx.commit()?;
        for profile in &mut self.accounts {
            if profile.paused != paused {
                profile.paused = paused;
                if let Some(worker) = self.workers.get_mut(&profile.id) {
                    worker.refresh();
                }
            }
        }
        Ok(())
    }

    pub fn refresh_account(&mut self, account: &str) {
        if let Some(worker) = self.workers.get_mut(account) {
            worker.refresh();
        }
        self.next_check = 0;
    }

    pub fn replay_account(&mut self, account: &str) {
        if let Some(worker) = self.workers.get_mut(account) {
            worker.request_replay();
        }
        self.next_check = 0;
    }

    pub fn queue_changes(&mut self, keys: &[i64]) {
        match self.store.action_accounts(keys) {
            Ok(accounts) => {
                for (account, needs_sync) in accounts {
                    if needs_sync {
                        self.refresh_account(&account);
                    } else {
                        self.replay_account(&account);
                    }
                }
            }
            Err(_) => self.refresh(),
        }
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

    pub fn invalidate_mail(&mut self) {
        self.loaded = None;
        self.body = None;
        self.body_error = None;
        self.downloading = None;
    }

    pub fn download_complete(&mut self, key: i64, owner: usize, waker: cpui::Waker) {
        if self.downloading.is_none() && self.loaded == Some(key) {
            self.refresh_body_index = true;
            self.load_mail(key, owner, true, waker);
        }
    }

    fn load_mail(&mut self, key: i64, owner: usize, complete: bool, waker: cpui::Waker) {
        let Some(profile) = self.accounts.get(owner).cloned() else {
            return;
        };
        let root = self.root.clone();
        let secret = self
            .workers
            .get(&profile.id)
            .and_then(|w| w.passwords.as_ref().map(|p| p.incoming.clone()));
        let (tx, rx) = mpsc::channel();
        let cancel = crate::account::SocketCancel::default();
        self.downloading = Some(BodyDownload {
            rx,
            cancel: Some(cancel.clone()),
        });
        self.body_error = None;
        thread::spawn(move || {
            if cancel.is_cancelled() {
                return;
            }
            let result = Store::open(&root).and_then(|db| {
                db.read_mail_cancelable(
                    key,
                    &profile,
                    secret.as_ref().map(|s| s.as_str()),
                    complete,
                    Some(&cancel),
                )
            });
            if !cancel.is_cancelled() && tx.send(result).is_ok() {
                // Drawn as soon as it is read: a cached body opens without a frame of waiting.
                waker.wake();
            }
        });
    }

    /// Returns whether a downloaded body changed the index, so its record is reread.
    fn read(&mut self, key: Option<i64>, account: Option<usize>, waker: cpui::Waker) -> bool {
        if key != self.loaded {
            self.loaded = key;
            self.body = None;
            self.body_error = None;
            self.downloading = None;
            if let (Some(key), Some(owner)) = (key, account) {
                self.load_mail(key, owner, false, waker);
            }
        }
        if let Some(download) = &mut self.downloading {
            match download.rx.try_recv() {
                Ok(Ok(letter)) => {
                    download.cancel = None;
                    self.body = Some(letter);
                    self.downloading = None;
                    return std::mem::take(&mut self.refresh_body_index);
                }
                Ok(Err(e)) => {
                    download.cancel = None;
                    self.body_error = Some(e);
                    self.downloading = None;
                }
                // The thread wakes the loop when it has the body.
                Err(mpsc::TryRecvError::Empty) => {}
                Err(_) => {
                    download.cancel = None;
                    self.body_error = Some(Error::Network);
                    self.downloading = None;
                }
            }
        }
        false
    }

    pub(super) fn poll(
        &mut self,
        waker: cpui::Waker,
        desktop: Option<&mut platform::Desktop>,
        notify: bool,
    ) -> Result<()> {
        // A local change outranks the snapshot in flight, which may predate it.
        if std::mem::take(&mut self.reload) {
            self.discard_snapshot();
            self.snapshot = true;
        }
        if let Some(rx) = &self.indexing
            && let Ok(result) = rx.try_recv()
        {
            self.indexing = None;
            self.snapshot |= result?;
        }
        // Drain writes before the poll throttle so the UI updates as soon as a worker wakes it.
        let stamp = now();
        for account in &self.accounts {
            let Some(worker) = self.workers.get_mut(&account.id) else {
                continue;
            };
            if let Some(outcome) = worker.take_folders() {
                self.next_check = 0;
                match outcome {
                    // A rejected DELETE can follow successful UID expunges.
                    Ok(crate::folders::FolderRun::Changed) | Err(_) => self.snapshot = true,
                    Ok(crate::folders::FolderRun::NeedsSync) => worker.refresh(),
                    Ok(crate::folders::FolderRun::Scanned | crate::folders::FolderRun::Idle) => {}
                }
            }
            if let Some(outcome) = worker.take_replay(account, stamp) {
                self.next_check = 0;
                match outcome {
                    Ok(summary) if !summary.reload => self.patch.extend(summary.touched),
                    _ => self.snapshot = true,
                }
            }
        }
        if stamp < self.next_check && self.next_check <= stamp + 1 {
            return Ok(());
        }
        self.next_check = stamp + 1;
        if self.store.local_trash()? {
            self.snapshot = true;
        }
        self.actions.issues = self.store.issues()?;
        let mut folder_tasks = Vec::new();
        for account in &self.accounts {
            if let Some(task) = self.store.folder_task(&account.id)? {
                folder_tasks.push(task);
            }
        }
        self.actions.folder_tasks = folder_tasks;
        if self.exit.is_none() {
            for account in &self.accounts {
                let worker = self
                    .workers
                    .entry(account.id.clone())
                    .or_insert_with(|| Worker::new(account));
                worker.start_folders(&self.root, account, &self.store, &waker)?;
            }
        }
        if self.actions.expire_trash(stamp) {
            self.refresh();
        }
        self.entries = self.store.entries()?;
        let mut desktop = desktop;
        self.poll_accounts(stamp, notify, |account, body| {
            if let Some(desktop) = desktop.as_deref_mut() {
                desktop.toast(waker.clone(), &account.id, &account.label, body)?;
            }
            Ok(())
        })?;
        if self.exit.is_none() {
            for account in &self.accounts {
                if let Some(worker) = self.workers.get_mut(&account.id) {
                    worker.start_replay(&self.root, account, &waker);
                }
            }
        }
        Ok(())
    }

    pub(super) fn poll_accounts(
        &mut self,
        stamp: i64,
        notify: bool,
        mut toast: impl FnMut(&Account, &str) -> std::result::Result<(), &'static str>,
    ) -> Result<()> {
        for account in &self.accounts {
            let worker = self
                .workers
                .entry(account.id.clone())
                .or_insert_with(|| Worker::new(account));
            let enabled = notify && account.notify && !account.paused;
            if !enabled {
                worker.notification = None;
                worker.notification_failed = false;
            }
            if worker.notification.as_ref().is_some_and(|n| n.due <= stamp)
                && let Some(batch) = worker.notification.take()
            {
                let body = batch.body(&self.store, account)?;
                // Persist across sync completions until notifications are disabled or a toast succeeds.
                worker.notification_failed = toast(account, &body).is_err();
            }
            if worker.poll(&self.root, account, &self.store, self.exit.is_some())? {
                self.snapshot = true;
                let arrivals = self
                    .store
                    .collect_arrivals(&account.id, worker.completed_sync)?;
                if enabled && let Some(&key) = arrivals.first() {
                    let batch = worker.notification.get_or_insert(PendingNotice {
                        due: stamp + 5,
                        count: 0,
                        first: key,
                    });
                    batch.count += arrivals.len();
                }
                self.arrivals.extend(arrivals);
            }
        }
        Ok(())
    }
}

/// The mailbox being read on a thread of its own, so the window shows before it is ready.
pub(super) struct Opening {
    root: Option<PathBuf>,
    result: Receiver<Result<(Live, Inbox)>>,
    /// Where the thread finds the waker once the event loop runs.
    wake: Arc<OnceLock<cpui::Waker>>,
}

fn read_mailbox(root: Option<PathBuf>) -> Result<(Live, Inbox)> {
    let live = Live::open(root.ok_or(Error::Storage)?)?;
    let inbox = live.inbox()?;
    Ok((live, inbox))
}

impl Posta {
    /// Reads the mailbox `root` holds on a thread. Indexing takes as long as the mailbox is large.
    pub(super) fn open(&mut self, root: Option<PathBuf>) {
        let (tx, result) = mpsc::channel();
        let wake = Arc::new(OnceLock::<cpui::Waker>::new());
        let fired = Arc::clone(&wake);
        let dir = root.clone();
        thread::spawn(move || {
            let opened = read_mailbox(dir);
            if tx.send(opened).is_err() {
                return;
            }
            if let Some(waker) = fired.get() {
                waker.wake();
            }
        });
        self.opening = Some(Opening { root, result, wake });
    }

    /// Takes the mailbox once its thread has read it.
    pub(super) fn poll_opening(&mut self, waker: cpui::Waker) {
        let Some(opening) = &mut self.opening else {
            return;
        };
        let _ = opening.wake.set(waker);
        let read = match opening.result.try_recv() {
            Ok(read) => read,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(Error::Storage),
        };
        let root = opening.root.clone();
        self.opening = None;
        match read {
            Ok((live, inbox)) => self.install(live, inbox),
            Err(error) => {
                self.inbox = None;
                self.startup_failure = Some((root, error));
            }
        }
    }

    fn install(&mut self, live: Live, inbox: Inbox) {
        self.transfers.start_preview_cleanup(live.root.clone());
        if let Some(mail) = &mut self.local {
            mail.over_wizard = live.wizard.is_some();
        }
        self.live = Some(live);
        self.inbox = Some(inbox);
    }

    /// Tests read the mailbox at once, as the desktop does after the user retries.
    #[cfg(test)]
    pub(super) fn setup(&mut self, root: Option<PathBuf>) {
        match read_mailbox(root.clone()) {
            Ok((live, inbox)) => self.install(live, inbox),
            Err(error) => {
                self.inbox = None;
                self.startup_failure = Some((root, error));
            }
        }
    }

    pub(super) fn poll_inbox(&mut self, waker: cpui::Waker) {
        let (Some(live), Some(inbox)) = (&mut self.live, &mut self.inbox) else {
            return;
        };
        if !live.patch.is_empty() {
            let keys = std::mem::take(&mut live.patch);
            if let Err(error) = live.refresh_records(inbox, &keys) {
                self.message = Some(crate::i18n::Notice::Error(error));
            }
        }
        let check_date = now() >= live.next_check;
        let update = live
            .poll(waker.clone(), self.desktop.as_mut(), self.settings.notify)
            .and_then(|()| live.next_inbox(waker));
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
                    self.message = Some(crate::i18n::Notice::Error(e));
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
                Err(e) => self.message = Some(crate::i18n::Notice::Error(e)),
            },
            Ok(None) => {}
            Err(e) => self.message = Some(crate::i18n::Notice::Error(e)),
        }
    }

    pub(super) fn live_frame(&mut self, ui: &mut Ui<'_>) -> bool {
        let file_over_wizard = self.file_over_wizard();
        let Some(live) = &mut self.live else {
            return false;
        };
        if let Some(wizard) = &mut live.wizard
            && !file_over_wizard
            && self.loading.is_none()
            && !self.preferences.open
        {
            if let Some(message) = self.message {
                let width = ui.window_size().0 - 24.;
                ui.overlay(cpui::Place::At(12., 50.))
                    .w(width)
                    .children(|ui| {
                        ui.row().w_fill().items_center().children(|ui| {
                            ui.text(message).w_fill();
                            if crate::components::action(
                                ui,
                                cpui::IconName::Close,
                                crate::i18n::label!("clear"),
                            ) {
                                self.message = None;
                            }
                        });
                    });
            }
            match wizard.show(
                ui,
                &live.store,
                &live.accounts,
                &mut self.preferences.quick,
                &self.settings,
            ) {
                Some(Outcome::Skip) => {
                    self.add_entry = Some(super::AddEntry::Inbox);
                    live.skip_failed = crate::storage::complete_onboarding(&live.store.0).is_err();
                    live.wizard = None;
                    ui.request_repaint();
                }
                Some(Outcome::Close) => {
                    if self.add_entry == Some(super::AddEntry::Settings)
                        && !live.accounts.is_empty()
                    {
                        self.preferences.open = true;
                        self.preferences.focus_add = true;
                        self.add_entry = None;
                    } else if live.accounts.is_empty()
                        && self.add_entry != Some(super::AddEntry::Sidebar)
                    {
                        self.add_entry = Some(super::AddEntry::Inbox);
                    }
                    live.wizard = None;
                    ui.request_repaint();
                }
                Some(Outcome::Ready(id, passwords)) => match Account::load(&live.store) {
                    Ok(accounts) => {
                        live.discard_snapshot();
                        live.accounts = accounts;
                        if let Some(account) = live.accounts.iter().find(|p| p.id == id) {
                            let mut worker = Worker::new(account);
                            worker.passwords = Some(passwords);
                            worker.refresh();
                            live.workers.insert(id, worker);
                            live.skip_failed = false;
                            self.add_entry = None;
                        }
                        let pending_mailto =
                            live.wizard.take().and_then(|wizard| wizard.pending_mailto);
                        live.next_check = 0;
                        live.loaded = None;
                        // The list keeps the accounts it shows until a snapshot has the new one.
                        live.snapshot = true;
                        self.last_tick = 0;
                        if let Some(link) = pending_mailto {
                            if live.accounts.iter().any(|account| account.can_send) {
                                self.compose_link(link);
                            } else {
                                self.message = Some(crate::i18n::Notice::ReopenMailto);
                            }
                        }
                        ui.request_repaint();
                    }
                    Err(e) => self.message = Some(crate::i18n::Notice::Error(e)),
                },
                None => {}
            }
            return true;
        }
        if live.accounts.is_empty() {
            return false;
        }
        ui.request_repaint_after(Duration::from_millis(450));
        self.poll_inbox(ui.waker());
        let (Some(live), Some(inbox)) = (&mut self.live, &self.inbox) else {
            return false;
        };
        if !self.preferences.open
            && self.local.is_none()
            && live.queue.is_none()
            && !inbox.library.files_open
            && !inbox.library.tags_open
            && !ui.is_dialog_open("advanced")
            && (self.reading || ui.window_size().0 >= 760.)
        {
            let key = inbox.key();
            if key != live.loaded {
                if live.loaded.is_some() {
                    self.reader = super::Reader::new(&self.settings);
                }
                live.refresh_body_index = inbox
                    .selected
                    .is_some_and(|i| !inbox.records[inbox.headers[i].sample].cached);
            }
            let owner = inbox.selected.map(|id| inbox.headers[id].account);
            // A body that was missing changed its record's preview and attachment flags.
            if live.read(key, owner, ui.waker()) {
                live.touch(key);
            }
        }
        false
    }

    pub(super) fn organize(&mut self, ui: &mut Ui<'_>) {
        if self.local.is_some() {
            return;
        }
        let Some(live) = self.live.as_mut() else {
            return;
        };
        if !live.accounts.is_empty() && !self.center.open {
            let result = live.actions.folder_dialogs(
                ui,
                &mut live.store,
                &live.accounts,
                if self.reading {
                    self.inbox.as_ref().and_then(Inbox::key)
                } else {
                    None
                },
            );
            match result {
                Ok(crate::components::organizer::FolderDialogOutcome::Local) => {
                    live.reload = true;
                    live.refresh_entries();
                }
                Ok(crate::components::organizer::FolderDialogOutcome::Queued) => {
                    live.refresh_entries();
                    ui.request_repaint();
                }
                Ok(crate::components::organizer::FolderDialogOutcome::Replay(account)) => {
                    live.refresh_account(&account);
                    ui.request_repaint();
                }
                Err(error) => {
                    if error == Error::FolderPreviewExpired {
                        live.refresh_entries();
                        live.reload = true;
                    }
                    self.message = Some(crate::i18n::Notice::Error(error));
                }
                Ok(crate::components::organizer::FolderDialogOutcome::None) => {}
            }
        }
        let (Some(live), Some(inbox)) = (&mut self.live, &mut self.inbox) else {
            return;
        };
        if live.queue.is_some() || live.accounts.is_empty() {
            return;
        }
        let selected = inbox
            .selected
            .and_then(|i| inbox.headers.get(i))
            .and_then(|h| inbox.records.get(h.sample));
        let messages = if live.actions.selecting {
            let mut checked = Vec::with_capacity(live.actions.keys.len());
            let mut anchor = None;
            for row in &inbox.visible {
                let record = &inbox.records[inbox.headers[*row].sample];
                if live.actions.keys.contains(&record.key) {
                    checked.push(record);
                }
                if live.actions.anchor == Some(record.key) {
                    anchor = Some(record.key);
                }
            }
            if checked.len() != live.actions.keys.len() {
                live.actions.keys = checked.iter().map(|r| r.key).collect();
            }
            live.actions.anchor = anchor;
            checked
        } else if live.actions.expanded {
            selected.into_iter().collect()
        } else {
            Vec::new()
        };
        let rendered = !self.preferences.open
            && self.editor.as_ref().is_none_or(|e| e.collapsed)
            && live
                .body
                .as_ref()
                .is_some_and(|mail| mail.missing != Some(crate::cache::Missing::Body))
            && live.loaded == inbox.key()
            && (ui.window_size().0 >= 760. || self.reading);
        let mut touched = Vec::new();
        let result = live.actions.show(
            ui,
            &mut live.store,
            selected,
            crate::components::organizer::Selection {
                messages,
                profiles: &live.accounts,
            },
            rendered,
            &mut self.settings.auto_read,
            &mut touched,
        );
        match result {
            Ok(true) => {
                // A change to known mail is shown at once; folder operations need the mailbox.
                if touched.is_empty() {
                    live.reload = true;
                    live.refresh();
                } else {
                    live.queue_changes(&touched);
                    live.touch(touched);
                    ui.request_repaint();
                }
            }
            Err(error) => self.message = Some(crate::i18n::Notice::Error(error)),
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
        match queue.show(ui, &mut live.store, &live.entries, &live.accounts) {
            Ok(Some(open)) => {
                if !matches!(open, Open::Updated) {
                    live.queue = None;
                }
                live.next_check = 0;
                match open {
                    Open::Updated => ui.request_repaint(),
                    Open::Draft(draft) => self.compose(Editor::resume(*draft)),
                    Open::Remind(key) => {
                        self.center.focus = Some(key);
                        self.center.open = true;
                        ui.request_repaint();
                    }
                    Open::Sent { account, wire } => self.open_sent(account, &wire),
                    Open::Back => {}
                }
            }
            Err(e) => self.message = Some(crate::i18n::Notice::Error(e)),
            _ => {}
        }
        true
    }

    pub(super) fn exit_prompt(&mut self, ui: &mut Ui<'_>) {
        use crate::components::send_buffer::ExitChoice;
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let Some(prompt) = live.exit.as_mut() else {
            return;
        };
        let Some(choice) = prompt.show(ui) else {
            return;
        };
        let result = match choice {
            ExitChoice::Cancel => live.store.resume_holds(crate::outbox::millis()),
            ExitChoice::Drafts => live.store.undo_paused(),
            ExitChoice::Send => live.store.release_paused(),
            ExitChoice::KeepQueue => {
                self.confirmed = true;
                self.force_quit = true;
                ui.request_close();
                return;
            }
        };
        if let Err(error) = result {
            prompt.error = Some(crate::i18n::Notice::Error(error));
            ui.request_repaint();
            return;
        }
        live.exit = None;
        self.force_quit = false;
        live.refresh_entries();
        match choice {
            ExitChoice::Drafts => {
                live.queue = Some(Queue::new(crate::components::queue::Folder::Drafts))
            }
            ExitChoice::Send => {
                live.queue = Some(Queue::new(crate::components::queue::Folder::Outbox));
                live.refresh();
            }
            _ => {}
        }
        ui.request_repaint();
    }

    pub(super) fn buffers(&mut self, ui: &mut Ui<'_>) {
        let Some(live) = self.live.as_mut().filter(|l| l.exit.is_none()) else {
            return;
        };
        let now = crate::outbox::millis();
        let Some((entry, deadline)) = live
            .entries
            .iter()
            .filter_map(|entry| {
                entry
                    .hold
                    .filter(|deadline| *deadline > now)
                    .map(|deadline| (entry, deadline))
            })
            .min_by_key(|(_, deadline)| *deadline)
        else {
            return;
        };
        let left = (deadline - now).saturating_add(999) / 1000;
        // A press must not transfer to the next letter when a countdown expires.
        let clicked = ui.key(&entry.id, |ui| {
            crate::components::send_buffer::countdown(ui, &entry.subject, left)
        });
        if clicked {
            let result = live.store.undo(&entry.id);
            live.refresh_entries();
            match result {
                Ok(draft) => self.compose(Editor::resume(draft)),
                Err(error) => self.message = Some(crate::i18n::Notice::Error(error)),
            }
        }
    }
}
