use crate::{
    account::Account,
    outbox::{Error, Result, Store, now},
    platform::vault,
    sync::encode_folder,
};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};
use zeroize::Zeroizing;

enum Event {
    Index,
    Complete,
    Idle,
    Socket(std::net::TcpStream),
    Failed(Error),
}
pub(super) struct Worker {
    pub secret: Option<Zeroizing<String>>,
    pub status: &'static str,
    sync: Option<Receiver<Event>>,
    sending: Option<Receiver<Result<()>>>,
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
            sync: None,
            sending: None,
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
        self.sending.is_some() || self.sync.is_some() && self.idle.is_none()
    }

    pub fn refresh(&mut self) {
        if self.sync.is_some() && self.idle.is_none() {
            self.refresh_after_sync = true;
            return;
        }
        self.stop();
        self.next_sync = 0;
        self.next_send = 0;
    }

    pub fn poll(&mut self, root: &Path, account: &Account, db: &Store, exit: bool) -> Result<bool> {
        let stamp = now();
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
                    Event::Index => changed = true,
                    Event::Complete => {
                        changed = true;
                        self.status = "已同步";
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
        if account.paused {
            self.status = "已暂停";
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
        if self.sending.is_none() && account.can_send && stamp >= self.next_send && !exit {
            let task = db.ready(&account.id, stamp)?;
            let copy:bool=db.0.query_row("SELECT EXISTS(SELECT 1 FROM letters WHERE account=?1 AND copy='pending' AND retry_copy<=?2)",
                rusqlite::params![account.id,stamp],|r|r.get(0))?;
            if task.is_some() || copy {
                let (tx, rx) = mpsc::channel();
                self.sending = Some(rx);
                let (root, profile, password) = (root.to_owned(), account.clone(), secret.clone());
                thread::spawn(move || {
                    let _ = tx.send(deliver(&root, &profile, &password, task));
                });
            }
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
    let update = || tx.send(Event::Index).is_ok();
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

fn deliver(root: &Path, account: &Account, password: &str, task: Option<String>) -> Result<()> {
    let mut db = Store::open(root)?;
    if let Some(id) = task {
        let (mut smtp, limit) = account.outgoing.smtp(password)?;
        if !Account::load(&db)?
            .iter()
            .any(|a| a == account && !a.paused)
        {
            return Err(Error::Conflict);
        }
        db.submit(&mut smtp, &id, &account.id, now(), limit)?;
    }
    db.save_copy(&account.id, |wire| {
        if account.auto_sent || account.pop {
            return Ok(());
        }
        let mut session = account.incoming.imap(password)?;
        let folder = encode_folder(&account.sent);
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
}

#[cfg(test)]
mod tests {
    use super::*;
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
