# QuotaMochi integrations

[简体中文](README.zh-CN.md)

| Integration | Inside the tool | In QuotaMochi |
| --- | --- | --- |
| [Claude Code](claude-code/README.md) | Shows 5h and 1w on the status line | Adds a local JSON source |
| [OpenCode](#opencode) | `/quotamochi` checks saved Go quota or gives setup instructions | Reuses the built-in OpenCode Go connection and supports separate accounts |
| [Codex](#codex) | The `codex-quota` skill can read quota and guide or perform account setup when asked | Reuses a signed-in Codex profile |

The OpenCode and Codex integrations use `aqd quota list --provider PROVIDER --json` from this checkout. Build it with `cargo build --release --locked -p aqd` and use the binary in `target/release`. The query reads saved observations and includes their timestamps and status. QuotaMochi handles polling. The integrations can show quota readings in an agent conversation when requested.

## OpenCode

1. Install or update to OpenCode 2.3.0. Find your global configuration directory with `opencode debug paths config`. If OpenCode is running a background service, restart it after changing the config.
2. Add the local plugin to the `plugins` array of `opencode.json` or `opencode.jsonc`, keeping existing entries. Use absolute paths to the plugin directory in this checkout and to the `aqd` executable.

   ```json
   {
     "plugins": [{
       "package": "C:/Tools/QuotaMochi/integrations/opencode",
       "options": { "aqdPath": "C:/Tools/QuotaMochi/target/release/aqd.exe" }
     }]
   }
   ```

   On Linux, use paths such as `/home/me/QuotaMochi/integrations/opencode` and `/home/me/QuotaMochi/target/release/aqd`. You can omit `aqdPath` when the current build of `aqd` is on PATH or in its default Windows installation directory.

3. Open a new OpenCode session and run `/quotamochi`. To connect the current Go account, open **Accounts & connections → Connect local accounts** in QuotaMochi or run the first command below. Use a separate ID for another Go subscription. Create an environment variable in your OS or shell for its key, then use the second command with the variable **name**.

   ```sh
   aqd account add --provider opencode-go --auth local --json
   aqd account add --provider opencode-go --id opencode-go-work --alias "Go Work" --auth env --key-env OPENCODE_GO_WORK_KEY --json
   ```

The built-in connection reads Go subscription quota from the configured account. The model you select in an OpenCode chat may use a different provider. Remove the plugin entry and restart OpenCode to uninstall the integration.

[OpenCode plugin configuration](https://opencode.ai/docs/build/plugins/)

## Codex

1. Open a terminal in this checkout. Run the two commands below. If your Codex CLI has no `plugin` command, update Codex first.

   ```sh
   codex plugin marketplace add .
   codex plugin add quotamochi@quotamochi-local
   ```

2. Start a new Codex session. Ask “Use `codex-quota` to connect my local Codex account to QuotaMochi.” If `aqd` is outside PATH, provide its absolute path. If you have yet to sign in, run `codex login` and follow the browser flow.
3. Ask “Show my saved Codex quota from QuotaMochi.” Use **Refresh** in QuotaMochi for a new reading. To connect another login, use a separate signed-in `CODEX_HOME` directory and a unique account ID.

   ```sh
   aqd account add --provider codex --auth local --json
   aqd account add --provider codex --id codex-work --auth profile --profile "/absolute/path/to/codex-home" --json
   ```

To uninstall, run `codex plugin remove quotamochi@quotamochi-local`. You can also remove the marketplace with `codex plugin marketplace remove quotamochi-local`. Manage existing account connections in QuotaMochi.

[Codex plugins](https://learn.chatgpt.com/docs/plugins)

## Agent routing & credit pool queries

For new AI agents, orchestrators, and local scripts that need to pick the best available account or inspect expiring credits, prefer `aqd quota query` and `aqd credits list` over raw `aqd quota list`:

- **Conjunctive availability & soonest-reset routing**: `aqd quota query` evaluates `5h`/`1w`/`1m` windows together (default `5h,1w`), filters to usable targets with `--only-available`, ranks by soonest reset via `--sort reset --sort-window 1w`, and optionally refreshes stale readings via `--max-age SECONDS`.
- **Credit pools in the same pipeline**: add `--include-credits` to `aqd quota query`, or query dedicated pool expiry urgency with `aqd credits list`.

```sh
aqd quota query --only-available --sort reset --sort-window 1w --json
aqd quota query --windows 5h,1w,1m --max-age 120 --include-credits --json
aqd credits list --only-available --sort expiry --json
```

Existing OpenCode and Codex integrations continue using `aqd quota list --provider PROVIDER --json`.

## Build an integration

Use the [QuotaSnapshot v1 schema](../contracts/quota-snapshot.v1.schema.json) for a tool that provides its own usage. Connect via a file, HTTP endpoint, or executable. For tools whose provider is already supported, reuse the account connection and query saved data with `aqd quota query` (or `aqd quota list` for raw per-account snapshots) and `aqd credits list`.

1. Run `aqd source templates --json` for the protocol and transport examples.
2. Use a stable account ID and provider ID. Reflect the source's actual reset and remaining values. Unknown windows can be omitted. Keep credentials outside snapshots and command arguments.
3. Set `AI_QUOTA_PROFILE_DIR` to a fresh test directory, then run `aqd harness add` against your sample to validate the first reading. Include a reproducible example, installation steps, and the tested host version.

The [Claude Code bridge](claude-code/statusline.cjs) is a small worked example. [Automation and formats](../docs/native-display.md)
