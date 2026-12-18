# Posta 工作区评审 · 2026-12-18

评审覆盖相对 HEAD 的 24 个已跟踪文件和新增的 `src/components/logo.rs`。暂存区为空。发现 4 项 P2，建议先修正向导的地址处理和全量测试的写入行为。以下触发步骤来自源码推演，实际执行的检查列在文末。

**P2-1　配置页重新输入同一域名会清空密码**

以用户名 `mail` 和域名 `qq.com` 进入预设页，填入授权码，全选域名并一次粘贴 `@QQ.COM.`。欢迎页会把这段输入处理成 `qq.com`，配置页却生成 `mail@@QQ.COM.`。预设匹配返回空主机，向导清空刚输入的密码，并禁用“测试连接”。手动配置的自动登录名也会沿用错误的拼接结果。

[欢迎页提交](../src/components/wizard.rs#L472)调用 [normalize_domain](../src/components/wizard.rs#L298)。[配置页地址修改](../src/components/wizard.rs#L611)经 [compose_address](../src/components/wizard.rs#L313) 和 [address_changed](../src/components/wizard.rs#L616) 到 [MailPreset::for_email](../src/account.rs#L429)，按第一个 `@` 后面的内容匹配。[密码重置](../src/components/wizard.rs#L631)和[按钮禁用](../src/components/wizard.rs#L1165)均发生在发起网络连接之前，评审止于这两个分支。

建议两页用同一规则从输入值计算邮箱地址，再据此匹配主机和更新自动登录名。复测时验证上述等价输入保留凭据，改成 `icloud.com` 仍清空凭据。现有[自定义域名测试](../src/app/tests.rs#L2243)只在欢迎页输入带前缀和尾点的域名。

**P2-2　粘贴完整邮箱后，“继续”和手动入口得到不同结果**

旧版欢迎页可直接粘贴完整邮箱。现在把 `mail@qq.com` 粘贴到用户名框、域名留空，点击“继续”或回车会报错。此时点“IMAP / POP3”却能用同一输入预填 QQ 收发服务器，界面仍把完整邮箱显示在用户名框内。再从菜单选 `qq.com` 会多拼一个域名。

[欢迎页输入](../src/components/wizard.rs#L506)直接写入用户名。[两种提交入口](../src/components/wizard.rs#L1132)进入 [welcome_continue](../src/components/wizard.rs#L472)，普通入口在域名为空时返回，手动入口经 [compose_address](../src/components/wizard.rs#L318) 把用户名原样交给 [configure](../src/components/wizard.rs#L529)。评审止于 [Account::preset](../src/account.rs#L635) 调用的[预设表](../src/account.rs#L429)。

建议用户名框收到合法完整地址时复用 [split_email](../src/components/wizard.rs#L306) 回填两个框。保留手动入口允许空表单的行为。复测粘贴后回车、点击继续、选择域名和进入手动配置，检查两个框、实际邮箱及登录名一致。

**P2-3　全量回归会覆盖受版本控制的图标**

项目的全量测试命令使用 `--include-ignored`，会连同资源生成器一起执行。即使图标一致性测试已经报告差异，后续生成器仍会打开并截断 `assets/logo.png`，覆盖人工修改，下一次重编译还可能掩盖原来的差异。入口见 [AGENTS.md](../AGENTS.md#L25)、[中文 README](../README.md#L320) 和[英文 README](../README.en.md#L322)。

测试程序的 `--list --include-ignored regenerate_logo_png` 已列出该用例。[生成器](../src/components/logo.rs#L227)调用 [render_logo](../src/components/logo.rs#L104)，随后通过 [File::create](../src/components/logo.rs#L229) 和 PNG 编码器写入源码目录。评审止于文件写入调用。建议将生成器移到需显式调用的独立入口，保留[一致性断言](../src/components/logo.rs#L186)。复测时确认全量测试不会改写原文件，资源过期仍能稳定报错。

**P2-4　输入框的浅色光晕同时削弱了按钮和阅读器的键盘焦点**

[Palette::theme](../src/components/mod.rs#L142) 将全局 `Theme.ring` 透明度改为浅色 28%、深色 42%。[搜索框](../src/app/view.rs#L476)有额外的实色边框，但[阅读器收件人摘要](../src/components/reader.rs#L673)依靠外层焦点环提示 Enter 后的焦点位置。普通按钮也沿用同一颜色。按主题色与纯白背景进行常规 sRGB 分量混合估算，浅色焦点环从 `#005fc5` 变为约 `#b8d2ef`，与背景的对比度从约 6.1∶1 降至 1.6∶1。该值为计算值，实际像素受渲染影响。

评审期间更新的[焦点验收用例](../src/app/tests/acceptance.rs#L612)把预期像素从 `#005fc5` 改为 `#b8d2ef`，与上述估算一致。该断言检查指定颜色是否出现，未衡量它与背景的对比度。

[应用主题](../src/app/mod.rs#L57)传入 CPUI 0.3.0，按钮在 `src/ui/button.rs:432` 调用 `Style::focus_ring`，该方法在 `src/style.rs:2107` 将主题透明度再乘焦点动画进度。评审止于该样式与阅读器显式描边，Windows 高对比度使用[独立高亮色](../src/components/mod.rs#L97)。建议将半透明光晕限定在有实色焦点边框的输入区域，复测浅色和深色下 Tab 遍历按钮、Enter 进入阅读器后的焦点可见性。参见[无障碍需求](requirements.md#L86)。

**验证和范围**

- `git status --short`、`git diff HEAD --stat`、`git diff HEAD` 与新增文件全文用于核对范围。`git diff --check`、`git diff --cached --check`、`cargo fmt --check` 均返回 0。Git 提示行尾转换。
- 复用现有 Debug 测试程序，首批 18 项通过，205 项被筛掉。覆盖向导、图标资源一致性、高 DPI 对称性、语言切换和文案、队列及整理摘要。首批命令如下。

```powershell
.\target\debug\deps\posta-90493f3e74a8de48.exe --include-ignored --test-threads=1 --skip regenerate_logo_png components::logo::tests i18n:: app::tests::welcome_ app::tests::manual_setup_accepts_tencent_exmail_servers app::tests::wizard_rematches_servers_on_the_preset_page app::tests::wizard_tracks_the_new_address_only_for_automatic_logins components::organizer::tests::summary_names components::queue::tests::reason_keeps app::tests::ac29_wizard_and_settings_apply_only_the_selected_field
```

补测 `.\target\debug\deps\posta-90493f3e74a8de48.exe enter_focuses_the_reader_and_escape_returns_to_the_selected_row --test-threads=1`，Windows 启动测试程序时报告文件或目录损坏且无法读取，重试后仍未取得该项测试结果。

发布链静态核对至 [Release 工作流](../.github/workflows/release.yml#L102)、[MSBuild 打包和校验](../packaging/build.proj#L15)、[dist 配置](../Cargo.toml)及[安装器资源读取](../packaging/Setup.cs#L235)。本次仅写评审报告，未重新编译或执行 Release 全量测试、安装打包和原生窗口实测。现有测试程序与当前源码的一致性未经重建确认。
