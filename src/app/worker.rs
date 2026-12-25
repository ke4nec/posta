use crate::{
    account::{Account, MailSocket},
    diagnostics::{self, Phase},
    folders::FolderRun,
    outbox::{Error, Result, Store, now},
    platform::vault,
};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

enum Event {
    Index(crate::sync::SyncProgress),
    Complete,
    Idle,
    Socket(MailSocket),
    Failed(Error),
}
pub(super) struct PendingNotice {
    pub due: i64,
    pub count: usize,
    pub first: i64,
}

impl PendingNotice {
    pub fn body(&self, db: &Store, account: &Account) -> Result<String> {
        use rusqlite::OptionalExtension;
        if self.count == 1
            && account.preview
            && let Some(preview) =
                db.0.query_row(
                    "SELECT sender, subject FROM messages m
                 JOIN folders f ON f.account=m.account AND f.name=m.folder AND f.validity=m.validity
                 WHERE m.key=?1 AND m.account=?2 AND m.folder='INBOX'",
                    rusqlite::params![self.first, account.id],
                    |row| {
                        let sender: String = row.get(0)?;
                        let subject: String = row.get(1)?;
                        Ok(format!("{sender} · {}", crate::zh::subject(&subject)))
                    },
                )
                .optional()?
        {
            return Ok(preview);
        }
        Ok(crate::i18n::message("new-message-count")
            .arg("count", self.count)
            .to_string())
    }
}

pub(super) struct Worker {
    cancel_sync: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub passwords: Option<vault::Passwords>,
    pub status: crate::i18n::Notice,
    pub progress: Option<crate::sync::SyncProgress>,
    pub last_success: Option<String>,
    pub completed_sync: bool,
    pub uidl_missing: bool,
    sync: Option<Receiver<Event>>,
    replaying: Option<Receiver<Result<crate::organize::ReplaySummary>>>,
    replay_pending: bool,
    folders: Option<Receiver<Result<FolderRun>>>,
    sending: Option<Receiver<Result<()>>>,
    copying: Option<Receiver<Result<()>>>,
    proxy: String,
    next_sync: i64,
    next_send: i64,
    failures: usize,
    pub notification: Option<PendingNotice>,
    pub notification_failed: bool,
    idle: Option<MailSocket>,
    refresh_after_sync: bool,
    pub backfill: bool,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Worker {
    fn stop(&mut self) {
        self.cancel_sync
            .store(true, std::sync::atomic::Ordering::Release);
        self.progress = None;
        if let Some(socket) = self.idle.take() {
            socket.stop();
        }
        if let Some(rx) = self.sync.take() {
            for event in rx.try_iter() {
                if let Event::Socket(socket) = event {
                    socket.stop();
                }
            }
        }
    }

    pub fn new(account: &Account) -> Self {
        let passwords = account.vault.as_deref().and_then(vault::read);
        Self {
            passwords,
            status: crate::i18n::Notice::LocalMail,
            progress: None,
            last_success: None,
            completed_sync: false,
            uidl_missing: false,
            sync: None,
            replaying: None,
            replay_pending: false,
            folders: None,
            cancel_sync: Default::default(),
            sending: None,
            copying: None,
            proxy: account.incoming.proxy.clone(),
            next_sync: if account.interval == u32::MAX {
                i64::MAX
            } else {
                0
            },
            next_send: 0,
            failures: 0,
            notification: None,
            notification_failed: false,
            idle: None,
            refresh_after_sync: false,
            backfill: false,
        }
    }

    /// Only receive sync failures and missing credentials count toward tray sync errors;
    /// sending and sent-copy errors are reported through the outbox and account status.
    pub(super) fn sync_failed(&self) -> bool {
        self.failures > 0 || self.passwords.is_none()
    }

    pub(super) fn display_status(&self) -> crate::i18n::Notice {
        if self.notification_failed && self.status == crate::i18n::Notice::Synced {
            crate::i18n::Notice::NotifyFailed
        } else {
            self.status
        }
    }

    pub fn busy(&self) -> bool {
        self.sending.is_some()
            || self.copying.is_some()
            || self.replaying.is_some()
            || self.folders.is_some()
            || self.sync.is_some() && self.idle.is_none()
    }

    pub(super) fn request_replay(&mut self) {
        self.replay_pending = true;
    }

    fn sync_failure(&mut self, account: &Account, error: Error, stamp: i64) {
        if error == Error::Uidl {
            self.uidl_missing = true;
        }
        self.status = crate::i18n::Notice::Error(error);
        self.next_sync = match error {
            Error::Auth | Error::OAuth | Error::Uidl => i64::MAX,
            _ if account.interval == u32::MAX => i64::MAX,
            _ => stamp + [10, 30, 120, 300][self.failures.min(3)],
        };
        self.failures += 1;
        self.refresh_after_sync = false;
    }

    pub(super) fn take_replay(
        &mut self,
        account: &Account,
        stamp: i64,
    ) -> Option<Result<crate::organize::ReplaySummary>> {
        let rx = self.replaying.as_ref()?;
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err(Error::Storage),
        };
        self.replaying = None;
        if let Err(error) = result {
            // An open IDLE session would keep the scheduled receive from starting.
            self.stop();
            self.sync_failure(account, error, stamp);
        }
        Some(result)
    }

    pub(super) fn start_replay(&mut self, root: &Path, account: &Account, waker: &cpui::Waker) {
        if !self.replay_pending || self.replaying.is_some() || self.failures > 0 {
            return;
        }
        if account.pop {
            self.replay_pending = false;
            return;
        }
        if account.paused || self.folders.is_some() || (self.sync.is_some() && self.idle.is_none())
        {
            return;
        }
        let Some(passwords) = self.passwords.as_ref() else {
            self.replay_pending = false;
            return;
        };
        self.replay_pending = false;
        let password = passwords.incoming.clone();
        let (tx, rx) = mpsc::channel();
        self.replaying = Some(rx);
        let (root, profile, wake) = (root.to_owned(), account.clone(), waker.clone());
        thread::spawn(move || {
            let result = Store::open(&root).and_then(|mut db| db.replay_flags(&profile, &password));
            if let Err(error) = &result {
                diagnostics::record(&root, &profile.id, Phase::ImapSync, *error, None);
            }
            let _ = tx.send(result);
            wake.wake();
        });
    }

    #[cfg(test)]
    pub(super) fn replay_requested(&self) -> bool {
        self.replay_pending || self.replaying.is_some()
    }

    pub(super) fn take_folders(&mut self) -> Option<Result<FolderRun>> {
        let rx = self.folders.as_ref()?;
        match rx.try_recv() {
            Ok(result) => {
                self.folders = None;
                Some(result)
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.folders = None;
                Some(Err(Error::Storage))
            }
        }
    }

    pub(super) fn start_folders(
        &mut self,
        root: &Path,
        account: &Account,
        db: &Store,
        waker: &cpui::Waker,
    ) -> Result<()> {
        // IDLE only watches INBOX. A receive still before IDLE can write the folder list
        // until it returns, even if we drop its receiver.
        if self.folders.is_some()
            || account.pop
            || account.paused
            || (self.sync.is_some() && self.idle.is_none())
        {
            return Ok(());
        }
        let Some(passwords) = self.passwords.as_ref() else {
            return Ok(());
        };
        if !db.pending_folder(&account.id)? {
            return Ok(());
        }
        let password = passwords.incoming.clone();
        let (tx, rx) = mpsc::channel();
        self.folders = Some(rx);
        let (root, profile, wake) = (root.to_owned(), account.clone(), waker.clone());
        thread::spawn(move || {
            let result =
                Store::open(&root).and_then(|mut db| db.process_folders(&profile, &password));
            if let Err(error) = &result {
                diagnostics::record(&root, &profile.id, Phase::ImapSync, *error, None);
            }
            let _ = tx.send(result);
            wake.wake();
        });
        Ok(())
    }

    pub fn refresh(&mut self) {
        if self.sync.is_some() && self.idle.is_none() {
            self.refresh_after_sync = true;
            return;
        }
        self.stop();
        self.next_sync = 0;
        if self.next_send != i64::MAX {
            self.next_send = 0;
        }
    }

    #[cfg(test)]
    pub(super) fn postpone_sync(&mut self) {
        self.next_sync = i64::MAX;
    }

    #[cfg(test)]
    pub(super) fn sync_requested(&self) -> bool {
        self.next_sync == 0
    }

    pub fn poll(&mut self, root: &Path, account: &Account, db: &Store, exit: bool) -> Result<bool> {
        self.poll_at(root, account, db, exit, now())
    }

    fn poll_at(
        &mut self,
        root: &Path,
        account: &Account,
        db: &Store,
        exit: bool,
        stamp: i64,
    ) -> Result<bool> {
        if self.proxy != account.incoming.proxy {
            self.proxy.clone_from(&account.incoming.proxy);
            if !account.paused && account.interval != u32::MAX {
                self.refresh();
            }
        }
        self.completed_sync = false;
        let mut changed = false;
        if let Some(rx) = &self.sync {
            let mut done = false;
            loop {
                let event = match rx.try_recv() {
                    Ok(value) => value,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        done = true;
                        break;
                    }
                };
                match event {
                    Event::Socket(socket) => self.idle = Some(socket),
                    Event::Index(progress) => {
                        self.progress = Some(progress);
                        changed = true;
                    }
                    Event::Complete => {
                        changed = true;
                        self.completed_sync = true;
                        self.uidl_missing = false;
                        self.status = crate::i18n::Notice::Synced;
                        self.progress = None;
                        self.last_success = Some(db.0.query_row(
                            "SELECT strftime('%m-%d %H:%M', ?1, 'unixepoch', 'localtime')",
                            [stamp],
                            |r| r.get(0),
                        )?);
                        self.failures = 0;
                        self.next_sync = match account.interval {
                            0 => stamp + 300,
                            u32::MAX => i64::MAX,
                            n => stamp + i64::from(n) * 60,
                        };
                    }
                    Event::Idle => {
                        self.next_sync = 0;
                        done = true;
                    }
                    Event::Failed(error) => {
                        self.sync_failure(account, error, stamp);
                        done = true;
                        break;
                    }
                }
            }
            if done || (self.refresh_after_sync && self.idle.is_some()) {
                self.stop();
                if self.refresh_after_sync {
                    self.next_sync = 0;
                    self.refresh_after_sync = false;
                }
            }
        }
        if let Some(rx) = &self.sending
            && let Ok(result) = rx.try_recv()
        {
            self.sending = None;
            self.next_send = match result {
                Ok(()) => 0,
                Err(e) => {
                    self.status = crate::i18n::Notice::Error(e);
                    if matches!(e, Error::Auth | Error::OAuth) {
                        i64::MAX
                    } else {
                        stamp + 10
                    }
                }
            };
        }
        if let Some(rx) = &self.copying
            && let Ok(result) = rx.try_recv()
        {
            self.copying = None;
            if let Err(error) = result {
                self.status = crate::i18n::Notice::Error(error);
            }
        }
        if account.paused {
            self.status = crate::i18n::Notice::Paused;
            self.progress = None;
            if self.idle.is_some() {
                self.stop();
            }
            return Ok(changed);
        }
        let Some(passwords) = self.passwords.as_ref() else {
            self.status = crate::i18n::Notice::UpdateCredentials;
            return Ok(changed);
        };
        if self.sync.is_none()
            && self.folders.is_none()
            && self.replaying.is_none()
            && stamp >= self.next_sync
        {
            // Keep the previous failure visible across retries so summary/sidebar
            // error notices do not flicker away until a sync succeeds or replaces it.
            if !matches!(self.status, crate::i18n::Notice::Error(_)) {
                self.status = crate::i18n::Notice::Syncing;
            }
            // receive() drains existing actions first. Later changes request a fresh replay.
            self.replay_pending = false;
            let (tx, rx) = mpsc::channel();
            self.sync = Some(rx);
            self.cancel_sync = Default::default();
            let cancelled = self.cancel_sync.clone();
            let (root, mut profile, password) =
                (root.to_owned(), account.clone(), passwords.incoming.clone());
            if std::mem::take(&mut self.backfill) {
                profile.days = 0;
            }
            thread::spawn(move || {
                if let Err(error) = receive(&root, &profile, &password, &tx)
                    && !cancelled.load(std::sync::atomic::Ordering::Acquire)
                {
                    let phase = if profile.pop {
                        Phase::PopSync
                    } else {
                        Phase::ImapSync
                    };
                    diagnostics::record(&root, &profile.id, phase, error, None);
                    let _ = tx.send(Event::Failed(error));
                }
            });
        }
        if !exit
            && self.sending.is_none()
            && account.can_send
            && stamp >= self.next_send
            && let Some(id) = db.ready(&account.id, stamp)?
        {
            let (tx, rx) = mpsc::channel();
            self.sending = Some(rx);
            let (root, profile, password) =
                (root.to_owned(), account.clone(), passwords.smtp().clone());
            thread::spawn(move || {
                let _ = tx.send(deliver(&root, &profile, &password, &id));
            });
        }
        if !exit && self.copying.is_none() && db.copy_due(&account.id, stamp)? {
            let (tx, rx) = mpsc::channel();
            self.copying = Some(rx);
            let (root, profile, password) =
                (root.to_owned(), account.clone(), passwords.incoming.clone());
            thread::spawn(move || {
                let result = Store::open(&root).and_then(|db| {
                    db.save_copy(&profile.id, |wire| profile.save_sent(&db, &password, wire))
                });
                if let Err(error) = result {
                    diagnostics::record(&root, &profile.id, Phase::SaveSent, error, None);
                }
                let _ = tx.send(result.map(|_| ()));
            });
        }
        Ok(changed)
    }
}

fn receive(root: &Path, account: &Account, password: &str, tx: &Sender<Event>) -> Result<()> {
    let mut db = Store::open(root)?;
    db.replay(account, password)?;
    let update = |progress| tx.send(Event::Index(progress)).is_ok();
    let supports_idle = if account.pop {
        if !crate::storage::enough_space(root) {
            return Err(Error::Storage);
        }
        db.sync_pop(account, password, update)?;
        false
    } else {
        db.sync(account, password, update)?
    };
    if tx.send(Event::Complete).is_err() || !supports_idle || account.interval != 0 {
        return Ok(());
    }
    let socket = account.incoming.connect(&account.id)?;
    if tx.send(Event::Socket(socket.clone())).is_err() {
        return Ok(());
    }
    let mut session = account.incoming.imap_socket(password, socket)?;
    if !session
        .capabilities()
        .map_err(|_| Error::Network)?
        .has_str("IDLE")
    {
        return Ok(());
    }
    session.examine("INBOX").map_err(|_| Error::Rejected)?;
    session
        .idle()
        .timeout(Duration::from_secs(25 * 60))
        .keepalive(false)
        .wait_while(imap::extensions::idle::stop_on_any)
        .map_err(|_| Error::Network)?;
    let _ = tx.send(Event::Idle);
    Ok(())
}

fn deliver(root: &Path, account: &Account, password: &str, id: &str) -> Result<()> {
    let mut db = Store::open(root)?;
    let (mut smtp, limit) = account
        .outgoing
        .smtp(&account.id, password)
        .inspect_err(|&error| {
            diagnostics::record(root, &account.id, Phase::SmtpConnect, error, None);
        })?;
    if !Account::load(&db)?
        .iter()
        .any(|a| a == account && !a.paused)
    {
        return Err(Error::Conflict);
    }
    db.submit(&mut smtp, id, &account.id, now(), limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn outbox_copy_progresses_during_smtp_auth_pause_and_never_reopens_the_envelope() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Store::open(dir.path()).unwrap();
        let mut profile = Account::preset("me@example.org");
        profile.interval = u32::MAX;
        profile.can_send = true;
        profile.auto_sent = true;
        let mut draft = crate::outbox::Draft::default();
        draft.content.account = profile.id.clone();
        draft.content.from = profile.email.clone();
        draft.content.to = "done@example.org, queued@example.org".into();
        db.save(&draft, Some(0)).unwrap();
        db.0.execute_batch(
            "UPDATE recipients SET state='submitted' WHERE address='done@example.org';
            UPDATE letters SET copy='pending',retry_copy=unixepoch()+60;",
        )
        .unwrap();
        let mut worker = Worker::new(&profile);
        worker.passwords = Some("test".into());
        worker.next_send = i64::MAX;
        worker.refresh();
        assert_eq!(worker.next_send, i64::MAX);
        worker.next_sync = i64::MAX;
        db.retry_copy(&draft.id).unwrap();
        profile.paused = true;
        worker.poll(dir.path(), &profile, &db, false).unwrap();
        assert!(!worker.busy());
        profile.paused = false;
        worker.poll(dir.path(), &profile, &db, true).unwrap();
        assert!(!worker.busy());
        worker.poll(dir.path(), &profile, &db, false).unwrap();
        assert!(worker.sending.is_none());
        assert!(worker.busy());
        worker
            .copying
            .take()
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        let task = db.entries().unwrap().pop().unwrap();
        assert_eq!(task.copy, "saved");
        assert_eq!(task.recipients[0].state, "submitted");
        assert_eq!(task.recipients[1].state, "queued");
        assert_eq!(task.recipients[1].attempts, 0);
        assert!(!db.copy_due(&profile.id, i64::MAX).unwrap());
    }

    use super::super::live::Live;

    fn sync_event(live: &mut Live, account: &Account, event: Event) {
        let (tx, rx) = mpsc::channel();
        tx.send(event).unwrap();
        live.workers.get_mut(&account.id).unwrap().sync = Some(rx);
    }

    fn insert_header(live: &Live, profile: &Account, validity: i64, uid: i64) {
        live.store
            .0
            .execute(
                "INSERT OR REPLACE INTO folders VALUES(?1, 'INBOX', ?2)",
                rusqlite::params![profile.id, validity],
            )
            .unwrap();
        live.store.0.execute(
            "INSERT INTO messages(account, folder, validity, uid, stamp, sender, address, subject, preview, unread, starred, attachment)
             VALUES(?1,'INBOX',?2,?3,100,'Lin','lin@example.org','周六骑行','',1,0,0)",
            rusqlite::params![profile.id, validity, uid],
        ).unwrap();
    }

    fn deliver_header(live: &mut Live, profile: &Account, validity: i64, uid: i64) {
        insert_header(live, profile, validity, uid);
        sync_event(live, profile, Event::Complete);
    }

    fn notifications(live: &mut Live, stamp: i64, enabled: bool) -> Vec<(String, String)> {
        let mut notices = vec![];
        live.poll_accounts(stamp, enabled, |account, body| {
            notices.push((account.id.clone(), body.to_owned()));
            Ok(())
        })
        .unwrap();
        notices
    }

    #[test]
    fn tray_tracks_mail_and_sync_failures_without_rendering_an_inbox_frame() {
        use crate::{app::Posta, components::tray::SyncMode};
        let dir = tempfile::tempdir().unwrap();
        let db = Store::open(dir.path()).unwrap();
        let mut account = Account::preset("local@example.org");
        account.interval = u32::MAX;
        account.save(&db, None).unwrap();
        let mut live = Live::open(dir.path().to_owned()).unwrap();
        live.workers.get_mut(&account.id).unwrap().passwords = Some("test".into());
        let mut app = Posta {
            inbox: Some(live.inbox().unwrap()),
            live: Some(live),
            ..Default::default()
        };
        let wake = cpui::Waker::new(|| {});
        deliver_header(app.live.as_mut().unwrap(), &account, 9, 1);
        let start = std::time::Instant::now();
        while app.inbox.as_ref().unwrap().unread == [0] {
            app.poll_inbox(wake.clone());
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(app.inbox.as_ref().unwrap().unread, [1]);
        let live = app.live.as_mut().unwrap();
        sync_event(live, &account, Event::Failed(Error::Network));
        notifications(live, now(), false);
        assert_eq!(live.tray_status().failed, 1);
        live.set_paused(true).unwrap();
        assert!(live.tray_status().sync == SyncMode::Paused);
        assert_eq!(live.tray_status().failed, 0);
        live.set_paused(false).unwrap();
        sync_event(live, &account, Event::Complete);
        notifications(live, now(), false);
        assert!(live.tray_status().sync == SyncMode::Running);
        assert_eq!(live.tray_status().failed, 0);
    }

    #[test]
    fn tray_pause_commits_all_accounts_or_keeps_the_previous_state() {
        let dir = tempfile::tempdir().unwrap();
        let db = Store::open(dir.path()).unwrap();
        for address in ["first@example.org", "second@example.org"] {
            let mut account = Account::preset(address);
            account.save(&db, None).unwrap();
        }
        let mut live = Live::open(dir.path().to_owned()).unwrap();
        let second = &mut live.accounts[1];
        second.paused = true;
        second.update(&db).unwrap();
        live.set_paused(true).unwrap();
        assert!(live.accounts.iter().all(|a| a.paused));
        assert!(Account::load(&db).unwrap().iter().all(|a| a.paused));

        live.store
            .0
            .execute_batch(
                "CREATE TEMP TRIGGER fail_second BEFORE UPDATE ON profiles
             WHEN OLD.rowid = (SELECT max(rowid) FROM profiles)
             BEGIN SELECT RAISE(ABORT,'stop'); END;",
            )
            .unwrap();
        assert!(live.set_paused(false).is_err());
        assert!(live.accounts.iter().all(|a| a.paused));
        assert!(Account::load(&db).unwrap().iter().all(|a| a.paused));
        live.store
            .0
            .execute_batch("DROP TRIGGER fail_second")
            .unwrap();
        live.set_paused(false).unwrap();
        assert!(live.accounts.iter().all(|a| !a.paused));
        assert!(Account::load(&db).unwrap().iter().all(|a| !a.paused));
    }

    #[test]
    #[ignore = "AC-29 changes the process-wide language."]
    fn ac29_notifications_resolve_language_at_delivery_and_preserve_preview() {
        use crate::settings::Language;
        crate::i18n::init(Language::Chinese);
        let temp = tempfile::tempdir().unwrap();
        let mut profile = Account::preset("inbox@example.org");
        profile.preview = false;
        profile
            .save(&Store::open(temp.path()).unwrap(), None)
            .unwrap();
        let mut live = Live::open(temp.path().to_owned()).unwrap();
        deliver_header(&mut live, &profile, 9, 10);
        assert!(notifications(&mut live, 1, true).is_empty());
        deliver_header(&mut live, &profile, 9, 11);
        assert!(notifications(&mut live, 2, true).is_empty());
        crate::i18n::init(Language::English);
        let sent = notifications(&mut live, 8, true);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].1, "1 new message");
        assert!(notifications(&mut live, 9, true).is_empty());
        live.accounts[0].preview = true;
        deliver_header(&mut live, &profile, 9, 12);
        live.store
            .0
            .execute(
                "UPDATE messages SET sender='归档',subject='设置' WHERE uid=12",
                [],
            )
            .unwrap();
        assert!(notifications(&mut live, 10, true).is_empty());
        let sent = notifications(&mut live, 16, true);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].1, "归档 · 设置");
        crate::i18n::init(Language::Chinese);
        assert!(notifications(&mut live, 17, true).is_empty());
    }

    #[test]
    fn delayed_notification_failure_preserves_sync_progress_and_errors() {
        use crate::i18n::Notice;

        let dir = tempfile::tempdir().unwrap();
        let db = Store::open(dir.path()).unwrap();
        let mut a = Account::preset("a@example.org");
        let mut b = Account::preset("b@example.org");
        for profile in [&mut a, &mut b] {
            profile.interval = u32::MAX;
            profile.save(&db, None).unwrap();
        }
        let mut live = Live::open(dir.path().to_owned()).unwrap();
        for profile in [&a, &b] {
            live.workers.get_mut(&profile.id).unwrap().passwords = Some("test".into());
            deliver_header(&mut live, profile, 9, 10);
        }
        assert!(notifications(&mut live, 1, true).is_empty());

        let (tx, rx) = mpsc::channel();
        let worker = live.workers.get_mut(&a.id).unwrap();
        worker.status = Notice::Syncing;
        worker.sync = Some(rx);
        let batch = |live: &Live, processed| {
            insert_header(live, &a, 9, 10 + processed as i64);
            tx.send(Event::Index(crate::sync::SyncProgress {
                folder: "INBOX".into(),
                processed,
                total: Some(3),
            }))
            .unwrap();
        };
        let unavailable = |profile: &Account, _: &str| {
            assert_eq!(profile.id, a.id);
            Err("unavailable")
        };

        batch(&live, 1);
        assert!(notifications(&mut live, 2, true).is_empty());
        live.poll_accounts(7, true, unavailable).unwrap();
        assert!(live.workers[&a.id].notification_failed);
        assert_eq!(live.workers[&a.id].display_status(), Notice::Syncing);
        assert_eq!(
            live.sync_summary(true).unwrap().text,
            Notice::Syncing.text()
        );

        batch(&live, 2);
        assert!(notifications(&mut live, 8, true).is_empty());
        tx.send(Event::Failed(Error::Network)).unwrap();
        assert!(notifications(&mut live, 10, true).is_empty());
        assert!(live.sync_summary(true).unwrap().warn);

        live.poll_accounts(13, true, unavailable).unwrap();
        assert_eq!(
            live.workers[&a.id].display_status(),
            Notice::Error(Error::Network)
        );
        assert!(live.sync_summary(true).unwrap().warn);
        assert_eq!(live.tray_status().failed, 1);

        sync_event(&mut live, &a, Event::Complete);
        assert!(notifications(&mut live, 14, true).is_empty());
        let summary = live.sync_summary(true).unwrap();
        assert_eq!(summary.text, crate::i18n::label!("all-synced"));
        assert_eq!(
            summary.tooltip,
            format!(
                "{} · {}",
                crate::i18n::label!("all-synced"),
                Notice::NotifyFailed.text()
            )
        );
        assert_eq!(live.tray_status().failed, 0);
        assert_eq!(live.workers[&a.id].display_status(), Notice::NotifyFailed);
        deliver_header(&mut live, &a, 9, 13);
        assert!(notifications(&mut live, 15, true).is_empty());
        assert_eq!(notifications(&mut live, 20, true).len(), 1);
        assert_eq!(live.workers[&a.id].display_status(), Notice::Synced);
    }

    #[test]
    fn notifications_discard_muted_arrivals_and_pending_batches() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = Account::preset("a@example.org");
        let mut b = Account::preset("b@example.org");
        b.preview = true;
        let db = Store::open(dir.path()).unwrap();
        a.save(&db, None).unwrap();
        b.save(&db, None).unwrap();
        let mut live = Live::open(dir.path().to_owned()).unwrap();
        for account in [&a, &b] {
            deliver_header(&mut live, account, 9, 10);
        }
        assert!(notifications(&mut live, 1, true).is_empty());
        assert!(live.arrivals.is_empty());
        deliver_header(&mut live, &a, 9, 11);
        assert!(notifications(&mut live, 2, false).is_empty());
        assert_eq!(live.arrivals.len(), 1);
        assert!(
            notifications(&mut live, 7, true).is_empty(),
            "muted arrivals leaked after re-enabling"
        );
        deliver_header(&mut live, &a, 9, 12);
        assert!(notifications(&mut live, 8, true).is_empty());
        assert!(notifications(&mut live, 9, false).is_empty());
        assert!(
            notifications(&mut live, 13, true).is_empty(),
            "mute did not cancel the batch"
        );
        deliver_header(&mut live, &a, 9, 13);
        deliver_header(&mut live, &b, 9, 11);
        assert!(notifications(&mut live, 14, true).is_empty());
        deliver_header(&mut live, &a, 9, 14);
        assert!(notifications(&mut live, 18, true).is_empty());
        assert_eq!(
            notifications(&mut live, 19, true),
            [
                (a.id.clone(), "2 封新邮件".into()),
                (b.id.clone(), "Lin · 周六骑行".into()),
            ]
        );
        assert!(notifications(&mut live, 24, true).is_empty());
        deliver_header(&mut live, &a, 9, 15);
        deliver_header(&mut live, &b, 9, 12);
        assert!(notifications(&mut live, 25, true).is_empty());
        live.accounts[0].paused = true;
        live.accounts[1].notify = false;
        assert!(notifications(&mut live, 26, true).is_empty());
        live.accounts[0].paused = false;
        live.accounts[1].notify = true;
        assert!(notifications(&mut live, 30, true).is_empty());

        deliver_header(&mut live, &a, 9, 16);
        assert!(notifications(&mut live, 31, true).is_empty());
        deliver_header(&mut live, &a, 9, 17);
        assert_eq!(
            notifications(&mut live, 40, true),
            [(a.id.clone(), "1 封新邮件".into())]
        );
        assert_eq!(
            notifications(&mut live, 45, true),
            [(a.id.clone(), "1 封新邮件".into())]
        );
    }

    #[test]
    fn notifications_resume_after_restart_and_ignore_history_and_new_generations() {
        let dir = tempfile::tempdir().unwrap();
        let mut account = Account::preset("mail@example.org");
        let db = Store::open(dir.path()).unwrap();
        account.save(&db, None).unwrap();
        let mut live = Live::open(dir.path().to_owned()).unwrap();
        deliver_header(&mut live, &account, 9, 10);
        assert!(notifications(&mut live, 1, true).is_empty());
        drop(live);
        let mut live = Live::open(dir.path().to_owned()).unwrap();
        deliver_header(&mut live, &account, 9, 11);
        assert!(notifications(&mut live, 2, true).is_empty());
        assert_eq!(
            live.arrivals.len(),
            1,
            "lost the first incremental message on restart"
        );
        assert_eq!(
            notifications(&mut live, 7, true),
            [(account.id.clone(), "1 封新邮件".into())]
        );
        deliver_header(&mut live, &account, 9, 4);
        assert!(notifications(&mut live, 8, true).is_empty());
        deliver_header(&mut live, &account, 10, 99);
        assert!(notifications(&mut live, 9, true).is_empty());
        assert!(notifications(&mut live, 15, true).is_empty());
        assert_eq!(live.arrivals.len(), 1);
    }

    #[test]
    fn notifications_wait_for_full_import_and_forget_removed_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let mut account = Account::preset("mail@example.org");
        account.pop = true;
        let mut db = Store::open(dir.path()).unwrap();
        account.save(&db, None).unwrap();
        let mut live = Live::open(dir.path().to_owned()).unwrap();
        insert_header(&live, &account, 0, 1);
        sync_event(
            &mut live,
            &account,
            Event::Index(crate::sync::SyncProgress {
                folder: "INBOX".into(),
                processed: 1,
                total: Some(2),
            }),
        );
        assert!(notifications(&mut live, 1, true).is_empty());
        drop(live);
        let mut live = Live::open(dir.path().to_owned()).unwrap();
        deliver_header(&mut live, &account, 0, 2);
        assert!(notifications(&mut live, 2, true).is_empty());
        assert!(live.arrivals.is_empty());
        assert!(notifications(&mut live, 7, true).is_empty());
        db.0.execute("DELETE FROM messages WHERE account=?1", [&account.id])
            .unwrap();
        sync_event(&mut live, &account, Event::Complete);
        assert!(notifications(&mut live, 8, true).is_empty());
        deliver_header(&mut live, &account, 0, 1);
        assert!(notifications(&mut live, 9, true).is_empty());
        assert!(live.arrivals.is_empty());
        drop(live);
        db.remove_account(&account, &db.usage(&account.id).unwrap())
            .unwrap();
        let count: i64 =
            db.0.query_row("SELECT count(*) FROM inbox_progress", [], |row| row.get(0))
                .unwrap();
        assert_eq!(count, 0);
        account.save(&db, None).unwrap();
        let mut live = Live::open(dir.path().to_owned()).unwrap();
        sync_event(&mut live, &account, Event::Complete);
        assert!(notifications(&mut live, 10, true).is_empty());
        deliver_header(&mut live, &account, 0, 3);
        assert!(notifications(&mut live, 11, true).is_empty());
        assert_eq!(
            notifications(&mut live, 16, true),
            [(account.id, "1 封新邮件".into())]
        );
    }

    #[test]
    fn uidl_rejection_stops_automatic_sync_until_a_successful_retry() {
        use crate::account::loopback::{reject_uidl, serve_pop};
        let dir = tempfile::tempdir().unwrap();
        let db = Store::open(dir.path()).unwrap();
        let mut account = Account::preset("pop@example.org");
        account.pop = true;
        account.save(&db, None).unwrap();
        let mut worker = Worker::new(&account);
        worker.passwords = Some("test".into());
        for (rejected, (incoming, peer)) in [(true, reject_uidl()), (false, serve_pop(1, 1))] {
            account.incoming = incoming;
            worker.refresh();
            let started = std::time::Instant::now();
            loop {
                worker.poll(dir.path(), &account, &db, false).unwrap();
                if worker.sync.is_none() {
                    break;
                }
                assert!(started.elapsed() < Duration::from_secs(12));
                thread::sleep(Duration::from_millis(10));
            }
            peer.join().unwrap();
            assert_eq!(worker.uidl_missing, rejected);
            if rejected {
                assert_eq!(worker.status.text(), Error::Uidl.message());
                assert_eq!(worker.next_sync, i64::MAX);
                assert!(db.index().unwrap().is_empty());
            } else {
                assert!(worker.completed_sync);
                assert_eq!(db.index().unwrap().len(), 1);
                assert!(worker.next_sync < i64::MAX);
            }
        }
    }

    #[test]
    fn failed_flag_replay_leaves_idle_and_retries_on_the_sync_deadline() {
        use crate::account::loopback::{folder_peer, imap_reply};
        use crate::organize::Change;
        use std::net::{TcpListener, TcpStream};

        let dir = tempfile::tempdir().unwrap();
        let (endpoint, login) = folder_peer();
        let mut account = Account::preset("work@example.org");
        account.incoming = endpoint;
        account
            .save(&Store::open(dir.path()).unwrap(), None)
            .unwrap();
        let mut live = Live::open(dir.path().to_owned()).unwrap();
        insert_header(&live, &account, 9, 1);
        live.store.change(1, Change::Read(true)).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let socket = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let worker = live.workers.get_mut(&account.id).unwrap();
        worker.passwords = Some("test".into());
        worker.idle = Some(MailSocket::from(socket));
        let (_idle, rx) = mpsc::channel();
        worker.sync = Some(rx);
        worker.next_sync = now() + 300;
        let (tx, rx) = mpsc::channel();
        worker.replaying = Some(rx);
        tx.send(Err(Error::Network)).unwrap();
        let waker = cpui::Waker::new(|| {});
        let start = now();
        live.poll(waker.clone(), None, false).unwrap();
        let worker = live.workers.get_mut(&account.id).unwrap();
        assert!(worker.idle.is_none());
        assert!(worker.sync_failed());
        let deadline = worker.next_sync;
        assert!((start + 10..=now() + 10).contains(&deadline));
        assert!(live.store.record(1).unwrap().unwrap().pending);

        worker.request_replay();
        worker.start_replay(dir.path(), &account, &waker);
        assert!(worker.replaying.is_none());
        worker
            .poll_at(dir.path(), &account, &live.store, false, deadline - 1)
            .unwrap();
        assert!(worker.sync.is_none());
        let peer = thread::spawn(move || {
            let inbox = "* 1 EXISTS\r\n* OK [UIDVALIDITY 9] valid\r\n";
            let mut stream = login();
            imap_reply(&mut stream, "SELECT \"INBOX\"", inbox);
            imap_reply(
                &mut stream,
                "UID STORE 1 +FLAGS (\\Seen)",
                "* 1 FETCH (UID 1 FLAGS (\\Seen))\r\n",
            );
            drop(stream);
            let mut stream = login();
            imap_reply(&mut stream, "SELECT \"INBOX\"", inbox);
            imap_reply(&mut stream, "UID SEARCH ALL", "* SEARCH 1\r\n");
            imap_reply(&mut stream, "UID SEARCH SINCE ", "* SEARCH\r\n");
            imap_reply(&mut stream, "LIST ", "* LIST () \"/\" \"INBOX\"\r\n");
            imap_reply(&mut stream, "CAPABILITY", "* CAPABILITY IMAP4rev1\r\n");
            imap_reply(&mut stream, "LOGOUT", "* BYE closing\r\n");
        });
        let started = std::time::Instant::now();
        loop {
            worker
                .poll_at(dir.path(), &account, &live.store, false, deadline)
                .unwrap();
            if worker.sync.is_none() {
                break;
            }
            assert!(started.elapsed() < Duration::from_secs(12));
            thread::sleep(Duration::from_millis(10));
        }
        peer.join().unwrap();
        assert!(!worker.sync_failed());
        assert_eq!(worker.status, crate::i18n::Notice::Synced);
        assert!(!live.store.record(1).unwrap().unwrap().pending);
        assert!(!worker.replay_requested());
    }

    #[test]
    fn failed_imap_login_blocks_further_flag_replays() {
        let dir = tempfile::tempdir().unwrap();
        let mut account = Account::preset("work@example.org");
        account
            .save(&Store::open(dir.path()).unwrap(), None)
            .unwrap();
        let mut live = Live::open(dir.path().to_owned()).unwrap();
        let worker = live.workers.get_mut(&account.id).unwrap();
        worker.passwords = Some("test".into());
        worker.next_sync = now() + 300;
        let (tx, rx) = mpsc::channel();
        worker.replaying = Some(rx);
        tx.send(Err(Error::Auth)).unwrap();
        let waker = cpui::Waker::new(|| {});
        live.poll(waker.clone(), None, false).unwrap();
        let worker = live.workers.get_mut(&account.id).unwrap();
        assert_eq!(worker.next_sync, i64::MAX);
        worker.request_replay();
        worker.start_replay(dir.path(), &account, &waker);
        assert!(worker.replaying.is_none());
    }

    #[test]
    fn imap_without_idle_polls_on_deadline_and_reports_only_new_mail() {
        use crate::account::loopback::serve_inbox;
        let dir = tempfile::tempdir().unwrap();
        let db = Store::open(dir.path()).unwrap();
        let mut account = Account::preset("mail@example.org");
        account.save(&db, None).unwrap();
        db.0.execute("INSERT INTO folders VALUES(?1,'INBOX',9)", [&account.id])
            .unwrap();
        let mut worker = Worker::new(&account);
        worker.passwords = Some("test".into());
        for total in 1..=2 {
            let (incoming, peer) = serve_inbox(total, false, false);
            account.incoming = incoming;
            if total == 2 {
                let deadline = worker.next_sync;
                worker
                    .poll_at(dir.path(), &account, &db, false, deadline - 1)
                    .unwrap();
                assert!(worker.sync.is_none());
                assert_eq!(db.index().unwrap().len(), 1);
            }
            let start = worker.next_sync.max(now());
            let started = std::time::Instant::now();
            loop {
                worker
                    .poll_at(dir.path(), &account, &db, false, start)
                    .unwrap();
                if worker.sync.is_none() {
                    break;
                }
                assert!(started.elapsed() < Duration::from_secs(12));
                thread::sleep(Duration::from_millis(10));
            }
            peer.join().unwrap();
            assert_eq!(worker.status.text(), "已同步");
            assert_eq!(worker.next_sync, start + 300);
            assert_eq!(db.index().unwrap().len(), total as usize);
            let arrivals = db.collect_arrivals(&account.id, true).unwrap();
            assert_eq!(arrivals.len(), (total - 1) as usize);
        }
    }

    // This exercises the real socket read timeout. Keep it in the release acceptance suite.
    #[test]
    #[ignore = "ten concurrent TLS inboxes including a 25 second timeout"]
    fn ten_inboxes_recover_after_refresh_without_repeating_old_mail() {
        use crate::account::loopback::{failing_inbox, serve_inbox, serve_pop};
        let dir = tempfile::tempdir().unwrap();
        let db = Store::open(dir.path()).unwrap();
        for index in 0..10 {
            let mut account = Account::preset(&format!("mail{index}@example.org"));
            account.pop = index == 9;
            account.interval = 5;
            account.save(&db, None).unwrap();
            if !account.pop {
                db.0.execute("INSERT INTO folders VALUES(?1,'INBOX',9)", [&account.id])
                    .unwrap();
            }
            assert!(db.collect_arrivals(&account.id, true).unwrap().is_empty());
        }
        let mut live = Live::open(dir.path().to_owned()).unwrap();
        let mut servers = Vec::new();
        for (index, account) in live.accounts.iter_mut().enumerate() {
            let (endpoint, server) = match index {
                0 => failing_inbox(false),
                1 => failing_inbox(true),
                9 => serve_pop(1, 2),
                _ => serve_inbox(2, false, false),
            };
            servers.push(server);
            account.incoming = endpoint;
            live.workers.get_mut(&account.id).unwrap().passwords = Some("test".into());
        }
        let started = std::time::Instant::now();
        let mut progressed = false;
        loop {
            assert!(notifications(&mut live, 1, true).is_empty());
            let busy = live.workers.values().filter(|w| w.busy()).count();
            if busy == 1 && live.arrivals.len() == 16 {
                progressed = true;
            }
            if busy == 0 {
                break;
            }
            assert!(started.elapsed() < Duration::from_secs(40));
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            progressed,
            "the eight healthy inboxes must finish before timeout"
        );
        for server in servers.drain(..) {
            server.join().unwrap();
        }
        let auth = &live.workers[&live.accounts[0].id];
        assert_eq!(auth.status.text(), Error::Auth.message());
        assert_eq!(auth.next_sync, i64::MAX);
        let timeout = &live.workers[&live.accounts[1].id];
        assert_eq!(timeout.status.text(), Error::Network.message());
        assert!(timeout.next_sync > now());
        let first = notifications(&mut live, 6, true);
        assert_eq!(first.len(), 8);
        for (notice, profile) in first.iter().zip(&live.accounts[2..]) {
            assert_eq!(notice, &(profile.id.clone(), "2 封新邮件".into()));
        }
        assert_eq!(db.index().unwrap().len(), 16);

        // Replace the failed login as the account wizard does. A clock gap triggers refresh().
        for (index, account) in live.accounts.iter_mut().enumerate() {
            let (endpoint, server) = if account.pop {
                serve_pop(3, 3)
            } else {
                serve_inbox(3, false, false)
            };
            servers.push(server);
            account.incoming = endpoint;
            if index == 0 {
                let mut worker = Worker::new(account);
                worker.passwords = Some("updated".into());
                live.workers.insert(account.id.clone(), worker);
            }
        }
        live.refresh();
        let resumed = std::time::Instant::now();
        loop {
            assert!(notifications(&mut live, 100, true).is_empty());
            if live.workers.values().all(|w| !w.busy()) {
                break;
            }
            assert!(resumed.elapsed() < Duration::from_secs(20));
            thread::sleep(Duration::from_millis(20));
        }
        for server in servers {
            server.join().unwrap();
        }
        assert!(live.workers.values().all(|w| w.status.text() == "已同步"));
        let recovered = notifications(&mut live, 105, true);
        assert_eq!(recovered.len(), 10);
        for (index, (notice, account)) in recovered.iter().zip(&live.accounts).enumerate() {
            let count = if index < 2 { 3 } else { 1 };
            assert_eq!(notice, &(account.id.clone(), format!("{count} 封新邮件")));
        }
        assert_eq!(live.arrivals.len(), 30);
        let messages = db.index().unwrap();
        for account in &live.accounts {
            assert_eq!(
                messages
                    .iter()
                    .filter(|mail| mail.account == account.id)
                    .count(),
                3
            );
        }
        assert!(notifications(&mut live, 110, true).is_empty());
    }

    #[test]
    fn one_failed_or_stalled_account_does_not_block_eight_others() {
        let dir = tempfile::tempdir().unwrap();
        let db = Store::open(dir.path()).unwrap();
        let mut waiting = Vec::new();
        for i in 0..10 {
            let mut profile = Account::preset(&format!("{i}@example.org"));
            profile.interval = 5;
            let mut worker = Worker::new(&profile);
            worker.passwords = Some("test".into());
            let (tx, rx) = mpsc::channel();
            worker.sync = Some(rx);
            match i {
                0 => tx.send(Event::Failed(Error::Auth)).unwrap(),
                1 => waiting.push(tx),
                _ => tx.send(Event::Complete).unwrap(),
            }
            assert_eq!(
                worker.poll(dir.path(), &profile, &db, false).unwrap(),
                i >= 2
            );
            if i == 0 {
                assert_eq!(worker.next_sync, i64::MAX);
            }
            if i >= 2 {
                assert_eq!(worker.status.text(), "已同步");
                assert!(worker.last_success.is_some());
                assert!(worker.completed_sync);
            }
        }
    }

    #[test]
    fn proxy_change_reconnects_idle_with_the_session_secret_and_respects_manual_sync() {
        use std::io::{ErrorKind, Read, Write};
        use std::net::{TcpListener, TcpStream};
        use std::time::Instant;

        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let mut account = Account::preset("mail@example.org");
        account.incoming.host = "imap.example".into();
        account.interval = 0;
        account.save(&store, None).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut worker = Worker::new(&account);
        worker.passwords = Some("session".into());
        let old = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        worker.idle = Some(MailSocket::from(old));
        worker.next_sync = now() + 300;
        let mut previous = listener.accept().unwrap().0;
        previous
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        listener.set_nonblocking(true).unwrap();
        account.incoming.proxy = format!("http://{}", listener.local_addr().unwrap());
        account.outgoing.proxy.clone_from(&account.incoming.proxy);
        account.update(&store).unwrap();
        worker.poll(dir.path(), &account, &store, false).unwrap();
        assert_eq!(previous.read(&mut [0u8]).unwrap(), 0);
        let started = Instant::now();
        let mut proxy = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(err) if err.kind() == ErrorKind::WouldBlock => {
                    assert!(
                        started.elapsed() < Duration::from_secs(5),
                        "{}",
                        worker.status
                    );
                    thread::sleep(Duration::from_millis(10));
                }
                Err(err) => panic!("{err}"),
            }
        };
        proxy.set_nonblocking(false).unwrap();
        proxy
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let request = b"CONNECT imap.example:993 HTTP/1.1\r\nHost: imap.example:993\r\n\r\n";
        let mut bytes = vec![0; request.len()];
        proxy.read_exact(&mut bytes).unwrap();
        assert_eq!(bytes, request);
        proxy.write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n").unwrap();
        while worker.busy() {
            worker.poll(dir.path(), &account, &store, false).unwrap();
            assert!(started.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(worker.status.text(), Error::Proxy.message());
        let log =
            std::fs::read_to_string(dir.path().join("cache").join(diagnostics::LOGS[0])).unwrap();
        assert!(log.contains("ImapSync") && log.contains("Proxy"));
        assert!(!log.contains("imap.example") && !log.contains("session"));
        assert!(worker.passwords.is_some());

        for (paused, interval) in [(false, u32::MAX), (true, 5)] {
            account.paused = paused;
            account.interval = interval;
            account.incoming.proxy = "system".into();
            let mut inactive = Worker::new(&account);
            inactive.passwords = Some("session".into());
            inactive.next_sync = i64::MAX;
            account.incoming.proxy = format!("http://{}", listener.local_addr().unwrap());
            inactive.poll(dir.path(), &account, &store, false).unwrap();
            assert!(!inactive.busy());
            assert_eq!(inactive.next_sync, i64::MAX);
        }
    }

    #[test]
    fn refresh_interrupts_an_idle_socket() {
        use std::io::Read;
        use std::net::{TcpListener, TcpStream};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut worker = Worker::new(&Account::preset("mail@example.org"));
        let socket = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let socket = MailSocket::from(socket);
        worker.idle = Some(socket.clone());
        let mut peer = listener.accept().unwrap().0;
        peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        worker.refresh();
        assert_eq!(peer.read(&mut [0u8; 1]).unwrap(), 0);
    }

    #[test]
    fn folder_writes_wait_for_receive_and_block_refresh_and_account_removal() {
        use crate::account::loopback::{folder_peer, imap_reply};
        for operation in ["rename", "create"] {
            let dir = tempfile::tempdir().unwrap();
            let mut db = Store::open(dir.path()).unwrap();
            let (endpoint, login) = folder_peer();
            let mut account = Account::preset("work@example.org");
            account.incoming = endpoint;
            account.interval = u32::MAX;
            account.save(&db, None).unwrap();
            let mut worker = Worker::new(&account);
            worker.passwords = Some("test".into());
            let (wake, done) = mpsc::channel();
            let waker = cpui::Waker::new(move || wake.send(()).unwrap());
            let (stalled, waiting) = mpsc::channel();
            let (resume, gate) = mpsc::channel();
            let timeout = Duration::from_secs(5);
            let peer = thread::spawn(move || {
                let mut stream = login();
                if operation == "rename" {
                    imap_reply(
                        &mut stream,
                        "STATUS \"Trips\"",
                        "* STATUS \"Trips\" (UIDVALIDITY 9 MESSAGES 0)\r\n",
                    );
                    imap_reply(&mut stream, "RENAME \"Trips\" \"Past\"", "");
                }
                stalled.send(()).unwrap();
                gate.recv_timeout(timeout).unwrap();
                if operation == "create" {
                    imap_reply(&mut stream, "CREATE \"Past\"", "");
                    imap_reply(
                        &mut stream,
                        "STATUS \"Past\"",
                        "* STATUS \"Past\" (UIDVALIDITY 9)\r\n",
                    );
                }
                imap_reply(&mut stream, "LOGOUT", "* BYE bye\r\n");
            });
            if operation == "rename" {
                db.0.execute("INSERT INTO folders VALUES(?1,'Trips',9)", [&account.id])
                    .unwrap();
                db.request_folder(&account.id, "Trips", operation, "Past")
                    .unwrap();
                let (receive, rx) = mpsc::channel();
                worker.sync = Some(rx);
                worker
                    .start_folders(dir.path(), &account, &db, &waker)
                    .unwrap();
                assert!(worker.folders.is_none() && worker.sync.is_some());
                drop(receive);
                worker.poll(dir.path(), &account, &db, false).unwrap();
            } else {
                db.request_folder(&account.id, "", operation, "Past")
                    .unwrap();
            }
            worker
                .start_folders(dir.path(), &account, &db, &waker)
                .unwrap();
            waiting.recv_timeout(timeout).unwrap();
            assert!(worker.busy());
            worker.refresh();
            worker.poll(dir.path(), &account, &db, false).unwrap();
            assert!(worker.sync.is_none());
            if operation == "create" {
                // Exercise the storage guard independently of the UI busy check.
                db.remove_account(&account, &db.usage(&account.id).unwrap())
                    .unwrap();
            }
            resume.send(()).unwrap();
            done.recv_timeout(timeout).unwrap();
            peer.join().unwrap();
            let result = worker.take_folders().unwrap();
            assert!(!worker.busy());
            if operation == "create" {
                assert_eq!(result, Err(Error::Conflict));
                assert!(db.folders().unwrap().is_empty());
            } else {
                assert_eq!(result, Ok(FolderRun::Changed));
                assert_eq!(db.folders().unwrap(), [(account.id, "Past".into())]);
            }
        }
    }

    #[test]
    fn folder_operation_runs_on_its_own_thread_and_wakes_the_ui() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let dir = tempfile::tempdir().unwrap();
        let mut db = Store::open(dir.path()).unwrap();
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = closed.local_addr().unwrap().port();
        drop(closed);
        let mut account = Account::preset("work@example.org");
        account.incoming.host = "127.0.0.1".into();
        account.incoming.port = port;
        account.incoming.proxy.clear();
        account.interval = u32::MAX;
        account.save(&db, None).unwrap();
        let mut live = Live::open(dir.path().to_owned()).unwrap();
        live.workers.get_mut(&account.id).unwrap().passwords = Some("test".into());
        // Queue a creation against a closed loopback port so the thread finishes fast with an
        // error and records state='failed' without touching sync.
        db.request_folder(&account.id, "", "create", "Receipts")
            .unwrap();
        let wakes = Arc::new(AtomicUsize::new(0));
        let count = wakes.clone();
        let waker = cpui::Waker::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        // Prime next_check so the test proves the completion path bypasses the 1-second throttle.
        live.poll(waker.clone(), None, false).unwrap();
        let start = std::time::Instant::now();
        while wakes.load(Ordering::SeqCst) == 0 {
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(5));
        }
        assert!(live.workers[&account.id].sync.is_none());
        live.poll(waker, None, false).unwrap();
        assert!(
            live.actions
                .folder_tasks
                .iter()
                .any(|task| task.account == account.id && task.state == "failed")
        );
    }

    #[test]
    fn retry_preserves_error_status_until_sync_recovers() {
        use crate::i18n::Notice;
        use std::net::TcpListener;

        let dir = tempfile::tempdir().unwrap();
        let db = Store::open(dir.path()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (hold_tx, hold_rx) = mpsc::channel::<()>();
        let peer = thread::spawn(move || {
            let mut sockets = Vec::new();
            let _ = listener.set_nonblocking(true);
            while hold_rx.try_recv().is_err() {
                if let Ok((stream, _)) = listener.accept() {
                    sockets.push(stream);
                }
                thread::sleep(Duration::from_millis(5));
            }
            drop(sockets);
        });

        let mut account = Account::preset("retry@example.org");
        account.incoming.host = "127.0.0.1".into();
        account.incoming.port = port;
        account.incoming.proxy.clear();
        account.interval = 5;
        account.save(&db, None).unwrap();

        let mut live = Live::open(dir.path().to_owned()).unwrap();
        {
            let worker = live.workers.get_mut(&account.id).unwrap();
            worker.passwords = Some("test".into());
            worker.sync_failure(&account, Error::Network, 100);
        }
        assert_eq!(
            live.workers[&account.id].display_status(),
            Notice::Error(Error::Network)
        );
        assert!(live.sync_summary(true).unwrap().warn);
        assert_eq!(live.tray_status().failed, 1);

        // Once the backoff elapses, starting the retry must keep the previous error visible.
        let retry_at = live.workers[&account.id].next_sync;
        live.workers
            .get_mut(&account.id)
            .unwrap()
            .poll_at(dir.path(), &account, &live.store, false, retry_at)
            .unwrap();
        assert!(live.workers[&account.id].sync.is_some());
        assert_eq!(
            live.workers[&account.id].display_status(),
            Notice::Error(Error::Network)
        );
        let summary = live.sync_summary(true).unwrap();
        assert!(summary.warn);
        assert_eq!(summary.text, "1 个账户异常");
        assert_eq!(live.tray_status().failed, 1);

        // Pausing then resuming clears the paused state to Syncing instead of getting stuck.
        live.workers.get_mut(&account.id).unwrap().stop();
        account.paused = true;
        live.workers
            .get_mut(&account.id)
            .unwrap()
            .poll_at(dir.path(), &account, &live.store, false, retry_at + 1)
            .unwrap();
        assert_eq!(live.workers[&account.id].display_status(), Notice::Paused);

        account.paused = false;
        let worker = live.workers.get_mut(&account.id).unwrap();
        worker.refresh();
        worker
            .poll_at(dir.path(), &account, &live.store, false, retry_at + 2)
            .unwrap();
        assert_eq!(live.workers[&account.id].display_status(), Notice::Syncing);
        live.workers.get_mut(&account.id).unwrap().stop();

        // A completed sync restores the synced status and clears the failure counter.
        let (tx, rx) = mpsc::channel();
        live.workers.get_mut(&account.id).unwrap().sync = Some(rx);
        tx.send(Event::Complete).unwrap();
        live.workers
            .get_mut(&account.id)
            .unwrap()
            .poll_at(dir.path(), &account, &live.store, false, retry_at + 3)
            .unwrap();
        assert_eq!(live.workers[&account.id].display_status(), Notice::Synced);
        assert_eq!(live.tray_status().failed, 0);

        let _ = hold_tx.send(());
        peer.join().unwrap();
    }
}
