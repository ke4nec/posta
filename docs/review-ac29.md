# Posta 多语言与标题栏工作区评审

建议先修复往来附件可能错存的问题，再验收 AC-29.4。共发现 1 项 P1、5 项 P2。评审范围为 46 个已跟踪文件的修改和 6 个新增文件，暂存区为空。依据为[多语言专项需求](i18n-requirements.md)和[产品需求](requirements.md)。以下触发场景由源码推导，复测步骤供修复后使用。

## P1

### 1. 往来附件在线重试可能把内联图片保存为用户选中的附件

一封 multipart/mixed 邮件依次包含正文、无文件名且标记 inline 的 image/png、无文件名且标记 attachment 的 application/pdf。只收取信头时，往来附件仅列出 PDF。勾选它并选择另存，缺少缓存时再点联网重试。下载后两个部件都没有名称，原先的第 0 项现在指向图片。程序可能写出图片并报告成功，用户选中的 PDF 也会从待重试列表中消失。

- [collect_files](../src/sync.rs#L509) 只收有名称或标记为附件的部件。列表用过滤后的序号[勾选](../src/components/library.rs#L1224)，[toggle](../src/components/transfer.rs#L213) 记录邮件键、序号和名称。
- [联网重试](../src/components/transfer.rs#L381) 经 [download_body](../src/sync.rs#L308) 和 [index_mail](../src/catalog.rs#L322) 更新索引。mail-parser 0.11.9 的 src/parsers/message.rs 第 345 行在区分 Binary 与 InlineBinary 前就把二者加入附件列表。
- [SelectedFile::save](../src/components/transfer.rs#L130) 对新列表调用 nth(index)，空名称相等就通过。[后台结果](../src/components/transfer.rs#L394) 标记成功，[update](../src/components/transfer.rs#L251) 移除选中项。追踪至 [persist_noclobber](../src/mail/attachment.rs#L155) 的写盘边界。

建议从信头到完整 MIME 都保留同一部件路径，校验名称或缺名状态。旧索引无法唯一匹配时提示重新选择。给[回环样本](../src/account/loopback.rs#L180)加上前置内联图片，另测同名附件。下载前勾选，切换语言并重试，按字节核对落盘内容。

## P2

### 2. 缺少主题的邮件导出后丢失 .eml 扩展名

[邮件解析](../src/mail/mod.rs#L178) 用空串保留缺失的 Subject。[阅读器按钮](../src/components/reader.rs#L430)和[更多菜单](../src/components/reader.rs#L480)均拼出 `.eml`。[safe_name](../src/mail/attachment.rs#L46) 去掉首尾点后得到 `eml`，经[保存命令](../src/app/view.rs#L1317)和[文件写入](../src/mail/attachment.rs#L154)落盘。[本地打开入口](../src/mail/mod.rs#L32)要求扩展名为 eml，因此导出文件需要手动改名才能打开。

建议两处共用导出命名逻辑，主题无法作为文件主名时采用稳定的 `message.eml`。两种语言分别导出缺失主题、空主题和真实标题“无主题”的邮件，再从本地打开，核对原始字节。

### 3. 退出时写配置失败会阻止本会话再次保存偏好

加载正常配置后，让配置目录暂时不可写，从托盘选择退出，待窗口取消关闭后恢复目录，再明确重选语言或主题。[托盘退出](../src/app/mod.rs#L526) 触发 [close_requested](../src/app/mod.rs#L607)，写入失败将 save_settings 置为 false 并保留会话。[快捷设置](../src/app/mod.rs#L640) 此后直接报告失败，[保存设置](../src/app/system.rs#L90)也跳过写入，无法到达 [SavedSettings::select](../src/settings.rs#L86) 和[原子替换配置](../src/settings.rs#L205)。

建议把启动时配置读取失败的保护与退出时暂时写入失败分开处理。保留上次成功快照，恢复可写后允许主动重选。复测退出被拦截后重选、切换另一项及再次启动。[现有用例](../src/app/tests.rs#L5083)在窗口仍打开时恢复目录，跳过了退出失败分支。

### 4. IMAP 编码文件名在下载前后不一致

当服务器返回的 BODYSTRUCTURE 只有 `FILENAME*=UTF-8''%E6%B5%8B.pdf` 且 disposition 为 attachment 时，imap-proto 0.16.7 的 src/parser/rfc3501/body_structure.rs 第 130 行保留参数键值。[collect_files](../src/sync.rs#L525) 仅识别 filename 和 name，将该文件登记为无名并置 original_name 为真。[按名称搜索](../src/catalog.rs#L472)漏掉“测.pdf”。补齐正文后，[完整索引](../src/catalog.rs#L322)使用 mail-parser 0.11.9 解码的文件名，[另存校验](../src/components/transfer.rs#L133)对比空串与“测.pdf”后返回 AttachmentsChanged。追踪至解析器 src/parsers/fields/content_type.rs 第 185 行的参数解码与第 241 行的分段合并。

建议两个入口共用文件名解码和优先级，保留原文与缺名状态。覆盖 filename*、分段参数和真实无名附件，核对下载前后的检索结果与原选择。

### 5. 重开转发草稿后无名附件变成固定英文名

[解析附件](../src/mail/mod.rs#L133)后，[Attachment::new](../src/mail/attachment.rs#L108)用 unnamed 控制占位显示，同时生成安全文件名 `attachment`。[转发](../src/components/editor.rs#L243)复制该对象，[保存草稿](../src/outbox/mod.rs#L393)只把安全名写入 SQLite。[重开草稿](../src/outbox/mod.rs#L419)用非空名称重建对象，导致 [display_name](../src/mail/attachment.rs#L117) 失去缺名状态。[写信面板](../src/components/editor.rs#L699)切回中文时仍显示 `attachment`。无名嵌套邮件同样会固化为 `attachment.eml`。

建议保存草稿时保留原始缺名状态，生成安全落盘名时再取默认值。复测无名文件和真实名称为 `attachment` 的文件一起转发、保存、重开和切换语言。旧草稿保留已存值。

### 6. POP3 内置文件夹在英文界面仍显示中文

[POP3 收信](../src/pop.rs#L197)创建本地归档、回收站、垃圾邮件并写入角色。[Store::folders](../src/sync.rs#L245) 读取原值，[with_records](../src/app/live.rs#L154) 只做文件夹解码。[侧栏](../src/app/view.rs#L338)和[列表标题](../src/app/inbox.rs#L114)直接展示名称，[移动菜单](../src/components/organizer.rs#L42)也直接使用解码结果。追踪至 CPUI 文本控件。POP3 这三项由客户端创建，属于内置界面文案。

建议仅在显示时根据 POP3 账户和内置角色取得翻译，保留存储键。用 POP3 内置归档与 IMAP 同名自建文件夹并排复测，切换语言后核对名称、选中状态和移动目标。

## 证据与范围

- `git status --short -uall`、`git diff --stat`、`git diff --cached --stat` 界定范围。`git diff --check` 和 `git diff --cached --check` 通过。
- 复用已有调试测试程序运行 `ac29 --list --include-ignored`，列出 20 项，含两项附件用例。`--exact i18n::ac29_fluent_resources_match` 通过 1 项。两份 Fluent 资源各 723 个键，源码静态引用未发现缺键。
- [既有验收记录](ac29-acceptance.md)中的 20 项通过来自实现阶段。本轮按只读评审范围检查源代码、锁定版本依赖和既有测试。上述六种边界场景尚待运行复现。
