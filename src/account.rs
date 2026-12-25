use crate::outbox::{Error, Result, smtp::Smtp};
use base64::{Engine, engine::general_purpose::STANDARD};
use native_tls::{Protocol, TlsConnector, TlsStream};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    sync::{
        Arc, Condvar, LazyLock, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
};
use zeroize::Zeroizing;

// Profiles are loaded independently by the UI and background jobs. Count by stable ID.
static CONNECTIONS: LazyLock<Mutex<HashMap<String, usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static AVAILABLE: Condvar = Condvar::new();

struct ConnectionSlot(String);

impl ConnectionSlot {
    fn acquire(account: &str, cancel: Option<&SocketCancel>) -> Result<Self> {
        let is_cancelled = || cancel.is_some_and(SocketCancel::is_cancelled);
        let counts = CONNECTIONS.lock().unwrap();
        let (mut counts, timeout) = AVAILABLE
            .wait_timeout_while(counts, std::time::Duration::from_secs(25), |active| {
                !is_cancelled() && active.get(account).copied().unwrap_or_default() >= 2
            })
            .unwrap();
        if is_cancelled() {
            return Err(Error::Canceled);
        }
        if timeout.timed_out() {
            return Err(Error::Network);
        }
        *counts.entry(account.to_owned()).or_default() += 1;
        Ok(Self(account.to_owned()))
    }
}

#[derive(Clone, Default)]
pub(crate) struct SocketCancel(Arc<CancelState>);

#[derive(Default)]
struct CancelState {
    dial: crate::platform::transport::DialCancel,
    interrupted: AtomicBool,
    // Observing a download must not keep its connection slot alive after an error.
    active: Mutex<Weak<Connection>>,
}

impl SocketCancel {
    pub fn is_cancelled(&self) -> bool {
        self.0.dial.is_cancelled()
    }

    // TLS and IMAP can turn an aborted read into a handshake or login error.
    pub fn classify(&self, error: Error) -> Error {
        if self.0.interrupted.load(Ordering::Acquire) {
            Error::Canceled
        } else {
            error
        }
    }

    fn attach(&self, socket: &MailSocket) -> Result<()> {
        let mut active = self.0.active.lock().unwrap();
        if self.is_cancelled() {
            return Err(Error::Canceled);
        }
        *active = Arc::downgrade(&socket.0);
        Ok(())
    }

    pub fn cancel(&self) {
        // Flip the flag under CONNECTIONS so waiters in ConnectionSlot::acquire cannot miss notify_all.
        {
            let _guard = CONNECTIONS.lock().unwrap();
            self.0.dial.cancel();
        }
        if let Some(connection) = self.0.active.lock().unwrap().upgrade() {
            MailSocket(connection).stop();
        }
        AVAILABLE.notify_all();
    }
}

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        let mut counts = CONNECTIONS.lock().unwrap();
        let active = counts.get_mut(&self.0).unwrap();
        *active -= 1;
        if *active == 0 {
            counts.remove(&self.0);
        }
        AVAILABLE.notify_all();
    }
}

struct Connection {
    stream: TcpStream,
    cancel: Option<SocketCancel>,
    _slot: Option<ConnectionSlot>,
}

// The UI interrupts the very socket on which the worker is blocked. On Windows
// a duplicated socket can report WSAENOTCONN while the original is still reading.
#[derive(Clone)]
pub(crate) struct MailSocket(Arc<Connection>);

#[cfg(test)]
impl From<TcpStream> for MailSocket {
    fn from(stream: TcpStream) -> Self {
        Self(Arc::new(Connection {
            stream,
            cancel: None,
            _slot: None,
        }))
    }
}

impl MailSocket {
    fn observe_io(&self, result: std::io::Result<usize>) -> std::io::Result<usize> {
        if let Some(cancel) = &self.0.cancel
            && cancel.is_cancelled()
            && crate::platform::transport::was_stopped(&result)
        {
            cancel.0.interrupted.store(true, Ordering::Release);
        }
        result
    }

    pub fn stop(&self) {
        crate::platform::transport::stop(&self.0.stream);
    }
}

impl Read for MailSocket {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.observe_io((&self.0.stream).read(buf))
    }
}

impl Write for MailSocket {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.observe_io((&self.0.stream).write(buf))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        (&self.0.stream).flush()
    }
}

pub struct Secure(TlsStream<MailSocket>);

impl Read for Secure {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Secure {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl imap::extensions::idle::SetReadTimeout for Secure {
    fn set_read_timeout(
        &mut self,
        timeout: Option<std::time::Duration>,
    ) -> imap::error::Result<()> {
        self.0
            .get_ref()
            .0
            .stream
            .set_read_timeout(timeout)
            .map_err(imap::Error::Io)
    }
}

pub type Session = imap::Session<Secure>;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
    pub starttls: bool,
    pub user: String,
    pub proxy: String,
    #[cfg(test)]
    #[serde(skip)]
    test_root: Option<Vec<u8>>,
}

fn imap_line(stream: &mut BufReader<impl Read>) -> Result<String> {
    let mut line = String::new();
    stream.take(16384).read_line(&mut line)?;
    if !line.ends_with("\r\n") {
        return Err(Error::Network);
    }
    Ok(line.to_ascii_uppercase())
}

fn greeting(stream: &mut BufReader<impl Read>) -> Result<()> {
    if !imap_line(stream)?.starts_with("* OK ") {
        return Err(Error::Rejected);
    }
    Ok(())
}

// Only these fixed commands run before login. Consume exactly the tagged reply
// before upgrading the stream or transferring ownership to the IMAP client.
fn negotiate<S: Read + Write>(
    stream: &mut BufReader<S>,
    tag: &str,
    command: &str,
) -> Result<Vec<String>> {
    let out = stream.get_mut();
    write!(out, "{tag} {command}\r\n")?;
    out.flush()?;
    let mut capabilities = Vec::new();
    for _ in 0..64 {
        let line = imap_line(stream)?;
        if let Some(list) = line.strip_prefix("* CAPABILITY ") {
            capabilities.extend(list.split_ascii_whitespace().map(str::to_owned));
        } else if !line.starts_with("* ") {
            let mut parts = line.split_ascii_whitespace();
            if parts.next() != Some(tag) || parts.next() != Some("OK") {
                return Err(Error::Rejected);
            }
            return Ok(capabilities);
        } else if line.starts_with("* BYE ") {
            return Err(Error::Rejected);
        }
    }
    Err(Error::Rejected)
}

fn upgrade(socket: MailSocket) -> Result<MailSocket> {
    let mut plain = BufReader::new(socket);
    greeting(&mut plain)?;
    let caps = negotiate(&mut plain, "P1", "CAPABILITY")?;
    if !caps.iter().any(|s| s == "STARTTLS") {
        return Err(Error::Tls);
    }
    negotiate(&mut plain, "P2", "STARTTLS").map_err(|_| Error::Tls)?;
    if !plain.buffer().is_empty() {
        return Err(Error::Tls);
    }
    Ok(plain.into_inner())
}

struct Plain<'a>(&'a str, &'a str);

impl imap::Authenticator for Plain<'_> {
    type Response = Vec<u8>;
    fn process(&self, _: &[u8]) -> Self::Response {
        format!("\0{}\0{}", self.0, self.1).into_bytes()
    }
}

impl Endpoint {
    pub fn new(host: &str, port: u16, user: &str) -> Self {
        Self {
            host: host.into(),
            port,
            user: user.into(),
            proxy: "system".into(),
            #[cfg(test)]
            test_root: None,
            starttls: matches!(port, 143 | 587 | 110),
        }
    }

    pub(crate) fn connect(&self, account: &str) -> Result<MailSocket> {
        self.connect_cancelable(account, None)
    }

    pub(crate) fn connect_cancelable(
        &self,
        account: &str,
        cancel: Option<&SocketCancel>,
    ) -> Result<MailSocket> {
        let slot = ConnectionSlot::acquire(account, cancel)?;
        crate::platform::transport::connect(
            &self.host,
            self.port,
            &self.proxy,
            cancel.map(|c| &c.0.dial),
            |stream| {
                let socket = MailSocket(Arc::new(Connection {
                    stream,
                    cancel: cancel.cloned(),
                    _slot: Some(slot),
                }));
                if let Some(cancel) = cancel {
                    cancel.attach(&socket)?;
                }
                Ok(socket)
            },
        )
        .map_err(|error| cancel.map_or(error, |c| c.classify(error)))
    }

    pub(crate) fn tls(&self, socket: MailSocket) -> Result<Secure> {
        let mut builder = TlsConnector::builder();
        builder.min_protocol_version(Some(Protocol::Tlsv12));
        #[cfg(test)]
        if let Some(root) = &self.test_root {
            builder.add_root_certificate(
                native_tls::Certificate::from_der(root).map_err(|_| Error::Tls)?,
            );
        }
        #[cfg(feature = "e2e-test")]
        if let Some(path) = std::env::var_os("POSTA_E2E_TLS_ROOT_DER").filter(|v| !v.is_empty()) {
            let der = std::fs::read(path).map_err(|_| Error::Tls)?;
            builder.add_root_certificate(
                native_tls::Certificate::from_der(&der).map_err(|_| Error::Tls)?,
            );
        }
        builder
            .build()
            .map_err(|_| Error::Tls)?
            .connect(&self.host, socket)
            .map(Secure)
            .map_err(|_| Error::Tls)
    }

    pub fn imap(&self, account: &str, secret: &str) -> Result<Session> {
        self.imap_socket(secret, self.connect(account)?)
    }
    pub(crate) fn imap_socket(&self, secret: &str, socket: MailSocket) -> Result<Session> {
        let socket = if self.starttls {
            upgrade(socket)?
        } else {
            socket
        };
        let mut stream = BufReader::new(self.tls(socket)?);
        if !self.starttls {
            greeting(&mut stream)?;
        }
        let caps = negotiate(&mut stream, "P3", "CAPABILITY")?;
        let has = |name: &str| caps.iter().any(|s| s == name);
        if has("ID") {
            negotiate(
                &mut stream,
                "P4",
                r#"ID ("name" "Posta" "version" "0.1.0")"#,
            )?;
        }
        if !stream.buffer().is_empty() {
            return Err(Error::Rejected);
        }
        let mut client = imap::Client::new(stream.into_inner());
        client.greeting_read = true;
        let login = if has("AUTH=PLAIN") {
            client.authenticate("PLAIN", &Plain(&self.user, secret))
        } else if has("LOGINDISABLED") {
            return Err(if has("AUTH=XOAUTH2") || has("AUTH=OAUTHBEARER") {
                Error::OAuth
            } else {
                Error::Rejected
            });
        } else {
            client.login(&self.user, secret)
        };
        login.map_err(|(err, _)| {
            let reason = err.to_string().to_ascii_uppercase();
            if reason.contains("XOAUTH2") || reason.contains("OAUTHBEARER") {
                Error::OAuth
            } else {
                Error::Auth
            }
        })
    }

    pub fn smtp(&self, account: &str, secret: &str) -> Result<(Smtp<Secure>, Option<usize>)> {
        self.smtp_socket(secret, self.connect(account)?)
    }

    pub(crate) fn smtp_socket(
        &self,
        secret: &str,
        socket: MailSocket,
    ) -> Result<(Smtp<Secure>, Option<usize>)> {
        let mut session = if self.starttls {
            let mut plain = Smtp(BufReader::new(socket));
            let hello = plain.hello(true)?;
            if !hello
                .lines()
                .any(|line| line.trim().eq_ignore_ascii_case("STARTTLS"))
                || plain.command("STARTTLS")?.0 != 220
                || !plain.0.buffer().is_empty()
            {
                return Err(Error::Tls);
            }
            Smtp(BufReader::new(self.tls(plain.0.into_inner())?))
        } else {
            Smtp(BufReader::new(self.tls(socket)?))
        };
        let caps = session.hello(!self.starttls)?;
        let mut max = None;
        let mut mechanisms = Vec::new();
        for line in caps.lines() {
            let mut parts = line.split_whitespace();
            match parts.next() {
                Some("SIZE") => {
                    max = parts
                        .next()
                        .and_then(|s| s.parse().ok())
                        .filter(|n| *n != 0)
                }
                Some("AUTH") => mechanisms.extend(parts),
                _ => {}
            }
        }
        let status = if mechanisms.contains(&"PLAIN") {
            let token = Zeroizing::new(
                STANDARD.encode(Zeroizing::new(format!("\0{}\0{}", self.user, secret)).as_bytes()),
            );
            let code = session
                .command(&Zeroizing::new(format!("AUTH PLAIN {}", token.as_str())))?
                .0;
            if code == 334 {
                session.command(&token)?.0
            } else {
                code
            }
        } else if mechanisms.contains(&"LOGIN") {
            if session.command("AUTH LOGIN")?.0 != 334
                || session.command(&STANDARD.encode(&self.user))?.0 != 334
            {
                return Err(Error::Auth);
            }
            session.command(&Zeroizing::new(STANDARD.encode(secret)))?.0
        } else if mechanisms.contains(&"XOAUTH2") || mechanisms.contains(&"OAUTHBEARER") {
            return Err(Error::OAuth);
        } else {
            return Err(Error::Rejected);
        };
        if status != 235 {
            return Err(if (400..500).contains(&status) {
                Error::Network
            } else {
                Error::Auth
            });
        }
        Ok((session, max))
    }
}

impl<S: std::io::Read + std::io::Write> Smtp<S> {
    fn hello(&mut self, greeting: bool) -> Result<String> {
        if greeting && self.reply()?.0 != 220 {
            return Err(Error::Rejected);
        }
        let (code, capabilities) = self.command("EHLO [127.0.0.1]")?;
        if code != 250 {
            return Err(Error::Rejected);
        }
        Ok(capabilities.to_ascii_uppercase())
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Account {
    pub id: String,
    pub email: String,
    pub label: String,
    #[serde(default)]
    pub color: Option<usize>,
    pub incoming: Endpoint,
    pub outgoing: Endpoint,
    pub can_send: bool,
    pub size: Option<usize>,
    pub signature: String,
    pub vault: Option<String>,
    pub days: u32,
    pub sent: String,
    pub auto_sent: bool,
    pub undo: u8,
    #[serde(default)]
    pub pop: bool,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub interval: u32,
    #[serde(default = "enabled")]
    pub notify: bool,
    #[serde(default)]
    pub preview: bool,
    #[serde(default)]
    pub display: String,
    #[serde(default = "enabled")]
    pub sign_new: bool,
    #[serde(default = "enabled")]
    pub sign_reply: bool,
    #[serde(default)]
    pub position: i32,
}

fn enabled() -> bool {
    true
}

pub(crate) struct MailPreset {
    pub domain: String,
    pub incoming: Endpoint,
    pub outgoing: Endpoint,
    pub auto_sent: bool,
}

impl MailPreset {
    pub fn for_email(email: &str) -> Self {
        let domain = email
            .split_once('@')
            .map(|(_, d)| d)
            .unwrap_or("")
            .to_ascii_lowercase();
        let (imap, smtp) = match domain.as_str() {
            "qq.com" | "foxmail.com" => ("imap.qq.com", "smtp.qq.com"),
            "163.com" => ("imap.163.com", "smtp.163.com"),
            "126.com" => ("imap.126.com", "smtp.126.com"),
            "yeah.net" => ("imap.yeah.net", "smtp.yeah.net"),
            "aliyun.com" => ("imap.aliyun.com", "smtp.aliyun.com"),
            "icloud.com" | "me.com" => ("imap.mail.me.com", "smtp.mail.me.com"),
            "gmail.com" => ("imap.gmail.com", "smtp.gmail.com"),
            "fastmail.com" => ("imap.fastmail.com", "smtp.fastmail.com"),
            _ => ("", ""),
        };
        Self {
            incoming: Endpoint::new(imap, 993, email),
            outgoing: Endpoint::new(
                smtp,
                if smtp == "smtp.mail.me.com" { 587 } else { 465 },
                email,
            ),
            auto_sent: matches!(
                domain.as_str(),
                "gmail.com" | "qq.com" | "163.com" | "126.com" | "yeah.net"
            ),
            domain,
        }
    }
}

impl Account {
    fn label_is_email(&self) -> bool {
        let domain = self.email.rsplit_once('@').map_or("", |(_, domain)| domain);
        self.label.trim().is_empty()
            || self.label.eq_ignore_ascii_case(&self.email)
            || self.label.eq_ignore_ascii_case(domain)
    }

    pub fn short_name(&self, accounts: &[Self]) -> &str {
        if self.label_is_email()
            || accounts
                .iter()
                .any(|other| other.id != self.id && other.label == self.label)
        {
            &self.email
        } else {
            &self.label
        }
    }

    pub fn sender_label(&self) -> String {
        if self.label_is_email() {
            self.email.clone()
        } else {
            format!("{} · {}", self.label, self.email)
        }
    }

    pub fn set_default_sender(
        accounts: &mut [Self],
        store: &crate::outbox::Store,
        selected: Option<&str>,
    ) -> Result<()> {
        let tx = store.0.unchecked_transaction()?;
        for account in accounts.iter() {
            let primary = selected == Some(account.id.as_str());
            if tx.execute(
                "UPDATE profiles SET config=json_set(config,'$.primary',json(?1)) WHERE id=?2",
                rusqlite::params![if primary { "true" } else { "false" }, account.id],
            )? != 1
            {
                return Err(Error::Conflict);
            }
        }
        tx.commit()?;
        for account in accounts {
            account.primary = selected == Some(account.id.as_str());
        }
        Ok(())
    }

    pub fn move_up(
        accounts: &mut [Self],
        store: &crate::outbox::Store,
        index: usize,
    ) -> Result<()> {
        if index == 0 || index >= accounts.len() {
            return Err(Error::Invalid);
        }
        let mut ordered: Vec<_> = accounts.iter().collect();
        ordered.swap(index - 1, index);
        let tx = store.0.unchecked_transaction()?;
        for (position, account) in (0_i32..).zip(ordered) {
            if tx.execute(
                "UPDATE profiles SET config=json_set(config,'$.position',?1) WHERE id=?2",
                rusqlite::params![position, account.id],
            )? != 1
            {
                return Err(Error::Conflict);
            }
        }
        tx.commit()?;
        accounts.swap(index - 1, index);
        for (position, account) in (0_i32..).zip(accounts) {
            account.position = position;
        }
        Ok(())
    }

    pub fn update(&self, store: &crate::outbox::Store) -> Result<()> {
        let json = serde_json::to_string(self).map_err(|_| Error::Storage)?;
        if store.0.execute(
            "UPDATE profiles SET config=?1 WHERE id=?2",
            rusqlite::params![json, self.id],
        )? != 1
        {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    pub fn save_sent(
        &self,
        store: &crate::outbox::Store,
        password: &str,
        wire: &[u8],
    ) -> Result<()> {
        if self.auto_sent || self.pop {
            return Ok(());
        }
        // Folder roles already contain wire names. Only the wizard field needs encoding.
        let folder = match store.role(&self.id, "sent") {
            Ok(name) => name,
            Err(Error::Rejected) => crate::sync::encode_folder(&self.sent),
            Err(error) => return Err(error),
        };
        let mut session = self.incoming.imap(&self.id, password)?;
        session
            .append(&folder, wire)
            .flag(imap::types::Flag::Seen)
            .finish()
            .map_err(|error| match error {
                imap::Error::No(_) | imap::Error::Bad(_) => Error::Rejected,
                _ => Error::Conflict,
            })?;
        Ok(())
    }

    pub fn sender(&self) -> String {
        match self.email.parse() {
            Ok(address) if !self.display.is_empty() => {
                lettre::message::Mailbox::new(Some(self.display.clone()), address).to_string()
            }
            _ => self.email.clone(),
        }
    }

    pub fn save(
        &mut self,
        store: &crate::outbox::Store,
        remember: Option<&crate::platform::vault::Passwords>,
    ) -> Result<()> {
        let old = self.vault.take();
        if let Some(passwords) = remember {
            let key = uuid::Uuid::new_v4().to_string();
            if !crate::platform::vault::save(&key, passwords) {
                self.vault = old;
                return Err(Error::Vault);
            }
            self.vault = Some(key);
        }
        let save = || -> Result<bool> {
            let tx = store.0.unchecked_transaction()?;
            let mut profile = self.clone();
            if !profile.primary {
                profile.primary =
                    tx.query_row("SELECT NOT EXISTS(SELECT 1 FROM profiles)", [], |row| {
                        row.get(0)
                    })?;
            }
            if profile.primary {
                tx.execute("UPDATE profiles SET config=json_set(config,'$.primary',json('false')) WHERE id!=?1",[&self.id])?;
            }
            let json = serde_json::to_string(&profile).map_err(|_| Error::Storage)?;
            tx.execute("INSERT INTO profiles VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET config=excluded.config",rusqlite::params![self.id,json])?;
            crate::storage::complete_onboarding(&tx)?;
            tx.commit()?;
            Ok(profile.primary)
        };
        let Ok(primary) = save() else {
            if let Some(key) = self.vault.take() {
                crate::platform::vault::remove(&key);
            }
            self.vault = old;
            return Err(Error::Storage);
        };
        self.primary = primary;
        if let Some(key) = old {
            crate::platform::vault::remove(&key);
        }
        Ok(())
    }

    pub fn load(store: &crate::outbox::Store) -> Result<Vec<Self>> {
        let mut stmt = store
            .0
            .prepare("SELECT config FROM profiles ORDER BY coalesce(json_extract(config,'$.position'),0),rowid")?;
        stmt.query_map([], |r| r.get::<_, String>(0))?
            .map(|value| serde_json::from_str(&value?).map_err(|_| Error::Storage))
            .collect()
    }

    pub fn preset(email: &str) -> Self {
        let preset = MailPreset::for_email(email);
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            email: email.into(),
            label: preset.domain,
            color: None,
            incoming: preset.incoming,
            outgoing: preset.outgoing,
            can_send: false,
            size: None,
            signature: String::new(),
            vault: None,
            days: 90,
            sent: "Sent".into(),
            auto_sent: preset.auto_sent,
            undo: 0,
            pop: false,
            paused: false,
            primary: false,
            interval: 0,
            notify: true,
            preview: false,
            display: String::new(),
            sign_new: true,
            sign_reply: true,
            position: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, Write};
    use std::net::TcpListener;
    use std::time::Duration;

    #[test]
    fn preset_domain_label_shows_full_address() {
        let accounts = [Account::preset("reader@example.org")];
        assert_eq!(accounts[0].short_name(&accounts), "reader@example.org");
        assert_eq!(accounts[0].sender_label(), "reader@example.org");
        let mut named = Account::preset("reader@example.org");
        named.label = "Work".into();
        let accounts = [named];
        assert_eq!(accounts[0].short_name(&accounts), "Work");
    }

    #[test]
    fn connections_share_two_slots_per_account_until_the_last_socket_owner_drops() {
        use std::sync::mpsc;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut profile = Account::preset("same@example.org");
        profile.incoming =
            Endpoint::new("127.0.0.1", listener.local_addr().unwrap().port(), "user");
        profile.incoming.proxy.clear();
        let dir = tempfile::tempdir().unwrap();
        let db = crate::outbox::Store::open(dir.path()).unwrap();
        profile.save(&db, None).unwrap();
        let reloaded = Account::load(&db).unwrap().remove(0);
        let mut invalid = profile.incoming.clone();
        invalid.host.clear();
        for _ in 0..2 {
            assert!(invalid.connect(&profile.id).is_err());
        }
        let first = profile.incoming.connect(&profile.id).unwrap();
        let idle = first.clone();
        drop(first);
        let second = profile.incoming.connect(&profile.id).unwrap();
        let (tx, rx) = mpsc::channel();
        let (started, ready) = mpsc::channel();
        let third = std::thread::spawn(move || {
            started.send(()).unwrap();
            let socket = reloaded.incoming.connect(&reloaded.id).unwrap();
            tx.send(socket).unwrap();
        });
        ready.recv_timeout(Duration::from_secs(3)).unwrap();
        let mut other = Account::preset(&profile.email);
        other.incoming = profile.incoming.clone();
        let independent = other.incoming.connect(&other.id).unwrap();
        assert!(matches!(
            rx.recv_timeout(Duration::from_millis(250)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        drop(idle);
        let resumed = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        third.join().unwrap();
        drop((second, independent, resumed));
    }

    #[test]
    fn imap_requires_the_matching_tag_and_an_empty_upgrade_buffer() {
        for response in [
            "P2 NO rejected\r\n",
            "P3 OK invalid\r\n",
            "P2 OK begin\r\n* OK extra\r\n",
        ] {
            let server = TcpListener::bind("127.0.0.1:0").unwrap();
            let socket = TcpStream::connect(server.local_addr().unwrap()).unwrap();
            let join = std::thread::spawn(move || {
                let (client, _) = server.accept().unwrap();
                let mut read = BufReader::new(client);
                read.get_mut().write_all(b"* OK ready\r\n").unwrap();
                for (command, reply) in [
                    (
                        "P1 CAPABILITY\r\n",
                        "* CAPABILITY IMAP4rev1 STARTTLS\r\nP1 OK done\r\n",
                    ),
                    ("P2 STARTTLS\r\n", response),
                ] {
                    let mut request = String::new();
                    read.read_line(&mut request).unwrap();
                    assert_eq!(request, command);
                    read.get_mut().write_all(reply.as_bytes()).unwrap();
                }
            });
            assert!(matches!(upgrade(socket.into()), Err(Error::Tls)));
            join.join().unwrap();
        }
    }

    #[test]
    fn smtp_does_not_authenticate_when_starttls_is_unavailable() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = Endpoint {
            starttls: true,
            proxy: String::new(),
            ..Endpoint::new(
                "127.0.0.1",
                server.local_addr().unwrap().port(),
                "test@example.org",
            )
        };
        let join = std::thread::spawn(move || {
            let (mut client, _) = server.accept().unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            client.write_all(b"220 ready\r\n").unwrap();
            let mut read = BufReader::new(client);
            let mut request = String::new();
            read.read_line(&mut request).unwrap();
            assert!(request.starts_with("EHLO "));
            read.get_mut()
                .write_all(b"250-local\r\n250 AUTH PLAIN LOGIN\r\n")
                .unwrap();
            assert_eq!(read.read_line(&mut request).unwrap(), 0);
        });
        assert!(matches!(
            endpoint.smtp(&endpoint.port.to_string(), "synthetic"),
            Err(Error::Tls)
        ));
        join.join().unwrap();
    }

    #[test]
    fn proxy_rejection_is_preserved_after_cancel() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let endpoint = Endpoint {
            proxy: format!("http://{addr}"),
            ..Endpoint::new("imap.example", 993, "user")
        };
        let peer = std::thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut stream = BufReader::new(socket);
            let mut line = String::new();
            while stream.read_line(&mut line).unwrap() != 0 && line != "\r\n" {
                line.clear();
            }
            stream
                .get_mut()
                .write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n")
                .unwrap();
        });
        let cancel = SocketCancel::default();
        let account = format!("proxy-rejection-{addr}");
        let result = endpoint.connect_cancelable(&account, Some(&cancel));
        cancel.cancel();
        assert_eq!(result.err(), Some(Error::Proxy));
        assert_eq!(cancel.classify(Error::Proxy), Error::Proxy);
        peer.join().unwrap();
    }

    #[test]
    fn cancelling_http_connect_releases_the_account_slot() {
        cancel_during_proxy_handshake(
            "http",
            b"CONNECT imap.example:993 HTTP/1.1\r\nHost: imap.example:993\r\n\r\n",
        );
    }

    #[test]
    fn cancelling_socks5_greeting_releases_the_account_slot() {
        cancel_during_proxy_handshake("socks5", &[5, 1, 0]);
    }

    fn cancel_during_proxy_handshake(protocol: &str, request: &[u8]) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let endpoint = Endpoint {
            proxy: format!("{protocol}://{address}"),
            ..Endpoint::new("imap.example", 993, "user")
        };
        let account = format!("proxy-cancel-{address}");
        let _sync = ConnectionSlot::acquire(&account, None).unwrap();
        let cancel = SocketCancel::default();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let result = endpoint.connect_cancelable(&account, Some(&cancel));
                tx.send(result.err()).unwrap();
            });

            // Wait for the request so cancellation happens while the proxy owes a reply.
            let (mut peer, _) = listener.accept().unwrap();
            peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut bytes = vec![0; request.len()];
            peer.read_exact(&mut bytes).unwrap();
            assert_eq!(bytes, request);
            cancel.cancel();
            let outcome = rx.recv_timeout(Duration::from_secs(2));
            drop(peer);
            assert_eq!(outcome.unwrap(), Some(Error::Canceled));
            let active = CONNECTIONS.lock().unwrap().get(&account).copied();
            assert_eq!(active, Some(1));
        });
    }

    #[test]
    fn socket_cancel_wakes_slot_waiters_stops_active_socket_and_releases_slot() {
        use std::sync::mpsc;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = Endpoint {
            proxy: String::new(),
            ..Endpoint::new("127.0.0.1", listener.local_addr().unwrap().port(), "user")
        };
        let account = format!("cancel-test-{}", endpoint.port);
        let first = endpoint.connect(&account).unwrap();
        let second = endpoint.connect(&account).unwrap();

        // A third waiter blocked on ConnectionSlot must wake immediately on cancel without holding a slot.
        let cancel = SocketCancel::default();
        let waiter_cancel = cancel.clone();
        let waiter_endpoint = endpoint.clone();
        let waiter_account = account.clone();
        let (started_tx, started_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let waiter = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            let result = waiter_endpoint.connect_cancelable(&waiter_account, Some(&waiter_cancel));
            let _ = done_tx.send(result.err());
        });
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        cancel.cancel();
        assert_eq!(
            done_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            Some(Error::Canceled)
        );
        waiter.join().unwrap();

        // Cancellation shuts down the stream; the last socket owner returns the slot.
        let (_peer, _) = listener.accept().unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let live_cancel = SocketCancel::default();
        live_cancel.attach(&second).unwrap();
        live_cancel.cancel();
        let mut buf = [0u8; 8];
        assert_eq!(peer.read(&mut buf).unwrap(), 0);
        drop((first, second));
        assert!(!CONNECTIONS.lock().unwrap().contains_key(&account));
    }
}
#[cfg(test)]
pub(crate) mod loopback;
