# QuotaMochi 使用说明

Windows 桌面产品：常驻系统托盘与悬浮窗由纯原生 Rust + egui + 纯 CPU GDI 光栅化 + Win32 原生托盘/窗口 API 构建（无常驻 Chromium 进程），本地配置与快照存储于 SQLite WAL 与 JSON；主看板窗口及可选的 OpenAI API 赠金只读网页同步按需启动隔离的 WebView2 宿主进程，关闭或返回悬浮窗即退出（WebView2 不可用时主窗口自动回退至原生界面）。

## 1. 安装与启动

### 方式 A：运行安装程序
运行 Windows 安装包。向导提供简体中文、繁体中文和英语，首次安装可选择目录，默认是 `%LOCALAPPDATA%\Programs\QuotaMochi`。原地升级沿用现有目录并保留本机配置。当前源码版可在「设置 → 应用设置 → 语言」切换简体中文和英文。 [发行版下载](https://github.com/lexingtonhibiki/quotamochi/releases/latest)

- **QuotaMochi**：打开详细看板（`--dashboard`）
- **QuotaMochi (悬浮窗)**：打开紧凑悬浮组件（`--widget`）
- **QuotaMochi TUI**：可选独立命令行终端看板（`ai-quota-tui.exe`）
- **`aqd.exe`** 随桌面程序安装，可在 PowerShell 配置账号和额度账本。
- 可勾选「创建桌面快捷方式」与「开机自启动（`--tray` 托盘驻留）」。

在 Windows「已安装的应用」中卸载时，确认页会说明将清理本应用的配置、额度缓存、积分池记录、应用凭据、快捷方式、启动项，以及应用自建的 `webview2/`、`openai-browser/` 和 `credit-browsers/` 目录（校验拒绝符号链接/重解析点）。用自定义配置目录时，清理当前目录里的应用文件、上述应用自建目录及其凭据引用。系统浏览器、服务商原有 CLI 登录和个人文件均保留。

### 方式 B：便携绿色运行
直接双击 `ai-quota-native.exe`，或通过命令行参数控制已运行的单实例：
- `ai-quota-native.exe --tray` 仅驻留系统托盘。
- `ai-quota-native.exe --dashboard`：切换到详细看板视图
- `ai-quota-native.exe --widget`：切换到悬浮组件视图
- `ai-quota-native.exe --theme`：打开可视化主题设置
- `ai-quota-native.exe --accounts`：打开账号与数据源管理
- `ai-quota-native.exe --connect-local --dashboard`：发现本机账号并切换到已配置来源
- `ai-quota-native.exe --connect-antigravity --dashboard`：接入当前 Windows 用户在 Antigravity CLI 登录的账号
- `ai-quota-native.exe --demo --dashboard`：进入独立演示场景。`--configured --dashboard` 返回已配置账号
- `ai-quota-native.exe --widget-settings` 打开外观与设置并预演三档消耗动效。
- `ai-quota-native.exe --rotate-theme` 从所选主题中随机换一套。
- `ai-quota-native.exe --motion reduced` 使用静态额度反馈并关闭换色动效，也可指定 `system` 或 `full`。
- `ai-quota-native.exe --language en`：将界面切到英文。使用 `zh-CN` 切回简体中文
- `ai-quota-native.exe --export-effects <路径>` 或 `--import-effects <路径>`：导出或应用特效预设
- `ai-quota-native.exe --import-layout <路径>`：导入组件布局并立即应用
- `ai-quota-native.exe --widget --auto-dodge`：以自动闪避模式显示悬浮窗
- `ai-quota-native.exe --lock-click-through`：打开纯显示悬浮窗并关闭按键唤醒
- `ai-quota-native.exe --disable-click-through`：命令行一键解除悬浮窗点击穿透
- `ai-quota-native.exe --quit`：安全退出常驻进程

账号、主题和额度快照默认保存在 `%LOCALAPPDATA%\AIQuotaDashboardNative\quota.db`，组件布局保存在同目录的 `native-layout.json`，积分池配置与批次记录保存在 `credit-pools.json`。设置环境变量 `AI_QUOTA_PROFILE_DIR=<绝对路径>` 可使用独立配置目录。

账号页会标明独立配置档。日常配置可以从开始菜单打开 QuotaMochi。外观预演使用独立的示例额度，版本检查使用独立的设置文件。

## 2. 首次启动与双视图协同

1. 首次使用默认配置时，应用会尝试发现 OpenCode Go 保存的账号和环境变量、OpenDesign 的 Vela 登录、DeepSeek 环境变量及当前用户的 Codex CLI 登录。有可用连接时自动创建相应账号并采集用量。没有可用连接时，总览提供账号设置入口。用 `AI_QUOTA_PROFILE_DIR` 选择独立目录时，可显式点击「接入本机」。
2. 总览把每个账号、模型额度组或独立余额列为一项。5h、1w、1m 各用固定列，缺少的窗口显示短横线。OpenDesign 等按时间窗口重置的积分显示百分比，余额保留原币种或单位。Codex 备用 Credits 默认收起，可在总览勾选。紧迫阈值默认 10%，可在「外观与设置」调节，余额保持中性色。
3. 点击顶部 **「打开悬浮窗」** 打开紧凑账本。点击悬浮窗的 **「…」** 直达主窗口里的「外观与设置」，再点 **「回到悬浮窗」** 恢复原位置和尺寸。双击额度行刷新该账号，同一账号的连续手动刷新有 5 秒冷却，并遵守服务端重试时间。
   - **把悬停操作栏的左侧空白区域拖到工作区边缘并松手**。普通模式下可左右收成竖向把手，或沿上下边缘收成横向把手。点击把手或从托盘打开可恢复原来的尺寸。穿透模式临时唤醒期间拖动时，窗口只吸附到边缘。在「设置」可调整贴边收起和边缘吸附。
   - **拖拽右下角**：调整悬浮窗大小。窗口记住尺寸，可纵向滚动查看更多账号。
   - 在 **「外观与设置 → 设置」** 可逐项选择要常驻的额度、调整透明度和切换重置时间。右键悬浮窗可切换主题、缩放、置顶和燃烧特效。同账号的模型组在悬浮窗、总览和主题预览中使用同一标记颜色。
   - 如所选显示项有月额度，悬停时可点右边缘的 **`›` / `‹`** 展开或收起。贴近工作区右边界时，月度列向左展开。只有周额度时，悬浮窗收为一列。总览的列布局独立。
   - **按住任意额度行拖动**时，其他行实时让位。松手即保存，按 Esc 取消。悬浮窗、总览与 TUI 共用同一顺序。
   - **重置倒计时**使用 `2h17m`、`4d22h` 或 `12m` 等简写。来源缺少重置时刻时显示「未知」。若按最近采样速度预计会在重置前用完，槽内显示黄刻线，悬停可看预计时间。
   - **自动闪避**在新配置中默认开启，会将鼠标操作交给下方应用。鼠标经过时淡化，移开后恢复设定亮度。首次打开悬浮窗可选择「不再显示」来记住指引偏好，也可在「外观与设置 → 设置」重新查看操作指引。
   - **悬停显形**平时约 10% 不透明，鼠标移入后完全显示。点击会传给下方应用。要点悬浮窗控件，可用按键临时唤醒或从托盘解除穿透。
   - **临时操作**需要打开按键唤醒。鼠标在窗内时按住左 Ctrl + 左 Alt，看到高亮边框后即可松键。窗口会保持可用，至鼠标移开且操作结束。
   - **游戏或工作时只看数字**，从 Windows 托盘选择 **「悬浮窗纯显示 · 禁止按键唤醒」**。纯显示保持原亮度，跳过所有鼠标和键位轮询。模式会记住。从托盘选择 **「解除点击穿透」** 即可恢复。窗口化或无边框游戏可按系统窗口层级显示，独占全屏取决于游戏的显示方式。
   - **关闭 (`×`)**将窗口收回托盘。退出程序使用托盘菜单的「退出 QuotaMochi」。

## 3. 外观、动效与主题轮换

应用首次打开时使用「纸白」。升级时读取已保存的自定义配色。在 **「外观与设置 → 外观」** 悬停主题缩略卡可预览，单击即应用。选择推荐色或输入 `#RRGGBB` 调整配色，自定义色会保存在对应主题里。手动编辑时，强调色需要与底色保持 4.5:1 的对比度。
- 预览可查看账本、悬浮窗和常见连接状态。主题、密度、数值优先级、倒计时和紧迫阈值通过校验后即时保存。
- 斜纹是同一额度窗口相邻两次有效采样间的新增消耗。斜纹长度表示新增量，单击总览行可查看采样间隔和百分点。采样超时或刷新失败时显示上次留存的数值和采样时间。
- 实时预演依次播放三档消耗效果，也可单独播放一档或拖动刻度试用指定速度。强度控制火花的亮度、数量和飞溅范围。拉到 150% 会立即播放爆燃预览，悬浮窗在该档位允许电火花飞出边缘。灵敏度改变点燃门槛，可以用实时刻度试不同消耗速度。
- 在 **「外观与设置 → 设置」** 可调整额度采样周期，范围 10–60 秒，默认 60 秒。消耗达标后燃烧一个采样周期，重置时提前结束。下一次仍达标就续播，降到门槛以下或刷新失败则停止。服务商限流时请求会延后。
- 「轮换」默认每三天换一套，可以勾选主题、修改间隔或立即换一套。手选主题后重新计时。「设置 → 动效偏好」可减少动效，默认跟随 Windows 设置。
- 在「额度颜色与阈值」可设定充足、留意、紧迫三种颜色。留意默认 ≤30%，紧迫默认 ≤10%。计时积分和订阅额度按剩余比例配色，独立余额保留原样式。
- 在「自定义特效与预设」可改粒子样式、强度、灵敏度、数量、残影时间、喷射距离、重力和热力颜色。导出 JSON 后即可分享，导入会实时应用。文件上限为 8 KiB。 [特效预设格式](effect-preset.schema.json)
- 主题的导入和导出使用 `Theme v1` JSON。组件顺序、悬浮窗和 PNG 背景使用 [布局接口](native-layout.md)，可在「外观与设置」导入。

## 4. 账号与连接

在 **「账号与连接」** 查看连接结果。已经在电脑上登录的平台，可以先用 **「接入本机」**，也可以点 **「添加账号」** 选择平台。手动添加时，账号昵称选填，添加后可随时点「测试连接」。点「查看演示」可进入独立场景。返回总览顶部的「退出」按钮可回到自己的账号。

- **OpenCode Go** 可复用本机的 Go 登录。添加另一个账号时，在 Console 的 **Account → Personal API keys** 创建密钥，选择订阅了 Go 的工作区。回到 QuotaMochi 粘贴密钥、填写昵称并点「测试并连接」。 [OpenCode 个人密钥说明](https://opencode.ai/docs/console/api/#personal-api-keys)
- **DeepSeek API** 可粘贴开放平台 API 密钥，或复用本机的 `DEEPSEEK_API_KEY`、`DeepSeekAPIKey`、`DeepSeekAPI` 环境变量。测试通过后保存凭据引用。 [DeepSeek 密钥页](https://platform.deepseek.com/api_keys)
- **Command Code** 在 Studio 的 **API keys** 创建密钥，也可复用 `COMMAND_CODE_API_KEY`。订阅时间窗口和按量 Credits 以独立条目展示。 [Command Code 密钥说明](https://commandcode.ai/docs/studio#api-keys)
- **Codex** 选择「使用本机登录」即可复用已登录的 CLI。首次使用可打开登录窗口。已有单独的 `CODEX_HOME` 时，可选择该目录里的 `auth.json`，应用只记录目录。CLI 放在自定义位置时可浏览选择可执行文件。
- **OpenDesign** 点「在浏览器授权并连接」，登录后选择要追踪的工作区并批准。网页要求验证码时，从 QuotaMochi 复制。应用会自动验证额度并保存连接。已有的额度授权可从「其他连接方式」粘贴或复用本机 Vela 授权。 [OpenDesign 用量说明](https://open-design.ai/help/billing/)
- **Antigravity** 在「账号」点「接入本机」，或选择「添加账号 → Antigravity」测试。程序通过官方 CLI 的 `agy usage --json` 只读查询。已在 App 登录时先测试，只有 CLI 提示未登录才需打开浏览器授权。无需复制 Cookie 或令牌。请安装 1.5.22 或更高版本，非标准位置可在高级设置中指定 `agy.exe`。若出现登录失效（`auth_expired`），调度器会按退避间隔（1m → 2m → 4m → 8m → 15m）自动重试，重新登录后即可自动恢复，也可随时手动刷新。Gemini 和 Others 可独立显示。[官方用量说明](https://antigravity.google/docs/cli/commands/usage/)

### 积分池与赠金（Credit Pools）

在总览右侧的 **「积分池与余额」** 或 **「账号 → 连接账号 → 积分池与赠金」** 中管理内置积分池。所有积分池仅做只读展示或用户记录，不代为签到、领取或扣费；可展开查看到期批次与扣减顺序、切换是否在悬浮窗显示，并可配合 `aqd credits` CLI 使用。[积分池与有效期模型](credit-pools.md)

- **OpenAI API 赠金（`openai-credits`，USD）**：支持 **隔离浏览器只读同步** 与 **手动记录**。点「登录并同步」会打开应用专用的隔离 WebView2 窗口（会话保存在配置目录下的 `openai-browser/`，与系统浏览器隔离）；登录 OpenAI Platform 并确认目标组织后，每 15 分钟只读同步一次赠金总额与到期批次，无需 API 密钥。可随时点「暂停自动同步 / 恢复自动同步」保留本地读数，或点「断开并清除会话」停止同步并清理该专用会话与缓存。
- **WorkBuddy（国际版 `workbuddy-ai` / 国内版 `workbuddy-cn`，积分）**：可在卡片顶部切换国际版（`workbuddy.ai`）与国内版（`workbuddy.cn`），点「打开官方积分页 ↗」核对余额与到期日后，通过引导表单记录套餐、每日签到或加量包批次（或使用 `aqd credits record`）。当前采用官方控制台直达 + 引导记录，不进行网页自动抓取。
- **Trae 国际版（`trae-ai-credits`，USD）与 Trae CN（`trae-cn-credits`，积分）**：同一区域切换器支持国际版（`trae.ai`，美元额度 Dollar Usage，扣减顺序：基础美元额度 → 赠送美元额度 → 即用即付每 $3 结算）与国内版（`trae.cn`，整数积分，含会员/奖励/增购批次），跨单位切换区域时自动隔离草稿以防数值混用。二者均提供官方控制台直达 + 引导式批次记录及 `aqd credits record`，当前不进行网页自动抓取。

### 外部用量来源（Harness）

在 **「添加账号 → 自定义来源 → 从 Agent 导入」** 复制指令给 Agent，将返回的 JSON 粘贴回输入框或打开配置文件。预览并核对后点「测试并连接」。如选择本地命令，测试会运行预览中列出的程序和参数。文件、HTTP 接口和本地命令均使用 QuotaSnapshot v1 用量格式。 [外部用量格式](native-adapters.md#harness)

> 应用通过已有登录、环境变量或 Windows 凭据管理器读取凭据。SQLite 保存凭据引用和规范化额度快照，审计日志只保存脱敏事件。

## 5. 可选独立终端版 (`ai-quota-tui.exe`)

共享同一份 `quota.db` 配置与缓存：
- `ai-quota-tui.exe --once`：非交互打印当前全部账号快照（适合脚本或 CI 校验）。
- `ai-quota-tui.exe --demo --once`：在独立的终端演示中打印示例快照。
- `ai-quota-tui.exe --refresh --once`：先执行一轮刷新再打印。
- `ai-quota-tui.exe`：进入交互式 Ratatui 终端界面（`↑/↓` 选择账号、`r` 刷新、`0-5` 过滤数据源、`q` 退出）。

## 6. aqd 配置命令

在程序所在目录运行 `.\aqd.exe --help`。CLI、桌面与 TUI 使用同一个配置档，兼容 `AI_QUOTA_PROFILE_DIR`。

### 查询额度与积分池（推荐用于脚本与 Agent）

- **`aqd quota query`**：默认只读评估本机缓存，对每个目标在指定时间窗口上做**联合可用性判断**（默认评估 `5h,1w`；传入 `--windows 5h,1w,1m` 或 `--windows all` 时同时检查月度窗口，目标上报的所有参与窗口均未耗尽才判定 `available: true`）。
  - 筛选：`--provider LIST`、`--account LIST`、`--target LIST`、`--only-available`（仅保留可用目标）、`--strict-fresh`（将过期缓存判为不可用）。
  - 排序：`--sort order|reset|remaining`，配合 `--sort-window 5h|1w|1m` 可按指定窗口的最早恢复时间或剩余量排序（例如 `--sort reset --sort-window 1w` 优先选出周额度最快恢复的可用账号）。
  - 按需刷新与扩展：`--max-age SECONDS`（仅刷新缓存早于指定秒数的目标）、`--refresh`（强制刷新）、`--include-balances`（纳入余额账户）、`--include-credits`（纳入积分池）。
  - 输出：`--format json|table`（`--json` 输出单行 JSON，不可与 `--format table` 同时使用）。
- **`aqd credits list`**：列出并评估已记录的积分池（支持 `--provider LIST`、`--pool LIST`、`--only-available`、`--strict-fresh`、`--sort order|expiry|remaining`、`--format json|table`、`--json`）。
- **`aqd credits record`**：手动记录、更新或清除内置积分池余额与到期批次（内置池 ID：`openai-credits`、`workbuddy-ai`、`workbuddy-cn`、`trae-ai-credits`、`trae-cn-credits`；支持 `--remaining`、`--total`、`--expires YYYY-MM-DD`、`--source`、`--scope`、`--org`、`--lot-json JSON`、`--widget true|false`、`--clear`、`--dry-run`、`--json`）。

```powershell
.\aqd.exe quota query --only-available --sort reset --sort-window 1w --json
.\aqd.exe quota query --windows 5h,1w,1m --format table
.\aqd.exe quota query --max-age 120 --include-credits --json
.\aqd.exe credits list --only-available --sort expiry --format table
.\aqd.exe credits record --pool trae-cn-credits --remaining 2450 --total 4000 --expires 2026-08-01 --source membership --json
.\aqd.exe credits record --pool trae-ai-credits --remaining 14.50 --total 20.00 --source plan_base --json
```

### 账号管理与显示顺序

```powershell
.\aqd.exe source discover --json
.\aqd.exe source templates --json
.\aqd.exe account list --json
.\aqd.exe account add --provider antigravity --auth local --json
.\aqd.exe account add --provider opencode-go --id ocg-work --alias '工作账号' --auth env --key-env MY_OPENCODE_KEY --json
.\aqd.exe account update --id ocg-work --alias 'OCG 工作' --json
.\aqd.exe display group list --account antigravity-local --json
.\aqd.exe display order --json
.\aqd.exe display hide --item display:antigravity-local:others --in widget --json
.\aqd.exe display move --item display:codex-local:main --after display:antigravity-local:gemini --dry-run --json
```

添加或切换认证方式时，CLI 先做一次额度采集。成功后保存并通知正在运行的桌面应用。修改支持 `--dry-run` 和 `--if-revision`。自动化可先读 `display order --json`，用返回的 `revision` 提交，遇到 `DISPLAY_REVISION_CONFLICT` 时重新读取。

`aqd source templates --json` 提供三类接入参数及完整 JSON Schema。用 `aqd harness template --id my-ai --name "我的用量" --provider my-tool --json` 生成无观测值的起始 JSON。由你的工具填入实测值并写入文件，再运行 `aqd harness add --template file --id my-ai --name "我的用量" --provider my-tool --file <绝对路径> --json`。已有自定义账号可用 `aqd harness update` 变更来源。

## 7. 关于与更新

在总览顶部打开「关于」，点击「检查更新」可查询 QuotaMochi 的最新正式版本。默认手动检查，也可勾选「启动时检查更新」。发现新版后，页面会提供发布页入口，下载和安装由你决定。 [QuotaMochi 最新发布](https://github.com/lexingtonhibiki/quotamochi/releases/latest)

自行构建时，开发者可在编译前设定 `AQD_RELEASE_REPOSITORY=owner/repo`，为该构建指定版本来源。
