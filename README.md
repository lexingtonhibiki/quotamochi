<p align="center"><img src="assets/icon.png" alt="QuotaMochi icon" width="64" height="64"></p>
<h1 align="center">QuotaMochi</h1>
<p align="center"><strong>See which AI account has room and when its quota resets.</strong><br>A floating quota ledger for Windows, plus a terminal dashboard for Windows and Linux.</p>
<p align="center">
  <a href="https://github.com/lexingtonhibiki/quotamochi/releases/latest"><img alt="Latest GitHub release" src="https://img.shields.io/github/v/release/lexingtonhibiki/quotamochi?style=flat-square"></a>
  <a href="LICENSE"><img alt="Apache 2.0 license" src="https://img.shields.io/badge/license-Apache%202.0-326a8e?style=flat-square"></a>
  <a href="https://github.com/lexingtonhibiki/quotamochi/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/lexingtonhibiki/quotamochi?style=flat-square"></a>
</p>
<p align="center"><a href="#download">Download</a> · <a href="#supported-sources">Supported sources</a> · <a href="#integrations">Integrations</a> · <a href="#custom-sources-and-automation">Automation</a> · <a href="README.zh-CN.md">Chinese</a></p>

<p align="center"><img src="assets/demo/afterglow-en.gif" alt="Afterglow preview. CX drops from 72% to 54% while its reset time stays visible."></p>

**One glance for the next reset. One click for the trend.** Keep the accounts you use beside your editor. Open Overview to compare their usage, then return to the compact widget. All screenshots use sample data.

## Download

| Platform | v1.3.0 | Included |
| --- | --- | --- |
| Windows x86-64 | [Installer](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.3.0/QuotaMochi-1.3.0-windows-x86_64-setup.exe) | Desktop dashboard, floating window, system tray, terminal dashboard, and [aqd](#custom-sources-and-automation) |
| Linux x86-64 | [Archive](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.3.0/QuotaMochi-1.3.0-linux-x86_64.tar.gz) | Terminal dashboard and aqd, tested on Ubuntu 22.04 with glibc 2.35 |

[Release notes](https://github.com/lexingtonhibiki/quotamochi/releases/tag/v1.3.0) · [SHA-256 checksums](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.3.0/SHA256SUMS.txt)

### Windows quick start

1. Install QuotaMochi and open **Accounts → Open demo** to explore without a key. For your own data, choose **Connect from this computer** or **Add account**.
2. In **Theme**, try **Narrow**, **Expanded**, **Expanded + monthly**, or **Ball**. Choose **Afterglow** to see the portion just spent, then select **Apply and open widget**.
3. With auto-dodge enabled, hold **Left Ctrl + Left Alt** over the widget to interact. Drag it to any screen edge to tuck it away. Click the handle to bring it back.

The installer supports English, Simplified Chinese, and Traditional Chinese. Change the app language under **Settings**. Upgrades reuse the existing installation directory and profile. [Windows guide](docs/native-user-guide.en.md)

### Linux quick start

```sh
tar -xzf QuotaMochi-1.3.0-linux-x86_64.tar.gz
cd QuotaMochi-1.3.0-linux-x86_64
./ai-quota-tui --demo --once
./aqd source discover --json
```

Run `./ai-quota-tui` for the interactive terminal dashboard. Use `./aqd --help` for connection options.

## What makes it useful

- **A ledger that fits beside your work.** Choose which accounts and model groups stay visible. Resize and pin the widget, fold the monthly column, or tuck the widget into any screen edge. Auto-dodge lets the pointer reach the window underneath. Hold Left Ctrl + Left Alt over the widget when you want to use its controls.
- **A consistent view across accounts.** Compare 5h, 1w, and 1m side by side with compact reset countdowns. Missing windows stay empty. API balances and optional credits have separate rows and preserve their original units. Dashboard, widget, and terminal share the saved row order.
- **Compare usage over time.** Select a row to inspect its history and reset time. Dashed forecasts are estimates. The monthly column has separate controls in Overview and the widget.
- **Choose how spending looks.** Afterglow shows the size of the drop. Meteor, Embers, and Pixels add motion at the edge of the bar. Preview a simulated drop without changing account history.
- **Keep only the widget running.** Rust and egui draw the widget. In a [Windows release build test](scripts/verify-native.ps1), peak private memory was **2.18 MiB** in the tray and **4.83 MiB** for the initial widget. The WebView2 dashboard runs separately and uses more memory while open. Returning to the widget closes its host.

![Overview comparing five-hour quota trends and reset times](assets/demo/overview-en.png)

<details>
<summary>Preview layouts and effects in Theme</summary>

![Dark theme with a live widget preview and four consumption styles](assets/demo/studio-en.png)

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
