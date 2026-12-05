# QuotaMochi on Windows

Open QuotaMochi from Start. Choose **Appearance & settings → Settings → Language** to switch the desktop between English and Simplified Chinese. The language setting stays with your local profile.

## Connect an account

- Choose **Accounts → Connect local tools** to reuse supported sign-ins. If Codex or Antigravity lives in a custom location, choose its executable file in the account form. Use a separate Codex profile to track another Codex login.
- For **OpenCode Go**, create a personal key in the Console and select the workspace subscribed to Go or Go Plus. Add each login as a separate account. [Personal key instructions](https://opencode.ai/docs/console/api/#personal-api-keys)
- For **DeepSeek API**, paste a platform key or use `DEEPSEEK_API_KEY`, `DeepSeekAPIKey`, or `DeepSeekAPI` from your environment. For **Command Code**, use a Studio key or `COMMAND_CODE_API_KEY`. [DeepSeek API keys](https://platform.deepseek.com/api_keys) · [Command Code API keys](https://commandcode.ai/docs/studio#api-keys)
- For **OpenDesign**, choose **Authorize & connect**, then sign in, choose the workspace to track, and approve in your browser. If prompted, enter the code from QuotaMochi. It verifies quota and saves the connection automatically. **Other connection methods** accepts an existing quota grant. [OpenDesign usage](https://open-design.ai/help/billing/)
- For **Antigravity**, the app locates the official CLI. Sign in to the app or CLI, then choose **Test & connect Antigravity** to verify quota before saving. Install the official CLI if it is missing. If the CLI reports that you are signed out, open the official sign-in from the connection form. For a custom installation, select its CLI executable. [Google Antigravity sign-in](https://antigravity.google/docs/install/)
- In **Accounts → Add account → Custom source → Import from Agent**, copy the instructions for your agent. Paste the returned JSON or open its configuration file, then review and test the connection. The file, HTTP endpoint, or local command provides [QuotaSnapshot v1](../contracts/quota-snapshot.v1.schema.json) usage data.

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

Account and appearance settings are stored on this device. The application sends quota requests to the sources you configure. **About → Check for updates** reads the release tag from GitHub and lets you open the release page.
