#![cfg(windows)]

mod support;

use std::{
    path::Path,
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};
use support::{
    driver::{E2eSandbox, SmtpSetup},
    mail_server::{SmtpEvent, SmtpTransport},
    sample_attachment_eml, sample_plain_eml,
    uia::ControlKind,
};

// 原生窗口与 UIA 测试默认按单进程顺序执行，避免多窗口并发抢占系统合成器带宽。
static E2E_SERIAL: Mutex<()> = Mutex::new(());

fn lock_e2e() -> std::sync::MutexGuard<'static, ()> {
    E2E_SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// E2E-01: 首次引导语言/主题快捷切换、跳过引导进入零账户收件箱，以及跨进程冷重启配置持久化（AC-29 / AC-31）。
#[test]
fn e2e_01_onboarding_language_theme_skip_and_cold_restart_persistence() {
    let _guard = lock_e2e();
    let sandbox = E2eSandbox::new("e2e_01_onboarding");

    // 第一次启动：全新空数据目录，应进入首次添加邮箱欢迎页
    {
        let app = sandbox.launch();
        app.wait_for_text("添加邮箱");
        app.wait_for_node(ControlKind::Button, "跳过");

        // 通过标题栏快捷菜单切换为 English
        app.choose("切换语言", "English");
        app.wait_for_text("Add account");
        app.wait_for_node(ControlKind::Button, "Skip");

        // 在英文标题栏下切换为 Dark 深色主题
        app.choose("Switch theme", "Dark");

        // 点击 Skip 跳过首次引导，进入零账户收件箱空态
        app.click_until("Skip", |app| app.has_text("No mailbox yet"));

        // 在零账户空态切回简体中文，并截图留证
        app.choose("Switch language", "简体中文");
        app.wait_for_text("尚未添加邮箱");
        app.save_screenshot("zero-account-dark-zh");

        let status = app.close_and_wait();
        assert!(status.success(), "expected clean exit 0, got {status}");
    }

    // 核验落盘配置与 SQLite 引导完成记录
    let saved_cfg = sandbox.read_window_json();
    assert_eq!(saved_cfg["language"], "zh-CN");
    assert_eq!(saved_cfg["mode"], "Dark");
    {
        let db = sandbox.open_db_readonly();
        let completed: bool = db
            .query_row("SELECT EXISTS(SELECT 1 FROM onboarding)", [], |r| r.get(0))
            .expect("query onboarding table");
        assert!(completed, "onboarding completion should be persisted");
    }

    // 第二次冷重启：不应再出现欢迎页，直接进入零账户主界面且保持配置
    {
        let app = sandbox.launch();
        app.wait_for_text("尚未添加邮箱");
        assert!(
            !app.has_text("输入邮箱用户名，并选择或输入邮箱域名。"),
            "welcome wizard must not reappear after completed onboarding"
        );
        let status = app.close_and_wait();
        assert!(status.success());
    }
}

/// E2E-02: IMAP + SMTP 全链路收发闭环：
/// 原生向导配置 -> Windows 会话凭据写入 -> 信头同步与按需正文/附件加载 -> 中文检索 ->
/// IMAP IDLE 实时新信推送 -> 回复发信 -> SMTP 落盘校验与 IMAP Sent 已发送副本补存 -> 冷重启离线缓存读取。
#[test]
fn e2e_02_imap_smtp_full_cycle_search_idle_reply_and_sent_copy() {
    let _guard = lock_e2e();
    let sandbox = E2eSandbox::new("e2e_02_imap_smtp");
    let email = "alice@example.org";
    let password = "e2e-app-secret-2026";
    sandbox.cluster.add_account(email, password);

    sandbox.cluster.deliver_imap(
        email,
        "INBOX",
        sample_plain_eml(
            "msg-1@example.org",
            "设计组 <design@example.org>",
            email,
            "新版界面评审邀请",
            "周五下午两点进行桌面端原型评审，请准时参加。",
        ),
    );
    sandbox.cluster.deliver_imap(
        email,
        "INBOX",
        sample_attachment_eml(
            "msg-2@example.org",
            "财务中心 <billing@trip.example>",
            email,
            "12月差旅电子发票",
            "您申请的电子发票金额 1280 元已开具，请核对附件行程单。",
            "行程单.pdf",
            b"%PDF-1.4 synthetic-e2e-itinerary",
        ),
    );

    let vault_key: String;
    {
        let app = sandbox.launch();
        app.complete_manual_wizard(
            email,
            password,
            false,
            sandbox.cluster.imap_port,
            sandbox.cluster.smtp_port,
        );

        // 等待两封邮件同步到统一收件箱列表
        app.wait_for_text("新版界面评审邀请");
        app.wait_for_text("12月差旅电子发票");

        // 核验账户配置与 Windows 凭据管理器中的会话级凭据均已真实写入
        vault_key = {
            let db = sandbox.open_db_readonly();
            let cfg_json: String = db
                .query_row("SELECT config FROM profiles LIMIT 1", [], |r| r.get(0))
                .expect("load saved profile");
            let cfg: serde_json::Value = serde_json::from_str(&cfg_json).unwrap();
            cfg["vault"]
                .as_str()
                .expect("vault key stored in profile")
                .to_owned()
        };
        assert!(
            sandbox.session_credential_exists(&vault_key),
            "Windows Credential Manager must hold session credential for {vault_key}"
        );

        // 中文搜索“电子发票”，验证列表过滤并打开邮件按需下载正文与附件名
        app.set_input("搜索邮件", "电子发票");
        app.wait_until("search narrows list to invoice mail", |nodes| {
            let list_items: Vec<_> = nodes
                .iter()
                .filter(|n| {
                    n.control_type == windows::Win32::UI::Accessibility::UIA_ListItemControlTypeId
                })
                .collect();
            list_items.len() == 1 && list_items[0].name.contains("12月差旅电子发票")
        });

        app.click_containing(ControlKind::ListItem, "12月差旅电子发票");
        app.wait_for_text("电子发票金额 1280 元");
        app.wait_for_text("行程单.pdf");
        app.save_screenshot("search-and-reader");

        // 退出搜索，测试运行期 IMAP IDLE 实时增量推送第 3 封新邮件
        app.click("退出搜索");
        app.wait_for_text("新版界面评审邀请");
        sandbox.cluster.deliver_imap(
            email,
            "INBOX",
            sample_plain_eml(
                "msg-3@example.org",
                "运维通知 <ops@example.org>",
                email,
                "紧急服务器维护通知",
                "今晚 23:00 进行例行网关升级。",
            ),
        );
        app.wait_for_text_within("紧急服务器维护通知", Duration::from_secs(15));

        // 选中发票邮件并点击“回复”，验证收件人、主题自动预填，输入中文回复并发送
        app.click_containing(ControlKind::ListItem, "12月差旅电子发票");
        app.wait_for_text("电子发票金额 1280 元");
        app.click("回复");

        app.wait_for_node(ControlKind::Button, "billing@trip.example");
        assert_eq!(app.read_input("主题"), "回复：12月差旅电子发票");
        app.set_input("正文", "已核对发票金额 1280 元，准予报销。");
        app.save_screenshot("reply-composer");
        app.click("发送");

        // 验证 SMTP 服务端收到完整 MIME 投递
        let submitted = sandbox
            .cluster
            .wait_for_submission(1, Duration::from_secs(12));
        assert_eq!(submitted[0].mail_from, email);
        assert_eq!(submitted[0].rcpt_to, vec!["billing@trip.example"]);
        assert_eq!(submitted[0].subject(), "回复：12月差旅电子发票");
        assert!(
            submitted[0]
                .body_text()
                .contains("已核对发票金额 1280 元，准予报销。")
        );

        // 验证客户端自动通过 IMAP APPEND 将已发送副本补存到服务端 Sent 文件夹
        let start = Instant::now();
        loop {
            let sent_copies = sandbox.cluster.imap_messages(email, "Sent");
            if !sent_copies.is_empty() {
                assert!(
                    sent_copies[0]
                        .flags
                        .iter()
                        .any(|f| f.eq_ignore_ascii_case("\\Seen")),
                    "appended Sent copy should be marked \\Seen"
                );
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(12),
                "timed out waiting for IMAP APPEND to Sent folder"
            );
            thread::sleep(Duration::from_millis(40));
        }

        let status = app.close_and_wait();
        assert!(status.success());
    }

    // 冷重启进程：验证凭据自动读取，本地已缓存邮件直接展示
    {
        let app = sandbox.launch();
        app.wait_for_text("紧急服务器维护通知");
        app.click_containing(ControlKind::ListItem, "12月差旅电子发票");
        app.wait_for_text("电子发票金额 1280 元");
        let status = app.close_and_wait();
        assert!(status.success());
    }
}

/// E2E-03: 邮件整理回写闭环：加星与归档动作通过后台 Worker 同步回 IMAP 服务端（UID STORE & UID MOVE）。
#[test]
fn e2e_03_mail_star_and_archive_replay_to_imap_server() {
    let _guard = lock_e2e();
    let sandbox = E2eSandbox::new("e2e_03_organize");
    let email = "organizer@example.org";
    let password = "organize-secret";
    sandbox.cluster.add_account(email, password);
    sandbox.cluster.deliver_imap(
        email,
        "INBOX",
        sample_plain_eml(
            "org-1@example.org",
            "项目办 <pmo@example.org>",
            email,
            "年度预算审批单",
            "请确认研发部门下季度预算明细并归档留存。",
        ),
    );

    let app = sandbox.launch();
    app.complete_manual_wizard(
        email,
        password,
        false,
        sandbox.cluster.imap_port,
        sandbox.cluster.smtp_port,
    );

    app.wait_for_text("年度预算审批单");
    app.click_containing(ControlKind::ListItem, "年度预算审批单");
    app.wait_for_text("下季度预算明细");

    // 1. 点击“加星”，验证后台 UID STORE +FLAGS (\Flagged) 同步至 IMAP 服务端
    app.click("加星");
    let start = Instant::now();
    loop {
        let inbox_msgs = sandbox.cluster.imap_messages(email, "INBOX");
        if inbox_msgs.len() == 1
            && inbox_msgs[0]
                .flags
                .iter()
                .any(|f| f.eq_ignore_ascii_case("\\Flagged"))
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(12),
            "timed out waiting for \\Flagged to sync to IMAP server"
        );
        thread::sleep(Duration::from_millis(40));
    }

    // 2. 点击“归档”，验证后台 UID MOVE 将邮件从 INBOX 移至 Archive 且保留星标
    app.click("归档");
    let start = Instant::now();
    loop {
        let inbox_msgs = sandbox.cluster.imap_messages(email, "INBOX");
        let archive_msgs = sandbox.cluster.imap_messages(email, "Archive");
        if inbox_msgs.is_empty() && archive_msgs.len() == 1 {
            assert!(
                archive_msgs[0]
                    .flags
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case("\\Flagged")),
                "moved message in Archive must preserve \\Flagged flag"
            );
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(12),
            "timed out waiting for UID MOVE to Archive (inbox={}, archive={})",
            inbox_msgs.len(),
            archive_msgs.len()
        );
        thread::sleep(Duration::from_millis(40));
    }

    // 切换到侧栏“星标”视图，确认归档后的原信依然可通过星标视图检索到
    app.click("星标");
    app.wait_for_text("年度预算审批单");
    app.save_screenshot("archived-starred-view");

    let status = app.close_and_wait();
    assert!(status.success());
}

/// E2E-04: POP3 收取、跨重启 UIDL 去重，以及移除账户彻底清理本机数据与 Windows 凭据（AC-04 / AC-09 / AC-31.2）。
#[test]
fn e2e_04_pop3_uidl_deduplication_and_account_removal_cleans_vault() {
    let _guard = lock_e2e();
    let sandbox = E2eSandbox::new("e2e_04_pop3_lifecycle");
    let email = "popuser@example.org";
    let password = "pop-secret-123";
    sandbox.cluster.add_account(email, password);

    sandbox.cluster.deliver_pop(
        email,
        "uidl-2026-0001",
        sample_plain_eml(
            "pop-1@example.org",
            "周报系统 <weekly@example.org>",
            email,
            "第一周工程简报",
            "POP3 第一封本地副本内容。",
        ),
    );
    sandbox.cluster.deliver_pop(
        email,
        "uidl-2026-0002",
        sample_plain_eml(
            "pop-2@example.org",
            "周报系统 <weekly@example.org>",
            email,
            "第二周工程简报",
            "POP3 第二封本地副本内容。",
        ),
    );

    let vault_key: String;
    {
        let app = sandbox.launch();
        app.complete_manual_wizard(
            email,
            password,
            true,
            sandbox.cluster.pop_port,
            sandbox.cluster.smtp_port,
        );

        app.wait_for_text("第一周工程简报");
        app.wait_for_text("第二周工程简报");

        let db = sandbox.open_db_readonly();
        let count: i64 = db
            .query_row("SELECT count(*) FROM messages", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 2);

        let cfg_json: String = db
            .query_row("SELECT config FROM profiles LIMIT 1", [], |r| r.get(0))
            .unwrap();
        let cfg: serde_json::Value = serde_json::from_str(&cfg_json).unwrap();
        vault_key = cfg["vault"].as_str().unwrap().to_owned();
        assert!(sandbox.session_credential_exists(&vault_key));

        let status = app.close_and_wait();
        assert!(status.success());
    }

    // 在服务端保留前两封旧 UIDL 邮件的同时追加第 3 封新 UIDL 邮件，重启客户端核验增量去重
    sandbox.cluster.deliver_pop(
        email,
        "uidl-2026-0003",
        sample_plain_eml(
            "pop-3@example.org",
            "周报系统 <weekly@example.org>",
            email,
            "第三周工程简报",
            "POP3 新增第三封邮件。",
        ),
    );

    {
        let app = sandbox.launch();
        app.wait_for_text("第三周工程简报");

        {
            let db = sandbox.open_db_readonly();
            let count: i64 = db
                .query_row("SELECT count(*) FROM messages", [], |r| r.get(0))
                .unwrap();
            assert_eq!(
                count, 3,
                "existing UIDLs must not be re-imported on restart"
            );
        }

        // 进入设置 -> 账户管理 -> 移除该 POP3 账户，核验进入零账户空态且凭据被删除
        app.click("设置");
        app.click("账户管理");
        app.click_containing(ControlKind::Button, "移除账户");
        // 点击后弹出“确认移除账户？”对话框，再点击其中的“移除账户”确认
        app.wait_for_text("确认移除账户？");
        app.click("移除账户");

        app.wait_for_text("尚未添加邮箱");
        assert!(
            !sandbox.session_credential_exists(&vault_key),
            "account removal must delete the credential from Windows Credential Manager"
        );

        let status = app.close_and_wait();
        assert!(status.success());
    }
}

/// E2E-05: 系统集成闭环：
/// `--tray` 静默启动无可见窗口 -> 单实例转发打开本地 `.eml` 唤醒窗口 ->
/// 单实例转发 `mailto:` 链接预填并真实发信 -> `to_tray=true` 关闭至托盘驻留并二次唤醒（AC-16 / AC-18）。
#[test]
fn e2e_05_tray_launch_and_single_instance_eml_mailto_forwarding() {
    let _guard = lock_e2e();
    let sandbox = E2eSandbox::new("e2e_05_single_instance");
    let email = "sender@example.org";
    let password = "tray-secret-password";
    sandbox.cluster.add_account(email, password);

    // 先完成账户接入，并将关闭行为设置为“最小化到托盘”（to_tray = true）
    {
        let app = sandbox.launch();
        app.complete_manual_wizard(
            email,
            password,
            false,
            sandbox.cluster.imap_port,
            sandbox.cluster.smtp_port,
        );
        app.wait_for_node(ControlKind::Button, "写邮件");
        let status = app.close_and_wait();
        assert!(status.success());
    }

    let mut cfg = sandbox.read_window_json();
    cfg["to_tray"] = serde_json::Value::Bool(true);
    sandbox.write_window_json(cfg);

    // 1. 以 `--tray` 静默启动主进程：进程驻留，初始无可见窗口
    let mut app = sandbox.launch_tray();
    assert!(
        !app.has_visible_window(),
        "`posta.exe --tray` must keep main window hidden initially"
    );

    // 2. 启动第二个进程打开仓库内置样信 `assets/mail/trip.eml`，验证转发退出且主窗口唤醒展示只读样信
    let trip_eml = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .join("mail")
        .join("trip.eml");
    let forward_eml_status = sandbox.forward_args([trip_eml.as_os_str()]);
    assert!(forward_eml_status.success());

    app.attach_visible_window(Duration::from_secs(12));
    app.wait_for_text("本地邮件 · 只读");
    app.wait_for_text("冬日徒步活动报名成功");
    app.wait_for_text("天目山");
    app.save_screenshot("forwarded-local-eml");

    // 3. 启动第三个进程传入含加号、抄送、中文主题与多行正文的 `mailto:` 链接
    let mailto = "mailto:partner+vip%40example.org?cc=lead%40example.org&subject=%E5%90%88%E5%90%8C%E7%A1%AE%E8%AE%A4&body=%E8%AF%B7%E6%9F%A5%E6%94%B6%E9%99%84%E4%BB%B6";
    let forward_mailto_status = sandbox.forward_args([mailto]);
    assert!(forward_mailto_status.success());

    app.wait_for_node(ControlKind::Button, "partner+vip@example.org");
    app.wait_for_node(ControlKind::Button, "lead@example.org");
    assert_eq!(app.read_input("主题"), "合同确认");
    assert!(app.read_input("正文").contains("请查收附件"));

    // 直接点击“发送”，验证由 `mailto:` 转发唤起的邮件通过 SMTP 成功投递给收件人与抄送人
    app.click("发送");
    let submitted = sandbox
        .cluster
        .wait_for_submission(1, Duration::from_secs(12));
    assert_eq!(submitted[0].mail_from, email);
    assert_eq!(
        submitted[0].rcpt_to,
        vec!["partner+vip@example.org", "lead@example.org"]
    );
    assert_eq!(submitted[0].subject(), "合同确认");

    // 4. 在 `to_tray = true` 下向主窗口发送 WM_CLOSE：窗口应隐藏到托盘但进程继续存活；
    //    随后无参启动新实例应将主窗口再次唤醒到前台。
    app.close_to_tray();
    let wake_status = sandbox.forward_args(std::iter::empty::<&str>());
    assert!(wake_status.success());
    app.attach_visible_window(Duration::from_secs(12));
    app.wait_for_node(ControlKind::Button, "写邮件");
}

/// 轮询直到条件成立；超时的失败信息带上说明，不依赖界面状态。
fn wait_for(description: &str, timeout: Duration, mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(
            start.elapsed() < timeout,
            "timed out waiting for {description}"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

/// 发一封邮件并等待服务端收到指定数量的提交。
fn send_and_wait(
    app: &support::driver::PostaApp<'_>,
    cluster: &support::mail_server::MailCluster,
    to: &str,
    subject: &str,
    expected_submissions: usize,
) -> Vec<support::mail_server::SubmittedMail> {
    app.compose(to, subject, "请核对后回复。");
    app.click("发送");
    cluster.wait_for_submission(expected_submissions, Duration::from_secs(12))
}

/// E2E-06: 多账户故障隔离（AC-01）：两个 IMAP 账户加一个 POP3 账户，其中一个 IMAP 账户的授权码在服务端失效。
/// 仅该账户提示认证失败，其余账户继续收信；冷重启后故障状态依旧。在账户设置中更新有效凭据后，
/// 该账户随即补齐缺出的邮件，旧邮件不重复，旧凭据键被新键替换。
#[test]
fn e2e_06_one_account_auth_failure_is_isolated_and_recovers_after_credential_update() {
    let _guard = lock_e2e();
    let sandbox = E2eSandbox::new("e2e_06_fault_isolation");
    let cluster = &sandbox.cluster;
    let broken = "alpha@example.org";
    let healthy = "bravo@example.org";
    let pop = "charlie@example.org";
    cluster.add_account(broken, "alpha-secret");
    cluster.add_account(healthy, "bravo-secret");
    cluster.add_account(pop, "charlie-secret");
    for (account, sender, subject, body) in [
        (
            broken,
            "项目办 <pmo@example.org>",
            "旧版预算表",
            "上一季度的预算表。",
        ),
        (
            healthy,
            "研发部 <rd@example.org>",
            "旧版排期表",
            "上一季度的排期。",
        ),
    ] {
        cluster.deliver_imap(
            account,
            "INBOX",
            sample_plain_eml("old@example.org", sender, account, subject, body),
        );
    }
    cluster.deliver_pop(
        pop,
        "uidl-old",
        sample_plain_eml(
            "old@example.org",
            "周报 <weekly@example.org>",
            pop,
            "旧版周报",
            "上周周报。",
        ),
    );
    let implicit_tls = SmtpSetup {
        port: cluster.smtp_port,
        starttls: false,
    };
    let auth_failed = "认证失败，请核对用户名和授权码，确认已开启邮箱服务";

    let old_key;
    {
        let app = sandbox.launch();
        app.complete_manual_wizard(
            broken,
            "alpha-secret",
            false,
            cluster.imap_port,
            cluster.smtp_port,
        );
        app.wait_for_text("旧版预算表");
        app.add_account(healthy, "bravo-secret", false, implicit_tls);
        app.wait_for_text("旧版排期表");
        app.add_account(pop, "charlie-secret", true, implicit_tls);
        app.wait_for_text("旧版周报");

        // 服务端轮换 alpha 的授权码并断开其现有会话，同时给三个账户各投一封新信
        old_key = sandbox.vault_key(broken);
        cluster.set_password(broken, "alpha-rotated");
        for (account, sender, subject, body) in [
            (
                broken,
                "项目办 <pmo@example.org>",
                "新版预算表",
                "本季度的预算表。",
            ),
            (
                healthy,
                "研发部 <rd@example.org>",
                "新版排期表",
                "本季度的排期。",
            ),
        ] {
            cluster.deliver_imap(
                account,
                "INBOX",
                sample_plain_eml("new@example.org", sender, account, subject, body),
            );
        }
        cluster.deliver_pop(
            pop,
            "uidl-new",
            sample_plain_eml(
                "new@example.org",
                "周报 <weekly@example.org>",
                pop,
                "新版周报",
                "本周周报。",
            ),
        );

        // 只有 alpha 出错：标题栏汇总 1 个账户异常
        app.wait_for_node(ControlKind::Button, "1 个账户异常");
        // 断开现有会话可能先被记为网络错误并退避 10 秒，重试登录后才得到认证失败，所以放宽等待
        app.wait_for_text_within(auth_failed, Duration::from_secs(30));

        // 汇总恰好是 1 个账户异常，且没有其他类型的错误说明。
        // 阅读区会为选中的邮件再显示一次同样的认证失败说明，所以不按出现次数断言。
        let attention: Vec<_> = app
            .snapshots()
            .into_iter()
            .filter(|node| {
                ControlKind::Button.matches(node.control_type) && node.name.ends_with("个账户异常")
            })
            .map(|node| node.name)
            .collect();
        assert_eq!(attention, ["1 个账户异常"]);
        assert!(!app.has_text("无法连接"));

        // 其余账户照常收信：bravo 由 IDLE 推送，POP3 账户在手动同步后取到新信
        app.wait_for_text_within("新版排期表", Duration::from_secs(15));
        app.click("立即同步 · F5");
        app.wait_for_text("新版周报");
        assert!(
            !app.has_text("新版预算表"),
            "the revoked account must not receive mail"
        );
        app.save_screenshot("auth-failure-isolated");

        let status = app.close_and_wait();
        assert!(status.success());
    }

    // 脱敏诊断日志记录了认证失败，且不含地址与授权码
    let logs = sandbox.diagnostic_logs();
    assert!(
        logs.contains(r#""phase":"ImapSync","error":"Auth""#),
        "diagnostics should record the authentication failure: {logs}"
    );
    assert!(!logs.contains(broken) && !logs.contains("alpha-secret"));

    // 冷重启后故障状态依旧：应用启动即重新登录，再次收到认证失败
    let app = sandbox.launch();
    app.wait_for_node(ControlKind::Button, "1 个账户异常");
    app.wait_for_text("旧版预算表");
    app.wait_for_text("新版排期表");
    app.wait_for_text("新版周报");

    // 在账户设置中更新有效授权码：测试连接通过后保存
    app.open_account_settings(broken);
    app.set_input("收信密码或授权码", "alpha-rotated");
    app.run_connection_test();
    app.save_tested_account(false);

    // alpha 的同步随即恢复，补齐缺出的那封新信，旧邮件不重复
    app.wait_for_text("新版预算表");
    let alpha = sandbox.account_id(broken).unwrap();
    assert_eq!(sandbox.message_count(&alpha), 2);

    // 新凭据写入新的凭据键，旧键被删除
    let new_key = sandbox.vault_key(broken);
    assert_ne!(new_key, old_key);
    assert!(sandbox.session_credential_exists(&new_key));
    assert!(!sandbox.session_credential_exists(&old_key));

    app.wait_for_node(ControlKind::Button, "全部已同步");
    app.save_screenshot("recovered-after-credential-update");
    let status = app.close_and_wait();
    assert!(status.success());
}

/// E2E-07: 逐地址提交（AC-06）：同一封邮件发给三个地址，服务端对 A 返回 250、对 B 返回 450、对 C 返回 550。
/// 本轮只向 A 提交正文；B 按退避自动重试，A 不被重复提交；C 保留原因等待处理。
/// “仅重试失败地址”后下一轮信封只含 C；全部地址被拒时不发正文。
#[test]
fn e2e_07_mixed_recipient_results_retry_only_failed_addresses() {
    let _guard = lock_e2e();
    let sandbox = E2eSandbox::new("e2e_07_mixed_recipients");
    let cluster = &sandbox.cluster;
    let owner = "owner@example.org";
    let (ok, temp, perm) = ("ok@example.org", "temp@example.org", "perm@example.org");
    cluster.add_account(owner, "owner-secret");
    cluster.set_rcpt_status(temp, 450);
    cluster.set_rcpt_status(perm, 550);
    let subject = "预算复核";

    let app = sandbox.launch();
    app.complete_manual_wizard(
        owner,
        "owner-secret",
        false,
        cluster.imap_port,
        cluster.smtp_port,
    );

    // 第一轮：只有通过 RCPT TO 的地址进入正文提交
    let submitted = send_and_wait(&app, cluster, &format!("{ok}, {temp}, {perm}"), subject, 1);
    assert_eq!(submitted[0].rcpt_to, vec![ok]);
    assert_eq!(submitted[0].subject(), subject);

    // 逐地址状态各自落盘
    let rows = || sandbox.recipients_of(subject);
    wait_for("mixed recipient states", Duration::from_secs(12), || {
        let current = rows();
        current.len() == 3
            && current[0].state == "submitted"
            && current[1].state == "queued"
            && current[1].code == Some(450)
            && current[2].state == "failed"
            && current[2].code == Some(550)
    });
    let current = rows();
    let addresses: Vec<_> = current.iter().map(|row| row.address.as_str()).collect();
    assert_eq!(addresses, [ok, temp, perm]);
    let attempts: Vec<_> = current.iter().map(|row| row.attempts).collect();
    assert_eq!(attempts, [1, 1, 1]);

    // 发件箱按任务汇总各类结果，展开后逐地址显示状态与原因
    app.click("发件箱");
    app.click_until("查看结果", |app| {
        app.has_text("发件人 · owner@example.org")
    });
    app.wait_for_text("已提交 1 · 待重试 1 · 失败 1");
    app.wait_for_text("450 · 临时拒绝 · ");
    app.wait_for_text("550 · 请核对收件地址或邮箱状态");
    app.save_screenshot("mixed-recipient-results");

    // B 在约 10 秒后自动进行第 2 次尝试；A 与 C 都不再进入本轮信封
    wait_for(
        "automatic retry of the temporary failure",
        Duration::from_secs(20),
        || rows()[1].attempts >= 2,
    );
    assert_eq!(rows()[0].attempts, 1);
    assert_eq!(
        rows()[2].attempts,
        1,
        "a permanent rejection is never retried automatically"
    );
    assert_eq!(
        cluster.submitted_mails().len(),
        1,
        "a round whose recipients are all rejected sends no DATA"
    );

    // C 的拒绝已解除：“仅重试失败地址”后下一轮信封只含 C
    cluster.set_rcpt_status(perm, 250);
    app.click("仅重试失败地址");
    let resent = cluster.wait_for_submission(2, Duration::from_secs(12));
    assert_eq!(resent[1].rcpt_to, vec![perm]);
    assert_eq!(
        rows()[0].attempts,
        1,
        "a submitted address never re-enters the envelope"
    );
    wait_for("retried address submitted", Duration::from_secs(12), || {
        rows()[2].state == "submitted"
    });

    // 仍在重试的 B 可以单独取消，确认框点名要取消的地址
    app.click("取消此地址");
    app.wait_for_text("将取消向 temp@example.org 发送这封邮件。");
    app.click("确认取消");
    wait_for("pending address cancelled", Duration::from_secs(12), || {
        rows()[1].state == "cancelled"
    });
    app.wait_for_text("没有待处理的发送任务");

    // 全部地址被拒时不发正文：任务保留失败原因
    cluster.set_rcpt_status(ok, 550);
    let data_events = || {
        cluster
            .smtp_events()
            .iter()
            .filter(|event| matches!(event, SmtpEvent::Data { .. }))
            .count()
    };
    let before = data_events();
    app.compose(ok, "全部被拒", "这一封没有任何地址被接受。");
    app.click("发送");
    wait_for(
        "rejected address marked failed",
        Duration::from_secs(12),
        || sandbox.recipients_of("全部被拒")[0].state == "failed",
    );
    assert_eq!(
        data_events(),
        before,
        "no DATA without an accepted recipient"
    );
    assert_eq!(cluster.submitted_mails().len(), 2);

    // 发件箱仍留有失败的任务：关闭时应用先询问如何处理队列，保留后退出
    let status = app.close_keep_queue_and_wait();
    assert!(status.success());
}

/// E2E-07b（慢，默认忽略）：持续 4xx 的地址在首次尝试后最多自动重试 3 次，用完后转为失败并提示手动处理；
/// 退避等待期间冷重启不重置次数。退避为 10、20、40 秒，按真实时间等待。
#[test]
#[ignore = "约 80 秒：等待真实退避的 3 次自动重试用完"]
fn e2e_07b_exhausted_automatic_retries_survive_a_restart() {
    let _guard = lock_e2e();
    let sandbox = E2eSandbox::new("e2e_07b_retry_exhaustion");
    let cluster = &sandbox.cluster;
    let owner = "patient@example.org";
    let temp = "always-temp@example.org";
    let subject = "持续临时拒绝";
    cluster.add_account(owner, "owner-secret");
    cluster.set_rcpt_status(temp, 450);
    let rows = || sandbox.recipients_of(subject);

    {
        let app = sandbox.launch();
        app.complete_manual_wizard(
            owner,
            "owner-secret",
            false,
            cluster.imap_port,
            cluster.smtp_port,
        );
        app.compose(temp, subject, "这一封的收件人始终临时拒绝。");
        app.click("发送");
        wait_for("first attempt recorded", Duration::from_secs(12), || {
            rows()[0].attempts == 1
        });

        // 第 1 次自动重试后、下一次退避到期前冷重启；发件箱仍有排队任务，保留队列后退出
        wait_for("first automatic retry", Duration::from_secs(20), || {
            rows()[0].attempts == 2
        });
        let status = app.close_keep_queue_and_wait();
        assert!(status.success());
    }

    let app = sandbox.launch();
    app.wait_for_node(ControlKind::Button, "写邮件");

    // 重启继承计数：又自动重试 2 次后用完额度，转为失败
    wait_for(
        "automatic retries exhausted after restart",
        Duration::from_secs(75),
        || rows()[0].state == "failed",
    );
    assert_eq!(rows()[0].attempts, 4, "first attempt plus three retries");
    assert_eq!(rows()[0].code, Some(450));
    assert!(cluster.submitted_mails().is_empty());

    app.click("发件箱");
    app.click_until("查看结果", |app| {
        app.has_text("发件人 · patient@example.org")
    });
    app.wait_for_text("450 · 自动重试次数已用完");
    app.wait_for_text("仅重试失败地址");
    app.save_screenshot("retries-exhausted");

    let status = app.close_keep_queue_and_wait();
    assert!(status.success());
}

/// E2E-08: 缺少 UIDL 的 POP3 服务器（AC-11）：连接测试明确说明无法自动增量收取，
/// 只提供“取消”与“改用 IMAP”，不能保存；“改用 IMAP”保留地址、登录名与发信配置，
/// 重填收信服务器后即可按 IMAP 正常接入。
#[test]
fn e2e_08_pop3_without_uidl_explains_and_switches_to_imap() {
    let _guard = lock_e2e();
    let sandbox = E2eSandbox::new("e2e_08_pop3_uidl_missing");
    let cluster = &sandbox.cluster;
    let email = "uidlless@example.org";
    cluster.add_account(email, "uidl-secret");
    cluster.set_pop_uidl(email, false);
    cluster.deliver_imap(
        email,
        "INBOX",
        sample_plain_eml(
            "u-1@example.org",
            "档案室 <archive@example.org>",
            email,
            "改用 IMAP 后的首封信",
            "这封信通过 IMAP 收取。",
        ),
    );

    let app = sandbox.launch();
    app.open_manual_setup();
    app.fill_manual_setup(
        email,
        "uidl-secret",
        true,
        cluster.pop_port,
        SmtpSetup {
            port: cluster.smtp_port,
            starttls: false,
        },
    );
    app.run_connection_test();

    // 结果页：标题与原因明确，没有保存或开始收取的入口
    app.wait_for_text("无法自动增量收取");
    app.wait_for_text("缺少有效 UIDL");
    app.wait_for_text("此 POP3 服务器缺少有效 UIDL，无法可靠区分已下载的邮件。");
    for missing in ["保存并同步", "仅保存收信", "开始收取", "返回修改"] {
        assert!(
            !app.has_node(ControlKind::Button, missing),
            "{missing:?} must not be offered without UIDL"
        );
    }
    app.save_screenshot("uidl-missing");

    // 改用 IMAP：回到设置表单，收信端口重置为 993、主机需重填；登录名与发信配置保留
    app.click("改用 IMAP");
    app.wait_for_text("手动配置");
    assert_eq!(app.read_input("收信 · IMAP · 端口"), "993");
    assert_eq!(app.read_input("收信 · IMAP · 服务器"), "");
    assert_eq!(
        app.read_input("收信 · IMAP · 登录用户名"),
        email,
        "the login name carries over"
    );
    assert_eq!(
        app.read_input("发信 · SMTP · 端口"),
        cluster.smtp_port.to_string(),
        "the sending endpoint carries over"
    );
    app.set_input("收信 · IMAP · 服务器", "localhost");
    app.set_input("收信 · IMAP · 端口", &cluster.imap_port.to_string());
    app.run_connection_test();
    app.save_tested_account(false);
    app.wait_for_text("改用 IMAP 后的首封信");

    // 账户以 IMAP 保存，且只保存了这一个账户
    let db = sandbox.open_db_readonly();
    let profiles: i64 = db
        .query_row("SELECT count(*) FROM profiles", [], |row| row.get(0))
        .unwrap();
    assert_eq!(profiles, 1);
    let config: String = db
        .query_row("SELECT config FROM profiles", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&config).unwrap()["pop"],
        false
    );

    let status = app.close_and_wait();
    assert!(status.success());
}

/// E2E-09: 发信加密（AC-12）：强制 STARTTLS 的发信端点经升级后的连接提交邮件；
/// 服务器不提供 STARTTLS 时，向导在认证前停止并指出端点，收信不受影响，可仅保存收信，
/// 之后通过“补全发信配置”恢复为可发信账户。
#[test]
fn e2e_09_starttls_submission_and_abort_before_credentials_on_downgrade() {
    let _guard = lock_e2e();
    let sandbox = E2eSandbox::new("e2e_09_starttls");
    let cluster = &sandbox.cluster;
    let secure = "tls@example.org";
    let downgrade = "downgrade@example.org";
    cluster.add_account(secure, "tls-secret");
    cluster.add_account(downgrade, "down-secret");
    let starttls = SmtpSetup {
        port: cluster.smtp_starttls_port,
        starttls: true,
    };
    let auth_transports = || {
        cluster
            .smtp_events()
            .iter()
            .filter_map(|event| match event {
                SmtpEvent::Auth { transport, .. } => Some(*transport),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    let app = sandbox.launch();
    // 加密方式下拉的选项名固定带 587，选中后会改写端口，所以驱动先选加密方式再填端口
    app.complete_manual_wizard_with(secure, "tls-secret", false, cluster.imap_port, starttls);

    // 经升级后的连接提交；凭据只出现在 STARTTLS 通道上
    let submitted = send_and_wait(&app, cluster, "peer@example.org", "STARTTLS 提交", 1);
    assert_eq!(submitted[0].rcpt_to, vec!["peer@example.org"]);
    assert_eq!(submitted[0].subject(), "STARTTLS 提交");
    assert!(auth_transports().contains(&SmtpTransport::StartTls));
    assert!(!auth_transports().contains(&SmtpTransport::Plain));

    // 降级防护：把强制 STARTTLS 指向不提供升级的明文服务器
    app.open_add_account_wizard();
    app.fill_manual_setup(
        downgrade,
        "down-secret",
        false,
        cluster.imap_port,
        SmtpSetup {
            port: cluster.smtp_plain_port,
            starttls: true,
        },
    );
    app.run_connection_test();
    app.wait_for_text("无法建立安全连接");
    app.wait_for_text("发信待配置");
    app.wait_for_text("，已在认证前停止连接。");
    assert!(!app.has_node(ControlKind::Button, "保存并同步"));

    // 收信不受影响：收信行显示已连接、加密连接与认证通过；凭据从未经明文连接发出
    app.wait_for_text("已连接");
    app.wait_for_text("加密连接与认证通过");
    app.save_screenshot("starttls-unavailable");
    assert!(
        !auth_transports().contains(&SmtpTransport::Plain),
        "credentials must never be sent over a plaintext connection"
    );

    // 仅保存收信后，侧栏说明发信待配置并提供补全入口
    app.click_until("仅保存收信", |app| {
        app.has_node(ControlKind::Button, "补全发信配置")
    });
    app.click("补全发信配置");
    app.wait_for_text("手动配置");
    app.set_input(
        "发信 · SMTP · 端口",
        &cluster.smtp_starttls_port.to_string(),
    );
    app.run_connection_test();
    app.save_tested_account(false);
    app.wait_until("sending is configured again", |nodes| {
        !nodes.iter().any(|node| node.name == "发信待配置")
    });

    let status = app.close_and_wait();
    assert!(status.success());
}

/// E2E-10: 运行中失去 UIDL（AC-11）：已接入的 POP3 账户在服务器不再提供 UIDL 后停止自动收取，
/// 侧栏说明原因并提供“改用 IMAP”；从该入口另建 IMAP 账户后，原 POP3 账户与本地邮件保留。
#[test]
fn e2e_10_pop3_uidl_loss_at_runtime_offers_imap_and_keeps_local_mail() {
    let _guard = lock_e2e();
    let sandbox = E2eSandbox::new("e2e_10_uidl_runtime");
    let cluster = &sandbox.cluster;
    let email = "later@example.org";
    cluster.add_account(email, "later-secret");
    cluster.deliver_pop(
        email,
        "uidl-a",
        sample_plain_eml(
            "p-old@example.org",
            "周报 <weekly@example.org>",
            email,
            "已有周报",
            "通过 POP3 收取的本地副本。",
        ),
    );
    cluster.deliver_imap(
        email,
        "INBOX",
        sample_plain_eml(
            "i-1@example.org",
            "档案室 <archive@example.org>",
            email,
            "IMAP 首封信",
            "这封信通过 IMAP 收取。",
        ),
    );

    let app = sandbox.launch();
    app.complete_manual_wizard(
        email,
        "later-secret",
        true,
        cluster.pop_port,
        cluster.smtp_port,
    );
    app.wait_for_text("已有周报");

    // 服务器随后停用 UIDL：下一次收取被拒绝，自动增量收取随之停止
    cluster.set_pop_uidl(email, false);
    app.click("立即同步 · F5");
    app.wait_for_text("无法自动增量收取");
    app.wait_for_node(ControlKind::Button, "改用 IMAP");
    app.save_screenshot("uidl-missing-at-runtime");

    // 从侧栏入口改用 IMAP：说明将另建账户，收信端口重置为 993
    app.click("改用 IMAP");
    app.wait_for_text("将另建 IMAP 账户，原 POP3 账户和本地邮件会保留。");
    assert_eq!(app.read_input("收信 · IMAP · 端口"), "993");
    app.set_input("收信密码或授权码", "later-secret");
    app.set_input("收信 · IMAP · 服务器", "localhost");
    app.set_input("收信 · IMAP · 端口", &cluster.imap_port.to_string());
    app.run_connection_test();
    app.save_tested_account(false);
    app.wait_for_text("IMAP 首封信");

    // 原 POP3 账户及其本地邮件保留：现在有一个 POP3 账户和一个 IMAP 账户
    app.wait_for_text("已有周报");
    let db = sandbox.open_db_readonly();
    let mut stmt = db.prepare("SELECT config FROM profiles").unwrap();
    let pop_flags: Vec<bool> = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .flatten()
        .map(|config| {
            serde_json::from_str::<serde_json::Value>(&config).unwrap()["pop"]
                .as_bool()
                .unwrap()
        })
        .collect();
    assert_eq!(pop_flags.len(), 2);
    assert_eq!(pop_flags.iter().filter(|pop| **pop).count(), 1);

    let status = app.close_and_wait();
    assert!(status.success());
}
