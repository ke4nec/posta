# Posta 字体与字体设置设计文档

**状态**：需求评审稿（2026-12-18）\
**适用范围**：Posta Windows v1.0（Windows 10/11 x64）；跨平台原生字体映射预留\
**关联文档**：[产品需求](requirements.md) · [界面多语言与标题栏快捷设置需求](i18n-requirements.md) · [交互设计稿](../design/posta.html#general)

## 1. 背景与目标

Posta 希望采用统一的推荐字体组合，但**应用不附带、安装、下载或分发任何字体文件**。字体完全来自当前系统已经安装的字体；应用只负责按规则选择字体，并允许用户在设置中覆盖默认选择。

### 1.1 已确认原则

- 推荐字体组合：
  - 西文与数字：**Inter**
  - 中文：**Noto Sans SC**（Google Fonts / Noto 家族名称；界面文案不再备注“思源黑体”）
  - 等宽源码：**JetBrains Mono**
  - Emoji：系统默认 Emoji 字体
- 默认规则：每个平台分别检测推荐字体是否已安装在当前系统中；找到推荐字体则使用推荐字体，未找到则使用该平台对应的原生字体。
- 用户可在“设置 → 常规与外观 → 外观 → 字体”通过字体下拉菜单覆盖默认规则：选择“推荐字体（默认）”“系统原生字体”或系统中的其他已安装字体，并提供“恢复默认”。
- 字体选择应用于界面与邮件正文；等宽源码和 Emoji 不受该选择影响。
- 应用不修改 Windows 系统字体设置，不自动安装字体，不联网下载字体或远程字体。

### 1.2 非目标

- 不随仓库、安装包或可执行文件分发字体文件，不做字体子集化。
- 不改变字号、行高、正文缩放、列表密度、粗细层级或邮件正文排版规则。
- 不改变远程内容拦截策略；邮件中的远程字体仍默认拦截。
- 不提供字体下载、字体商店、字体同步或自动安装。
- 不单独提供“界面字体 / 阅读字体 / 等宽字体”三套设置（未来如需拆分另行评审）。

## 2. 字体角色与默认解析

| 角色 | 适用范围 | 推荐字体（系统已安装时） | 平台原生回退 |
| --- | --- | --- | --- |
| 界面与正文比例字体 · 西文 | 标题、列表、按钮、信头、阅读正文、写信正文 | Inter | Windows：Segoe UI；macOS：SF Pro；Linux：fontconfig `sans-serif` |
| 界面与正文比例字体 · 中文 | 同上 | Noto Sans SC | Windows：Microsoft YaHei UI → 系统中文回退；macOS：PingFang SC；Linux：fontconfig `sans-serif:lang=zh-CN` |
| 等宽字体 | 邮件源码、等宽代码/对齐数字 | JetBrains Mono | Windows：Cascadia Mono → Consolas；macOS：SF Mono → Menlo；Linux：fontconfig `monospace` |
| Emoji | 全部界面与邮件内容 | 系统默认 Emoji | Windows：Segoe UI Emoji；macOS：Apple Color Emoji；Linux：fontconfig Emoji |

### 2.1 默认规则（推荐字体）

用户选择“推荐字体（默认）”时，按西文、中文、等宽三个角色独立检测，而不是检测到一个字体就整体切换：

- 西文推荐 `Inter` 已安装 → 西文和数字使用 Inter；否则使用平台原生西文字体。
- 中文推荐 `Noto Sans SC` 已安装 → 中文使用 Noto Sans SC；否则使用平台原生中文字体。
- 等宽推荐 `JetBrains Mono` 已安装 → 等宽源码使用 JetBrains Mono；否则使用平台原生等宽字体。
- Emoji 始终使用系统 Emoji 字体，不参与推荐字体检测。

候选字体栈需要按“字形角色”排序，避免推荐字体部分缺失时被其他字体抢占：

1. 西文推荐：`Inter`
2. 平台原生西文：Windows `Segoe UI` / macOS `SF Pro` / Linux `sans-serif`
3. 中文推荐：`Noto Sans SC`
4. 平台原生中文：Windows `Microsoft YaHei UI` / macOS `PingFang SC` / Linux `sans-serif:lang=zh-CN`

例如系统未安装 Inter、但安装了 Noto Sans SC 时，西文应使用 `Segoe UI`（平台原生西文），而不是被 Noto Sans SC 自带的拉丁字形接管；中文则使用 Noto Sans SC。若未安装 Noto Sans SC，中文使用微软雅黑等平台原生中文字体。

CPUI 0.3.0 在 Windows 上默认的平台候选为 `segoeui.ttf`（界面）、`CascadiaMono.ttf` / `consola.ttf`（等宽）以及回退栈 `msyh.ttc` / `simsun.ttc`、`segoeui.ttf` / `arial.ttf`、`seguisym.ttf`、`seguiemj.ttf`（其中 `msyh.ttc` 索引 0 为 `Microsoft YaHei`，显式指定 `Microsoft YaHei UI` 可沿用 Posta 现有的界面中文排版）。由于 CPUI 0.3.0 的 `FontSpec::Name` 在 Windows 上会先按文件名前缀匹配（见 §4.1、§5.2），**不得**将未经校验的推荐字体直接填入 `FontSet`，而是先按精确家族名过滤已安装字体后再按上述顺序装配。

无论中文还是英文界面，均保留 `cjk_language = Some("zh-CN")`，确保简体中文字形与汉字的地区写法在切换界面语言后仍保持一致（与现有 [src/app/mod.rs](../src/app/mod.rs) 行为一致）。

### 2.2 系统原生字体

用户明确选择“系统原生字体”时，比例字体不再尝试推荐字体：

- Windows：`Segoe UI` + `Microsoft YaHei UI`（缺字继续按 CPUI 平台回退补齐）
- macOS：`SF Pro` + `PingFang SC`
- Linux：fontconfig 解析的 `sans-serif` 与中文回退

等宽与 Emoji 仍按第 2 节各自规则解析（Windows 等宽在已安装 `JetBrains Mono` 时使用 `JetBrains Mono`，否则使用 `Cascadia Mono → Consolas`），不随该选项改变。Windows 下实际解析的比例字体栈为 `Segoe UI` + `Microsoft YaHei UI`，界面选项标签中文显示为“系统原生字体（Windows：Segoe UI · 微软雅黑）”，英文显示为 `System native (Windows: Segoe UI · Microsoft YaHei)`；其他平台显示对应平台原生字体名称。

### 2.3 自定义字体

下拉菜单中的“已安装字体”来自当前系统已安装字体家族列表。选择某个字体家族 `F` 后：

1. `F` 作为界面与邮件正文比例字体的主字体；
2. `F` 缺少的字符按第 2.1 节相同的角色顺序回退：**西文推荐（Inter）→ 平台原生西文（Windows 为 Segoe UI）→ 中文推荐（Noto Sans SC）→ 平台原生中文（Windows 为 Microsoft YaHei UI）**，并按规范化名称去重（仅保留已安装字体）；
3. 仍缺少的字符使用 CPUI 平台脚本回退字体（如阿拉伯文、泰文、韩文等）；
4. 所有字体都没有该字符时显示 `.notdef`，不崩溃；
5. 等宽源码与 Emoji 不受影响。

即用户选择 `Segoe UI` 时，英文由 `Segoe UI` 显示，中文仍回退到已安装的 `Noto Sans SC` 或系统中文；选择 `SimSun` 时，其中英文字形都由 `SimSun` 优先显示；若选择仅含中文字形的字体 `F` 且系统未安装 `Inter`、已安装 `Noto Sans SC`，西文仍先回退到 `Segoe UI`，不被 `Noto Sans SC` 抢占。

### 2.4 不可用与恢复

- 自定义字体与系统已安装家族列表匹配时，使用与 CPUI `installed_fonts()` 一致的规范化规则（忽略 ASCII 大小写、空格、连字符与下划线），命中后映射到规范家族名，避免手改配置大小写差异导致误报不可用或在列表中出现重复项。
- 保存的自定义字体在当前系统不存在（例如换机器、字体被卸载）时，不阻止启动；生效字体自动回落到“推荐字体（默认）”规则。
- 设置页保留原保存值并在下拉菜单中插入带“不可用”标注的对应条目（如 `F（不可用）` / `F (Unavailable)`），避免选择器显示为空白；仅修改缩放或密度等其他设置并保存时保留原 `Family(F)`，直到用户显式改选或点击“恢复默认”。如果该字体重新可用（安装后重启）则自动恢复使用。
- 配置缺少字体字段或值无法解析（类型错误、未知枚举值、空名称、非法控制字符或超长名称）时，回退为“推荐字体（默认）”，不影响 `window.json` 中其他合法设置。
- 字体属于常规设置表单字段，跟随“保存设置”、关闭设置页与退出时的表单保存流程（`SavedSettings::save_form` / `save_on_exit`），**不**采用主题和语言的即时单项保存逻辑：未点击保存前切换主题或语言不会提前写入待保存的字体改动（遵循[界面多语言与标题栏快捷设置需求](i18n-requirements.md#2-用户操作)的表单隔离规则）；表单写入失败时沿用现有 `settings-failed` 提示，磁盘保留上次成功保存值。

## 3. 设置界面与交互

位置：**设置 → 常规与外观 → 外观**，位于“列表密度”和“正文默认缩放”之后，作为全宽设置块。设计稿见 [design/posta.html](../design/posta.html#general)。

### 3.1 控件组成

- **字体下拉菜单**
  - `推荐字体（默认）`：执行第 2.1 节自动规则。
  - `系统原生字体（当前平台）`：执行第 2.2 节。
  - `已安装字体`：当前系统字体家族，按名称忽略大小写排序；包含等宽字体，允许用户选择。过滤空名称、以 `.` 开头的系统内部名称以及 `@` 开头的直排别名，去重规则与 CPUI `installed_fonts()` 一致。若当前保存的自定义字体不在已安装列表中，在选项中额外保留对应的“不可用”条目。
  - 交互设计稿 [design/posta.html](../design/posta.html#general) 使用 `<optgroup>` 展示推荐、平台和已安装字体。桌面端将推荐与平台选项置顶，在虚拟列表中按名称排列已安装字体。
  - 过长字体名截断显示，并通过悬停提示（tooltip）和读屏名称提供完整字体家族名。
- **规则说明文字**
  - 说明默认检测系统已安装的推荐字体（Inter、Noto Sans SC），未找到时使用平台原生字体；保存后于下次启动生效，应用于界面与邮件正文，等宽源码与 Emoji 不受影响。
- **字体预览卡片**
  - 展示中英数混排示例文案（包含中文、英文、数字与标点），便于观察字形宽度、粗细和回退效果。
  - **v1.0 基线（CPUI 0.3.0）**：由于字体集仅在启动时注入，预览卡片实际渲染的是**当前会话已生效的字体**。元信息区明确标示当前实际生效字体（如“当前生效：Segoe UI · Noto Sans SC”）；当用户选择的选项与当前会话生效设置不同时，明确展示“下次启动将应用：<所选字体>”的待生效提示，**避免将尚未生效的新字体名直接标注在旧字形样本上造成误导**；若保存字体不可用，同步提示已回落至推荐字体规则。
  - **终态交互目标**：交互设计稿 [design/posta.html](../design/posta.html#general) 展示了 CPUI 后续补齐运行时字体集更新能力后“选择即实时渲染目标字形”的效果（见 §5.2）。
- **恢复默认**
  - 仅在当前选择不是“推荐字体（默认）”时显示（包括“系统原生字体”、已安装自定义字体和“不可用”的已保存字体）；点击后将当前选择恢复为“推荐字体（默认）”，更新状态提示并显示操作反馈，同时**将键盘焦点交回字体下拉控件**（避免按钮隐藏后焦点丢失）。
- **键盘与读屏**
  - 使用标准下拉选择器的键盘行为；Tab 聚焦、方向键选项、Enter/空格确认、Esc 关闭。
  - 标签、说明、选项、待生效提示与“不可用”提示均纳入界面语言资源；字体家族名称保持原值。
  - 不依赖颜色单独表达选中、待生效或不可用状态，沿用现有焦点环与高对比度样式。

### 3.2 生效时机与预览

当前锁定的 CPUI 0.3.0 通过 `Options::fonts` / `Options::font` / `Options::mono_font` 在窗口和渲染器创建时建立字体系统，应用代码不能直接替换已创建窗口的字体集。因此 v1.0 的基线行为为：

- 打开设置页并切换下拉选项时，实时更新待生效目标、“恢复默认”按钮可见性与状态提示；预览卡片继续以当前会话已生效字体渲染并清楚标明当前生效字体；
- 点击“保存设置”、按 Esc / 返回离开设置页或正常退出应用时，按现有常规设置表单流程写入 `config/window.json`；
- 新字体在**下次启动 Posta** 时用于界面与邮件正文；
- 设置页明确提示“保存后于下次启动生效”。

如果 CPUI 在实现阶段提供运行时 `set_fonts` / 重建渲染器接口，可不改变配置格式和默认规则，将行为升级为保存后即时应用到当前窗口，并启用即时字形预览；该升级不阻塞本需求基线。

## 4. 平台适配与检测

### 4.1 推荐字体检测

- 使用 `cpui_render::installed_fonts()` 的精确家族名匹配结果判断推荐字体及自定义字体是否已安装（CPUI 0.3.0 的 `cpui` 上层未转发该函数和 `FontFamily`，需要在 [Cargo.toml](../Cargo.toml) 直接声明已锁定的 `cpui-render = "0.3.0"`，不引入新依赖；如上游 `cpui` 后续补齐转发接口则改为通过 `cpui` 调用）。
- **禁止直接用 `FontSpec::Name("Inter").check()` 作为存在性判断依据**：CPUI 0.3.0 在 Windows 上的 `resolve_name` 会优先按文件名词干前缀匹配（`stem.starts_with(normalize(name))`），且非目标家族仅作排序权重而不作过滤。因此未安装 `Inter` 但安装了 `InterTight` / `InterDisplay` / `Interstate` 时，`FontSpec::Name("Inter")` 会误命中前者；同理，已卸载的自定义字体也可能被同前缀字体文件误命中。必须按 `normalize(family.name) == normalize(target)` 做精确家族名匹配，仅把确认已安装的家族放入 `FontSet`。
- Windows 同时扫描系统字体目录（`%SystemRoot%\Fonts`）与当前用户字体目录（`%LOCALAPPDATA%\Microsoft\Windows\Fonts`）；字体家族名读取 OpenType `TYPOGRAPHIC_FAMILY_NAME` / `FAMILY_NAME`，不依赖文件名大小写、空格、连字符或下划线。
- **启动缓存与设置页非阻塞**：
  - CPUI 0.3.0 的 `Options.fonts` 必须在渲染器创建前确定，且即使在未改动前的 Posta 中，`FontSpec::Name("Microsoft YaHei UI")`（文件名为 `msyh.ttc`）与 `FontSpec::Name("Consolas")`（文件名为 `consola.ttf`）在无文件名前缀命中时也已同步触发 `installed_fonts()` 并写入进程级 `OnceLock` 缓存。
  - 启动阶段通过统一的字体解析函数一次性完成检测并填充缓存，避免重复扫描，且必须在冷启动基准测试中复核 P95 仍满足 `≤ 1.5 秒` 预算；
  - 设置页打开时绝不在 UI 帧内同步扫描字体目录：若缓存尚未就绪（例如测试环境或未来引入的快速启动路径），必须在后台线程加载完成后通过 `ui.waker()` / `request_repaint()` 刷新设置页，确保不阻塞 UI 线程与首帧。
- 运行期间新安装的字体在下次启动后生效；这与 CPUI `installed_fonts()` 的进程级缓存和“下次启动生效”的字体切换规则一致。
- Windows 推荐字体名称使用 `Inter`、`Noto Sans SC`、`JetBrains Mono`；不额外把“思源黑体”作为自动检测别名，用户可在已安装字体中手动选择它。

### 4.2 跨平台映射

| 平台 | 推荐检测 | 原生比例字体 | 原生等宽 | 原生 Emoji |
| --- | --- | --- | --- | --- |
| Windows 10/11 x64 | Inter / Noto Sans SC / JetBrains Mono | Segoe UI → Microsoft YaHei UI | Cascadia Mono → Consolas | Segoe UI Emoji |
| macOS（预留） | 同上 | SF Pro → PingFang SC | SF Mono → Menlo | Apple Color Emoji |
| Linux（预留） | 同上 | fontconfig `sans-serif` → 中文回退 | fontconfig `monospace` | fontconfig Emoji |

v1.0 只在 Windows 10/11 x64 上验收；macOS/Linux 列在适配层文档中，待对应平台进入范围时按同一规则验证。

## 5. 技术设计

### 5.1 配置模型

`src/settings.rs` 的 `Settings` 增加 `pub font: FontChoice` 字段，随现有设置写入 `config/window.json`：

```rust
#[derive(Serialize, Debug, Default, Clone, PartialEq, Eq)]
#[serde(tag = "kind", content = "family")]
pub enum FontChoice {
    #[default]
    Recommended,
    System,
    Family(String),
}
```

JSON 序列化形态示例：`{"kind":"Recommended"}`、`{"kind":"System"}`、`{"kind":"Family","family":"SimSun"}`。

- **手写宽松反序列化（不派生 `Deserialize`）**：沿用 `Language` 在 [src/settings.rs](../src/settings.rs) 中的 `serde_json::Value` 解析模式，手动实现 `Deserialize for FontChoice`。若遇到旧配置缺字段（配合 `Settings` 的 `#[serde(default)]`）、未知 `kind`、类型错误（如数字/`null`/裸字符串）或缺失/非法 `family`，仅将 `font` 回退为 `Recommended`，绝不导致整个 `window.json` 反序列化失败。
- **加载与保存双向清洗**：`Family(name)` 在反序列化与保存前均去除首尾空白；空字符串、以 `.` 或 `@` 开头、含控制字符或超过 128 字符的名称统一回落到 `Recommended`。
- **表单保存边界**：`font` 属于常规设置表单字段，通过 `SavedSettings::save_form` / `save_on_exit` 保存；主题和语言仍通过 `SavedSettings::select` 单独即时保存，不相互覆盖或提前提交未保存的字体改动。

### 5.2 字体集构建与 CPUI 接入

在 [src/settings.rs](../src/settings.rs) 的 `Settings::window(&self, options: Options)` 中调用字体装配模块生成 `cpui::FontSet` 并应用到 `Options`（[src/main.rs](../src/main.rs) 加载设置失败时自动回退 `Settings::default()`，即 `Recommended`；[src/app/mod.rs](../src/app/mod.rs) 的无参 `app::options()` 保持返回默认推荐字体集，确保现有测试与提醒窗口夹具兼容）：

- 生成 `cpui::FontSet`：
  - `ui`：基于已安装字体集合按精确规范化家族名过滤，再按第 2.1/2.2/2.3 节顺序构造去重后的 `FontSpec::Name` 列表；
  - `mono` 按 `JetBrains Mono` → 平台原生等宽（Windows 为 `Cascadia Mono` → `Consolas`）装配。CPUI 0.3.0 默认会在平台候选缺字时尝试界面字体。Posta 通过 [本地 cpui-render 补丁](../vendor/cpui-render/src/text/font.rs) 启用 `FontSet.isolate_mono`，等宽文字使用独立的字体链并保留平台和 Emoji 回退。
  - `cjk_language = Some("zh-CN")` 保持不变（中英文界面一致）；
  - 继续使用现有 `Theme` 字号、字重与 `FontWeights`（CPUI 0.3.0 原生支持可变字体的 `wght`/`opsz` 轴，如 `Inter` 与 `NotoSansSC-VF.ttf`，以及静态字重同族文件如 `segoeuib.ttf`、`msyhbd.ttc`、`JetBrainsMono-Bold.ttf`）；
  - Emoji 不写入 `FontSet`，由 CPUI 平台 Emoji 回退（`seguiemj.ttf`）处理。
- 不在启动路径中复制或嵌入字体字节；不新增字体文件依赖。
- 设置页展示“当前会话实际生效字体”、推荐字体各角色命中情况和“保存字体不可用”状态时，复用启动期解析函数的结构化结果（如 `ResolvedFonts`），避免 UI 展示与启动装配规则不一致。

CPUI 0.3.0 的已知限制：

- `Options.fonts` 只在渲染器创建时生效，应用无法通过 `Ui` 替换字体系统；因此字体切换按 §3.2 在下次启动生效。
- `cpui_render::Renderer::set_fonts` 已存在于渲染层，但 CPUI 应用层没有公开转发。若后续 CPUI 提供该接口或重载窗口能力，可启用即时预览与即时应用，不改变配置和解析规则。
- `cpui` 0.3.0 未重新导出 `installed_fonts()` 与 `FontFamily`，需在 [Cargo.toml](../Cargo.toml) 中显式添加已锁定的 `cpui-render = "0.3.0"`（已在 `Cargo.lock` 与 `THIRD-PARTY-NOTICES.md` 中，无新增第三方包）。
- `cpui-render` 0.3.0 的 `resolve_name()` 在 Windows 上先按文件名词干前缀匹配（`starts_with`）再回落家族表；通过先按 `installed_fonts()` 精确家族名过滤可拦截未安装字体的前缀误匹配。残余边界：若某已安装字体文件未以家族名命名，且字体目录中恰好存在另一个以该家族名开头的不相关字体文件，CPUI 0.3.0 仍可能优先打开后者（该问题需上游 CPUI 收紧 `by_file_name` 匹配或暴露已解析文件规格解决）。
- `cpui-render` 0.3.0 在文件名前缀未命中时会同步调用 `installed_fonts()` 扫描系统与用户字体目录并缓存于 `OnceLock`；需将启动解析纳入冷启动性能回归（P95 ≤ 1.5 秒）。

### 5.3 界面实现落点

- [Cargo.toml](../Cargo.toml) 与 `Cargo.lock`：添加直接依赖 `cpui-render = "0.3.0"`（与现有 `cpui` 锁定的版本一致，零新增外部 crate）以访问 `cpui_render::installed_fonts()`。
- 新增字体解析模块（例如 `src/fonts.rs`）：集中维护平台原生名称、规范化家族名匹配、推荐字体检测、`FontSet` 装配、生效状态摘要与不可用回落，并提供可注入字体集合的纯函数便于单元测试。
- [src/settings.rs](../src/settings.rs)：新增 `FontChoice`（含手写宽松 `Deserialize` 与清洗）、`Settings.font`、`Settings::window` 字体接入及序列化/保存隔离测试。
- [src/app/mod.rs](../src/app/mod.rs)：将硬编码的 `Segoe UI` / `Consolas` / `Microsoft YaHei UI` 替换为调用 `src/fonts.rs`，保留 `app::options()` 返回默认推荐配置，并在 `Posta` 中保存本次启动解析后的生效字体摘要供设置页展示。
- [src/components/preferences.rs](../src/components/preferences.rs) 在密度和缩放之后显示 [FontPicker](../src/components/font_picker.rs)。用 `ui.popover` 和 `ui.list` 展示虚拟列表，截断的行提供完整名称提示，读屏保留全名。恢复默认后焦点回到选择器。预览只列出已命中的家族，全部缺失时显示“系统回退字体”。移除账户重置设置页时保留启动快照。
- [src/components/mod.rs](../src/components/mod.rs) 的主题字号/字重不需要变化；[src/mail/document.rs](../src/mail/document.rs) 仍不读取 HTML `font-family`，正文使用界面比例字体，行为不变。
- [locales/zh-CN.ftl](../locales/zh-CN.ftl)、[locales/en.ftl](../locales/en.ftl) 与 [src/i18n.rs](../src/i18n.rs) 新增字体设置文案并通过 `Translations::check()` 校验双语一致；字体家族名不翻译。
- [design/posta.html](../design/posta.html) 已包含默认下拉、规则说明、预览、恢复默认、窄窗适配及中英文翻译。

### 5.4 测试策略

- **设置序列化与表单保存隔离**：旧配置无 `font` 字段、未知 `kind`、非法类型（数字/`null`/字符串）、空白/`.` 开头/含控制字符/超长自定义字体名、合法配置保存/重载往返（默认值为 `Recommended`）；验证 `SavedSettings::select`（主题/语言）不会提前提交未保存的 `font` 表单改动，保存失败时保留上次磁盘值。
- **候选栈与前缀冲突单元测试**：通过可控的“已安装字体集合”输入验证推荐/系统/自定义三种模式及平台映射；覆盖推荐部分缺失、全部缺失、全部存在、仅含同前缀字体（如仅安装 `Inter Tight` 而无 `Inter` 时不得误命中）、自定义 CJK 字体在缺少 `Inter` 但有 `Noto Sans SC` 时西文先回退 `Segoe UI`、大小写/空白规范化匹配、自定义不可用回落，以及等宽独立检测不受界面选择影响。
- **集成/离线渲染与设置页交互**：用 cpui-test 或 CPUI 当前系统字体渲染中英文、Emoji、等宽源码、生僻字和标点，验证无崩溃、无异常截断、无字体泄漏；验证设置页下拉、长字体名截断与提示、不可用条目保留（修改缩放保存不丢失原不可用字体）、点击“恢复默认”后焦点归位、480/760/1280 宽度与中英文/高对比度显示；需要推荐字体存在时在使用相应字体的环境或通过显式 `FontSpec::Path` 测试夹具验证，不把字体文件提交仓库。
- **启动与性能**：验证启动字体解析不超出本地冷启动 P95 `≤ 1.5 秒` 预算；设置页在缓存未就绪场景下异步加载、不阻塞首帧或冻结 UI；不增加安装包和内存中字体文件体积。
- **无字体文件校验**：CI/测试检查仓库、`assets/`、`packaging/` 与安装产物没有 `.ttf/.otf/.ttc/.otc/.woff/.woff2/.eot` 字体文件；`cargo build --locked --profile dist` 与安装包体积不变（仍满足 ≤ 60 MB）。

## 6. 版权与许可证约束

本需求**不分发字体软件**，因此不会触发 font 文件的 OFL 再分发义务，但必须把边界写进实现和验收：

- 不把 Inter、Noto Sans SC 或 JetBrains Mono 的字体文件放入仓库、`assets/`、`include_bytes!`、安装包资源、用户数据目录或安装目录。
- 不联网下载、不自动安装字体，不把字体作为安装包可选组件分发。
- 应用只按字体家族名称请求系统已安装字体，属于对字体名称的描述性使用；不得使用字体厂商 Logo、暗示赞助或官方合作。
- 不修改系统字体或写入 Windows 字体注册表。
- 文档中可以记录推荐字体的名称和上游来源链接（Inter、Google Fonts Noto Sans SC、JetBrains Mono），但不附带字体文件。
- 若未来需求变更为内嵌字体、随安装包分发字体、生成子集或自动下载字体，必须先补充许可证评审：
  - 三款字体均采用 SIL OFL 1.1，允许商业软件嵌入和再分发，但必须随附版权声明和 OFL 全文；
  - 修改版本（含字体子集）必须遵守保留字体名与同一许可证要求，并建议改名为自有字体名；
  - 更新 `THIRD-PARTY-NOTICES.md`，并让安装包或应用内可查看对应许可证文本；
  - 固定上游版本、SHA-256、生成脚本和字符集定义。
- 当前仓库的 `THIRD-PARTY-NOTICES.md` 只覆盖 cargo 依赖；本需求不新增字体条目，除非未来实际分发字体文件。

## 7. 验收清单

详细产品验收入口为 AC-30（见 [产品需求](requirements.md#9-首版验收清单)）。

| 编号 | 场景 | 通过条件 |
| --- | --- | --- |
| F-01 | 干净 Windows 10/11 环境，未安装 Inter、Noto Sans SC、JetBrains Mono | 默认规则正常启动；西文与数字使用平台原生西文，中文使用平台原生中文，源码使用平台原生等宽；无缺字、无启动失败 |
| F-02 | 只安装 Inter / 只安装 Noto Sans SC / 三者全部安装；另测仅安装同前缀字体（如 `Inter Tight`）而未安装 `Inter` | 按角色独立生效：仅精确匹配已安装的推荐字体，缺失角色回退平台原生字体，不被其他推荐字体或同前缀字体的字形抢占 |
| F-03 | 选择“系统原生字体”并保存重启 | 即使推荐字体已安装，界面与正文仍使用平台原生字体；等宽与 Emoji 不受影响 |
| F-04 | 选择已安装字体（如 SimSun、Segoe UI）并保存重启 | 该字体成为界面与正文主字体；缺字按 §2.3 角色顺序回退（西文先于中文）；等宽源码与 Emoji 不变；恢复默认可回到推荐规则 |
| F-05 | 保存字体设置后卸载该字体，重启并重开设置；仅修改缩放保存后退出，再重装该字体并重启 | 应用正常启动并回落默认规则；设置页保留原保存值并标明不可用（不显示空白）；修改其他设置保存不覆盖原不可用值，重装后恢复使用，也可重新选择或恢复默认 |
| F-06 | 旧配置缺少字体字段、配置值非法、未保存字体时切换主题/语言、设置保存失败 | 无字体字段与非法值均回落推荐默认且保留其他合法设置；切换主题/语言不提前写入未保存的字体表单项；表单保存失败沿用 `settings-failed` 提示并保留磁盘上次成功值 |
| F-07 | 降级/受控环境：字体列表加载中打开设置页；长字体名与键盘操作 | UI 帧不阻塞，列表完成后异步刷新；长字体名截断并可查看完整名称；点击“恢复默认”后键盘焦点回到字体下拉控件；键盘、读屏、高对比度可用 |
| F-08 | 中英文、480/760/1280 宽度、100%–200% 缩放、深浅色 | 设置项完整可见，预览、规则说明和“恢复默认”不溢出；v1.0 预览明确区分“当前生效字体”与“下次启动将应用”；中英文界面均无裸露资源 ID |
| F-09 | 混合文本、Emoji、生僻字、邮件源码、含远程字体的邮件 | 界面与正文正常回退；等宽源码与 Emoji 不被字体选择改变；远程字体仍不加载 |
| F-10 | 仓库、安装包与冷启动检查 | 仓库、`assets/`、安装目录、`PostaSetup.exe` 与 `posta.exe` 中无 `.ttf/.otf/.ttc/.otc/.woff/.woff2/.eot` 字体文件；安装体积不超过 60 MB；不联网下载字体；冷启动 P95 仍满足 `≤ 1.5 秒` |

## 8. 待确认与后续事项

1. **本地 `vendor` 补丁维护**：当前通过 [Cargo.toml](../Cargo.toml) 的 `[patch.crates-io]` 使用同步自上游 `dev`（提交 `c0818e7`，版本 0.4.3）的本地副本，保留 `vendor/cpui/src/ui/indicator.rs` 的高亮即时跟随、`vendor/cpui-render` 的等宽字体隔离（`font.rs`、`glyphs.rs`、`line.rs`、`frame.rs`、`cells.rs`）与字体名称并行读取（`font_list.rs`）补丁；上游已修复的富文本分组与字簇绘制（`cpui/src/rich.rs`，#653）和字体目录项类型查询（`cpui-render/src/text/font_path.rs`，#666）已采用上游实现，不再保留本地补丁。提交变更时须将 `vendor/` 与 `Cargo.toml`、`Cargo.lock` 一并纳入；升级上游时需对照新版本重新套用未修复的补丁，并在上游提供等价能力后移除对应补丁及 `[patch.crates-io]` 声明。
2. **CPUI 上游字体能力**：是否在上游补充运行时 `set_fonts` / 重载接口（支持即时应用与即时字形预览）、重新导出 `installed_fonts()` 与 `FontFamily`，以及收紧 Windows `by_file_name` 的精确家族名匹配；均不阻塞本基线落地。
3. **跨平台落地**：macOS/Linux 的原生字体名称与 fontconfig 回退待对应平台进入范围后实测；当前仅 Windows 验收。
4. **字体列表规模与检索**：字体列表按名称排序并虚拟化显示。是否增加搜索过滤取决于实际检索需求。
5. **是否提供“安装推荐字体”引导**：当前明确不做自动下载/安装；如未来增加，必须先按第 6 节补充许可证与隐私评审。
