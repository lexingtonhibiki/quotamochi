# QuotaMochi 集成

[English](README.md)

| 集成 | 工具内入口 | QuotaMochi 中的效果 |
| --- | --- | --- |
| [Claude Code](claude-code/README.zh-CN.md) | 状态栏显示 5h、1w 额度 | 用本地 JSON 接入账本 |
| [OpenCode](#opencode) | `/quotamochi` 查询已采样的 Go 额度或提示如何接入 | 复用内置 OpenCode Go 连接，支持多个独立账号 |
| [Codex](#codex) | `codex-quota` 技能查询额度、按请求协助配置 | 复用本机 Codex 登录或独立登录目录 |

OpenCode 和 Codex 插件通过本分支的 `aqd quota list --provider PROVIDER --json` 查询额度。可用 `cargo build --release --locked -p aqd` 编译，产物在 `target/release`。查询会返回最近采样时间和数据状态，轮询由 QuotaMochi 负责。主动在工具内查询时，结果可显示在该工具的对话里。

## OpenCode

1. 使用 OpenCode 2.3.0，运行 `opencode debug paths config` 找到全局配置目录。配置后重启 OpenCode。如果运行了后台服务，也一并重启。
2. 在 `opencode.json` 或 `opencode.jsonc` 的 `plugins` 数组追加以下一项。保留原有配置，把示例路径换成实际的插件目录和 `aqd` 路径。

   ```json
   {
     "plugins": [{
       "package": "C:/Tools/QuotaMochi/integrations/opencode",
       "options": { "aqdPath": "C:/Tools/QuotaMochi/target/release/aqd.exe" }
     }]
   }
   ```

   Linux 同样使用绝对路径，文件名为 `aqd`。若新版本 `aqd` 已加入 PATH 或位于默认安装位置，可省略 `aqdPath`。

3. 在新会话中运行 `/quotamochi`。连接当前 Go 账号可打开「账号与连接 → 接入本机」，也可运行下面第一条命令。第二个 Go 账号要用独立 ID。先在本机设置它的密钥环境变量，再把变量**名称**传给第二条命令。

   ```sh
   aqd account add --provider opencode-go --auth local --json
   aqd account add --provider opencode-go --id opencode-go-work --alias "Go Work" --auth env --key-env OPENCODE_GO_WORK_KEY --json
   ```

插件查的是已连接的 Go 订阅额度。在 OpenCode 对话里切换到其他提供方的模型时，计费账号由所选提供方决定。卸载插件时删除它的配置条目，再重启 OpenCode。

[OpenCode 插件配置](https://opencode.ai/docs/build/plugins/)

## Codex

1. 在本仓库目录运行以下两条命令。如果 Codex CLI 缺少 `plugin` 命令，先更新 Codex。

   ```sh
   codex plugin marketplace add .
   codex plugin add quotamochi@quotamochi-local
   ```

2. 新开 Codex 会话，说「用 `codex-quota` 帮我把本机 Codex 账号接入 QuotaMochi」。如果工具找不到 `aqd`，提供可执行文件的绝对路径。首次登录用 `codex login`，按提示在浏览器完成。
3. 询问「显示 QuotaMochi 保存的 Codex 额度」。需要即时采样时，在 QuotaMochi 点击「刷新」。接入另一个账号时，选择其独立的 `CODEX_HOME` 登录目录和新的账号 ID。

   ```sh
   aqd account add --provider codex --auth local --json
   aqd account add --provider codex --id codex-work --auth profile --profile "/absolute/path/to/codex-home" --json
   ```

卸载插件用 `codex plugin remove quotamochi@quotamochi-local`。需要移除本地插件源时，运行 `codex plugin marketplace remove quotamochi-local`。已接入账号可在 QuotaMochi 中管理。

[Codex 插件说明](https://learn.chatgpt.com/docs/plugins)

## Agent 路由与积分池查询

如果正在开发新的 AI Agent、调度器或本地脚本，需要根据当前余量选择可用账号或排查即将到期的积分池，建议优先使用 `aqd quota query` 与 `aqd credits list`：

- **联合可用性与最早恢复路由**：`aqd quota query` 默认联合检查 `5h`/`1w` 窗口（可通过 `--windows 5h,1w,1m` 纳入月度），用 `--only-available` 筛出真正可用的目标，用 `--sort reset --sort-window 1w` 按最早恢复时间排序，并可按需用 `--max-age SECONDS` 刷新陈旧缓存。
- **同时纳入积分池**：在 `aqd quota query` 中加上 `--include-credits`，或直接用 `aqd credits list` 按到期紧迫度读取内置积分池状态。

```sh
aqd quota query --only-available --sort reset --sort-window 1w --json
aqd quota query --windows 5h,1w,1m --max-age 120 --include-credits --json
aqd credits list --only-available --sort expiry --json
```

现有的 OpenCode 与 Codex 集成继续沿用 `aqd quota list --provider PROVIDER --json`。

## 开发自己的集成

自定义工具可按 [QuotaSnapshot v1](../contracts/quota-snapshot.v1.schema.json) 输出额度，通过 JSON 文件、HTTP 接口或命令接入。现有数据源的集成可复用账号连接，再用 `aqd quota query`（或获取原始按账号快照的 `aqd quota list`）与 `aqd credits list` 查询。

1. 用 `aqd source templates --json` 查看数据协议和三种接入模板。
2. 固定账号 ID 和提供方 ID，保留上游实际返回的额度和重置时间。缺失的额度窗口可省略。凭据留在安全存储或环境变量里。
3. 将 `AI_QUOTA_PROFILE_DIR` 指向新的测试目录，再用 `aqd harness add` 接入样例，验证首份读数。为集成附上可运行示例、安装步骤和已测试的工具版本。

[Claude Code 桥接源码](claude-code/statusline.cjs)可用作参考。[额度账本协议](../docs/native-display.md)
