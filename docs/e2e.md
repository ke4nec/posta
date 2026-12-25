# Posta E2E 测试方案

E2E 测试启动真实的 `posta.exe` 子进程，通过 Windows UI Automation 操作原生窗口，并让它连接测试进程内的 TLS 邮件服务。它补充 `cpui-test` 离屏测试：离屏测试快，但不覆盖单实例转发、托盘、Windows 凭据管理器和进程重启。

## 1. 分层

| 层 | 工具 | 覆盖 | 命令 |
| --- | --- | --- | --- |
| 单元与离屏界面 | Rust 测试、`cpui-test` | 解析、存储、布局、键盘、性能 | `cargo test --locked` |
| 进程级 E2E（本方案） | `posta.exe` + UIA + 回环邮件服务 | 向导、收发、整理回写、故障隔离、凭据、单实例、托盘、重启持久化 | `.\scripts\e2e.ps1` |
| 人工实机 | 安装版、两代 Windows、真实邮箱 | 输入法、读屏、跨 DPI 双屏、真实服务商 | 见 [m7.md](m7.md) |

## 2. 架构

```
cargo test --features e2e-test --test e2e
 ├─ E2eSandbox（每个用例一个）
 │   ├─ 临时数据目录 <tmp>/Posta
 │   ├─ 唯一单实例 ID  Posta.E2E.<pid>.<n>
 │   ├─ 会话级凭据前缀 Posta.E2E.Vault.<pid>.<n>
 │   └─ MailCluster：IMAP / POP3 / SMTP（隐式 TLS）/ SMTP（STARTTLS）/ SMTP（明文），
 │      自签 TLS，127.0.0.1 随机端口
 └─ PostaApp：spawn posta.exe → 找主窗口 → UIA 控件树 → Invoke/Value/Toggle → 断言 → WM_CLOSE
```

文件：

- `tests/e2e.rs`：用例。
- `tests/support/driver.rs`：沙盒与进程控制，失败时自动保存截图、UIA 树和诊断日志。
- `tests/support/uia.rs`：UIA 封装、窗口枚举、`PrintWindow` 截图。
- `tests/support/mail_server.rs`：内存态邮件服务。IMAP 支持 IDLE、UID FETCH/STORE/MOVE/COPY/SEARCH、APPEND、BODYSTRUCTURE。POP3 支持 UIDL。SMTP 支持 AUTH PLAIN/LOGIN、STARTTLS、按收件人注入拒绝码。`set_password` 会同时断开该账户已认证的 IMAP 连接，`smtp_events()` 记录服务端收到的每次 `AUTH`、`RCPT TO` 与 `DATA`。

## 3. 隔离钩子（`e2e-test` feature）

正式构建不含这些代码。启用 feature 后才读取下列环境变量：

| 变量 | 作用 |
| --- | --- |
| `POSTA_E2E_APP_ID` | 单实例互斥体、管道、托盘、通知标识 |
| `POSTA_E2E_DATA_DIR` | 数据根目录，代替 `%LOCALAPPDATA%\Posta` |
| `POSTA_E2E_VAULT_PREFIX` | 凭据目标前缀，并改用会话级持久化 |
| `POSTA_E2E_TLS_ROOT_DER` | 额外信任的测试根证书 |
| `POSTA_E2E_ISOLATE_STARTUP` | `1` 时不读取真实的登录启动项 |

> [!IMPORTANT]
> 发布构建（`dist` / `release` 无该 feature）不会读取这些变量。`tests/e2e.rs` 用 `required-features` 保证 `cargo test` 默认跳过 E2E。

## 4. 用例

| 编号 | 场景 | 对应验收 |
| --- | --- | --- |
| E2E-01 | 欢迎页切换语言与主题、跳过引导、冷重启后配置与引导记录保留 | AC-29、AC-31 |
| E2E-02 | 手动 IMAP+SMTP 向导、凭据写入、中文检索、附件名、IDLE 新信、回复发送、IMAP APPEND 补存 Sent、重启读缓存 | AC-05、AC-06、AC-08、AC-11、AC-12 |
| E2E-03 | 加星、归档回写服务端（UID STORE、UID MOVE），星标视图仍可见 | AC-20、AC-23 |
| E2E-04 | POP3 首次收取、重启后 UIDL 去重、移除账户后凭据被清除 | AC-04、AC-09 |
| E2E-05 | `--tray` 静默启动、转发 `.eml` 与 `mailto:`、SMTP 投递、关闭到托盘后再唤醒 | AC-16、AC-18 |
| E2E-06 | 两个 IMAP 加一个 POP3 账户，其中一个 IMAP 账户的授权码在服务端轮换且现有会话被断开：只有该账户提示认证失败（标题栏汇总“1 个账户异常”），其余账户经 IDLE 与手动同步照常收信；冷重启后故障状态依旧；在账户设置中更新授权码后立即补齐缺出的邮件，旧邮件不重复，旧凭据键被新键替换，脱敏诊断日志记录认证失败且不含地址与授权码 | AC-01 |
| E2E-07 | 同一封邮件的三个收件人分别得到 250、450、550：本轮只向通过的地址提交正文；临时被拒的地址约 10 秒后自动重试且不产生正文提交，已提交与永久被拒的地址不再进入信封；发件箱按任务汇总并逐地址显示状态与原因；“仅重试失败地址”后信封只含该地址；单独取消一个地址；全部被拒时不发正文；有待处理任务时关闭窗口先询问如何处理队列 | AC-06 |
| E2E-07b（慢，默认忽略） | 持续 4xx：首次尝试后自动重试 3 次并用完，转为失败并提示手动处理；退避等待期间冷重启不重置计数 | AC-06 |
| E2E-08 | POP3 服务器缺少 UIDL：连接测试说明无法自动增量收取，只提供取消与改用 IMAP，不能保存；切换后保留通用主机名、登录名与发信配置，调整端口后按 IMAP 接入 | AC-11 |
| E2E-09 | 强制 STARTTLS 的发信端点经升级后的连接提交邮件，凭据只出现在 STARTTLS 通道；指向不提供升级的服务器时在认证前停止并指出端点，收信不受影响；仅保存收信后通过“补全发信配置”恢复为可发信账户 | AC-12 |
| E2E-10 | 已接入的 POP3 账户在服务器停用 UIDL 后停止自动收取，侧栏说明原因并提供“改用 IMAP”；另建 IMAP 账户后，原 POP3 账户与本地邮件保留 | AC-11 |

## 5. 运行

```powershell
.\scripts\e2e.ps1                       # 默认套件（Debug，串行）
.\scripts\e2e.ps1 -Filter e2e_07        # 名称匹配的用例
.\scripts\e2e.ps1 -IncludeIgnored       # 连同默认忽略的慢用例
.\scripts\e2e.ps1 -Release -NoCapture
```

前置条件：Windows 10/11 x64，交互式桌面会话（UIA 与 `PrintWindow` 需要）。不能在无桌面的服务账户或 Session 0 下运行。运行期间不要操作鼠标键盘：用例通过 UIA 直接调用控件，但打开的快捷菜单会因窗口失去前台而关闭。

开发机（Windows 11）上默认套件约 3.4 分钟，连同慢用例约 4.8 分钟。E2E-07b 等待真实的 10、20、40 秒退避，所以默认忽略。

产物在 `target/e2e/`：失败截图 `<用例>-failure.png` 和步骤截图。失败的 panic 信息含 UIA 控件树与诊断日志（`cache/*.jsonl`）。

## 6. 编写用例的约定

- 每个用例创建独立 `E2eSandbox`，不共享数据目录、端口或凭据。
- 用 `wait_for_text`、`wait_until` 轮询，不用固定 sleep。
- 控件按无障碍名称定位。名称来自 `locales/zh-CN.ftl`，沙盒默认写入 `zh-CN`。改文案时同步改用例。
- CPUI 的下拉框只响应键盘激活，驱动已处理；点选项前先 `click_kind(ComboBox, …)` 展开。加密方式下拉为“隐式 TLS”与“强制 STARTTLS”，仅在端口为空或标准端口时自动更新端口，不覆盖自定义端口。
- 向导分四步：`open_manual_setup`、`fill_manual_setup`、`run_connection_test`、`save_tested_account`。需要在结果页断言的用例自行组合，不在结果页停留的用例用 `complete_manual_wizard` 或 `add_account`。
- 快捷菜单用 `choose`，需要确认效果的关键点击用 `click_until`。两者只按确切名称重新查找仍启用的同名控件，动作未生效时才重试。不要对“发送”“保存”这类动作重试。
- 断开现有会话后，应用可能先记为网络错误并退避 10 秒，重试登录后才得到认证失败，等待要留够余量。
- 发件箱还有待处理任务时，关闭窗口会弹出询问，用 `close_keep_queue_and_wait`；其他情况用 `close_and_wait`。
- 界面状态会随阅读区变化，例如选中失败账户的邮件会再显示一次认证失败说明。断言“只有哪个账户出错”时看标题栏汇总的数量，不要按文案出现次数。
- 需要真实等待的慢用例用 `#[ignore = "原因"]` 标注，由 `-IncludeIgnored` 运行。
- 用例按 `E2E_SERIAL` 串行，窗口和单实例管道不并行。
- 凭据在沙盒 `Drop` 时按数据库中记录的 key 清理。

## 7. 已知限制与后续

- 不覆盖：新信通知的内容与去重（Toast 由系统进程托管，主窗口的 UIA 树读不到，这部分只有离屏测试覆盖）、证书主机名不匹配（回环地址都在测试证书的 SAN 内，见离屏测试 `certificate_name_mismatch_aborts_before_authentication`）、SMTP 认证失败后暂停发送、微软拼音候选窗、讲述人、DPI 缩放、安装器与卸载。这些仍是人工项或由离屏测试覆盖。
- 真实 OAuth、真实服务商不在范围内。
- 尚未接入 CI。GitHub 托管的 `windows-latest` 有交互桌面，可在 Release 工作流之外另建 PR 工作流运行 `scripts/e2e.ps1`，需先在 CI 上验证稳定性。
