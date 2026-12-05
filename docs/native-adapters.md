# Native quota adapters

| Provider | Collection and mapping |
| --- | --- |
| OpenCode Go | Sends a Bearer key to `GET https://opencode.ai/inference/go/v1/usage`. Maps rolling, weekly, and monthly usage to remaining percentages for 5h, 1w, and 1m. A missing reset stays unknown, and a 0%-used rolling window has an unknown reset because it may not have started. HTTP 401 pauses collection for that credential. HTTP 403 reports `entitlement_required`. [OpenCode Go Usage](https://opencode.ai/docs/console/go/#usage) |
| DeepSeek | Sends a Bearer key to `GET https://api.deepseek.com/user/balance`. Validates each balance field as a non-negative decimal string and displays each USD or CNY total with its original precision. `is_available` describes whether API calls can be made. A valid low or zero balance remains a successful observation. HTTP 402 reports `balance_required` and HTTP 403 reports `forbidden`. [DeepSeek Get User Balance](https://api-docs.deepseek.com/api/get-user-balance/) |
| Codex | Starts `codex app-server` over stdio and sends `initialize`, `initialized`, then `account/rateLimits/read`. Uses the nonempty `rateLimitsByLimitId` map or falls back to `rateLimits`. Displays reset timestamps when supplied and adds a separate credits balance for a valid decimal. Binary lookup checks the explicit override, `AI_QUOTA_CODEX_BIN`, native executables on PATH, then the current user's registered Windows Codex package. [Codex App Server](https://developers.openai.com/codex/app-server) · [Windows package query](https://learn.microsoft.com/en-us/windows/win32/api/appmodel/nf-appmodel-getpackagesbypackagefamily) |
| OpenDesign | Reads the active workspace at `GET /api/v1/workspaces/current`, then requests `GET /api/v1/workspaces/{workspaceId}/billing/preflight` with a Vela Control Key and the workspace header. Billing calls use `https://amr-api.open-design.ai`. Eligible Coding Plans expose rolling 5-hour and recurring 7-day credit windows. The adapter checks workspace and member identity, keeps the returned credit amounts, and displays unknown reset times when the API omits them. A user-owned Harness can supply a v1 observation. [Coding Plan billing](https://github.com/nexu-io/open-design/blob/main/specs/current/coding-plan-client-billing.md) · [Model API](https://open-design.ai/help/cloud-api/) |
| Antigravity | Runs the signed-in local CLI's built-in `/usage` command in JSON mode and accepts structured command results with zero model turns and zero tokens. Gemini and Claude/GPT each can report 5-hour and weekly windows. The scheduler bounds subprocess runtime and output, and stores only normalized quota values and reset times. The default interval is five minutes. [Antigravity headless commands](https://antigravity.google/docs/cli/headless/) |

Each HTTP request uses a 10-second deadline, a 256 KiB response cap, and disabled redirects. URLs must use HTTPS or HTTP on `127.0.0.1` or `localhost`. HTTP 429 uses the later of local exponential backoff and `Retry-After` in seconds or HTTP-date form. Transient failures and malformed responses preserve the last usable observation. The scheduler runs up to three requests concurrently with one in flight per account. Regular polls are jittered around the configured interval of 60 seconds by default. Existing explicit intervals persist. TTL expires only healthy observations. Authentication failures pause an account until its credential version changes or the account is re-enabled. Manual refresh follows the retry time unless forced.

## Credential references

- `None` selects no credential managed by the dashboard. Antigravity uses the CLI's own local login. A file Harness can also use this option.
- `WindowsCredential` references a Generic Credential Manager entry named `local.aiquotadashboard/<provider>/<account-id>`.
- `Environment` reads the explicitly named variable for the account.
- `LocalOpenCodeGo` reads only the active Go API-key credential in OpenCode's local store, using read-only access to the SQLite database or the legacy `auth.json` entry. Requests with this credential use the official OpenCode Usage API.
- `LocalOpenDesign` reads the production Control Key from an existing Vela login. Browser setup starts an OpenDesign device approval and checks the resulting grant against the workspace quota endpoint before saving it to Windows Credential Manager. The model API key applies to Cloud model calls.
- `LocalCodex` selects the existing, file-backed Codex CLI login of the Windows user. The official app-server manages its own authentication. The quota app stores this reference and normalized usage only.
- `ProfilePath` identifies an existing absolute Codex login directory. Canonical paths must be unique across account bindings, and the default `~/.codex` directory is rejected. The client clears the child environment, passes minimal system variables and the account's explicit `CODEX_HOME`, and selects Codex's file credential store. Start the app-server with a native executable and configure the intended ChatGPT login in each profile. [Codex credential-store configuration](https://github.com/openai/codex/blob/main/codex-rs/config/src/config_toml.rs)

The first launch on the default quota profile checks the saved OpenCode Go credential, `OpenCodeGoKeyG`, `OPENCODE_GO_API_KEY`, the Vela login, `DEEPSEEK_API_KEY` and a file-backed local Codex login. Different Go credentials retain separate account IDs and poll independently. Discovery skips duplicate credentials for the same provider. Use `--connect-local` or the account screen to run discovery on an existing or explicitly isolated profile.

## Harness

- **CLI** runs an explicitly selected executable with an argument array and reads one JSON snapshot from stdout. On Windows the executable must be a native executable.
- **HTTP** issues a GET to an HTTPS or loopback URL. An optional named environment variable supplies the complete `Authorization` header value.
- **File** reads one snapshot from the configured path on each poll. Producers can publish updates by atomically replacing the file.

Each transport has a 10-second deadline and a 256 KiB cap. A snapshot must validate against v1 and match the configured account ID and provider. Accepted observations use `source: harness`. Failure states apply to that account and use the dashboard's cached observation when available.

## SQLite profile

`<profile_dir>/quota.db` uses WAL, `synchronous=NORMAL`, a 5-second busy timeout, and schema version 1.

| Table | Contents |
| --- | --- |
| `theme_settings` | Singleton validated Theme v1 JSON. Import validates before saving, and export replaces the destination atomically. |
| `account_configs` | Per-account configuration and credential references. Supply secrets through credential references and the Harness environment option. |
| `snapshot_cache` | Validated QuotaSnapshot v1 JSON and update time keyed by local account ID. |
| `snapshot_previous` | Previous successful observation for each account. The desktop uses this pair of local observations to compute recent consumption on a matching quota window. Rebinding or removing an account clears both observations. |
| `window_state` | Singleton window and data mode preferences. |
| `audit_events` | Latest 200 events by insertion order, with timestamps, local account IDs, provider IDs, fixed summaries, and allowlisted codes. The audit writer excludes raw diagnostics, upstream payloads, identities, emails, credentials, and authorization headers. |

The desktop app and TUI keep disabled accounts and mismatched-source caches out of the current observation. The saved TTL also applies when they display a snapshot read from disk.
