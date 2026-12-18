# Posta 字体修改评审

2026-12-18 · 工作区相对 HEAD 的字体相关变更，含新增的 `src/fonts.rs`、`src/components/font_picker.rs` 和 [字体设计](font-design.md)。按 AC-30 评审，依赖以 Cargo.lock 锁定的 cpui 和 cpui-render 0.3.0 源码为准。以下 4 项均为 P2。

**P2-1　切换界面字体会改变邮件源码中的缺字回退（F-04、F-09）**

在本机用「系统原生字体」和自定义 `SimSun-ExtB` 分别启动，查看同一封包含「𠀀」（U+20000）的 UTF-8 邮件源码。按渲染器的查找顺序，前者走缺字，后者可以命中 `SimSun-ExtB`。设计 §5.2 对 `mono_configured` 的解释有误，它控制另一组字体的顺序，仍允许等宽文本使用界面字体。

- [字体装配](../src/fonts.rs#L158) 把自定义家族放入 `FontSet.ui`，单独设置 `mono`。[源码阅读](../src/components/reader.rs#L760) 调用 `.mono()`，在 cpui `src/ui/text.rs:405` 选择 `FontKind::Mono`。
- cpui-render `src/text/font.rs:421–431` 的 `after(true)` 在 `ui_configured` 时把 `ui_files` 作为 `last`。同文件第 472–479 行把它追加到平台回退之后。排版和逐字测量分别经 `src/text/line.rs:889`、`src/text/glyphs.rs:644` 进入 `Fonts::resolve`，第 711–725 行遍历整个链后才查系统脚本字体。
- 边界止于本机 OpenType 字符映射和 `src/text/font/candidates/windows.rs:61` 的脚本匹配。Cascadia Mono、Consolas、Microsoft YaHei、SimSun、Segoe UI、Arial、Segoe UI Symbol、Segoe UI Emoji、Microsoft YaHei UI 和 Noto Sans SC 的 U+20000 均无映射，`simsunb.ttf` 的映射为 98。Windows 脚本表没有 U+20000 分支。这是源码和本机字体数据推导，未抓取实际绘制结果。

建议让源码的候选链独立于用户选择，优先核对 CPUI 能否关闭跨字体栈回退。若需上游支持，应在设计中记录这一限制。用两种启动设置比较同一行源码的字形或绘制结果。[现有混排测试](../src/app/tests.rs#L5777) 已含该字符，但第 5810–5815 行只切换视图并等待稳定，无法发现差异。

**P2-2　移除邮箱会丢失本次启动的生效字体（F-08）**

用 SimSun 启动，保留另一个邮箱，成功移除一个邮箱后重开设置。窗口仍用 SimSun，预览却显示 Segoe UI · Microsoft YaHei UI，还提示下次启动才应用 SimSun。

- [启动](../src/main.rs#L39) 将同一份解析结果交给窗口和 [Posta::new](../src/app/mod.rs#L170)，后者把会话信息存在 `Preferences.font`。
- [移除确认](../src/components/preferences.rs#L1035) 返回 `PreferencesAction::Remove`，删除成功后 [Posta::preferences](../src/app/system.rs#L202) 以默认值重建整个 `Preferences`。[FontPicker::default](../src/components/font_picker.rs#L26) 继而调用 [ResolvedFonts::default](../src/fonts.rs#L151)，以空字体列表和推荐模式构造新的生效状态。
- 边界止于 [FontPicker::show](../src/components/font_picker.rs#L256) 的当前摘要及第 313 行的待生效判断。窗口的字体集只在启动时注入。

建议让窗口持有启动快照，或在重建设置页时保留原快照。回归应同时覆盖已有待保存选择的情况，避免把表单中的新选择当成本次启动值。

**P2-3　缺少中文候选时预览会声称微软雅黑已生效（F-01、F-08）**

在缺少 Microsoft YaHei UI、Microsoft YaHei、SimSun 的环境选择系统原生字体。只提供 Segoe UI 和 Consolas 即可用纯函数复现。此时 `ui` 只有 Segoe UI，摘要仍为「Segoe UI · Microsoft YaHei UI」。推荐模式缺少 Noto Sans SC 时也有同样问题。

- [resolve_with](../src/fonts.rs#L219) 查找已安装中文字体，系统模式只把命中的字体加入 `ui`，但 [第 285–287 行](../src/fonts.rs#L285) 用平台预设名称补全摘要。推荐模式第 268–271 行及自定义字体不可用时第 305–308 行使用同样的兜底。
- [active_summary](../src/fonts.rs#L166) 将该名称送到 [当前生效标签](../src/components/font_picker.rs#L257)。渲染侧 cpui-render `src/text/font/candidates/windows.rs:26–32` 只尝试已有文件。
- 边界止于纯函数结果与 CPUI 平台候选表。本机安装了上述中文字体，未在缺少语言包的机器上实测。

建议把没有命中的角色保留为空，界面仅列出已命中的家族，或用本地化的「系统回退」描述未确定的角色。补测仅有西文字体和空列表两种输入。

**P2-4　下拉列表中无法悬停查看未选中的长字体名（F-07）**

较窄窗口下，两个字体名只有末尾不同，用户在选择前无法通过悬停辨认。读屏选项名称仍保留全名。

- [FontPicker::show](../src/components/font_picker.rs#L176) 只取当前选项的名称，再把 [tooltip](../src/components/font_picker.rs#L199) 绑到选择器。
- cpui `src/ui/select.rs:189–195` 对收起状态做截断。展开后第 215、240–248 行按控件宽度建面板，每一项调用 `menu_row`。菜单行调用 `Ui::text_leaf_range`，在 `src/ui.rs:1912–1926` 使用 `wrap: false`、`shrink: false`，没有逐行悬停提示。
- 边界止于 CPUI 菜单行文本和无障碍节点构造。[现有长名称测试](../src/app/tests.rs#L5574) 只检查已选值，第 5730–5735 行检查控件外框。未实际操作鼠标检查裁切效果。

建议为展开项提供截断和逐行完整名称提示，保留读屏名称。用两个长前缀相同的选项在 480 宽度下验证选择前可区分。

**验证记录**

- `git status --short`、`git diff HEAD` 和 `rg -n` 核对工作区、未跟踪文件与锁定依赖源码。`git diff HEAD --check` 和 `git diff --cached --check` 通过。设置保存链核对到 `SavedSettings::select`、`save_form`、`save_on_exit` 和 `Settings::save` 的临时文件替换边界。
- `& .\target\debug\deps\posta-7a57d6a76aee15e9.exe fonts::tests:: --test-threads=1` 使用已有测试程序，8 项通过，含仓库字体文件扫描。通过 `node -` 在内存中读取本机字体的 `name` 和 `cmap` 表，核对上述字形覆盖。
- 按仅评审的落盘范围，未重新编译或运行创建临时邮箱和配置的 AC-30 交互测试。实际窗口重启、卸载重装、双语高对比度、安装包内容与冷启动 P95 仍待验证。
