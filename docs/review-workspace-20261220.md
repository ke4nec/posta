# Posta 工作区评审与修复 · 2026-12-20

评审开始时，`git status --short` 显示相对 HEAD 有 27 个已跟踪文件改动。重点检查了异步启动、桌面激活、收件箱更新和 SQLite 初始化。原报告列出的三项问题中，前两项会影响当前操作，第三项是后续变更表结构时的迁移风险。下文链接指向修复后的对应位置。

## P2-1　启动期间的桌面激活

[Posta::new](../src/app/mod.rs#L189) 异步打开邮箱。[App::update](../src/app/mod.rs#L688) 轮询打开结果后，仍会调用 [Desktop::poll](../src/platform.rs#L387)。后者取走启动参数，消费第二实例、托盘和通知事件。原来在邮箱就绪前，[打开收件箱或指定账户](../src/app/system.rs#L234)、[定位提醒](../src/app/system.rs#L266)、同步和暂停都会跳过。邮件链接和新建邮件则可能进入 [compose](../src/app/mod.rs#L385) 的无账户数据分支，编辑器缺少发件人和签名。

[事件分发](../src/app/mod.rs#L426) 现在立即处理本地 EML 和退出，其余事件按接收顺序等待邮箱打开，早到的请求先于同一轮新事件执行。打开失败时清空队列，沿用已有的邮件链接提示流程，保留最后一个 `mailto` 供重试。重试期间[等待邮箱就绪](../src/app/mod.rs#L339)再显示添加账户提示或写信。已用 CPUI 测试验证[发件账户和事件顺序](../src/app/tests.rs#L6599)及[失败后重试](../src/app/tests.rs#L6641)。

## P2-2　后台快照覆盖本地修改

[星标操作](../src/app/view.rs#L1252)和[整理操作](../src/app/live.rs#L844)把变更的邮件键交给 [Live::touch](../src/app/live.rs#L156)。[Posta::poll_inbox](../src/app/live.rs#L564) 先刷新局部记录，再从 [Live::next_inbox](../src/app/live.rs#L195) 取回后台结果并[替换收件箱](../src/app/live.rs#L649)。后台线程[调用](../src/app/live.rs#L216)的 [Store::index](../src/sync.rs#L227) 可能已读出修改前的数据。

[回归测试](../src/app/tests.rs#L6179) 等待旧快照读完并留在通道中，再把第二封邮件标为已读。修复前下一帧仍显示未读。现在 [refresh_records](../src/app/live.rs#L161) 遇到在途快照就请求重载，由 [Live::poll](../src/app/live.rs#L405) 丢弃旧结果并安排一次新读取。本地已读状态和未读计数在下一帧及新快照完成后均正确。没有在途快照时，普通状态变更仍只[按键读取](../src/sync.rs#L232)。

## 原 P2-3　数据库版本与迁移

本次表结构与已有数据库一致。后续若仅修改建表语句，`IF NOT EXISTS` 会跳过已有对象，按 SQL 指纹更新版本就可能掩盖缺失的列、索引或触发器。该项按后续迁移风险记录。

[Store::open](../src/outbox/mod.rs#L354) 使用[固定版本号](../src/outbox/mod.rs#L295) `752551539`，取自修复前测试程序创建的临时邮箱。版本为 0 时，在同一个 `IMMEDIATE` 事务中建立基础表和[目录表](../src/catalog.rs#L10)，再写入版本号。当前版本直接打开，未知版本返回存储错误，保留原版本标记。后续变更已有对象需要显式迁移语句。[数据库测试](../src/outbox/tests.rs#L641) 覆盖未版本化邮箱、同步写事务持锁期间重开，以及拒绝未知版本。

## 验证记录

- 原评审执行 `cargo test --locked`，236 项通过，36 项忽略。复核者报告[跨账户已读与发信用例](../src/app/tests.rs#L4542)曾失败一次，生活账户未读数期望 0、实际 1，单测和整套重跑均通过。该现象与旧快照覆盖的表现一致，缺少当次快照时序记录，无法确定是否同因。
- 修复后 `cargo test --locked` 通过 239 项，忽略 36 项。启动成功、启动失败、局部刷新、跨账户已读和数据库打开共 5 项测试连续运行 20 轮，全部通过。
- `cargo test --locked --release -- --include-ignored --nocapture --test-threads=1` 全部 275 项通过，耗时 385.88 秒。覆盖 10 万封邮件的异步启动、局部刷新、后台快照，以及空闲和增量收信时各 60 秒的滚动测试。
- `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings` 和 `git diff --check` 通过。
- 桌面激活测试从应用事件分发入口注入，未操作真实 Windows 托盘或第二实例。数据库测试使用临时邮箱。
