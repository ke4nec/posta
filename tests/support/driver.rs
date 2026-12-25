use super::{
    mail_server::MailCluster,
    uia::{
        ControlKind, NodeSnapshot, UiaClient, capture_window_png, find_process_windows,
        focus_element, invoke_element, is_window_alive, is_window_visible, nudge_window,
        post_close, post_virtual_key, set_element_value,
    },
};
use rusqlite::Connection;
use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

static NEXT_ENV_ID: AtomicUsize = AtomicUsize::new(1);

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(12);
/// 一次点击后留给界面生效的时间；超过后 `click_until` / `choose` 才会再次触发动作。
const SETTLE: Duration = Duration::from_millis(1500);

/// 手动配置的发信端点。`starttls` 为真时使用集群的 `smtp_starttls_port`，否则为隐式 TLS 的 `smtp_port`。
#[derive(Clone, Copy)]
pub struct SmtpSetup {
    pub port: u16,
    pub starttls: bool,
}

/// `recipients` 表中的一行：地址、状态、尝试次数与最近一次 SMTP 应答码。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipientRow {
    pub address: String,
    pub state: String,
    pub attempts: i64,
    pub code: Option<i64>,
}

/// 独立的端到端测试沙盒环境：包含临时数据目录、唯一单实例 AppID、会话级凭据前缀与内存态 TLS 邮件集群。
pub struct E2eSandbox {
    pub name: String,
    pub temp: TempDir,
    pub data_dir: PathBuf,
    pub app_id: String,
    pub vault_prefix: String,
    pub cluster: MailCluster,
    recorded_vault_keys: Mutex<Vec<String>>,
}

impl E2eSandbox {
    pub fn new(test_name: &str) -> Self {
        let seq = NEXT_ENV_ID.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let temp = tempfile::Builder::new()
            .prefix(&format!("posta-e2e-{test_name}-"))
            .tempdir()
            .expect("create e2e temp dir");
        // Keep leaf directory named "Posta" so `--remove-local-data` safety checks accept it too.
        let data_dir = temp.path().join("Posta");
        fs::create_dir_all(data_dir.join("config")).expect("create config dir");
        let app_id = format!("Posta.E2E.{pid}.{seq}");
        let vault_prefix = format!("Posta.E2E.Vault.{pid}.{seq}");
        let cluster = MailCluster::start(temp.path());

        let sandbox = Self {
            name: test_name.to_owned(),
            temp,
            data_dir,
            app_id,
            vault_prefix,
            cluster,
            recorded_vault_keys: Mutex::new(Vec::new()),
        };
        // 默认固定为简体中文与舒适布局，确保跨不同 Windows 系统显示语言的确定性
        sandbox.write_window_json(serde_json::json!({
            "language": "zh-CN",
            "mode": "Light",
            "size": [1280.0, 800.0],
            "to_tray": false
        }));
        sandbox
    }

    pub fn write_window_json(&self, value: serde_json::Value) {
        let config_dir = self.data_dir.join("config");
        fs::create_dir_all(&config_dir).expect("create config dir");
        fs::write(
            config_dir.join("window.json"),
            serde_json::to_vec_pretty(&value).expect("serialize window.json"),
        )
        .expect("write window.json");
    }

    pub fn read_window_json(&self) -> serde_json::Value {
        let bytes = fs::read(self.data_dir.join("config").join("window.json"))
            .expect("read saved window.json");
        serde_json::from_slice(&bytes).expect("parse window.json")
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("protected").join("mail.sqlite3")
    }

    pub fn open_db_readonly(&self) -> Connection {
        Connection::open_with_flags(self.db_path(), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("open mail.sqlite3 read-only")
    }

    /// `profiles` 中与邮箱地址对应的账户 ID；地址按不区分大小写比较。
    pub fn account_id(&self, email: &str) -> Option<String> {
        self.profile(email).map(|(id, _)| id)
    }

    /// 某个账户在 Windows 凭据管理器中的凭据键。
    pub fn vault_key(&self, email: &str) -> String {
        self.profile(email)
            .and_then(|(_, value)| {
                value["vault"]
                    .as_str()
                    .filter(|key| !key.is_empty())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| panic!("no saved vault key for {email}"))
    }

    fn profile(&self, email: &str) -> Option<(String, serde_json::Value)> {
        let db = self.open_db_readonly();
        let mut stmt = db.prepare("SELECT id, config FROM profiles").ok()?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .ok()?;
        rows.flatten().find_map(|(id, config)| {
            let value: serde_json::Value = serde_json::from_str(&config).ok()?;
            value["email"]
                .as_str()
                .is_some_and(|saved| saved.eq_ignore_ascii_case(email))
                .then_some((id, value))
        })
    }

    /// 某个账户在本机的邮件数，用于核对去重与补同步结果。
    pub fn message_count(&self, account_id: &str) -> i64 {
        let db = self.open_db_readonly();
        db.query_row(
            "SELECT count(*) FROM messages WHERE account=?1",
            [account_id],
            |r| r.get(0),
        )
        .expect("count messages")
    }

    /// 最近一封主题匹配的发件任务中，各收件地址的状态，按入队顺序排列。
    pub fn recipients_of(&self, subject: &str) -> Vec<RecipientRow> {
        let db = self.open_db_readonly();
        let mut stmt = db
            .prepare("SELECT id, content FROM letters ORDER BY updated DESC, rowid DESC")
            .expect("prepare letters query");
        let letter = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .expect("query letters")
            .flatten()
            .find(|(_, content)| {
                serde_json::from_str::<serde_json::Value>(content)
                    .ok()
                    .is_some_and(|value| value["subject"].as_str() == Some(subject))
            })
            .map(|(id, _)| id)
            .unwrap_or_else(|| panic!("no outbox letter with subject {subject:?}"));
        let mut stmt = db
            .prepare(
                "SELECT address,state,attempts,code FROM recipients WHERE letter=?1 ORDER BY rowid",
            )
            .expect("prepare recipients query");
        stmt.query_map([letter], |row| {
            Ok(RecipientRow {
                address: row.get(0)?,
                state: row.get(1)?,
                attempts: row.get(2)?,
                code: row.get(3)?,
            })
        })
        .expect("query recipients")
        .flatten()
        .collect()
    }

    pub fn posta_bin() -> PathBuf {
        PathBuf::from(env!("CARGO_BIN_EXE_posta"))
    }

    fn base_command(&self) -> Command {
        let mut cmd = Command::new(Self::posta_bin());
        cmd.current_dir(self.temp.path())
            .env("POSTA_E2E_APP_ID", &self.app_id)
            .env("POSTA_E2E_DATA_DIR", &self.data_dir)
            .env("POSTA_E2E_VAULT_PREFIX", &self.vault_prefix)
            .env("POSTA_E2E_TLS_ROOT_DER", self.cluster.ca_der_path())
            .env("POSTA_E2E_ISOLATE_STARTUP", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }

    /// 启动主实例并等待原生窗口与 AccessKit UIA 控件树准备就绪。
    pub fn launch(&self) -> PostaApp<'_> {
        self.launch_with_args(std::iter::empty::<&str>())
    }

    pub fn launch_with_args<I, S>(&self, args: I) -> PostaApp<'_>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut cmd = self.base_command();
        cmd.args(args);
        let child = cmd.spawn().expect("spawn posta.exe");
        let uia = UiaClient::new();
        let mut app = PostaApp {
            sandbox: self,
            child: Some(child),
            hwnd: 0,
            uia,
        };
        app.attach_visible_window(DEFAULT_TIMEOUT);
        app
    }

    /// 以 `--tray` 静默模式启动主实例（初始不显示主窗口）。
    pub fn launch_tray(&self) -> PostaApp<'_> {
        let mut cmd = self.base_command();
        cmd.arg("--tray");
        let child = cmd.spawn().expect("spawn posta.exe --tray");
        // 等待单实例管道与托盘初始化完成
        thread::sleep(Duration::from_millis(600));
        PostaApp {
            sandbox: self,
            child: Some(child),
            hwnd: 0,
            uia: UiaClient::new(),
        }
    }

    /// 启动第二个短生命周期 `posta.exe` 进程，验证单实例命令行转发（如 `.eml`、`mailto:` 或空参数唤醒）并等待其退出。
    pub fn forward_args<I, S>(&self, args: I) -> ExitStatus
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut cmd = self.base_command();
        cmd.args(args);
        let mut secondary = cmd.spawn().expect("spawn secondary posta.exe");
        let start = Instant::now();
        loop {
            if let Some(status) = secondary.try_wait().expect("poll secondary process") {
                return status;
            }
            assert!(
                start.elapsed() < DEFAULT_TIMEOUT,
                "secondary posta.exe did not exit after single-instance forwarding"
            );
            thread::sleep(Duration::from_millis(25));
        }
    }

    pub fn record_vault_keys_from_db(&self) {
        if !self.db_path().exists() {
            return;
        }
        let mut keys = self.recorded_vault_keys.lock().unwrap();
        if let Ok(conn) =
            Connection::open_with_flags(self.db_path(), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        {
            if let Ok(mut stmt) = conn.prepare("SELECT config FROM profiles")
                && let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0))
            {
                for cfg_str in rows.flatten() {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&cfg_str)
                        && let Some(v) = val.get("vault").and_then(|v| v.as_str())
                    {
                        keys.push(v.to_owned());
                    }
                }
            }
            if let Ok(mut stmt) = conn.prepare("SELECT key FROM vault_cleanup")
                && let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0))
            {
                keys.extend(rows.flatten());
            }
        }
    }

    pub fn diagnostic_logs(&self) -> String {
        let cache = self.data_dir.join("cache");
        let Ok(entries) = fs::read_dir(cache) else {
            return String::new();
        };
        let mut out = String::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "jsonl")
                && let Ok(text) = fs::read_to_string(&path)
                && !text.trim().is_empty()
            {
                out.push_str(&format!(
                    "--- {} ---\n{}\n",
                    path.file_name().unwrap().to_string_lossy(),
                    text.trim()
                ));
            }
        }
        out
    }

    pub fn session_credential_exists(&self, vault_key: &str) -> bool {
        use windows::Win32::Security::Credentials::{CRED_TYPE_GENERIC, CredFree, CredReadW};
        use windows::core::PCWSTR;

        let target: Vec<u16> = format!("{}/{vault_key}\0", self.vault_prefix)
            .encode_utf16()
            .collect();
        unsafe {
            let mut ptr = std::ptr::null_mut();
            let ok = CredReadW(
                PCWSTR(target.as_ptr()),
                CRED_TYPE_GENERIC,
                Some(0),
                &mut ptr,
            )
            .is_ok();
            if ok && !ptr.is_null() {
                CredFree(ptr.cast());
            }
            ok
        }
    }

    fn delete_session_credential(&self, vault_key: &str) {
        use windows::Win32::Security::Credentials::{CRED_TYPE_GENERIC, CredDeleteW};
        use windows::core::PCWSTR;

        let target: Vec<u16> = format!("{}/{vault_key}\0", self.vault_prefix)
            .encode_utf16()
            .collect();
        unsafe {
            let _ = CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, Some(0));
        }
    }
}

impl Drop for E2eSandbox {
    fn drop(&mut self) {
        self.record_vault_keys_from_db();
        for key in self.recorded_vault_keys.lock().unwrap().iter() {
            self.delete_session_credential(key);
        }
    }
}

/// 正在运行的 `posta.exe` 原生窗口进程控制器。
pub struct PostaApp<'a> {
    pub sandbox: &'a E2eSandbox,
    child: Option<Child>,
    pub hwnd: isize,
    pub uia: UiaClient,
}

impl PostaApp<'_> {
    pub fn pid(&self) -> u32 {
        self.child.as_ref().expect("running child").id()
    }

    pub fn has_visible_window(&self) -> bool {
        !find_process_windows(self.pid(), true).is_empty()
    }

    /// 等待主窗口变为可见并完成 AccessKit UIA 树绑定。
    pub fn attach_visible_window(&mut self, timeout: Duration) {
        let pid = self.pid();
        let start = Instant::now();
        let hwnd = loop {
            if let Some(child) = self.child.as_mut()
                && let Ok(Some(status)) = child.try_wait()
            {
                panic!("posta.exe exited prematurely with status {status}");
            }
            if let Some(&found) = find_process_windows(pid, true).first() {
                break found;
            }
            assert!(
                start.elapsed() < timeout,
                "timed out waiting for visible Posta window (pid={pid})"
            );
            thread::sleep(Duration::from_millis(25));
        };
        self.hwnd = hwnd;
        let remaining = timeout
            .saturating_sub(start.elapsed())
            .max(Duration::from_secs(3));
        let tree = self.uia.wait_for_tree(hwnd, remaining);
        assert!(
            !tree.is_empty(),
            "Posta window (hwnd=0x{hwnd:x}) exposed an empty UIA tree"
        );
    }

    pub fn snapshots(&self) -> Vec<NodeSnapshot> {
        nudge_window(self.hwnd);
        self.uia
            .descendants(self.hwnd)
            .into_iter()
            .map(|(_, s)| s)
            .collect()
    }

    pub fn has_text(&self, needle: &str) -> bool {
        self.uia.descendants(self.hwnd).into_iter().any(|(_, s)| {
            s.name.contains(needle) || s.value.as_deref().is_some_and(|v| v.contains(needle))
        })
    }

    pub fn wait_for_text(&self, needle: &str) {
        self.wait_for_text_within(needle, DEFAULT_TIMEOUT);
    }

    pub fn wait_for_text_within(&self, needle: &str, timeout: Duration) {
        let start = Instant::now();
        loop {
            if self.has_text(needle) {
                return;
            }
            if start.elapsed() >= timeout {
                self.fail(&format!("timed out waiting for text containing {needle:?}"));
            }
            nudge_window(self.hwnd);
            thread::sleep(Duration::from_millis(30));
        }
    }

    pub fn wait_for_node(&self, kind: ControlKind, exact_name: &str) -> NodeSnapshot {
        let start = Instant::now();
        loop {
            for (_, snap) in self.uia.descendants(self.hwnd) {
                if kind.matches(snap.control_type) && snap.name == exact_name {
                    return snap;
                }
            }
            if start.elapsed() >= DEFAULT_TIMEOUT {
                self.fail(&format!(
                    "timed out waiting for node kind={kind:?} name={exact_name:?}"
                ));
            }
            nudge_window(self.hwnd);
            thread::sleep(Duration::from_millis(30));
        }
    }

    pub fn wait_until(&self, description: &str, predicate: impl Fn(&[NodeSnapshot]) -> bool) {
        let start = Instant::now();
        loop {
            let nodes: Vec<NodeSnapshot> = self
                .uia
                .descendants(self.hwnd)
                .into_iter()
                .map(|(_, s)| s)
                .collect();
            if predicate(&nodes) {
                return;
            }
            if start.elapsed() >= DEFAULT_TIMEOUT {
                self.fail(&format!("timed out waiting for condition: {description}"));
            }
            nudge_window(self.hwnd);
            thread::sleep(Duration::from_millis(30));
        }
    }

    /// 查找启用状态的控件并通过 UIA Pattern 触发点击。
    pub fn click(&self, exact_name: &str) {
        self.click_kind(ControlKind::Clickable, exact_name);
    }

    pub fn click_kind(&self, kind: ControlKind, exact_name: &str) {
        let start = Instant::now();
        loop {
            for (el, snap) in self.uia.descendants(self.hwnd) {
                if kind.matches(snap.control_type) && snap.name == exact_name && snap.enabled {
                    if let Err(err) = invoke_element(&el, self.hwnd) {
                        self.fail(&format!("failed clicking {exact_name:?}: {err}"));
                    }
                    nudge_window(self.hwnd);
                    thread::sleep(Duration::from_millis(40));
                    return;
                }
            }
            if start.elapsed() >= DEFAULT_TIMEOUT {
                self.fail(&format!(
                    "timed out waiting for enabled clickable kind={kind:?} name={exact_name:?}"
                ));
            }
            nudge_window(self.hwnd);
            thread::sleep(Duration::from_millis(30));
        }
    }

    /// 点击名称中包含指定子串的控件（适合包含发件人、主题、时间戳等组合信息的邮件列表行 `ListItem`）。
    pub fn click_containing(&self, kind: ControlKind, substring: &str) {
        let start = Instant::now();
        loop {
            for (el, snap) in self.uia.descendants(self.hwnd) {
                if kind.matches(snap.control_type) && snap.name.contains(substring) && snap.enabled
                {
                    if let Err(err) = invoke_element(&el, self.hwnd) {
                        self.fail(&format!(
                            "failed clicking item containing {substring:?}: {err}"
                        ));
                    }
                    nudge_window(self.hwnd);
                    thread::sleep(Duration::from_millis(40));
                    return;
                }
            }
            if start.elapsed() >= DEFAULT_TIMEOUT {
                self.fail(&format!(
                    "timed out waiting for enabled kind={kind:?} containing {substring:?}"
                ));
            }
            nudge_window(self.hwnd);
            thread::sleep(Duration::from_millis(30));
        }
    }

    /// 通过 UIA `ValuePattern` 向指定名称的输入框写入文本。
    pub fn set_input(&self, exact_name: &str, value: &str) {
        let start = Instant::now();
        loop {
            for (el, snap) in self.uia.descendants(self.hwnd) {
                if ControlKind::Edit.matches(snap.control_type)
                    && snap.name == exact_name
                    && snap.enabled
                {
                    if let Err(err) = set_element_value(&el, value) {
                        self.fail(&format!("failed setting input {exact_name:?}: {err}"));
                    }
                    nudge_window(self.hwnd);
                    thread::sleep(Duration::from_millis(40));
                    return;
                }
            }
            if start.elapsed() >= DEFAULT_TIMEOUT {
                self.fail(&format!("timed out waiting for Edit input {exact_name:?}"));
            }
            nudge_window(self.hwnd);
            thread::sleep(Duration::from_millis(30));
        }
    }

    pub fn read_input(&self, exact_name: &str) -> String {
        let snap = self.wait_for_node(ControlKind::Edit, exact_name);
        snap.value.unwrap_or_default()
    }

    pub fn focus(&self, kind: ControlKind, name_contains: &str) {
        let start = Instant::now();
        loop {
            for (el, snap) in self.uia.descendants(self.hwnd) {
                if kind.matches(snap.control_type) && snap.name.contains(name_contains) {
                    if let Err(err) = focus_element(&el) {
                        self.fail(&format!("failed focusing {name_contains:?}: {err}"));
                    }
                    nudge_window(self.hwnd);
                    thread::sleep(Duration::from_millis(40));
                    return;
                }
            }
            if start.elapsed() >= DEFAULT_TIMEOUT {
                self.fail(&format!(
                    "timed out waiting to focus kind={kind:?} containing {name_contains:?}"
                ));
            }
            nudge_window(self.hwnd);
            thread::sleep(Duration::from_millis(30));
        }
    }

    pub fn press_key(&self, vk: u16) {
        post_virtual_key(self.hwnd, vk);
        nudge_window(self.hwnd);
        thread::sleep(Duration::from_millis(50));
    }

    /// 当前控件树中是否存在指定类型的同名控件，不论其是否启用。
    pub fn has_node(&self, kind: ControlKind, exact_name: &str) -> bool {
        self.uia
            .descendants(self.hwnd)
            .into_iter()
            .any(|(_, s)| kind.matches(s.control_type) && s.name == exact_name)
    }

    /// 打开标题栏快捷菜单并选择一项。菜单项尚未出现时重新点开菜单，选中后等待菜单关闭；
    /// 覆盖点开动作丢失、菜单被外部焦点变化关闭，以及选择动作未生效的情况。
    pub fn choose(&self, menu: &str, item: &str) {
        let start = Instant::now();
        let mut picked = false;
        let mut acted_at: Option<Instant> = None;
        loop {
            let nodes = self.uia.descendants(self.hwnd);
            let found = |name: &str| {
                nodes.iter().find(|(_, s)| {
                    ControlKind::Clickable.matches(s.control_type) && s.name == name && s.enabled
                })
            };
            // 选择生效后菜单随之关闭，菜单项从控件树中消失
            if picked && found(item).is_none() {
                nudge_window(self.hwnd);
                return;
            }
            if acted_at.is_none_or(|at| at.elapsed() >= SETTLE) {
                if let Some((el, _)) = found(item) {
                    let _ = invoke_element(el, self.hwnd);
                    picked = true;
                } else if let Some((button, _)) = found(menu) {
                    // 菜单还没打开，或打开后又关闭了
                    let _ = invoke_element(button, self.hwnd);
                }
                acted_at = Some(Instant::now());
            }
            if start.elapsed() >= DEFAULT_TIMEOUT {
                self.fail(&format!(
                    "timed out waiting for menu item {item:?} after opening {menu:?}"
                ));
            }
            nudge_window(self.hwnd);
            thread::sleep(Duration::from_millis(30));
        }
    }

    /// 点击控件并等待预期效果；效果在 `SETTLE` 内未出现时重新点击。
    /// 只按确切名称重新查找仍启用的同名控件，效果出现后控件随之消失，不会误触其他控件。
    pub fn click_until(&self, exact_name: &str, effect: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        let mut acted_at: Option<Instant> = None;
        loop {
            if effect(self) {
                return;
            }
            if acted_at.is_none_or(|at| at.elapsed() >= SETTLE) {
                let target = self.uia.descendants(self.hwnd).into_iter().find(|(_, s)| {
                    ControlKind::Clickable.matches(s.control_type)
                        && s.name == exact_name
                        && s.enabled
                });
                if let Some((el, _)) = target {
                    let _ = invoke_element(&el, self.hwnd);
                }
                acted_at = Some(Instant::now());
            }
            if start.elapsed() >= DEFAULT_TIMEOUT {
                self.fail(&format!(
                    "timed out waiting for the effect of clicking {exact_name:?}"
                ));
            }
            nudge_window(self.hwnd);
            thread::sleep(Duration::from_millis(30));
        }
    }

    /// 通过原生账户设置向导添加手动配置的 IMAP + SMTP 或 POP3 + SMTP 账户并等待进入邮箱主界面。
    pub fn complete_manual_wizard(
        &self,
        email: &str,
        password: &str,
        use_pop: bool,
        incoming_port: u16,
        smtp_port: u16,
    ) {
        self.complete_manual_wizard_with(
            email,
            password,
            use_pop,
            incoming_port,
            SmtpSetup {
                port: smtp_port,
                starttls: false,
            },
        );
    }

    /// 与 `complete_manual_wizard` 相同，但发信端点可指定为强制 STARTTLS。
    pub fn complete_manual_wizard_with(
        &self,
        email: &str,
        password: &str,
        use_pop: bool,
        incoming_port: u16,
        smtp: SmtpSetup,
    ) {
        self.open_manual_setup();
        self.fill_manual_setup(email, password, use_pop, incoming_port, smtp);
        self.run_connection_test();
        self.save_tested_account(use_pop);
    }

    /// 已有账户时，从侧栏再添加一个手动配置的账户；收信端口取自测试邮件集群。
    pub fn add_account(&self, email: &str, password: &str, use_pop: bool, smtp: SmtpSetup) {
        self.open_add_account_wizard();
        let incoming = if use_pop {
            self.sandbox.cluster.pop_port
        } else {
            self.sandbox.cluster.imap_port
        };
        self.fill_manual_setup(email, password, use_pop, incoming, smtp);
        self.run_connection_test();
        self.save_tested_account(use_pop);
    }

    /// 已有账户时，从侧栏的“添加邮箱”打开向导，并进入手动配置表单。
    pub fn open_add_account_wizard(&self) {
        self.click("添加邮箱");
        self.open_manual_setup();
    }

    /// 打开某个已有账户的编辑向导（直接进入设置表单，字段已预填）。
    pub fn open_account_settings(&self, email: &str) {
        self.click("设置");
        self.click("账户管理");
        self.click_kind(ControlKind::Button, &format!("编辑账户{email}"));
    }

    /// 欢迎页：点击 "IMAP / POP3" 进入手动配置。
    pub fn open_manual_setup(&self) {
        self.click("IMAP / POP3");
        self.wait_for_text("手动配置");
    }

    /// 填写手动配置表单。加密方式下拉的选项名固定带 587，选中后会改写端口，
    /// 所以先选加密方式再填端口。
    pub fn fill_manual_setup(
        &self,
        email: &str,
        password: &str,
        use_pop: bool,
        incoming_port: u16,
        smtp: SmtpSetup,
    ) {
        // 若选择 POP3，则展开收信协议下拉框并选择 POP3
        if use_pop {
            self.click_kind(ControlKind::ComboBox, "收信协议");
            self.click("POP3");
            self.wait_for_text("收信 · POP3");
        }

        let (user_part, domain_part) = email.split_once('@').expect("valid email");
        self.set_input("邮箱用户名", user_part);
        self.set_input("邮箱域名", domain_part);

        let incoming_prefix = if use_pop {
            "收信 · POP3"
        } else {
            "收信 · IMAP"
        };
        self.set_input(&format!("{incoming_prefix} · 服务器"), "localhost");
        self.set_input(
            &format!("{incoming_prefix} · 端口"),
            &incoming_port.to_string(),
        );
        self.set_input(&format!("{incoming_prefix} · 登录用户名"), email);

        self.set_input("发信 · SMTP · 服务器", "localhost");
        if smtp.starttls {
            self.click_kind(ControlKind::ComboBox, "发信 · SMTP · 加密方式");
            self.click("强制 STARTTLS · 587");
        }
        self.set_input("发信 · SMTP · 端口", &smtp.port.to_string());
        self.set_input("发信 · SMTP · 登录用户名", email);

        self.set_input("收信密码或授权码", password);

        // 切为直连，避免被宿主机系统代理劫持 localhost 回环流量
        self.click_kind(ControlKind::ComboBox, "连接方式");
        self.click("直连");

        // 若为 IMAP，关闭“服务器自动保存已发送副本”，以便端到端同时校验 IMAP APPEND 补存 Sent
        if !use_pop {
            let auto_sent = self.wait_for_node(ControlKind::CheckBox, "服务器自动保存已发送副本");
            if auto_sent.toggled == Some(true) {
                self.click_kind(ControlKind::CheckBox, "服务器自动保存已发送副本");
            }
        }
    }

    /// 点击“测试连接”并等待结果页出现（成功、失败均停止在结果页）。
    pub fn run_connection_test(&self) {
        self.click("测试连接");
    }

    /// 等待连接测试通过后保存：IMAP 进入“保存并同步”，POP3 先进入“首次收取”再点“开始收取”。
    pub fn save_tested_account(&self, use_pop: bool) {
        if use_pop {
            self.wait_for_text("首次收取 POP3 邮件");
            self.click("开始收取");
        } else {
            self.wait_for_text("邮箱已就绪");
            self.click("保存并同步");
        }
    }

    /// 新建邮件并填写收件人、主题与正文。收件人文本域接受逗号分隔的多个地址。
    pub fn compose(&self, to: &str, subject: &str, body: &str) {
        self.click("写邮件");
        self.set_input("收件人", to);
        self.set_input("主题", subject);
        self.set_input("正文", body);
    }

    pub fn save_screenshot(&self, label: &str) -> Option<PathBuf> {
        if self.hwnd == 0 || !is_window_visible(self.hwnd) {
            return None;
        }
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("e2e")
            .join(format!("{}-{label}.png", self.sandbox.name));
        capture_window_png(self.hwnd, &path).ok().map(|()| path)
    }

    /// 请求关闭主窗口并等待进程正常退出（返回退出码，断言为 0）。
    pub fn close_and_wait(self) -> ExitStatus {
        self.sandbox.record_vault_keys_from_db();
        if self.hwnd != 0 && is_window_alive(self.hwnd) {
            post_close(self.hwnd);
        }
        self.wait_exit()
    }

    /// 发件箱仍有待处理任务时，关闭窗口会先询问如何处理队列。
    /// 断言该提示出现，选择“保留队列并退出”后等待进程退出。
    pub fn close_keep_queue_and_wait(self) -> ExitStatus {
        self.sandbox.record_vault_keys_from_db();
        assert!(self.hwnd != 0, "window not attached");
        post_close(self.hwnd);
        self.wait_for_text("退出后保留发件箱，下次启动时继续处理。");
        self.click("保留队列并退出");
        self.wait_exit()
    }

    fn wait_exit(mut self) -> ExitStatus {
        let mut child = self.child.take().expect("running child");
        let start = Instant::now();
        loop {
            if let Some(status) = child.try_wait().expect("wait child") {
                return status;
            }
            if start.elapsed() >= DEFAULT_TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                panic!("posta.exe did not exit within {DEFAULT_TIMEOUT:?} after WM_CLOSE");
            }
            thread::sleep(Duration::from_millis(25));
        }
    }

    /// 发送 `WM_CLOSE` 并等待窗口隐藏到托盘（进程继续存活，用于 `to_tray = true` 场景）。
    pub fn close_to_tray(&mut self) {
        assert!(self.hwnd != 0, "window not attached");
        post_close(self.hwnd);
        let start = Instant::now();
        loop {
            if !is_window_visible(self.hwnd) {
                let alive = self
                    .child
                    .as_mut()
                    .and_then(|c| c.try_wait().ok())
                    .flatten()
                    .is_none();
                assert!(alive, "posta.exe exited instead of hiding to tray");
                return;
            }
            if start.elapsed() >= DEFAULT_TIMEOUT {
                self.fail("window remained visible after WM_CLOSE with to_tray=true");
            }
            thread::sleep(Duration::from_millis(25));
        }
    }

    fn fail(&self, reason: &str) -> ! {
        let shot = self.save_screenshot("failure");
        let tree = if self.hwnd != 0 && is_window_alive(self.hwnd) {
            self.uia.dump_tree(self.hwnd)
        } else {
            "<window not available>".to_owned()
        };
        let logs = self.sandbox.diagnostic_logs();
        panic!(
            "E2E failure in [{}]: {reason}\nScreenshot: {shot:?}\n--- Diagnostics ---\n{logs}\n--- UIA Tree ---\n{tree}",
            self.sandbox.name
        );
    }
}

impl Drop for PostaApp<'_> {
    fn drop(&mut self) {
        self.sandbox.record_vault_keys_from_db();
        if let Some(mut child) = self.child.take() {
            if self.hwnd != 0 && is_window_alive(self.hwnd) {
                post_close(self.hwnd);
                let deadline = Instant::now() + Duration::from_millis(1500);
                while Instant::now() < deadline {
                    if matches!(child.try_wait(), Ok(Some(_))) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(25));
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
