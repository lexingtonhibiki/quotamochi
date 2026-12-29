<p align="center"><img src="assets/icon.png" alt="QuotaMochi icon" width="64" height="64"></p>
<h1 align="center">QuotaMochi</h1>
<p align="center"><strong>See which AI account has room and when its quota resets.</strong><br>A floating quota ledger for Windows, plus a terminal dashboard for Windows and Linux.</p>
<p align="center">
  <a href="https://github.com/lexingtonhibiki/quotamochi/releases/latest"><img alt="Latest GitHub release" src="https://img.shields.io/github/v/release/lexingtonhibiki/quotamochi?style=flat-square"></a>
  <a href="LICENSE"><img alt="Apache 2.0 license" src="https://img.shields.io/badge/license-Apache%202.0-326a8e?style=flat-square"></a>
  <a href="https://github.com/lexingtonhibiki/quotamochi/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/lexingtonhibiki/quotamochi?style=flat-square"></a>
</p>
<p align="center"><a href="#download">Download</a> · <a href="#supported-sources">Supported sources</a> · <a href="#integrations">Integrations</a> · <a href="#custom-sources-and-automation">Automation</a> · <a href="README.zh-CN.md">简体中文</a></p>

<p align="center"><img src="assets/demo/afterglow-en.gif" alt="Afterglow consumption preview on the dark narrow floating widget, showing live quota drops, reset countdowns, and the compact credit-pool strip."></p>

**One glance for the next reset. One click for the trend.** Keep the accounts you use beside your editor. Open Overview to compare their usage, then return to the compact widget. All screenshots use sample data.

## Download

| Platform | v1.4.0 | Included |
| --- | --- | --- |
| Windows x86-64 | [Installer](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.4.0/QuotaMochi-1.4.0-windows-x86_64-setup.exe) | Desktop dashboard, floating window, system tray, terminal dashboard, and [aqd](#custom-sources-and-automation) |
| Linux x86-64 | [Archive](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.4.0/QuotaMochi-1.4.0-linux-x86_64.tar.gz) | Terminal dashboard and aqd, tested on Ubuntu 22.04 with glibc 2.35 |

[Release notes](https://github.com/lexingtonhibiki/quotamochi/releases/tag/v1.4.0) · [SHA-256 checksums](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.4.0/SHA256SUMS.txt)

### Windows quick start

1. Install QuotaMochi and open **Accounts → Open demo** to explore without a key. For your own data, choose **Connect from this computer** or **Add account**.
2. In **Theme**, try **Narrow**, **Expanded**, **Expanded + monthly**, or **Ball**. Choose **Afterglow** to see the portion just spent, then select **Apply and open widget**.
3. With auto-dodge enabled, hold **Left Ctrl + Left Alt** over the widget to interact. Drag it to any screen edge to tuck it away. Click the handle to bring it back.

The installer supports English, Simplified Chinese, and Traditional Chinese. Change the app language under **Settings**. Upgrades reuse the existing installation directory and profile. [Windows guide](docs/native-user-guide.en.md)

### Linux quick start

```sh
tar -xzf QuotaMochi-1.4.0-linux-x86_64.tar.gz
cd QuotaMochi-1.4.0-linux-x86_64
./ai-quota-tui --demo --once
./aqd source discover --json
```

Run `./ai-quota-tui` for the interactive terminal dashboard. Use `./aqd --help` for connection options.

## What makes it useful

- **A ledger that fits beside your work.** Choose which accounts, model groups, and credit pools stay visible. Resize and pin the widget, fold the monthly column, or tuck the widget into any screen edge. Auto-dodge lets the pointer reach the window underneath; hold Left Ctrl + Left Alt over the widget to interact.
- **Unified subscriptions, balances, and credit pools.** Compare 5h, 1w, and 1m windows side by side with compact reset countdowns, and track expiring credit lots alongside them — showing nearest expiry dates, deduction order, and clear staleness labels without fabricating unknown balances. Dashboard, widget, and terminal share the saved row order.
- **Lightweight CLI quota broker (`aqd`).** Use `aqd quota query` to filter conjunctively available targets across `5h`/`1w`/`1m`, rank by soonest reset, and include credit pools, or manage credit lots with `aqd credits` in stable JSON or table output.
- **Resilient background refresh.** Compare usage over time with dashed forecast estimates, choose your consumption effect (Afterglow, Meteor, Embers, or Pixels), and let external CLI logins such as Antigravity automatically retry with backoff after `auth_expired` so they recover once you sign back in.
- **Overhauled native widget & tiny footprint.** Pure native Rust and egui draw the tray and floating widget (~3.5 MB Windows setup, low single-digit MB resident widget RAM, near-zero idle CPU — verifiable with [verify-native.ps1](scripts/verify-native.ps1)). The WebView2 main dashboard and optional OpenAI browser sync launch on demand in isolated hosts and exit when closed. Uninstalling cleans app-owned browser-data directories while leaving system browsers and CLI logins untouched.

![Balanced two-column Overview in light theme: quota ledger with reset countdowns on the left, usage trend chart and unified Credit Pools & Balances card on the right](assets/demo/overview-en.png)

<details>
<summary>Preview layouts and effects in Theme</summary>

![Theme Studio in Graphite Dark with a 1:1 live floating widget preview including the credit-pool strip and consumption effect controls](assets/demo/studio-en.png)

</details>

## Supported sources

| Source | What you see | How it connects |
| --- | --- | --- |
| OpenCode Go | 5-hour, weekly, and monthly windows, with separate rows for separate accounts | Existing OpenCode credentials or an API key |
| Codex | Reported rate-limit windows and optional credits | Existing Codex CLI sign-in or a separate `CODEX_HOME` profile |
| OpenDesign | Coding Plan credit windows as percentages | Authorize in the browser or enter a usage-enabled Control Key |
| Antigravity | Gemini and Other model quota groups you can show and sort independently | Signed-in Antigravity CLI |
| DeepSeek API | API balances by currency | DeepSeek API key |
| Command Code | Subscription windows and reported credit balances | Command Code Studio key |
| OpenAI API Credits | Credit grants and expiry lots (USD) | Isolated read-only browser sync (no API key) or manual record |
| WorkBuddy | Plan, check-in, and add-on credit lots (`workbuddy.ai` / `workbuddy.cn`) | Official console link with guided lot/balance recording or `aqd credits record` |
| Trae | Monthly Basic and Bonus Dollar Usage (USD, `trae.ai`) | Official console link with guided lot/balance recording or `aqd credits record` |
| Trae CN | Membership, reward, and add-on credit lots (Credits, `trae.cn`) | Official console link with guided lot/balance recording or `aqd credits record` |
| Custom source | Quota windows and balances your own tool provides | JSON file, HTTP endpoint, or executable |

Window and reset information depend on what each provider reports. See the connection options and account requirements in the [Windows user guide](docs/native-user-guide.en.md).

## Integrations

- **Claude Code** sends its 5h and 1w readings to the QuotaMochi ledger. [Setup and demo](integrations/claude-code/README.md)
- **OpenCode** uses `/quotamochi` to check saved Go quota or guide account setup. [Install the plugin](integrations/README.md#opencode)
- **Codex** uses the `codex-quota` skill to connect a local sign-in and check its saved quota. [Install the plugin](integrations/README.md#codex)

[Build your own integration](integrations/README.md#build-an-integration)

## Custom sources and automation

`aqd` acts as a lightweight local quota broker for shell scripts and AI agents: query conjunctive `5h`/`1w`/`1m` availability, route to the soonest-resetting account, inspect or record credit pools, manage accounts, and edit display order with stable JSON or table output. A custom source emits a [QuotaSnapshot v1](contracts/quota-snapshot.v1.schema.json) through a file, HTTP endpoint, or command; QuotaMochi validates the first reading before adding the source.

```sh
./aqd quota query --only-available --sort reset --sort-window 1w --json
./aqd quota query --windows 5h,1w,1m --format table
./aqd quota query --include-credits --json
./aqd credits list --format table
./aqd credits record --pool trae-ai-credits --remaining 14.50 --total 20.00 --json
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

Use `./aqd source templates --json`, `./aqd harness template ...`, and `./aqd display order --json` to connect custom sources and manage layout order. Run these commands from the extracted or installed folder as `./aqd` on Linux or `.\aqd.exe` in PowerShell (or bare `aqd` if added to `PATH`). See the [CLI examples](docs/native-user-guide.en.md#command-line).

## Local data and updates

Account settings, normalized quota samples, credit pool records, and appearance settings stay on your machine. Windows stores pasted provider keys in Credential Manager. Environment-based credentials are referenced by name. Quota requests go to the source you configure. Uninstalling on Windows removes app-owned `webview2/`, `openai-browser/`, and `credit-browsers/` directories alongside app settings and cache while leaving system browsers, existing CLI logins, and personal files untouched. The optional version check reads the public GitHub release tag and offers to open the release page.

## Build from source

Use Rust 1.92 or newer. Windows needs the MSVC C++ build tools and Windows SDK. The main window uses the WebView2 Runtime and falls back to the native view if it cannot start. The floating widget and tray use the native renderer independently. Linux needs a C compiler and system linker.

```powershell
cargo test --locked --release --workspace
cargo build --locked --release -p ai-quota-native -p quotamochi-web-host -p ai-quota-tui -p aqd
New-Item -ItemType Directory -Path dist -Force
makensis installer/ai-quota-native.nsi
```

```sh
cargo test --locked --release -p quota-core -p quota-storage -p quota-adapters -p aqd -p ai-quota-tui
cargo build --locked --release -p aqd -p ai-quota-tui
sh scripts/verify-linux.sh
```

If QuotaMochi helps you, a [GitHub star](https://github.com/lexingtonhibiki/quotamochi) helps other people find it. Bug reports and feature ideas are welcome in [Issues](https://github.com/lexingtonhibiki/quotamochi/issues).

[Apache-2.0 license](LICENSE) · [Third-party notices](THIRD-PARTY-NOTICES.txt)
