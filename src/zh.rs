pub const FOLLOW_SYSTEM: &str = "跟随系统主题";
pub const SETTINGS_FAILED: &str = "无法读写窗口设置，本次更改将仅在当前窗口生效。";
pub const LOGIN_STARTUP: &str = "登录 Windows 时启动";
pub const STARTUP_SILENT: &str = "静默启动到托盘";
pub const STARTUP_CONFLICT: &str = "登录启动项已被其他程序占用，请检查 Windows 启动设置。";
pub const STARTUP_READ_FAILED: &str = "无法读取登录启动项，请检查当前用户权限。";
pub const STARTUP_WRITE_FAILED: &str = "设置登录启动失败，请检查当前用户权限。";
pub const BAD_MAIL: &str = "无法识别邮件，请选择有效的 EML 文件。";
pub const READ_FAILED: &str = "读取邮件失败，请检查文件是否可用。";
pub const ATTACHMENT: &str = "附件";
pub const UNTITLED: &str = "无主题";
pub const APP: &str = "Posta";
pub const SETUP_BUSY: &str = "正在安装或卸载 Posta，请在操作完成后重新打开。";
pub const OPEN: &str = "打开 Posta";
pub const HIDE: &str = "最小化到托盘";
pub const NOTICE: &str = "发送测试通知";
pub const NOTIFIED: &str = "点击通知返回收件箱";
pub const NOTIFY_FAILED: &str = "系统通知不可用";
pub const TRAY_FAILED: &str = "托盘不可用";
pub const TRAY_SYNC: &str = "立即同步";
pub const TRAY_PAUSE: &str = "暂停同步";
pub const TRAY_RESUME: &str = "恢复同步";
pub const TRAY_QUIT: &str = "彻底退出";

pub fn tray_summary(unread: usize) -> String {
    format!("{APP} · {unread} 封未读")
}

pub fn tray_tooltip(unread: usize, due: usize, failed: usize) -> String {
    let mut tip = format!("{} · {due} 项到期", tray_summary(unread));
    if failed != 0 {
        tip.push_str(&format!(" · {failed} 个账户同步异常"));
    }
    tip
}

pub const BAD_LINK: &str = "无法打开链接";
pub const OPEN_LINK: &str = "打开链接";
pub const CANCEL: &str = "取消";
pub const NEW: &str = "写邮件";
pub const RESUME: &str = "继续编辑";
pub const MINIMIZE: &str = "收起编辑器";
pub const TO: &str = "收件人";
pub const BCC: &str = "密送";
pub const INVALID_ADDRESS: &str = "地址无效";
pub const MOVE_ADDRESS: &str = "移动到其他收件栏";
pub const REMOVE_ADDRESS: &str = "移除地址";
pub const EDIT_ADDRESS: &str = "编辑地址";

pub fn move_address_to(label: &str) -> String {
    format!("移动到{label}")
}
pub const FROM: &str = "发件人";
pub const SUBJECT: &str = "主题";
pub const BODY: &str = "正文";
pub const PASTE: &str = "输入或粘贴收件人地址";
pub const ATTACH: &str = "添加附件";
pub const REMOVE: &str = "移除附件";
pub const DRAFT: &str = "草稿";
pub const STARS: &str = "星标";
pub const INBOX: &str = "全部收件箱";
pub const ACCOUNTS: &str = "账户";
pub const SWITCH_IMAP: &str = "改用 IMAP";
pub const UIDL_MISSING: &str = "无法自动增量收取";
pub const UIDL_SHORT: &str = "缺少有效 UIDL";
pub const START_POP: &str = "开始收取";
pub const MANUAL_PROTOCOLS: &str = "IMAP / POP3";
pub const CONNECTED: &str = "已连接";
pub const SMTP_VERIFIED: &str = "身份验证与能力探测通过";
pub const RECEIVE_VERIFIED: &str = "加密连接与认证通过";
pub const SMTP_PENDING: &str = "发信待配置";
pub const CONNECTION_FAILED: &str = "失败";
pub const WAITING_TO_TEST: &str = "等待测试";
pub const TESTING_CONNECTION: &str = "测试中";
pub const CHECKING_SMTP: &str = "正在验证发信身份…";
pub const CHECKING_RECEIVE: &str = "正在验证收信身份…";
pub const POP_RECEIVE: &str = "收信 · POP3";
pub const IMAP_RECEIVE: &str = "收信 · IMAP";
pub const SMTP_SEND: &str = "发信 · SMTP";
pub const INCOMING_PASSWORD: &str = "收信密码或授权码";
pub const ADD_MAILBOX: &str = "添加邮箱";
pub const NO_PRESET: &str = "未匹配到服务商，请手动配置收发服务器。";
pub const PRESET_PASSWORD_HINT: &str = "请输入服务商生成的授权码";
pub const PRESET_PASSWORD: &str = "授权码或应用专用密码";
pub const RECEIVE_PROTOCOL: &str = "收信协议";
pub const ACCOUNT_EMAIL: &str = "邮箱地址";
pub const ACCOUNT_LABEL: &str = "账户短名";
pub const SERVER_NAME: &str = "服务器";
pub const SERVER_PORT: &str = "端口";
pub const SERVER_SECURITY: &str = "加密方式";
pub const SERVER_LOGIN: &str = "登录用户名";
pub const IMPLICIT_TLS: &str = "隐式 TLS";
pub const MANUAL_SETUP: &str = "手动配置";
pub const SETUP_HINT: &str = "请先在邮箱网页端开启 IMAP 和 SMTP 服务，再生成授权码或应用专用密码。";
pub const PRESET_SECURITY: &str = "使用服务商推荐的加密配置";
pub const REMEMBER_PASSWORD: &str = "保存到 Windows 凭据管理器";
pub const SESSION_PASSWORD: &str = "仅本次使用，下次启动需要重新输入。";
pub fn starttls(port: u16) -> String {
    format!("强制 STARTTLS · {port}")
}
pub fn connect_provider(name: &str) -> String {
    format!("连接{name}")
}
pub const SMTP_PASSWORD: &str = "发信密码或授权码";
pub const SAME_AS_RECEIVE: &str = "同收信账户";
pub const TEST_CONNECTION_TITLE: &str = "正在测试连接";
pub const PROBE_ONLY: &str = "仅验证连接与认证，不发送邮件。";
pub const TLS_FAILED: &str = "无法建立安全连接";
pub const RECEIVE_FAILED: &str = "收信连接失败";
pub const RECEIVE_CONNECTED: &str = "收信已连接";
pub const MAILBOX_READY: &str = "邮箱已就绪";
pub const CONNECTION_DETAILS: &str = "脱敏技术详情";
pub const RETEST: &str = "重新测试";
pub const SYNC_RANGE: &str = "同步范围";
pub const SYNC_RANGES: [(u32, &str); 4] = [
    (30, "近 30 天"),
    (90, "近 90 天"),
    (365, "近 1 年"),
    (0, "全部"),
];
pub const AUTO_RECEIVE: &str = "自动收取";
pub const IMMEDIATE_RECEIVE: &str = "即时（IDLE）";
pub const RECEIVE_INTERVALS: [(u32, &str); 6] = [
    (0, IMMEDIATE_RECEIVE),
    (1, "每 1 分钟"),
    (5, "每 5 分钟"),
    (15, "每 15 分钟"),
    (30, "每 30 分钟"),
    (u32::MAX, "仅手动"),
];
pub const SAVE_RECEIVE_HELP: &str = "可先保存收信，之后从账户设置补全发信配置。";
pub const POP_LOCAL_ONLY: &str = "POP3 将完整下载邮件，已读、整理和删除仅在本机生效。";

pub fn pop_pending(count: usize) -> String {
    format!("服务器待取 {count} 封 · 保留服务器副本")
}

pub fn connection_tls_target(account: &str, name: &str, host: &str, port: u16) -> String {
    format!("{account} · {name} · {host}:{port}，已在认证前停止连接。")
}
pub const UIDL_REASON: &str = "此 POP3 服务器缺少有效 UIDL，无法可靠区分已下载的邮件。";
pub const POP_FIRST: &str = "首次收取 POP3 邮件";
pub const POP_KEEP: &str = "将另建 IMAP 账户，原 POP3 账户和本地邮件会保留。";
pub const ALL: &str = "全部";
pub const UNREAD: &str = "未读";
pub const WITH_FILES: &str = "有附件";
pub const SEARCH: &str = "搜索邮件";
pub const FILES: &str = "打开本地邮件";
pub const LOCAL: &str = "本地邮件 · 只读";
pub const SOURCE: &str = "纯文本";
pub const RICH: &str = "排版视图";
pub const QUOTE: &str = "查看引用";
pub const UNQUOTE: &str = "收起引用";
pub const REMOTE: &str = "已拦截远程图片";
pub const BACK: &str = "返回列表";
pub const EXIT_SEARCH: &str = "退出搜索";
pub const BODY_OFFLINE: &str = "此邮件尚未缓存，联网后下载。请检查网络或收信服务器设置。";
pub const MISSING_BODY: &str = "正文已清理，联网后下载。";
pub const MISSING_FILES: &str = "附件已清理，联网后下载。";
pub const DOWNLOAD_COMPLETE: &str = "下载完整邮件";
pub const NEED_COMPLETE: &str = "请先下载完整邮件。";
pub const THEME: &str = "切换主题";
pub const COMPACT: &str = "切换列表密度";
pub const SYNC: &str = "追加模拟新邮件";
pub const SYNCING: &str = "停止追加";
pub const REPLY: &str = "回复";
pub const FORWARD: &str = "转发";
pub const COPY: &str = "复制正文";
pub const DETAILS: &str = "信头详情";
pub const SHOW_HEADERS: &str = "查看信头";
pub const SENT_AT: &str = "发送时间";
pub const EMPTY: &str = "没有匹配的邮件";
pub const RETURN_MAIL: &str = "返回邮箱";
pub const SAVE_SETTINGS: &str = "保存设置";
pub const GENERAL: &str = "常规与外观";
pub const ACCOUNT_SETTINGS: &str = "账户管理";
pub const ORGANIZE_SETTINGS: &str = "整理与检索";
pub const REMINDER_SETTINGS: &str = "邮件提醒";
pub const WRITING_SETTINGS: &str = "写信与发送";
pub const NOTIFICATIONS: &str = "通知";
pub const NETWORK_DATA: &str = "网络与数据";
pub const LOCAL_DATA: &str = "本机数据";
pub const MAIL_CACHE: &str = "邮件与缓存";
pub const VIEW_SPACE: &str = "查看空间";
pub const STORAGE_DETAILS: &str = "存储明细";
pub const BACK_TO_DATA: &str = "返回网络与数据";
pub const USED_SPACE: &str = "已用空间";
pub const SPACE_ESTIMATE: &str = "按本机内容大小估算";
pub const COUNTING_SPACE: &str = "正在统计空间…";
pub const SHARED_DATA: &str = "共享数据";
pub const SHARED_HELP: &str = "诊断日志、标签库与智能文件夹";
pub const DATA_TYPES: &str = "数据分类";
pub const REBUILDABLE: &str = "可重建";
pub const REBUILDABLE_HELP: &str = "IMAP 正文、附件缓存、全文索引与日志";
pub const LOCAL_ONLY: &str = "本机独有";
pub const LOCAL_HELP: &str = "POP3 邮件、草稿、队列副本、仅本机已发送、整理及受保护数据";
pub const EXPORT_LOCAL: &str = "导出本地邮件";
pub const BEFORE_REMOVE: &str = "移除账户前检查";
pub const CONFIRM_REMOVE: &str = "确认移除账户？";
pub const HANDLE_PENDING: &str = "请先完成发送、取消待发任务或退回草稿。";
pub const GO_OUTBOX: &str = "去处理";
pub const ALL_TASKS: &str = "全部任务";
pub const REMOVAL_EFFECTS: &str = "将清除本机邮件、凭据、缓存、关联、通知与快捷入口。限定此账户的智能文件夹需要修复。服务器原信和共用标签库保留。";
pub const REMOVE_ACCOUNT: &str = "移除账户";
pub const EXPORT_EML: &str = "导出 EML";
pub const EML_SCOPE: &str = "EML 包含邮件与完整附件。标签、提醒和优先级仅保存在 Posta 中。";
pub const POP_MAIL: &str = "POP3 邮件";
pub const LOCAL_DRAFTS: &str = "本机草稿";
pub const SENT_COPIES: &str = "已发送副本";

pub fn message_count(count: i64) -> String {
    format!("{count} 封")
}

pub fn export_count(count: i64) -> String {
    format!("导出 {count} 封")
}
pub const EXPORT_LOCAL_HELP: &str = "EML 包含 POP3 邮件、草稿、已发送邮件及其附件。";
pub const FULL_TEXT_INDEX: &str = "全文检索索引";
pub const LOW_SPACE: &str = "空间不足 200 MB，已暂停自动下载";
pub const RETRY_SPACE: &str = "重新统计";
pub const STORAGE_ACCOUNT: &str = "管理本机数据的账户";
pub const SPACE_FAILED: &str = "空间统计失败";

pub fn cache_scope(mail: &str, logs: &str) -> String {
    format!("本账户缓存 {mail} · 共享日志 {logs}")
}

pub fn mail_counts(u: &crate::storage::Usage) -> String {
    format!(
        "POP3 {} 封 · 草稿 {} 封 · 已发送 {} 封 · 待处理 {} 封\n标签关联 {} 条 · 活动提醒 {} 项",
        u.local, u.drafts, u.sent, u.pending, u.tags, u.reminders
    )
}

pub const DIAGNOSTICS: &str = "脱敏诊断包";
pub const LOG_CONTENT: &str = "错误类别、协议阶段和状态码";
pub const LOCAL_LOG: &str = "本地诊断日志";
pub const TELEMETRY_OFF: &str = "默认关闭使用统计与遥测。";
pub const EXPORT_PACKAGE: &str = "导出诊断包";
pub const DIAGNOSTIC_TITLE: &str = "导出脱敏诊断包";
pub const DIAGNOSTIC_FIELDS: &str =
    "协议阶段、错误类型、匿名账户编号与状态码，另含版本、账户和任务数量及磁盘状态。";
pub const DIAGNOSTIC_PROTECTION: &str = "自动排除凭据、明文地址、邮件主题、正文和附件。";
pub const EXPORT_LOCATION: &str = "导出位置";
pub const DESKTOP: &str = "桌面";
pub const DOWNLOADS: &str = "下载";
pub const DOCUMENTS: &str = "文档";
pub const CUSTOM_FOLDER: &str = "其他位置…";
pub const PICK_FAILED: &str = "无法打开文件夹选择窗口，请重试或选择其他导出位置。";
pub const EXPORT_DIAGNOSTICS: &str = "导出";
pub const CLEAN_CACHE: &str = "清理缓存";
pub const CLEAN_TITLE: &str = "清理可重建缓存";
pub const CLEAN_CONFIRM: &str = "清理所选缓存";
pub const COUNTING_CACHE: &str = "正在统计可清理空间…";
pub const CACHE_BODY: &str = "IMAP 正文";
pub const CACHE_FILES: &str = "IMAP 附件";
pub const CACHE_LOGS: &str = "诊断日志（全部账户）";
pub const CLEAN_PROTECTED: &str = "清理后需联网重新下载。保留 POP3 邮件、待定位邮件、草稿、已发送、队列副本、整理记录和另存的文件。";
pub const REINDEX: &str = "重建索引";
pub const REINDEX_TITLE: &str = "重新建立全文索引？";
pub const REINDEX_HELP: &str =
    "重建期间，搜索只覆盖已完成索引的邮件。星标、标签、优先级与提醒将保留。";
pub const REINDEX_CONFIRM: &str = "开始重建";
pub const ASSOCIATIONS: &str = "协议与文件关联";
pub const DEFAULT_APPS: &str = "默认应用";
pub const DEFAULT_MAIL_APP: &str = "设置默认邮件应用";
pub const OPEN_DEFAULT_APPS: &str = "打开默认应用";
pub const MAILTO_HELP: &str = "使用 Posta 打开写信链接";
pub const MAILTO_NOTICE: &str = "从邮件链接填入，请核对收件人和内容后发送。";
pub const EML_HELP: &str = "只读打开本地邮件";
pub const VIEW_EXAMPLE: &str = "查看示例";
pub const HIDE_EXAMPLE: &str = "收起示例";
pub const MAILTO_PREVIEW: &str = "查看 MAILTO 示例";
pub const EML_PREVIEW: &str = "查看 .eml 示例";
pub const MAILTO_SAMPLE: &str =
    "mailto:club@hike.example?subject=Trip\n\n收件人　club@hike.example\n主题　　Trip";
pub const EML_SAMPLE: &str = "trip.eml　只读\n\n山野俱乐部 · 冬日徒步活动报名成功\n路线与集合地点已确认，记得准备好防风外套。";
pub const ASSOCIATION_GUIDE: &str =
    "安装后，在 Windows 默认应用中搜索 Posta，分别为 MAILTO 和 .eml 选择 Posta。";
pub const DEFAULT_APPS_FAILED: &str = "无法打开默认应用。请在 Windows 设置中搜索“默认应用”。";
pub const NETWORK_PROXY: &str = "网络代理";
pub const CONNECTION_MODE: &str = "连接方式";
pub const PROXY_SYSTEM: &str = "跟随 Windows";
pub const PROXY_DIRECT: &str = "直连";
pub const PROXY_HTTP: &str = "HTTP 代理";
pub const PROXY_SOCKS: &str = "SOCKS5 代理";
pub const PROXY_SERVER: &str = "服务器";
pub const PROXY_PORT: &str = "端口";
pub const INVALID_PROXY: &str = "请输入有效的主机名或 IP 地址，端口范围为 1–65535。";
pub const RESET_PROXY: &str = "还原代理设置";
pub const CURRENT_SORT: &str = "当前视图排序";
pub const STARTUP: &str = "启动与关闭";
pub const AUTO_READ: &str = "自动标为已读";
pub const MAILBOXES: &str = "已连接邮箱";
pub const ADD_ACCOUNT: &str = "添加邮箱";
pub const GO_REMINDERS: &str = "查看提醒";
pub const MANAGE_TAGS: &str = "管理标签与分组";
pub const GROUP_NAME: &str = "分组名称";
pub const DELETE_GROUP: &str = "删除分组";
pub const GROUP_DELETE_HELP: &str = "组内标签将移至“未分组”，保留邮件及其标签关联。";
pub const ALL_TAGGED: &str = "全部选中";
pub const SOME_TAGGED: &str = "部分选中";
pub const NONE_TAGGED: &str = "未选中";

pub fn group_conflict(name: &str) -> String {
    format!("“未分组”已有标签“{name}”，请先改名或移组。")
}

pub fn delete_group_title(name: &str) -> String {
    format!("删除“{name}”分组？")
}
pub const NEW_MAIL_SWITCH: &str = "新信";
pub const DUE_NOTIFY: &str = "到期提醒通知";
pub const TO_TRAY: &str = "关闭窗口时最小化到托盘";
pub const EDIT_ACCOUNT: &str = "编辑账户";
pub const SETTINGS: &str = "设置";
pub const APPEARANCE: &str = "外观";
pub const DENSITY: &str = "列表密度";
pub const COMFORTABLE_ROWS: &str = "舒适 · 3 行";
pub const COMPACT_ROWS: &str = "紧凑 · 2 行";
pub const DEFAULT_ZOOM: &str = "正文默认缩放";
pub const VIEW_MODE: &str = "邮件查看模式";
pub const HTML_FIRST: &str = "HTML 优先";
pub const PLAIN_FIRST: &str = "纯文本优先";
pub const READING_PRIVACY: &str = "阅读与隐私";
pub const BLOCK_REMOTE: &str = "拦截远程内容";
pub const REMOTE_POLICY: &str = "可在阅读时单次放行图片。垃圾邮件始终拦截。";
pub const REMOTE_AUTO: &str =
    "普通邮件会自动加载远程图片，发件人可能据此获知阅读时间。垃圾邮件始终拦截。";
pub const JUNK_BLOCKED: &str = "垃圾邮件 · 已强制拦截远程内容";
pub const NOT_JUNK: &str = "非垃圾邮件";
pub const UNDO_TRASH: &str = "撤销";
pub const UNDO_TRASH_LABEL: &str = "撤销移至回收站";
pub const DISMISS_TRASH: &str = "关闭提示";

pub fn trash_countdown(count: usize, seconds: i64) -> String {
    format!("{count} 封移至回收站 · {seconds} 秒")
}

pub fn trash_undone(removed: usize, total: usize) -> String {
    if removed == total {
        format!("已撤销 {removed} 封邮件的回收站操作")
    } else {
        format!("已撤销 {removed} 封，另有 {} 封状态已变化", total - removed)
    }
}

pub const TRASH_FOLDER: &str = "回收站";
pub const TRASH_PAUSED: &str = "回收站 · 这封邮件的提醒已暂停";
pub const RESTORE_MAIL: &str = "恢复";
pub const RESTORE_PENDING: &str = "移回收件箱待同步";
pub const REMINDERS: &str = "提醒";
pub const REMIND_LATER: &str = "稍后提醒";
pub const ADJUST_REMINDER: &str = "调整提醒";
pub const SET_REMINDER: &str = "设置提醒";
pub const CONFIRM_SNOOZE: &str = "确认延期";
pub const REMINDER_DATE: &str = "本地日期";
pub const REMINDER_TIME: &str = "触发时间";
pub const REMINDER_LOCAL: &str = "仅在这台电脑提醒。";
pub const REMINDER_REPEATED: &str = "这个时间出现两次，请选择时区偏移";
pub const REMINDER_INTRO: &str = "彻底退出后，错过的提醒将在下次启动时补发。";
pub const REMINDER_HOUR: &str = "1 小时后";
pub const REMINDER_TOMORROW: &str = "明天 09:00";
pub const REMINDER_INVALID: &str = "请填写有效的本地日期和时间";
pub const REMINDER_PAST: &str = "请选择未来时间";
pub const CANCEL_REMINDER: &str = "取消提醒";
pub const REPEAT_REMINDER: &str = "重新提醒";
pub const CLOSE_REMINDERS: &str = "关闭提醒";
pub const EMPTY_REMINDERS: &str = "暂无提醒";
pub const REMINDER_GROUPS: [&str; 5] = ["已到期", "今日稍后", "以后", "已完成", "已暂停"];
pub const LOCATE_MAIL: &str = "定位原信";
pub const MISSING_MAIL: &str = "原邮件待定位";
pub const RELINK_MAIL: &str = "关联到当前选中的同账户邮件";
pub const REMINDER_DUE: &str = "提醒已到期";
pub const SNOOZE: &str = "延期";
pub const COMPLETE: &str = "完成";
pub const LOADING_IMAGES: &str = "正在加载图片…";
pub const RECEIPT_POLICY: &str = "自动忽略已读回执请求。";
pub const LIGHT: &str = "浅色";
pub const DARK: &str = "深色";
pub const CREATE: &str = "新建";
pub const CREATE_HINT: &str = "新建文件夹、标签或智能文件夹";
pub const CREATE_FOLDER: &str = "新建文件夹";
pub const CREATE_TAG: &str = "新建标签或分组";
pub const CREATE_SMART: &str = "新建智能文件夹";
pub const REFRESH: &str = "立即同步 · F5";
pub const CLOSE_NAV: &str = "关闭导航";
pub const SHOW_NAV: &str = "展开导航";
pub const HIDE_NAV: &str = "收起导航";
pub const EXPAND: &str = "最大化或还原";
pub const CLOSE: &str = "关闭";
pub const MIN: &str = "最小化";
pub const OPENING: &str = "正在读取邮件…";
pub const TEMP: &str = "仅本次运行保留";
pub const REMOVE_STAR: &str = "取消星标";
pub const ADD_STAR: &str = "加星";
pub const STAR_LOCKED: &str = "此文件夹无法保存星标";
pub const STAR_SELECTION_LOCKED: &str = "部分邮件无法保存星标，仅处理可写邮件。";
pub const SELECT_MAIL: &str = "选择多封邮件";
pub const SELECT_ALL: &str = "全选";
pub const CANCEL_SELECTION: &str = "取消多选";
pub const BATCH_ACTIONS: &str = "批量整理";
pub const ORGANIZE_MAIL: &str = "整理邮件";
pub const BATCH_TAGS: &str = "添加或移除标签";
pub const MAIL_PRIORITY: &str = "优先级";
pub const TARGET_FOLDER: &str = "移动到文件夹";
pub const NO_TARGET_FOLDER: &str = "没有可移入的文件夹";
pub const MIXED_MOVE: &str = "所选邮件来自多个账户。移动到自定义文件夹时，请只选择一个账户。";
pub const NO_EXACT_DELETE: &str = "服务器未提供精确清除能力，无法永久删除";
pub const MARK_READ: &str = "标为已读";
pub const MARK_UNREAD: &str = "标为未读";

pub fn selected_count(count: usize) -> String {
    format!("已选 {count} 封")
}

pub fn batch_title(count: usize) -> String {
    format!("已选择 {count} 封邮件")
}

pub fn select_message(account: &str, subject: &str) -> String {
    format!("选择邮件 {account} {subject}")
}

pub const CHANGE_ACCOUNT: &str = "切换发件账户";
pub const DEFAULT_SENDER: &str = "默认发件账户";
pub const CHOOSE_SENDER: &str = "选择发件账户";
pub const NO_DEFAULT_SENDER: &str = "当前未指定默认发件账户。";
pub const MAKE_DEFAULT_SENDER: &str = "设为默认发件账户";
pub const USE_SENDER: &str = "使用";
pub const ASK_EACH_TIME: &str = "每次选择";
pub const MOVE_ACCOUNT_UP: &str = "上移账户";
pub const CONFLICT: &str = "已有编辑中的邮件，请先处理当前草稿。";
pub const DISCARD: &str = "放弃草稿";
pub const KEEP: &str = "继续编辑";
pub const DISCARD_CONFIRM: &str = "放弃这封草稿和所选附件？";
pub const NEW_MAIL: &str = "封新邮件";
pub const CLEAR: &str = "清除";
pub const REPLY_PREFIX: &str = "回复：";
pub const FWD_PREFIX: &str = "转发：";
pub const DEMO: &str = "本地样本";
pub const SEND: &str = "发送";
pub const NO_ACCOUNT: &str = "尚未配置发件账户";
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
pub const NESTED: &str = "附加邮件.eml";
pub const SAVE: &str = "另存为";
pub const SAVE_ALL: &str = "全部另存为";
pub const SAVED: &str = "保存完成";
pub const SAVE_FAILED: &str = "保存失败，请选择支持来源标记的可写目录。";
pub const SAVING: &str = "正在保存…";
pub const CONTACT_FILES: &str = "往来附件";
pub const CONTACT_MAIL: &str = "往来邮件";
pub const FILE_NAME: &str = "附件名";
pub const FILE_KIND: &str = "附件类型";
pub const IMAGES: &str = "图片";
pub const EXTENSION: &str = "扩展名";
pub const EXTENSION_HINT: &str = "扩展名，例如 xlsx";
pub const FILE_PERIOD: &str = "收取时间";
pub const ANY_DATE: &str = "不限";
pub const RECENT_DAYS: &str = "近 90 天";
pub const THIS_MONTH: &str = "本月";
pub const CUSTOM_DATES: &str = "自定义";
pub const START_DATE: &str = "起始日期 YYYY-MM-DD";
pub const END_DATE: &str = "截止日期 YYYY-MM-DD";
pub const INVALID_DATES: &str = "请检查日期格式和起止顺序";
pub const CURRENT_ACCOUNT: &str = "当前账户";
pub const ALL_ACCOUNTS: &str = "全部账户";
pub const LOCATE: &str = "定位原信";
pub const LOCATE_RETRY: &str = "定位原信并重试";
pub const CACHED: &str = "已缓存";
pub const NOT_DOWNLOADED: &str = "未下载";
pub const NO_MATCHING_FILES: &str = "没有符合条件的附件";
pub const CANCEL_CONTACT_SAVE: &str = "取消另存";
pub const PARTIAL_SAVE: &str = "部分附件未保存，请在往来附件中重试。";
pub const OPEN_FILE: &str = "打开附件";
pub const RISK: &str = "此附件仅可另存为";
pub const DISGUISED: &str = "已移除文件名中的文字方向控制符";
pub const EXPORT: &str = "另存为 EML";
pub const MORE: &str = "更多";
pub const RAW: &str = "查看邮件源码";
pub const CC: &str = "抄送";
pub const REPLY_TO: &str = "回复至";
pub const WARNING: &str = "请核对发件人和实际回复地址";
pub const LOAD_IMAGES: &str = "本次加载";
pub const IMAGE_FAILED: &str = "图片加载失败";
pub const FIND: &str = "在邮件中查找";
pub const PREVIOUS: &str = "上一处";
pub const NEXT: &str = "下一处";
pub const ZOOM_IN: &str = "放大正文";
pub const ZOOM_OUT: &str = "缩小正文";
pub const CANCELED: &str = "已取消";
pub const FAILED_OPEN: &str = "无法打开附件";
pub const FOLDER: &str = "选择保存目录";
