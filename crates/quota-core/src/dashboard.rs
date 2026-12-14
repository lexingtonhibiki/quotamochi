use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    config::{StudioPreset, ThemeRotation, WidgetInputMode},
    display::{DisplayItemId, WindowKey},
    Account, Density, Status, Theme, Unit, ValueMode,
};

/// Version of the local main-window protocol, independent of Theme and QuotaSnapshot.
pub const API_VERSION: u8 = 1;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Page {
    Overview,
    Accounts,
    Settings,
    Theme,
}

impl Page {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Accounts => "accounts",
            Self::Settings => "settings",
            Self::Theme => "theme",
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Startup {
    pub api_version: u8,
    pub page: Page,
    pub language: String,
    pub width: u32,
    pub height: u32,
    pub profile: std::path::PathBuf,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub api_version: u8,
    pub id: u32,
    pub action: Action,
}

#[derive(Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Action {
    State,
    Refresh {
        account_id: Option<String>,
    },
    ShowWidget {
        ball: Option<bool>,
        dismiss_guide: bool,
    },
    SetDisplay {
        id: DisplayItemId,
        scope: Scope,
        enabled: bool,
        revision: u64,
    },
    MoveDisplay {
        id: DisplayItemId,
        anchor: DisplayItemId,
        before: bool,
        revision: u64,
    },
    SetPreference {
        preference: Preference,
    },
    ApplyTheme {
        preset: StudioPreset,
    },
    SetTheme {
        patch: ThemePatch,
    },
    SetAccountColor {
        account_id: String,
        color: Option<[u8; 3]>,
    },
    RotateTheme,
    AccountEditor {
        account_id: Option<String>,
        provider: Option<String>,
    },
    SaveAccount {
        draft: Box<AccountDraft>,
    },
    BrowseAccount {
        draft: Box<AccountDraft>,
        field: AccountFile,
    },
    StartConnection {
        draft: Box<AccountDraft>,
        method: Connection,
    },
    OpenApproval,
    CancelAccount,
    ConnectLocal,
    SetAccountEnabled {
        account_id: String,
        enabled: bool,
    },
    RemoveAccount {
        account_id: String,
    },
    OpenProviderHelp {
        provider: String,
    },
    SetDemo {
        enabled: bool,
    },
    CheckRelease,
    OpenProject,
    Background,
    ClearBackground,
    OpenRelease,
    ThemeFile {
        asset: ThemeAsset,
        export: bool,
    },
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    Global,
    Widget,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "key", content = "value", rename_all = "camelCase")]
pub enum Preference {
    SampleIntervalSeconds(u64),
    ShowMonthly(bool),
    WidgetShowMonthly(bool),
    WidgetShowReset(bool),
    WidgetShowBalances(bool),
    WidgetOpacity(u8),
    WidgetScale(u8),
    WidgetLayout(WidgetLayout),
    RecentUsage(bool),
    BurnEffect(bool),
    EffectIntensity(u8),
    EffectSensitivity(u16),
    EffectParticles(u8),
    EffectTrailMillis(u16),
    EffectSpread(u16),
    EffectGravity(u16),
    EffectStyle(ParticleStyle),
    EffectColors([[u8; 3]; 3]),
    WatchAt(u8),
    HealthyColor([u8; 3]),
    WatchColor([u8; 3]),
    UrgentColor([u8; 3]),
    Language(UiLanguage),
    Pinned(bool),
    SnapEnabled(bool),
    EdgeAutoHide(bool),
    WidgetInputMode(WidgetInputMode),
    WidgetKeyWake(bool),
    ReduceMotion(Option<bool>),
    CheckUpdatesOnStartup(bool),
    RotateEnabled(bool),
    RotateDays(u8),
    RotatePresets(Vec<StudioPreset>),
    DashboardFooter(bool),
    BackgroundOpacity(u8),
}

#[derive(Clone, Copy, Deserialize, Serialize)]
pub enum UiLanguage {
    #[serde(rename = "zh-CN")]
    Chinese,
    #[serde(rename = "en")]
    English,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetLayout {
    #[default]
    Narrow,
    Expanded,
    Monthly,
    Ball,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ParticleStyle {
    #[default]
    Sparks,
    Embers,
    Pixels,
    Trail,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemePatch {
    pub accent: Option<String>,
    pub background: Option<String>,
    pub surface: Option<String>,
    pub density: Option<Density>,
    pub value_mode: Option<ValueMode>,
    pub show_countdown: Option<bool>,
    pub low_threshold: Option<u8>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeAsset {
    Theme,
    Layout,
    Effects,
    Background,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CredentialKind {
    WindowsCredential,
    Environment,
    ProfilePath,
    LocalCodex,
    LocalOpenCodeGo,
    LocalOpenDesign,
    #[default]
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HarnessKind {
    #[default]
    None,
    Cli,
    Http,
    File,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountFile {
    CodexLogin,
    ProviderCli,
    HarnessJson,
    HarnessCli,
    AgentSource,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Connection {
    Codex,
    Antigravity,
    OpenDesign,
}

/// The editor projection deliberately omits secret material and stored credential targets.
#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AccountEditor {
    pub editing_id: Option<String>,
    pub id: String,
    pub alias: String,
    pub name: String,
    pub provider: String,
    pub custom_provider: String,
    pub enabled: bool,
    pub poll_seconds: String,
    pub ttl_seconds: String,
    pub base_url: String,
    pub cli_path: String,
    pub credential: CredentialKind,
    pub env_var: String,
    pub profile_path: String,
    pub has_saved_credential: bool,
    pub harness: HarnessKind,
    pub executable: String,
    pub args: String,
    pub url: String,
    pub auth_env: String,
    pub file: String,
}

/// Only accepted on requests originating from the trusted local main window.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AccountDraft {
    pub fields: AccountEditor,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub secret: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent_source: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HostMessage {
    Ready { owner: u64 },
    Request(Request),
    InvalidRequest { id: u32 },
    Closing { width: u32, height: u32 },
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Reply {
    Response {
        id: u32,
        result: Result<serde_json::Value, String>,
    },
    Focus {
        page: Page,
    },
    Close,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub api_version: u8,
    pub now: DateTime<Utc>,
    pub synthetic: bool,
    pub display_revision: u64,
    pub items: Vec<LedgerItem>,
    pub accounts: Vec<AccountStatus>,
    pub providers: Vec<Provider>,
    pub account_operation: AccountOperation,
    pub theme: Theme,
    pub appearance: Appearance,
    pub prefs: Preferences,
    pub updates: Updates,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerItem {
    pub id: DisplayItemId,
    pub account_id: String,
    pub kind: ItemKind,
    pub label: String,
    pub short: String,
    pub enabled: bool,
    pub widget: bool,
    pub color: Option<String>,
    pub status: Status,
    pub observed_at: Option<DateTime<Utc>>,
    pub retry_at: Option<DateTime<Utc>>,
    pub windows: Vec<QuotaWindow>,
    pub scalar: Option<Scalar>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemKind {
    Group,
    Balance,
    Other,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaWindow {
    pub key: WindowKey,
    pub label: String,
    pub pct: Option<f64>,
    pub reset_at: Option<DateTime<Utc>>,
    pub remaining_text: String,
    pub used_text: String,
    pub status: QuotaStatus,
    pub trend: Option<Trend>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub enum QuotaStatus {
    Unknown,
    Exhausted,
    Urgent,
    Watch,
    Good,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scalar {
    pub label: String,
    pub value: String,
    pub unit: Option<Unit>,
    pub text: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trend {
    pub points: Vec<(DateTime<Utc>, f64)>,
    pub forecast: Option<Vec<(DateTime<Utc>, f64)>>,
    pub exhaust_at: Option<DateTime<Utc>>,
    pub recent_used: f64,
    pub recent_seconds: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatus {
    pub account: Account,
    pub enabled: bool,
    pub editable: bool,
    pub status: Option<Status>,
    pub observed_at: Option<DateTime<Utc>>,
    pub retry_at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub code: String,
    pub method: ProviderMethod,
    pub help: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ProviderMethod {
    Key,
    Local,
    Auth,
    Custom,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountOperation {
    pub pending: bool,
    pub approval_code: Option<String>,
    pub notice: Option<Notice>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub kind: NoticeKind,
    pub text: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NoticeKind {
    Success,
    Error,
    Info,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DashboardComponent {
    Focus,
    Accounts,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Appearance {
    pub sample_interval_seconds: u64,
    pub show_monthly: bool,
    pub recent_usage: bool,
    pub burn_effect: bool,
    pub dashboard_footer: bool,
    pub background_opacity: Option<u8>,
    pub background_revision: u64,
    pub overview_sections: Vec<DashboardComponent>,
    pub effects: Effects,
    pub quota_colors: QuotaColors,
    pub widget: Widget,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Effects {
    pub intensity: u8,
    pub sensitivity: u16,
    pub particles: u8,
    pub trail_millis: u16,
    pub spread: u16,
    pub gravity: u16,
    pub style: ParticleStyle,
    pub colors: [[u8; 3]; 3],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaColors {
    pub watch_at: u8,
    pub healthy: [u8; 3],
    pub watch: [u8; 3],
    pub urgent: [u8; 3],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Widget {
    pub width: u32,
    pub height: u32,
    pub scale: u8,
    pub opacity: u8,
    pub show_reset: bool,
    pub show_balances: bool,
    pub show_monthly: bool,
    pub compact_ball: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    pub language: UiLanguage,
    pub pinned: bool,
    pub snap_enabled: bool,
    pub edge_auto_hide: bool,
    pub widget_input_mode: WidgetInputMode,
    pub widget_key_wake: bool,
    pub widget_guide_dismissed: bool,
    pub theme_rotation: ThemeRotation,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Updates {
    pub version: String,
    pub check_on_startup: bool,
    pub status: UpdateStatus,
}

#[derive(Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum UpdateStatus {
    Idle,
    Checking,
    Current,
    Available(String),
    Error(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json, to_value};

    #[test]
    fn scoped_month_columns_have_distinct_wire_keys() {
        for key in ["showMonthly", "widgetShowMonthly"] {
            let command = json!({
                "apiVersion": 1, "id": 7,
                "action": {"type": "setPreference", "preference": {"key": key, "value": true}}
            });
            assert_eq!(
                to_value(from_value::<Request>(command.clone()).unwrap()).unwrap(),
                command
            );
        }
        assert!(from_value::<Request>(json!({
            "apiVersion": 1, "id": 7, "action": {"type": "openNative", "view": "accounts"}
        }))
        .is_err());
    }

    #[test]
    fn write_only_key_is_not_part_of_an_account_editor_response() {
        let draft: AccountDraft = from_value(json!({
            "fields": {"provider": "deepseek", "credential": "windowsCredential"},
            "secret": "fixture-key-that-must-not-be-returned"
        }))
        .unwrap();
        assert_eq!(draft.secret, "fixture-key-that-must-not-be-returned");
        let response = to_value(draft.fields).unwrap();
        assert_eq!(response["credential"], "windowsCredential");
        assert!(response.get("secret").is_none());
    }
}
