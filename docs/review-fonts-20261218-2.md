# Posta 字体修改评审（第二份）

2026-12-18 · 以 21:05 的工作区为准，范围是相对 `e55264d` 的字体相关变更，含评审期间新增的 `vendor/cpui-render` 本地补丁。按 AC-30 评审，依赖以 Cargo.lock 锁定的 cpui 0.3.0、补丁后的 cpui-render 和已发布的 0.3.0 源码为准。[第一份评审](review-fonts-20261218.md) 的 4 项在当前工作区已修复，复核见文末。以下 2 项为 P2，7 项为 P3。评审期间工作区有并行修改，20:46:30 之后保持稳定。

**P2-1　本地补丁版 cpui-render 没有进入文档和升级流程（F-09）**

为了让等宽源码不使用界面字体，`Cargo.toml` 用 `[patch.crates-io]` 把 cpui-render 换成仓库内的补丁副本。补丁本身正确，落地不完整：副本与已发布的 0.3.0 同版本号，锁文件里只有两行消失可以分辨；`AGENTS.md`、需求和开发计划都没有提到它；`vendor/` 尚未跟踪，与 `Cargo.toml`、`Cargo.lock` 分开提交时，新检出的 `cargo build --locked` 找不到这个路径依赖。

- [补丁声明](../Cargo.toml#L46) 指向 `vendor/cpui-render`。[Cargo.lock](../Cargo.lock#L763) 中该包的 `source` 和 `checksum` 两行被移除，这是锁文件里唯一的本地标记。
- 副本与已发布的 0.3.0 逐文件比较，只有 [isolate_mono 字段](../vendor/cpui-render/src/text/font.rs#L209) 和[回退链分支](../vendor/cpui-render/src/text/font.rs#L425) 两处不同，[版本号](../vendor/cpui-render/Cargo.toml#L16) 仍为 `0.3.0`。
- [字体设计 §5.2](font-design.md#L181) 和 [THIRD-PARTY-NOTICES](../THIRD-PARTY-NOTICES.md#L12) 提到了补丁；[AGENTS.md 的项目结构](../AGENTS.md#L3)、[需求](requirements.md) 和[开发计划](development-plan.md) 没有。升级 `cpui` 后要重新套用补丁这一点没有记录。
- `git status --short` 显示 `vendor/` 未跟踪。检查止于清单与锁文件，未在缺少该目录的检出上构建，也未验证带构建元数据的版本号能否被 `[patch]` 接受。

建议把 `vendor/`、`Cargo.toml`、`Cargo.lock` 放进同一次提交，在 AGENTS.md 的项目结构里加上 `vendor/`，在字体设计 §8 记录补丁的范围、升级 `cpui` 时重新套用、上游提供等价能力后移除。可考虑让副本的版本号与官方包可区分。复测时在全新克隆上执行 `cargo build --locked --release`。

**P2-2　测试夹具的字体随开发机变化（F-01、F-02）**

仅测试使用的 `app::options()` 按推荐规则解析本机字体。本机系统字体目录装有 `NotoSansSC-VF.ttf` 和 `CascadiaMono.ttf`，没有 Inter 和 JetBrains Mono，因此界面夹具的字体是 `Segoe UI`、`Noto Sans SC`、`Microsoft YaHei UI`，等宽是 `Cascadia Mono`、`Consolas`。在没有 Noto Sans SC 和 Cascadia Mono 的 Windows 10 上变成 `Segoe UI`、`Microsoft YaHei UI` 和 `Consolas`；装有 Inter 或 JetBrains Mono 的开发机上全部度量再次变化。字宽相关的断言只能在某一种机器上成立。

- [options()](../src/app/mod.rs#L59) 经 [resolve_current](../src/fonts.rs#L170) 读取真实已装字体，验收、界面和提醒窗口的测试共 13 处使用，例如 [acceptance.rs](../src/app/tests/acceptance.rs#L53) 和 [reminders.rs](../src/components/reminders.rs#L650)。
- [字体设计 §5.2](font-design.md#L177) 保留无参 `app::options()` 的理由是让现有测试与提醒窗口夹具兼容，按机器解析达不到这个目的。
- 本机在这套字体下全量通过，`e55264d` 在固定的 `Segoe UI`、`Consolas`、`Microsoft YaHei UI` 下也全量通过，测试中没有发现像素字面量断言，问题目前是潜在的。检查止于这两种配置，未在装有 Inter 或 JetBrains Mono 的机器上运行。

建议夹具改用固定字体集，通过 `resolve_with` 传入固定列表，或沿用 `e55264d` 的固定 `FontSpec`；只让[真实字体测试](../src/app/tests.rs#L5912)调用 `resolve_current`。复测时在有和没有推荐字体的机器上各跑一次全量测试。

**P3-1　等宽独立性测试在缺少 SimSun-ExtB 时直接通过（F-09）**

`source_glyphs_are_independent_of_the_ui_font` 用 SimSun-ExtB 的扩展区字形判断界面字体是否进入等宽链。本机没有这个字体时它立即返回，补丁失效也不会被发现。该字体是否随所有 Windows 10/11 安装没有核实。

- [提前返回](../src/fonts.rs#L286) 在 `unavailable` 有值时结束测试，没有任何断言。
- [补丁字段](../src/fonts.rs#L131) 在 `font_set` 里固定开启。评审期间补丁加入前该测试的等宽断言失败，加入后通过，说明装有该字体时校验有效。
- 检查止于源码和本机的一次失败、一次通过。

建议在用例注释里写明依赖，并在 AC-30 的验收记录中注明该用例只在装有 SimSun-ExtB 的机器上有校验力。如需不依赖机器的校验，可按字体设计 §5.4 改用 `FontSpec::Path` 夹具，不提交字体文件。

**P3-2　移除邮箱后保留字体选择器的修复没有回归测试（F-08）**

[第一份评审](review-fonts-20261218.md) 的 P2-2 指出移除邮箱会丢失启动时的生效字体。修复改为重建设置页时保留字体选择器，但没有测试覆盖这条路径，后续重构可能悄悄回退。

- [移除成功分支](../src/app/system.rs#L202) 调用 [reset_after_account_removal](../src/components/preferences.rs#L400)，后者用 `mem::take` 保留 `font` 字段。
- 在 `src` 下搜索 `reset_after_account_removal` 只有定义和这一处调用，没有测试引用。检查止于搜索与源码。
- 建议补一条用例：以自定义字体启动并保留两个邮箱，移除其中一个后重开设置，核对“当前生效”等于启动摘要且没有待生效提示；再覆盖表单里另有未保存选择的情况。

**P3-3　混排渲染测试第 3 段没有有效断言（F-09）**

`ac30_font_picker_async_loading_responsive_widths_contrast_and_mixed_rendering` 的第 3 段用三种字体和三档缩放渲染含中文、Emoji、生僻字和远程字体声明的邮件，但不断言任何渲染结果。`opts.fonts` 与 `resolved.font_set()` 出自同一个函数，比较恒等；之后的循环只切换到源码视图并等待稳定。F-09 的“无异常截断”没有对应的检查。

- [恒等断言](../src/app/tests.rs#L5939) 两侧都由 [window()](../src/settings.rs#L284) 和 `resolve_current` 产生。
- [渲染循环](../src/app/tests.rs#L5928) 到[切换源码视图](../src/app/tests.rs#L5960) 之间只有 `settle`。检查止于源码，未抓取绘制结果。
- 建议比较不同字体集下的截图像素，与 `source_glyphs_are_independent_of_the_ui_font` 的做法一致；或断言源码视图已打开。否则删去这段，避免造成已经覆盖的印象。

**P3-4　“系统原生字体”选项写死为 Windows（F-08）**

下拉的“系统原生字体”选项在两种语言里都固定写成 Windows 的 Segoe UI 和微软雅黑。字体设计 §2.2 要求其他平台显示各自的原生字体名，代码的 `Platform` 也预留了 macOS 和 Linux。v1.0 只在 Windows 验收，影响限于文档与实现不一致。

- [中文](../locales/zh-CN.ftl#L741) 和[英文](../locales/en.ftl#L774) 的 `font-system-native` 都含 `Windows`。
- [字体设计 §2.2](font-design.md#L70) 写明“其他平台显示对应平台原生字体名称”。
- 建议在字体设计里注明 v1.0 的标签固定为 Windows，或把平台字体名作为参数传入这条文案。

**P3-5　设置页的 Esc 条件改动没有说明，且作用于全部控件（F-07）**

设置页关闭的判断从 `take_key` 改成先 `key_pressed` 再 `take_key`。字体下拉展开时按 Esc 只关闭下拉，这是正确行为；但条件对所有在设置页内认领 Esc 的控件生效，改动出自字体需求却没有注释，读者无法判断是否有意为之。

- [Esc 条件](../src/components/preferences.rs#L1064) 中 `key_pressed` 要求按键未被认领。弹层经 cpui `src/context/focus.rs:119–135` 的关闭器机制认领 Esc（`src/ui/popup.rs:291`、`670`），所以这个条件仍然必要。
- [现有用例](../src/app/tests.rs#L5679) 覆盖了下拉展开时按 Esc；其他控件认领 Esc 的情况没有专门用例，全量测试通过。检查止于源码与现有用例。
- 建议在条件旁加一句注释说明原因，并在提交说明里把它列为设置页的行为变化。

**P3-6　m7.md 的两处行锚点各差一行**

`requirements.md` 第 339 行新增字体设置行后，其后所有行的行号加一。`development-plan.md` 的行锚点已同步，`m7.md` 的两处没有。

- [验收操作和预期](m7.md#L7) 仍指向 `requirements.md#L378`，[“9. 首版验收清单”](requirements.md#L379) 现在在下一行。
- [需求第 8.3 节](m7.md#L81) 仍指向 `#L365`，[“8.3 可测量的性能目标”](requirements.md#L366) 现在在下一行。
- 检查止于这两处锚点与标题行。建议改为 `#L379` 和 `#L366`。

**P3-7　补丁文件的变更声明不完整**

Apache-2.0 4(b) 要求修改过的源文件带有说明已修改的显著声明。补丁只在新增字段处写了 `Posta patch`，回退链分支处和文件头都没有；`THIRD-PARTY-NOTICES.md` 有项目层面的说明，但单独打开该文件时看不到改动范围。

- [字段注释](../vendor/cpui-render/src/text/font.rs#L209) 是文件里唯一的声明，[第 425 行](../vendor/cpui-render/src/text/font.rs#L425) 的分支没有对应注释。
- [THIRD-PARTY-NOTICES](../THIRD-PARTY-NOTICES.md#L12) 说明了补丁用途并链接到该文件，`LICENSE` 和 `NOTICE` 原样保留。检查止于文件内容，不构成法律意见。
- 建议在 `font.rs` 文件头注明相对 cpui-render 0.3.0 的两处改动。

**对第一份评审的复核**

四项均已独立核实属实，并在当前工作区确认修复。

- P2-1 等宽回退：[isolate_mono](../src/fonts.rs#L131) 经本地补丁让等宽链不再追加界面字体。[source_glyphs_are_independent_of_the_ui_font](../src/fonts.rs#L267) 在评审期间补丁加入前失败于等宽断言，加入后通过。遗留问题见 P2-1、P3-1、P3-7。
- P2-2 移除邮箱：[reset_after_account_removal](../src/components/preferences.rs#L400) 保留选择器。回归测试见 P3-2。
- P2-3 缺少中文候选时的摘要：[active_summary](../src/fonts.rs#L136) 只列出命中的字体，为空时[显示“系统回退字体”](../src/components/font_picker.rs#L335)。[summary_only_names_fonts_found_on_this_machine](../src/fonts.rs#L251) 同样在修复前失败、修复后通过。
- P2-4 展开列表的长名称：[自定义下拉](../src/components/font_picker.rs#L192) 的[每一行](../src/components/font_picker.rs#L225) 在截断时提示全名，读屏名称保留原名。[ac30_long_font_options_show_their_full_names_before_selection](../src/app/tests.rs#L5596) 在换用自定义下拉前失败，之后通过；[ac30_keyboard_reaches_fonts_beyond_the_visible_rows](../src/app/tests.rs#L5561) 通过。

**验证记录**

- `git status --short`、`git diff --stat`、`git diff` 和新增文件全文用于核对范围。`git diff --check`、`cargo fmt --check` 和 `cargo clippy --locked --all-targets -- -D warnings` 均返回 0，Git 提示行尾转换。评审除新增本文件外没有改动工作区，测试程序由 `cargo test --locked` 重新编译。
- `cargo test --locked` 208 项通过、0 失败、33 项忽略，29.02 秒。`e55264d` 导出到仓库外的临时目录后运行同一命令，192 项通过、0 失败、31 项忽略，25.38 秒，测试耗时没有回归。
- 在仓库外用独立程序调用 `cpui_render::installed_fonts()`：本机 224 个家族，含 `Microsoft YaHei`、`Microsoft YaHei UI`、`Noto Sans SC`、`Cascadia Mono`、`Consolas`、`Segoe UI`、`SimSun-ExtB`，没有 Inter 和 JetBrains Mono。据此默认规则在本机解析为 `Segoe UI`、`Noto Sans SC`、`Microsoft YaHei UI`，原有界面中文字体能被精确命中。临时目录已删除。
- 对照已发布的 cpui 和 cpui-render 0.3.0 源码核对：`resolve_name` 先按文件名前缀匹配，`installed_fonts()` 扫描系统与用户字体目录，`register_closer` 认领 Esc，`index_at` 返回插入点的字节偏移，所以 `fitted_label` 的切片安全。`vendor/cpui-render` 与发布包用 `diff -ru` 比较，只有 `src/text/font.rs` 不同。
- 未列为问题的细节：`fitted_label` 的 60 和 80 两个宽度余量没有注释，文本方向写死为从左到右。
- 未实测：缺少中文或推荐字体的机器上的启动与渲染、冷启动 P95、安装包体积、`vendor/` 缺失时的构建。各条现象除文中注明先后失败和通过的三个用例外，均按源码推导。
