# Posta 欢迎页“跳过”与零账户收件箱评审

建议保留“跳过 → 收件箱”的主流程，定稿前补齐 4 项 P1 和 3 项 P2。最容易漏验的是用户从未点过“跳过”，首次直接配好邮箱，随后又移除了最后一个账户。此时再次启动也应进入空态。[需求 §2.1](requirements.md#L78) · [§3.1](requirements.md#L122) · [AC-31](requirements.md#L448) · [D-08](requirements.md#L477)

以上及下文问题记录评审时的状态。P1、P2 已同步至[需求与验收场景](requirements.md#91-首次引导与零账户收件箱)和[交互设计稿](../design/posta.html)。下方链接指向修订后对应位置，原生客户端验收进度见 [M7 复测清单](m7.md#首次引导与零账户收件箱)。

**P1-1　用“首次引导已完成”定义启动行为，补测从未跳过的用户**

AC-31 先跳过再移除，无法发现“只记住点过跳过的用户”这一错误。测试还缺少移除后的第二次冷启动。建议把“完成首次引导”定义为明确跳过或成功保存过首个账户，包含仅保存收信。进入配置、测试失败、取消、关闭窗口或临时查看本地邮件均不算完成。已有账户以实际账户为准，暂停、离线、凭据失效、尚未收到邮件均有别于零账户。[收信单独保存](requirements.md#L121) · [账户暂停](requirements.md#L142)

| 独立起点与操作 | 建议写进验收的预期 |
| --- | --- |
| 全新配置，填入无效地址后点跳过 | 无需校验或发起连接。只记录引导选择，丢弃未提交输入，账户、凭据、草稿和收发任务均无新增。彻底退出再启动仍为空态。 |
| 全新配置，直接添加首个邮箱，再移除最后一个 | 保存后进入正常邮箱和同步流程。移除取消或失败保留账户，移除成功当下和重启后均为空态。 |
| 旧配置缺少引导记录 | 已有账户正常进入邮箱，移除最后一个后仍记住完成状态。旧库零账户且没有完成证据时沿用欢迎页。 |
| 跳过状态写入失败 | 建议允许本次进入空态，明确提示“本次已跳过，重启后仍会显示欢迎页”，支持重试。重试成功后重启复核，主题和语言各自的保存结果独立。 |
| 账户库读取失败 | 保留存储错误及恢复路径，禁止把读取失败当成零账户并写入引导状态。 |

启动从 [Posta::new](../src/app/mod.rs#L184) 经 [setup](../src/app/live.rs#L422) 到 [Live::open](../src/app/live.rs#L65)，目前按账户是否为空创建向导。读取边界是 [Account::load 查询 profiles](../src/account.rs#L713)，失败时 [setup 也构造空 Inbox](../src/app/live.rs#L432)。移除路径从 [确认移除](../src/app/system.rs#L182) 到 [Store::remove_account](../src/storage.rs#L126)，事务提交后 [账户列表清空会再建向导](../src/app/system.rs#L210)。若复用偏好保存，另核对 [SavedSettings 的单项写入与退出保存](../src/settings.rs#L161) 和 [AC-29 失败重试约定](i18n-requirements.md#L40)。

**P1-2　侧栏缺入口，主动添加与首次引导共用“跳过”**

按 AC-31 从侧栏重新添加时，宽窗侧栏和窄窗抽屉都只有“设置”可走。主区、普通账户侧栏、设置中的“添加邮箱”都进入同一个欢迎页，固定显示“跳过”。已有账户再添加时，点击它也会跳进零账户示例。标题栏的关闭按钮仅展示预览提示。[侧栏](../design/posta.html#L1018) · [抽屉复用](../design/posta.html#L2860) · [普通账户入口](../design/posta.html#L1056) · [设置入口](../design/posta.html#L1542) · [欢迎页](../design/posta.html#L1449) · [跳过动作](../design/posta.html#L3185) · [关闭预览](../design/posta.html#L3195)

建议首次自动打开时在欢迎卡右上角显示“跳过”。用户主动打开时同位置显示“取消”，支持 Esc。零账户从三处进入都返回空态，已有账户返回原视图。预设、手动配置和连接测试沿用上一步或取消测试，回到欢迎页后仍按打开来源显示操作。首次点击窗口关闭遵循退出或托盘设置。跳过后焦点落到“添加邮箱”，取消后恢复到可见入口。

原生侧栏与设置分别经 [导航](../src/app/view.rs#L348)、[账户管理](../src/components/preferences.rs#L871) → [Configure](../src/app/system.rs#L106) 创建新向导。[Wizard::show](../src/components/wizard.rs#L1001) 用账户数判断首个账户，控制 [取消按钮](../src/components/wizard.rs#L1096)，最终由 [Outcome::Close](../src/app/live.rs#L544) 收起。账户数相同的首次引导和主动添加需要区分打开来源。

**P1-3　从设置、本地邮件或托盘返回会出现示例账户**

设计稿只对 `noAccount` 及其直接打开的抽屉作了特殊处理。以下为沿路由推演的结果，建议让这些页面共享同一账户状态。[layout](../design/posta.html#L2864) · [navigate](../design/posta.html#L3007) · [主窗口](../design/posta.html#L1268)

| 从空态出发 | 当前设计稿 | 建议验收 |
| --- | --- | --- |
| 设置 → 账户管理 → 返回邮箱 | 生成三个示例账户、默认发件人，返回固定指向 `inbox`。[账户列表](../design/posta.html#L1502) · [返回按钮](../design/posta.html#L1543) | 显示零个账户和添加入口，隐藏默认发件人等无目标操作。返回同一空态。 |
| 打开本地邮件 → 选择文件 → 返回 | 选文件弹层默认以普通收件箱为背景，`eml` 使用普通侧栏、邮件列表和回复工具栏。[文件选择](../design/posta.html#L1311) · [弹层背景](../design/posta.html#L2859) · [工具栏](../design/posta.html#L1167) | 取消或读取失败留在来源页。成功只读打开，正文查找和另存附件可用。关闭回到来源页，从首次欢迎页打开时保留向导输入。 |
| 最小化 → 托盘 → 打开 Posta | 托盘显示 12 封未读，允许写信、同步，恢复指向普通收件箱。[窗口按钮](../design/posta.html#L1061) · [托盘](../design/posta.html#L1651) | 未读为零，托盘操作与主窗口一致。静默启动后首次恢复也遵循引导状态。 |

原生文件入口经 [拖放与选文件](../src/app/mod.rs#L778) → [load](../src/app/mod.rs#L236) → [live_frame 对本地阅读的判断](../src/app/live.rs#L533)，返回由 [back](../src/app/mod.rs#L266) 清理。建议同时覆盖文件关联冷启动和单实例转交，打开本地文件本身不改变引导状态。

**P1-4　按操作统一定义零账户行为，解决 AC-16、AC-18 与 AC-31 的冲突**

设计稿禁用了按钮，但空态主区获得焦点时，Ctrl+N 会进入写信，F5 会进入首次同步，Esc 会回到普通收件箱。全局按键直接调用 `activate → navigate → layout`。AC-31 要求检查搜索，预期却没有明确搜索行为。AC-16 要求 `mailto:` 填入编辑器，AC-18 要求本地邮件能回复和转发，两项都缺少发件账户前提。[空态标题栏](../design/posta.html#L1081) · [Esc](../design/posta.html#L3426) · [快捷键](../design/posta.html#L3434) · [动作分派](../design/posta.html#L3163) · [AC-16](requirements.md#L433) · [AC-18](requirements.md#L435)

建议在 §2.3、§4.4、协议关联和 AC-31 共用以下规则。

| 操作 | 零账户预期 |
| --- | --- |
| 写邮件、Ctrl+N、托盘写信、本地信回复／全部回复／转发及相应快捷键 | 界面入口禁用并说明添加邮箱后可用，快捷键不打开编辑器，不产生草稿。 |
| 同步、F5、托盘同步与暂停、全局搜索、Ctrl+K/E、F8 | 禁用或忽略，保持当前页面。Ctrl+F 有本地正文时仍可查找。Esc 先关闭已展开菜单或抽屉，空态根页面保持原位。 |
| `mailto:` 冷启动或转交已有实例 | 建议前置窗口并提示先添加邮箱。用户选择继续时仅在本次流程暂存参数，成功配置可发信账户后再预填一次。取消或跳过时清除待处理请求，始终由用户确认发送。 |

原生 [托盘写信](../src/components/tray.rs#L32) 经 [Desktop::poll](../src/platform.rs#L404) 与 [协议唤起](../src/platform.rs#L200) 汇入 [update](../src/app/mod.rs#L543)。[Ctrl+N](../src/app/mod.rs#L421) 和 [阅读器回复](../src/app/view.rs#L1273) 也进入 [compose](../src/app/mod.rs#L277)。[sender](../src/app/live.rs#L240) 找不到账户时仍可走到 `self.editor = Some(editor)`，[编辑器发件人栏](../src/components/editor.rs#L302) 才显示缺少账户。验收应检查编辑器创建前的处理，并核对 [搜索与 F5](../src/app/mod.rs#L441)。

**P2-1　明确空态布局和宽窗折叠后的恢复方式**

§2.1 写“列表与阅读区显示”，稿件将两区合成一块，侧栏与主区重复显示“尚未添加邮箱”。建议明确采用合并内容区，保留“全部收件箱”标题，主区只放一组说明和主次操作，侧栏提供添加入口。宽窗折叠后，普通标题栏按宽度选择恢复侧栏或打开抽屉，空态固定打开抽屉，无法直接恢复常驻侧栏。480 宽度下 CSS 还会隐藏同步按钮，应明确窄窗允许隐藏并核对快捷键。[响应式要求](requirements.md#L74) · [主区](../design/posta.html#L1093) · [普通标题栏](../design/posta.html#L1070) · [空态标题栏](../design/posta.html#L1083) · [窄窗规则](../design/posta.html#L506) · [折叠切换](../design/posta.html#L3207)

**P2-2　英文空态仍会显示中文“同步”**

空态按钮的提示“添加邮箱后可同步”有翻译，按钮文字“同步”缺独立词条。`translateLabels → englishLabel → return source` 会保留中文。建议补 `Sync`，中英文来回切换时检查可见文字、提示和读屏名称。原生现有 `no-account` 指“尚未配置发件账户”，与“尚未添加邮箱”含义不同。[专项要求](i18n-requirements.md#L34) · [按钮](../design/posta.html#L1088) · [词典](../design/posta.html#L2056) · [翻译回退](../design/posta.html#L2741) · [原生文案](../locales/zh-CN.ftl#L343)

**P2-3　完整地址粘贴与已有域名冲突时，稿件可能选错服务商**

先选 `qq.com`，再向用户名框粘贴 `reader@icloud.com` 并继续。稿件仅在域名为空时拆分完整地址，仍按 QQ 匹配。只选域名、用户名留空也能进入预设。建议 §3.1 明确合法完整地址覆盖已选域名，“继续”校验完整地址，手动配置和跳过独立处理。域名菜单展开时 Esc 应先收起菜单并恢复焦点，当前通用 `.menu` 判断也会命中隐藏的域名菜单。[需求](requirements.md#L118) · [匹配](../design/posta.html#L1412) · [预设示例](../design/posta.html#L1453) · [菜单返回](../design/posta.html#L3391)

原生 [address_inputs](../src/components/wizard.rs#L473) → [split_email](../src/components/wizard.rs#L306) → [welcome_continue](../src/components/wizard.rs#L517) 已有拆分、校验与预设匹配，现有 [粘贴测试](../src/app/tests.rs#L2128) 可作为对照。英文占位提示改短后，保留上方可手输域名的说明。[英文占位](../locales/en.ftl#L70) · [欢迎提示](../locales/en.ftl#L429)

**核对范围与停止点**

`git status --short` 和 `git diff --unified=0` 覆盖原有 6 个未暂存文件。`git diff --check` 与 `git diff --cached --check` 通过。`node -` 以内存脚本解析内联 JavaScript，核对路由源码、15 条界面文案和 9 处调整过的需求行号引用。脚本语法通过，缺“同步”一条，引用均指向对应章节。需求表共 31 项，[M7 计划](development-plan.md#L144) 已列 AC-31，[候选版功能核对表](m7.md#L38) 目前止于 AC-28。建议将上面各场景分行追加为待测项，记录中英文、480 与 1280 宽度结果。

评审止于 HTML 模板与事件分派、原生状态切换、配置写入及账户存储边界。浏览器 URL 策略拦截本地 `file:` 页面，实际布局、焦点和键盘交互待复核。此次未运行 Rust 客户端、收发测试或 Windows 集成验收。
