use crate::{
    account::Account,
    outbox::{Error, Result, Store, now},
    platform::vault,
};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};
use zeroize::Zeroizing;

enum Event {
    Index(crate::sync::SyncProgress),
    Complete,
    Idle,
    Socket(std::net::TcpStream),
    Failed(Error),
}
pub(super) struct Worker {
    pub secret: Option<Zeroizing<String>>,
    pub status: &'static str,
    pub progress: Option<crate::sync::SyncProgress>,
    pub last_success: Option<String>,
    pub completed_sync: bool,
    sync: Option<Receiver<Event>>,
    sending: Option<Receiver<Result<()>>>,
    copying: Option<Receiver<Result<()>>>,
    next_sync: i64,
    next_send: i64,
    failures: usize,
    pub notification: Option<(i64, usize, String)>,
    pub high_water: Option<(i64, i64)>,
    idle: Option<std::net::TcpStream>,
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
        self.progress = None;
        if let Some(socket) = self.idle.take() {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
        if let Some(rx) = self.sync.take() {
            for event in rx.try_iter() {
                if let Event::Socket(socket) = event {
                    let _ = socket.shutdown(std::net::Shutdown::Both);
                }
            }
        }
    }

    pub fn new(account: &Account) -> Self {
        let secret = account.vault.as_deref().and_then(vault::read);
        Self {
            secret,
            status: "本地邮件",
            progress: None,
            last_success: None,
            completed_sync: false,
            sync: None,
            sending: None,
            copying: None,
            next_sync: if account.interval == u32::MAX {
                i64::MAX
            } else {
                0
            },
            next_send: 0,
            failures: 0,
            notification: None,
            high_water: None,
            idle: None,
            refresh_after_sync: false,
            backfill: false,
        }
    }

    pub fn busy(&self) -> bool {
        self.sending.is_some()
            || self.copying.is_some()
            || self.sync.is_some() && self.idle.is_none()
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

    pub fn poll(&mut self, root: &Path, account: &Account, db: &Store, exit: bool) -> Result<bool> {
        let stamp = now();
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
                        self.status = "已同步";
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
                        self.status = error.message();
                        self.next_sync = match error {
                            Error::Auth | Error::OAuth | Error::Uidl => i64::MAX,
                            _ if account.interval == u32::MAX => i64::MAX,
                            _ => stamp + [10, 30, 120, 300][self.failures.min(3)],
                        };
                        self.failures += 1;
                        done = true;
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
                    self.status = e.message();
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
                self.status = error.message();
            }
        }
        if account.paused {
            self.status = "已暂停";
            self.progress = None;
            if self.idle.is_some() {
                self.stop();
            }
            return Ok(changed);
        }
        let Some(secret) = self.secret.as_ref() else {
            self.status = "请更新授权码";
            return Ok(changed);
        };
        if self.sync.is_none() && stamp >= self.next_sync {
            self.status = "正在同步…";
            let (tx, rx) = mpsc::channel();
            self.sync = Some(rx);
            let (root, mut profile, password) = (root.to_owned(), account.clone(), secret.clone());
            if std::mem::take(&mut self.backfill) {
                profile.days = 0;
            }
            thread::spawn(move || {
                if let Err(e) = receive(&root, &profile, &password, &tx) {
                    let _ = tx.send(Event::Failed(e));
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
            let (root, profile, password) = (root.to_owned(), account.clone(), secret.clone());
            thread::spawn(move || {
                let _ = tx.send(deliver(&root, &profile, &password, &id));
            });
        }
        if !exit && self.copying.is_none() && db.copy_due(&account.id, stamp)? {
            let (tx, rx) = mpsc::channel();
            self.copying = Some(rx);
            let (root, profile, password) = (root.to_owned(), account.clone(), secret.clone());
            thread::spawn(move || {
                let result = Store::open(&root).and_then(|db| {
                    db.save_copy(&profile.id, |wire| profile.save_sent(&password, wire))
                });
                let _ = tx.send(result.map(|_| ()));
            });
        }
        Ok(changed)
    }
}

fn receive(root: &Path, account: &Account, password: &str, tx: &Sender<Event>) -> Result<()> {
    let mut db = Store::open(root)?;
    db.replay(account, password)?;
    if !account.pop {
        db.process_folders(account, password)?;
    }
    let update = |progress| tx.send(Event::Index(progress)).is_ok();
    if account.pop {
        if !crate::storage::enough_space(root) {
            return Err(Error::Storage);
        }
        db.sync_pop(account, password, update)?;
    } else {
        db.sync(account, password, update)?;
    }
    if tx.send(Event::Complete).is_err() || account.pop || account.interval != 0 {
        return Ok(());
    }
    let socket = account.incoming.connect()?;
    if tx.send(Event::Socket(socket.try_clone()?)).is_err() {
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
    let (mut smtp, limit) = account.outgoing.smtp(password)?;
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
        worker.secret = Some(Zeroizing::new("test".into()));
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

    #[test]
    fn one_failed_or_stalled_account_does_not_block_eight_others() {
        let dir = tempfile::tempdir().unwrap();
        let db = Store::open(dir.path()).unwrap();
        let mut waiting = Vec::new();
        for i in 0..10 {
            let mut profile = Account::preset(&format!("{i}@example.org"));
            profile.interval = 5;
            let mut worker = Worker::new(&profile);
            worker.secret = Some(Zeroizing::new("test".into()));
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
                assert_eq!(worker.status, "已同步");
                assert!(worker.last_success.is_some());
                assert!(worker.completed_sync);
            }
        }
    }

    #[test]
    fn refresh_interrupts_an_idle_socket() {
        use std::io::Read;
        use std::net::{TcpListener, TcpStream};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut worker = Worker::new(&Account::preset("mail@example.org"));
        let socket = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        worker.idle = Some(socket.try_clone().unwrap());
        let mut peer = listener.accept().unwrap().0;
        peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        worker.refresh();
        assert_eq!(peer.read(&mut [0u8; 1]).unwrap(), 0);
    }
}
