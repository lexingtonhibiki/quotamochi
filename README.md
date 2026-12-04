<p align="center"><img src="assets/icon.png" alt="QuotaMochi icon" width="64" height="64"></p>
<h1 align="center">QuotaMochi</h1>
<p align="center"><strong>See which AI account has room and when its quota resets.</strong><br>A floating quota ledger for Windows, plus a terminal dashboard for Windows and Linux.</p>
<p align="center">
  <a href="https://github.com/lexingtonhibiki/quotamochi/releases/latest"><img alt="Latest GitHub release" src="https://img.shields.io/github/v/release/lexingtonhibiki/quotamochi?style=flat-square"></a>
  <a href="LICENSE"><img alt="Apache 2.0 license" src="https://img.shields.io/badge/license-Apache%202.0-326a8e?style=flat-square"></a>
  <a href="https://github.com/lexingtonhibiki/quotamochi/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/lexingtonhibiki/quotamochi?style=flat-square"></a>
</p>
<p align="center"><a href="#download">Download</a> · <a href="#supported-sources">Supported sources</a> · <a href="#integrations">Integrations</a> · <a href="#custom-sources-and-automation">Automation</a> · <a href="README.zh-CN.md">简体中文</a></p>

![Animated demo of the QuotaMochi floating window docking to the right edge and reopening](assets/demo/edge-dock.gif)

*Drag the title bar to any screen edge. The window folds into a small handle. Click it to restore the ledger to its previous size at the same spot along the edge. This demo uses sample data.*

## Download

| Platform | v1.1.0 | Included |
| --- | --- | --- |
| Windows x86-64 | [Installer](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.1.0/QuotaMochi-1.1.0-windows-x86_64-setup.exe) | Desktop dashboard, floating window, system tray, terminal dashboard, and [aqd](#custom-sources-and-automation) |
| Linux x86-64 | [Archive](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.1.0/QuotaMochi-1.1.0-linux-x86_64.tar.gz) | Terminal dashboard and aqd, tested on Ubuntu 22.04 with glibc 2.35 |

[Release notes](https://github.com/lexingtonhibiki/quotamochi/releases/tag/v1.1.0) · [SHA-256 checksums](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.1.0/SHA256SUMS.txt)

### Windows quick start

1. Install QuotaMochi and open it from Start. Upgrading uses your existing installation directory and local profile.
2. Open **账号与连接** (Accounts & connections). Choose **接入本机** to detect supported local sign-ins, **添加账号** to add a source, or **查看演示** to try it with sample data.
3. Choose **悬浮窗** to open the widget. Use its settings to select rows and set opacity. Drag a row handle to reorder it.

The desktop UI is in Simplified Chinese. The installer offers Simplified Chinese, Traditional Chinese, and English. [Windows user guide](docs/native-user-guide.md)

### Linux quick start

```sh
tar -xzf QuotaMochi-1.1.0-linux-x86_64.tar.gz
cd QuotaMochi-1.1.0-linux-x86_64
./ai-quota-tui --demo --once
./aqd source discover --json
```

Run `./ai-quota-tui` for the interactive terminal dashboard. Use `./aqd --help` for connection options.

## What makes it useful

- **A ledger that fits beside your work.** Choose which accounts and model groups stay visible. Resize the widget, adjust its opacity, pin it, or enable click-through. Fold the monthly column when you only need short-term limits.
- **A consistent view across accounts.** Compare 5h, 1w, and 1m side by side with compact reset countdowns. Missing windows stay empty. API balances and optional credits have separate rows and preserve their original units. Dashboard, widget, and terminal share the saved row order.
- **Recent consumption you can see.** Hatching marks quota used since the previous comparable reading. Optional particles highlight rapid consumption. The theme studio has light, dark, and high-contrast presets plus per-account colors and PNG backgrounds.
- **A tray app built to stay open.** The Windows desktop uses native Rust, egui, and a CPU renderer. The v1.1.0 Release profile measured about **2 MiB** of private memory in the tray, **8 MiB** for the widget, and **14 MiB** for the dashboard. The idle single-core CPU samples rounded to **0.000%** in all six tested states. [Profiling script](scripts/verify-native.ps1)

<details>
<summary>See the dashboard and theme studio</summary>

**Dashboard**

![Windows dashboard with sample quota windows, balances, and independent Antigravity groups](assets/demo/dashboard.png)

**Theme studio**

![Windows theme studio showing presets and a quota ledger preview](assets/demo/theme-studio.png)

</details>

## Supported sources

| Source | What you see | How it connects |
| --- | --- | --- |
| OpenCode Go | 5-hour, weekly, and monthly windows, with separate rows for separate accounts | Existing OpenCode credentials or an API key |
| Codex | Reported rate-limit windows and optional credits | Existing Codex CLI sign-in or a separate `CODEX_HOME` profile |
| OpenDesign | Coding Plan credit windows as percentages | Existing Vela sign-in or a usage-enabled Control Key |
| Antigravity | Gemini and Other model quota groups you can show and sort independently | Signed-in Antigravity CLI |
| DeepSeek API | API balances by currency | DeepSeek API key |
| Custom source | Quota windows and balances your own tool provides | JSON file, HTTP endpoint, or executable |

Window and reset information depend on what each provider reports. See the connection options and account requirements in the [adapter documentation](docs/native-adapters.md).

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

Run these commands from the extracted or installed folder as `./aqd` on Linux or `.\aqd.exe` in PowerShell. See the [CLI examples](docs/native-user-guide.md#6-aqd-配置命令), [display contract](docs/native-display.md), and [layout format](docs/native-layout.md).

## Local data and updates

Account settings, normalized quota samples, and appearance settings stay on your machine. Windows stores pasted provider keys in Credential Manager. Environment-based credentials are referenced by name. Quota requests go to the source you configure. The optional version check reads the public GitHub release tag and offers to open the release page.

## Build from source

Use Rust 1.92 or newer. Windows needs the MSVC C++ build tools and Windows SDK. Linux needs a C compiler and system linker.

```powershell
cargo test --locked --release --workspace
cargo build --locked --release -p ai-quota-native -p ai-quota-tui -p aqd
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
