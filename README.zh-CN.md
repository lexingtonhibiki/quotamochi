<p align="center"><img src="assets/icon.png" alt="QuotaMochi 图标" width="64" height="64"></p>
<h1 align="center">QuotaMochi · 额度麻薯</h1>
<p align="center"><strong>一眼看清 AI 账号还剩多少额度、什么时候恢复。</strong><br>Windows 用悬浮窗常驻，Windows 和 Linux 都能在终端查看。</p>
<p align="center">
  <a href="https://github.com/lexingtonhibiki/quotamochi/releases/latest"><img alt="GitHub 最新版本" src="https://img.shields.io/github/v/release/lexingtonhibiki/quotamochi?style=flat-square"></a>
  <a href="LICENSE"><img alt="Apache 2.0 开源协议" src="https://img.shields.io/badge/license-Apache%202.0-326a8e?style=flat-square"></a>
  <a href="https://github.com/lexingtonhibiki/quotamochi/stargazers"><img alt="GitHub 星标" src="https://img.shields.io/github/stars/lexingtonhibiki/quotamochi?style=flat-square"></a>
</p>
<p align="center"><a href="#下载">下载</a> · <a href="#支持的数据源">支持的数据源</a> · <a href="#工具集成">工具集成</a> · <a href="#自定义来源与自动化">自动化</a> · <a href="README.md">English</a></p>

![QuotaMochi 悬浮窗向右贴边收起，点击把手原位展开的动图](assets/demo/edge-dock.gif)

*拖动标题栏到屏幕任意一边，悬浮窗会沿落点收成把手。点击把手恢复原来的位置和尺寸。画面使用演示数据。*

## 下载

| 系统 | v1.1.0 | 包含功能 |
| --- | --- | --- |
| Windows x86-64 | [安装包](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.1.0/QuotaMochi-1.1.0-windows-x86_64-setup.exe) | 桌面总览、悬浮窗、托盘、终端看板和 aqd |
| Linux x86-64 | [压缩包](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.1.0/QuotaMochi-1.1.0-linux-x86_64.tar.gz) | 终端看板和 aqd，已在 Ubuntu 22.04（glibc 2.35）验证 |

[发布说明](https://github.com/lexingtonhibiki/quotamochi/releases/tag/v1.1.0) · [SHA-256 校验](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.1.0/SHA256SUMS.txt)

### 快速上手

**Windows**　安装后从开始菜单打开 QuotaMochi。进入「账号与连接」，点「接入本机」查找可复用的登录，或按平台提示添加账号。第一次使用可先点「查看演示」，然后打开「悬浮窗」。升级会沿用已有安装目录和本地配置。[Windows 使用手册](docs/native-user-guide.md)

**Linux**　解压后先看演示，也可以检查能复用的连接。

```sh
tar -xzf QuotaMochi-1.1.0-linux-x86_64.tar.gz
cd QuotaMochi-1.1.0-linux-x86_64
./ai-quota-tui --demo --once
./aqd source discover --json
```

运行 `./ai-quota-tui` 打开交互式终端看板。运行 `./aqd --help` 可查看账号连接选项。

## 主要特点

- **悬浮窗可以缩到四边。** 常驻时只勾选关心的账号和模型组，支持缩放、透明度、置顶和点击穿透。平时可折叠月额度列，想看时再展开。
- **不同来源共用一张额度账本。** 5h、1w、1m 对齐显示，附简短重置倒计时。缺少某个窗口时留空。API 余额和备用积分各占一行，保留原单位。拖动调整的顺序会在悬浮窗、总览和终端看板中共享。
- **能看到用量变化。** 斜纹表示两次有效采样之间新增的消耗，使用速度较快时可用粒子动效提示。主题工作室支持浅色、深色和高对比预设、按账号着色和 PNG 背景。
- **适合长期驻留。** Windows 客户端用 Rust、egui 和 CPU 渲染。v1.1.0 Release 实测私有内存约为托盘 **2 MiB**、悬浮窗 **8 MiB**、总览 **14 MiB**，六种空闲状态的单核 CPU 采样均显示 **0.000%**。[性能测试脚本](scripts/verify-native.ps1)

<details>
<summary>展开查看桌面总览和主题工作室</summary>

**额度总览**

![Windows 额度总览。演示时间窗、余额和 Antigravity 独立额度组](assets/demo/dashboard.png)

**主题工作室**

![主题工作室的预设和额度账本预览](assets/demo/theme-studio.png)

</details>

## 支持的数据源

| 来源 | 可以查看 | 连接方式 |
| --- | --- | --- |
| OpenCode Go | 5 小时、周与月额度，多账号独立展示 | 复用 OpenCode 凭据或使用 API 密钥 |
| Codex | 账号返回的限额窗口和备用 Credits | 复用 Codex CLI 登录或使用单独的 `CODEX_HOME` |
| OpenDesign | Coding Plan 的时间窗积分，以百分比展示 | 复用 Vela 登录或使用有用量权限的 Control Key |
| Antigravity | Gemini 和 Others 模型组，可分别显示和排序 | 已登录的 Antigravity CLI |
| DeepSeek API | 按币种显示 API 余额 | DeepSeek API 密钥 |
| 自定义来源 | 由你的工具提供额度窗口或余额 | JSON 文件、HTTP 接口或本地可执行程序 |

实际窗口和重置时间取决于服务商返回的数据。[适配器与连接说明](docs/native-adapters.md)

## 工具集成

- **Claude Code** 将 5h 和 1w 的额度同步到 QuotaMochi。[配置与演示](integrations/claude-code/README.zh-CN.md)
- **OpenCode** 可以用 `/quotamochi` 查看已保存的 Go 额度或获取接入指引。[安装插件](integrations/README.zh-CN.md#opencode)
- **Codex** 可以让 `codex-quota` 技能连接本机登录并查看已保存额度。[安装插件](integrations/README.zh-CN.md#codex)

[开发自己的集成](integrations/README.zh-CN.md#开发自己的集成)

## 自定义来源与自动化

开发者和 Agent 可以用 `aqd` 发现来源、管理账号和调整顺序，输出支持 JSON。自定义来源通过文件、HTTP 或命令提供 [QuotaSnapshot v1](contracts/quota-snapshot.v1.schema.json)。应用在添加前验证第一份读取结果。

```sh
./aqd source templates --json
./aqd harness template --id my-tool --name "My Tool" --provider my-tool --json
./aqd display order --json
```

请在程序目录运行。Linux 用 `./aqd`，PowerShell 用 `.\aqd.exe`。[CLI 示例](docs/native-user-guide.md#6-aqd-配置命令) · [显示协议](docs/native-display.md) · [布局与背景图](docs/native-layout.md)

## 本地数据与更新

账号设置、规范化的额度快照及外观设置保存在本机。Windows 上粘贴的密钥由凭据管理器保管。通过环境变量接入时，配置只保存变量名。额度采集连接你配置的数据源。开启版本检查后，应用读取 GitHub 的公开发行版本，可按需打开发布页。

如果它对你有帮助，欢迎到 [GitHub 点个 Star](https://github.com/lexingtonhibiki/quotamochi)，让更多人找到它。问题和建议可提交到 [Issues](https://github.com/lexingtonhibiki/quotamochi/issues)。

[从源码构建](README.md#build-from-source) · [Apache-2.0 开源协议](LICENSE) · [第三方许可](THIRD-PARTY-NOTICES.txt)
