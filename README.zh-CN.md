# QuotaMochi · 额度麻薯

把 AI 订阅额度、重置时间和 API 余额放在一张账本里。Windows 用悬浮窗常驻，Linux 可以在终端查用量。

[下载 v1.0.0](https://github.com/lexingtonhibiki/quotamochi/releases/tag/v1.0.0) · [English](README.md) · [Apache 2.0](LICENSE)

![悬浮窗演示](assets/widget.png)

| 系统 | 功能 |
| --- | --- |
| Windows x86-64 | 桌面总览、悬浮窗、托盘、终端看板、`aqd` 配置命令 |
| Linux x86-64 | 终端看板、`aqd` 配置命令。Ubuntu 22.04、glibc 2.35 已验证。 |

Windows 安装后在「账号与连接」接入本机登录或添加账号，也可以直接点「查看演示」。悬浮窗能按账号设色和勾选、拖拽排序、收起月额度。OpenCode Go 多账号与 Antigravity 模型组可以单独展示。OpenDesign 的时间窗积分显示为百分比，DeepSeek API 余额保留原单位。

Linux 解压后可先预览和发现账号：

```sh
./ai-quota-tui --demo --once
./aqd source discover --json
./aqd account list --json
```

连接支持本机登录、环境变量或外部用量来源，具体能力取决于服务商。账号配置和额度缓存保存在本机。启用更新检查时，只查询 GitHub 上的公共版本标签，安装由用户决定。

[使用手册](docs/native-user-guide.md) · [外部用量来源](docs/native-adapters.md) · [编译命令](README.md#build-from-source)
