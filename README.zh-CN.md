<p align="center"><img src="assets/icon.png" alt="QuotaMochi 图标" width="64" height="64"></p>
<h1 align="center">QuotaMochi · 额度麻薯</h1>
<p align="center"><strong>一眼看清 AI 账号还剩多少额度、什么时候恢复。</strong><br>Windows 用超轻量原生悬浮窗与 72px 无框悬浮球常驻，macOS 与 Linux 提供原生桌面应用，全平台附带 AI Agent 额度调度 CLI（<code>aqd</code>）。</p>
<p align="center">
  <a href="https://github.com/lexingtonhibiki/quotamochi/releases/latest"><img alt="GitHub 最新版本" src="https://img.shields.io/github/v/release/lexingtonhibiki/quotamochi?style=flat-square"></a>
  <a href="LICENSE"><img alt="Apache 2.0 开源协议" src="https://img.shields.io/badge/license-Apache%202.0-326a8e?style=flat-square"></a>
  <a href="https://github.com/lexingtonhibiki/quotamochi/stargazers"><img alt="GitHub 星标" src="https://img.shields.io/github/stars/lexingtonhibiki/quotamochi?style=flat-square"></a>
</p>
<p align="center"><a href="#下载">下载</a> · <a href="#支持的数据源">支持的数据源</a> · <a href="#工具集成">工具集成</a> · <a href="#ai-agent-调度与自动化">AI Agent CLI</a> · <a href="#lean-4-形式化验证">形式化验证</a> · <a href="README.md">English</a></p>

<p align="center"><img src="assets/demo/afterglow-zh.gif" alt="深色窄窗悬浮组件上的扣血残影预览，展示实时额度下降、重置倒计时与底部紧凑积分池条。"></p>

**写代码时看余量，做计划时看趋势，写 Agent 时自动路由。** 把常用订阅和临期积分留在编辑器旁边，打开 C1 指挥台对比消耗走势，或让本地 AI Agent 通过 `aqd` 自主挑选可用账号。图中均为演示数据。

## 下载

| 系统 | v1.5.0 | 包含功能 |
| --- | --- | --- |
| Windows x86-64 | [安装包](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.5.0/QuotaMochi-1.5.0-windows-x86_64-setup.exe) · [便携版](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.5.0/QuotaMochi-1.5.0-windows-x86_64-portable.zip) | 10 语言 NSIS 安装器、`< 5 MiB` 原生悬浮窗与 `72px` 无框 SDF 悬浮球、系统托盘、WebView2 C1 指挥台、一键 SHA-256 自动更新与 [aqd](#ai-agent-调度与自动化) |
| macOS | [Apple Silicon](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.5.0/QuotaMochi-1.5.0-macos-arm64.tar.gz) · [Intel](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.5.0/QuotaMochi-1.5.0-macos-x86_64.tar.gz) | 原生 WKWebView 桌面应用（`QuotaMochi.app`）与 `aqd` 命令行工具 |
| Linux x86-64 | [压缩包](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.5.0/QuotaMochi-1.5.0-linux-x86_64.tar.gz) | 原生 WebKitGTK 桌面应用（`quotamochi`）、`aqd` CLI、`.desktop` 快捷方式与 `install.sh` |

[发布说明](https://github.com/lexingtonhibiki/quotamochi/releases/tag/v1.5.0) · [SHA-256 校验](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.5.0/SHA256SUMS.txt)

> 旧版终端看板（`ai-quota-tui`）已于 `v1.5.0` 退役，由跨平台原生桌面 GUI（macOS `QuotaMochi.app` / Linux `quotamochi`）与 `aqd quota query --format table` 全面替代。

### 快速上手

**Windows**

1. 运行 10 语言安装向导后，打开「账号 → 打开演示」即可免密钥体验；接入自己的账号时，选择「接入本机」或「添加账号」。
2. 在「主题」左侧实时预览中切换 **窄窗**、**展开**、**展开+月度** 或 **72px 无框悬浮球**，满意后点「应用并打开悬浮窗」。
3. 开启自动闪避时，在悬浮窗上按住 **左 Ctrl + 左 Alt** 即可临时操作，拖到屏幕边缘自动贴边收起（[贴边演示](assets/demo/edge-dock.gif)）；在「设置 → 更新」可一键 SHA-256 校验升级。[Windows 使用手册](docs/native-user-guide.md)

**macOS 与 Linux**

```sh
# macOS（Intel 机型请使用 x86_64 压缩包）
tar -xzf QuotaMochi-1.5.0-macos-arm64.tar.gz
open QuotaMochi.app
./aqd quota query --format table

# Linux x86-64（依赖 WebKitGTK 4.1 与 GTK 3）
tar -xzf QuotaMochi-1.5.0-linux-x86_64.tar.gz
./quotamochi
./aqd quota query --format table
```

## 主要特点

- **C1 非对称指挥台总览。** 顶部三区态势带（阻塞/最紧与当前首选双拼卡、消耗监测雷达、余光速览托盘）搭配下方可拖拽比例的独立双栏（彩色编码账本 + 自适应色度交互趋势图 + 统一积分池），配备定制毛玻璃右键菜单与右上角轻量提示条。
- **超轻量 Windows 原生悬浮窗与 72px 无框 SDF 悬浮球。** 纯原生 Rust + egui 绘制托盘、悬浮窗（常驻内存 `< 5 MiB`，平衡态弹簧物理实现近零静息 CPU，可用 [verify-native.ps1](scripts/verify-native.ps1) 复测）与逐像素透明 `72px` SDF 无框悬浮球——圆弧占比与中心百分比 1:1 严格一致，底部微点指示多账号状态。主控台与可选 OpenAI 网页同步按需启动独立 WebView2 宿主，关闭即退出。
- **左置预览主题工坊与 10 语言全球化。** 左侧固定实时预览，右侧提供 6 套均衡预设（**纸白**、**暖陶**、**石墨**、**暮紫**、**青焰**、**高对比**）与账号/分组独立短名编辑；全面支持 **10 种语言**（`zh-CN`、`zh-TW`、`en`、`ja`、`ko`、`ru`、`de`、`fr`、`es`、`pt-BR`），涵盖 10 语言 Windows 安装器与按语言惰性加载的零豆腐块字体映射。
- **统一订阅额度、余额与自定义积分池。** `5h`/`1w`/`1m` 窗口与内置/自定义积分池同屏呈现，支持通过 `aqd credits pool add` 接入任意积分池与 File/HTTP/CLI Harness 自动采集，保留到期批次与扣减说明，绝不虚构未观测余量。
- **AI Agent 统一额度调度接口（`aqd`）。** 锁无关只读命令 `aqd quota query` 联合判断 `5h`/`1w`/`1m` 可用性、按最早恢复排序并纳入临期积分池；应用内「设置 → AI Agent 接入」内置 10 语言一键复制调度提示词。
- **Lean 4 形式化验证与安全生命周期。** 核心可用性格、积分池守恒、调度器陈旧/退避、进程生命周期与悬停不变几何已在纯 Lean 4.16.0 中完成机器证明（`formal/` —— **65 项定理，0 `sorry`**）。Windows 卸载安全清理 `webview2/`、`openai-browser/`、`credit-browsers/` 与 `updates/`，完整保留系统浏览器与原有 CLI 登录。

![亮色主题下的双栏总览界面：左侧为带重置倒计时的额度账本，右侧为用量趋势图与统一的积分池及余额卡片](assets/demo/overview-zh.png)

<details>
<summary>展开查看主题、布局与消耗动效</summary>

![石墨深色主题下的主题工坊，提供 1:1 实时悬浮窗预览（含底部积分池条）与消耗动效调节](assets/demo/studio-zh.png)

</details>

## 支持的数据源

| 来源 | 可以查看 | 连接方式 |
| --- | --- | --- |
| Claude Code（Pro / Max） | 5 小时与周订阅额度窗口 | 运行 `aqd claude-code install` 接入官方 `statusLine` 推送（零 API 轮询，自动 `--forward` 保留原有状态栏） |
| ChatGPT / Codex（Plus · Pro · Team） | 共享 5 小时（Plus）、周（Plus/Pro）与月度窗口及备用 Credits | 复用官方 `codex` CLI 登录或独立 `CODEX_HOME` 配置（`>= 60s` 轮询底线） |
| Google AI · Antigravity（Pro / Ultra） | Gemini 与 Others 模型组及 AI Credits | 官方 `agy` CLI 只读查询（`agy usage --json`，`>= 300s` 轮询底线，`auth_expired` 自动退避恢复） |
| OpenCode Go | 5 小时、周与月额度，多账号独立展示 | 复用 OpenCode 凭据或使用 API 密钥 |
| OpenDesign | Coding Plan 的时间窗积分（百分比展示） | 浏览器授权或有用量权限的 Control Key |
| DeepSeek API | 按币种显示 API 余额 | DeepSeek API 密钥或环境变量 |
| Command Code | 订阅额度窗口与上游提供的积分余额 | Command Code Studio 密钥 |
| OpenAI API 赠金 | 官方赠金余额与到期批次（USD） | 隔离 WebView2 只读网页同步（无需 API 密钥）或手动记录 |
| WorkBuddy | 国际版（`workbuddy.ai`）/ 国内版（`workbuddy.cn`）套餐、签到与加量积分批次 | 官方控制台直达 + 引导式批次/余额记录，或 `aqd credits record` |
| Trae（国际版） | `trae.ai` 月度基础与赠送美元额度（USD Dollar Usage） | 官方控制台直达 + 引导式批次/余额记录，或 `aqd credits record` |
| Trae CN | `trae.cn` 会员、奖励与增购积分批次（积分） | 官方控制台直达 + 引导式批次/余额记录，或 `aqd credits record` |
| 自定义来源 / 自定义积分池 | 任意订阅窗口、余额或到期积分批次 | JSON 文件、HTTP 接口或本地程序（[QuotaSnapshot v1](contracts/quota-snapshot.v1.schema.json) / [CreditPoolSnapshot v1](contracts/credit-pool-snapshot.v1.schema.json)） |

实际窗口和重置时间取决于服务商返回的数据。WorkBuddy 与 Trae（国际版 / 国内版）当前采用官方控制台直达 + 引导式批次记录及 `aqd credits record`（不进行网页自动抓取）。[适配器与连接说明](docs/native-adapters.md) · [积分池与有效期模型](docs/credit-pools.md)

## 工具集成

- **Claude Code** 通过 `aqd claude-code install` 一键将官方 `5h` 与 `1w` 读数推送到 QuotaMochi。[配置与演示](integrations/claude-code/README.zh-CN.md)
- **OpenCode** 可用 `/quotamochi` 查看已保存的 Go 额度或获取接入指引。[安装插件](integrations/README.zh-CN.md#opencode)
- **Codex** 可让 `codex-quota` 技能连接本机登录并查看已保存额度。[安装插件](integrations/README.zh-CN.md#codex)

[Agent 路由与开发自己的集成](integrations/README.zh-CN.md#开发自己的集成)

## AI Agent 调度与自动化

`aqd` 是面向本地脚本与 AI 编程 Agent 的锁无关只读额度调度接口：支持查询 `5h`/`1w`/`1m` 联合可用性、按最早恢复时间路由账号、通过 File/HTTP/CLI Harness 接入自定义积分池、一键配置 Claude Code 钩子，以及修改显示顺序与悬浮窗短名。

```sh
./aqd quota query --windows 5h,1w --include-credits --sort reset --sort-window 1w --only-available --format json
./aqd quota query --windows 5h,1w,1m --format table
./aqd credits list --only-available --sort expiry --format table
./aqd credits pool add --id team-credits --name "团队积分池" --unit credit --scale 0 --file /abs/path/pool.json --json
./aqd claude-code install --json
./aqd display set-short-alias --item display:antigravity-local:gemini --short AG-G --json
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

### 可直接粘贴给 AI Agent 的调度提示词

可将下方提示词直接加入 `AGENTS.md`、`CLAUDE.md` 或 Agent 系统提示词（亦可在应用内 **设置 → AI Agent 接入** 中按全部 10 种语言一键复制）：

```text
在分配或切换 AI 编程模型/账号前，先运行只读命令：
aqd quota query --windows 5h,1w --include-credits --sort reset --sort-window 1w --only-available --format json

调度规则：
1. 仅选择所有窗口（含隐藏 1m 月度窗口）均满足 available: true 的目标，优先使用 recommended 字段建议的账号。
2. 在可用目标中，优先消耗即将重置（resetAt 最早）的订阅额度，减少额度浪费；重置时间相近时选择剩余比例更高者。
3. 检查 creditPools 中 urgency 为 soon 或 urgent 的临期积分池，在适用任务上优先消耗即将过期批次。
4. 严禁猜测或编造额度：若某账号数据过期、不可用或未返回，请如实说明并改选其他 available: true 的目标。
```

请在程序目录运行（macOS/Linux 用 `./aqd`，PowerShell 用 `.\aqd.exe`，加入 `PATH` 后可直接运行 `aqd`）。[CLI 示例](docs/native-user-guide.md#6-aqd-配置命令) · [显示协议](docs/native-display.md) · [布局与背景图](docs/native-layout.md)

## Lean 4 形式化验证

QuotaMochi 的核心领域与几何不变量已在纯 Lean 4.16.0（`formal/`，零 Mathlib）中完成机器验证，覆盖 5 个核心证明模块（`formal/QuotaMochi/AxiomAudit.lean` 审计通过 **65 / 65 项旗舰定理，0 `sorry`，0 自定义公理**）：

- **可用性与路由格（`QueryLattice.lean`，13 项定理）**：多窗口合取可用性、隐藏 `1m` 投影不变性、过重置保守策略、阻塞上确界零捏造与路由预序健全性。
- **积分池守恒（`CreditPools.lean`，14 项定理）**：整数最小单位精确往返编解码、`[effective, expiry)` 半开边界、D1..D61 签到滑窗与 31 批错峰重叠、跨过期点强制陈旧、跨单位草稿隔离及自定义/Harness 池安全。
- **快照与调度器（`SnapshotScheduler.lean`，15 项定理）**：快照合法性保持、±300s 时钟偏移与 TTL 终结性（含 `MAX_REVISION` 上界）、外部登录指数退避、静息零唤醒与纯元数据编辑无探测。
- **进程生命周期（`Lifecycle.lean`，9 项定理）**：静默读取零抢焦点、演示模式零副作用、代数防过期事件、更新取消回退与重解析点安全卸载时序。
- **悬浮窗与悬浮球几何（`WidgetGeometry.lean`，14 项定理）**：悬停网格严格不变性、积分池零空洞贴合、悬浮球 `0% ⇒ 0` 弧视觉语义统一与 60Hz 临界阻尼弹簧静息收敛。

可执行预言机 `lake exe qm-oracle` 生成确定性黄金向量 `formal/vectors/*.v1.json`，由 `cargo test -p quota-core --test formal_conformance --locked --offline` 离线校验 100% 行为一致。详见 [形式化验证架构与实施规划](docs/formal-architecture-plan.md)。

## 本地数据与更新

账号设置、规范化的额度快照、积分池记录及外观设置均严格保存在本机：

- **Windows**：`%LOCALAPPDATA%\AIQuotaDashboardNative`（粘贴密钥由凭据管理器保管；卸载时清理应用自建的 `webview2/`、`openai-browser/`、`credit-browsers/` 与 `updates/`，保留系统浏览器、原有 CLI 登录与个人文件）。
- **macOS**：`~/Library/Application Support/AIQuotaDashboardNative`
- **Linux**：`$XDG_DATA_HOME/AIQuotaDashboardNative`（默认 `~/.local/share/AIQuotaDashboardNative`）
- **独立配置档**：各平台均可通过 `AI_QUOTA_PROFILE_DIR=<绝对路径>` 指定。

通过环境变量接入时仅记录变量名。Windows 主窗口按需启动隔离 WebView2（缺少 Runtime 时弹出 10 语言引导提示），托盘、悬浮窗与 72px 悬浮球始终纯原生独立运行；macOS 使用 WKWebView，Linux 使用 WebKitGTK。Windows 下可在「设置 → 更新」检查 GitHub 正式版并一键 SHA-256 校验更新。

如果它对你有帮助，欢迎到 [GitHub 点个 Star](https://github.com/lexingtonhibiki/quotamochi)，让更多人找到它。问题和建议可提交到 [Issues](https://github.com/lexingtonhibiki/quotamochi/issues)。

[从源码构建](README.md#build-from-source) · [Apache-2.0 开源协议](LICENSE) · [第三方许可](THIRD-PARTY-NOTICES.txt)
