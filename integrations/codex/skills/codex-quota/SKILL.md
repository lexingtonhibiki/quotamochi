---
name: codex-quota
description: Connect a local Codex subscription to QuotaMochi or check its saved 5h, weekly, and other reported quota windows. Use when asked about QuotaMochi or remaining Codex subscription quota.
---

# Codex quota in QuotaMochi

Use the installed `aqd` executable. If it is absent from PATH, ask for the path to the QuotaMochi installation or extraction folder. On Windows, use `aqd.exe`.

- Read with `aqd quota list --provider codex --json`. If the command is unavailable in an older build, use `aqd account list --json` to check configuration and open QuotaMochi for the readings.
- Summarize each enabled Codex account with its reported percentages, reset times and last observation. Label stale or missing readings explicitly. Keep optional credits separate.
- To connect, first look for an existing Codex account with `aqd account list --json`. If one exists, report it before adding another. When the user asks to connect the current login, run `aqd account add --provider codex --auth local --json`. An additional signed-in profile uses `--auth profile --profile <absolute CODEX_HOME directory>` together with a unique `--id` and an optional `--alias`.
- If local authentication is unavailable, direct the user to run `codex login` for the intended account and retry after signed in. Do not open or print authentication files or request credentials in the chat.
- Tell the user to open **Accounts & connections** to check the row or **Refresh** to collect an updated observation. Do not make additional setup changes while answering a quota question.
