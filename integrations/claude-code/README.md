# Claude Code status line

[简体中文](README.zh-CN.md) · [All integrations](../README.md)

Display Claude Code's remaining 5-hour and 7-day quota in QuotaMochi. The bridge reads the status-line JSON from Claude Code and publishes just the two quota windows to a local file. It needs Node.js 20 or newer and runs without npm packages.

![A synthetic Claude Code sample moves from 67% to 42% in the Windows floating window](../../assets/demo/claude-code.gif)

*Actual QuotaMochi window with synthetic Claude Code status-line inputs.*

## Set up

1. Save [statusline.cjs](statusline.cjs) to a permanent folder. Open your Claude Code user settings file `~/.claude/settings.json`. Add or edit its `statusLine` key and keep your other settings.

   ```json
   {
     "statusLine": {
       "type": "command",
       "command": "node \"C:/Tools/QuotaMochi/statusline.cjs\""
     }
   }
   ```

   Use the actual path to your copy. On Unix use a path such as `/home/me/bin/statusline.cjs`. To keep an existing command-based status line, use `node "/absolute/path/statusline.cjs" --forward | YOUR_EXISTING_COMMAND`. The existing command still receives the original status-line input.

2. Start Claude Code and send a message. Once the bridge shows a quota percentage, it has written `~/.quotamochi/claude-code/claude-code-local.json`. Claude Code reports rate-limit windows after the first response for eligible subscriptions. If no window is available yet, the bridge waits for data.

3. In QuotaMochi, open **添加账号** (Add account), choose **自定义来源 → JSON 文件** (Custom source → JSON file) and select the file. Set the nickname to `Claude Code`, account ID to `claude-code-local` and source ID to `claude-code`. On Windows, the file is in `%USERPROFILE%/.quotamochi/claude-code/`. You can alternatively register it with `aqd` and replace the example with the actual absolute file path.

   ```sh
   aqd harness add --id claude-code-local --name "Claude Code" --provider claude-code --file "/absolute/path/to/claude-code-local.json" --protocol quota-snapshot-v1 --json
   ```

   Open the floating window on Windows or run `ai-quota-tui --once` on Windows or Linux. Use **Refresh** in the dashboard or `ai-quota-tui --once --refresh` to read the file immediately.

Pass `--account claude-work` in an independent Claude settings profile to give that login its own file. Register it using its matching account ID and `claude-code` as the provider. Optional `--output FILE` chooses a specific location. Restore or delete the status-line setting and remove the source from QuotaMochi to disconnect.

## Try it with sample data

From this directory, run the following and use a new file outside your normal account configuration. Add it to a test profile if you want to see it in the app.

```sh
node demo.cjs | node statusline.cjs --account claude-code-demo --output "./claude-code-demo.json"
node demo.cjs updated | node statusline.cjs --account claude-code-demo --output "./claude-code-demo.json"
```

The input has usage percentages, so the bridge writes remaining percentages. Missing windows stay empty. A genuinely exhausted window shows 0%. The bridge preserves the observation when there are no reported windows or no evidence of a new sample. This lets QuotaMochi age the reading normally when the session is idle. The bridge makes no network requests.

Local per-output writer tickets serialize publishing, so a slower status-line process cannot replace a newer observation with an older one. Tickets are short-lived and recover after an interrupted write. A repeated percentage normally keeps its original observation time. Equal meters may be refreshed when completed API duration increases in the same session; a different `prompt_id` alone is not enough. Only the hashed session ID and completed API duration are saved in a local sidecar metadata file; raw session IDs, prompts, monetary costs, and workspace data are excluded. The snapshot schema is unchanged. If API duration is unavailable or its metadata was interrupted, repeated equal percentages remain at their previous observation time.

[Claude Code status-line documentation](https://code.claude.com/docs/en/statusline)
