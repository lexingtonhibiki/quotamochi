<p align="center"><img src="assets/icon.png" alt="QuotaMochi icon" width="64" height="64"></p>
<h1 align="center">QuotaMochi</h1>
<p align="center"><strong>See which AI account has room and when its quota resets.</strong><br>An ultra-lightweight floating quota ledger &amp; 72px SDF orb for Windows, native desktop GUI for macOS &amp; Linux, and an AI Agent quota broker CLI (<code>aqd</code>).</p>
<p align="center">
  <a href="https://github.com/lexingtonhibiki/quotamochi/releases/latest"><img alt="Latest GitHub release" src="https://img.shields.io/github/v/release/lexingtonhibiki/quotamochi?style=flat-square"></a>
  <a href="LICENSE"><img alt="Apache 2.0 license" src="https://img.shields.io/badge/license-Apache%202.0-326a8e?style=flat-square"></a>
  <a href="https://github.com/lexingtonhibiki/quotamochi/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/lexingtonhibiki/quotamochi?style=flat-square"></a>
</p>
<p align="center"><a href="#download">Download</a> · <a href="#supported-sources">Supported sources</a> · <a href="#integrations">Integrations</a> · <a href="#ai-agent-broker-and-automation">AI Agent CLI</a> · <a href="#lean-4-formal-verification">Formal Verification</a> · <a href="README.zh-CN.md">简体中文</a></p>

<p align="center"><img src="assets/demo/afterglow-en.gif" alt="Afterglow consumption preview on the dark narrow floating widget, showing live quota drops, reset countdowns, and the compact credit-pool strip."></p>

**One glance for the next reset. One click for the cockpit.** Keep your AI subscriptions and expiring credit pools beside your editor, compare live burn trends in the C1 Command Cockpit, and let local AI coding agents route tasks automatically through `aqd`. All screenshots use sample data.

## Download

| Platform | v1.5.0 | Included |
| --- | --- | --- |
| Windows x86-64 | [Installer](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.5.0/QuotaMochi-1.5.0-windows-x86_64-setup.exe) · [Portable](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.5.0/QuotaMochi-1.5.0-windows-x86_64-portable.zip) | 10-language NSIS installer, `< 5 MiB` native floating widget &amp; `72px` borderless SDF orb, system tray, WebView2 C1 cockpit, 1-click SHA-256 auto-updater, and [aqd](#ai-agent-broker-and-automation) |
| macOS | [Apple Silicon](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.5.0/QuotaMochi-1.5.0-macos-arm64.tar.gz) · [Intel](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.5.0/QuotaMochi-1.5.0-macos-x86_64.tar.gz) | Native WKWebView desktop app (`QuotaMochi.app`) and `aqd` CLI |
| Linux x86-64 | [Archive](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.5.0/QuotaMochi-1.5.0-linux-x86_64.tar.gz) | Native WebKitGTK desktop GUI (`quotamochi`), `aqd` CLI, `.desktop` launcher, and `install.sh` |

[Release notes](https://github.com/lexingtonhibiki/quotamochi/releases/tag/v1.5.0) · [SHA-256 checksums](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.5.0/SHA256SUMS.txt)

> The legacy terminal dashboard (`ai-quota-tui`) was retired in `v1.5.0` in favor of the cross-platform native desktop GUI (`QuotaMochi.app` on macOS, `quotamochi` on Linux) and `aqd quota query --format table`.

### Quick start

**Windows**

1. Install QuotaMochi (10-language setup wizard) and open **Accounts → Open demo** to explore without a key, or choose **Connect from this computer** / **Add account** for your own sources.
2. In **Theme**, preview **Narrow**, **Expanded**, **Expanded + monthly**, or the **72px Borderless Orb** in the left-anchored live preview, then choose **Apply and open widget**.
3. With auto-dodge enabled, hold **Left Ctrl + Left Alt** over the widget to interact, drag to any screen edge to dock, and use **Settings → Updates** for 1-click SHA-256 verified upgrades. [Windows guide](docs/native-user-guide.en.md)

**macOS & Linux**

```sh
# macOS (replace arm64 with x86_64 on Intel)
tar -xzf QuotaMochi-1.5.0-macos-arm64.tar.gz
open QuotaMochi.app
./aqd quota query --format table

# Linux x86-64 (requires WebKitGTK 4.1 & GTK 3)
tar -xzf QuotaMochi-1.5.0-linux-x86_64.tar.gz
./quotamochi
./aqd quota query --format table
```

## What makes it useful

- **C1 Asymmetric Command Cockpit.** A top 3-zone intelligence band (Tightest/Blocked + Best Available twin hero, Burn Watch radar, and At-a-Glance micro tray) sits over a resizable independent-scroll split cockpit pairing a color-coded Ledger with Chromatic Adaptive Telemetry charts, unified Credit Pools, custom frosted right-click menus, and top-right frosted toasts.
- **Ultra-lightweight Windows HUD & 72px Borderless SDF Orb.** Pure native Rust + egui drives the tray, floating widget (`< 5 MiB` resident widget RAM, near-zero idle CPU via equilibrium-sleeping spring physics — verifiable with [verify-native.ps1](scripts/verify-native.ps1)), and a crisp per-pixel alpha `72px` SDF floating orb whose single-gauge arc strictly matches the center percentage with subtle multi-account orbit pearls. The WebView2 cockpit and optional OpenAI browser sync launch on demand in isolated hosts and exit when closed.
- **Left-Anchored Theme Studio & 10 Languages.** Preview layouts live on the left beside 6 balanced presets (**Paper**, **Terracotta**, **Graphite**, **Dusk**, **Jade**, **High contrast**), editable per-account/per-group widget short names, and full localization across **10 languages** (`zh-CN`, `zh-TW`, `en`, `ja`, `ko`, `ru`, `de`, `fr`, `es`, `pt-BR`) — including the 10-language Windows installer and zero-tofu lazy Windows font loading.
- **Unified Subscriptions, Balances, & Custom Credit Pools.** Track `5h`/`1w`/`1m` windows alongside built-in and user-defined custom credit pools (`aqd credits pool add`) with expiry lot timelines, deduction order, and optional File/HTTP/CLI Harness auto-collection — never fabricating missing totals or expiry dates.
- **AI Agent Quota Broker (`aqd`).** Lock-free read-only `aqd quota query` evaluates conjunctive availability across all windows (including hidden `1m` limits), ranks accounts by soonest reset, and includes expiring credit pools — paired with a 1-click copyable scheduling prompt in **Settings → AI Agent CLI**.
- **Formally Verified Core & Safe Lifecycle.** Core availability, credit-pool conservation, scheduler staleness/backoff, lifecycle isolation, and hover-invariant widget geometry are proven in pure Lean 4.16.0 (`formal/` — 65 theorems, 0 `sorry`). Uninstalling on Windows safely cleans app-owned `webview2/`, `openai-browser/`, `credit-browsers/`, and `updates/` directories while leaving system browsers and CLI logins untouched.

![Balanced two-column Overview in light theme: quota ledger with reset countdowns on the left, usage trend chart and unified Credit Pools & Balances card on the right](assets/demo/overview-en.png)

<details>
<summary>Preview layouts and effects in Theme</summary>

![Theme Studio in Graphite Dark with a 1:1 live floating widget preview including the credit-pool strip and consumption effect controls](assets/demo/studio-en.png)

</details>

## Supported sources

| Source | What you see | How it connects |
| --- | --- | --- |
| Claude Code (Pro / Max) | 5-hour and weekly subscription windows | Official `statusLine` push hook via `aqd claude-code install` (zero API polling; preserves existing statusline with `--forward`) |
| ChatGPT / Codex (Plus · Pro · Team) | Shared 5-hour (Plus), weekly (Plus/Pro), and monthly windows plus optional credits | Official `codex` CLI sign-in or separate `CODEX_HOME` profiles (`>= 60s` poll floor) |
| Google AI · Antigravity (Pro / Ultra) | Gemini and Other model quota groups plus AI Credits | Official `agy` CLI (`agy usage --json`, `>= 300s` poll floor, automatic `auth_expired` backoff recovery) |
| OpenCode Go | 5-hour, weekly, and monthly windows with separate rows per account | Existing OpenCode credentials or an API key |
| OpenDesign | Coding Plan credit windows as percentages | Browser authorization or a usage-enabled Control Key |
| DeepSeek API | API balances by currency | DeepSeek API key or environment variable |
| Command Code | Subscription windows and reported credit balances | Command Code Studio key |
| OpenAI API Credits | Credit grants and expiry lots (USD) | Isolated read-only WebView2 browser sync (no API key) or manual record |
| WorkBuddy | Plan, check-in, and add-on credit lots (`workbuddy.ai` / `workbuddy.cn`) | Official console link with guided lot/balance recording or `aqd credits record` |
| Trae | Monthly Basic and Bonus Dollar Usage (USD, `trae.ai`) | Official console link with guided lot/balance recording or `aqd credits record` |
| Trae CN | Membership, reward, and add-on credit lots (Credits, `trae.cn`) | Official console link with guided lot/balance recording or `aqd credits record` |
| Custom source / credit pool | Custom quota windows, balances, or expiring credit lots | JSON file, HTTP endpoint, or executable ([QuotaSnapshot v1](contracts/quota-snapshot.v1.schema.json) / [CreditPoolSnapshot v1](contracts/credit-pool-snapshot.v1.schema.json)) |

Window and reset details depend on what each provider reports. WorkBuddy and Trae (International & CN) currently use official console links with guided lot/balance recording and `aqd credits record` (without browser auto-scraping). See connection details in the [Windows user guide](docs/native-user-guide.en.md).

## Integrations

- **Claude Code** pushes its official `5h` and `1w` readings into QuotaMochi via `aqd claude-code install`. [Setup and demo](integrations/claude-code/README.md)
- **OpenCode** uses `/quotamochi` to inspect saved Go quota or guide account setup. [Install the plugin](integrations/README.md#opencode)
- **Codex** uses the `codex-quota` skill to connect a local sign-in and inspect saved quota. [Install the plugin](integrations/README.md#codex)

[Agent routing & build your own integration](integrations/README.md#build-an-integration)

## AI Agent broker and automation

`aqd` acts as a lock-free local quota broker for shell scripts and AI coding agents: query conjunctive `5h`/`1w`/`1m` availability, route to the soonest-resetting account, register custom credit pools with optional File/HTTP/CLI harnesses, install the Claude Code hook, and edit display order or widget short names with stable JSON or table output.

```sh
./aqd quota query --windows 5h,1w --include-credits --sort reset --sort-window 1w --only-available --format json
./aqd quota query --windows 5h,1w,1m --format table
./aqd credits list --only-available --sort expiry --format table
./aqd credits pool add --id team-credits --name "Team Pool" --unit credit --scale 0 --file /abs/path/pool.json --json
./aqd claude-code install --json
./aqd display set-short-alias --item display:antigravity-local:gemini --short AG-G --json
```

Sample output of `./aqd quota query --format table` (synthetic data):

```text
TARGET                    STATE           5H   1W  NEXT RESET / UNBLOCK  AGE
------------------------  -------------  ---  ---  --------------------  ---
codex-local               ok             72%  64%  5h 1h40m              18s
opendesign-local          ok             22%  58%  5h 2h55m              18s
antigravity-local:gemini  ok             85%    -  5h 4h10m              24s
opencode-go               exhausted(5h)   0%  45%  unblock 5h 38m        18s

Summary: 3/4 available (0 stale) | Recommended: codex-local
```

### Ready-to-paste AI Agent prompt

Paste this into `AGENTS.md`, `CLAUDE.md`, or your agent system instructions (also available with 1-click copy in **Settings → AI Agent CLI** in all 10 languages):

```text
Before assigning or switching AI coding models/accounts, run the read-only command:
aqd quota query --windows 5h,1w --include-credits --sort reset --sort-window 1w --only-available --format json

Routing rules:
1. Pick only targets with available: true across ALL windows (including hidden 1m monthly limits), preferring the recommended target.
2. Among available targets, prefer accounts resetting soonest (earliest resetAt) to minimize wasted quota; break ties by higher remaining percentage.
3. Check creditPools for pools with urgency "soon" or "urgent" and consume expiring lots first on eligible tasks.
4. Never guess or fabricate quotas: if a target is stale, exhausted, or missing data, state so honestly and route to another available: true target.
```

Run `aqd` from the extracted or installed folder as `./aqd` on macOS/Linux or `.\aqd.exe` in PowerShell (or bare `aqd` when on `PATH`). See [CLI examples](docs/native-user-guide.en.md#command-line).

## Lean 4 formal verification

Core QuotaMochi invariants are formally modeled and machine-checked in pure Lean 4.16.0 (`formal/`, zero Mathlib) across 5 verified modules (**65 / 65 audited theorems, 0 `sorry`, 0 custom axioms** verified by `formal/QuotaMochi/AxiomAudit.lean`):

- **Query Lattice (`QueryLattice.lean`, 13 theorems)**: conjunctive availability, projection invariance (hidden `1m` blockers), conservative exhausted-past-reset, blocking supremum with zero fabrication, and routing preorder soundness.
- **Credit Pools (`CreditPools.lean`, 14 theorems)**: exact integer minor-unit codec round-trips, `[effective, expiry)` half-open boundaries, D1..D61 daily check-in conservation & 31-lot overlap, post-expiry staleness, cross-unit draft isolation, and custom/harness pool domain safety.
- **Snapshot & Scheduler (`SnapshotScheduler.lean`, 15 theorems)**: snapshot validity preservation, ±300s clock-skew & TTL termination even at `MAX_REVISION`, tight stale boundary, external-login exponential backoff, idle zero-wakeup quiescence, and metadata-edit purity.
- **Lifecycle (`Lifecycle.lean`, 9 theorems)**: silent reader zero-focus-theft, Demo-mode zero side effects, generation-counter stale-event rejection, updater cancel recovery, and reparse-safe uninstall ordering.
- **Widget Geometry (`WidgetGeometry.lean`, 14 theorems)**: hover-invariant widget grid, zero-chasm credit footer hug, `72px` orb visual-semantic arc unity (`0% => 0` arc), and 60Hz critically-damped spring rest convergence.

The deterministic Lean oracle (`lake exe qm-oracle`) exports golden JSON vectors into `formal/vectors/*.v1.json`, checked offline by `cargo test -p quota-core --test formal_conformance --locked --offline`. See the [Formal Verification Architecture Plan](docs/formal-architecture-plan.md).

## Local data and updates

Account settings, normalized quota samples, credit pool records, and appearance settings stay strictly on your machine:

- **Windows**: `%LOCALAPPDATA%\AIQuotaDashboardNative` (pasted keys stored in Windows Credential Manager; uninstall cleans app-owned `webview2/`, `openai-browser/`, `credit-browsers/`, and `updates/` while keeping system browsers, CLI logins, and user files).
- **macOS**: `~/Library/Application Support/AIQuotaDashboardNative`
- **Linux**: `$XDG_DATA_HOME/AIQuotaDashboardNative` (defaults to `~/.local/share/AIQuotaDashboardNative`)
- **Custom profile**: set `AI_QUOTA_PROFILE_DIR=<absolute-path>` on any platform.

Environment-based credentials are referenced by variable name only. On Windows, **Settings → Updates** checks public GitHub releases and supports 1-click SHA-256 verified in-app updates.

## Build from source

Use Rust 1.92 or newer. On Windows, the main dashboard uses the WebView2 Runtime (with a localized download prompt if unavailable), while the floating widget, `72px` orb, and tray run purely natively via Rust + egui. macOS uses WKWebView; Linux uses WebKitGTK 4.1 + GTK 3 (`libwebkit2gtk-4.1-dev libgtk-3-dev`).

```powershell
# Windows
cargo test --locked --release --workspace
cargo build --locked --release -p ai-quota-native -p quotamochi-web-host -p aqd
New-Item -ItemType Directory -Path dist -Force
makensis installer/ai-quota-native.nsi
```

```sh
# macOS & Linux
cargo test --locked --release --workspace
cargo build --locked --release -p quotamochi-web-host -p aqd
```

If QuotaMochi helps you, a [GitHub star](https://github.com/lexingtonhibiki/quotamochi) helps other people find it. Bug reports and feature ideas are welcome in [Issues](https://github.com/lexingtonhibiki/quotamochi/issues).

[Apache-2.0 license](LICENSE) · [Third-party notices](THIRD-PARTY-NOTICES.txt)
