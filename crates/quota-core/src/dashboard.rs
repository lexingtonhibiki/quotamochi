use std::ops::Deref;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    config::{Language, StudioPreset, ThemeRotation, WidgetInputMode},
    credits::{
        CreditLot, EvaluatedCreditPool, LotExpiry, PoolSyncConfig, PoolSyncState, PoolSyncStatus,
        ResolvedPoolSpec,
    },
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
    MoveAccount {
        account_id: String,
        anchor_account_id: String,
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
    SyncOpenaiGrant { interactive: bool },
    ConfigureOpenaiGrant { enabled: bool, widget: bool },
    SaveOpenaiGrant {
        total_cents: u32,
        remaining_cents: Option<u32>,
    },
    SyncCreditPool {
        pool_id: String,
        interactive: bool,
    },
    CancelCreditPoolSync {
        pool_id: String,
    },
    ConfigureCreditPool {
        pool_id: String,
        enabled: bool,
        widget: bool,
    },
    SaveManualCreditPool {
        pool_id: String,
        #[serde(default)]
        total_minor: Option<u64>,
        #[serde(default)]
        remaining_minor: Option<u64>,
        #[serde(default)]
        lots: Vec<ManualCreditLotInput>,
        #[serde(default)]
        clear: bool,
    },
    DisconnectCreditPool {
        pool_id: String,
        #[serde(default)]
        clear_record: bool,
    },
    OpenProviderHelp {
        provider: String,
    },
    SetDemo {
        enabled: bool,
    },
    CheckRelease,
    DownloadUpdate,
    CancelUpdate,
    InstallUpdate,
    OpenProject,
    OpenDataDir,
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

pub type UiLanguage = Language;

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

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct GroupShortName {
    pub id: DisplayItemId,
    pub label: String,
    pub short_name: String,
    pub default_short: String,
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
    #[serde(default)]
    pub short_name: String,
    #[serde(default)]
    pub short_name_default: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub group_short_names: Vec<GroupShortName>,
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
pub struct OpenaiSync {
    pub enabled: bool,
    pub pending: bool,
    pub widget: bool,
    pub error: Option<String>,
}

/// Current organization grant or manual record. Never inferred from spend.
#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenaiGrant {
    #[serde(default)]
    pub automatic: bool,
    #[serde(default)]
    pub expires_on: Option<chrono::NaiveDate>,
    #[serde(default)]
    pub expiring_cents: Option<u32>,
    pub total_cents: u32,
    pub remaining_cents: Option<u32>,
    pub recorded_at: DateTime<Utc>,
}

impl OpenaiGrant {
    pub fn valid(&self) -> bool {
        (self.total_cents > 0 || self.automatic)
            && self.remaining_cents.is_none_or(|v| v <= self.total_cents)
            && (!self.automatic || self.remaining_cents.is_some())
            && self.expiring_cents.is_none_or(|v| v <= self.remaining_cents.unwrap_or(0))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManualCreditLotInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_minor: Option<u64>,
    pub remaining_minor: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received_on: Option<NaiveDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_on: Option<NaiveDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub perpetual: bool,
}

impl ManualCreditLotInput {
    pub fn into_credit_lot(
        self,
        default_tz_offset_minutes: Option<i32>,
    ) -> Result<CreditLot, &'static str> {
        if self.perpetual && (self.expires_on.is_some() || self.expires_at.is_some()) {
            return Err("INVALID_LOT_EXPIRY");
        }
        if self.expires_on.is_some() && self.expires_at.is_some() {
            return Err("INVALID_LOT_EXPIRY");
        }
        let expiry = if let Some(at) = self.expires_at {
            LotExpiry::At { at }
        } else if let Some(date) = self.expires_on {
            LotExpiry::Date {
                date,
                tz_offset_minutes: default_tz_offset_minutes,
            }
        } else if self.perpetual {
            LotExpiry::Perpetual
        } else {
            LotExpiry::Unknown
        };
        let lot = CreditLot {
            lot_id: crate::credits::sanitize_text(self.lot_id.as_deref(), 64),
            source: crate::credits::sanitize_text(self.source.as_deref(), 48),
            scope: crate::credits::sanitize_text(self.scope.as_deref(), 64),
            total_minor: self.total_minor,
            remaining_minor: self.remaining_minor,
            received_on: self.received_on,
            effective_at: None,
            expiry,
        };
        lot.validate()?;
        Ok(lot)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreditPoolView {
    pub enabled: bool,
    pub widget: bool,
    pub pending: bool,
    pub sync_status: PoolSyncStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub custom: bool,
    #[serde(default)]
    pub has_harness: bool,
    #[serde(flatten)]
    pub evaluated: EvaluatedCreditPool,
}

impl CreditPoolView {
    pub fn from_parts(
        evaluated: EvaluatedCreditPool,
        config: &PoolSyncConfig,
        sync_state: &PoolSyncState,
    ) -> Self {
        Self {
            enabled: config.enabled,
            widget: config.widget,
            pending: sync_state.pending,
            sync_status: sync_state.status,
            error: sync_state.error.clone(),
            custom: false,
            has_harness: false,
            evaluated,
        }
    }

    pub fn from_spec(
        spec: &ResolvedPoolSpec,
        evaluated: EvaluatedCreditPool,
        config: &PoolSyncConfig,
        sync_state: &PoolSyncState,
    ) -> Self {
        Self {
            enabled: config.enabled,
            widget: config.widget,
            pending: sync_state.pending,
            sync_status: sync_state.status,
            error: sync_state.error.clone(),
            custom: spec.custom,
            has_harness: spec.harness.is_some(),
            evaluated,
        }
    }
}

impl Deref for CreditPoolView {
    type Target = EvaluatedCreditPool;

    fn deref(&self) -> &Self::Target {
        &self.evaluated
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub openai_sync: OpenaiSync,
    pub openai_grant: Option<OpenaiGrant>,
    pub credit_pools: Vec<CreditPoolView>,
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
    pub color: String,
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDownload {
    pub tag: String,
    pub downloaded: u64,
    pub total: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum UpdateStatus {
    Idle,
    Checking,
    Current,
    Available(String),
    Downloading(UpdateDownload),
    Verifying(String),
    Ready(String),
    Installing(String),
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

    #[test]
    fn credit_pool_actions_and_flat_view_wire_round_trip() {
        use crate::credits::{build_manual_snapshot, evaluate_pool, TRAE_CN_POOL_ID};

        let save_cmd = json!({
            "apiVersion": 1,
            "id": 9,
            "action": {
                "type": "saveManualCreditPool",
                "poolId": "trae-cn-credits",
                "totalMinor": 4000,
                "remainingMinor": 3200,
                "lots": [{
                    "source": "membership",
                    "remainingMinor": 3200,
                    "expiresOn": "2027-01-31"
                }]
            }
        });
        let req: Request = from_value(save_cmd).unwrap();
        assert!(matches!(req.action, Action::SaveManualCreditPool { .. }));

        for action in [
            json!({"type": "syncCreditPool", "poolId": "openai-credits", "interactive": true}),
            json!({"type": "cancelCreditPoolSync", "poolId": "openai-credits"}),
            json!({"type": "configureCreditPool", "poolId": "workbuddy-ai", "enabled": false, "widget": true}),
            json!({"type": "disconnectCreditPool", "poolId": "openai-credits", "clearRecord": true}),
            json!({"type": "syncOpenaiGrant", "interactive": false}),
            json!({"type": "configureOpenaiGrant", "enabled": true, "widget": true}),
            json!({"type": "saveOpenaiGrant", "totalCents": 10000, "remainingCents": 7500}),
        ] {
            let parsed: Request = from_value(json!({
                "apiVersion": 1,
                "id": 10,
                "action": action,
            }))
            .unwrap();
            assert_eq!(parsed.id, 10);
        }

        let now: DateTime<Utc> = "2026-12-29T12:00:00Z".parse().unwrap();
        let snap =
            build_manual_snapshot(TRAE_CN_POOL_ID, Some(4000), Some(3200), vec![], None, now)
                .unwrap();
        let eval = evaluate_pool(TRAE_CN_POOL_ID, Some(&snap), None, now, now.date_naive());
        let view = CreditPoolView::from_parts(
            eval,
            &PoolSyncConfig::default(),
            &PoolSyncState::default(),
        );
        let wire = to_value(&view).unwrap();
        assert_eq!(wire["poolId"], "trae-cn-credits");
        assert_eq!(wire["provider"], "trae-cn");
        assert_eq!(wire["enabled"], false);
        assert_eq!(wire["widget"], true);
        assert_eq!(wire["pending"], false);
        assert_eq!(wire["syncStatus"], "idle");
        assert_eq!(wire["remainingMinor"], 3200);
        assert_eq!(wire["remainingTextZh"], "3,200 积分");
        assert_eq!(wire["remainingTextEn"], "3,200 credits");
        assert_eq!(wire["freshness"], "manual");
        assert_eq!(wire["urgency"], "unknown");
        assert!(wire.get("evaluated").is_none());
        assert_eq!(from_value::<CreditPoolView>(wire).unwrap(), view);
    }

    #[test]
    fn updater_actions_and_status_wire_shapes_stay_backward_compatible() {
        for action_type in [
            "checkRelease",
            "openRelease",
            "downloadUpdate",
            "cancelUpdate",
            "installUpdate",
        ] {
            let wire = json!({
                "apiVersion": 1,
                "id": 11,
                "action": { "type": action_type }
            });
            let parsed: Request = from_value(wire.clone()).unwrap();
            assert_eq!(to_value(parsed).unwrap(), wire);
        }

        let cases = [
            (UpdateStatus::Idle, json!({"kind": "idle"})),
            (UpdateStatus::Checking, json!({"kind": "checking"})),
            (UpdateStatus::Current, json!({"kind": "current"})),
            (
                UpdateStatus::Available("v1.5.0".into()),
                json!({"kind": "available", "value": "v1.5.0"}),
            ),
            (
                UpdateStatus::Downloading(UpdateDownload {
                    tag: "v1.5.0".into(),
                    downloaded: 1_048_576,
                    total: Some(3_670_016),
                }),
                json!({
                    "kind": "downloading",
                    "value": { "tag": "v1.5.0", "downloaded": 1_048_576, "total": 3_670_016 }
                }),
            ),
            (
                UpdateStatus::Downloading(UpdateDownload {
                    tag: "v1.5.0".into(),
                    downloaded: 512_000,
                    total: None,
                }),
                json!({
                    "kind": "downloading",
                    "value": { "tag": "v1.5.0", "downloaded": 512_000, "total": null }
                }),
            ),
            (
                UpdateStatus::Verifying("v1.5.0".into()),
                json!({"kind": "verifying", "value": "v1.5.0"}),
            ),
            (
                UpdateStatus::Ready("v1.5.0".into()),
                json!({"kind": "ready", "value": "v1.5.0"}),
            ),
            (
                UpdateStatus::Installing("v1.5.0".into()),
                json!({"kind": "installing", "value": "v1.5.0"}),
            ),
            (
                UpdateStatus::Error("checksum mismatch".into()),
                json!({"kind": "error", "value": "checksum mismatch"}),
            ),
        ];
        for (status, expected) in cases {
            assert_eq!(to_value(status).unwrap(), expected);
        }
    }

    #[test]
    fn account_editor_short_names_and_open_data_dir_wire_round_trip() {
        let open_dir = json!({
            "apiVersion": 1,
            "id": 12,
            "action": { "type": "openDataDir" }
        });
        let parsed: Request = from_value(open_dir.clone()).unwrap();
        assert!(matches!(parsed.action, Action::OpenDataDir));
        assert_eq!(to_value(parsed).unwrap(), open_dir);

        let editor = AccountEditor {
            editing_id: Some("antigravity-local".into()),
            id: "antigravity-local".into(),
            alias: "Antigravity".into(),
            provider: "antigravity".into(),
            short_name: "AG".into(),
            short_name_default: "AG".into(),
            group_short_names: vec![
                GroupShortName {
                    id: DisplayItemId::group("antigravity-local", "gemini"),
                    label: "Gemini".into(),
                    short_name: "Gem".into(),
                    default_short: "Agy-G".into(),
                },
                GroupShortName {
                    id: DisplayItemId::group("antigravity-local", "others"),
                    label: "Others".into(),
                    short_name: "".into(),
                    default_short: "Agy-O".into(),
                },
            ],
            ..AccountEditor::default()
        };
        let wire = to_value(&editor).unwrap();
        assert_eq!(wire["shortName"], "AG");
        assert_eq!(wire["shortNameDefault"], "AG");
        assert_eq!(wire["groupShortNames"][0]["id"], "display:antigravity-local:gemini");
        assert_eq!(wire["groupShortNames"][0]["shortName"], "Gem");
        assert_eq!(wire["groupShortNames"][0]["defaultShort"], "Agy-G");

        let round_tripped: AccountEditor = from_value(wire).unwrap();
        assert_eq!(round_tripped.short_name, "AG");
        assert_eq!(round_tripped.group_short_names, editor.group_short_names);

        // Legacy AccountEditor JSON omitting shortName / groupShortNames still deserializes cleanly.
        let legacy: AccountEditor = from_value(json!({
            "id": "codex-local",
            "provider": "codex",
            "alias": "Codex"
        }))
        .unwrap();
        assert!(legacy.short_name.is_empty());
        assert!(legacy.short_name_default.is_empty());
        assert!(legacy.group_short_names.is_empty());
        assert!(to_value(&legacy).unwrap().get("groupShortNames").is_none());
    }

    #[test]
    fn move_account_provider_color_language_and_custom_pool_view_wire_round_trip() {
        use crate::{
            config::HarnessConfig,
            credits::{
                build_manual_snapshot_for, evaluate_pool_with_spec, CustomCreditPoolDefinition,
                ResolvedPoolSpec,
            },
        };

        let move_req = json!({
            "apiVersion": 1,
            "id": 15,
            "action": {
                "type": "moveAccount",
                "accountId": "antigravity-local",
                "anchorAccountId": "codex-local",
                "before": true,
                "revision": 7
            }
        });
        let parsed: Request = from_value(move_req.clone()).unwrap();
        assert!(matches!(parsed.action, Action::MoveAccount { .. }));
        assert_eq!(to_value(parsed).unwrap(), move_req);

        let lang_req = json!({
            "apiVersion": 1,
            "id": 16,
            "action": {
                "type": "setPreference",
                "preference": { "key": "language", "value": "ja" }
            }
        });
        let parsed_lang: Request = from_value(lang_req.clone()).unwrap();
        assert_eq!(to_value(parsed_lang).unwrap(), lang_req);

        let provider = Provider {
            id: "claude-code".into(),
            name: "Claude Code".into(),
            code: "CL".into(),
            color: "#D97757".into(),
            method: ProviderMethod::Local,
            help: true,
        };
        assert_eq!(to_value(&provider).unwrap()["color"], "#D97757");

        let now: DateTime<Utc> = "2026-12-30T12:00:00Z".parse().unwrap();
        let def = CustomCreditPoolDefinition {
            pool_id: "team-credits".into(),
            provider: "custom-credits".into(),
            label: "Team Credits".into(),
            short_label: "TCX".into(),
            unit: Unit::Credit,
            scale: 0,
            console_url: None,
            deduction_order: None,
            harness: Some(HarnessConfig::File {
                path: std::path::PathBuf::from(if cfg!(windows) {
                    r"C:\credits.json"
                } else {
                    "/tmp/credits.json"
                }),
            }),
            poll_seconds: 60,
            ttl_seconds: 600,
        };
        let spec = ResolvedPoolSpec::from(&def);
        let snap = build_manual_snapshot_for(&spec, Some(1000), Some(600), vec![], None, now).unwrap();
        let eval = evaluate_pool_with_spec(&spec, Some(&snap), None, now, now.date_naive());
        let view = CreditPoolView::from_spec(
            &spec,
            eval,
            &PoolSyncConfig::default(),
            &PoolSyncState::default(),
        );
        let wire = to_value(&view).unwrap();
        assert_eq!(wire["custom"], true);
        assert_eq!(wire["hasHarness"], true);
        assert_eq!(from_value::<CreditPoolView>(wire).unwrap(), view);
    }
}
