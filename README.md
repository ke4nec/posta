<p align="center">
  <img src="assets/logo.png" alt="Posta" width="96" height="96">
</p>

<h1 align="center">Posta</h1>

<p align="center">纯原生、零 WebView 的 Windows 多账户邮件客户端</p>

<p align="center">
  <img alt="platform: Windows 10+ x64" src="https://img.shields.io/badge/platform-Windows%2010%2B%20x64-0068d6">
  <img alt="Rust: 1.97 (MSVC)" src="https://img.shields.io/badge/Rust-1.97%20MSVC-dea584">
  <img alt="status: 0.1.0 release candidate" src="https://img.shields.io/badge/status-0.1.0%20candidate-ea9a3e">
  <img alt="license: MIT" src="https://img.shields.io/badge/license-MIT-green">
</p>

<p align="center">
  <a href="#功能">功能</a> ·
  <a href="#快捷键">快捷键</a> ·
  <a href="#安装与运行">安装与运行</a> ·
  <a href="#项目状态">项目状态</a> ·
  <a href="#参与贡献">参与贡献</a>
</p>

## 简介

Posta 是一款面向个人的 Windows 桌面邮件客户端，使用 Rust 和 [CPUI](https://github.com/DEEIX-AI/cpui/) 编写。它直接连接你自己的邮箱服务器（IMAP、POP3、SMTP），把生活、工作和订阅等多个账户收进同一个收件箱。每封邮件都能看清来自哪个账户，回复时自动使用对应的身份和签名；断网后仍可阅读、搜索和处理已下载的邮件。

使用 Posta 不需要注册 Posta 账号，邮件只在你的电脑和邮箱服务器之间传输。

**核心特点**

- **纯原生，零 WebView**：整个应用由 Rust 编译运行，不内嵌 WebView2 或任何浏览器内核。HTML 邮件先由 Rust 净化为结构化文档，再交给 CPUI 原生绘制。
- **多账户，身份不串**：各账户独立同步、独立排错，一个账户的授权码失效不影响其他账户。回复和转发默认沿用原邮件所属账户，跨账户发送需要确认。
- **离线优先**：阅读、搜索、写信和整理都可以离线完成，待同步的操作在联网后逐条核对再重放。
- **发送可靠**：发件队列按收件地址记录结果，临时错误自动重试，崩溃或断线后不会重复提交同一封邮件。
- **隐私默认安全**：连接强制 TLS，凭据存入 Windows 凭据管理器，默认拦截远程图片和追踪请求，没有任何遥测。

## 界面预览

| 浅色主题 | 深色主题 |
| --- | --- |
| ![全部收件箱与阅读区（浅色主题）](docs/images/inbox-light.png) | ![全部收件箱与阅读区（深色主题）](docs/images/inbox-dark.png) |

| 内嵌写信面板 | 高级搜索 |
| --- | --- |
| ![可收起的内嵌写信面板](docs/images/compose.png) | ![高级搜索面板](docs/images/advanced-search.png) |

截图由回归套件使用内置的样本邮件和模拟信头渲染。

## 功能

### 账户与收发

- **多账户统一收件箱**：聚合各账户的收件箱（不含垃圾邮件和回收站），下方按账户列出文件夹树。每个账户有自己的短名、识别色、显示名、签名、通知和同步设置。
- **服务商预设**：输入邮箱地址后自动匹配 QQ 邮箱（`qq.com`、`foxmail.com`）、网易（`163.com`、`126.com`、`yeah.net`）、阿里邮箱（`aliyun.com`）、iCloud（`icloud.com`、`me.com`）、Gmail 和 Fastmail，并填好服务器、端口和加密方式。其他邮箱可以手动配置 IMAP 或 POP3 + SMTP。
- **分项连接测试**：保存前分别测试收信和发信，并给出可操作的中文原因（网络或代理、证书、认证、服务未开启、仅支持 OAuth 等）。收信成功而发信失败时，可以先保存收信配置，稍后再补全。
- **认证方式**：支持密码和授权码（应用专用密码），凭据可以保存到 Windows 凭据管理器，或只在本次运行中使用。仅提供 OAuth 2.0 的邮箱会得到明确说明，见[当前限制](#当前限制)。
- **IMAP**：兼容 IMAP4rev1，按服务器能力启用 IDLE、MOVE、UIDPLUS 等扩展；登录前发送 IMAP ID 命令，以兼容网易等国内服务器；完整支持 Modified UTF-7 中文文件夹名。首次同步先取收件箱最新的 50 封信头，再在后台补齐近 90 天的索引（可按账户调整），正文和附件按需下载。
- **POP3**：整封下载到本机并保留服务器副本，增量收取依赖服务器的 UIDL。本机删除后不会再次拉取同一封邮件。
- **SMTP**：通过 465 隐式 TLS 或 587 STARTTLS 提交，按收件地址逐一记录结果，并根据服务器声明的大小上限提前预警。
- **发件身份保护**：统一视图下使用默认发件账户，也可以设为每次写信时选择。回复、全部回复和转发优先锁定原邮件所属账户；手动切换发件人时，SMTP 配置、签名和草稿归属一并切换。

### 阅读

- **原生排版的 HTML 邮件**：标题、列表、粗体、斜体、颜色、链接、内嵌图片、数据表格和多层引用都由 CPUI 绘制，可以一键切换为纯文本视图，正文支持 80%–160% 缩放。
- **编码兼容**：UTF-8、GBK / GB18030、Big5 等常见中文编码，以及 RFC 2047 / 2231 编码的中文信头和附件名。
- **默认拦截远程内容**：远程图片、外链样式和追踪请求默认不加载，可以只为当前邮件放行一次，重新打开后恢复拦截。已读回执请求一律忽略。
- **防钓鱼提示**：发件人显示名伪装成其他地址，或回复地址与发件人的域名不一致时给出提示。链接只允许 `http://` 和 `https://`，确认实际地址后交给系统浏览器打开。
- **本地 `.eml` 查看**：在应用内打开、拖入窗口或双击已关联的 `.eml` 文件，以只读方式查看，并可以另存附件、回复或转发。
- **信头与源码**：展开查看完整的 From / To / Cc / Reply-To / Date，查看邮件源码，另存为 EML，在正文中查找（`Ctrl+F`）。

### 整理与查找

- **邮件操作**：已读 / 未读、星标、归档、移动、标为垃圾邮件、移至回收站与恢复，支持多选批量处理。
- **精确移动与删除**：归档、移动和永久删除只作用于确认时列出的邮件。服务器不支持 MOVE 时退回 COPY + UID EXPUNGE，两者都不支持时可以选择仅复制。
- **离线操作与冲突处理**：离线时做的标记和移动会在联网后逐条核对远端状态，已完成的静默收敛，无法确认的进入冲突列表，交给你处理。
- **文件夹管理**：新建、重命名、删除自定义文件夹，自动识别特殊文件夹，也可以手动指定；常用文件夹可以固定到导航区。
- **中文检索**：本地全文索引支持中文子串匹配，例如搜索“发票”可以命中“电子发票已开具”。可以按发件人、收件人、主题、正文、附件名和往来地址分别检索。
- **高级搜索**：按已读状态、星标、标签、优先级、提醒、附件、大小、日期范围和账户组合筛选，并可保存为智能文件夹，随邮件变化自动更新。
- **标签与分组**：标签库保存在本机，由所有账户共用。一封邮件可以打多个标签，标签可以分组、改色和排序。
- **优先级与排序**：每封邮件可以设为高、普通、低三级处理优先级，只在本机生效，不会发给对方。列表可以按时间、星标优先或优先级排序。
- **往来邮件与往来附件**：按完整邮箱地址查看与某位联系人之间的双向邮件，并按文件名、类型和日期筛选、批量另存往来附件。
- **下一封未读**：按 `F8` 在当前筛选范围内跳到下一封未读。

### 提醒

- 给任意一封已收或已发的邮件设置“稍后提醒”，支持快捷时间和自定义时间。
- 提醒按已到期、今日稍后、以后和已完成分组。到期后通过系统通知提示，可以延期、完成或取消。
- 提醒完全在本机运行，断网和暂停同步时照样可用。错过的提醒在下次启动或唤醒时只补一次。

### 写信与发送

- **纯文本写信**：收件人、抄送和密送以标签形式展示，粘贴多个地址或 `姓名 <email>` 会自动拆分，无效地址即时标红，并按当前账户补全近期联系人。
- **附件**：可以从文件选择器添加、拖入或粘贴剪贴板中的文件，接近服务器的大小上限时提前预警。
- **回复语义**：回复优先使用 Reply-To，全部回复合并去重并排除本账户地址，转发默认携带原附件。密送地址只进入 SMTP 信封，不写入邮件头。
- **本地草稿**：多封草稿并存、自动保存，重启后恢复。草稿里的附件有独立副本，源文件被移动后仍然可以发送。
- **发送前撤销缓冲**：默认关闭。开启后可以设置 1–60 秒的缓冲，倒计时内可以撤销并完整恢复编辑内容。
- **可靠发件队列**：每个收件地址单独记录为已提交、待重试、失败或待确认。临时错误按指数退避自动重试，最多 3 次；永久拒绝的地址等待人工处理；重启后继续发送，不会重复提交结果未知的邮件。
- **已发送副本**：服务器不自动保存时，通过 IMAP APPEND 补存到已发送文件夹；POP3 账户保存本机副本。

### Windows 集成

- **用户级安装**：安装到 `%LOCALAPPDATA%\Programs\Posta`，不需要管理员权限。
- **单实例**：重复启动、点击通知、触发 `mailto:` 或双击 `.eml` 都会唤起已经运行的窗口。
- **协议与文件关联**：注册 `mailto:` 和 `.eml` 的候选项，可以在 Windows 默认应用中选择。`mailto:` 链接会填好收件人、主题和正文，不会自动发送。
- **系统托盘**：可以选择关闭窗口时最小化到托盘。托盘菜单提供打开、写邮件、立即同步、暂停或恢复同步和退出。
- **通知**：Windows 原生 Toast 通知，按账户开关，可以选择是否预览发件人和主题。首次同步和补历史邮件保持静默，短时间内到达的多封新邮件合并提示。
- **登录启动**：可选随 Windows 登录启动，并支持静默启动到托盘。
- **代理**：跟随 Windows 系统代理、直连，或手动指定 HTTP / SOCKS5 代理。
- **外观与无障碍**：浅色、深色或跟随系统主题，跟随系统的高对比度配色和减弱动画设置，舒适与紧凑两种列表密度。记忆窗口位置、大小和分栏宽度，外接显示器断开后自动回到可见区域。

### 数据管理

- **缓存清理**：按账户查看占用空间。清理缓存和重建索引只回收能重新获取的内容，不影响 POP3 邮件、草稿、标签和提醒。
- **低磁盘保护**：可用空间不足 200 MB 时暂停自动下载，保全草稿和待发邮件。
- **移除账户**：移除前列出只存在于本机的数据，可以先把它们导出为 `.eml`（含附件）。确认后清除该账户的邮件、索引、凭据和通知，服务器上的邮件保持不变。
- **卸载**：可以选择保留或彻底清除本机数据。
- **诊断**：可以导出诊断文件，只包含版本、账户数量、待发与冲突数量和存储状态，不含密码、地址和邮件内容。

## 快捷键

| 快捷键 | 操作 |
| --- | --- |
| `Ctrl+K` / `Ctrl+E` | 聚焦顶部搜索框 |
| `Ctrl+F` | 在当前邮件正文中查找；没有打开正文时聚焦搜索框 |
| `Ctrl+N` | 写邮件 |
| `Ctrl+R` / `Ctrl+Shift+R` | 回复 / 全部回复 |
| `Ctrl+L` | 转发 |
| `Ctrl+S` | 立即保存草稿 |
| `Ctrl+Enter` | 发送 |
| `F5` | 立即同步 |
| `Ctrl+Q` / `Ctrl+U` | 标为已读 / 标为未读 |
| `Delete` / `Shift+Delete` | 移至回收站 / 永久删除（需要确认） |
| `Space` | 列表获得焦点时切换星标 |
| `F8` | 跳到下一封未读 |
| `Shift+F10` | 打开邮件的右键菜单 |
| `Ctrl+A` | 全选当前列表 |
| `↑` / `↓` / `Enter` / `Esc` | 在列表中移动、打开邮件、返回或关闭 |

中文输入法组词期间，`Enter`、`Esc`、方向键和 `Ctrl+Enter` 都优先交给输入法选词，不会误发邮件或关闭面板。

## 安装与运行

### 系统要求

- Windows 10 x64 及以上（含 Windows 11 x64）
- 界面语言为简体中文

### 下载安装包

安装包 `PostaSetup-<版本号>-windows-x64.exe`（例如 `PostaSetup-0.1.0-windows-x64.exe`）发布在 [Releases](https://github.com/ke4nec/posta/releases) 页面，每个版本的修改日志由提交记录自动生成，同页的 `SHA256SUMS.txt` 提供安装包的 SHA-256 校验和。Posta 目前处于发布验收阶段，如果 Releases 页面还没有可用的版本，可以按下面的步骤从源码构建。

下载后可在 PowerShell 中核对校验和：

```powershell
(Get-FileHash .\PostaSetup-0.1.0-windows-x64.exe -Algorithm SHA256).Hash
```

### 从源码构建

需要先安装：

- Windows 10 / 11 x64
- Rust 1.97.1 stable，使用 MSVC 工具链，并带有 rustfmt 和 clippy
- Visual Studio C++ 生成工具和 Windows SDK

```powershell
git clone https://github.com/ke4nec/posta.git
cd posta

cargo run --locked                                     # 调试构建并启动
cargo build --locked --release                         # 生成 target\release\posta.exe
cargo run --release --locked -- assets/mail/trip.eml   # 启动并打开一封示例邮件
```

不安装也可以直接运行 `posta.exe`。`mailto:` 和 `.eml` 关联、开始菜单快捷方式只在运行安装包后注册。

### 制作安装包

除上面的工具外，还需要 .NET Framework 4.x 自带的 MSBuild：

```powershell
& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\MSBuild.exe" packaging\build.proj /nologo /v:minimal
```

脚本会先执行 Release 构建，再把 `posta.exe` 和卸载程序打进 `target\release\PostaSetup.exe`，并校验两个内嵌程序的架构。

### 发布新版本

推送 `v` 开头的版本标签（例如 `v0.1.0`）会触发 [GitHub Actions 工作流](.github/workflows/release.yml)：先校验标签与 `Cargo.toml` 的版本一致，依据 Conventional Commits 自动生成修改日志，再按上面的步骤构建安装包，连同 `SHA256SUMS.txt` 校验和文件一起发布到 Releases 页面。

GitHub 的构建缓存按引用隔离，标签构建只能复用默认分支上的缓存。因此首次发布，以及依赖或工具链变更后，先在 Actions 页面对 `master` 分支手动运行一次 Release 工作流：它只构建并保存缓存，不发布。

```powershell
# 1. 更新 Cargo.toml 的 version，并让 Cargo.lock 同步新的版本号
cargo build
# 2. 提交并推送 master，在 Actions 页面对 master 手动运行一次 Release 工作流预热缓存
# 3. 打标签推送
git tag v0.1.0
git push origin v0.1.0
```

标签格式为 `vX.Y.Z`，带 `-` 后缀（例如 `v0.1.0-rc.1`）时发布为预发布版本。修改日志的分组与模板在 `cliff.toml` 中配置，安装 [git-cliff](https://git-cliff.org) 后可用 `git cliff --latest --strip all` 在本地预览。

工作流里的第三方 Action 固定到提交 SHA，行尾注释是对应的版本号，升级时两者一起更新。

## 快速上手

1. 启动后进入“添加邮箱”，输入邮箱地址。
2. 国内邮箱（例如 QQ 邮箱、163）需要先在网页端开启 IMAP / SMTP 服务并生成授权码，在 Posta 中用授权码代替密码登录。
3. 分别测试收信和发信。两项都通过后保存；只有一项通过也可以先保存，之后在设置中补全。
4. 首次同步会先显示收件箱里最新的邮件，再在后台补齐历史邮件。

想先看看界面和阅读器，可以运行 `cargo run --release --locked -- assets/mail/trip.eml`，或者把任意 `.eml` 文件拖进主窗口。

## 数据与隐私

**数据位置**

所有本地数据保存在 `%LOCALAPPDATA%\Posta\`，按用途分为三类：

- `config\`：窗口位置、主题、密度等界面设置。
- `protected\`：本地数据库 `mail.sqlite3` 及只存在于本机的数据，包括账户配置、邮件索引、草稿、发件队列与附件副本、POP3 邮件、标签和提醒。
- `cache\`：可以重新生成的缓存。

“清理缓存”只回收能从服务器重新获取的内容，POP3 邮件、草稿、待发邮件、标签和提醒不受影响。

**隐私与安全**

- **凭据**：密码和授权码保存在 Windows 凭据管理器中，按当前系统用户隔离。凭据库不可用时只保留在本次运行的内存里，不会写入磁盘。
- **传输加密**：所有连接在发送凭据之前完成 TLS 握手（最低 TLS 1.2），证书按 Windows 系统根证书库校验。证书校验失败或 STARTTLS 不可用时直接断开，不会降级为明文，也没有“忽略证书错误”的选项。
- **远程内容**：默认不加载任何远程图片、样式和字体，也不回发已读回执。
- **附件安全**：保存前清洗 Windows 非法文件名、保留名和用于伪装扩展名的方向控制符，并写入 Mark-of-the-Web（`Zone.Identifier`），让 SmartScreen 等系统防护继续生效。只有 PDF、Office 文档、图片和音视频等常规类型可以直接打开，其他类型只提供另存为。
- **零遥测**：Posta 没有使用统计和遥测上报。
- **本地数据保护**：邮件数据库依赖 Windows 用户账户隔离和系统磁盘加密（如 BitLocker）保护，首版没有独立的主密码。

## 性能

下表是开发机上的回归数据：Windows 11 x64，16 逻辑处理器，32 GB 内存，3 个账户、10 万封信头和 1 万份已索引正文。启动、打开和检索各重复 30 次取 P95，滚动为连续 60 秒的测量结果。这些数字用于日常回归；正式验收要求在 4 核、8 GB 内存的标准机上复测，方法和结果见 [docs/m7.md](docs/m7.md)。

| 指标 | 开发机实测 | 验收目标 |
| --- | --- | --- |
| 冷启动（打开本地数据库到第一帧） | 809 ms | ≤ 1.5 s |
| 打开已缓存的邮件 | 5 ms | ≤ 150 ms |
| 本地检索 | 12–124 ms | ≤ 300 ms |
| 列表滚动每帧耗时（离屏） | 2 ms | ≤ 20 ms |
| 常驻私有工作集 | 约 70 MB | ≤ 150 MB |
| 常驻 CPU（占整机） | 0.09% | ≤ 1% |
| 安装包与程序体积 | 约 17 MB | ≤ 60 MB |

## 项目状态

Posta 处于 v1.0 发布验收阶段，当前版本 0.1.0。功能已按[需求基线](docs/requirements.md)完成开发，正在补齐实机验证。

| 范围 | 状态 |
| --- | --- |
| 阅读、写信与发件队列、多账户与 POP3、离线整理、检索与分类、提醒、系统集成、数据管理 | 已实现，并在 Windows 11 x64 开发机上通过自动化回归（受控的 TLS / SMTP / POP3 回环服务、临时数据库和离屏窗口） |
| 真实邮箱收发（各服务商预设与手动配置） | 待联验 |
| Windows 10 x64 的安装与运行 | 待验证 |
| 系统托盘、Toast 点击、休眠唤醒、跨 DPI 双屏 | 待实机复测 |
| 微软拼音与第三方输入法、讲述人、NVDA | 待实机复测 |
| 性能验收（标准机） | 待复测 |

各阶段的验证记录在 [docs](docs) 目录，候选版的逐项结果见 [docs/m7.md](docs/m7.md)。

### 当前限制

- 不支持 OAuth 2.0 登录。只提供 OAuth 的邮箱（例如部分 Outlook.com 和企业账号）暂时无法添加，向导会给出说明。
- 不支持 Exchange EWS、Microsoft Graph、Gmail API 等专有协议。
- 写信只有纯文本。草稿只保存在本机，不同步到服务器的 Drafts 文件夹。
- 手动代理只支持不带认证的 HTTP 和 SOCKS5 代理，系统代理的自动配置脚本（PAC）暂不支持。
- 没有主密码。
- 只提供简体中文界面，只支持 Windows x64。

### 后续计划

OAuth 2.0 登录、会话折叠、服务端历史搜索（IMAP SEARCH）、独立写信窗口、自定义快捷键、自动分拣规则、私人备注、纯文本模板、打印和应用内更新。

## 项目结构

```
posta/
├── .github/
│   └── workflows/     # GitHub Actions 工作流：标签触发的 Windows 构建与发布
├── assets/          # 应用图标与示例邮件（assets/mail/*.eml）
├── design/          # HTML 设计稿
├── docs/            # 需求基线、开发计划、里程碑验证记录与文档配图
├── packaging/       # 用户级安装器（Setup.cs、build.proj、清单）
├── src/
│   ├── account.rs   # 账户模型、服务商预设、IMAP / SMTP 连接与 TLS
│   ├── app/         # 应用状态、视图、后台工作线程与系统集成
│   ├── catalog.rs   # 标签、分组、智能文件夹、常用文件夹与检索条件
│   ├── components/  # 可复用的界面组件：阅读器、编辑器、向导、设置等
│   ├── mail/        # MIME 解析、HTML 净化与文档模型、附件安全
│   ├── outbox/      # SQLite 存储、草稿、发件队列与 SMTP 提交
│   ├── platform.rs  # Windows 集成：单实例、托盘、通知、代理、自启
│   ├── pop.rs       # POP3 收取
│   ├── sync.rs      # IMAP 同步、文件夹名编码与新信统计
│   ├── organize.rs  # 整理动作、离线队列与冲突处理
│   ├── reminders.rs # 单封邮件提醒
│   ├── folders.rs   # 文件夹管理与特殊文件夹映射
│   ├── settings.rs  # 窗口与界面设置
│   └── zh.rs        # 简体中文界面文案
├── Cargo.toml
├── cliff.toml               # git-cliff 配置：Release 修改日志的分组与模板
├── LICENSE                 # MIT 许可证
├── THIRD-PARTY-NOTICES.md  # 第三方组件的许可证、版权声明与许可全文
└── AGENTS.md               # 开发命令、代码规范与提交约定
```

## 参与贡献

欢迎提交 [Issue](https://github.com/ke4nec/posta/issues) 和 Pull Request。

**开发约定**

- 提交信息使用 Conventional Commits：小写的类型、可选的范围和中文摘要，例如 `feat(compose): 支持密送`。主题不超过 72 个字符，结尾不加句号。
- 每个 Pull Request 只做一件事，说明受影响的行为，并列出验证命令和结果。界面改动请附上截图。
- 测试以它验证的行为命名，例如 `rejects_empty_input`。修复缺陷时先复现问题，并补上能拦住它的回归测试。
- 单元测试放在被测代码旁边，其他测试放在仓库根目录的 `tests/`。
- 用户可见的行为发生变化时，同步更新 [docs/requirements.md](docs/requirements.md) 和对应的验收记录。

**本地检查**

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked                                                       # 快速回归
cargo test --locked --release -- --include-ignored --nocapture --test-threads=1   # 完整回归
```

完整回归包含两个 60 秒的滚动测试和 30 次采样的性能测量，会在 `target\` 下渲染界面截图，并写入一个只在当前会话有效的合成 Windows 凭据（测试结束后删除）。

## 许可证

Posta 采用 [MIT 许可证](LICENSE)。第三方组件的许可证和版权声明见 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。

## 致谢

- [CPUI](https://github.com/DEEIX-AI/cpui/) 以及 cpui-desktop、cpui-notify、cpui-test：即时模式的 GUI 框架及其桌面组件。
- [Winc](https://github.com/DEEIX-AI/Winc)：分栏布局、键盘操作和大列表滚动体验的参考。
- Rust 生态：[mail-parser](https://crates.io/crates/mail-parser)、[lettre](https://crates.io/crates/lettre)、[imap](https://crates.io/crates/imap)、[imap-proto](https://crates.io/crates/imap-proto)、[rusqlite](https://crates.io/crates/rusqlite)、[scraper](https://crates.io/crates/scraper)、[native-tls](https://crates.io/crates/native-tls) 等。
