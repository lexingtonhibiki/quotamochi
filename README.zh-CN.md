<p align="center"><img src="assets/icon.png" alt="QuotaMochi 图标" width="64" height="64"></p>
<h1 align="center">QuotaMochi · 额度麻薯</h1>
<p align="center"><strong>一眼看清 AI 账号还剩多少额度、什么时候恢复。</strong><br>Windows 用悬浮窗常驻，Windows 和 Linux 都能在终端查看。</p>
<p align="center">
  <a href="https://github.com/lexingtonhibiki/quotamochi/releases/latest"><img alt="GitHub 最新版本" src="https://img.shields.io/github/v/release/lexingtonhibiki/quotamochi?style=flat-square"></a>
  <a href="LICENSE"><img alt="Apache 2.0 开源协议" src="https://img.shields.io/badge/license-Apache%202.0-326a8e?style=flat-square"></a>
  <a href="https://github.com/lexingtonhibiki/quotamochi/stargazers"><img alt="GitHub 星标" src="https://img.shields.io/github/stars/lexingtonhibiki/quotamochi?style=flat-square"></a>
</p>
<p align="center"><a href="#下载">下载</a> · <a href="#支持的数据源">支持的数据源</a> · <a href="#工具集成">工具集成</a> · <a href="#自定义来源与自动化">自动化</a> · <a href="README.md">English</a></p>

<p align="center"><img src="assets/demo/afterglow-zh.gif" alt="深色窄窗悬浮组件上的扣血残影预览，展示实时额度下降、重置倒计时与底部紧凑积分池条。"></p>

**写代码时看余量，做计划时看趋势。** 把常用账号留在编辑器旁边，想知道哪一组消耗得快，就打开总览对比。图中均为演示数据。

## 下载

| 系统 | v1.4.0 | 包含功能 |
| --- | --- | --- |
| Windows x86-64 | [安装包](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.4.0/QuotaMochi-1.4.0-windows-x86_64-setup.exe) | 桌面总览、悬浮窗、托盘、终端看板和 [aqd](#自定义来源与自动化) |
| Linux x86-64 | [压缩包](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.4.0/QuotaMochi-1.4.0-linux-x86_64.tar.gz) | 终端看板和 aqd，已在 Ubuntu 22.04（glibc 2.35）验证 |

[发布说明](https://github.com/lexingtonhibiki/quotamochi/releases/tag/v1.4.0) · [SHA-256 校验](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.4.0/SHA256SUMS.txt)

### 快速上手

**Windows**

1. 打开「账号 → 打开演示」，无需密钥即可试用。接入自己的账号时，选择「接入本机」或「添加账号」。
2. 在「主题」里试选窄窗、展开、展开加月度或悬浮球。选「扣血残影」查看刚扣掉的部分，再点「应用并打开悬浮窗」。
3. 开启自动闪避时，把鼠标移到悬浮窗上并按住 **左 Ctrl + 左 Alt** 即可操作。拖到屏幕任一边缘可收起，点击把手重新展开。[贴边演示](assets/demo/edge-dock.gif)

安装器支持简体中文、繁体中文和英文。应用语言可在「设置」里切换。升级沿用现有安装目录与本地配置。[Windows 使用手册](docs/native-user-guide.md)

**Linux**　解压后先看演示，也可以检查能复用的连接。

```sh
tar -xzf QuotaMochi-1.4.0-linux-x86_64.tar.gz
cd QuotaMochi-1.4.0-linux-x86_64
./ai-quota-tui --demo --once
./aqd source discover --json
```

运行 `./ai-quota-tui` 打开交互式终端看板。运行 `./aqd --help` 可查看账号连接选项。

## 主要特点

- **悬浮窗视觉与性能重构。** 纯原生 Rust + egui 绘制托盘与悬浮窗，Windows 安装包约 3.5 MB，常驻悬浮窗仅占低个位数 MB 内存、静息 CPU 接近零（可用 [verify-native.ps1](scripts/verify-native.ps1) 复测）。支持缩放、透明度、置顶、贴边收起与点击穿透；打开主看板或可选的 OpenAI 网页同步时才按需启动隔离 WebView2 宿主，关闭即退出。
- **统一订阅额度与积分池批次账本。** 5h、1w、1m 窗口对齐展示并附紧凑倒计时，同时在总览、悬浮窗和 CLI 中统一追踪积分池余额、最近到期日与扣减顺序，不虚构未观测余量。排序在悬浮窗、总览与终端看板之间共享。
- **轻量 CLI 额度调度接口（`aqd`）。** `aqd quota query` 支持联合可用性筛选、按最早恢复排序并纳入积分池，`aqd credits` 支持查看与记录积分批次，提供稳定 JSON 与终端表格输出。
- **趋势对比、消耗反馈与断连自恢复。** 点击行查看历史走势与虚线预测，自选扣血残影、流星、余烬或像素动效；Antigravity 等外部 CLI 登录出现 `auth_expired` 后会按退避间隔自动重试，重新登录后自动恢复采集。
- **安全卸载清理。** Windows 卸载时会清理应用自建的 `webview2/`、`openai-browser/` 与 `credit-browsers/` 目录及本地缓存，不触碰系统浏览器、原有 CLI 登录和个人文件。

![亮色主题下的双栏总览界面：左侧为带重置倒计时的额度账本，右侧为用量趋势图与统一的积分池及余额卡片](assets/demo/overview-zh.png)

<details>
<summary>展开查看主题、布局与消耗动效</summary>

![石墨深色主题下的主题工坊，提供 1:1 实时悬浮窗预览（含底部积分池条）与消耗动效调节](assets/demo/studio-zh.png)

</details>

## 支持的数据源

| 来源 | 可以查看 | 连接方式 |
| --- | --- | --- |
| OpenCode Go | 5 小时、周与月额度，多账号独立展示 | 复用 OpenCode 凭据或使用 API 密钥 |
| Codex | 账号返回的限额窗口和备用 Credits | 复用 Codex CLI 登录或使用单独的 `CODEX_HOME` |
| OpenDesign | Coding Plan 的时间窗积分，以百分比展示 | 浏览器授权或使用有用量权限的 Control Key |
| Antigravity | Gemini 和 Others 模型组，可分别显示和排序 | 已登录的 Antigravity CLI |
| DeepSeek API | 按币种显示 API 余额 | DeepSeek API 密钥 |
| Command Code | 订阅额度窗口和上游提供的积分余额 | Command Code Studio 密钥 |
| OpenAI API 赠金 | 官方赠金余额与到期批次（USD） | 隔离 WebView2 只读网页同步（无需 API 密钥）或手动记录 |
| WorkBuddy | 国际版（`workbuddy.ai`）/ 国内版（`workbuddy.cn`）套餐、签到与加量积分批次 | 官方控制台直达 + 引导式批次/余额记录，或 `aqd credits record` |
| Trae（国际版） | `trae.ai` 月度基础与赠送美元额度（USD Dollar Usage） | 官方控制台直达 + 引导式批次/余额记录，或 `aqd credits record` |
| Trae CN | `trae.cn` 会员、奖励与增购积分批次（积分） | 官方控制台直达 + 引导式批次/余额记录，或 `aqd credits record` |
| 自定义来源 | 由你的工具提供额度窗口或余额 | JSON 文件、HTTP 接口或本地可执行程序 |

实际窗口和重置时间取决于服务商返回的数据。[适配器与连接说明](docs/native-adapters.md) · [积分池与有效期模型](docs/credit-pools.md)

## 工具集成

- **Claude Code** 将 5h 和 1w 的额度同步到 QuotaMochi。[配置与演示](integrations/claude-code/README.zh-CN.md)
- **OpenCode** 可以用 `/quotamochi` 查看已保存的 Go 额度或获取接入指引。[安装插件](integrations/README.zh-CN.md#opencode)
- **Codex** 可以让 `codex-quota` 技能连接本机登录并查看已保存额度。[安装插件](integrations/README.zh-CN.md#codex)

[开发自己的集成](integrations/README.zh-CN.md#开发自己的集成)

## 自定义来源与自动化

`aqd` 可作为本地脚本与 AI Agent 的轻量额度调度接口，支持查询 `5h`/`1w`/`1m` 多窗口联合可用性、按最早恢复时间路由账号、查看与记录积分池、管理账号及显示顺序，提供稳定 JSON 与终端表格输出。自定义来源通过文件、HTTP 或命令提供 [QuotaSnapshot v1](contracts/quota-snapshot.v1.schema.json)，应用在添加前验证第一份读取结果。

```sh
./aqd quota query --only-available --sort reset --sort-window 1w --json
./aqd quota query --windows 5h,1w,1m --format table
./aqd quota query --include-credits --json
./aqd credits list --format table
./aqd credits record --pool trae-cn-credits --remaining 2450 --total 4000 --json
```

`./aqd quota query --format table` 示例输出（合成演示数据）：

```text
TARGET                    STATE           5H   1W  NEXT RESET / UNBLOCK  AGE
------------------------  -------------  ---  ---  --------------------  ---
codex-local               ok             72%  64%  5h 1h40m              18s
opendesign-local          ok             22%  58%  5h 2h55m              18s
antigravity-local:gemini  ok             85%    -  5h 4h10m              24s
opencode-go               exhausted(5h)   0%  45%  unblock 5h 38m        18s

Summary: 3/4 available (0 stale) | Recommended: codex-local
```

如需接入自定义来源或调整展示顺序，可使用 `./aqd source templates --json`、`./aqd harness template ...` 与 `./aqd display order --json`。请在程序目录运行（Linux 用 `./aqd`，PowerShell 用 `.\aqd.exe`，加入 `PATH` 后可直接运行 `aqd`）。[CLI 示例](docs/native-user-guide.md#6-aqd-配置命令) · [显示协议](docs/native-display.md) · [布局与背景图](docs/native-layout.md)

## 本地数据与更新

账号设置、规范化的额度快照、积分池记录及外观设置均保存在本机。Windows 上粘贴的密钥由凭据管理器保管，通过环境变量接入时只保存变量名，额度采集只连接你配置的数据源。Windows 卸载时会清理应用自建的 `webview2/`、`openai-browser/`、`credit-browsers/` 目录及应用配置缓存，同时保留系统浏览器、原有 CLI 登录和个人文件。开启版本检查后，应用读取 GitHub 的公开发行版本，可按需打开发布页。

Windows 主窗口与可选的 OpenAI 赠金只读同步按需启动隔离 WebView2，无法启动主窗口时会回退到原生界面；托盘和悬浮窗始终以纯原生独立运行。

如果它对你有帮助，欢迎到 [GitHub 点个 Star](https://github.com/lexingtonhibiki/quotamochi)，让更多人找到它。问题和建议可提交到 [Issues](https://github.com/lexingtonhibiki/quotamochi/issues)。

[从源码构建](README.md#build-from-source) · [Apache-2.0 开源协议](LICENSE) · [第三方许可](THIRD-PARTY-NOTICES.txt)
