# Claude Code 状态栏

[English](README.md) · [全部集成](../README.zh-CN.md)

在 QuotaMochi 里查看 Claude Code 的 5 小时和 7 天剩余额度。桥接器读取 Claude Code 的状态栏 JSON，把这两个时间窗写入本地文件。需要 Node.js 20 或更新版本，无需安装 npm 依赖。

![实际 Windows 悬浮窗显示合成 Claude Code 额度从 67% 变为 42%](../../assets/demo/claude-code.gif)

*画面来自 QuotaMochi 实际悬浮窗，输入为合成演示数据。*

## 配置

1. 把 [statusline.cjs](statusline.cjs) 保存到固定位置。打开 Claude Code 用户设置文件 `~/.claude/settings.json`，添加或修改 `statusLine`，保留其余设置。

   ```json
   {
     "statusLine": {
       "type": "command",
       "command": "node \"C:/Tools/QuotaMochi/statusline.cjs\""
     }
   }
   ```

   将路径换成你的实际文件位置。Linux 可用 `/home/me/bin/statusline.cjs` 一类的路径。如果已有命令式状态栏，可用 `node "/实际路径/statusline.cjs" --forward | 原状态栏命令`，原命令仍会收到 Claude Code 提供的输入。

2. 打开 Claude Code 并发送一条消息。状态栏出现百分比后，桥接器就已生成 `~/.quotamochi/claude-code/claude-code-local.json`。符合条件的订阅会在首条回复后提供额度数据。若还没有可用额度，状态栏会显示等待数据。

3. 在 QuotaMochi 点「添加账号 → 自定义来源 → JSON 文件」，选中生成的文件。昵称填 `Claude Code`，账号 ID 填 `claude-code-local`，来源 ID 填 `claude-code`。Windows 文件位于 `%USERPROFILE%/.quotamochi/claude-code/`。也可以通过 `aqd` 接入，命令里的路径换成绝对路径。

   ```sh
   aqd harness add --id claude-code-local --name "Claude Code" --provider claude-code --file "/实际路径/claude-code-local.json" --protocol quota-snapshot-v1 --json
   ```

   Windows 可打开悬浮窗。Windows 和 Linux 均可运行 `ai-quota-tui --once`。想立即读取最新文件时，可使用总览的「刷新」或 `ai-quota-tui --once --refresh`。

如果有另一套独立的 Claude Code 登录配置，可在其状态栏命令中添加 `--account claude-work`，再用对应的账号 ID 接入。用 `--output 文件路径` 可以指定快照位置。解除连接时，恢复或删除状态栏设置，再从 QuotaMochi 移除对应来源。

## 用演示数据试跑

在本目录运行下面两条命令，生成两次合成采样。想在应用里看效果时，请将演示文件添加到测试账号配置。

```sh
node demo.cjs | node statusline.cjs --account claude-code-demo --output "./claude-code-demo.json"
node demo.cjs updated | node statusline.cjs --account claude-code-demo --output "./claude-code-demo.json"
```

桥接器把已用比例转成剩余比例。缺失的窗口留空，已耗尽的窗口显示 0%。上游缺少额度或重复上次的数值和重置时间时，保留上一份快照，由 QuotaMochi 根据采样时间判断是否过期。桥接器仅读写本地数据，快照只保留额度相关字段。

[Claude Code 状态栏文档](https://code.claude.com/docs/en/statusline)
