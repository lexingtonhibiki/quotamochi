# QuotaMochi 主窗口接口 v1

Windows 主窗口由独立的 WebView2 宿主打开。主进程持有采集器、SQLite、凭据管理、更新检查和原生悬浮窗。HTML/CSS/JS 从版本化接口读取数据、提出操作。界面按需启动，返回悬浮窗时退出 WebView 宿主。

## 前端入口

`apps/web-host/ui/dashboard-client.js` 连接 `window.QuotaMochiHost`，接口为 `request(action): Promise<result>`。连接时核对 `startup.apiVersion === 1`。浏览器原型可注入相同形状的内存客户端。宿主只给本地打包资源提供接口。

```js
const api = window.QuotaMochiApi.connect(window.QuotaMochiHost)
const state = await api.request({ type: 'state' })
await api.request({
  type: 'setDisplay',
  id: state.items[0].id,
  scope: 'widget',
  enabled: false,
  revision: state.displayRevision
})
```

Rust 定义位于 `crates/quota-core/src/dashboard.rs`。Web 消息为 JSON，封包为 `{apiVersion:1,id:7,action:{...}}`。从宿主返回同一个 `id`，结果由 bridge 解包为值或 Promise 错误。没有专用响应的成功操作返回 `null`。网页应重新读取 state 以接收实际持久化结果。

## 读取模型

| 字段 | 含义 |
| --- | --- |
| `apiVersion`, `now`, `synthetic` | 接口版本、读取时间、演示模式标识 |
| `items`, `displayRevision` | Rust 已解析的显示项。数组位置是持久化顺序，写入显示配置时需提交当前 revision |
| `accounts`, `providers` | 账号状态和平台能力。一个账号可对应多个独立显示项 |
| `accountOperation` | 当前账号操作的 `pending`、可选浏览器授权码以及结果 `notice` |
| `theme`, `appearance`, `prefs` | 主题、展示和窗口设置。两端的月额度开关分别保存在 `appearance.showMonthly` 和 `appearance.widget.showMonthly` |
| `updates` | 当前版本、启动检查偏好、检查进度和有更新时的目标版本 |

`items[].windows` 仅包含该显示组拥有的时间窗。每个窗口提供 `key`、`label`、`pct`、`resetAt`、`remainingText`、`usedText`、`status` 和可选 `trend`。缺失窗口在数组中缺席。比例和重置时间各自可为空。0% 表示已耗尽。带周期的点数可显示百分比。没有总量的充值余额由 `scalar` 提供原精度文本与单位。采集状态与剩余额度状态使用不同字段。

历史与预测的值都按剩余百分比给出。两者在 `trend.points` 与 `trend.forecast` 中分别返回，时间为 ISO 8601。 `recentUsed` 是百分点差，`recentSeconds` 是有效采样间隔。 `exhaustAt` 为空时缺少可展示的耗尽预测。重置和预测是不同事件，布局需给重置时间留出稳定位置。

## 操作

| 操作 | 用途 |
| --- | --- |
| `refresh {accountId}` | 指定账号刷新，`null` 代表全部 |
| `showWidget {ball, dismissGuide}` | `ball:null` 保留当前形态，布尔值选择悬浮球或展开窗。成功时关闭 Web 主窗口 |
| `setDisplay {id,scope,enabled,revision}` | `scope` 为 `global` 或 `widget`，悬浮窗展示需同时满足两个开关 |
| `moveDisplay {id,anchor,before,revision}` | 按稳定 ID 插入，保留隐藏项的相对顺序。冲突后刷新 state |
| `setPreference {preference:{key,value}}` | 每次保存一个明确的设置。完整键和取值类型见 Rust 的 `Preference` |
| `applyTheme {preset}`, `setTheme {patch}`, `rotateTheme` | 应用预设、修改部分主题字段和触发轮换 |
| `setAccountColor {accountId,color}`, `themeFile {asset,export}` | 更新账号 RGB 颜色或恢复默认值，通过系统文件对话框导入或导出 |
| `background`, `clearBackground` | 按需读取重编码的缩略 PNG 或清除背景。只有已选背景时才需要读取，响应省去本机路径和图像元信息 |
| `accountEditor {accountId,provider}` | 通过已有账号 ID 加载编辑字段，或按平台拿新账号默认值 |
| `saveAccount {draft}`, `browseAccount {draft,field}` | 保存或测试账号，通过系统对话框选择文件或 CLI。 `draft` 含 `fields`，可选 `secret` 和 `agentSource` |
| `startConnection {draft,method}`, `openApproval`, `cancelAccount` | 让 Codex 或 Antigravity 使用官方登录流程，或启动 OpenDesign 浏览器授权 |
| `connectLocal`, `setAccountEnabled {accountId,enabled}`, `removeAccount {accountId}` | 发现本机连接、切换账号、删除指定账号 |
| `openProviderHelp {provider}`, `setDemo {enabled}` | 打开平台帮助链接，或切换隔离的演示显示 |
| `checkRelease`, `openRelease`, `openProject` | 使用应用配置的发布仓库检查版本，按用户点击打开浏览器 |

新账号测试可能在请求确认后继续。订阅 `accountOperation.pending` 与最终 `notice`。此数据只返回凭据状态和可编辑的引用字段；已存密钥和 OAuth 令牌由 Rust 保管。用户主动粘贴的密钥仅作为保存请求的输入，界面不得记录或回显。演示客户端须使用合成数据。QuotaSnapshot v1 与 Theme v1 是独立、冻结的文件契约。

### 悬浮窗布局与消耗样式

通过 `setPreference` 写入 `widgetLayout`，取值为 `narrow`、`expanded`、`monthly` 或 `ball`。前两项收起月度列，第三项在有月额度时增加一列，球形保留原尺寸。只调整悬浮窗，之后调用 `showWidget` 打开。贴边把手由窗口位置触发。读取 `appearance.widget.width` 和 `height` 时，宽度为两列基准，尺寸单位为缩放前的逻辑像素。

`effectStyle` 支持 `trail`、`sparks`、`embers` 和 `pixels`。四种样式都显示实际消耗对应的残影，`trail` 不喷射额度粒子。试播在主题页本地运行，不写入账号采样。
