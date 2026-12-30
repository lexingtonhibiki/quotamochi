//! Cross-platform standalone dashboard engine shared by the macOS and Linux
//! desktop GUI hosts, and unit-tested across all platforms (including Windows).

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use chrono::{DateTime, Local, NaiveDate, TimeDelta, Utc};
use quota_adapters::{antigravity, codex, local};
use quota_core::{
    config::{
        AccountConfig, CredentialRef, DataMode, HarnessConfig, Language, StudioColors,
        StudioPreset, ThemeRotation, WindowPrefs, DEFAULT_POLL_SECONDS, DESKTOP_POLL_RANGE,
    },
    credits::{
        self, CreditLot, CreditPoolSnapshot, CreditPoolStore, PoolSyncConfig,
        PoolSyncState, PoolSyncStatus, ResolvedPoolSpec, StoredCreditPool,
        CREDIT_POOL_SCHEMA_VERSION, OPENAI_CREDITS_POOL_ID, TRAE_AI_POOL_ID, TRAE_CN_POOL_ID,
        WORKBUDDY_AI_POOL_ID, WORKBUDDY_CN_POOL_ID,
    },
    dashboard::{
        self as api, AccountDraft, AccountEditor, Action, CreditPoolView, CredentialKind,
        DashboardComponent, GroupShortName, HarnessKind, ManualCreditLotInput, OpenaiGrant,
        ParticleStyle, Preference, Reply, Request, Startup, ThemePatch, API_VERSION,
    },
    display::{
        resolve_display_items, DisplayCatalog, DisplayConfig, DisplayEdit, DisplayItemId,
        DisplayMetric, DisplayScope, Placement, WindowKey,
    },
    format::{limit_text, percentage, provider_meta, ThemePreset},
    valid_id, Account, Batch, Limit, Meter, MeterKind, QuotaSnapshot, Reset, Source, Status, Theme,
    ValueMode,
};
use quota_storage::{AccountEdit, Storage};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[cfg_attr(windows, allow(dead_code))]
pub const SCHEME: &str = "quotamochi";
#[cfg_attr(windows, allow(dead_code))]
pub const START_URL: &str = "quotamochi://local/index.html";
#[cfg_attr(windows, allow(dead_code))]
pub const POLICY: &str = concat!(
    "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; ",
    "img-src 'self' data:; frame-ancestors 'none'; form-action 'none'; base-uri 'none'"
);
pub const REQUEST_LIMIT: usize = 64 * 1024;
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const LAYOUT_FILE: &str = "native-layout.json";
const CREDIT_STORE_FILE: &str = "credit-pools.json";
const LEGACY_OPENAI_SYNC_FILE: &str = "openai-sync.json";
const LEGACY_OPENAI_GRANT_FILE: &str = "openai-grant.json";
const RELEASE_SETTINGS_FILE: &str = "native-release.json";
const JSON_LIMIT: usize = 32 * 1024;
const AGENT_SOURCE_MAX_BYTES: usize = 32 * 1024;
const CHART_HOURS: i64 = 24;
const PACE_HOURS: i64 = 6;
const BUCKET_SECONDS: i64 = 15 * 60;

static ATOMIC_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

const PAPER: ThemePreset = ThemePreset {
    name: "纸白（亮色）",
    background: "#F6F4EF",
    surface: "#FFFFFF",
    accent: "#0F7B6C",
};

const PRESETS: [(StudioPreset, ThemePreset); 5] = [
    (StudioPreset::Paper, PAPER),
    (
        StudioPreset::Graphite,
        ThemePreset {
            name: "石墨",
            background: "#13171F",
            surface: "#1D232F",
            accent: "#7FA8D9",
        },
    ),
    (
        StudioPreset::Dusk,
        ThemePreset {
            name: "暮紫",
            background: "#191526",
            surface: "#241D36",
            accent: "#CCAEFF",
        },
    ),
    (
        StudioPreset::Jade,
        ThemePreset {
            name: "青焰",
            background: "#0B1A16",
            surface: "#122922",
            accent: "#34D89A",
        },
    ),
    (
        StudioPreset::HighContrast,
        ThemePreset {
            name: "高对比",
            background: "#000000",
            surface: "#0C0C0C",
            accent: "#3DE0CC",
        },
    ),
];

pub fn default_theme() -> Theme {
    Theme {
        background: PAPER.background.into(),
        surface: PAPER.surface.into(),
        accent: PAPER.accent.into(),
        low_threshold: 10,
        ..Theme::default()
    }
}

pub fn local_url(url: &str) -> bool {
    url.strip_prefix("https://quotamochi.local")
        .is_some_and(|path| path.starts_with('/'))
        || url
            .strip_prefix("quotamochi://local")
            .is_some_and(|path| path.starts_with('/'))
}

/// Strictly validates that `url` is an `https://` web URL safe to pass to an OS
/// URL opener (`open` on macOS, `xdg-open` on Linux).
pub fn validate_https_url(url: &str) -> Result<&str, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return Err("Invalid HTTPS URL.".into());
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`'))
    {
        return Err("URL contains invalid characters.".into());
    }
    let rest = trimmed
        .strip_prefix("https://")
        .ok_or_else(|| "Only https:// URLs are allowed.".to_owned())?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty()
        || authority.contains('@')
        || authority.starts_with('.')
        || authority.starts_with('-')
        || authority.contains('\\')
    {
        return Err("Invalid HTTPS host.".into());
    }
    let host = match authority.split_once(':') {
        Some((h, port)) => {
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return Err("Invalid HTTPS port.".into());
            }
            h
        }
        None => authority,
    };
    if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
    {
        return Err("Invalid HTTPS hostname.".into());
    }
    Ok(trimmed)
}

pub fn release_repository() -> String {
    option_env!("AQD_RELEASE_REPOSITORY")
        .and_then(quota_adapters::releases::repository)
        .or_else(|| quota_adapters::releases::repository(env!("CARGO_PKG_REPOSITORY")))
        .expect("valid workspace GitHub repository")
}

pub fn provider_help(provider: &str) -> Option<&'static str> {
    Some(match provider {
        "opencode-go" => "https://opencode.ai/console",
        "openai-credits" => "https://platform.openai.com/settings/organization/billing/credit-grants",
        "workbuddy" | "workbuddy-ai" => "https://www.workbuddy.ai/profile/plans-usage",
        "workbuddy-cn" => "https://www.workbuddy.cn/profile/plans-usage",
        "trae" | "trae-ai" | "trae-ai-credits" => "https://www.trae.ai/account-setting#usage",
        "trae-cn" | "trae-cn-credits" => "https://www.trae.cn/dashboard",
        "codex" => "https://developers.openai.com/codex/auth",
        "opendesign" => "https://open-design.ai/cloud/dashboard",
        "deepseek" => "https://platform.deepseek.com/api_keys",
        "command-code" => "https://commandcode.ai/studio/",
        "antigravity" => "https://antigravity.google/docs/getting-started?tab=cli",
        local::CLAUDE_CODE_PROVIDER => "https://docs.anthropic.com/en/docs/claude-code/statusline",
        _ => return None,
    })
}

pub trait SystemEffects: Send {
    fn open_https_url(&self, url: &str) -> Result<(), String>;
    fn open_directory(&self, dir: &Path) -> Result<(), String>;
}

#[cfg_attr(windows, allow(dead_code))]
#[derive(Default)]
pub struct OsSystemEffects;

impl SystemEffects for OsSystemEffects {
    fn open_https_url(&self, url: &str) -> Result<(), String> {
        let valid = validate_https_url(url)?;
        spawn_os_open(valid).map_err(|_| "Could not open the default browser.".into())
    }

    fn open_directory(&self, dir: &Path) -> Result<(), String> {
        if !dir.is_dir() {
            return Err("Local profile folder does not exist.".into());
        }
        let target = dir
            .to_str()
            .filter(|s| !s.is_empty() && !s.starts_with('-'))
            .ok_or_else(|| "Invalid profile directory path.".to_owned())?;
        spawn_os_open(target).map_err(|_| "Could not open the local profile folder.".into())
    }
}

#[cfg_attr(windows, allow(dead_code))]
fn spawn_os_open(target: &str) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let program = "xdg-open";
    #[cfg(windows)]
    let program = "cmd";

    #[cfg(not(windows))]
    {
        std::process::Command::new(program)
            .arg(target)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        Ok(())
    }
    #[cfg(windows)]
    {
        let _ = (program, target);
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "OsSystemEffects is for Unix targets",
        ))
    }
}

/// Async side-effects requested by `StandaloneCore::handle_action`, executed by
/// `unix_backend.rs` on its Tokio runtime outside the state mutex.
#[derive(Debug)]
pub enum DeferredWork {
    Refresh {
        account_id: Option<String>,
    },
    ReloadScheduler {
        refresh_account: Option<String>,
    },
    SetAccountEnabled {
        account_id: String,
        enabled: bool,
    },
    SetSampleInterval {
        seconds: u64,
    },
    CheckRelease {
        repo: String,
        current: String,
    },
    SyncCreditPoolHarness {
        pool_id: String,
        spec: Box<ResolvedPoolSpec>,
        harness: HarnessConfig,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EffectPreset {
    version: u8,
    intensity: u8,
    sensitivity: u16,
    particles: u8,
    trail_millis: u16,
    spread: u16,
    gravity: u16,
    style: ParticleStyle,
    colors: [[u8; 3]; 3],
}

impl Default for EffectPreset {
    fn default() -> Self {
        Self {
            version: 1,
            intensity: 100,
            sensitivity: 100,
            particles: 24,
            trail_millis: 680,
            spread: 100,
            gravity: 100,
            style: ParticleStyle::Sparks,
            colors: [[245, 181, 68], [255, 122, 47], [255, 59, 48]],
        }
    }
}

impl EffectPreset {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    fn validate(&self) -> Result<(), String> {
        if self.version != 1
            || self.intensity > 150
            || !(25..=300).contains(&self.sensitivity)
            || self.particles > 24
            || !(150..=1200).contains(&self.trail_millis)
            || !(30..=160).contains(&self.spread)
            || self.gravity > 180
        {
            return Err("Effect settings are out of range.".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct QuotaColors {
    watch_at: u8,
    healthy: [u8; 3],
    watch: [u8; 3],
    urgent: [u8; 3],
}

impl Default for QuotaColors {
    fn default() -> Self {
        Self {
            watch_at: 30,
            healthy: [18, 113, 99],
            watch: [167, 91, 8],
            urgent: [183, 49, 45],
        }
    }
}

impl QuotaColors {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct WidgetOptions {
    width: u32,
    height: u32,
    opacity: u8,
    accounts: Option<Vec<String>>,
    show_reset: bool,
    show_balances: bool,
    show_monthly: bool,
    scale: u8,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    compact_ball: bool,
}

impl Default for WidgetOptions {
    fn default() -> Self {
        Self {
            width: 224,
            height: 88,
            opacity: 100,
            accounts: None,
            show_reset: true,
            show_balances: true,
            show_monthly: false,
            scale: 100,
            compact_ball: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BackgroundSetting {
    png: PathBuf,
    opacity: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Appearance {
    version: u8,
    dashboard: Vec<DashboardComponent>,
    dashboard_footer: bool,
    recent_usage: bool,
    burn_effect: bool,
    sample_interval_seconds: u64,
    #[serde(skip_serializing_if = "EffectPreset::is_default")]
    effects: EffectPreset,
    #[serde(skip_serializing_if = "QuotaColors::is_default")]
    quota_colors: QuotaColors,
    show_monthly: bool,
    account_colors: BTreeMap<String, [u8; 3]>,
    widget: WidgetOptions,
    background: Option<BackgroundSetting>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            version: 1,
            dashboard: vec![DashboardComponent::Focus, DashboardComponent::Accounts],
            dashboard_footer: true,
            recent_usage: true,
            burn_effect: true,
            sample_interval_seconds: DEFAULT_POLL_SECONDS,
            effects: EffectPreset::default(),
            quota_colors: QuotaColors::default(),
            show_monthly: true,
            account_colors: BTreeMap::new(),
            widget: WidgetOptions::default(),
            background: None,
        }
    }
}

impl Appearance {
    fn validate(&self) -> Result<(), String> {
        self.effects.validate()?;
        if !DESKTOP_POLL_RANGE.contains(&self.sample_interval_seconds) {
            return Err("Sample interval must be between 10 and 60 seconds.".into());
        }
        if !(5..=99).contains(&self.quota_colors.watch_at) {
            return Err("Watch threshold must be between 5% and 99%.".into());
        }
        if self.version != 1 {
            return Err("Unsupported layout version.".into());
        }
        let components: HashSet<_> = self.dashboard.iter().collect();
        if components.is_empty() || components.len() != self.dashboard.len() {
            return Err("Overview must include unique components.".into());
        }
        if !(140..=720).contains(&self.widget.width)
            || !(44..=640).contains(&self.widget.height)
            || !(35..=100).contains(&self.widget.opacity)
            || ![90, 100, 115].contains(&self.widget.scale)
        {
            return Err("Widget dimensions or opacity out of range.".into());
        }
        if self.account_colors.keys().any(|id| !valid_id(id)) {
            return Err("Invalid account color ID.".into());
        }
        if let Some(bg) = &self.background {
            if bg.opacity > 35 {
                return Err("Background opacity must be 0–35%.".into());
            }
        }
        Ok(())
    }

    fn load(profile_dir: &Path) -> Self {
        let mut data = Vec::new();
        let Ok(file) = File::open(profile_dir.join(LAYOUT_FILE)) else {
            return Self::default();
        };
        if file
            .take(JSON_LIMIT as u64 + 1)
            .read_to_end(&mut data)
            .is_err()
            || data.len() > JSON_LIMIT
        {
            return Self::default();
        }
        let json = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&data);
        serde_json::from_slice::<Self>(json)
            .ok()
            .filter(|a| a.validate().is_ok())
            .unwrap_or_default()
    }

    fn save(&self, profile_dir: &Path) -> Result<(), String> {
        self.validate()?;
        write_json_atomic(&profile_dir.join(LAYOUT_FILE), self)
            .map_err(|_| "Could not save layout settings.".to_owned())
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ReleaseSettings {
    check_on_startup: bool,
}

impl ReleaseSettings {
    fn load(profile_dir: &Path) -> Self {
        let mut content = Vec::new();
        File::open(profile_dir.join(RELEASE_SETTINGS_FILE))
            .ok()
            .and_then(|file| file.take(2048).read_to_end(&mut content).ok())
            .and_then(|_| serde_json::from_slice::<Self>(&content).ok())
            .unwrap_or_default()
    }

    fn save(&self, profile_dir: &Path) -> Result<(), String> {
        write_json_atomic(&profile_dir.join(RELEASE_SETTINGS_FILE), self)
            .map_err(|_| "Could not save update settings.".to_owned())
    }
}

#[derive(Deserialize)]
struct LegacyOpenaiOptions {
    #[serde(default)]
    enabled: bool,
    #[serde(default = "default_true")]
    widget: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Default)]
struct UsageHistory(HashMap<String, Vec<QuotaSnapshot>>);

struct UsageTrend {
    points: Vec<(DateTime<Utc>, f64)>,
    recent_used: f64,
    recent_seconds: i64,
    exhaust_at: Option<DateTime<Utc>>,
    forecast: Option<(DateTime<Utc>, f64)>,
}

impl UsageHistory {
    fn load(observations: Vec<QuotaSnapshot>) -> Self {
        let mut history = Self::default();
        for observation in observations {
            history.record(&observation);
        }
        history
    }

    fn since(now: DateTime<Utc>) -> DateTime<Utc> {
        now - TimeDelta::hours(CHART_HOURS)
    }

    fn record(&mut self, snapshot: &QuotaSnapshot) {
        let Some(at) = snapshot.observed_at else {
            return;
        };
        if snapshot.status != Status::Healthy
            || snapshot.source == Source::Mock
            || !snapshot
                .meters
                .iter()
                .any(|meter| meter.kind != MeterKind::Balance)
        {
            return;
        }
        let entries = self.0.entry(snapshot.account.id.clone()).or_default();
        let bucket = at.timestamp().div_euclid(BUCKET_SECONDS);
        if entries
            .last()
            .and_then(|entry| entry.observed_at)
            .is_some_and(|last| last.timestamp().div_euclid(BUCKET_SECONDS) >= bucket)
        {
            return;
        }
        let since = Self::since(at);
        entries.retain(|entry| entry.observed_at.is_some_and(|time| time >= since));
        entries.push(snapshot.clone());
    }

    fn trend(
        &self,
        current: &QuotaSnapshot,
        meter: &Meter,
        previous: Option<&QuotaSnapshot>,
        now: DateTime<Utc>,
    ) -> Option<UsageTrend> {
        let at = current.observed_at?;
        if at > now || current.source == Source::Mock || meter.kind == MeterKind::Balance {
            return None;
        }
        let used = 100.0 - percentage(&meter.limit)?;
        let reset_at = match meter.reset {
            Reset::At { at } => Some(at),
            Reset::Unknown | Reset::None => None,
        };
        let since = Self::since(at);
        let mut points: Vec<_> = self
            .0
            .get(&current.account.id)
            .into_iter()
            .flatten()
            .chain(previous)
            .filter_map(|sample| {
                let time = sample.observed_at?;
                if time < since
                    || time >= at
                    || sample.status != Status::Healthy
                    || sample.source != current.source
                    || sample.account.provider != current.account.provider
                    || sample.account.id != current.account.id
                {
                    return None;
                }
                let observed = sample
                    .meters
                    .iter()
                    .find(|observed| observed.id == meter.id)?;
                same_window(meter, observed).then_some((time, 100.0 - percentage(&observed.limit)?))
            })
            .collect();
        points.sort_unstable_by_key(|point| point.0);
        points.dedup_by_key(|point| point.0);
        points.push((at, used));
        if let Some(index) = points
            .windows(2)
            .rposition(|pair| pair[1].1 + 0.01 < pair[0].1)
        {
            points.drain(..=index);
        }
        let pace_since = at - TimeDelta::hours(PACE_HOURS);
        let recent = &points[points.partition_point(|point| point.0 < pace_since)..];
        let (first_at, first_used) = recent[0];
        let recent_used = (used - first_used).max(0.0);
        let recent_seconds = (at - first_at).num_seconds();
        let forecast = reset_at.filter(|reset| *reset > now).and_then(|reset| {
            if current.status != Status::Healthy
                || used >= 100.0
                || now - at > TimeDelta::minutes(10)
                || recent.len() < 3
                || recent_seconds < BUCKET_SECONDS
                || recent_used < 0.5
                || (at - recent[recent.len() - 2].0) > TimeDelta::minutes(45)
            {
                return None;
            }
            let recent_rate = recent
                .iter()
                .rev()
                .take(3)
                .skip(1)
                .filter_map(|&(time, value)| {
                    let seconds = (at - time).num_seconds();
                    (seconds >= 5 * 60).then(|| (used - value) / seconds as f64)
                })
                .fold(recent_used / recent_seconds as f64, f64::max);
            let rate = 1.25 * recent_rate;
            let until_reset = (reset - at).num_seconds();
            let until_exhausted = ((100.0 - used) / rate).ceil() as i64;
            if until_exhausted < until_reset {
                let deadline = at.checked_add_signed(TimeDelta::try_seconds(until_exhausted)?)?;
                (deadline > now).then_some((deadline, 100.0))
            } else {
                Some((reset, (used + rate * until_reset as f64).min(100.0)))
            }
        });
        let exhaust_at = forecast.and_then(|(at, _)| (Some(at) != reset_at).then_some(at));
        Some(UsageTrend {
            points,
            recent_used,
            recent_seconds,
            exhaust_at,
            forecast,
        })
    }
}

fn same_window(left: &Meter, right: &Meter) -> bool {
    let same_reset = match (&left.reset, &right.reset) {
        (Reset::At { at: left }, Reset::At { at: right }) => left == right,
        (Reset::Unknown, Reset::Unknown) => true,
        _ => false,
    };
    let same_limit = match (&left.limit, &right.limit) {
        (Limit::Ratio { .. }, Limit::Ratio { .. }) => true,
        (
            Limit::Amount {
                unit: a, total: t, ..
            },
            Limit::Amount {
                unit: b, total: u, ..
            },
        ) => a == b && t == u,
        _ => false,
    };
    same_reset && same_limit && left.kind == right.kind
}

struct AccountNotice {
    kind: api::NoticeKind,
    text: String,
}

struct UpdatesState {
    settings: ReleaseSettings,
    status: api::UpdateStatus,
    latest_url: Option<String>,
}

pub struct StandaloneCore {
    profile_dir: PathBuf,
    storage: Storage,
    effects: Box<dyn SystemEffects>,
    theme: Theme,
    prefs: WindowPrefs,
    appearance: Appearance,
    configured_configs: Vec<AccountConfig>,
    configured_snapshots: HashMap<String, QuotaSnapshot>,
    previous_snapshots: HashMap<String, QuotaSnapshot>,
    usage_history: UsageHistory,
    display_config: DisplayConfig,
    demo_open: bool,
    mock_batch: Batch,
    demo_display: DisplayConfig,
    credit_store: CreditPoolStore,
    credit_sync_states: BTreeMap<String, PoolSyncState>,
    updates: UpdatesState,
    account_notice: Option<AccountNotice>,
    workbuddy_intl: bool,
}

impl StandaloneCore {
    #[cfg_attr(windows, allow(dead_code))]
    pub fn open(profile_dir: PathBuf, effects: Box<dyn SystemEffects>) -> Result<Self, String> {
        let auto_discover = std::env::var_os("AI_QUOTA_PROFILE_DIR").is_none();
        Self::open_with_options(profile_dir, effects, auto_discover)
    }

    pub fn open_with_options(
        profile_dir: PathBuf,
        effects: Box<dyn SystemEffects>,
        auto_discover: bool,
    ) -> Result<Self, String> {
        let mut storage = Storage::open(&profile_dir)?;
        let mut theme = storage.theme()?.unwrap_or_else(default_theme);
        let previous_prefs = storage.window_prefs()?;
        let mut configured_configs = storage.account_configs()?;
        if previous_prefs.is_none() && configured_configs.is_empty() && auto_discover {
            let discovered = discover_all_local(&configured_configs);
            if !discovered.is_empty() {
                storage.replace_account_configs(&discovered)?;
                configured_configs = discovered;
            }
        }
        let mut prefs = previous_prefs.unwrap_or(WindowPrefs {
            data_mode: DataMode::Configured,
            ..Default::default()
        });
        if prefs.data_mode != DataMode::Configured {
            prefs.data_mode = DataMode::Configured;
            storage.save_window_prefs(&prefs)?;
        }
        if prefs.theme_rotation.active.is_none() {
            let colors = StudioColors::from(&theme);
            let preset = PRESETS
                .iter()
                .find_map(|(id, preset)| {
                    (theme.background.eq_ignore_ascii_case(preset.background)
                        && theme.surface.eq_ignore_ascii_case(preset.surface)
                        && theme.accent.eq_ignore_ascii_case(preset.accent))
                    .then_some(*id)
                })
                .unwrap_or(StudioPreset::Personal);
            if preset == StudioPreset::Personal {
                prefs.theme_rotation.colors.insert(preset, colors);
            }
            prefs.theme_rotation.active = Some(preset);
            prefs.theme_rotation.restart(Utc::now());
            if theme.validate().is_err() {
                theme = default_theme();
            }
            storage.save_theme_and_window_prefs(&theme, &prefs)?;
        }

        let snapshots = storage.snapshots()?;
        let mut configured_snapshots = HashMap::new();
        let mut previous_snapshots = HashMap::new();
        for snap in snapshots {
            let id = snap.account.id.clone();
            if let Ok(Some(prev)) = storage.previous_snapshot(&id) {
                previous_snapshots.insert(id.clone(), prev);
            }
            configured_snapshots.insert(id, snap);
        }
        let now = Utc::now();
        let history_rows = storage
            .quota_history(UsageHistory::since(now))
            .unwrap_or_default();
        let usage_history = UsageHistory::load(history_rows);

        let appearance = Appearance::load(&profile_dir);
        let credit_store = load_credit_store(&profile_dir);
        let updates = UpdatesState {
            settings: ReleaseSettings::load(&profile_dir),
            status: api::UpdateStatus::Idle,
            latest_url: None,
        };

        let mock_batch = Batch::demo_at(now);
        let mut demo_display = DisplayConfig::default();
        demo_display.reconcile(&quota_adapters::display::catalog(
            &mock_batch.accounts,
            &demo_display,
        ));

        let saved_display = storage.display_config()?.unwrap_or_default();
        let visible_configured = build_configured_snapshots(&configured_configs, &configured_snapshots, now);
        let catalog = quota_adapters::display::catalog(&visible_configured, &saved_display);
        let display_config = storage.reconcile_display(&catalog)?;

        let workbuddy_intl = std::env::home_dir()
            .map(|home| home.join(".workbuddy-ai").is_dir())
            .unwrap_or(false);

        Ok(Self {
            profile_dir,
            storage,
            effects,
            theme,
            prefs,
            appearance,
            configured_configs,
            configured_snapshots,
            previous_snapshots,
            usage_history,
            display_config,
            demo_open: false,
            mock_batch,
            demo_display,
            credit_store,
            credit_sync_states: BTreeMap::new(),
            updates,
            account_notice: None,
            workbuddy_intl,
        })
    }

    pub fn profile_dir(&self) -> &Path {
        &self.profile_dir
    }

    pub fn configured_configs(&self) -> &[AccountConfig] {
        &self.configured_configs
    }

    pub fn sample_interval_seconds(&self) -> u64 {
        self.appearance.sample_interval_seconds
    }

    pub fn check_updates_on_startup(&self) -> bool {
        self.updates.settings.check_on_startup
    }

    pub fn startup(&self) -> Startup {
        Startup {
            api_version: API_VERSION,
            page: api::Page::Overview,
            language: self.prefs.language.code().to_owned(),
            width: self.prefs.dashboard_w.clamp(680, 3840),
            height: self.prefs.dashboard_h.clamp(520, 2160),
            profile: self.profile_dir.clone(),
        }
    }

    pub fn save_window_size(&mut self, width: u32, height: u32) {
        let width = width.clamp(680, 3840);
        let height = height.clamp(520, 2160);
        if self.prefs.dashboard_w != width || self.prefs.dashboard_h != height {
            self.prefs.dashboard_w = width;
            self.prefs.dashboard_h = height;
            let _ = self.storage.save_window_prefs(&self.prefs);
        }
    }

    pub fn on_snapshot_updated(&mut self, snapshot: &QuotaSnapshot) {
        let id = snapshot.account.id.clone();
        if let Some(prev) = self.configured_snapshots.get(&id).cloned() {
            if prev.status == Status::Healthy
                && snapshot.status == Status::Healthy
                && prev.observed_at < snapshot.observed_at
            {
                self.previous_snapshots.insert(id.clone(), prev);
            }
        }
        self.usage_history.record(snapshot);
        self.configured_snapshots.insert(id, snapshot.clone());
        let now = Utc::now();
        let visible = self.configured_visible_accounts(now);
        let catalog = quota_adapters::display::catalog(&visible, &self.display_config);
        if let Ok(reconciled) = self.storage.reconcile_display(&catalog) {
            self.display_config = reconciled;
        }
    }

    pub fn apply_release_check(
        &mut self,
        result: Result<quota_adapters::releases::Release, quota_adapters::releases::CheckError>,
    ) {
        match result {
            Ok(release) => {
                self.updates.latest_url = Some(release.url);
                self.updates.status = if release.update_available {
                    api::UpdateStatus::Available(release.tag)
                } else {
                    api::UpdateStatus::Current
                };
            }
            Err(err) => {
                self.updates.status =
                    api::UpdateStatus::Error(err.message_lang(self.prefs.language).to_owned());
            }
        }
    }

    pub fn apply_credit_pool_harness_result(
        &mut self,
        pool_id: &str,
        result: Result<CreditPoolSnapshot, &'static str>,
    ) {
        let now = Utc::now();
        let state = self
            .credit_sync_states
            .entry(pool_id.to_owned())
            .or_default();
        state.pending = false;
        state.last_attempt_at = Some(now);
        match result {
            Ok(snapshot) if snapshot.valid() && snapshot.pool_id == pool_id => {
                let entry = self
                    .credit_store
                    .pools
                    .entry(pool_id.to_owned())
                    .or_insert_with(|| StoredCreditPool {
                        config: default_pool_config(pool_id),
                        definition: None,
                        snapshot: None,
                    });
                entry.snapshot = Some(snapshot);
                if save_credit_store(&self.profile_dir, &self.credit_store).is_ok() {
                    state.status = PoolSyncStatus::Synced;
                    state.consecutive_failures = 0;
                    state.error = None;
                } else {
                    state.status = PoolSyncStatus::Offline;
                    state.consecutive_failures = state.consecutive_failures.saturating_add(1);
                    state.error = Some("Could not save credit pool settings.".into());
                }
            }
            Ok(_) | Err(_) => {
                state.status = PoolSyncStatus::ParseError;
                state.consecutive_failures = state.consecutive_failures.saturating_add(1);
                state.error = Some("Credit pool harness returned invalid data.".into());
            }
        }
    }

    pub fn decode_request(raw: &str) -> Result<Request, Option<u32>> {
        if raw.len() > REQUEST_LIMIT {
            return Err(None);
        }
        match serde_json::from_str::<Request>(raw) {
            Ok(req) if req.api_version == API_VERSION => Ok(req),
            Ok(req) => Err(Some(req.id)),
            Err(_) => {
                let id = serde_json::from_str::<Value>(raw)
                    .ok()
                    .and_then(|v| v.get("id")?.as_u64())
                    .and_then(|id| u32::try_from(id).ok());
                Err(id)
            }
        }
    }

    pub fn handle_raw_request(
        &mut self,
        raw: &str,
    ) -> Option<(Reply, Option<DeferredWork>)> {
        match Self::decode_request(raw) {
            Ok(req) => match self.handle_action(req.action) {
                Ok((value, deferred)) => Some((
                    Reply::Response {
                        id: req.id,
                        result: Ok(value),
                    },
                    deferred,
                )),
                Err(err) => Some((
                    Reply::Response {
                        id: req.id,
                        result: Err(err),
                    },
                    None,
                )),
            },
            Err(Some(id)) => Some((
                Reply::Response {
                    id,
                    result: Err("Invalid QuotaMochi dashboard request.".into()),
                },
                None,
            )),
            Err(None) => None,
        }
    }

    pub fn handle_action(
        &mut self,
        action: Action,
    ) -> Result<(Value, Option<DeferredWork>), String> {
        let mut deferred = None;
        let value = match action {
            Action::State => {
                self.reload_external_credit_store_if_changed();
                to_response(self.build_state())?
            }
            Action::Refresh { account_id } => {
                if self.demo_open {
                    self.mock_batch.refresh_demo(Utc::now());
                } else {
                    if let Some(ref id) = account_id {
                        if !self
                            .configured_configs
                            .iter()
                            .any(|cfg| cfg.account.id == *id)
                        {
                            return Err("Unknown account.".into());
                        }
                    }
                    deferred = Some(DeferredWork::Refresh { account_id });
                }
                Value::Null
            }
            Action::ShowWidget {
                ball: _,
                dismiss_guide,
            } => {
                if dismiss_guide && !self.prefs.widget_guide_dismissed {
                    self.prefs.widget_guide_dismissed = true;
                    self.storage.save_window_prefs(&self.prefs)?;
                }
                Value::Null
            }
            Action::SetDisplay {
                id,
                scope,
                enabled,
                revision,
            } => {
                let scope = match scope {
                    api::Scope::Global => DisplayScope::Global,
                    api::Scope::Widget => DisplayScope::Widget,
                };
                self.edit_display(
                    revision,
                    &DisplayEdit::SetEnabled {
                        item: id,
                        scope,
                        enabled,
                    },
                )?;
                Value::Null
            }
            Action::MoveDisplay {
                id,
                anchor,
                before,
                revision,
            } => {
                let placement = if before {
                    Placement::Before
                } else {
                    Placement::After
                };
                self.edit_display(
                    revision,
                    &DisplayEdit::Move {
                        item: id,
                        anchor,
                        placement,
                    },
                )?;
                Value::Null
            }
            Action::MoveAccount {
                account_id,
                anchor_account_id,
                before,
                revision,
            } => {
                let placement = if before {
                    Placement::Before
                } else {
                    Placement::After
                };
                self.edit_display(
                    revision,
                    &DisplayEdit::MoveAccount {
                        account_id,
                        anchor_account_id,
                        placement,
                    },
                )?;
                Value::Null
            }
            Action::SetPreference { preference } => {
                deferred = self.apply_preference(preference)?;
                Value::Null
            }
            Action::ApplyTheme { preset } => {
                self.apply_theme_preset(preset)?;
                Value::Null
            }
            Action::SetTheme { patch } => {
                self.patch_theme(patch)?;
                Value::Null
            }
            Action::SetAccountColor { account_id, color } => {
                let known = if self.demo_open {
                    self.mock_batch
                        .accounts
                        .iter()
                        .any(|s| s.account.id == account_id)
                } else {
                    self.configured_configs
                        .iter()
                        .any(|c| c.account.id == account_id)
                };
                if !known {
                    return Err("Unknown account.".into());
                }
                let mut next = self.appearance.clone();
                if let Some(rgb) = color {
                    next.account_colors.insert(account_id, rgb);
                } else {
                    next.account_colors.remove(&account_id);
                }
                next.save(&self.profile_dir)?;
                self.appearance = next;
                Value::Null
            }
            Action::RotateTheme => {
                self.rotate_theme()?;
                Value::Null
            }
            Action::AccountEditor {
                account_id,
                provider,
            } => to_response(self.load_editor(account_id.as_deref(), provider.as_deref())?)?,
            Action::SaveAccount { draft } => {
                let saved_id = self.save_account(*draft)?;
                deferred = Some(DeferredWork::ReloadScheduler {
                    refresh_account: Some(saved_id),
                });
                Value::Null
            }
            Action::BrowseAccount { .. } => {
                return Err(
                    "File picker dialogs are not enabled in this build; enter an absolute path directly."
                        .into(),
                );
            }
            Action::StartConnection { draft, method } => {
                let provider = draft.fields.provider.as_str();
                match method {
                    api::Connection::Codex if provider == "codex" => {
                        self.account_notice = Some(AccountNotice {
                            kind: api::NoticeKind::Info,
                            text: "Run `codex login` in your terminal, then click Test / Save."
                                .into(),
                        });
                    }
                    api::Connection::Antigravity if provider == antigravity::PROVIDER => {
                        self.account_notice = Some(AccountNotice {
                            kind: api::NoticeKind::Info,
                            text: "Run `agy auth login` in your terminal, then click Save and test."
                                .into(),
                        });
                    }
                    api::Connection::OpenDesign if provider == "opendesign" => {
                        if let Some(url) = provider_help("opendesign") {
                            let _ = self.effects.open_https_url(url);
                        }
                        self.account_notice = Some(AccountNotice {
                            kind: api::NoticeKind::Info,
                            text: "Approve quota access in your browser or set an environment variable."
                                .into(),
                        });
                    }
                    _ => return Err("Unsupported connection method.".into()),
                }
                Value::Null
            }
            Action::OpenApproval => {
                return Err("No pending browser approval.".into());
            }
            Action::CancelAccount => {
                self.account_notice = None;
                Value::Null
            }
            Action::ConnectLocal => {
                let added = self.connect_local_accounts()?;
                if added > 0 {
                    deferred = Some(DeferredWork::ReloadScheduler {
                        refresh_account: None,
                    });
                }
                json!({ "connected": added, "checkingAntigravity": false })
            }
            Action::SetAccountEnabled {
                account_id,
                enabled,
            } => {
                self.set_account_enabled(&account_id, enabled)?;
                deferred = Some(DeferredWork::SetAccountEnabled {
                    account_id,
                    enabled,
                });
                Value::Null
            }
            Action::RemoveAccount { account_id } => {
                self.remove_account(&account_id)?;
                deferred = Some(DeferredWork::ReloadScheduler {
                    refresh_account: None,
                });
                Value::Null
            }
            Action::SyncOpenaiGrant { interactive } => {
                deferred = self.start_pool_sync(OPENAI_CREDITS_POOL_ID, interactive)?;
                Value::Null
            }
            Action::ConfigureOpenaiGrant { enabled, widget } => {
                self.configure_credit_pool(OPENAI_CREDITS_POOL_ID, enabled, widget)?;
                Value::Null
            }
            Action::SaveOpenaiGrant {
                total_cents,
                remaining_cents,
            } => {
                self.save_manual_credit_pool(
                    OPENAI_CREDITS_POOL_ID,
                    Some(u64::from(total_cents)),
                    remaining_cents.map(u64::from),
                    Vec::new(),
                    false,
                )?;
                Value::Null
            }
            Action::SyncCreditPool {
                pool_id,
                interactive,
            } => {
                deferred = self.start_pool_sync(&pool_id, interactive)?;
                Value::Null
            }
            Action::CancelCreditPoolSync { pool_id } => {
                if let Some(st) = self.credit_sync_states.get_mut(&pool_id) {
                    st.pending = false;
                    st.status = PoolSyncStatus::Cancelled;
                    st.error = None;
                }
                Value::Null
            }
            Action::ConfigureCreditPool {
                pool_id,
                enabled,
                widget,
            } => {
                self.configure_credit_pool(&pool_id, enabled, widget)?;
                Value::Null
            }
            Action::SaveManualCreditPool {
                pool_id,
                total_minor,
                remaining_minor,
                lots,
                clear,
            } => {
                self.save_manual_credit_pool(
                    &pool_id,
                    total_minor,
                    remaining_minor,
                    lots,
                    clear,
                )?;
                Value::Null
            }
            Action::DisconnectCreditPool {
                pool_id,
                clear_record,
            } => {
                self.disconnect_credit_pool(&pool_id, clear_record)?;
                Value::Null
            }
            Action::OpenProviderHelp { provider } => {
                let url = provider_help(&provider)
                    .ok_or_else(|| "No help page is available for this provider.".to_owned())?;
                self.effects.open_https_url(url)?;
                Value::Null
            }
            Action::SetDemo { enabled } => {
                self.demo_open = enabled;
                if enabled {
                    let now = Utc::now();
                    self.mock_batch = Batch::demo_at(now);
                    self.demo_display.reconcile(&quota_adapters::display::catalog(
                        &self.mock_batch.accounts,
                        &self.demo_display,
                    ));
                }
                Value::Null
            }
            Action::CheckRelease => {
                self.updates.status = api::UpdateStatus::Checking;
                deferred = Some(DeferredWork::CheckRelease {
                    repo: release_repository(),
                    current: VERSION.to_owned(),
                });
                Value::Null
            }
            Action::DownloadUpdate | Action::InstallUpdate => {
                let url = self.release_page_url();
                self.effects.open_https_url(&url)?;
                Value::Null
            }
            Action::CancelUpdate => {
                self.updates.status = api::UpdateStatus::Idle;
                Value::Null
            }
            Action::OpenProject => {
                let url = format!("https://github.com/{}", release_repository());
                self.effects.open_https_url(&url)?;
                Value::Null
            }
            Action::OpenDataDir => {
                self.effects.open_directory(&self.profile_dir)?;
                Value::Null
            }
            Action::OpenRelease => {
                let url = self.release_page_url();
                self.effects.open_https_url(&url)?;
                Value::Null
            }
            Action::Background => Value::Null,
            Action::ClearBackground => {
                let mut next = self.appearance.clone();
                next.background = None;
                next.save(&self.profile_dir)?;
                self.appearance = next;
                Value::Null
            }
            Action::ThemeFile { .. } => {
                return Err(
                    "Theme file import/export dialogs are not enabled on this platform; edit files inside the profile directory."
                        .into(),
                );
            }
        };
        Ok((value, deferred))
    }

    fn release_page_url(&self) -> String {
        self.updates
            .latest_url
            .clone()
            .unwrap_or_else(|| format!("https://github.com/{}/releases", release_repository()))
    }

    fn configured_visible_accounts(&self, now: DateTime<Utc>) -> Vec<QuotaSnapshot> {
        build_configured_snapshots(&self.configured_configs, &self.configured_snapshots, now)
    }

    fn build_state(&self) -> api::State {
        let now = Utc::now();
        let local_today = Local::now().date_naive();
        let snapshots = if self.demo_open {
            self.mock_batch.accounts.clone()
        } else {
            self.configured_visible_accounts(now)
        };
        let display_cfg = if self.demo_open {
            &self.demo_display
        } else {
            &self.display_config
        };
        let catalog = quota_adapters::display::catalog(&snapshots, display_cfg);
        let look = &self.appearance;
        let prefs = &self.prefs;

        let items = resolve_display_items(&snapshots, &catalog, display_cfg)
            .into_iter()
            .map(|row| {
                let snapshot = row.snapshot;
                let windows = WindowKey::ALL
                    .into_iter()
                    .zip(row.windows)
                    .filter_map(|(key, meter)| {
                        let meter = meter?;
                        let pct = percentage(&meter.limit);
                        let status = match pct {
                            None => api::QuotaStatus::Unknown,
                            Some(0.0) => api::QuotaStatus::Exhausted,
                            Some(n) if n <= f64::from(self.theme.low_threshold) => {
                                api::QuotaStatus::Urgent
                            }
                            Some(n) if n <= f64::from(look.quota_colors.watch_at) => {
                                api::QuotaStatus::Watch
                            }
                            Some(_) => api::QuotaStatus::Good,
                        };
                        let trend = self
                            .usage_history
                            .trend(
                                snapshot,
                                meter,
                                self.previous_snapshots.get(&snapshot.account.id),
                                now,
                            )
                            .map(|trend| api::Trend {
                                points: trend
                                    .points
                                    .into_iter()
                                    .map(|(time, used)| (time, 100.0 - used))
                                    .collect(),
                                forecast: trend
                                    .forecast
                                    .map(|(time, used)| vec![(time, 100.0 - used)]),
                                exhaust_at: trend.exhaust_at,
                                recent_used: trend.recent_used,
                                recent_seconds: trend.recent_seconds,
                            });
                        Some(api::QuotaWindow {
                            key,
                            label: meter.label.clone(),
                            pct,
                            reset_at: match meter.reset {
                                Reset::At { at } => Some(at),
                                _ => None,
                            },
                            remaining_text: limit_text(&meter.limit, ValueMode::Absolute, false),
                            used_text: limit_text(&meter.limit, ValueMode::Absolute, true),
                            status,
                            trend,
                        })
                    })
                    .collect();
                let scalar = row.scalar.map(|meter| {
                    let text = limit_text(&meter.limit, ValueMode::Absolute, false);
                    let (value, unit) = match &meter.limit {
                        Limit::Balance { remaining, unit } => (remaining.clone(), Some(*unit)),
                        _ => (text.clone(), None),
                    };
                    api::Scalar {
                        label: meter.label.clone(),
                        value,
                        unit,
                        text,
                    }
                });
                api::LedgerItem {
                    id: row.item.id.clone(),
                    account_id: snapshot.account.id.clone(),
                    kind: match row.item.metric {
                        DisplayMetric::Group { .. } => api::ItemKind::Group,
                        DisplayMetric::Balance { .. } => api::ItemKind::Balance,
                        DisplayMetric::Other { .. } => api::ItemKind::Other,
                    },
                    enabled: row.selection.enabled,
                    widget: row.selection.widget_enabled,
                    label: row.label(false).to_owned(),
                    short: row.label(true).to_owned(),
                    color: look
                        .account_colors
                        .get(&snapshot.account.id)
                        .map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}")),
                    status: snapshot.status,
                    observed_at: snapshot.observed_at,
                    retry_at: snapshot.retry_at,
                    windows,
                    scalar,
                }
            })
            .collect();

        let accounts: Vec<_> = if self.demo_open {
            snapshots
                .iter()
                .map(|snap| api::AccountStatus {
                    account: snap.account.clone(),
                    enabled: true,
                    editable: false,
                    status: Some(snap.status),
                    observed_at: snap.observed_at,
                    retry_at: snap.retry_at,
                })
                .collect()
        } else {
            self.configured_configs
                .iter()
                .map(|entry| {
                    let snap = self.configured_snapshots.get(&entry.account.id);
                    api::AccountStatus {
                        account: entry.account.clone(),
                        enabled: entry.enabled,
                        editable: true,
                        status: snap.map(|s| s.status),
                        observed_at: snap.and_then(|s| s.observed_at),
                        retry_at: snap.and_then(|s| s.retry_at),
                    }
                })
                .collect()
        };

        let mut provider_ids = local::BUILTIN_PROVIDERS.to_vec();
        provider_ids.push(local::CLAUDE_CODE_PROVIDER);
        provider_ids.push("harness");
        for row in &accounts {
            if !provider_ids.contains(&row.account.provider.as_str()) {
                provider_ids.push(&row.account.provider);
            }
        }
        let providers = provider_ids
            .into_iter()
            .map(|id| {
                let meta = provider_meta(id);
                let method = match id {
                    "opendesign" => api::ProviderMethod::Auth,
                    "codex" | "antigravity" | local::CLAUDE_CODE_PROVIDER => {
                        api::ProviderMethod::Local
                    }
                    "opencode-go" | "deepseek" | "command-code" => api::ProviderMethod::Key,
                    _ => api::ProviderMethod::Custom,
                };
                api::Provider {
                    id: id.into(),
                    name: meta.name,
                    code: meta.glyph,
                    color: meta.color.into(),
                    method,
                    help: provider_help(id).is_some(),
                }
            })
            .collect();

        let credit_pools = self.build_credit_pool_views(now, local_today);
        let openai_pool = credit_pools
            .iter()
            .find(|pool| pool.pool_id == OPENAI_CREDITS_POOL_ID);
        let openai_grant = if self.demo_open {
            None
        } else {
            openai_pool.and_then(|pool| credits::to_legacy_openai_grant(&pool.evaluated))
        };
        let openai_sync = openai_pool.map_or_else(
            || api::OpenaiSync {
                enabled: false,
                pending: false,
                widget: true,
                error: None,
            },
            |pool| api::OpenaiSync {
                enabled: !self.demo_open && pool.enabled,
                pending: !self.demo_open && pool.pending,
                widget: pool.widget,
                error: if self.demo_open {
                    None
                } else {
                    pool.error.clone()
                },
            },
        );

        let account_operation = api::AccountOperation {
            pending: false,
            approval_code: None,
            notice: self.account_notice.as_ref().map(|n| api::Notice {
                kind: match n.kind {
                    api::NoticeKind::Success => api::NoticeKind::Success,
                    api::NoticeKind::Error => api::NoticeKind::Error,
                    api::NoticeKind::Info => api::NoticeKind::Info,
                },
                text: n.text.clone(),
            }),
        };

        api::State {
            openai_grant,
            openai_sync,
            credit_pools,
            api_version: API_VERSION,
            now,
            synthetic: self.demo_open,
            display_revision: display_cfg.revision,
            items,
            accounts,
            providers,
            account_operation,
            theme: self.theme.clone(),
            appearance: api::Appearance {
                sample_interval_seconds: look.sample_interval_seconds,
                show_monthly: look.show_monthly,
                recent_usage: look.recent_usage,
                burn_effect: look.burn_effect,
                dashboard_footer: look.dashboard_footer,
                background_opacity: look.background.as_ref().map(|b| b.opacity),
                background_revision: 0,
                overview_sections: look.dashboard.clone(),
                effects: api::Effects {
                    intensity: look.effects.intensity,
                    sensitivity: look.effects.sensitivity,
                    particles: look.effects.particles,
                    trail_millis: look.effects.trail_millis,
                    spread: look.effects.spread,
                    gravity: look.effects.gravity,
                    style: look.effects.style,
                    colors: look.effects.colors,
                },
                quota_colors: api::QuotaColors {
                    watch_at: look.quota_colors.watch_at,
                    healthy: look.quota_colors.healthy,
                    watch: look.quota_colors.watch,
                    urgent: look.quota_colors.urgent,
                },
                widget: api::Widget {
                    width: look.widget.width,
                    height: look.widget.height,
                    scale: look.widget.scale,
                    opacity: look.widget.opacity,
                    show_reset: look.widget.show_reset,
                    show_balances: look.widget.show_balances,
                    show_monthly: look.widget.show_monthly,
                    compact_ball: look.widget.compact_ball,
                },
            },
            prefs: api::Preferences {
                language: prefs.language,
                pinned: prefs.pinned,
                snap_enabled: prefs.snap_enabled,
                edge_auto_hide: !prefs.keep_expanded_at_edge,
                widget_input_mode: prefs.widget_input_mode,
                widget_key_wake: prefs.widget_key_wake,
                widget_guide_dismissed: prefs.widget_guide_dismissed,
                theme_rotation: prefs.theme_rotation.clone(),
            },
            updates: api::Updates {
                version: VERSION.into(),
                check_on_startup: self.updates.settings.check_on_startup,
                status: self.updates.status.clone(),
            },
        }
    }

    fn reload_external_credit_store_if_changed(&mut self) {
        let disk = load_credit_store(&self.profile_dir);
        if disk != self.credit_store {
            self.credit_store = disk;
        }
    }

    fn ordered_pool_ids(&self) -> Vec<String> {
        let wb_ai_recorded = self
            .credit_store
            .pools
            .get(WORKBUDDY_AI_POOL_ID)
            .is_some_and(|p| p.snapshot.is_some());
        let wb_cn_recorded = self
            .credit_store
            .pools
            .get(WORKBUDDY_CN_POOL_ID)
            .is_some_and(|p| p.snapshot.is_some());
        let prefer_wb_intl = if wb_ai_recorded != wb_cn_recorded {
            wb_ai_recorded
        } else {
            self.workbuddy_intl
        };

        let trae_ai_recorded = self
            .credit_store
            .pools
            .get(TRAE_AI_POOL_ID)
            .is_some_and(|p| p.snapshot.is_some());
        let trae_cn_recorded = self
            .credit_store
            .pools
            .get(TRAE_CN_POOL_ID)
            .is_some_and(|p| p.snapshot.is_some());
        let prefer_trae_intl = if trae_ai_recorded != trae_cn_recorded {
            trae_ai_recorded
        } else {
            true
        };

        let mut ids = vec![OPENAI_CREDITS_POOL_ID.to_owned()];
        if prefer_wb_intl {
            ids.push(WORKBUDDY_AI_POOL_ID.to_owned());
            ids.push(WORKBUDDY_CN_POOL_ID.to_owned());
        } else {
            ids.push(WORKBUDDY_CN_POOL_ID.to_owned());
            ids.push(WORKBUDDY_AI_POOL_ID.to_owned());
        }
        if prefer_trae_intl {
            ids.push(TRAE_AI_POOL_ID.to_owned());
            ids.push(TRAE_CN_POOL_ID.to_owned());
        } else {
            ids.push(TRAE_CN_POOL_ID.to_owned());
            ids.push(TRAE_AI_POOL_ID.to_owned());
        }
        for id in self.credit_store.pools.keys() {
            if !ids.iter().any(|existing| existing == id)
                && credits::resolve_pool_spec(id, &self.credit_store).is_some()
            {
                ids.push(id.clone());
            }
        }
        ids
    }

    fn build_credit_pool_views(
        &self,
        now: DateTime<Utc>,
        local_today: NaiveDate,
    ) -> Vec<CreditPoolView> {
        let default_state = PoolSyncState::default();
        self.ordered_pool_ids()
            .into_iter()
            .filter_map(|pool_id| {
                let spec = credits::resolve_pool_spec(&pool_id, &self.credit_store)?;
                let stored = self.credit_store.pools.get(&pool_id);
                let config = stored
                    .map(|e| e.config.clone())
                    .unwrap_or_else(|| default_pool_config(&pool_id));
                let snapshot = stored.and_then(|e| e.snapshot.as_ref());
                let sync_state = self
                    .credit_sync_states
                    .get(&pool_id)
                    .unwrap_or(&default_state);
                let evaluated = credits::evaluate_pool_with_spec(
                    &spec,
                    snapshot,
                    Some(sync_state),
                    now,
                    local_today,
                );
                Some(CreditPoolView::from_spec(&spec, evaluated, &config, sync_state))
            })
            .collect()
    }

    fn edit_display(&mut self, revision: u64, edit: &DisplayEdit) -> Result<(), String> {
        if self.demo_open {
            if revision != self.demo_display.revision {
                return Err("DISPLAY_REVISION_CONFLICT".into());
            }
            if self.demo_display.apply(edit)? {
                self.demo_display.next_revision()?;
            }
            return Ok(());
        }
        let (updated, _) = self.storage.edit_display(Some(revision), edit, false)?;
        self.display_config = updated;
        Ok(())
    }

    fn apply_preference(&mut self, preference: Preference) -> Result<Option<DeferredWork>, String> {
        let mut prefs = self.prefs.clone();
        let mut look = self.appearance.clone();
        let mut deferred = None;

        match preference {
            Preference::SampleIntervalSeconds(value) => {
                look.sample_interval_seconds = value;
                deferred = Some(DeferredWork::SetSampleInterval { seconds: value });
            }
            Preference::ShowMonthly(value) => look.show_monthly = value,
            Preference::WidgetShowMonthly(value) => look.widget.show_monthly = value,
            Preference::WidgetShowReset(value) => look.widget.show_reset = value,
            Preference::WidgetShowBalances(value) => look.widget.show_balances = value,
            Preference::WidgetOpacity(value) => look.widget.opacity = value,
            Preference::WidgetScale(value) => look.widget.scale = value,
            Preference::WidgetLayout(layout) => {
                use api::WidgetLayout::*;
                look.widget.compact_ball = layout == Ball;
                if !look.widget.compact_ball {
                    look.widget.show_monthly = layout == Monthly;
                    look.widget.width = if layout == Narrow { 252 } else { 344 };
                }
            }
            Preference::RecentUsage(value) => look.recent_usage = value,
            Preference::BurnEffect(value) => look.burn_effect = value,
            Preference::EffectIntensity(value) => look.effects.intensity = value,
            Preference::EffectSensitivity(value) => look.effects.sensitivity = value,
            Preference::EffectParticles(value) => look.effects.particles = value,
            Preference::EffectTrailMillis(value) => look.effects.trail_millis = value,
            Preference::EffectSpread(value) => look.effects.spread = value,
            Preference::EffectGravity(value) => look.effects.gravity = value,
            Preference::EffectStyle(value) => look.effects.style = value,
            Preference::EffectColors(value) => look.effects.colors = value,
            Preference::WatchAt(value) => look.quota_colors.watch_at = value,
            Preference::HealthyColor(value) => look.quota_colors.healthy = value,
            Preference::WatchColor(value) => look.quota_colors.watch = value,
            Preference::UrgentColor(value) => look.quota_colors.urgent = value,
            Preference::DashboardFooter(value) => look.dashboard_footer = value,
            Preference::BackgroundOpacity(value) => {
                let bg = look
                    .background
                    .as_mut()
                    .ok_or_else(|| "No background configured.".to_owned())?;
                bg.opacity = value;
            }
            Preference::Language(lang) => prefs.language = lang,
            Preference::Pinned(value) => prefs.pinned = value,
            Preference::SnapEnabled(value) => prefs.snap_enabled = value,
            Preference::EdgeAutoHide(value) => prefs.keep_expanded_at_edge = !value,
            Preference::WidgetInputMode(value) => prefs.widget_input_mode = value,
            Preference::WidgetKeyWake(value) => prefs.widget_key_wake = value,
            Preference::CheckUpdatesOnStartup(value) => {
                let settings = ReleaseSettings {
                    check_on_startup: value,
                };
                settings.save(&self.profile_dir)?;
                self.updates.settings = settings;
                return Ok(None);
            }
            Preference::ReduceMotion(value) => {
                prefs.theme_rotation.reduce_motion = value;
                self.storage.save_theme_rotation(&prefs.theme_rotation)?;
                self.prefs = prefs;
                return Ok(None);
            }
            Preference::RotateEnabled(value) => {
                prefs.theme_rotation.enabled = value;
                prefs.theme_rotation.restart(Utc::now());
                self.storage.save_theme_rotation(&prefs.theme_rotation)?;
                self.prefs = prefs;
                return Ok(None);
            }
            Preference::RotateDays(value) => {
                if !ThemeRotation::INTERVALS.contains(&value) {
                    return Err("Unsupported rotation interval.".into());
                }
                prefs.theme_rotation.days = value;
                prefs.theme_rotation.restart(Utc::now());
                self.storage.save_theme_rotation(&prefs.theme_rotation)?;
                self.prefs = prefs;
                return Ok(None);
            }
            Preference::RotatePresets(mut value) => {
                value.sort_unstable();
                value.dedup();
                prefs.theme_rotation.included = value;
                self.storage.save_theme_rotation(&prefs.theme_rotation)?;
                self.prefs = prefs;
                return Ok(None);
            }
        }

        if look != self.appearance {
            look.save(&self.profile_dir)?;
            self.appearance = look;
        }
        if prefs != self.prefs {
            self.storage.save_window_prefs(&prefs)?;
            self.prefs = prefs;
        }
        Ok(deferred)
    }

    fn apply_theme_preset(&mut self, choice: StudioPreset) -> Result<(), String> {
        let mut theme = self.theme.clone();
        if let Some(colors) = self.prefs.theme_rotation.colors.get(&choice) {
            theme.background.clone_from(&colors.background);
            theme.surface.clone_from(&colors.surface);
            theme.accent.clone_from(&colors.accent);
        } else if let Some((_, preset)) = PRESETS.iter().find(|(id, _)| *id == choice) {
            theme.background = preset.background.into();
            theme.surface = preset.surface.into();
            theme.accent = preset.accent.into();
        } else {
            return Err("Unknown theme preset.".into());
        }
        theme.validate()?;
        let mut prefs = self.prefs.clone();
        prefs.theme_rotation.active = Some(choice);
        prefs.theme_rotation.restart(Utc::now());
        self.storage.save_theme_and_window_prefs(&theme, &prefs)?;
        self.theme = theme;
        self.prefs = prefs;
        Ok(())
    }

    fn patch_theme(&mut self, patch: ThemePatch) -> Result<(), String> {
        let mut theme = self.theme.clone();
        if let Some(v) = patch.accent {
            theme.accent = v;
        }
        if let Some(v) = patch.background {
            theme.background = v;
        }
        if let Some(v) = patch.surface {
            theme.surface = v;
        }
        if let Some(v) = patch.density {
            theme.density = v;
        }
        if let Some(v) = patch.value_mode {
            theme.value_mode = v;
        }
        if let Some(v) = patch.show_countdown {
            theme.show_countdown = v;
        }
        if let Some(v) = patch.low_threshold {
            theme.low_threshold = v;
        }
        theme.validate()?;
        let mut prefs = self.prefs.clone();
        let colors = StudioColors::from(&theme);
        if colors != StudioColors::from(&self.theme) {
            let preset = prefs
                .theme_rotation
                .active
                .unwrap_or(StudioPreset::Personal);
            prefs.theme_rotation.colors.insert(preset, colors);
            prefs.theme_rotation.active = Some(preset);
            prefs.theme_rotation.restart(Utc::now());
        }
        self.storage.save_theme_and_window_prefs(&theme, &prefs)?;
        self.theme = theme;
        self.prefs = prefs;
        Ok(())
    }

    fn rotate_theme(&mut self) -> Result<(), String> {
        let candidates = self.prefs.theme_rotation.candidates();
        let Some(&next) = candidates.first() else {
            return Err("Select at least two themes to rotate.".into());
        };
        self.apply_theme_preset(next)
    }

    fn load_editor(
        &self,
        account_id: Option<&str>,
        provider: Option<&str>,
    ) -> Result<AccountEditor, String> {
        if let Some(id) = account_id {
            let cfg = self
                .configured_configs
                .iter()
                .find(|c| c.account.id == id)
                .ok_or_else(|| "Account not found.".to_owned())?;
            let mut editor = editor_from_config(cfg);
            self.populate_short_names(&mut editor, id);
            return Ok(editor);
        }
        let provider = provider
            .filter(|p| is_known_editor(p))
            .ok_or_else(|| "Unknown provider.".to_owned())?;
        Ok(editor_for_add(provider, &self.configured_configs))
    }

    fn populate_short_names(&self, editor: &mut AccountEditor, account_id: &str) {
        let now = Utc::now();
        let visible = self.configured_visible_accounts(now);
        let catalog = quota_adapters::display::catalog(&visible, &self.display_config);
        let rows: Vec<_> = resolve_display_items(&visible, &catalog, &self.display_config)
            .into_iter()
            .filter(|row| row.snapshot.account.id == account_id)
            .collect();
        let groups: Vec<_> = rows
            .iter()
            .filter(|row| matches!(row.item.metric, DisplayMetric::Group { .. }))
            .collect();
        if groups.len() > 1 {
            editor.group_short_names = groups
                .into_iter()
                .map(|row| GroupShortName {
                    id: row.item.id.clone(),
                    label: row.label(false).to_owned(),
                    short_name: row.selection.short_alias.clone().unwrap_or_default(),
                    default_short: row
                        .item
                        .short_label
                        .clone()
                        .unwrap_or_else(|| row.item.label.clone()),
                })
                .collect();
        } else if let Some(row) = groups.first().copied().or_else(|| rows.first()) {
            editor.short_name = row.selection.short_alias.clone().unwrap_or_default();
            editor.short_name_default = row
                .item
                .short_label
                .clone()
                .unwrap_or_else(|| row.item.label.clone());
        }
    }

    fn save_account(&mut self, draft: AccountDraft) -> Result<String, String> {
        if draft.agent_source.len() > AGENT_SOURCE_MAX_BYTES || draft.secret.len() > 8192 {
            return Err("Source configuration exceeds maximum length.".into());
        }
        let editing_id = draft.fields.editing_id.clone();
        let previous = editing_id.as_deref().and_then(|id| {
            self.configured_configs
                .iter()
                .find(|c| c.account.id == id)
                .cloned()
        });
        if editing_id.is_some() && previous.is_none() {
            return Err("Account not found.".into());
        }
        if let Some(prev) = &previous {
            if prev.account.provider != draft.fields.provider {
                return Err("The provider of an existing account cannot change.".into());
            }
        } else if !is_known_editor(&draft.fields.provider) {
            return Err("Unknown provider.".into());
        }

        let candidate = build_account_config(&draft, &self.configured_configs, previous.as_ref())?;
        let account_id = candidate.account.id.clone();

        let mut next_configs = self.configured_configs.clone();
        if let Some(pos) = next_configs.iter().position(|c| c.account.id == account_id) {
            next_configs[pos] = candidate.clone();
        } else {
            next_configs.push(candidate.clone());
        }
        let now = Utc::now();
        let visible = build_configured_snapshots(&next_configs, &self.configured_snapshots, now);
        let catalog = quota_adapters::display::catalog(&visible, &self.display_config);
        let display_edits = build_short_name_edits(&draft.fields, &account_id, &catalog)?;

        let (display, _) = self.storage.edit_account_and_display(
            None,
            AccountEdit {
                previous: previous.as_ref(),
                candidate: &candidate,
                observation: None,
                catalog: &catalog,
                display_edits: &display_edits,
                reset_history: false,
            },
            false,
        )?;
        self.configured_configs = self.storage.account_configs()?;
        self.display_config = display;
        self.account_notice = Some(AccountNotice {
            kind: api::NoticeKind::Success,
            text: format!("Saved {}.", candidate.account.alias),
        });
        Ok(account_id)
    }

    fn set_account_enabled(&mut self, account_id: &str, enabled: bool) -> Result<(), String> {
        let Some(pos) = self
            .configured_configs
            .iter()
            .position(|c| c.account.id == account_id)
        else {
            return Err("Account not found.".into());
        };
        let mut updated = self.configured_configs[pos].clone();
        updated.enabled = enabled;
        self.storage.save_account_config(&updated)?;
        self.configured_configs[pos] = updated;
        Ok(())
    }

    fn remove_account(&mut self, account_id: &str) -> Result<(), String> {
        if !self
            .configured_configs
            .iter()
            .any(|c| c.account.id == account_id)
        {
            return Err("Account not found.".into());
        }
        self.storage.delete_account_config(account_id)?;
        self.configured_configs
            .retain(|c| c.account.id != account_id);
        self.configured_snapshots.remove(account_id);
        self.previous_snapshots.remove(account_id);
        let now = Utc::now();
        let visible = self.configured_visible_accounts(now);
        let catalog = quota_adapters::display::catalog(&visible, &self.display_config);
        self.display_config = self.storage.reconcile_display(&catalog)?;
        self.account_notice = Some(AccountNotice {
            kind: api::NoticeKind::Success,
            text: "Account removed.".into(),
        });
        Ok(())
    }

    fn connect_local_accounts(&mut self) -> Result<usize, String> {
        let discovered = discover_all_local(&self.configured_configs);
        if discovered.is_empty() {
            self.account_notice = Some(AccountNotice {
                kind: api::NoticeKind::Info,
                text: "No new local CLI logins or snapshots found.".into(),
            });
            return Ok(0);
        }
        let added = self.storage.add_account_configs(&discovered)?;
        self.configured_configs = self.storage.account_configs()?;
        let now = Utc::now();
        let visible = self.configured_visible_accounts(now);
        let catalog = quota_adapters::display::catalog(&visible, &self.display_config);
        self.display_config = self.storage.reconcile_display(&catalog)?;
        self.account_notice = Some(AccountNotice {
            kind: api::NoticeKind::Success,
            text: format!("Connected {added} local account(s)."),
        });
        Ok(added)
    }

    fn configure_credit_pool(
        &mut self,
        pool_id: &str,
        enabled: bool,
        widget: bool,
    ) -> Result<(), String> {
        if self.demo_open {
            return Err("Exit Demo mode before editing credit pools.".into());
        }
        let _spec = credits::resolve_pool_spec(pool_id, &self.credit_store)
            .ok_or_else(|| "Unknown credit pool.".to_owned())?;
        let entry = self
            .credit_store
            .pools
            .entry(pool_id.to_owned())
            .or_insert_with(|| StoredCreditPool {
                config: default_pool_config(pool_id),
                definition: None,
                snapshot: None,
            });
        entry.config.enabled = enabled;
        entry.config.widget = widget;
        save_credit_store(&self.profile_dir, &self.credit_store)
    }

    fn save_manual_credit_pool(
        &mut self,
        pool_id: &str,
        total_minor: Option<u64>,
        remaining_minor: Option<u64>,
        lots: Vec<ManualCreditLotInput>,
        clear: bool,
    ) -> Result<(), String> {
        if self.demo_open {
            return Err("Exit Demo mode before editing credit pools.".into());
        }
        let spec = credits::resolve_pool_spec(pool_id, &self.credit_store)
            .ok_or_else(|| "Unknown credit pool.".to_owned())?;
        if clear {
            if let Some(entry) = self.credit_store.pools.get_mut(pool_id) {
                entry.snapshot = None;
            }
            if let Some(st) = self.credit_sync_states.get_mut(pool_id) {
                st.status = PoolSyncStatus::Idle;
                st.error = None;
            }
            return save_credit_store(&self.profile_dir, &self.credit_store);
        }
        let tz = default_tz_offset_for(pool_id);
        let parsed_lots: Vec<CreditLot> = lots
            .into_iter()
            .map(|lot| lot.into_credit_lot(tz).map_err(|code| code.to_owned()))
            .collect::<Result<_, _>>()?;
        let snapshot = credits::build_manual_snapshot_for(
            &spec,
            total_minor,
            remaining_minor,
            parsed_lots,
            None,
            Utc::now(),
        )
        .map_err(|code| format!("Invalid credit pool entry ({code})."))?;
        let entry = self
            .credit_store
            .pools
            .entry(pool_id.to_owned())
            .or_insert_with(|| StoredCreditPool {
                config: default_pool_config(pool_id),
                definition: None,
                snapshot: None,
            });
        entry.snapshot = Some(snapshot);
        save_credit_store(&self.profile_dir, &self.credit_store)
    }

    fn disconnect_credit_pool(
        &mut self,
        pool_id: &str,
        clear_record: bool,
    ) -> Result<(), String> {
        if self.demo_open {
            return Err("Exit Demo mode before editing credit pools.".into());
        }
        let _spec = credits::resolve_pool_spec(pool_id, &self.credit_store)
            .ok_or_else(|| "Unknown credit pool.".to_owned())?;
        if let Some(entry) = self.credit_store.pools.get_mut(pool_id) {
            entry.config.enabled = false;
            if clear_record {
                entry.snapshot = None;
            }
        }
        if let Some(st) = self.credit_sync_states.get_mut(pool_id) {
            st.pending = false;
            st.status = PoolSyncStatus::Idle;
            st.error = None;
        }
        save_credit_store(&self.profile_dir, &self.credit_store)
    }

    fn start_pool_sync(
        &mut self,
        pool_id: &str,
        _interactive: bool,
    ) -> Result<Option<DeferredWork>, String> {
        if self.demo_open {
            return Err("Exit Demo mode before syncing credit pools.".into());
        }
        let spec = credits::resolve_pool_spec(pool_id, &self.credit_store)
            .ok_or_else(|| "Unknown credit pool.".to_owned())?;
        if let Some(harness) = spec.harness.clone() {
            let state = self
                .credit_sync_states
                .entry(pool_id.to_owned())
                .or_default();
            state.pending = true;
            state.error = None;
            return Ok(Some(DeferredWork::SyncCreditPoolHarness {
                pool_id: pool_id.to_owned(),
                spec: Box::new(spec),
                harness,
            }));
        }
        Err(
            "Automatic browser credit sync is only available on Windows WebView2. Record lots manually here or use `aqd credits`."
                .into(),
        )
    }
}

fn build_configured_snapshots(
    configs: &[AccountConfig],
    cached: &HashMap<String, QuotaSnapshot>,
    now: DateTime<Utc>,
) -> Vec<QuotaSnapshot> {
    configs
        .iter()
        .map(|cfg| cfg.display_snapshot(cached.get(&cfg.account.id), now))
        .collect()
}

fn discover_all_local(existing: &[AccountConfig]) -> Vec<AccountConfig> {
    let mut found = local::discover_local_accounts(existing);
    let has_agy = existing
        .iter()
        .chain(&found)
        .any(|c| c.account.id == antigravity::LOCAL_ACCOUNT_ID || c.account.provider == antigravity::PROVIDER);
    if !has_agy && antigravity::locate_binary(None).is_some() {
        found.push(local::antigravity_account());
    }
    found
}

fn is_known_editor(provider: &str) -> bool {
    provider == "harness"
        || provider == local::CLAUDE_CODE_PROVIDER
        || local::BUILTIN_PROVIDERS.contains(&provider)
}

fn editor_for_add(provider: &str, existing: &[AccountConfig]) -> AccountEditor {
    let is_claude = provider == local::CLAUDE_CODE_PROVIDER;
    let local_already_connected = existing.iter().any(|c| {
        c.account.provider == provider
            && c.harness.is_none()
            && matches!(
                c.credential,
                CredentialRef::LocalOpenCodeGo | CredentialRef::LocalOpenDesign
            )
    });
    let credential = match provider {
        "codex" => CredentialKind::LocalCodex,
        "opencode-go"
            if !local_already_connected && quota_adapters::opencode_go::local_login_available() =>
        {
            CredentialKind::LocalOpenCodeGo
        }
        antigravity::PROVIDER | "harness" => CredentialKind::None,
        _ if is_claude => CredentialKind::None,
        _ => CredentialKind::Environment,
    };
    let harness = if provider == "harness" || is_claude {
        HarnessKind::File
    } else {
        HarnessKind::None
    };
    let file = if is_claude {
        local::claude_code_snapshot_dir()
            .map(|dir| {
                dir.join("claude-code-local.json")
                    .to_string_lossy()
                    .into_owned()
            })
            .unwrap_or_default()
    } else {
        String::new()
    };
    let env_var = local::default_key_env(provider)
        .map(str::to_owned)
        .unwrap_or_default();
    AccountEditor {
        provider: provider.into(),
        enabled: true,
        poll_seconds: if is_claude {
            "10".into()
        } else {
            DEFAULT_POLL_SECONDS.to_string()
        },
        ttl_seconds: "1200".into(),
        credential,
        env_var,
        harness,
        file,
        ..AccountEditor::default()
    }
}

fn editor_from_config(config: &AccountConfig) -> AccountEditor {
    let (credential, env_var, profile_path) = match &config.credential {
        CredentialRef::WindowsCredential { .. } => {
            (CredentialKind::WindowsCredential, String::new(), String::new())
        }
        CredentialRef::Environment { var_name } => {
            (CredentialKind::Environment, var_name.clone(), String::new())
        }
        CredentialRef::ProfilePath { path } => (
            CredentialKind::ProfilePath,
            String::new(),
            path.to_string_lossy().into_owned(),
        ),
        CredentialRef::LocalCodex => (CredentialKind::LocalCodex, String::new(), String::new()),
        CredentialRef::LocalOpenCodeGo => {
            (CredentialKind::LocalOpenCodeGo, String::new(), String::new())
        }
        CredentialRef::LocalOpenDesign => {
            (CredentialKind::LocalOpenDesign, String::new(), String::new())
        }
        CredentialRef::None => (CredentialKind::None, String::new(), String::new()),
    };
    let (harness, executable, args, url, auth_env, file) = match &config.harness {
        None => (
            HarnessKind::None,
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ),
        Some(HarnessConfig::Cli { executable, args }) => (
            HarnessKind::Cli,
            executable.to_string_lossy().into_owned(),
            serde_json::to_string(args).unwrap_or_default(),
            String::new(),
            String::new(),
            String::new(),
        ),
        Some(HarnessConfig::Http {
            url,
            auth_header_env,
        }) => (
            HarnessKind::Http,
            String::new(),
            String::new(),
            url.clone(),
            auth_header_env.clone().unwrap_or_default(),
            String::new(),
        ),
        Some(HarnessConfig::File { path }) => (
            HarnessKind::File,
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            path.to_string_lossy().into_owned(),
        ),
    };
    AccountEditor {
        editing_id: Some(config.account.id.clone()),
        id: config.account.id.clone(),
        alias: config.account.alias.clone(),
        name: config.account.name.clone(),
        provider: config.account.provider.clone(),
        custom_provider: String::new(),
        enabled: config.enabled,
        poll_seconds: config.poll_seconds.to_string(),
        ttl_seconds: config.ttl_seconds.to_string(),
        base_url: config.base_url.clone().unwrap_or_default(),
        cli_path: config
            .cli_path
            .as_ref()
            .map_or_else(String::new, |p| p.to_string_lossy().into_owned()),
        credential,
        env_var,
        profile_path,
        has_saved_credential: matches!(config.credential, CredentialRef::WindowsCredential { .. }),
        harness,
        executable,
        args,
        url,
        auth_env,
        file,
        short_name: String::new(),
        short_name_default: String::new(),
        group_short_names: Vec::new(),
    }
}

fn parse_agent_source_json(
    text: &str,
    existing: &[AccountConfig],
) -> Result<AccountConfig, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct AgentSourceDoc {
        #[serde(rename = "type")]
        kind: String,
        schema_version: u8,
        account: AgentIdentity,
        harness: HarnessConfig,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct AgentIdentity {
        id: String,
        name: String,
        provider: String,
    }
    let text = text.trim().trim_start_matches('\u{feff}').trim();
    let json = if let Some(fence) = text.strip_prefix("```") {
        let (lang, body) = fence
            .split_once('\n')
            .ok_or_else(|| "Invalid source JSON block.".to_owned())?;
        if !matches!(lang.trim(), "" | "json") {
            return Err("Invalid source JSON fence.".into());
        }
        body.trim_end()
            .strip_suffix("```")
            .ok_or_else(|| "Unclosed JSON fence.".to_owned())?
    } else {
        text
    };
    let doc: AgentSourceDoc =
        serde_json::from_str(json).map_err(|_| "Invalid QuotaMochi source JSON.".to_owned())?;
    if doc.kind != "quotamochi.source" || doc.schema_version != 1 {
        return Err("Unsupported QuotaMochi source schema version.".into());
    }
    let mut fields = AccountEditor {
        id: doc.account.id,
        alias: doc.account.name.chars().take(20).collect(),
        name: doc.account.name,
        provider: "harness".into(),
        custom_provider: doc.account.provider,
        enabled: true,
        poll_seconds: DEFAULT_POLL_SECONDS.to_string(),
        ttl_seconds: "1200".into(),
        credential: CredentialKind::None,
        ..AccountEditor::default()
    };
    match doc.harness {
        HarnessConfig::File { path } => {
            fields.harness = HarnessKind::File;
            fields.file = path.to_string_lossy().into_owned();
        }
        HarnessConfig::Http {
            url,
            auth_header_env,
        } => {
            fields.harness = HarnessKind::Http;
            fields.url = url;
            fields.auth_env = auth_header_env.unwrap_or_default();
        }
        HarnessConfig::Cli { executable, args } => {
            fields.harness = HarnessKind::Cli;
            fields.executable = executable.to_string_lossy().into_owned();
            fields.args = serde_json::to_string(&args).map_err(|_| "Invalid CLI args.".to_owned())?;
        }
    }
    let manual = AccountDraft {
        fields,
        secret: String::new(),
        agent_source: String::new(),
    };
    build_account_config(&manual, existing, None)
}

fn build_account_config(
    draft: &AccountDraft,
    existing: &[AccountConfig],
    previous: Option<&AccountConfig>,
) -> Result<AccountConfig, String> {
    let f = &draft.fields;
    if f.provider == "harness" && !draft.agent_source.trim().is_empty() {
        return parse_agent_source_json(&draft.agent_source, existing);
    }
    let is_external = !local::BUILTIN_PROVIDERS.contains(&f.provider.as_str());
    let provider = if f.provider == "harness" && !f.custom_provider.trim().is_empty() {
        f.custom_provider.trim().to_owned()
    } else {
        f.provider.clone()
    };
    if is_external && local::BUILTIN_PROVIDERS.contains(&provider.as_str()) {
        return Err("Custom provider ID conflicts with a built-in provider.".into());
    }
    if is_external && f.harness == HarnessKind::None {
        return Err("Choose a file, HTTP, or CLI harness source.".into());
    }

    let id = if let Some(prev) = previous {
        prev.account.id.clone()
    } else if f.id.trim().is_empty() {
        available_name(
            &provider,
            |cand| existing.iter().any(|c| c.account.id == cand),
            "-",
        )
    } else {
        f.id.trim().to_owned()
    };
    if previous.is_none() && id == antigravity::LOCAL_ACCOUNT_ID && provider != antigravity::PROVIDER
    {
        return Err("Account ID `antigravity-local` is reserved for Antigravity.".into());
    }
    if !valid_id(&id) {
        return Err("Invalid account ID format.".into());
    }
    let alias = if f.alias.trim().is_empty() {
        available_name(
            &provider_meta(&provider).name,
            |cand| existing.iter().any(|c| c.account.alias == cand),
            " ",
        )
    } else {
        f.alias.trim().to_owned()
    };
    let name = if f.name.trim().is_empty() {
        alias.clone()
    } else {
        f.name.trim().to_owned()
    };
    let account = Account {
        id: id.clone(),
        alias,
        name,
        provider: provider.clone(),
    };
    account
        .validate()
        .map_err(|_| "Account identity fields are invalid.".to_owned())?;

    let poll_seconds: u64 = f
        .poll_seconds
        .trim()
        .parse()
        .map_err(|_| "Poll interval must be a non-negative integer.".to_owned())?;
    let ttl_seconds: u64 = f
        .ttl_seconds
        .trim()
        .parse()
        .map_err(|_| "Cache TTL must be a positive integer.".to_owned())?;
    if ttl_seconds == 0 {
        return Err("Cache TTL must be greater than 0 seconds.".into());
    }

    let supports_base_url = provider != "opendesign"
        && provider != antigravity::PROVIDER
        && provider != local::CLAUDE_CODE_PROVIDER
        && f.credential != CredentialKind::LocalOpenCodeGo;
    let base_url = if supports_base_url && !f.base_url.trim().is_empty() {
        let u = f.base_url.trim();
        if !u.starts_with("https://")
            && !u.starts_with("http://127.0.0.1")
            && !u.starts_with("http://localhost")
        {
            return Err("Base URL must use https:// or a loopback address.".into());
        }
        Some(u.to_owned())
    } else {
        None
    };

    let cli_path = if !f.cli_path.trim().is_empty() {
        let path = PathBuf::from(f.cli_path.trim());
        if !path.is_absolute() {
            return Err("CLI path must be an absolute path.".into());
        }
        let found = match provider.as_str() {
            "codex" => codex::locate_binary(Some(&path)),
            antigravity::PROVIDER => antigravity::locate_binary(Some(&path)),
            _ => None,
        };
        if found.is_none() {
            return Err("Selected CLI binary was not found.".into());
        }
        Some(path)
    } else {
        None
    };

    let credential = match f.credential {
        CredentialKind::None => CredentialRef::None,
        CredentialKind::LocalCodex if provider == "codex" => CredentialRef::LocalCodex,
        CredentialKind::LocalOpenCodeGo if provider == "opencode-go" => {
            CredentialRef::LocalOpenCodeGo
        }
        CredentialKind::LocalOpenDesign if provider == "opendesign" => {
            CredentialRef::LocalOpenDesign
        }
        CredentialKind::LocalCodex
        | CredentialKind::LocalOpenCodeGo
        | CredentialKind::LocalOpenDesign => {
            return Err("Local login credential must match its provider.".into());
        }
        CredentialKind::WindowsCredential => {
            return Err(
                "Windows Credential Manager is unavailable on macOS/Linux; use an environment variable or local login."
                    .into(),
            );
        }
        CredentialKind::Environment => {
            let var = f.env_var.trim();
            if var.is_empty() {
                return Err("Enter an environment variable name (e.g. DEEPSEEK_API_KEY).".into());
            }
            CredentialRef::Environment {
                var_name: var.to_owned(),
            }
        }
        CredentialKind::ProfilePath => {
            let path = f.profile_path.trim();
            if path.is_empty() {
                return Err("Enter an absolute profile directory path.".into());
            }
            CredentialRef::ProfilePath {
                path: PathBuf::from(path),
            }
        }
    };

    let harness = match f.harness {
        HarnessKind::None => None,
        HarnessKind::File => {
            let path = f.file.trim();
            if !Path::new(path).is_absolute() {
                return Err("Enter an absolute path to the quota JSON file.".into());
            }
            Some(HarnessConfig::File {
                path: PathBuf::from(path),
            })
        }
        HarnessKind::Http => {
            let url = f.url.trim();
            if url.is_empty() {
                return Err("Enter a usage JSON HTTP(S) URL.".into());
            }
            if url.contains(['@', '?', '#'])
                && !previous.is_some_and(|p| {
                    matches!(&p.harness, Some(HarnessConfig::Http { url: saved, .. }) if saved == url)
                })
            {
                return Err(
                    "Use a clean endpoint URL without query parameters or embedded credentials."
                        .into(),
                );
            }
            let auth_header_env =
                (!f.auth_env.trim().is_empty()).then(|| f.auth_env.trim().to_owned());
            Some(HarnessConfig::Http {
                url: url.to_owned(),
                auth_header_env,
            })
        }
        HarnessKind::Cli => {
            let exe = f.executable.trim();
            if !Path::new(exe).is_absolute() {
                return Err("Enter an absolute path to the CLI executable.".into());
            }
            let raw_args = f.args.trim();
            let args = if raw_args.starts_with('[') {
                serde_json::from_str(raw_args)
                    .map_err(|_| "CLI arguments must be a JSON string array.".to_owned())?
            } else {
                raw_args.split_whitespace().map(str::to_owned).collect()
            };
            Some(HarnessConfig::Cli {
                executable: PathBuf::from(exe),
                args,
            })
        }
    };

    Ok(AccountConfig {
        account,
        enabled: f.enabled,
        credential,
        harness,
        base_url,
        cli_path,
        poll_seconds,
        ttl_seconds,
    })
}

fn validate_short_name(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > 20 || trimmed.chars().any(char::is_control) {
        return Err("Short name must be 1–20 characters without control characters.".into());
    }
    Ok(Some(trimmed.to_owned()))
}

fn build_short_name_edits(
    fields: &AccountEditor,
    account_id: &str,
    catalog: &DisplayCatalog,
) -> Result<Vec<DisplayEdit>, String> {
    let account_items: Vec<_> = catalog
        .items
        .iter()
        .filter(|item| item.id.account_id() == account_id)
        .collect();
    if !fields.group_short_names.is_empty() {
        let mut edits = Vec::with_capacity(fields.group_short_names.len());
        for group in &fields.group_short_names {
            if !group.id.is_valid() || group.id.account_id() != account_id {
                return Err("Invalid group identifier for short name.".into());
            }
            let short_alias = validate_short_name(&group.short_name)?;
            if account_items.iter().any(|item| item.id == group.id) {
                edits.push(DisplayEdit::SetShortAlias {
                    item: group.id.clone(),
                    short_alias,
                });
            }
        }
        return Ok(edits);
    }
    let single = validate_short_name(&fields.short_name)?;
    let primary = account_items
        .iter()
        .find(|item| matches!(item.metric, DisplayMetric::Group { .. }))
        .or_else(|| account_items.first())
        .copied();
    Ok(primary
        .map(|item| {
            vec![DisplayEdit::SetShortAlias {
                item: item.id.clone(),
                short_alias: single,
            }]
        })
        .unwrap_or_default())
}

fn available_name(base: &str, used: impl Fn(&str) -> bool, sep: &str) -> String {
    if !used(base) {
        return base.to_owned();
    }
    (2..)
        .map(|index| format!("{base}{sep}{index}"))
        .find(|candidate| !used(candidate))
        .expect("finite account set")
}

fn default_region_for(pool_id: &str) -> Option<String> {
    match pool_id {
        WORKBUDDY_AI_POOL_ID | TRAE_AI_POOL_ID => Some("intl".into()),
        WORKBUDDY_CN_POOL_ID | TRAE_CN_POOL_ID => Some("cn".into()),
        _ => None,
    }
}

fn default_tz_offset_for(pool_id: &str) -> Option<i32> {
    match pool_id {
        WORKBUDDY_CN_POOL_ID | TRAE_CN_POOL_ID => Some(480),
        _ => None,
    }
}

fn default_pool_config(pool_id: &str) -> PoolSyncConfig {
    PoolSyncConfig {
        enabled: false,
        widget: true,
        region: default_region_for(pool_id),
    }
}

fn load_credit_store(profile_dir: &Path) -> CreditPoolStore {
    let mut store: CreditPoolStore = fs::read(profile_dir.join(CREDIT_STORE_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<CreditPoolStore>(&bytes).ok())
        .filter(|s| s.schema_version == CREDIT_POOL_SCHEMA_VERSION)
        .unwrap_or_default();
    for stored in store.pools.values_mut() {
        if stored.snapshot.as_ref().is_some_and(|snap| !snap.valid()) {
            stored.snapshot = None;
        }
    }
    if !store.pools.contains_key(OPENAI_CREDITS_POOL_ID) {
        let legacy_opts = fs::read(profile_dir.join(LEGACY_OPENAI_SYNC_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<LegacyOpenaiOptions>(&bytes).ok());
        let legacy_grant = fs::read(profile_dir.join(LEGACY_OPENAI_GRANT_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<OpenaiGrant>(&bytes).ok())
            .filter(OpenaiGrant::valid);
        credits::hydrate_legacy_openai(
            &mut store,
            legacy_grant,
            legacy_opts.as_ref().map(|opts| opts.enabled),
            legacy_opts.as_ref().map(|opts| opts.widget),
        );
    }
    store
}

fn save_credit_store(profile_dir: &Path, store: &CreditPoolStore) -> Result<(), String> {
    write_json_atomic(&profile_dir.join(CREDIT_STORE_FILE), store)
        .map_err(|_| "Could not save credit pool settings.".to_owned())
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let bytes = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
    let pid = std::process::id();
    let mut temp_path = None;
    let mut file = None;
    for _ in 0..32 {
        let seq = ATOMIC_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".quotamochi-tmp-{pid}-{seq}.json"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(opened) => {
                temp_path = Some(candidate);
                file = Some(opened);
                break;
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    let Some(mut file) = file else {
        return Err(io::Error::new(
            ErrorKind::AlreadyExists,
            "could not allocate atomic temp file",
        ));
    };
    let temp_path = temp_path.expect("temp path allocated");
    let write_res = (|| -> io::Result<()> {
        file.write_all(&bytes)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        Ok(())
    })();
    drop(file);
    if let Err(err) = write_res {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }
    if let Err(err) = fs::rename(&temp_path, path) {
        // On Windows tests, rename over an existing file returns PermissionDenied / AlreadyExists.
        #[cfg(windows)]
        {
            if path.exists() {
                let _ = fs::remove_file(path);
                if fs::rename(&temp_path, path).is_ok() {
                    return Ok(());
                }
            }
        }
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }
    Ok(())
}

fn to_response(value: impl Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|_| "Invalid dashboard response.".into())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Clone, Default)]
    struct MockEffects {
        opened_urls: Arc<Mutex<Vec<String>>>,
        opened_dirs: Arc<Mutex<Vec<PathBuf>>>,
    }

    impl SystemEffects for MockEffects {
        fn open_https_url(&self, url: &str) -> Result<(), String> {
            let valid = validate_https_url(url)?;
            self.opened_urls.lock().unwrap().push(valid.to_owned());
            Ok(())
        }

        fn open_directory(&self, dir: &Path) -> Result<(), String> {
            self.opened_dirs.lock().unwrap().push(dir.to_path_buf());
            Ok(())
        }
    }

    fn new_core() -> (tempfile::TempDir, MockEffects, StandaloneCore) {
        let dir = tempfile::tempdir().unwrap();
        let effects = MockEffects::default();
        let core =
            StandaloneCore::open_with_options(dir.path().to_path_buf(), Box::new(effects.clone()), false)
                .unwrap();
        (dir, effects, core)
    }

    #[test]
    fn https_url_validator_accepts_clean_https_and_rejects_unsafe_inputs() {
        assert!(validate_https_url("https://github.com/lexingtonhibiki/quotamochi/releases").is_ok());
        assert!(validate_https_url("https://platform.openai.com/settings/billing").is_ok());
        assert!(validate_https_url("http://example.com").is_err());
        assert!(validate_https_url("file:///etc/passwd").is_err());
        assert!(validate_https_url("javascript:alert(1)").is_err());
        assert!(validate_https_url("https://user:pass@example.com").is_err());
        assert!(validate_https_url("https://-flag.example.com").is_err());
        assert!(validate_https_url("https://example.com/a b").is_err());
        assert!(validate_https_url("https://example.com/\nfoo").is_err());
        assert!(validate_https_url("https://").is_err());
        assert!(local_url("https://quotamochi.local/index.html"));
        assert!(local_url("quotamochi://local/index.html"));
        assert!(!local_url("https://evil.example/index.html"));
    }

    #[test]
    fn state_and_preferences_persist_across_reopen() {
        let (dir, effects, mut core) = new_core();
        let (state_val, deferred) = core.handle_action(Action::State).unwrap();
        assert!(deferred.is_none());
        assert_eq!(state_val["apiVersion"], API_VERSION);
        assert_eq!(state_val["updates"]["version"], VERSION);

        // Update language, sample interval, and theme preset.
        let (_, d_lang) = core
            .handle_action(Action::SetPreference {
                preference: Preference::Language(Language::Ja),
            })
            .unwrap();
        assert!(d_lang.is_none());

        let (_, d_interval) = core
            .handle_action(Action::SetPreference {
                preference: Preference::SampleIntervalSeconds(20),
            })
            .unwrap();
        assert!(matches!(
            d_interval,
            Some(DeferredWork::SetSampleInterval { seconds: 20 })
        ));

        core.handle_action(Action::ApplyTheme {
            preset: StudioPreset::Graphite,
        })
        .unwrap();
        core.save_window_size(1280, 760);

        // Open data dir & project URL through mocked SystemEffects.
        core.handle_action(Action::OpenDataDir).unwrap();
        core.handle_action(Action::OpenProject).unwrap();
        core.handle_action(Action::OpenRelease).unwrap();
        assert_eq!(effects.opened_dirs.lock().unwrap().as_slice(), &[dir.path().to_path_buf()]);
        assert_eq!(effects.opened_urls.lock().unwrap().len(), 2);
        assert!(effects.opened_urls.lock().unwrap()[0].starts_with("https://github.com/"));
        assert!(effects.opened_urls.lock().unwrap()[1].ends_with("/releases"));

        // Reopen from disk and confirm persistence.
        let reopened = StandaloneCore::open_with_options(
            dir.path().to_path_buf(),
            Box::new(effects),
            false,
        )
        .unwrap();
        let startup = reopened.startup();
        assert_eq!(startup.language, "ja");
        assert_eq!(startup.width, 1280);
        assert_eq!(startup.height, 760);
        assert_eq!(reopened.sample_interval_seconds(), 20);
        assert_eq!(reopened.theme.background, "#13171F");
    }

    #[test]
    fn account_crud_display_reorder_and_credit_pool_round_trip() {
        let (dir, _, mut core) = new_core();
        let file_a = dir.path().join("snap-a.json");
        let file_b = dir.path().join("snap-b.json");
        fs::write(&file_a, "{}").unwrap();
        fs::write(&file_b, "{}").unwrap();

        // Save two accounts via Action::SaveAccount.
        for (id, alias, short, path) in [
            ("acc-a", "Alpha", "ALP", &file_a),
            ("acc-b", "Beta", "BET", &file_b),
        ] {
            let fields = AccountEditor {
                id: id.into(),
                alias: alias.into(),
                name: alias.into(),
                short_name: short.into(),
                provider: local::CLAUDE_CODE_PROVIDER.into(),
                enabled: true,
                poll_seconds: "15".into(),
                ttl_seconds: "600".into(),
                credential: CredentialKind::None,
                harness: HarnessKind::File,
                file: path.to_string_lossy().into_owned(),
                ..Default::default()
            };

            let (_, deferred) = core
                .handle_action(Action::SaveAccount {
                    draft: Box::new(AccountDraft {
                        fields,
                        secret: String::new(),
                        agent_source: String::new(),
                    }),
                })
                .unwrap();
            assert!(matches!(
                deferred,
                Some(DeferredWork::ReloadScheduler {
                    refresh_account: Some(ref s)
                }) if s == id
            ));
        }

        // Verify state projection, MoveAccount, MoveDisplay, and SetDisplay.
        let (state_val, _) = core.handle_action(Action::State).unwrap();
        let rev = state_val["displayRevision"].as_u64().unwrap();
        let items = state_val["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["accountId"], "acc-a");
        assert_eq!(items[0]["short"], "ALP");
        assert_eq!(items[1]["accountId"], "acc-b");

        core.handle_action(Action::MoveAccount {
            account_id: "acc-b".into(),
            anchor_account_id: "acc-a".into(),
            before: true,
            revision: rev,
        })
        .unwrap();

        let (moved_val, _) = core.handle_action(Action::State).unwrap();
        let rev2 = moved_val["displayRevision"].as_u64().unwrap();
        assert_eq!(moved_val["items"][0]["accountId"], "acc-b");

        let first_id: DisplayItemId =
            serde_json::from_value(moved_val["items"][0]["id"].clone()).unwrap();
        core.handle_action(Action::SetDisplay {
            id: first_id,
            scope: api::Scope::Widget,
            enabled: false,
            revision: rev2,
        })
        .unwrap();
        let (toggled, _) = core.handle_action(Action::State).unwrap();
        assert_eq!(toggled["items"][0]["widget"], false);

        // Credit pool manual save, configure, and clear/disconnect.
        core.handle_action(Action::ConfigureCreditPool {
            pool_id: WORKBUDDY_CN_POOL_ID.into(),
            enabled: true,
            widget: true,
        })
        .unwrap();
        core.handle_action(Action::SaveManualCreditPool {
            pool_id: WORKBUDDY_CN_POOL_ID.into(),
            total_minor: Some(10_000),
            remaining_minor: Some(7_500),
            lots: vec![],
            clear: false,
        })
        .unwrap();
        let (st, _) = core.handle_action(Action::State).unwrap();
        let wb = st["creditPools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["poolId"] == WORKBUDDY_CN_POOL_ID)
            .unwrap();
        assert_eq!(wb["remainingMinor"], 7_500);
        assert_eq!(wb["totalMinor"], 10_000);

        core.handle_action(Action::SaveManualCreditPool {
            pool_id: WORKBUDDY_CN_POOL_ID.into(),
            total_minor: None,
            remaining_minor: None,
            lots: vec![],
            clear: true,
        })
        .unwrap();
        let (st_cleared, _) = core.handle_action(Action::State).unwrap();
        let wb_cleared = st_cleared["creditPools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["poolId"] == WORKBUDDY_CN_POOL_ID)
            .unwrap();
        assert!(wb_cleared.get("remainingMinor").is_none());

        // Delete account and verify removal.
        let (_, d_rm) = core
            .handle_action(Action::RemoveAccount {
                account_id: "acc-a".into(),
            })
            .unwrap();
        assert!(matches!(d_rm, Some(DeferredWork::ReloadScheduler { .. })));
        assert_eq!(core.configured_configs().len(), 1);
    }

    #[test]
    fn theme_patch_validates_contrast_and_disconnect_clears_credit_pool() {
        let (dir, _, mut core) = new_core();

        // Low-contrast theme patch is rejected cleanly.
        let bad = core.handle_action(Action::SetTheme {
            patch: ThemePatch {
                accent: Some("#FFFFFF".into()),
                background: Some("#F6F4EF".into()),
                surface: Some("#FFFFFF".into()),
                density: None,
                value_mode: None,
                show_countdown: None,
                low_threshold: None,
            },
        });
        assert!(bad.is_err());

        // High-contrast Terracotta-style custom light theme saves cleanly.
        core.handle_action(Action::SetTheme {
            patch: ThemePatch {
                accent: Some("#C24A24".into()),
                background: Some("#FAF5EE".into()),
                surface: Some("#FFFDF9".into()),
                density: Some(quota_core::Density::Compact),
                value_mode: None,
                show_countdown: Some(true),
                low_threshold: Some(12),
            },
        })
        .unwrap();
        let (st, _) = core.handle_action(Action::State).unwrap();
        assert_eq!(st["theme"]["accent"], "#C24A24");
        assert_eq!(st["theme"]["lowThreshold"], 12);

        // Agent source JSON template creates a file-harness account.
        let snap = dir.path().join("agent-snap.json");
        fs::write(&snap, "{}").unwrap();
        let template = json!({
            "type": "quotamochi.source",
            "schemaVersion": 1,
            "account": { "id": "my-agent", "name": "My Agent", "provider": "my-agent" },
            "harness": { "kind": "file", "path": snap.to_string_lossy() }
        })
        .to_string();
        let fields = AccountEditor {
            provider: "harness".into(),
            ..Default::default()
        };
        core.handle_action(Action::SaveAccount {
            draft: Box::new(AccountDraft {
                fields,
                secret: String::new(),
                agent_source: template,
            }),
        })
        .unwrap();
        assert_eq!(core.configured_configs().len(), 1);
        assert_eq!(core.configured_configs()[0].account.id, "my-agent");

        // Save then disconnect+clear a credit pool.
        core.handle_action(Action::SaveManualCreditPool {
            pool_id: TRAE_CN_POOL_ID.into(),
            total_minor: Some(500),
            remaining_minor: Some(320),
            lots: vec![],
            clear: false,
        })
        .unwrap();
        core.handle_action(Action::DisconnectCreditPool {
            pool_id: TRAE_CN_POOL_ID.into(),
            clear_record: true,
        })
        .unwrap();
        let (st2, _) = core.handle_action(Action::State).unwrap();
        let tc = st2["creditPools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["poolId"] == TRAE_CN_POOL_ID)
            .unwrap();
        assert_eq!(tc["enabled"], false);
        assert!(tc.get("remainingMinor").is_none());
    }

    #[test]
    fn raw_request_envelope_handles_valid_and_invalid_messages() {
        let (_dir, _, mut core) = new_core();
        let raw_ok = serde_json::to_string(&Request {
            api_version: API_VERSION,
            id: 42,
            action: Action::CheckRelease,
        })
        .unwrap();
        let (reply, deferred) = core.handle_raw_request(&raw_ok).unwrap();
        assert!(matches!(
            reply,
            Reply::Response {
                id: 42,
                result: Ok(_)
            }
        ));
        assert!(matches!(deferred, Some(DeferredWork::CheckRelease { .. })));

        core.apply_release_check(Ok(quota_adapters::releases::Release {
            tag: "v9.9.9".into(),
            url: "https://github.com/lexingtonhibiki/quotamochi/releases/tag/v9.9.9".into(),
            update_available: true,
        }));
        let (st, _) = core.handle_action(Action::State).unwrap();
        assert_eq!(st["updates"]["status"]["kind"], "available");
        assert_eq!(st["updates"]["status"]["value"], "v9.9.9");

        // Invalid action still returns an error Reply bound to request id.
        let (bad_reply, bad_def) = core
            .handle_raw_request(r#"{"apiVersion":1,"id":99,"action":{"type":"nope"}}"#)
            .unwrap();
        assert!(bad_def.is_none());
        assert!(matches!(
            bad_reply,
            Reply::Response {
                id: 99,
                result: Err(_)
            }
        ));
    }

    #[test]
    fn rejects_windows_credential_manager_on_standalone_unix_core() {
        let (_dir, _, mut core) = new_core();
        let fields = AccountEditor {
            provider: "deepseek".into(),
            enabled: true,
            poll_seconds: "60".into(),
            ttl_seconds: "1200".into(),
            credential: CredentialKind::WindowsCredential,
            ..Default::default()
        };
        let err = core
            .handle_action(Action::SaveAccount {
                draft: Box::new(AccountDraft {
                    fields,
                    secret: "sk-test".into(),
                    agent_source: String::new(),
                }),
            })
            .unwrap_err();
        assert!(err.contains("Windows Credential Manager"));
    }
}
