# QuotaMochi

A pocket-sized ledger for your AI usage limits. See how much you have left and when it resets without opening five dashboards.

[Download v1.0.0](https://github.com/lexingtonhibiki/quotamochi/releases/tag/v1.0.0) · [中文说明](README.zh-CN.md) · [Apache 2.0](LICENSE)

![QuotaMochi's compact floating ledger in demo mode](assets/widget.png)

## Get started

| Platform | Download | What runs |
| --- | --- | --- |
| Windows x86-64 | [Installer](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.0.0/QuotaMochi-1.0.0-windows-x86_64-setup.exe) | Dashboard, floating window, tray, terminal dashboard and `aqd` |
| Linux x86-64 | [tar.gz](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.0.0/QuotaMochi-1.0.0-linux-x86_64.tar.gz) | Terminal dashboard and `aqd`. Tested on Ubuntu 22.04 with glibc 2.35. |

[SHA-256 checksums](https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.0.0/SHA256SUMS.txt)

**Windows.** Open the dashboard and choose **账号与连接** (Accounts & connections). Connect an existing sign-in or select **查看演示** (View demo). Use **悬浮窗** (Floating window) to keep the ledger visible. The desktop UI is in Simplified Chinese. The installer also offers Traditional Chinese and English.

**Linux.** Extract the archive and open its folder:

```sh
./ai-quota-tui --demo --once
./aqd source discover --json
./aqd account list --json
```

For example, with `DEEPSEEK_API_KEY` set in your environment:

```sh
./aqd account add --provider deepseek --auth env --key-env DEEPSEEK_API_KEY --json
./ai-quota-tui --refresh
```

## What you can track

- Separate OpenCode Go accounts, Codex windows, OpenDesign coding-plan quotas, and Antigravity model groups. DeepSeek balances keep their original units.
- On Windows, pick which rows stay visible, hide the monthly column, and drag rows into order. Account colors identify the same account across desktop views.
- Add a source through a JSON file, an executable, or HTTPS. `aqd` validates the source before saving it. [Quota snapshot](contracts/quota-snapshot.v1.schema.json) · [Adapters](docs/native-adapters.md)

Profiles and cached readings stay in local SQLite. The app contacts configured providers to collect usage. Windows can store pasted secrets in Credential Manager. The optional update check reads the public GitHub release tag and opens the release page when requested.

## Build from source

Use Rust 1.92 or newer. Windows builds use the MSVC C++ tools and SDK. Linux builds use a C compiler and the system linker.

```powershell
# Windows
cargo test --locked --release --workspace
cargo build --locked --release -p ai-quota-native -p ai-quota-tui -p aqd
New-Item -ItemType Directory -Path dist -Force
makensis installer/ai-quota-native.nsi
```

```sh
# Linux
cargo test --locked --release -p quota-core -p quota-storage -p quota-adapters -p aqd -p ai-quota-tui
cargo build --locked --release -p aqd -p ai-quota-tui
sh scripts/verify-linux.sh
```

[Windows user guide](docs/native-user-guide.md) · [Display properties](docs/native-display.md) · [Layout and background images](docs/native-layout.md) · [Third-party notices](THIRD-PARTY-NOTICES.txt)
