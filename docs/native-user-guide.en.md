# QuotaMochi on Windows

Open QuotaMochi from Start. Choose **Settings → Language** to switch the desktop between English and Simplified Chinese. The language setting stays with your local profile (`%LOCALAPPDATA%\AIQuotaDashboardNative\`, or `AI_QUOTA_PROFILE_DIR` for an isolated profile).

The resident system tray and floating widget are pure native Rust + egui (with no resident Chromium process). The main dashboard window and optional OpenAI API Credits read-only browser sync launch an on-demand isolated WebView2 host that exits when closed; if WebView2 cannot start, the main window falls back to the native view.

## Install & uninstall

Run the Windows setup wizard to install or upgrade in place while keeping your local profile. When uninstalling from Windows **Installed apps**, QuotaMochi removes its configuration (`quota.db`, `native-layout.json`, `credit-pools.json`), quota cache, stored app credentials, shortcuts, autostart entry, and app-owned `webview2/`, `openai-browser/`, and `credit-browsers/` directories (safely refusing symlinks or reparse points). System browsers, existing provider CLI logins, and unrelated user files are left untouched.

## Connect an account

- Choose **Accounts → Connect from this computer** to reuse supported sign-ins. If Codex or Antigravity lives in a custom location, choose its executable file in the account form. Use a separate Codex profile to track another Codex login.
- For **OpenCode Go**, create a personal key in the Console and select the workspace subscribed to Go or Go Plus. Add each login as a separate account. [Personal key instructions](https://opencode.ai/docs/console/api/#personal-api-keys)
- For **DeepSeek API**, paste a platform key or use `DEEPSEEK_API_KEY`, `DeepSeekAPIKey`, or `DeepSeekAPI` from your environment. For **Command Code**, use a Studio key or `COMMAND_CODE_API_KEY`. [DeepSeek API keys](https://platform.deepseek.com/api_keys) · [Command Code API keys](https://commandcode.ai/docs/studio#api-keys)
- For **OpenDesign**, choose **Authorize & connect**, then sign in, choose the workspace to track, and approve in your browser. If prompted, enter the code from QuotaMochi. It verifies quota and saves the connection automatically. **Other connection methods** accepts an existing quota grant. [OpenDesign usage](https://open-design.ai/help/billing/)
- **Antigravity**. Choose **Accounts → Connect from this computer** or add Antigravity directly. The [official CLI](https://antigravity.google/docs/cli/commands/usage/) (1.5.22 or later) reads usage with `agy usage --json`. Try the connection first. If the CLI reports that it is signed out, complete browser sign-in and refresh — no cookie or token is required. If a session later hits `auth_expired`, QuotaMochi automatically retries with exponential backoff (1m → 2m → 4m → 8m → 15m) and recovers once you sign back in. Choose the CLI executable in advanced settings for custom installations.
- In **Accounts → Add account → Custom source → Import from Agent**, copy the instructions for your agent. Paste the returned JSON or open its configuration file, then review and test the connection. The file, HTTP endpoint, or local command provides [QuotaSnapshot v1](../contracts/quota-snapshot.v1.schema.json) usage data.

### Credit pools & grants

Manage built-in credit pools from **Credit pools & balances** in Overview or **Accounts → Connect account → Credit pools & grants**. All credit pools are strictly read-only or user-recorded — QuotaMochi never checks in, claims, or spends credits on your behalf. Each pool lets you inspect expiry lots and deduction order, toggle floating-widget visibility, and query or record data via `aqd credits`.

- **OpenAI API Credits (`openai-credits`, USD)**: supports both **isolated read-only browser sync** and **Manual record**. Choose **Sign in & sync** to open a dedicated isolated WebView2 window (stored under `openai-browser/`, separate from your system browser), sign in to OpenAI Platform, and confirm your organization. Once enabled, QuotaMochi reads credit grants and expiry lots every 15 minutes with no API key required. Use **Pause auto-sync** / **Resume auto-sync** to pause polling without deleting your cached reading, or **Disconnect & clear session** to stop syncing and remove the dedicated browser session and cache.
- **WorkBuddy (`workbuddy-ai` / `workbuddy-cn`, Credits)**: switch between Global (`workbuddy.ai`) and China (`workbuddy.cn`), open the official credits console via **Open credits page**, and record plan, daily check-in, or top-up credit lots in the guided form or via `aqd credits record`. Browser auto-scraping is not currently enabled for WorkBuddy.
- **Trae (`trae-ai-credits`, USD) & Trae CN (`trae-cn-credits`, Credits)**: switch between Trae International (`trae.ai`, USD Dollar Usage with Basic Usage → Bonus Usage → On-Demand $3 increments) and Trae CN (`trae.cn`, integer Credits for membership, reward, and add-on lots). Switching regions resets incompatible drafts so integer credits and USD amounts are never mixed. Both editions provide official console links with guided lot/balance recording and `aqd credits record` (browser auto-scraping is not currently enabled).

## Keep the widget nearby

- **Open widget** opens the floating ledger. Click **…** to open the **Appearance & settings** tab in the main window. Use **Appearance** for themes and effects or **Settings** for the widget's visible entries, opacity, and input behavior. Choose **Back to widget** to return to its previous size and position. The widget's right-click menu also lets you rotate the theme or pause effects for an hour.
- **Auto-dodge** is the default on a new profile. It dims under the pointer and lets clicks reach the app below. **Hover to reveal** stays at about 10% opacity until the pointer enters and continues passing clicks through. Hold **Left Ctrl + Left Alt** over the widget to wake the controls until the pointer leaves. For a display-only widget, disable keyboard wake and restore clicks from the tray. Select **Don't show again** to remember your guide preference. You can reopen the guide under **Appearance & settings → Settings**.
- Drag a row to reorder it. Drag the toolbar to position the window or tuck it into an edge, and click the exposed handle to reopen it. Use the right-edge control to show or fold the monthly column when the selected accounts have monthly quotas.
- Quota tints follow remaining percentage. The default watch threshold is **30%**, and the urgent threshold is **10%**. Customize both thresholds and all three tints in **Quota colors & thresholds**. Account colors appear beside the name. Standalone balances keep their units and standard styling.

## Try the burn effect

Choose **Accounts → Try demo** to see sample quotas. Under **Appearance & settings → Appearance**, play a short sequence of three sample rates, choose a single speed, or drag the rate control to audition a specific speed. Changes update the preview immediately.

Choose the quota sampling interval under **Appearance & settings → Settings**. The range is 10–60 seconds and the default is 60 seconds. The burn lasts one sampling interval, up to the quota reset. A qualifying reading renews it, while a reading below the threshold or a failed refresh stops it. Provider rate limits can delay a request.

The countdown shows when the quota resets. An amber tick appears when the latest observed rate suggests the quota will run out before reset. Hover over the tick to see the rough estimate. Sensitivity sets the thresholds, and intensity controls spark brightness, count, and reach. At 150%, the sparks can fly past the widget's edges.

## Rotate themes

Under **Appearance & settings → Appearance**, the rotation controls switch to another selected theme every three days by default. Change the interval, choose the eligible presets, or select **Rotate now**. Each preset keeps its custom colors. Hover over a theme card to preview it. Under **Settings → Motion**, reduced motion switches themes immediately and uses static burn cues.

## Shared effect presets

Open **Effects → Customize effects & presets** in the **Appearance** section. Use **Export JSON** as a starting point and **Import JSON** to try a preset. The format is documented by the [effect preset schema](effect-preset.schema.json).

```json
{
  "version": 1,
  "intensity": 100,
  "sensitivity": 100,
  "particles": 24,
  "trailMillis": 680,
  "spread": 100,
  "gravity": 100,
  "style": "sparks",
  "colors": [[245, 181, 68], [255, 122, 47], [255, 59, 48]]
}
```

`colors` lists RGB values in order of increasing consumption rate. `spread` sets travel distance, `gravity` controls how sharply sparks fall, and `trailMillis` controls the trail length and fade. Choose `sparks`, `embers`, or `pixels`. The renderer accepts presets up to 8 KiB and applies only validated settings.

## Command line

`aqd.exe` shares the same profile directory as the desktop app and TUI (including `AI_QUOTA_PROFILE_DIR`).

### Querying quota & credit pools

- **`aqd quota query`**: evaluates saved observations read-only by default, applying **conjunctive availability** across the selected windows (defaults to `5h,1w`; pass `--windows 5h,1w,1m` or `--windows all` to include monthly — every evaluated window reported by a target must remain above 0% for `available: true`).
  - Filter with `--provider LIST`, `--account LIST`, `--target LIST`, `--only-available`, and `--strict-fresh` (treats stale snapshots as unavailable).
  - Rank with `--sort order|reset|remaining` and `--sort-window 5h|1w|1m` (for example, `--sort reset --sort-window 1w` prioritizes available targets whose weekly quota resets soonest).
  - Refresh selectively with `--max-age SECONDS` (refreshes only targets older than `SECONDS`) or `--refresh`, include balances/credits with `--include-balances` and `--include-credits`, and format with `--format json|table` (`--json` prints single-line JSON and cannot be combined with `--format table`).
- **`aqd credits list`**: inspects evaluated credit pools with `--provider LIST`, `--pool LIST`, `--only-available`, `--strict-fresh`, `--sort order|expiry|remaining`, `--format json|table`, and `--json`.
- **`aqd credits record`**: records, updates, or clears a built-in credit pool (`openai-credits`, `workbuddy-ai`, `workbuddy-cn`, `trae-ai-credits`, `trae-cn-credits`) using `--remaining`, `--total`, `--expires YYYY-MM-DD`, `--source`, `--scope`, `--org`, `--lot-json JSON`, `--widget true|false`, `--clear`, `--dry-run`, and `--json`.

```powershell
.\aqd.exe quota query --only-available --sort reset --sort-window 1w --json
.\aqd.exe quota query --windows 5h,1w,1m --format table
.\aqd.exe quota query --max-age 120 --include-credits --json
.\aqd.exe credits list --only-available --sort expiry --format table
.\aqd.exe credits record --pool trae-ai-credits --remaining 14.50 --total 20.00 --source plan_base --json
.\aqd.exe credits record --pool workbuddy-ai --remaining 2450 --total 4000 --expires 2026-08-01 --source checkin --json
```

### Desktop flags & profile management

```powershell
.\ai-quota-native.exe --widget-settings
.\ai-quota-native.exe --language en
.\ai-quota-native.exe --rotate-theme
.\ai-quota-native.exe --motion reduced
.\ai-quota-native.exe --export-effects .\effect.json
.\ai-quota-native.exe --import-effects .\effect.json
.\aqd.exe source templates --json
.\aqd.exe account list --json
.\aqd.exe display order --json
```

Account, credit pool, and appearance settings are stored on this device. The application sends quota requests to the sources you configure. **Settings → Check for updates** reads the release tag from GitHub and lets you open the release page.
