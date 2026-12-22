pub fn subject(raw: &str) -> &str {
    if raw.is_empty() {
        crate::i18n::label!("mail-no-subject")
    } else {
        raw
    }
}

pub fn attachment_name(raw: &str) -> &str {
    if raw.is_empty() {
        crate::i18n::label!("mail-attachment")
    } else {
        raw
    }
}

/// Local POP folders have fixed storage keys. IMAP names belong to the server.
pub fn folder_name(name: &str, pop: bool) -> String {
    match name {
        "INBOX" => crate::i18n::label!("folder-inbox").into(),
        "归档" if pop => crate::i18n::label!("archive").into(),
        "回收站" if pop => crate::i18n::label!("trash-folder").into(),
        "垃圾邮件" if pop => crate::i18n::label!("junk").into(),
        _ if pop => name.to_owned(),
        _ => crate::sync::decode_folder(name),
    }
}

pub const APP: &str = "Posta";

pub fn tray_summary(unread: usize) -> String {
    crate::i18n::message("tray-summary")
        .arg("unread", unread)
        .to_string()
}

pub fn tray_tooltip(unread: usize, due: usize, failed: usize) -> String {
    let summary = crate::i18n::message("tray-due")
        .arg("summary", tray_summary(unread))
        .arg("due", due)
        .to_string();
    if failed == 0 {
        summary
    } else {
        crate::i18n::message("tray-failures")
            .arg("summary", summary)
            .arg("count", failed)
            .to_string()
    }
}

pub fn move_address_to(label: &str) -> String {
    crate::i18n::message("move-address-to")
        .arg("label", label)
        .to_string()
}
pub const MANUAL_PROTOCOLS: &str = "IMAP / POP3";
pub fn starttls(port: u16) -> String {
    crate::i18n::message("starttls-port")
        .arg("port", port.to_string())
        .to_string()
}
pub fn connect_provider(name: &str) -> String {
    crate::i18n::message("connect-provider")
        .arg("name", name)
        .to_string()
}
pub fn sync_ranges() -> [(u32, &'static str); 4] {
    [
        (30, crate::i18n::label!("last-30-days")),
        (90, crate::i18n::label!("last-90-days")),
        (365, crate::i18n::label!("last-year")),
        (0, crate::i18n::label!("all-items")),
    ]
}
pub fn receive_intervals() -> [(u32, &'static str); 6] {
    [
        (0, crate::i18n::label!("immediate-receive")),
        (1, crate::i18n::label!("every-minute")),
        (5, crate::i18n::label!("every-five")),
        (15, crate::i18n::label!("every-fifteen")),
        (30, crate::i18n::label!("every-thirty")),
        (u32::MAX, crate::i18n::label!("manual-only")),
    ]
}

pub fn pop_pending(count: usize) -> String {
    crate::i18n::message("pop-pending-count")
        .arg("count", count)
        .to_string()
}

pub fn connection_tls_target(account: &str, name: &str, host: &str, port: u16) -> String {
    crate::i18n::message("connection-tls-target")
        .arg("account", account)
        .arg("name", name)
        .arg("host", host)
        .arg("port", port.to_string())
        .to_string()
}

pub fn message_count(count: i64) -> String {
    crate::i18n::message("message-count")
        .arg("count", count)
        .to_string()
}

pub fn export_count(count: i64) -> String {
    crate::i18n::message("export-count")
        .arg("count", count)
        .to_string()
}

pub fn cache_scope(mail: &str, logs: &str) -> String {
    crate::i18n::message("cache-scope")
        .arg("mail", mail)
        .arg("logs", logs)
        .to_string()
}

pub fn mail_counts(u: &crate::storage::Usage) -> String {
    crate::i18n::message("mail-counts")
        .arg("local", u.local)
        .arg("drafts", u.drafts)
        .arg("sent", u.sent)
        .arg("pending", u.pending)
        .arg("tags", u.tags)
        .arg("reminders", u.reminders)
        .to_string()
}

pub fn group_conflict(name: &str) -> String {
    crate::i18n::message("group-conflict")
        .arg("name", name)
        .to_string()
}

pub fn delete_group_title(name: &str) -> String {
    crate::i18n::message("delete-group-title")
        .arg("name", name)
        .to_string()
}

pub fn trash_countdown(count: usize, seconds: i64) -> String {
    crate::i18n::message("trash-countdown")
        .arg("count", count)
        .arg("seconds", seconds)
        .to_string()
}

pub fn trash_undone(removed: usize, total: usize) -> String {
    if removed == total {
        crate::i18n::message("trash-undone")
            .arg("count", removed)
            .to_string()
    } else {
        crate::i18n::message("trash-partial")
            .arg("removed", removed)
            .arg("changed", total - removed)
            .to_string()
    }
}

pub fn reminder_groups() -> [&'static str; 5] {
    [
        crate::i18n::label!("due-now"),
        crate::i18n::label!("later-today"),
        crate::i18n::label!("in-future"),
        crate::i18n::label!("completed"),
        crate::i18n::label!("paused"),
    ]
}

pub fn selected_count(count: usize) -> String {
    crate::i18n::message("selected-count")
        .arg("count", count)
        .to_string()
}

pub fn batch_title(count: usize) -> String {
    crate::i18n::message("batch-title")
        .arg("count", count)
        .to_string()
}

pub fn select_message(account: &str, subject: &str) -> String {
    crate::i18n::message("select-message")
        .arg("account", account)
        .arg("subject", subject)
        .to_string()
}

pub const REPLY_PREFIX: &str = "回复：";
pub const FWD_PREFIX: &str = "转发：";
pub const ACCOUNT_NAMES: [&str; 3] = ["生活", "工作", "订阅"];
pub const ADDRESSES: [&str; 3] = ["mu@example.org", "mu@studio.example", "mu@news.example"];
pub const SAMPLE_PREVIEW: [&str; 7] = [
    "从东门出发，沿河骑到湖边公园。路线见附件。",
    "沐言，设计组这周完成了新版原型，想跟你确认一下评审安排。",
    "您申请的 12 月行程电子发票已开具，请查收附件。",
    "本期精选 6 个提升阅读体验的排版细节。",
    "新版配色很好看，我把几处细节调整写在批注里了。",
    "路线与集合地点已确认，记得准备好防风外套。",
    "本次登录验证码五分钟内有效。",
];

#[cfg(test)]
pub use expectations::*;

#[cfg(test)]
mod expectations {
    pub const STARTUP_CONFLICT: &str = "登录启动项已被其他程序占用，请检查 Windows 启动设置。";
    pub const BAD_MAIL: &str = "无法识别邮件，请选择有效的 EML 文件。";
    pub const READ_FAILED: &str = "读取邮件失败，请检查文件是否可用。";
    pub const CANCEL: &str = "取消";
    pub const NEW: &str = "写邮件";
    pub const RESUME: &str = "继续编辑";
    pub const MINIMIZE: &str = "收起编辑器";
    pub const TO: &str = "收件人";
    pub const REMOVE_ADDRESS: &str = "移除地址";
    pub const EDIT_ADDRESS: &str = "编辑地址";
    pub const SUBJECT: &str = "主题";
    pub const BODY: &str = "正文";
    pub const ATTACH: &str = "添加附件";
    pub const REMOVE: &str = "移除附件";
    pub const STARS: &str = "星标";
    pub const INBOX: &str = "全部收件箱";
    pub const ACCOUNTS: &str = "账户";
    pub const SWITCH_IMAP: &str = "改用 IMAP";
    pub const CONNECTED: &str = "已连接";
    pub const SMTP_PENDING: &str = "发信待配置";
    pub const CHECKING_SMTP: &str = "正在验证发信身份…";
    pub const SMTP_SEND: &str = "发信 · SMTP";
    pub const INCOMING_PASSWORD: &str = "收信密码或授权码";
    pub const NO_PRESET: &str = "未匹配到服务商，请手动配置收发服务器。";
    pub const RECEIVE_PROTOCOL: &str = "收信协议";
    pub const ACCOUNT_USERNAME: &str = "邮箱用户名";
    pub const ACCOUNT_DOMAIN: &str = "邮箱域名";
    pub const CHOOSE_DOMAIN: &str = "选择或输入域名";
    pub const ACCOUNT_LABEL: &str = "账户短名";
    pub const MANUAL_SETUP: &str = "手动配置";
    pub const SMTP_PASSWORD: &str = "发信密码或授权码";
    pub const TLS_FAILED: &str = "无法建立安全连接";
    pub const CONNECTION_DETAILS: &str = "脱敏技术详情";
    pub const RETEST: &str = "重新测试";
    pub const SYNC_RANGE: &str = "同步范围";
    pub const AUTO_RECEIVE: &str = "自动收取";
    pub const POP_KEEP: &str = "将另建 IMAP 账户，原 POP3 账户和本地邮件会保留。";
    pub const ALL: &str = "全部";
    pub const UNREAD: &str = "未读";
    pub const WITH_FILES: &str = "有附件";
    pub const SEARCH: &str = "搜索邮件";
    pub const LOCAL: &str = "本地邮件 · 只读";
    pub const SOURCE: &str = "纯文本";
    pub const RICH: &str = "排版视图";
    pub const QUOTE: &str = "查看引用";
    pub const UNQUOTE: &str = "收起引用";
    pub const REMOTE: &str = "已拦截远程图片";
    pub const BACK: &str = "返回列表";
    pub const EXIT_SEARCH: &str = "退出搜索";
    pub const BODY_OFFLINE: &str = "此邮件尚未缓存，联网后下载。请检查网络或收信服务器设置。";
    pub const DOWNLOAD_COMPLETE: &str = "下载完整邮件";
    pub const THEME: &str = "切换主题";
    pub const REPLY: &str = "回复";
    pub const FORWARD: &str = "转发";
    pub const COPY: &str = "复制正文";
    pub const DETAILS: &str = "信头详情";
    pub const SHOW_HEADERS: &str = "查看信头";
    pub const SENT_AT: &str = "发送时间";
    pub const RETURN_MAIL: &str = "返回邮箱";
    pub const SAVE_SETTINGS: &str = "保存设置";
    pub const GENERAL: &str = "常规与外观";
    pub const ACCOUNT_SETTINGS: &str = "账户管理";
    pub const REMINDER_SETTINGS: &str = "邮件提醒";
    pub const NETWORK_DATA: &str = "网络与数据";
    pub const VIEW_SPACE: &str = "查看空间";
    pub const STORAGE_DETAILS: &str = "存储明细";
    pub const BACK_TO_DATA: &str = "返回网络与数据";
    pub const EXPORT_LOCAL: &str = "导出本地邮件";
    pub const GO_OUTBOX: &str = "去处理";
    pub const ALL_TASKS: &str = "全部任务";
    pub const REMOVE_ACCOUNT: &str = "移除账户";
    pub const EXPORT_EML: &str = "导出 EML";
    pub const POP_MAIL: &str = "POP3 邮件";
    pub const LOCAL_DRAFTS: &str = "本机草稿";
    pub const SENT_COPIES: &str = "已发送副本";
    pub const STORAGE_ACCOUNT: &str = "管理本机数据的账户";
    pub const EXPORT_PACKAGE: &str = "导出诊断包";
    pub const EXPORT_DIAGNOSTICS: &str = "导出";
    pub const CLEAN_CACHE: &str = "清理缓存";
    pub const CLEAN_CONFIRM: &str = "清理所选缓存";
    pub const CACHE_BODY: &str = "IMAP 正文";
    pub const CACHE_FILES: &str = "IMAP 附件";
    pub const CACHE_LOGS: &str = "诊断日志（全部账户）";
    pub const REINDEX: &str = "重建索引";
    pub const REINDEX_CONFIRM: &str = "开始重建";
    pub const DEFAULT_APPS: &str = "默认应用";
    pub const OPEN_DEFAULT_APPS: &str = "打开默认应用";
    pub const MAILTO_NOTICE: &str = "从邮件链接填入，请核对收件人和内容后发送。";
    pub const MAILTO_PREVIEW: &str = "查看 MAILTO 示例";
    pub const EML_PREVIEW: &str = "查看 .eml 示例";
    pub const MAILTO_SAMPLE: &str =
        "mailto:club@hike.example?subject=Trip\n\n收件人　club@hike.example\n主题　　Trip";
    pub const EML_SAMPLE: &str = "trip.eml　只读\n\n山野俱乐部 · 冬日徒步活动报名成功\n路线与集合地点已确认，记得准备好防风外套。";
    pub const CONNECTION_MODE: &str = "连接方式";
    pub const PROXY_SYSTEM: &str = "跟随 Windows";
    pub const PROXY_DIRECT: &str = "直连";
    pub const PROXY_HTTP: &str = "HTTP 代理";
    pub const PROXY_SOCKS: &str = "SOCKS5 代理";
    pub const PROXY_SERVER: &str = "服务器";
    pub const PROXY_PORT: &str = "端口";
    pub const RESET_PROXY: &str = "还原代理设置";
    pub const DELETE_GROUP: &str = "删除分组";
    pub const DUE_NOTIFY: &str = "到期提醒通知";
    pub const TO_TRAY: &str = "关闭窗口时最小化到托盘";
    pub const SETTINGS: &str = "设置";
    pub const COMFORTABLE_ROWS: &str = "舒适 · 3 行";
    pub const DEFAULT_ZOOM: &str = "正文默认缩放";
    pub const HTML_FIRST: &str = "HTML 优先";
    pub const READING_PRIVACY: &str = "阅读与隐私";
    pub const BLOCK_REMOTE: &str = "拦截远程内容";
    pub const JUNK_BLOCKED: &str = "垃圾邮件 · 已强制拦截远程内容";
    pub const NOT_JUNK: &str = "非垃圾邮件";
    pub const UNDO_TRASH_LABEL: &str = "撤销移至回收站";
    pub const DISMISS_TRASH: &str = "关闭提示";
    pub const TRASH_FOLDER: &str = "回收站";
    pub const TRASH_PAUSED: &str = "回收站 · 这封邮件的提醒已暂停";
    pub const RESTORE_MAIL: &str = "恢复";
    pub const RESTORE_PENDING: &str = "移回收件箱待同步";
    pub const SET_REMINDER: &str = "设置提醒";
    pub const CONFIRM_SNOOZE: &str = "确认延期";
    pub const REMINDER_HOUR: &str = "1 小时后";
    pub const REMINDER_TOMORROW: &str = "明天 09:00";
    pub const REMINDER_PAST: &str = "请选择未来时间";
    pub const CLOSE_REMINDERS: &str = "关闭提醒";
    pub const REMINDER_DUE: &str = "提醒已到期";
    pub const SNOOZE: &str = "延期";
    pub const COMPLETE: &str = "完成";
    pub const LOADING_IMAGES: &str = "正在加载图片…";
    pub const SHOW_NAV: &str = "展开导航";
    pub const HIDE_NAV: &str = "收起导航";
    pub const CLOSE: &str = "关闭";
    pub const REMOVE_STAR: &str = "取消星标";
    pub const ADD_STAR: &str = "加星";
    pub const STAR_LOCKED: &str = "此文件夹无法保存星标";
    pub const STAR_SELECTION_LOCKED: &str = "部分邮件无法保存星标，仅处理可写邮件。";
    pub const SELECT_MAIL: &str = "选择多封邮件";
    pub const SELECT_ALL: &str = "全选";
    pub const CANCEL_SELECTION: &str = "取消多选";
    pub const BATCH_ACTIONS: &str = "批量整理";
    pub const BATCH_TAGS: &str = "添加或移除标签";
    pub const TARGET_FOLDER: &str = "移动到文件夹";
    pub const MIXED_MOVE: &str = "所选邮件来自多个账户。移动到自定义文件夹时，请只选择一个账户。";
    pub const MARK_READ: &str = "标为已读";
    pub const CHANGE_ACCOUNT: &str = "切换发件账户";
    pub const MAKE_DEFAULT_SENDER: &str = "设为默认发件账户";
    pub const DISCARD: &str = "放弃草稿";
    pub const KEEP: &str = "继续编辑";
    pub const SEND: &str = "发送";
    pub const SAVE: &str = "另存为";
    pub const SAVING: &str = "正在保存…";
    pub const FILE_NAME: &str = "附件名";
    pub const START_DATE: &str = "起始日期 YYYY-MM-DD";
    pub const INVALID_DATES: &str = "请检查日期格式和起止顺序";
    pub const LOCATE: &str = "定位原信";
    pub const PARTIAL_SAVE: &str = "部分附件未保存，请在往来附件中重试。";
    pub const EXPORT: &str = "另存为 EML";
    pub const MORE: &str = "更多";
    pub const RAW: &str = "查看邮件源码";
    pub const CC: &str = "抄送";
    pub const REPLY_TO: &str = "回复至";
    pub const LOAD_IMAGES: &str = "本次加载";
    pub const IMAGE_FAILED: &str = "图片加载失败";
    pub const FIND: &str = "在邮件中查找";
    pub const NEXT: &str = "下一处";
    pub const ZOOM_IN: &str = "放大正文";
    pub const IMMEDIATE_RECEIVE: &str = "即时（IDLE）";
}
