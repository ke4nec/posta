use mail_parser::{MessageParser, MimeHeaders};
use rustls::{ServerConfig, ServerConnection, StreamOwned, pki_types::PrivatePkcs8KeyDer};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub struct StoredMessage {
    pub uid: u32,
    pub flags: Vec<String>,
    pub internal_date: String,
    pub raw: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct ImapMailbox {
    pub name: String,
    pub attributes: Vec<String>,
    pub uid_validity: u32,
    pub next_uid: u32,
    pub messages: Vec<StoredMessage>,
}

impl ImapMailbox {
    fn new(name: &str, attributes: &[&str], uid_validity: u32) -> Self {
        Self {
            name: name.to_owned(),
            attributes: attributes.iter().map(|s| (*s).to_owned()).collect(),
            uid_validity,
            next_uid: 1,
            messages: Vec::new(),
        }
    }

    pub fn append(&mut self, raw: Vec<u8>, flags: Vec<String>) -> u32 {
        let uid = self.next_uid;
        self.next_uid += 1;
        self.messages.push(StoredMessage {
            uid,
            flags,
            internal_date: "24-Dec-2026 10:00:00 +0000".to_owned(),
            raw,
        });
        uid
    }
}

#[derive(Clone, Debug)]
pub struct PopMessage {
    pub uidl: String,
    pub raw: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct SubmittedMail {
    pub auth_user: String,
    pub mail_from: String,
    pub rcpt_to: Vec<String>,
    pub raw: Vec<u8>,
}

impl SubmittedMail {
    pub fn subject(&self) -> String {
        MessageParser::default()
            .parse(&self.raw)
            .and_then(|m| m.subject().map(str::to_owned))
            .unwrap_or_default()
    }

    pub fn body_text(&self) -> String {
        MessageParser::default()
            .parse(&self.raw)
            .and_then(|m| m.body_text(0).map(|s| s.into_owned()))
            .unwrap_or_default()
    }
}

struct AccountState {
    password: String,
    folders: Vec<ImapMailbox>,
    pop_messages: Vec<PopMessage>,
    pop_uidl_enabled: bool,
}

impl AccountState {
    fn new(password: &str) -> Self {
        Self {
            password: password.to_owned(),
            folders: vec![
                ImapMailbox::new("INBOX", &[], 1),
                ImapMailbox::new("Sent", &["\\Sent"], 2),
                ImapMailbox::new("Archive", &["\\Archive"], 3),
                ImapMailbox::new("Trash", &["\\Trash"], 4),
                ImapMailbox::new("Junk", &["\\Junk"], 5),
            ],
            pop_messages: Vec::new(),
            pop_uidl_enabled: true,
        }
    }

    fn folder(&self, name: &str) -> Option<&ImapMailbox> {
        self.folders.iter().find(|f| {
            f.name == name
                || (f.name.eq_ignore_ascii_case("INBOX") && name.eq_ignore_ascii_case("INBOX"))
        })
    }

    fn folder_mut(&mut self, name: &str) -> Option<&mut ImapMailbox> {
        self.folders.iter_mut().find(|f| {
            f.name == name
                || (f.name.eq_ignore_ascii_case("INBOX") && name.eq_ignore_ascii_case("INBOX"))
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmtpTransport {
    ImplicitTls,
    StartTls,
    /// 连接从未升级到 TLS。
    Plain,
}

/// SMTP 服务端观察到的协议事件，供用例断言重试次数、信封范围与凭据是否经加密通道发送。
#[derive(Clone, Debug)]
pub enum SmtpEvent {
    /// 服务端收到 `AUTH`。`user` 是 PLAIN / LOGIN 解码出的登录名；
    /// 明文连接上只记录机制名，因为这种连接本不应携带凭据。
    Auth {
        user: String,
        transport: SmtpTransport,
    },
    /// 一次 `RCPT TO` 及其应答码。
    Rcpt { address: String, code: u16 },
    /// 一次被接受的 `DATA` 提交及其信封收件人。
    Data { rcpt_to: Vec<String> },
}

#[derive(Default)]
struct ClusterState {
    accounts: HashMap<String, AccountState>,
    rcpt_overrides: HashMap<String, u16>,
    submitted: Vec<SubmittedMail>,
    max_message_size: usize,
    smtp_events: Vec<SmtpEvent>,
    /// 已认证的 IMAP 连接，按登录名归类，供授权码轮换时断开。
    sessions: HashMap<String, Vec<TcpStream>>,
}

/// 进程内多线程 TLS 邮件测试服务集群（供独立 `posta.exe` 子进程通过本地回环网络访问）。
pub struct MailCluster {
    state: Arc<Mutex<ClusterState>>,
    revision: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    ca_der_path: PathBuf,
    pub imap_port: u16,
    pub pop_port: u16,
    pub smtp_port: u16,
    pub smtp_starttls_port: u16,
    pub smtp_plain_port: u16,
    workers: Vec<JoinHandle<()>>,
}

impl MailCluster {
    pub fn start(temp_dir: &Path) -> Self {
        let cert = rcgen::generate_simple_self_signed(vec![
            "localhost".to_owned(),
            "127.0.0.1".to_owned(),
        ])
        .expect("generate self-signed certificate");
        let ca_der_path = temp_dir.join("e2e-root-ca.der");
        std::fs::write(&ca_der_path, cert.cert.der().as_ref()).expect("write root CA DER");

        let key = PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der());
        #[allow(deprecated)]
        let tls_config = Arc::new(
            ServerConfig::builder_with_provider(rustls::crypto::ring::default_provider().into())
                .with_safe_default_protocol_versions()
                .expect("TLS protocol versions")
                .with_no_client_auth()
                .with_single_cert(vec![cert.cert.der().clone()], key.into())
                .expect("single cert"),
        );

        let state = Arc::new(Mutex::new(ClusterState {
            max_message_size: 10 * 1024 * 1024,
            ..ClusterState::default()
        }));
        let revision = Arc::new(AtomicU64::new(1));
        let stop = Arc::new(AtomicBool::new(false));

        let (imap_listener, imap_port) = bind_loopback();
        let (pop_listener, pop_port) = bind_loopback();
        let (smtp_listener, smtp_port) = bind_loopback();
        let (smtp_starttls_listener, smtp_starttls_port) = bind_loopback();
        let (smtp_plain_listener, smtp_plain_port) = bind_loopback();

        let mut workers = Vec::new();
        {
            let (state, revision, stop, tls) = (
                Arc::clone(&state),
                Arc::clone(&revision),
                Arc::clone(&stop),
                Arc::clone(&tls_config),
            );
            workers.push(thread::spawn(move || {
                accept_loop(imap_listener, stop, move |stream| {
                    if let Ok(tls_stream) = accept_tls(&tls, stream) {
                        handle_imap(tls_stream, &state, &revision);
                    }
                });
            }));
        }
        {
            let (state, stop, tls) = (
                Arc::clone(&state),
                Arc::clone(&stop),
                Arc::clone(&tls_config),
            );
            workers.push(thread::spawn(move || {
                accept_loop(pop_listener, stop, move |stream| {
                    if let Ok(tls_stream) = accept_tls(&tls, stream) {
                        handle_pop(tls_stream, &state);
                    }
                });
            }));
        }
        {
            let (state, stop, tls) = (
                Arc::clone(&state),
                Arc::clone(&stop),
                Arc::clone(&tls_config),
            );
            workers.push(thread::spawn(move || {
                accept_loop(smtp_listener, stop, move |stream| {
                    if let Ok(tls_stream) = accept_tls(&tls, stream) {
                        handle_smtp_tls(
                            BufReader::new(tls_stream),
                            &state,
                            SmtpTransport::ImplicitTls,
                        );
                    }
                });
            }));
        }
        {
            let (state, stop, tls) = (
                Arc::clone(&state),
                Arc::clone(&stop),
                Arc::clone(&tls_config),
            );
            workers.push(thread::spawn(move || {
                accept_loop(smtp_starttls_listener, stop, move |stream| {
                    handle_smtp_starttls(stream, Some(&tls), &state);
                });
            }));
        }
        {
            let (state, stop) = (Arc::clone(&state), Arc::clone(&stop));
            workers.push(thread::spawn(move || {
                accept_loop(smtp_plain_listener, stop, move |stream| {
                    handle_smtp_starttls(stream, None, &state);
                });
            }));
        }

        Self {
            state,
            revision,
            stop,
            ca_der_path,
            imap_port,
            pop_port,
            smtp_port,
            smtp_starttls_port,
            smtp_plain_port,
            workers,
        }
    }

    pub fn ca_der_path(&self) -> &Path {
        &self.ca_der_path
    }

    pub fn add_account(&self, email: &str, password: &str) {
        let mut guard = self.state.lock().unwrap();
        guard
            .accounts
            .insert(email.to_ascii_lowercase(), AccountState::new(password));
    }

    /// 轮换账户密码或授权码。与服务商一致，现有会话随之作废：
    /// 已认证的 IMAP 连接会被断开，客户端必须用新凭据重新登录才会发现变化。
    pub fn set_password(&self, email: &str, password: &str) {
        let mut guard = self.state.lock().unwrap();
        let key = email.to_ascii_lowercase();
        if let Some(account) = guard.accounts.get_mut(&key) {
            account.password = password.to_owned();
        }
        for socket in guard.sessions.remove(&key).unwrap_or_default() {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
    }

    pub fn set_pop_uidl(&self, email: &str, enabled: bool) {
        let mut guard = self.state.lock().unwrap();
        if let Some(account) = guard.accounts.get_mut(&email.to_ascii_lowercase()) {
            account.pop_uidl_enabled = enabled;
        }
    }

    pub fn set_rcpt_status(&self, recipient: &str, status: u16) {
        self.state
            .lock()
            .unwrap()
            .rcpt_overrides
            .insert(recipient.to_ascii_lowercase(), status);
    }

    pub fn deliver_imap(&self, email: &str, folder: &str, raw: impl Into<Vec<u8>>) -> u32 {
        self.deliver_imap_with_flags(email, folder, raw.into(), Vec::new())
    }

    pub fn deliver_imap_with_flags(
        &self,
        email: &str,
        folder: &str,
        raw: Vec<u8>,
        flags: Vec<String>,
    ) -> u32 {
        let mut guard = self.state.lock().unwrap();
        let account = guard
            .accounts
            .get_mut(&email.to_ascii_lowercase())
            .expect("registered test account");
        if account.folder(folder).is_none() {
            let validity = (account.folders.len() as u32) + 10;
            account
                .folders
                .push(ImapMailbox::new(folder, &[], validity));
        }
        let uid = account.folder_mut(folder).unwrap().append(raw, flags);
        self.revision.fetch_add(1, Ordering::Release);
        uid
    }

    pub fn deliver_pop(&self, email: &str, uidl: &str, raw: impl Into<Vec<u8>>) {
        let mut guard = self.state.lock().unwrap();
        let account = guard
            .accounts
            .get_mut(&email.to_ascii_lowercase())
            .expect("registered test account");
        account.pop_messages.push(PopMessage {
            uidl: uidl.to_owned(),
            raw: raw.into(),
        });
    }

    pub fn imap_messages(&self, email: &str, folder: &str) -> Vec<StoredMessage> {
        let guard = self.state.lock().unwrap();
        guard
            .accounts
            .get(&email.to_ascii_lowercase())
            .and_then(|a| a.folder(folder))
            .map(|f| f.messages.clone())
            .unwrap_or_default()
    }

    pub fn submitted_mails(&self) -> Vec<SubmittedMail> {
        self.state.lock().unwrap().submitted.clone()
    }

    pub fn smtp_events(&self) -> Vec<SmtpEvent> {
        self.state.lock().unwrap().smtp_events.clone()
    }

    pub fn wait_for_submission(&self, count: usize, timeout: Duration) -> Vec<SubmittedMail> {
        let start = Instant::now();
        loop {
            let current = self.submitted_mails();
            if current.len() >= count {
                return current;
            }
            assert!(
                start.elapsed() < timeout,
                "timed out waiting for {count} SMTP submission(s); got {}",
                current.len()
            );
            thread::sleep(Duration::from_millis(25));
        }
    }
}

impl Drop for MailCluster {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for port in [
            self.imap_port,
            self.pop_port,
            self.smtp_port,
            self.smtp_starttls_port,
            self.smtp_plain_port,
        ] {
            let _ = TcpStream::connect(("127.0.0.1", port));
        }
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

fn bind_loopback() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    listener
        .set_nonblocking(true)
        .expect("set listener nonblocking");
    let port = listener.local_addr().unwrap().port();
    (listener, port)
}

fn accept_loop(
    listener: TcpListener,
    stop: Arc<AtomicBool>,
    handler: impl Fn(TcpStream) + Send + Sync + 'static,
) {
    let handler = Arc::new(handler);
    while !stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));
                let handler = Arc::clone(&handler);
                thread::spawn(move || handler(stream));
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(15));
            }
            Err(_) => break,
        }
    }
}

fn accept_tls(
    config: &Arc<ServerConfig>,
    mut socket: TcpStream,
) -> std::io::Result<StreamOwned<ServerConnection, TcpStream>> {
    let mut conn = ServerConnection::new(Arc::clone(config)).map_err(std::io::Error::other)?;
    conn.complete_io(&mut socket)?;
    Ok(StreamOwned::new(conn, socket))
}

fn decode_plain_sasl(encoded: &str) -> Option<(String, String)> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let bytes = STANDARD.decode(encoded.trim()).ok()?;
    let parts: Vec<&[u8]> = bytes.split(|&b| b == 0).collect();
    if parts.len() < 3 {
        return None;
    }
    let user = std::str::from_utf8(parts[1]).ok()?.to_owned();
    let pass = std::str::from_utf8(parts[2]).ok()?.to_owned();
    Some((user, pass))
}

fn verify_credentials(state: &Arc<Mutex<ClusterState>>, user: &str, pass: &str) -> bool {
    let guard = state.lock().unwrap();
    guard
        .accounts
        .get(&user.to_ascii_lowercase())
        .is_some_and(|acc| acc.password == pass)
}

fn unquote_imap(token: &str) -> String {
    let trimmed = token.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        trimmed[1..trimmed.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
    } else {
        trimmed.to_owned()
    }
}

fn escape_imap(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn split_imap_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut escaped = false;
    for ch in s.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if in_quotes {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_quotes = false;
            } else {
                current.push(ch);
            }
        } else if ch == '"' {
            in_quotes = true;
        } else if ch.is_ascii_whitespace() {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

fn header_slice(raw: &[u8]) -> &[u8] {
    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
        &raw[..pos + 4]
    } else if let Some(pos) = raw.windows(2).position(|w| w == b"\n\n") {
        &raw[..pos + 2]
    } else {
        raw
    }
}

/// RFC 2231 编码：BODYSTRUCTURE 的引号串只能含 ASCII，中文文件名必须以 `UTF-8''%XX` 形式传输。
fn rfc2231(value: &str) -> String {
    let mut out = String::from("UTF-8''");
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn build_bodystructure(raw: &[u8]) -> String {
    let Some(parsed) = MessageParser::default().parse(raw) else {
        let lines = raw.iter().filter(|&&b| b == b'\n').count().max(1);
        return format!(
            "(\"TEXT\" \"PLAIN\" (\"CHARSET\" \"UTF-8\") NIL NIL \"8BIT\" {} {} NIL NIL NIL NIL)",
            raw.len(),
            lines
        );
    };

    let attachments: Vec<_> = parsed
        .attachments()
        .map(|part| {
            let name = part.attachment_name().unwrap_or("attachment.bin");
            let encoded = rfc2231(name);
            let len = part.contents().len();
            format!(
                "(\"APPLICATION\" \"OCTET-STREAM\" (\"NAME*\" \"{encoded}\") NIL NIL \"BASE64\" {len} NIL (\"ATTACHMENT\" (\"FILENAME*\" \"{encoded}\")) NIL NIL)"
            )
        })
        .collect();

    let text_body = parsed.body_text(0).unwrap_or_default();
    let html_body = parsed.body_html(0);
    let text_bytes = text_body.as_bytes();
    let text_lines = text_bytes.iter().filter(|&&b| b == b'\n').count().max(1);
    let text_part = format!(
        "(\"TEXT\" \"PLAIN\" (\"CHARSET\" \"UTF-8\") NIL NIL \"8BIT\" {} {} NIL NIL NIL NIL)",
        text_bytes.len(),
        text_lines
    );

    let content_part = if let Some(html) = html_body {
        let html_bytes = html.as_bytes();
        let html_lines = html_bytes.iter().filter(|&&b| b == b'\n').count().max(1);
        let html_part = format!(
            "(\"TEXT\" \"HTML\" (\"CHARSET\" \"UTF-8\") NIL NIL \"8BIT\" {} {} NIL NIL NIL NIL)",
            html_bytes.len(),
            html_lines
        );
        format!("({text_part}{html_part} \"ALTERNATIVE\" (\"BOUNDARY\" \"alt\") NIL NIL NIL)")
    } else {
        text_part
    };

    if attachments.is_empty() {
        content_part
    } else {
        format!(
            "({content_part}{} \"MIXED\" (\"BOUNDARY\" \"mix\") NIL NIL NIL)",
            attachments.join("")
        )
    }
}

fn matches_number_set(set: &str, value: u32, max_value: u32) -> bool {
    for part in set.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let resolve = |tok: &str| -> Option<u32> {
            if tok == "*" {
                Some(max_value)
            } else {
                tok.parse::<u32>().ok()
            }
        };
        if let Some((a, b)) = part.split_once(':') {
            if let (Some(x), Some(y)) = (resolve(a), resolve(b)) {
                let (lo, hi) = if x <= y { (x, y) } else { (y, x) };
                if (lo..=hi).contains(&value) {
                    return true;
                }
            }
        } else if resolve(part) == Some(value) {
            return true;
        }
    }
    false
}

fn send_bytes<S: Read + Write>(reader: &mut BufReader<S>, bytes: &[u8]) -> bool {
    reader.get_mut().write_all(bytes).is_ok() && reader.get_mut().flush().is_ok()
}

fn handle_imap(
    stream: StreamOwned<ServerConnection, TcpStream>,
    state: &Arc<Mutex<ClusterState>>,
    revision: &Arc<AtomicU64>,
) {
    let mut reader = BufReader::new(stream);
    if reader
        .get_mut()
        .write_all(b"* OK Posta E2E IMAP4rev1 Ready\r\n")
        .is_err()
        || reader.get_mut().flush().is_err()
    {
        return;
    }

    let mut authed_user: Option<String> = None;
    let mut selected_folder: Option<(String, bool)> = None;

    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            continue;
        }
        let Some((tag, rest)) = trimmed.split_once(' ') else {
            continue;
        };
        let rest = rest.trim();
        let (cmd, args_raw) = match rest.split_once(' ') {
            Some((c, a)) => (c.to_ascii_uppercase(), a.trim()),
            None => (rest.to_ascii_uppercase(), ""),
        };

        match cmd.as_str() {
            "CAPABILITY" => {
                let reply = format!(
                    "* CAPABILITY IMAP4rev1 AUTH=PLAIN ID IDLE UIDPLUS MOVE SPECIAL-USE\r\n{tag} OK CAPABILITY completed\r\n"
                );
                if !send_bytes(&mut reader, reply.as_bytes()) {
                    break;
                }
            }
            "ID" => {
                let reply = format!(
                    "* ID (\"name\" \"PostaE2E\" \"version\" \"1.0\")\r\n{tag} OK ID completed\r\n"
                );
                if !send_bytes(&mut reader, reply.as_bytes()) {
                    break;
                }
            }
            "NOOP" => {
                if !send_bytes(
                    &mut reader,
                    format!("{tag} OK NOOP completed\r\n").as_bytes(),
                ) {
                    break;
                }
            }
            "LOGOUT" => {
                let _ = send_bytes(
                    &mut reader,
                    format!("* BYE Logging out\r\n{tag} OK LOGOUT completed\r\n").as_bytes(),
                );
                break;
            }
            "AUTHENTICATE" => {
                let parts: Vec<&str> = args_raw.split_ascii_whitespace().collect();
                if parts
                    .first()
                    .copied()
                    .unwrap_or("")
                    .eq_ignore_ascii_case("PLAIN")
                {
                    let token = if let Some(inline) = parts.get(1) {
                        (*inline).to_owned()
                    } else {
                        if !send_bytes(&mut reader, b"+\r\n") {
                            break;
                        }
                        let mut sasl_line = String::new();
                        if reader.read_line(&mut sasl_line).unwrap_or(0) == 0 {
                            break;
                        }
                        sasl_line
                    };
                    if let Some((user, pass)) = decode_plain_sasl(&token)
                        && verify_credentials(state, &user, &pass)
                    {
                        authed_user = Some(user.to_ascii_lowercase());
                        if let Ok(socket) = reader.get_ref().get_ref().try_clone() {
                            state
                                .lock()
                                .unwrap()
                                .sessions
                                .entry(user.to_ascii_lowercase())
                                .or_default()
                                .push(socket);
                        }
                        if !send_bytes(&mut reader, format!("{tag} OK Logged in\r\n").as_bytes()) {
                            break;
                        }
                    } else if !send_bytes(
                        &mut reader,
                        format!("{tag} NO [AUTHENTICATIONFAILED] Invalid credentials\r\n")
                            .as_bytes(),
                    ) {
                        break;
                    }
                } else if !send_bytes(
                    &mut reader,
                    format!("{tag} NO Unsupported mechanism\r\n").as_bytes(),
                ) {
                    break;
                }
            }
            "LOGIN" => {
                let parts = split_imap_args(args_raw);
                if parts.len() == 2 && verify_credentials(state, &parts[0], &parts[1]) {
                    authed_user = Some(parts[0].to_ascii_lowercase());
                    if let Ok(socket) = reader.get_ref().get_ref().try_clone() {
                        state
                            .lock()
                            .unwrap()
                            .sessions
                            .entry(parts[0].to_ascii_lowercase())
                            .or_default()
                            .push(socket);
                    }
                    if !send_bytes(&mut reader, format!("{tag} OK Logged in\r\n").as_bytes()) {
                        break;
                    }
                } else if !send_bytes(
                    &mut reader,
                    format!("{tag} NO [AUTHENTICATIONFAILED] Invalid credentials\r\n").as_bytes(),
                ) {
                    break;
                }
            }
            _ if authed_user.is_none() => {
                if !send_bytes(
                    &mut reader,
                    format!("{tag} NO Authenticate first\r\n").as_bytes(),
                ) {
                    break;
                }
            }
            "LIST" => {
                let user = authed_user.as_deref().unwrap();
                let folders = {
                    let guard = state.lock().unwrap();
                    guard
                        .accounts
                        .get(user)
                        .map(|a| a.folders.clone())
                        .unwrap_or_default()
                };
                let mut out = String::new();
                for f in folders {
                    let attrs = f.attributes.join(" ");
                    out.push_str(&format!(
                        "* LIST ({attrs}) \"/\" \"{}\"\r\n",
                        escape_imap(&f.name)
                    ));
                }
                out.push_str(&format!("{tag} OK LIST completed\r\n"));
                if !send_bytes(&mut reader, out.as_bytes()) {
                    break;
                }
            }
            "SELECT" | "EXAMINE" => {
                let read_only = cmd == "EXAMINE";
                let folder_name = unquote_imap(args_raw);
                let user = authed_user.as_deref().unwrap();
                let info = {
                    let guard = state.lock().unwrap();
                    guard
                        .accounts
                        .get(user)
                        .and_then(|a| a.folder(&folder_name))
                        .map(|f| (f.name.clone(), f.messages.len(), f.uid_validity, f.next_uid))
                };
                if let Some((canonical, exists, validity, next_uid)) = info {
                    selected_folder = Some((canonical, read_only));
                    let mode = if read_only { "READ-ONLY" } else { "READ-WRITE" };
                    let reply = format!(
                        "* FLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft)\r\n\
                         * {exists} EXISTS\r\n\
                         * 0 RECENT\r\n\
                         * OK [UIDVALIDITY {validity}] UIDs valid\r\n\
                         * OK [UIDNEXT {next_uid}] Predicted next UID\r\n\
                         * OK [PERMANENTFLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft \\*)] Flags permitted\r\n\
                         {tag} OK [{mode}] {cmd} completed\r\n"
                    );
                    if !send_bytes(&mut reader, reply.as_bytes()) {
                        break;
                    }
                } else {
                    selected_folder = None;
                    if !send_bytes(
                        &mut reader,
                        format!("{tag} NO [NONEXISTENT] No such mailbox\r\n").as_bytes(),
                    ) {
                        break;
                    }
                }
            }
            "CLOSE" => {
                if let (Some(user), Some((folder_name, false))) =
                    (authed_user.as_deref(), selected_folder.take())
                {
                    let mut guard = state.lock().unwrap();
                    if let Some(f) = guard
                        .accounts
                        .get_mut(user)
                        .and_then(|a| a.folder_mut(&folder_name))
                    {
                        f.messages.retain(|m| {
                            !m.flags
                                .iter()
                                .any(|fl| fl.eq_ignore_ascii_case("\\Deleted"))
                        });
                    }
                }
                if !send_bytes(
                    &mut reader,
                    format!("{tag} OK CLOSE completed\r\n").as_bytes(),
                ) {
                    break;
                }
            }
            "EXPUNGE" => {
                let mut out = String::new();
                if let (Some(user), Some((folder_name, false))) =
                    (authed_user.as_deref(), selected_folder.as_ref())
                {
                    let mut guard = state.lock().unwrap();
                    if let Some(f) = guard
                        .accounts
                        .get_mut(user)
                        .and_then(|a| a.folder_mut(folder_name))
                    {
                        let mut i = 0;
                        while i < f.messages.len() {
                            if f.messages[i]
                                .flags
                                .iter()
                                .any(|fl| fl.eq_ignore_ascii_case("\\Deleted"))
                            {
                                f.messages.remove(i);
                                out.push_str(&format!("* {} EXPUNGE\r\n", i + 1));
                            } else {
                                i += 1;
                            }
                        }
                    }
                }
                out.push_str(&format!("{tag} OK EXPUNGE completed\r\n"));
                if !send_bytes(&mut reader, out.as_bytes()) {
                    break;
                }
            }
            "APPEND" => {
                // Format: APPEND "<folder>" [(\Flags)] ["date"] {<size>}
                let Some(brace_open) = args_raw.rfind('{') else {
                    if !send_bytes(
                        &mut reader,
                        format!("{tag} BAD Missing literal\r\n").as_bytes(),
                    ) {
                        break;
                    }
                    continue;
                };
                let size_str = args_raw[brace_open + 1..]
                    .trim_end_matches('}')
                    .trim_end_matches('+');
                let Ok(literal_len) = size_str.parse::<usize>() else {
                    if !send_bytes(
                        &mut reader,
                        format!("{tag} BAD Invalid literal size\r\n").as_bytes(),
                    ) {
                        break;
                    }
                    continue;
                };
                let prefix = args_raw[..brace_open].trim();
                let parts = split_imap_args(prefix);
                let Some(folder_name) = parts.first().cloned() else {
                    if !send_bytes(
                        &mut reader,
                        format!("{tag} BAD Missing mailbox\r\n").as_bytes(),
                    ) {
                        break;
                    }
                    continue;
                };
                let mut flags = Vec::new();
                if let Some((op, cl)) = prefix.find('(').zip(prefix.find(')'))
                    && op < cl
                {
                    flags.extend(
                        prefix[op + 1..cl]
                            .split_ascii_whitespace()
                            .map(str::to_owned),
                    );
                }
                if !send_bytes(&mut reader, b"+ Ready for literal data\r\n") {
                    break;
                }
                let mut data = vec![0u8; literal_len];
                if reader.read_exact(&mut data).is_err() {
                    break;
                }
                let mut trailing = String::new();
                let _ = reader.read_line(&mut trailing);

                let user = authed_user.as_deref().unwrap();
                let appended = {
                    let mut guard = state.lock().unwrap();
                    let account = guard.accounts.get_mut(user).unwrap();
                    if account.folder(&folder_name).is_none() {
                        let validity = (account.folders.len() as u32) + 10;
                        account
                            .folders
                            .push(ImapMailbox::new(&folder_name, &[], validity));
                    }
                    let f = account.folder_mut(&folder_name).unwrap();
                    let uid = f.append(data, flags);
                    (f.uid_validity, uid)
                };
                revision.fetch_add(1, Ordering::Release);
                let reply = format!(
                    "{tag} OK [APPENDUID {} {}] APPEND completed\r\n",
                    appended.0, appended.1
                );
                if !send_bytes(&mut reader, reply.as_bytes()) {
                    break;
                }
            }
            "FETCH" => {
                let Some((folder_name, _)) = selected_folder.as_ref() else {
                    if !send_bytes(
                        &mut reader,
                        format!("{tag} NO Select a mailbox first\r\n").as_bytes(),
                    ) {
                        break;
                    }
                    continue;
                };
                let Some((seq_set, items)) = args_raw.split_once(' ') else {
                    if !send_bytes(
                        &mut reader,
                        format!("{tag} BAD Invalid FETCH\r\n").as_bytes(),
                    ) {
                        break;
                    }
                    continue;
                };
                let user = authed_user.as_deref().unwrap();
                let messages = {
                    let guard = state.lock().unwrap();
                    guard
                        .accounts
                        .get(user)
                        .and_then(|a| a.folder(folder_name))
                        .map(|f| f.messages.clone())
                        .unwrap_or_default()
                };
                let max_seq = messages.len() as u32;
                let mut payload = Vec::new();
                for (idx, msg) in messages.iter().enumerate() {
                    let seq = (idx + 1) as u32;
                    if max_seq > 0 && matches_number_set(seq_set, seq, max_seq) {
                        write_fetch_item(&mut payload, seq, msg, items);
                    }
                }
                payload.extend_from_slice(format!("{tag} OK FETCH completed\r\n").as_bytes());
                if !send_bytes(&mut reader, &payload) {
                    break;
                }
            }
            "UID" => {
                let Some((folder_name, read_only)) = selected_folder.clone() else {
                    if !send_bytes(
                        &mut reader,
                        format!("{tag} NO Select a mailbox first\r\n").as_bytes(),
                    ) {
                        break;
                    }
                    continue;
                };
                let Some((sub, sub_args)) = args_raw.split_once(' ') else {
                    if !send_bytes(
                        &mut reader,
                        format!("{tag} BAD Missing UID subcommand\r\n").as_bytes(),
                    ) {
                        break;
                    }
                    continue;
                };
                let sub = sub.to_ascii_uppercase();
                let sub_args = sub_args.trim();
                let user = authed_user.as_deref().unwrap();

                match sub.as_str() {
                    "FETCH" => {
                        let Some((uid_set, items)) = sub_args.split_once(' ') else {
                            if !send_bytes(
                                &mut reader,
                                format!("{tag} BAD Invalid UID FETCH\r\n").as_bytes(),
                            ) {
                                break;
                            }
                            continue;
                        };
                        let messages = {
                            let guard = state.lock().unwrap();
                            guard
                                .accounts
                                .get(user)
                                .and_then(|a| a.folder(&folder_name))
                                .map(|f| f.messages.clone())
                                .unwrap_or_default()
                        };
                        let max_uid = messages.iter().map(|m| m.uid).max().unwrap_or(0);
                        let mut payload = Vec::new();
                        for (idx, msg) in messages.iter().enumerate() {
                            if max_uid > 0 && matches_number_set(uid_set, msg.uid, max_uid) {
                                write_fetch_item(&mut payload, (idx + 1) as u32, msg, items);
                            }
                        }
                        payload.extend_from_slice(
                            format!("{tag} OK UID FETCH completed\r\n").as_bytes(),
                        );
                        if !send_bytes(&mut reader, &payload) {
                            break;
                        }
                    }
                    "SEARCH" => {
                        let messages = {
                            let guard = state.lock().unwrap();
                            guard
                                .accounts
                                .get(user)
                                .and_then(|a| a.folder(&folder_name))
                                .map(|f| f.messages.clone())
                                .unwrap_or_default()
                        };
                        let max_uid = messages.iter().map(|m| m.uid).max().unwrap_or(0);
                        let upper = sub_args.to_ascii_uppercase();
                        let matched: Vec<String> =
                            if let Some(rest_uid) = upper.strip_prefix("UID ") {
                                messages
                                    .iter()
                                    .filter(|m| {
                                        max_uid > 0
                                            && matches_number_set(rest_uid.trim(), m.uid, max_uid)
                                    })
                                    .map(|m| m.uid.to_string())
                                    .collect()
                            } else {
                                // ALL or SINCE <date>
                                messages.iter().map(|m| m.uid.to_string()).collect()
                            };
                        let line = if matched.is_empty() {
                            format!("* SEARCH\r\n{tag} OK UID SEARCH completed\r\n")
                        } else {
                            format!(
                                "* SEARCH {}\r\n{tag} OK UID SEARCH completed\r\n",
                                matched.join(" ")
                            )
                        };
                        if !send_bytes(&mut reader, line.as_bytes()) {
                            break;
                        }
                    }
                    "STORE" => {
                        if read_only {
                            if !send_bytes(
                                &mut reader,
                                format!("{tag} NO Mailbox is read-only\r\n").as_bytes(),
                            ) {
                                break;
                            }
                            continue;
                        }
                        let Some((uid_set, rest_store)) = sub_args.split_once(' ') else {
                            if !send_bytes(
                                &mut reader,
                                format!("{tag} BAD Invalid UID STORE\r\n").as_bytes(),
                            ) {
                                break;
                            }
                            continue;
                        };
                        let rest_store = rest_store.trim();
                        let add = rest_store.starts_with('+');
                        let remove = rest_store.starts_with('-');
                        let flags_to_change: Vec<String> = rest_store
                            .find('(')
                            .zip(rest_store.find(')'))
                            .filter(|(a, b)| a < b)
                            .map(|(a, b)| {
                                rest_store[a + 1..b]
                                    .split_ascii_whitespace()
                                    .map(str::to_owned)
                                    .collect()
                            })
                            .unwrap_or_default();

                        let mut out = String::new();
                        {
                            let mut guard = state.lock().unwrap();
                            if let Some(f) = guard
                                .accounts
                                .get_mut(user)
                                .and_then(|a| a.folder_mut(&folder_name))
                            {
                                let max_uid = f.messages.iter().map(|m| m.uid).max().unwrap_or(0);
                                for (idx, msg) in f.messages.iter_mut().enumerate() {
                                    if max_uid > 0 && matches_number_set(uid_set, msg.uid, max_uid)
                                    {
                                        if add {
                                            for fl in &flags_to_change {
                                                if !msg
                                                    .flags
                                                    .iter()
                                                    .any(|e| e.eq_ignore_ascii_case(fl))
                                                {
                                                    msg.flags.push(fl.clone());
                                                }
                                            }
                                        } else if remove {
                                            msg.flags.retain(|e| {
                                                !flags_to_change
                                                    .iter()
                                                    .any(|fl| e.eq_ignore_ascii_case(fl))
                                            });
                                        } else {
                                            msg.flags.clone_from(&flags_to_change);
                                        }
                                        out.push_str(&format!(
                                            "* {} FETCH (UID {} FLAGS ({}))\r\n",
                                            idx + 1,
                                            msg.uid,
                                            msg.flags.join(" ")
                                        ));
                                    }
                                }
                            }
                        }
                        out.push_str(&format!("{tag} OK UID STORE completed\r\n"));
                        if !send_bytes(&mut reader, out.as_bytes()) {
                            break;
                        }
                    }
                    "MOVE" | "COPY" => {
                        let is_move = sub == "MOVE";
                        if is_move && read_only {
                            if !send_bytes(
                                &mut reader,
                                format!("{tag} NO Mailbox is read-only\r\n").as_bytes(),
                            ) {
                                break;
                            }
                            continue;
                        }
                        let parts = split_imap_args(sub_args);
                        if parts.len() < 2 {
                            if !send_bytes(
                                &mut reader,
                                format!("{tag} BAD Invalid UID {sub}\r\n").as_bytes(),
                            ) {
                                break;
                            }
                            continue;
                        }
                        let uid_set = &parts[0];
                        let dest_name = &parts[1];
                        let mut guard = state.lock().unwrap();
                        let Some(account) = guard.accounts.get_mut(user) else {
                            break;
                        };
                        if account.folder(dest_name).is_none() {
                            drop(guard);
                            if !send_bytes(
                                &mut reader,
                                format!("{tag} NO [TRYCREATE] No such destination\r\n").as_bytes(),
                            ) {
                                break;
                            }
                            continue;
                        }
                        let matched: Vec<(usize, StoredMessage)> = {
                            let src = account.folder(&folder_name).unwrap();
                            let max_uid = src.messages.iter().map(|m| m.uid).max().unwrap_or(0);
                            src.messages
                                .iter()
                                .enumerate()
                                .filter(|(_, m)| {
                                    max_uid > 0 && matches_number_set(uid_set, m.uid, max_uid)
                                })
                                .map(|(i, m)| (i, m.clone()))
                                .collect()
                        };
                        if matched.is_empty() {
                            drop(guard);
                            if !send_bytes(
                                &mut reader,
                                format!("{tag} NO No matching messages\r\n").as_bytes(),
                            ) {
                                break;
                            }
                            continue;
                        }
                        let (dest_validity, first_src_uid, first_dst_uid) = {
                            let dst = account.folder_mut(dest_name).unwrap();
                            let mut first_pair = (0u32, 0u32);
                            for (idx, (_, msg)) in matched.iter().enumerate() {
                                let new_uid = dst.append(msg.raw.clone(), msg.flags.clone());
                                if idx == 0 {
                                    first_pair = (msg.uid, new_uid);
                                }
                            }
                            (dst.uid_validity, first_pair.0, first_pair.1)
                        };
                        let mut out = String::new();
                        if is_move {
                            out.push_str(&format!(
                                "* OK [COPYUID {dest_validity} {first_src_uid} {first_dst_uid}] Moved\r\n"
                            ));
                            let src = account.folder_mut(&folder_name).unwrap();
                            for (removed_count, (orig_idx, _)) in matched.iter().enumerate() {
                                let current_idx = orig_idx - removed_count;
                                src.messages.remove(current_idx);
                                out.push_str(&format!("* {} EXPUNGE\r\n", current_idx + 1));
                            }
                        }
                        drop(guard);
                        revision.fetch_add(1, Ordering::Release);
                        out.push_str(&format!(
                            "{tag} OK [COPYUID {dest_validity} {first_src_uid} {first_dst_uid}] UID {sub} completed\r\n"
                        ));
                        if !send_bytes(&mut reader, out.as_bytes()) {
                            break;
                        }
                    }
                    "EXPUNGE" => {
                        let mut out = String::new();
                        if !read_only {
                            let mut guard = state.lock().unwrap();
                            if let Some(f) = guard
                                .accounts
                                .get_mut(user)
                                .and_then(|a| a.folder_mut(&folder_name))
                            {
                                let max_uid = f.messages.iter().map(|m| m.uid).max().unwrap_or(0);
                                let mut i = 0;
                                while i < f.messages.len() {
                                    let is_target = max_uid > 0
                                        && matches_number_set(sub_args, f.messages[i].uid, max_uid);
                                    let is_deleted = f.messages[i]
                                        .flags
                                        .iter()
                                        .any(|fl| fl.eq_ignore_ascii_case("\\Deleted"));
                                    if is_target && is_deleted {
                                        f.messages.remove(i);
                                        out.push_str(&format!("* {} EXPUNGE\r\n", i + 1));
                                    } else {
                                        i += 1;
                                    }
                                }
                            }
                        }
                        out.push_str(&format!("{tag} OK UID EXPUNGE completed\r\n"));
                        if !send_bytes(&mut reader, out.as_bytes()) {
                            break;
                        }
                    }
                    _ => {
                        if !send_bytes(
                            &mut reader,
                            format!("{tag} BAD Unknown UID command\r\n").as_bytes(),
                        ) {
                            break;
                        }
                    }
                }
            }
            "IDLE" => {
                if !send_bytes(&mut reader, b"+ idling\r\n") {
                    break;
                }
                let mut seen_rev = revision.load(Ordering::Acquire);
                let _ = reader
                    .get_mut()
                    .sock
                    .set_read_timeout(Some(Duration::from_millis(80)));
                let mut closed = false;
                loop {
                    let current_rev = revision.load(Ordering::Acquire);
                    if current_rev != seen_rev {
                        seen_rev = current_rev;
                        if let (Some(user), Some((folder_name, _))) =
                            (authed_user.as_deref(), selected_folder.as_ref())
                        {
                            let exists = {
                                let guard = state.lock().unwrap();
                                guard
                                    .accounts
                                    .get(user)
                                    .and_then(|a| a.folder(folder_name))
                                    .map_or(0, |f| f.messages.len())
                            };
                            let notify = format!("* {exists} EXISTS\r\n");
                            if reader.get_mut().write_all(notify.as_bytes()).is_err()
                                || reader.get_mut().flush().is_err()
                            {
                                closed = true;
                                break;
                            }
                        }
                    }
                    let mut idle_line = String::new();
                    match reader.read_line(&mut idle_line) {
                        Ok(0) => {
                            closed = true;
                            break;
                        }
                        Ok(_) => {
                            if idle_line.trim().eq_ignore_ascii_case("DONE") {
                                break;
                            }
                        }
                        Err(err)
                            if matches!(
                                err.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) => {}
                        Err(_) => {
                            closed = true;
                            break;
                        }
                    }
                }
                let _ = reader
                    .get_mut()
                    .sock
                    .set_read_timeout(Some(Duration::from_secs(15)));
                if closed
                    || !send_bytes(
                        &mut reader,
                        format!("{tag} OK IDLE terminated\r\n").as_bytes(),
                    )
                {
                    break;
                }
            }
            _ => {
                if !send_bytes(
                    &mut reader,
                    format!("{tag} BAD Unsupported command {cmd}\r\n").as_bytes(),
                ) {
                    break;
                }
            }
        }
    }
}

fn write_fetch_item(out: &mut Vec<u8>, seq: u32, msg: &StoredMessage, items: &str) {
    let upper = items.to_ascii_uppercase();
    let mut parts: Vec<Vec<u8>> = Vec::new();
    parts.push(format!("UID {}", msg.uid).into_bytes());

    if upper.contains("FLAGS") {
        parts.push(format!("FLAGS ({})", msg.flags.join(" ")).into_bytes());
    }
    if upper.contains("INTERNALDATE") {
        parts.push(format!("INTERNALDATE \"{}\"", msg.internal_date).into_bytes());
    }
    if upper.contains("RFC822.SIZE") {
        parts.push(format!("RFC822.SIZE {}", msg.raw.len()).into_bytes());
    }
    if upper.contains("BODYSTRUCTURE") {
        parts.push(format!("BODYSTRUCTURE {}", build_bodystructure(&msg.raw)).into_bytes());
    }
    if upper.contains("BODY.PEEK[HEADER]") || upper.contains("BODY[HEADER]") {
        let hdr = header_slice(&msg.raw);
        let mut entry = format!("BODY[HEADER] {{{}}}\r\n", hdr.len()).into_bytes();
        entry.extend_from_slice(hdr);
        parts.push(entry);
    } else if upper.contains("BODY.PEEK[]") || upper.contains("BODY[]") {
        let mut entry = format!("BODY[] {{{}}}\r\n", msg.raw.len()).into_bytes();
        entry.extend_from_slice(&msg.raw);
        parts.push(entry);
    }

    out.extend_from_slice(format!("* {seq} FETCH (").as_bytes());
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            out.push(b' ');
        }
        out.extend_from_slice(part);
    }
    out.extend_from_slice(b")\r\n");
}

fn handle_pop(stream: StreamOwned<ServerConnection, TcpStream>, state: &Arc<Mutex<ClusterState>>) {
    let mut reader = BufReader::new(stream);
    if reader
        .get_mut()
        .write_all(b"+OK Posta E2E POP3 ready\r\n")
        .is_err()
        || reader.get_mut().flush().is_err()
    {
        return;
    }

    let mut pending_user: Option<String> = None;
    let mut authed_user: Option<String> = None;

    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        let (cmd, arg) = match trimmed.split_once(' ') {
            Some((c, a)) => (c.to_ascii_uppercase(), a.trim()),
            None => (trimmed.to_ascii_uppercase(), ""),
        };

        match cmd.as_str() {
            "USER" => {
                pending_user = Some(arg.to_ascii_lowercase());
                if !send_bytes(&mut reader, b"+OK user accepted\r\n") {
                    break;
                }
            }
            "PASS" => {
                if let Some(ref user) = pending_user
                    && verify_credentials(state, user, arg)
                {
                    authed_user = Some(user.clone());
                    if !send_bytes(&mut reader, b"+OK logged in\r\n") {
                        break;
                    }
                } else if !send_bytes(&mut reader, b"-ERR invalid credentials\r\n") {
                    break;
                }
            }
            "QUIT" => {
                let _ = send_bytes(&mut reader, b"+OK bye\r\n");
                break;
            }
            "NOOP" => {
                if !send_bytes(&mut reader, b"+OK\r\n") {
                    break;
                }
            }
            _ if authed_user.is_none() => {
                if !send_bytes(&mut reader, b"-ERR authenticate first\r\n") {
                    break;
                }
            }
            "STAT" => {
                let user = authed_user.as_deref().unwrap();
                let (count, bytes) = {
                    let guard = state.lock().unwrap();
                    let msgs = &guard.accounts[user].pop_messages;
                    (msgs.len(), msgs.iter().map(|m| m.raw.len()).sum::<usize>())
                };
                if !send_bytes(&mut reader, format!("+OK {count} {bytes}\r\n").as_bytes()) {
                    break;
                }
            }
            "UIDL" => {
                let user = authed_user.as_deref().unwrap();
                let (enabled, msgs) = {
                    let guard = state.lock().unwrap();
                    let acc = &guard.accounts[user];
                    (acc.pop_uidl_enabled, acc.pop_messages.clone())
                };
                if !enabled {
                    if !send_bytes(&mut reader, b"-ERR UIDL not supported\r\n") {
                        break;
                    }
                    continue;
                }
                let mut out = String::from("+OK\r\n");
                for (i, m) in msgs.iter().enumerate() {
                    out.push_str(&format!("{} {}\r\n", i + 1, m.uidl));
                }
                out.push_str(".\r\n");
                if !send_bytes(&mut reader, out.as_bytes()) {
                    break;
                }
            }
            "RETR" => {
                let Ok(index) = arg.parse::<usize>() else {
                    if !send_bytes(&mut reader, b"-ERR invalid message number\r\n") {
                        break;
                    }
                    continue;
                };
                let user = authed_user.as_deref().unwrap();
                let msg = {
                    let guard = state.lock().unwrap();
                    index
                        .checked_sub(1)
                        .and_then(|i| guard.accounts[user].pop_messages.get(i).cloned())
                };
                let Some(msg) = msg else {
                    if !send_bytes(&mut reader, b"-ERR no such message\r\n") {
                        break;
                    }
                    continue;
                };
                let mut out = b"+OK\r\n".to_vec();
                for raw_line in msg.raw.split_inclusive(|&b| b == b'\n') {
                    if raw_line.starts_with(b".") {
                        out.push(b'.');
                    }
                    out.extend_from_slice(raw_line);
                }
                if !msg.raw.ends_with(b"\r\n") {
                    out.extend_from_slice(b"\r\n");
                }
                out.extend_from_slice(b".\r\n");
                if !send_bytes(&mut reader, &out) {
                    break;
                }
            }
            _ => {
                if !send_bytes(&mut reader, b"-ERR unknown command\r\n") {
                    break;
                }
            }
        }
    }
}

/// 明文入口。`tls` 为 `Some` 时宣告 `STARTTLS` 并在升级后转入 TLS 会话；
/// 为 `None` 时模拟不提供升级、却在明文上宣告 `AUTH` 的服务器，用于验证客户端拒绝降级。
fn handle_smtp_starttls(
    socket: TcpStream,
    tls: Option<&Arc<ServerConfig>>,
    state: &Arc<Mutex<ClusterState>>,
) {
    let mut reader = BufReader::new(socket);
    if reader
        .get_mut()
        .write_all(b"220 localhost ESMTP ready\r\n")
        .is_err()
        || reader.get_mut().flush().is_err()
    {
        return;
    }
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let trimmed = line.trim();
        let upper = trimmed.to_ascii_uppercase();
        let reply: Vec<u8> = if upper.starts_with("EHLO ") || upper.starts_with("HELO ") {
            match tls {
                Some(_) => b"250-localhost\r\n250 STARTTLS\r\n".to_vec(),
                None => b"250-localhost\r\n250 AUTH PLAIN LOGIN\r\n".to_vec(),
            }
        } else if upper == "STARTTLS" && tls.is_some() {
            if !send_bytes(&mut reader, b"220 Go ahead\r\n") {
                return;
            }
            let raw_socket = reader.into_inner();
            if let Some(tls) = tls
                && let Ok(tls_stream) = accept_tls(tls, raw_socket)
            {
                handle_smtp_tls(BufReader::new(tls_stream), state, SmtpTransport::StartTls);
            }
            return;
        } else if upper == "QUIT" {
            let _ = send_bytes(&mut reader, b"221 Bye\r\n");
            return;
        } else if tls.is_none() && upper.starts_with("AUTH ") {
            record(
                state,
                SmtpEvent::Auth {
                    user: trimmed
                        .split_ascii_whitespace()
                        .nth(1)
                        .unwrap_or_default()
                        .to_owned(),
                    transport: SmtpTransport::Plain,
                },
            );
            b"538 5.7.11 Encryption required for authentication\r\n".to_vec()
        } else if tls.is_some() {
            b"530 Must issue STARTTLS first\r\n".to_vec()
        } else {
            b"502 5.5.1 Command not implemented\r\n".to_vec()
        };
        if !send_bytes(&mut reader, &reply) {
            return;
        }
    }
}

fn extract_angle_addr(s: &str) -> String {
    if let Some((_, after)) = s.split_once('<')
        && let Some((addr, _)) = after.split_once('>')
    {
        return addr.trim().to_owned();
    }
    s.trim().to_owned()
}

fn record(state: &Arc<Mutex<ClusterState>>, event: SmtpEvent) {
    state.lock().unwrap().smtp_events.push(event);
}

fn handle_smtp_tls<S: Read + Write>(
    mut reader: BufReader<S>,
    state: &Arc<Mutex<ClusterState>>,
    transport: SmtpTransport,
) {
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    if transport == SmtpTransport::ImplicitTls
        && (reader
            .get_mut()
            .write_all(b"220 localhost ESMTP ready\r\n")
            .is_err()
            || reader.get_mut().flush().is_err())
    {
        return;
    }

    let mut authed_user: Option<String> = None;
    let mut mail_from = String::new();
    let mut rcpt_to: Vec<String> = Vec::new();

    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        let upper = trimmed.to_ascii_uppercase();

        if upper.starts_with("EHLO ") || upper.starts_with("HELO ") {
            let max_size = state.lock().unwrap().max_message_size;
            let reply = format!(
                "250-localhost\r\n250-SIZE {max_size}\r\n250-8BITMIME\r\n250 AUTH PLAIN LOGIN\r\n"
            );
            if !send_bytes(&mut reader, reply.as_bytes()) {
                break;
            }
        } else if upper == "QUIT" {
            let _ = send_bytes(&mut reader, b"221 2.0.0 Bye\r\n");
            break;
        } else if upper == "RSET" {
            mail_from.clear();
            rcpt_to.clear();
            if !send_bytes(&mut reader, b"250 2.0.0 Ok\r\n") {
                break;
            }
        } else if upper.starts_with("AUTH PLAIN") {
            let token = trimmed
                .get("AUTH PLAIN".len()..)
                .map(str::trim)
                .unwrap_or("");
            let token = if token.is_empty() {
                if !send_bytes(&mut reader, b"334 \r\n") {
                    break;
                }
                let mut next = String::new();
                if reader.read_line(&mut next).unwrap_or(0) == 0 {
                    break;
                }
                next
            } else {
                token.to_owned()
            };
            let plain = decode_plain_sasl(&token);
            if let Some((user, _)) = &plain {
                record(
                    state,
                    SmtpEvent::Auth {
                        user: user.clone(),
                        transport,
                    },
                );
            }
            if let Some((user, pass)) = plain
                && verify_credentials(state, &user, &pass)
            {
                authed_user = Some(user.to_ascii_lowercase());
                if !send_bytes(&mut reader, b"235 2.7.0 Authentication successful\r\n") {
                    break;
                }
            } else if !send_bytes(
                &mut reader,
                b"535 5.7.8 Authentication credentials invalid\r\n",
            ) {
                break;
            }
        } else if upper == "AUTH LOGIN" {
            if !send_bytes(&mut reader, b"334 VXNlcm5hbWU6\r\n") {
                break;
            }
            let mut u_line = String::new();
            if reader.read_line(&mut u_line).unwrap_or(0) == 0 {
                break;
            }
            if !send_bytes(&mut reader, b"334 UGFzc3dvcmQ6\r\n") {
                break;
            }
            let mut p_line = String::new();
            if reader.read_line(&mut p_line).unwrap_or(0) == 0 {
                break;
            }
            let user = STANDARD
                .decode(u_line.trim())
                .ok()
                .and_then(|b| String::from_utf8(b).ok());
            let pass = STANDARD
                .decode(p_line.trim())
                .ok()
                .and_then(|b| String::from_utf8(b).ok());
            let login = user.clone().zip(pass.clone());
            if let Some((user, _)) = &login {
                record(
                    state,
                    SmtpEvent::Auth {
                        user: user.clone(),
                        transport,
                    },
                );
            }
            if let Some((u, p)) = login
                && verify_credentials(state, &u, &p)
            {
                authed_user = Some(u.to_ascii_lowercase());
                if !send_bytes(&mut reader, b"235 2.7.0 Authentication successful\r\n") {
                    break;
                }
            } else if !send_bytes(
                &mut reader,
                b"535 5.7.8 Authentication credentials invalid\r\n",
            ) {
                break;
            }
        } else if authed_user.is_none() {
            if !send_bytes(&mut reader, b"530 5.7.0 Authentication required\r\n") {
                break;
            }
        } else if let Some(rest) = trimmed
            .get(..10)
            .filter(|p| p.eq_ignore_ascii_case("MAIL FROM:"))
            .and_then(|_| trimmed.get(10..))
        {
            mail_from = extract_angle_addr(rest);
            rcpt_to.clear();
            if !send_bytes(&mut reader, b"250 2.1.0 Sender ok\r\n") {
                break;
            }
        } else if let Some(rest) = trimmed
            .get(..8)
            .filter(|p| p.eq_ignore_ascii_case("RCPT TO:"))
            .and_then(|_| trimmed.get(8..))
        {
            let addr = extract_angle_addr(rest);
            let override_code = state
                .lock()
                .unwrap()
                .rcpt_overrides
                .get(&addr.to_ascii_lowercase())
                .copied();
            let code = override_code.unwrap_or(250);
            record(
                state,
                SmtpEvent::Rcpt {
                    address: addr.clone(),
                    code,
                },
            );
            if matches!(code, 250..=252) {
                rcpt_to.push(addr);
            }
            if !send_bytes(
                &mut reader,
                format!("{code} Recipient status\r\n").as_bytes(),
            ) {
                break;
            }
        } else if upper == "DATA" {
            if rcpt_to.is_empty() {
                if !send_bytes(&mut reader, b"554 5.5.1 No valid recipients\r\n") {
                    break;
                }
                continue;
            }
            if !send_bytes(&mut reader, b"354 End data with <CR><LF>.<CR><LF>\r\n") {
                break;
            }
            let mut raw = Vec::new();
            let mut disconnected = false;
            loop {
                let mut data_line = Vec::new();
                match reader.read_until(b'\n', &mut data_line) {
                    Ok(0) | Err(_) => {
                        disconnected = true;
                        break;
                    }
                    Ok(_) => {}
                }
                if data_line == b".\r\n" || data_line == b".\n" {
                    break;
                }
                let unstuffed = data_line.strip_prefix(b".").unwrap_or(&data_line);
                raw.extend_from_slice(unstuffed);
            }
            if disconnected {
                break;
            }
            record(
                state,
                SmtpEvent::Data {
                    rcpt_to: rcpt_to.clone(),
                },
            );
            state.lock().unwrap().submitted.push(SubmittedMail {
                auth_user: authed_user.clone().unwrap_or_default(),
                mail_from: std::mem::take(&mut mail_from),
                rcpt_to: std::mem::take(&mut rcpt_to),
                raw,
            });
            if !send_bytes(&mut reader, b"250 2.0.0 Queued\r\n") {
                break;
            }
        } else if !send_bytes(&mut reader, b"500 Unrecognized command\r\n") {
            break;
        }
    }
}
