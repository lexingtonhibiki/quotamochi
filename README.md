<p align="center"><img src="assets/icon.png" alt="QuotaMochi icon" width="64" height="64"></p>
<h1 align="center">QuotaMochi</h1>
<p align="center"><strong>See which AI account has room and when its quota resets.</strong><br>A floating quota ledger for Windows, plus a terminal dashboard for Windows and Linux.</p>
<p align="center">
  <a href="https://github.com/lexingtonhibiki/quotamochi/releases/latest"><img alt="Latest GitHub release" src="https://img.shields.io/github/v/release/lexingtonhibiki/quotamochi?style=flat-square"></a>
  <a href="LICENSE"><img alt="Apache 2.0 license" src="https://img.shields.io/badge/license-Apache%202.0-326a8e?style=flat-square"></a>
  <a href="https://github.com/lexingtonhibiki/quotamochi/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/lexingtonhibiki/quotamochi?style=flat-square"></a>
</p>
<p align="center"><a href="#download">Download</a> · <a href="#supported-sources">Supported sources</a> · <a href="#integrations">Integrations</a> · <a href="#custom-sources-and-automation">Automation</a> · <a href="README.zh-CN.md">Chinese</a></p>

![QuotaMochi's floating widget playing the burn effect in demo mode](assets/demo/widget-burn-en.gif)

*The widget demo uses sample quota readings.*

## Download

| Platform | v1.2.0 | Included |
| --- | --- | --- |
| Windows x86-64 | [Installer](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.2.0/QuotaMochi-1.2.0-windows-x86_64-setup.exe) | Desktop dashboard, floating window, system tray, terminal dashboard, and [aqd](#custom-sources-and-automation) |
| Linux x86-64 | [Archive](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.2.0/QuotaMochi-1.2.0-linux-x86_64.tar.gz) | Terminal dashboard and aqd, tested on Ubuntu 22.04 with glibc 2.35 |

[Release notes](https://github.com/lexingtonhibiki/quotamochi/releases/tag/v1.2.0) · [SHA-256 checksums](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.2.0/SHA256SUMS.txt)

### Windows quick start

1. Install QuotaMochi and open it from Start. Upgrading uses your existing installation directory and local profile. To switch languages, open **Appearance & settings → Settings → Language**.
2. Open **Accounts**. Choose **Connect local tools** to detect supported local sign-ins, **Add account** to add a source, or **Try demo** to try the widget with sample data.
3. Choose **Open widget**. Drag a row to reorder it. Click **…** to jump to **Appearance & settings** in the main window. Choose **Back to widget** to pick up where you left off.

The installer offers Simplified Chinese, Traditional Chinese, and English. The desktop includes a language selector and a customizable effects preview. [Windows user guide](docs/native-user-guide.en.md)

### Linux quick start

```sh
tar -xzf QuotaMochi-1.2.0-linux-x86_64.tar.gz
cd QuotaMochi-1.2.0-linux-x86_64
./ai-quota-tui --demo --once
./aqd source discover --json
```

Run `./ai-quota-tui` for the interactive terminal dashboard. Use `./aqd --help` for connection options.

## What makes it useful

- **A ledger that fits beside your work.** Choose which accounts and model groups stay visible. Resize and pin the widget, fold the monthly column, or tuck the widget into any screen edge. Auto-dodge lets the pointer reach the window underneath. Hold Left Ctrl + Left Alt over the widget when you want to use its controls.
- **A consistent view across accounts.** Compare 5h, 1w, and 1m side by side with compact reset countdowns. Missing windows stay empty. API balances and optional credits have separate rows and preserve their original units. Dashboard, widget, and terminal share the saved row order.
- **See consumption as it happens.** Hatching marks recent use, and higher consumption rates progress from embers to flame and a directional jet. Drag the speed control to preview the effect. The dashboard compares measured trends across accounts and shows reset times and estimates in each row’s details. [Effect presets](docs/native-user-guide.en.md#shared-effect-presets)
- **A tray app built to stay open.** The Windows desktop uses native Rust, egui, and a CPU renderer. The v1.2.0 Release profile measured about **2 MiB** of private memory in the tray, **5 MiB** for the widget, and **9 MiB** for the dashboard. The idle single-core CPU samples rounded to **0.000%** in all six tested states. [Profiling script](scripts/verify-native.ps1)

<details>
<summary>See the dashboard and appearance settings</summary>

**Dashboard**

![English Windows dashboard with sample quotas and a prominent Open floating widget button](assets/demo/dashboard-en.png)

**Appearance & settings**

![English appearance settings with live quota and effect previews](assets/demo/widget-settings-en.png)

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
| Custom source | Quota windows and balances your own tool provides | JSON file, HTTP endpoint, or executable |

Window and reset information depend on what each provider reports. See the connection options and account requirements in the [Windows user guide](docs/native-user-guide.en.md).

## Integrations

- **Claude Code** sends its 5h and 1w readings to the QuotaMochi ledger. [Setup and demo](integrations/claude-code/README.md)
- **OpenCode** uses `/quotamochi` to check saved Go quota or guide account setup. [Install the plugin](integrations/README.md#opencode)
- **Codex** uses the `codex-quota` skill to connect a local sign-in and check its saved quota. [Install the plugin](integrations/README.md#codex)

[Build your own integration](integrations/README.md#build-an-integration)

## Custom sources and automation

`aqd` lets shell scripts and agents discover sources, manage accounts, and edit the display order with stable JSON output. A custom source emits a [QuotaSnapshot v1](contracts/quota-snapshot.v1.schema.json) through a file, HTTP endpoint, or command. QuotaMochi validates the first reading before adding the source.

```sh
./aqd source templates --json
./aqd harness template --id my-tool --name "My Tool" --provider my-tool --json
./aqd display order --json
```

Run these commands from the extracted or installed folder as `./aqd` on Linux or `.\aqd.exe` in PowerShell. See the [CLI examples](docs/native-user-guide.en.md#command-line).

## Local data and updates

Account settings, normalized quota samples, and appearance settings stay on your machine. Windows stores pasted provider keys in Credential Manager. Environment-based credentials are referenced by name. Quota requests go to the source you configure. The optional version check reads the public GitHub release tag and offers to open the release page.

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
