# QuotaMochi 使用说明

纯原生 Windows 桌面产品，基于 Rust + egui + 纯 CPU GDI 光栅化 + Win32 原生托盘/窗口 API + SQLite WAL 构建，零 WebView2 依赖。

## 1. 安装与启动

### 方式 A：运行安装程序
运行 [最新发行版](https://github.com/lexingtonhibiki/quotamochi/releases/latest) 的 Windows 安装包。向导提供简体中文、繁体中文和英语，首次安装可选择目录，默认是 `%LOCALAPPDATA%\Programs\QuotaMochi`。原地升级沿用现有目录并保留本机配置。桌面客户端界面为简体中文。

- **QuotaMochi**：打开详细看板（`--dashboard`）
- **QuotaMochi (悬浮窗)**：打开紧凑悬浮组件（`--widget`）
- **QuotaMochi TUI**：可选独立命令行终端看板（`ai-quota-tui.exe`）
- **`aqd.exe`** 随桌面程序安装，可在 PowerShell 配置账号和额度账本。
- 可勾选「创建桌面快捷方式」与「开机自启动（`--tray` 托盘驻留）」。

在 Windows「已安装的应用」中卸载时，确认页会说明将清理本应用的配置、额度缓存、应用凭据、快捷方式和启动项。用自定义配置目录时，清理当前目录里的应用文件及其凭据引用。服务商原有登录和个人文件保留。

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
- `ai-quota-native.exe --theme --preview-burn`：打开主题工作室并试播额度条动效
- `ai-quota-native.exe --import-layout <路径>`：导入组件布局并立即应用
- `ai-quota-native.exe --disable-click-through`：命令行一键解除悬浮窗点击穿透
- `ai-quota-native.exe --quit`：安全退出常驻进程

账号、主题和额度快照默认保存在 `%LOCALAPPDATA%\AIQuotaDashboardNative\quota.db`，组件布局保存在同目录的 `native-layout.json`。设置环境变量 `AI_QUOTA_PROFILE_DIR=<绝对路径>` 可使用独立配置目录。

账号页会标明独立配置档。日常配置可以从开始菜单打开 QuotaMochi。主题试播使用主题工作室自己的示例额度，版本检查使用独立的设置文件。

## 2. 首次启动与双视图协同

1. 首次使用默认配置时，应用会尝试发现 OpenCode Go 保存的账号和环境变量、OpenDesign 的 Vela 登录、DeepSeek 环境变量及当前用户的 Codex CLI 登录。有可用连接时自动创建相应账号并采集用量。没有可用连接时，总览提供账号设置入口。用 `AI_QUOTA_PROFILE_DIR` 选择独立目录时，可显式点击「接入本机」。
2. 总览把每个账号、模型额度组或独立余额列为一项。5h、1w、1m 各用固定列，缺少的窗口显示短横线。OpenDesign 等按时间窗口重置的积分显示百分比，余额保留原币种或单位。Codex 备用 Credits 默认收起，可在总览勾选。紧迫阈值默认 10%，由主题工作室调节，余额保持中性色。
3. 点击顶部 **「悬浮窗」** 打开紧凑账本，单击额度行可打开总览详情。
   - **把标题栏拖到工作区边缘并松手**。左右收成竖向把手，上下沿边展开成横向把手。收起和展开沿停靠位置播放短促的粒子反馈。悬停时箭头会亮起，点击把手或从托盘打开可恢复原来的尺寸。可在「…」中关闭「贴边收起」，也可在主题工作室关闭边缘自动吸附。
   - **拖拽右下角**：调整悬浮窗大小。窗口记住尺寸，可纵向滚动查看更多账号。
   - **「…」设置**可逐项选择要常驻的额度、调整透明度和切换重置时间。点色块为账号选色，点「还原」可恢复主题色。同账号的模型组在悬浮窗、总览和主题预览中使用同一颜色。
   - 点击标题栏的 **`1m −` / `1m +`** 收起或展开月额度列。悬浮窗与总览共用这个设置，重启后仍然有效。
   - **拖拽行首六点手柄**时，其他行会让出预览位置。松手即保存，按 Esc 取消。悬浮窗、总览与 TUI 共用同一顺序。
   - **倒计时**使用 `2h17m`、`4d22h` 或 `12m` 等简写。来源缺少重置时刻时显示「未知」。
   - **置顶**切换悬浮窗是否总在最前。
   - **点击穿透**开启后，窗口半透明，鼠标可操作下方的编辑器或终端。
   - **恢复控制**：右键点击 Windows 系统托盘图标，选择 **「解除点击穿透」**（或运行 `ai-quota-native.exe --disable-click-through`、切换非悬浮视图或重启也会自动解除）。
   - **关闭 (`×`)**：真销毁原生窗口句柄，进程退回纯托盘极低内存状态；随时从托盘重建窗口。

## 3. 主题工作室与额度条

应用默认使用「纸白（亮色）」。升级时会读取已保存的主题。在 **「主题工作室」** 可切换纸白、石墨和高对比预设，或用取色器与 `#RRGGBB` 调整强调色、窗口底色和面板底色。画布与面板应使用同一明暗风格，强调色与两种底色的对比度须达到 3.0:1。
- 预览可查看账本、悬浮窗和常见连接状态。主题、密度、数值优先级、倒计时和紧迫阈值通过校验后即时保存。
- 斜纹是同一额度窗口相邻两次有效采样间的新增消耗。斜纹长度表示新增量，单击总览行可查看采样间隔和百分点。采样超时或刷新失败时显示上次留存的数值和采样时间。
- 5h 和 1w 额度条检测到快速消耗后会持续发光并流动。常规采样的动效持续到下一轮预计采样，快速手动采样也至少保留一段可见时间。下一次仍快会接续，速度降低或采样缺席会逐渐熄灭。消耗越快，光晕越亮，粒子越密、流动越快。可用「试播燃烧」查看示例，也可分别关闭动效和斜纹。
- 主题的导入和导出使用 `Theme v1` JSON。组件顺序、悬浮窗和 PNG 背景使用 [布局接口](native-layout.md)，可从主题工作室导入并即时应用。

## 4. 账号与连接

在 **「账号与连接」** 查看连接结果。已经在电脑上登录的平台，可以先用 **「接入本机」**，也可以点 **「添加账号」** 选择平台。手动添加时，账号昵称选填，添加后可随时点「测试连接」。点「查看演示」可进入独立场景。返回总览顶部的「退出」按钮可回到自己的账号。

- **OpenCode Go** 可用本机登录或粘贴 API 密钥，给不同账号起容易区分的昵称。「接入本机」也能读取 OpenCode 保存的账号及 `OpenCodeGoKeyG`，分别显示为「OpenCode Go」和「OpenCode GoG」。
- **DeepSeek API** 通过表单里的入口在 DeepSeek 开放平台创建密钥，再粘贴到应用。保存后只显示已保存状态。已设置 `DEEPSEEK_API_KEY` 时也可从「接入本机」发现。
- **Codex** 选择「使用本机登录」即可复用已登录的 CLI。首次使用可打开登录窗口。已有单独的 `CODEX_HOME` 时，可选择该目录里的 `auth.json`，应用只记录目录。CLI 放在自定义位置时可浏览选择可执行文件。
- **OpenDesign** 可以复用本机的 Vela 登录。要添加另一个账号，选择 **「添加账号 → OpenDesign → 粘贴额度授权密钥」**，粘贴已开通用量权限、以 `vela_ctrl_` 开头的密钥，再点「连接账号」。`sk-amr-` 开头的 Cloud API 密钥用于调用模型。额度授权存放在 Windows 安全存储，每个账号独立保存。 [官方额度规格](https://github.com/nexu-io/open-design/blob/main/specs/current/coding-plan-client-billing.md) · [Cloud API](https://open-design.ai/help/cloud-api/)
- **Antigravity** 会自动查找官方 CLI。已安装时，App 或 CLI 登录后点「测试并连接 Antigravity」即可只读验证并连接；未安装时需要安装官方 CLI 才能读取额度，它会复用 App 的登录。CLI 在自定义位置时，可在高级设置选择程序位置。Agy-Gemini 和 Agy-Others 各占一行，可分别勾选和排序。 [官方安装与登录](https://antigravity.google/docs/getting-started?tab=cli)

### 外部用量来源（Harness）

在「添加账号」中选择「自定义来源」，可用 JSON 文件、HTTP 接口或本地命令接入其他工具。用量数据使用同一份 QuotaSnapshot v1 格式。选择本地 JSON 时，应用可以带入其中的账号 ID、来源 ID 和昵称。 [外部用量格式](native-adapters.md#harness)

> 应用通过已有登录、环境变量或 Windows 凭据管理器读取凭据。SQLite 保存凭据引用和规范化额度快照，审计日志只保存脱敏事件。

## 5. 可选独立终端版 (`ai-quota-tui.exe`)

共享同一份 `quota.db` 配置与缓存：
- `ai-quota-tui.exe --once`：非交互打印当前全部账号快照（适合脚本或 CI 校验）。
- `ai-quota-tui.exe --demo --once`：在独立的终端演示中打印示例快照。
- `ai-quota-tui.exe --refresh --once`：先执行一轮刷新再打印。
- `ai-quota-tui.exe`：进入交互式 Ratatui 终端界面（`↑/↓` 选择账号、`r` 刷新、`0-5` 过滤数据源、`q` 退出）。

## 6. aqd 配置命令

在程序所在目录运行 `./aqd.exe --help`。CLI、桌面与 TUI 使用同一个配置档，兼容 `AI_QUOTA_PROFILE_DIR`。

```powershell
./aqd.exe source discover --json
./aqd.exe source templates --json
./aqd.exe account list --json
./aqd.exe account add --provider antigravity --auth local --json
./aqd.exe account add --provider opencode-go --id ocg-work --alias '工作账号' --auth env --key-env MY_OPENCODE_KEY --json
./aqd.exe account update --id ocg-work --alias 'OCG 工作' --json
./aqd.exe display group list --account antigravity-local --json
./aqd.exe display order --json
./aqd.exe display hide --item display:antigravity-local:others --in widget --json
./aqd.exe display move --item display:codex-local:main --after display:antigravity-local:gemini --dry-run --json
```

添加或切换认证方式时，CLI 先做一次额度采集。成功后保存并通知正在运行的桌面应用。修改支持 `--dry-run` 和 `--if-revision`。自动化可先读 `display order --json`，用返回的 `revision` 提交，遇到 `DISPLAY_REVISION_CONFLICT` 时重新读取。

`aqd source templates --json` 提供三类接入参数及完整 JSON Schema。用 `aqd harness template --id my-ai --name "我的用量" --provider my-tool --json` 生成无观测值的起始 JSON。由你的工具填入实测值并写入文件，再运行 `aqd harness add --template file --id my-ai --name "我的用量" --provider my-tool --file <绝对路径> --json`。已有自定义账号可用 `aqd harness update` 变更来源。

## 7. 关于与更新

在总览顶部打开「关于」，点击「检查更新」可查询 QuotaMochi 的最新正式版本。默认手动检查，也可勾选「启动时检查更新」。发现新版后，页面会提供发布页入口，下载和安装由你决定。 [QuotaMochi 最新发布](https://github.com/lexingtonhibiki/quotamochi/releases/latest)

自行构建时，开发者可在编译前设定 `AQD_RELEASE_REPOSITORY=owner/repo`，为该构建指定版本来源。
