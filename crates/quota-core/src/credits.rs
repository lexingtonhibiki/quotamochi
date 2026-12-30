use std::{
    cmp::Ordering,
    collections::BTreeMap,
    path::PathBuf,
    time::Duration,
};

use chrono::{DateTime, FixedOffset, NaiveDate, TimeDelta, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    config::{HarnessConfig, Language},
    dashboard::OpenaiGrant,
    valid_id, Unit,
};

pub const CREDIT_POOL_SCHEMA_VERSION: u8 = 1;
pub const CREDIT_SYNC_INTERVAL_SECS: u64 = 900;
pub const CREDIT_STALE_AGE_SECS: i64 = 30 * 60;
pub const DEFAULT_CUSTOM_POOL_POLL_SECONDS: u64 = 300;
pub const MIN_CUSTOM_POOL_POLL_SECONDS: u64 = 30;
pub const DEFAULT_CUSTOM_POOL_TTL_SECONDS: u64 = 1800;
const MAX_CLOCK_SKEW_SECS: i64 = 5 * 60;

pub const OPENAI_CREDITS_POOL_ID: &str = "openai-credits";
pub const WORKBUDDY_AI_POOL_ID: &str = "workbuddy-ai";
pub const WORKBUDDY_CN_POOL_ID: &str = "workbuddy-cn";
pub const TRAE_AI_POOL_ID: &str = "trae-ai-credits";
pub const TRAE_CN_POOL_ID: &str = "trae-cn-credits";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreditPoolDescriptor {
    pub pool_id: &'static str,
    pub provider: &'static str,
    pub label: &'static str,
    pub short_label: &'static str,
    pub unit: Unit,
    pub scale: u8,
    pub supports_web_sync: bool,
    pub browser_dir: &'static str,
    pub console_url: &'static str,
    pub deduction_order: Option<&'static str>,
}

pub const BUILTIN_CREDIT_POOLS: [CreditPoolDescriptor; 5] = [
    CreditPoolDescriptor {
        pool_id: OPENAI_CREDITS_POOL_ID,
        provider: "openai-credits",
        label: "OpenAI API",
        short_label: "OA",
        unit: Unit::Usd,
        scale: 2,
        supports_web_sync: true,
        browser_dir: "openai-browser",
        console_url: "https://platform.openai.com/settings/organization/billing/credit-grants",
        deduction_order: None,
    },
    CreditPoolDescriptor {
        pool_id: WORKBUDDY_AI_POOL_ID,
        provider: "workbuddy",
        label: "WorkBuddy",
        short_label: "WB",
        unit: Unit::Credit,
        scale: 2,
        supports_web_sync: false,
        browser_dir: "credit-browsers/workbuddy-ai",
        console_url: "https://www.workbuddy.ai/profile/plans-usage",
        deduction_order: Some("模型专属优先 → 临期优先 → 同到期日基础优先"),
    },
    CreditPoolDescriptor {
        pool_id: WORKBUDDY_CN_POOL_ID,
        provider: "workbuddy",
        label: "WorkBuddy CN",
        short_label: "WB",
        unit: Unit::Credit,
        scale: 2,
        supports_web_sync: false,
        browser_dir: "credit-browsers/workbuddy-cn",
        console_url: "https://www.workbuddy.cn/profile/plans-usage",
        deduction_order: Some("模型专属优先 → 临期优先 → 同到期日基础优先"),
    },
    CreditPoolDescriptor {
        pool_id: TRAE_AI_POOL_ID,
        provider: "trae-ai",
        label: "Trae",
        short_label: "TR",
        unit: Unit::Usd,
        scale: 2,
        supports_web_sync: false,
        browser_dir: "credit-browsers/trae-ai-credits",
        console_url: "https://www.trae.ai/account-setting#usage",
        deduction_order: Some("优先扣基础美元额度 → 赠送美元额度 → 即用即付 (每 $3 结算)"),
    },
    CreditPoolDescriptor {
        pool_id: TRAE_CN_POOL_ID,
        provider: "trae-cn",
        label: "Trae CN",
        short_label: "TC",
        unit: Unit::Credit,
        scale: 0,
        supports_web_sync: false,
        browser_dir: "credit-browsers/trae-cn-credits",
        console_url: "https://www.trae.cn/dashboard",
        deduction_order: Some("临期优先；同到期日优先扣奖励积分 > 会员积分 > 增购积分"),
    },
];

pub fn pool_descriptor(pool_id: &str) -> Option<&'static CreditPoolDescriptor> {
    BUILTIN_CREDIT_POOLS
        .iter()
        .find(|desc| desc.pool_id == pool_id)
}

/// Formats an exact integer minor-unit amount without floating-point rounding.
///
/// - `Usd` and `Cny` always show at least 2 decimal digits (e.g. `$42.50`, `$0.00`, `¥24.60`).
/// - `Credit`, `Request`, and `Token` trim `.00` when the fractional part is zero
///   (e.g. `2,450 积分` / `2,450 credits`), while preserving non-zero fractional digits
///   (e.g. `2,987.45 积分`).
pub fn format_minor(minor: u64, scale: u8, unit: Unit, english: bool) -> String {
    format_minor_lang(
        minor,
        scale,
        unit,
        if english { Language::En } else { Language::ZhCn },
    )
}

/// Formats an exact integer minor-unit amount localized for any of the 10 supported UI languages.
pub fn format_minor_lang(minor: u64, scale: u8, unit: Unit, lang: Language) -> String {
    let divisor = pow10(scale);
    let whole = minor / divisor;
    let frac = minor % divisor;
    let mut num = group_thousands(whole);

    let force_two_decimals = matches!(unit, Unit::Usd | Unit::Cny);
    if scale > 0 {
        if force_two_decimals || frac > 0 {
            num.push('.');
            let width = usize::from(scale);
            let frac_str = format!("{frac:0width$}");
            num.push_str(&frac_str);
        }
    } else if force_two_decimals {
        num.push_str(".00");
    }

    match unit {
        Unit::Usd => format!("${num}"),
        Unit::Cny => format!("¥{num}"),
        Unit::Credit => {
            let suffix = match lang {
                Language::ZhCn => "积分",
                Language::ZhTw => "積分",
                Language::En => "credits",
                Language::Ja => "クレジット",
                Language::Ko => "크레딧",
                Language::Ru => "кред.",
                Language::De => "Credits",
                Language::Fr => "crédits",
                Language::Es => "créditos",
                Language::PtBr => "créditos",
            };
            format!("{num} {suffix}")
        }
        Unit::Request => {
            let suffix = match lang {
                Language::ZhCn | Language::ZhTw => "次",
                Language::En | Language::Fr | Language::PtBr => "req",
                Language::Ja => "回",
                Language::Ko => "회",
                Language::Ru => "запр.",
                Language::De => "Anfr.",
                Language::Es => "sol.",
            };
            format!("{num} {suffix}")
        }
        Unit::Token => format!("{num} tokens"),
    }
}

/// Parses a non-negative decimal string into exact integer minor units at `scale`.
///
/// Rejects negative numbers, malformed decimals, precision exceeding `scale`, and u64 overflow.
pub fn parse_minor(raw: &str, scale: u8) -> Result<u64, &'static str> {
    if scale > 9 {
        return Err("INVALID_SCALE");
    }
    let cleaned = raw.trim().replace(',', "");
    if cleaned.is_empty() {
        return Err("INVALID_AMOUNT");
    }
    let (whole_str, frac_str) = match cleaned.split_once('.') {
        Some((w, f)) => (w, Some(f)),
        None => (cleaned.as_str(), None),
    };
    if whole_str.is_empty() || !whole_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err("INVALID_AMOUNT");
    }
    let whole: u64 = whole_str.parse().map_err(|_| "AMOUNT_OVERFLOW")?;
    let divisor = pow10(scale);
    let whole_minor = whole.checked_mul(divisor).ok_or("AMOUNT_OVERFLOW")?;

    let frac_minor = match frac_str {
        None => 0u64,
        Some(f) => {
            if f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()) {
                return Err("INVALID_AMOUNT");
            }
            let scale_usize = usize::from(scale);
            if f.len() > scale_usize {
                return Err("INVALID_AMOUNT_PRECISION");
            }
            let raw_frac: u64 = f.parse().map_err(|_| "AMOUNT_OVERFLOW")?;
            let pad = pow10((scale_usize - f.len()) as u8);
            raw_frac.checked_mul(pad).ok_or("AMOUNT_OVERFLOW")?
        }
    };

    whole_minor
        .checked_add(frac_minor)
        .ok_or("AMOUNT_OVERFLOW")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum LotExpiry {
    At {
        at: DateTime<Utc>,
    },
    Date {
        date: NaiveDate,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tz_offset_minutes: Option<i32>,
    },
    Perpetual,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreditLot {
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
    pub effective_at: Option<DateTime<Utc>>,
    pub expiry: LotExpiry,
}

impl CreditLot {
    pub fn validate(&self) -> Result<(), &'static str> {
        if let Some(total) = self.total_minor {
            if self.remaining_minor > total {
                return Err("INVALID_LOT_AMOUNT");
            }
        }
        if let (Some(received), LotExpiry::Date { date, .. }) = (self.received_on, self.expiry) {
            if date < received {
                return Err("INVALID_LOT_DATES");
            }
        }
        if let (Some(effective), LotExpiry::At { at }) = (self.effective_at, self.expiry) {
            if at < effective {
                return Err("INVALID_LOT_DATES");
            }
        }
        if let LotExpiry::Date {
            tz_offset_minutes: Some(offset),
            ..
        } = self.expiry
        {
            if !(-840..=840).contains(&offset) {
                return Err("INVALID_TZ_OFFSET");
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreditPoolSnapshot {
    pub schema_version: u8,
    pub pool_id: String,
    pub provider: String,
    pub label: String,
    pub short_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    pub unit: Unit,
    pub scale: u8,
    pub automatic: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_minor: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_minor: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lots: Vec<CreditLot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deduction_order: Option<String>,
    pub recorded_at: DateTime<Utc>,
}

impl CreditPoolSnapshot {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.schema_version != CREDIT_POOL_SCHEMA_VERSION {
            return Err("INVALID_CREDIT_POOL_VERSION");
        }
        if !valid_id(&self.pool_id) || !valid_id(&self.provider) || self.scale > 9 {
            return Err("INVALID_CREDIT_POOL_IDENTITY");
        }
        if let (Some(rem), Some(tot)) = (self.remaining_minor, self.total_minor) {
            if rem > tot {
                return Err("INVALID_POOL_TOTAL");
            }
        }
        for lot in &self.lots {
            lot.validate()?;
        }
        Ok(())
    }

    pub fn valid(&self) -> bool {
        self.validate().is_ok()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PoolSyncStatus {
    #[default]
    Idle,
    Synced,
    AuthRequired,
    Offline,
    ParseError,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct PoolSyncConfig {
    pub enabled: bool,
    pub widget: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
}

impl Default for PoolSyncConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            widget: true,
            region: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolSyncState {
    pub status: PoolSyncStatus,
    pub pending: bool,
    pub consecutive_failures: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_attempt_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PoolFreshness {
    Fresh,
    StaleAge,
    StaleOffline,
    StalePastExpiry,
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpiryUrgency {
    Normal,
    Soon,
    Urgent,
    Expired,
    Exhausted,
    Perpetual,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LotStatus {
    Pending,
    Active,
    ExpiringSoon,
    Expired,
    Exhausted,
    Perpetual,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NearestExpiry {
    pub expiry: LotExpiry,
    pub expiring_minor: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days_left: Option<i64>,
    pub partial: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvaluatedLot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_minor: Option<u64>,
    pub remaining_minor: u64,
    pub remaining_text_zh: String,
    pub remaining_text_en: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_text_zh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_text_en: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received_on: Option<NaiveDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_at: Option<DateTime<Utc>>,
    pub expiry: LotExpiry,
    pub status: LotStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days_left: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvaluatedCreditPool {
    pub pool_id: String,
    pub provider: String,
    pub label: String,
    pub short_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    pub unit: Unit,
    pub scale: u8,
    pub automatic: bool,
    pub supports_web_sync: bool,
    pub console_url: String,
    pub browser_dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deduction_order: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_minor: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_minor: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_text_zh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_text_en: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_text_zh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_text_en: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pct: Option<f64>,
    pub exhausted: bool,
    pub available: bool,
    pub active_lot_count: usize,
    pub expired_lot_count: usize,
    #[serde(default)]
    pub lots: Vec<EvaluatedLot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nearest_expiry: Option<NearestExpiry>,
    pub urgency: ExpiryUrgency,
    pub freshness: PoolFreshness,
    pub stale: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorded_at: Option<DateTime<Utc>>,
    pub lot_sum_mismatch: bool,
}

fn default_custom_pool_poll_seconds() -> u64 {
    DEFAULT_CUSTOM_POOL_POLL_SECONDS
}

fn default_custom_pool_ttl_seconds() -> u64 {
    DEFAULT_CUSTOM_POOL_TTL_SECONDS
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CustomCreditPoolDefinition {
    pub pool_id: String,
    pub provider: String,
    pub label: String,
    pub short_label: String,
    pub unit: Unit,
    pub scale: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub console_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deduction_order: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<HarnessConfig>,
    #[serde(default = "default_custom_pool_poll_seconds")]
    pub poll_seconds: u64,
    #[serde(default = "default_custom_pool_ttl_seconds")]
    pub ttl_seconds: u64,
}

impl CustomCreditPoolDefinition {
    pub fn validate(&self) -> Result<(), &'static str> {
        if pool_descriptor(&self.pool_id).is_some() {
            return Err("BUILTIN_POOL_CONFLICT");
        }
        if !valid_id(&self.pool_id) || !valid_id(&self.provider) {
            return Err("INVALID_CREDIT_POOL_IDENTITY");
        }
        if !valid_pool_text(&self.label, 96) {
            return Err("INVALID_POOL_LABEL");
        }
        if !valid_pool_text(&self.short_label, 20) {
            return Err("INVALID_POOL_SHORT_LABEL");
        }
        if self.scale > 9 {
            return Err("INVALID_SCALE");
        }
        if let Some(url) = &self.console_url {
            if !valid_https_url(url) {
                return Err("INVALID_CONSOLE_URL");
            }
        }
        if let Some(order) = &self.deduction_order {
            if !valid_pool_text(order, 160) {
                return Err("INVALID_DEDUCTION_ORDER");
            }
        }
        if self.ttl_seconds == 0 {
            return Err("INVALID_TTL_SECONDS");
        }
        if let Some(harness) = &self.harness {
            if self.poll_seconds < MIN_CUSTOM_POOL_POLL_SECONDS {
                return Err("INVALID_POLL_SECONDS");
            }
            validate_pool_harness(harness)?;
        }
        Ok(())
    }

    pub fn valid(&self) -> bool {
        self.validate().is_ok()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedPoolSpec {
    pub pool_id: String,
    pub provider: String,
    pub label: String,
    pub short_label: String,
    pub unit: Unit,
    pub scale: u8,
    pub custom: bool,
    pub supports_web_sync: bool,
    pub browser_dir: String,
    pub console_url: String,
    pub deduction_order: Option<String>,
    pub harness: Option<HarnessConfig>,
    pub poll_seconds: u64,
    pub ttl_seconds: u64,
}

impl From<&CreditPoolDescriptor> for ResolvedPoolSpec {
    fn from(desc: &CreditPoolDescriptor) -> Self {
        Self {
            pool_id: desc.pool_id.to_owned(),
            provider: desc.provider.to_owned(),
            label: desc.label.to_owned(),
            short_label: desc.short_label.to_owned(),
            unit: desc.unit,
            scale: desc.scale,
            custom: false,
            supports_web_sync: desc.supports_web_sync,
            browser_dir: desc.browser_dir.to_owned(),
            console_url: desc.console_url.to_owned(),
            deduction_order: desc.deduction_order.map(str::to_owned),
            harness: None,
            poll_seconds: CREDIT_SYNC_INTERVAL_SECS,
            ttl_seconds: CREDIT_STALE_AGE_SECS as u64,
        }
    }
}

impl From<&CustomCreditPoolDefinition> for ResolvedPoolSpec {
    fn from(def: &CustomCreditPoolDefinition) -> Self {
        Self {
            pool_id: def.pool_id.clone(),
            provider: def.provider.clone(),
            label: def.label.clone(),
            short_label: def.short_label.clone(),
            unit: def.unit,
            scale: def.scale,
            custom: true,
            supports_web_sync: false,
            browser_dir: format!("credit-browsers/{}", def.pool_id),
            console_url: def.console_url.clone().unwrap_or_default(),
            deduction_order: def.deduction_order.clone(),
            harness: def.harness.clone(),
            poll_seconds: def.poll_seconds,
            ttl_seconds: def.ttl_seconds,
        }
    }
}

pub fn resolve_pool_spec(pool_id: &str, store: &CreditPoolStore) -> Option<ResolvedPoolSpec> {
    if let Some(desc) = pool_descriptor(pool_id) {
        return Some(ResolvedPoolSpec::from(desc));
    }
    store
        .pools
        .get(pool_id)
        .and_then(|entry| entry.definition.as_ref())
        .filter(|def| def.pool_id == pool_id && def.valid())
        .map(ResolvedPoolSpec::from)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct StoredCreditPool {
    pub config: PoolSyncConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<CustomCreditPoolDefinition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<CreditPoolSnapshot>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreditPoolStore {
    pub schema_version: u8,
    #[serde(default)]
    pub pools: BTreeMap<String, StoredCreditPool>,
}

impl Default for CreditPoolStore {
    fn default() -> Self {
        Self {
            schema_version: CREDIT_POOL_SCHEMA_VERSION,
            pools: BTreeMap::new(),
        }
    }
}

/// Zero-loss legacy migration from `openai-grant.json` and `openai-sync.json`.
///
/// Only populates `openai-credits` when absent from `store.pools`, preserving existing
/// login sessions (`openai-browser`) and cent-exact grant values without forcing re-login.
pub fn hydrate_legacy_openai(
    store: &mut CreditPoolStore,
    legacy_grant: Option<OpenaiGrant>,
    legacy_enabled: Option<bool>,
    legacy_widget: Option<bool>,
) -> bool {
    if store.pools.contains_key(OPENAI_CREDITS_POOL_ID) {
        return false;
    }
    let valid_grant = legacy_grant.filter(OpenaiGrant::valid);
    if valid_grant.is_none() && legacy_enabled.is_none() && legacy_widget.is_none() {
        return false;
    }

    let desc = pool_descriptor(OPENAI_CREDITS_POOL_ID).expect("openai-credits builtin");
    let config = PoolSyncConfig {
        enabled: legacy_enabled.unwrap_or(false),
        widget: legacy_widget.unwrap_or(true),
        region: None,
    };

    let snapshot = valid_grant.map(|grant| {
        let total_minor = Some(u64::from(grant.total_cents));
        let remaining_minor = grant.remaining_cents.map(u64::from);
        let mut lots = Vec::new();
        if let Some(date) = grant.expires_on {
            if let Some(expiring) = grant.expiring_cents {
                let exp_minor = u64::from(expiring);
                let sole_lot = remaining_minor == Some(exp_minor);
                lots.push(CreditLot {
                    lot_id: None,
                    source: Some("grant".into()),
                    scope: None,
                    total_minor: sole_lot.then_some(u64::from(grant.total_cents)),
                    remaining_minor: exp_minor,
                    received_on: None,
                    effective_at: None,
                    expiry: LotExpiry::Date {
                        date,
                        tz_offset_minutes: None,
                    },
                });
                if let Some(rem) = remaining_minor {
                    if rem > exp_minor {
                        lots.push(CreditLot {
                            lot_id: None,
                            source: Some("grant".into()),
                            scope: None,
                            total_minor: None,
                            remaining_minor: rem - exp_minor,
                            received_on: None,
                            effective_at: None,
                            expiry: LotExpiry::Unknown,
                        });
                    }
                }
            } else if let Some(rem) = remaining_minor {
                lots.push(CreditLot {
                    lot_id: None,
                    source: Some("grant".into()),
                    scope: None,
                    total_minor,
                    remaining_minor: rem,
                    received_on: None,
                    effective_at: None,
                    expiry: LotExpiry::Date {
                        date,
                        tz_offset_minutes: None,
                    },
                });
            }
        }

        CreditPoolSnapshot {
            schema_version: CREDIT_POOL_SCHEMA_VERSION,
            pool_id: desc.pool_id.into(),
            provider: desc.provider.into(),
            label: desc.label.into(),
            short_label: desc.short_label.into(),
            organization: None,
            unit: desc.unit,
            scale: desc.scale,
            automatic: grant.automatic,
            total_minor,
            remaining_minor,
            lots,
            deduction_order: desc.deduction_order.map(str::to_owned),
            recorded_at: grant.recorded_at,
        }
    });

    store.pools.insert(
        OPENAI_CREDITS_POOL_ID.into(),
        StoredCreditPool {
            config,
            definition: None,
            snapshot,
        },
    );
    true
}

/// Projects an evaluated `openai-credits` pool back into the legacy `OpenaiGrant` DTO
/// for wire backward compatibility.
pub fn to_legacy_openai_grant(evaluated: &EvaluatedCreditPool) -> Option<OpenaiGrant> {
    let recorded_at = evaluated.recorded_at?;
    let total_cents = evaluated
        .total_minor
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(0);
    let remaining_cents = evaluated
        .remaining_minor
        .and_then(|v| u32::try_from(v).ok());
    let (expires_on, expiring_cents) = match evaluated.nearest_expiry {
        Some(ne) => {
            let date = match ne.expiry {
                LotExpiry::Date { date, .. } => Some(date),
                LotExpiry::At { at } => Some(at.date_naive()),
                LotExpiry::Perpetual | LotExpiry::Unknown => None,
            };
            let cents = date.and_then(|_| u32::try_from(ne.expiring_minor).ok());
            (date, cents)
        }
        None => (None, None),
    };
    let grant = OpenaiGrant {
        automatic: evaluated.automatic,
        expires_on,
        expiring_cents,
        total_cents,
        remaining_cents,
        recorded_at,
    };
    grant.valid().then_some(grant)
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreditReaderRequest {
    pub profile_dir: PathBuf,
    pub pool_id: String,
    pub browser_dir: String,
    pub url: String,
    pub interactive: bool,
    pub reader_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreditReaderLot {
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

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreditReaderOk {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_minor: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_minor: Option<u64>,
    #[serde(default)]
    pub lots: Vec<CreditReaderLot>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum CreditReaderOutcome {
    Ok {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        organization: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        total_minor: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        remaining_minor: Option<u64>,
        #[serde(default)]
        lots: Vec<CreditReaderLot>,
    },
    AuthRequired {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
    },
    Cancelled,
    NetworkError {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    Timeout,
    ParseError {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
}

impl CreditReaderOutcome {
    pub fn ok(data: CreditReaderOk) -> Self {
        Self::Ok {
            organization: data.organization,
            total_minor: data.total_minor,
            remaining_minor: data.remaining_minor,
            lots: data.lots,
        }
    }

    pub fn into_ok(self) -> Option<CreditReaderOk> {
        match self {
            Self::Ok {
                organization,
                total_minor,
                remaining_minor,
                lots,
            } => Some(CreditReaderOk {
                organization,
                total_minor,
                remaining_minor,
                lots,
            }),
            _ => None,
        }
    }
}

/// Validates and aggregates a `CreditReaderOk` payload into a `CreditPoolSnapshot` for a
/// built-in pool, preserving every individual lot and using overflow-safe integer arithmetic.
pub fn aggregate_reader_ok(
    pool_id: &str,
    data: &CreditReaderOk,
    now: DateTime<Utc>,
) -> Result<CreditPoolSnapshot, &'static str> {
    let desc = pool_descriptor(pool_id).ok_or("UNKNOWN_CREDIT_POOL")?;
    let spec = ResolvedPoolSpec::from(desc);
    aggregate_reader_ok_for(&spec, data, now)
}

/// Validates and aggregates a `CreditReaderOk` payload into a `CreditPoolSnapshot` for any
/// resolved built-in or custom credit pool specification.
pub fn aggregate_reader_ok_for(
    spec: &ResolvedPoolSpec,
    data: &CreditReaderOk,
    now: DateTime<Utc>,
) -> Result<CreditPoolSnapshot, &'static str> {
    let mut lots = Vec::with_capacity(data.lots.len());
    let mut sum_remaining: u64 = 0;
    let mut sum_total: Option<u64> = Some(0);

    for raw in &data.lots {
        if raw.total_minor == Some(0) {
            return Err("INVALID_LOT_AMOUNT");
        }
        if raw.total_minor.is_some_and(|tot| raw.remaining_minor > tot) {
            return Err("INVALID_LOT_AMOUNT");
        }
        if raw.perpetual && (raw.expires_on.is_some() || raw.expires_at.is_some()) {
            return Err("INVALID_LOT_EXPIRY");
        }
        if raw.expires_on.is_some() && raw.expires_at.is_some() {
            return Err("INVALID_LOT_EXPIRY");
        }
        if let (Some(received), Some(expires)) = (raw.received_on, raw.expires_on) {
            if expires < received {
                return Err("INVALID_LOT_DATES");
            }
        }
        let expiry = if let Some(at) = raw.expires_at {
            LotExpiry::At { at }
        } else if let Some(date) = raw.expires_on {
            LotExpiry::Date {
                date,
                tz_offset_minutes: None,
            }
        } else if raw.perpetual {
            LotExpiry::Perpetual
        } else {
            LotExpiry::Unknown
        };

        sum_remaining = sum_remaining
            .checked_add(raw.remaining_minor)
            .ok_or("AMOUNT_OVERFLOW")?;
        sum_total = match (sum_total, raw.total_minor) {
            (Some(acc), Some(tot)) => Some(acc.checked_add(tot).ok_or("AMOUNT_OVERFLOW")?),
            _ => None,
        };

        let lot = CreditLot {
            lot_id: sanitize_text(raw.lot_id.as_deref(), 64),
            source: sanitize_text(raw.source.as_deref(), 48),
            scope: sanitize_text(raw.scope.as_deref(), 64),
            total_minor: raw.total_minor,
            remaining_minor: raw.remaining_minor,
            received_on: raw.received_on,
            effective_at: None,
            expiry,
        };
        lot.validate()?;
        lots.push(lot);
    }

    let remaining_minor = data.remaining_minor.or(Some(sum_remaining));
    let total_minor = data.total_minor.or(sum_total);

    if let (Some(rem), Some(tot)) = (remaining_minor, total_minor) {
        if rem > tot {
            return Err("INVALID_POOL_TOTAL");
        }
    }

    let snapshot = CreditPoolSnapshot {
        schema_version: CREDIT_POOL_SCHEMA_VERSION,
        pool_id: spec.pool_id.clone(),
        provider: spec.provider.clone(),
        label: spec.label.clone(),
        short_label: spec.short_label.clone(),
        organization: sanitize_text(data.organization.as_deref(), 64),
        unit: spec.unit,
        scale: spec.scale,
        automatic: true,
        total_minor,
        remaining_minor,
        lots,
        deduction_order: spec.deduction_order.clone(),
        recorded_at: now,
    };
    snapshot.validate()?;
    Ok(snapshot)
}

/// Builds a validated manual `CreditPoolSnapshot` for a built-in credit pool.
pub fn build_manual_snapshot(
    pool_id: &str,
    total_minor: Option<u64>,
    remaining_minor: Option<u64>,
    lots: Vec<CreditLot>,
    organization: Option<String>,
    now: DateTime<Utc>,
) -> Result<CreditPoolSnapshot, &'static str> {
    let desc = pool_descriptor(pool_id).ok_or("UNKNOWN_CREDIT_POOL")?;
    let spec = ResolvedPoolSpec::from(desc);
    build_manual_snapshot_for(&spec, total_minor, remaining_minor, lots, organization, now)
}

/// Builds a validated manual `CreditPoolSnapshot` for any resolved built-in or custom pool spec.
pub fn build_manual_snapshot_for(
    spec: &ResolvedPoolSpec,
    total_minor: Option<u64>,
    remaining_minor: Option<u64>,
    lots: Vec<CreditLot>,
    organization: Option<String>,
    now: DateTime<Utc>,
) -> Result<CreditPoolSnapshot, &'static str> {
    if remaining_minor.is_none() && lots.is_empty() {
        return Err("MISSING_AMOUNT");
    }
    for lot in &lots {
        lot.validate()?;
    }
    if let (Some(rem), Some(tot)) = (remaining_minor, total_minor) {
        if rem > tot {
            return Err("INVALID_POOL_TOTAL");
        }
    }
    let snapshot = CreditPoolSnapshot {
        schema_version: CREDIT_POOL_SCHEMA_VERSION,
        pool_id: spec.pool_id.clone(),
        provider: spec.provider.clone(),
        label: spec.label.clone(),
        short_label: spec.short_label.clone(),
        organization: sanitize_text(organization.as_deref(), 64),
        unit: spec.unit,
        scale: spec.scale,
        automatic: false,
        total_minor,
        remaining_minor,
        lots,
        deduction_order: spec.deduction_order.clone(),
        recorded_at: now,
    };
    snapshot.validate()?;
    Ok(snapshot)
}

/// Pure sync-delay state machine eliminating cold-start Chromium storms and
/// indefinite auth-failure loops.
pub fn next_sync_delay(
    status: PoolSyncStatus,
    failures: u8,
    recorded_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    startup: bool,
) -> Option<Duration> {
    if status == PoolSyncStatus::AuthRequired {
        return None;
    }
    if startup {
        if let Some(at) = recorded_at {
            let age = now.signed_duration_since(at).num_seconds();
            if (0..CREDIT_SYNC_INTERVAL_SECS as i64).contains(&age) {
                let wait = (CREDIT_SYNC_INTERVAL_SECS as i64 - age).clamp(20, 900) as u64;
                return Some(Duration::from_secs(wait));
            }
        }
        return Some(Duration::from_secs(25));
    }
    match status {
        PoolSyncStatus::AuthRequired => None,
        PoolSyncStatus::Offline | PoolSyncStatus::ParseError => {
            let shift = u32::from(failures.saturating_sub(1).min(2));
            let secs = (CREDIT_SYNC_INTERVAL_SECS << shift).min(3600);
            Some(Duration::from_secs(secs))
        }
        PoolSyncStatus::Idle | PoolSyncStatus::Synced | PoolSyncStatus::Cancelled => {
            Some(Duration::from_secs(CREDIT_SYNC_INTERVAL_SECS))
        }
    }
}

/// Evaluates a credit pool at fixed `(now, local_today)` into the single source of truth
/// consumed by Native Widget, Web Overview, and CLI (`aqd`).
pub fn evaluate_pool(
    pool_id: &str,
    snapshot: Option<&CreditPoolSnapshot>,
    sync_state: Option<&PoolSyncState>,
    now: DateTime<Utc>,
    local_today: NaiveDate,
) -> EvaluatedCreditPool {
    let spec = pool_descriptor(pool_id)
        .map(ResolvedPoolSpec::from)
        .unwrap_or_else(|| ResolvedPoolSpec {
            pool_id: pool_id.to_owned(),
            provider: snapshot
                .map(|s| s.provider.clone())
                .unwrap_or_else(|| pool_id.to_owned()),
            label: snapshot
                .map(|s| s.label.clone())
                .unwrap_or_else(|| pool_id.to_owned()),
            short_label: snapshot
                .map(|s| s.short_label.clone())
                .unwrap_or_else(|| {
                    pool_id
                        .chars()
                        .take(2)
                        .flat_map(char::to_uppercase)
                        .collect()
                }),
            unit: snapshot.map(|s| s.unit).unwrap_or(Unit::Credit),
            scale: snapshot.map(|s| s.scale).unwrap_or(0),
            custom: true,
            supports_web_sync: false,
            browser_dir: format!("credit-browsers/{pool_id}"),
            console_url: String::new(),
            deduction_order: snapshot.and_then(|s| s.deduction_order.clone()),
            harness: None,
            poll_seconds: DEFAULT_CUSTOM_POOL_POLL_SECONDS,
            ttl_seconds: CREDIT_STALE_AGE_SECS as u64,
        });
    evaluate_pool_with_spec(&spec, snapshot, sync_state, now, local_today)
}

/// Evaluates any resolved built-in or custom credit pool specification at fixed
/// `(now, local_today)` respecting `spec.ttl_seconds`.
pub fn evaluate_pool_with_spec(
    spec: &ResolvedPoolSpec,
    snapshot: Option<&CreditPoolSnapshot>,
    sync_state: Option<&PoolSyncState>,
    now: DateTime<Utc>,
    local_today: NaiveDate,
) -> EvaluatedCreditPool {
    let pool_id = spec.pool_id.as_str();
    let provider = snapshot
        .map(|s| s.provider.clone())
        .unwrap_or_else(|| spec.provider.clone());
    let label = snapshot
        .map(|s| s.label.clone())
        .unwrap_or_else(|| spec.label.clone());
    let short_label = snapshot
        .map(|s| s.short_label.clone())
        .unwrap_or_else(|| spec.short_label.clone());
    let unit = snapshot.map(|s| s.unit).unwrap_or(spec.unit);
    let scale = snapshot.map(|s| s.scale).unwrap_or(spec.scale);
    let supports_web_sync = spec.supports_web_sync;
    let console_url = spec.console_url.clone();
    let browser_dir = spec.browser_dir.clone();
    let deduction_order = snapshot
        .and_then(|s| s.deduction_order.clone())
        .or_else(|| spec.deduction_order.clone());
    let stale_age_secs = i64::try_from(spec.ttl_seconds)
        .ok()
        .filter(|&secs| secs > 0)
        .unwrap_or(CREDIT_STALE_AGE_SECS);

    let sync_offline = sync_state.is_some_and(|st| {
        matches!(
            st.status,
            PoolSyncStatus::Offline | PoolSyncStatus::AuthRequired | PoolSyncStatus::ParseError
        )
    });

    let Some(snap) = snapshot else {
        let freshness = if sync_offline {
            PoolFreshness::StaleOffline
        } else if supports_web_sync || spec.harness.is_some() {
            PoolFreshness::Fresh
        } else {
            PoolFreshness::Manual
        };
        return EvaluatedCreditPool {
            pool_id: pool_id.to_owned(),
            provider,
            label,
            short_label,
            organization: None,
            unit,
            scale,
            automatic: false,
            supports_web_sync,
            console_url,
            browser_dir,
            deduction_order,
            total_minor: None,
            remaining_minor: None,
            remaining_text_zh: None,
            remaining_text_en: None,
            total_text_zh: None,
            total_text_en: None,
            pct: None,
            exhausted: false,
            available: false,
            active_lot_count: 0,
            expired_lot_count: 0,
            lots: Vec::new(),
            nearest_expiry: None,
            urgency: ExpiryUrgency::Unknown,
            freshness,
            stale: sync_offline,
            recorded_at: None,
            lot_sum_mismatch: false,
        };
    };

    let mut evaluated_lots = Vec::with_capacity(snap.lots.len());
    let mut active_lot_count = 0usize;
    let mut expired_lot_count = 0usize;
    let mut active_sum: Option<u64> = Some(0);
    let mut crossed_expiry = false;

    for lot in &snap.lots {
        let (status, days_left, lot_crossed) =
            classify_lot(lot, snap.recorded_at, now, local_today);
        if lot_crossed {
            crossed_expiry = true;
        }
        match status {
            LotStatus::Active
            | LotStatus::ExpiringSoon
            | LotStatus::Perpetual
            | LotStatus::Unknown => {
                active_lot_count += 1;
                active_sum = active_sum.and_then(|acc| acc.checked_add(lot.remaining_minor));
            }
            LotStatus::Expired => {
                expired_lot_count += 1;
            }
            LotStatus::Pending | LotStatus::Exhausted => {}
        }

        let remaining_text_zh = format_minor(lot.remaining_minor, scale, unit, false);
        let remaining_text_en = format_minor(lot.remaining_minor, scale, unit, true);
        let total_text_zh = lot
            .total_minor
            .map(|t| format_minor(t, scale, unit, false));
        let total_text_en = lot.total_minor.map(|t| format_minor(t, scale, unit, true));
        let pct = safe_pct(Some(lot.remaining_minor), lot.total_minor);

        evaluated_lots.push(EvaluatedLot {
            lot_id: lot.lot_id.clone(),
            source: lot.source.clone(),
            scope: lot.scope.clone(),
            total_minor: lot.total_minor,
            remaining_minor: lot.remaining_minor,
            remaining_text_zh,
            remaining_text_en,
            total_text_zh,
            total_text_en,
            pct,
            received_on: lot.received_on,
            effective_at: lot.effective_at,
            expiry: lot.expiry,
            status,
            days_left,
        });
    }

    evaluated_lots.sort_by(|a, b| compare_evaluated_lots(a, b, local_today));

    let (remaining_minor, lot_sum_mismatch) = match snap.remaining_minor {
        Some(official) => {
            let mismatch = !snap.lots.is_empty()
                && !crossed_expiry
                && active_sum.is_some_and(|sum| sum != official);
            (Some(official), mismatch)
        }
        None => {
            if !snap.lots.is_empty() {
                (active_sum, false)
            } else {
                (None, false)
            }
        }
    };

    let total_minor = snap.total_minor;
    let remaining_text_zh = remaining_minor.map(|m| format_minor(m, scale, unit, false));
    let remaining_text_en = remaining_minor.map(|m| format_minor(m, scale, unit, true));
    let total_text_zh = total_minor.map(|m| format_minor(m, scale, unit, false));
    let total_text_en = total_minor.map(|m| format_minor(m, scale, unit, true));
    let pct = safe_pct(remaining_minor, total_minor);

    let all_lots_expired = active_lot_count == 0 && expired_lot_count > 0;
    let past_expiry =
        crossed_expiry || (all_lots_expired && snap.remaining_minor.is_some_and(|r| r > 0));

    let freshness = if past_expiry {
        PoolFreshness::StalePastExpiry
    } else if !snap.automatic {
        PoolFreshness::Manual
    } else if sync_offline {
        PoolFreshness::StaleOffline
    } else if now.signed_duration_since(snap.recorded_at).num_seconds() >= stale_age_secs
        || snap.recorded_at.signed_duration_since(now).num_seconds() > MAX_CLOCK_SKEW_SECS
    {
        PoolFreshness::StaleAge
    } else {
        PoolFreshness::Fresh
    };

    let stale = matches!(
        freshness,
        PoolFreshness::StaleAge | PoolFreshness::StaleOffline | PoolFreshness::StalePastExpiry
    );

    let nearest_expiry = compute_nearest_expiry(&evaluated_lots, remaining_minor, local_today);

    let exhausted = remaining_minor == Some(0);
    let urgency = if all_lots_expired {
        ExpiryUrgency::Expired
    } else if exhausted {
        ExpiryUrgency::Exhausted
    } else if remaining_minor.is_some_and(|r| r > 0) {
        if let Some(nearest) = nearest_expiry {
            expiry_urgency(nearest.expiry, now, local_today)
        } else if active_lot_count > 0
            && evaluated_lots.iter().all(|lot| {
                !matches!(
                    lot.status,
                    LotStatus::Active | LotStatus::ExpiringSoon | LotStatus::Unknown
                )
            })
            && evaluated_lots
                .iter()
                .any(|lot| lot.status == LotStatus::Perpetual)
        {
            ExpiryUrgency::Perpetual
        } else {
            ExpiryUrgency::Unknown
        }
    } else {
        ExpiryUrgency::Unknown
    };

    let available = !exhausted
        && remaining_minor.is_some_and(|r| r > 0)
        && freshness != PoolFreshness::StalePastExpiry
        && !all_lots_expired;

    EvaluatedCreditPool {
        pool_id: pool_id.to_owned(),
        provider,
        label,
        short_label,
        organization: snap.organization.clone(),
        unit,
        scale,
        automatic: snap.automatic,
        supports_web_sync,
        console_url,
        browser_dir,
        deduction_order,
        total_minor,
        remaining_minor,
        remaining_text_zh,
        remaining_text_en,
        total_text_zh,
        total_text_en,
        pct,
        exhausted,
        available,
        active_lot_count,
        expired_lot_count,
        lots: evaluated_lots,
        nearest_expiry,
        urgency,
        freshness,
        stale,
        recorded_at: Some(snap.recorded_at),
        lot_sum_mismatch,
    }
}

/// Returns a comparable UTC timestamp for sorting upcoming `LotExpiry` values ONLY.
/// Never exposed as a fabricated midnight timestamp to users.
pub(crate) fn expiry_sort_instant(expiry: LotExpiry, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    match expiry {
        LotExpiry::At { at } => (at > now).then_some(at),
        LotExpiry::Date {
            date,
            tz_offset_minutes,
        } => {
            let instant = date_sort_instant(date, tz_offset_minutes);
            (instant > now).then_some(instant)
        }
        LotExpiry::Perpetual | LotExpiry::Unknown => None,
    }
}

fn classify_lot(
    lot: &CreditLot,
    recorded_at: DateTime<Utc>,
    now: DateTime<Utc>,
    local_today: NaiveDate,
) -> (LotStatus, Option<i64>, bool) {
    if lot.effective_at.is_some_and(|eff| now < eff) {
        let days_left = compute_days_left(lot.expiry, now, local_today);
        return (LotStatus::Pending, days_left, false);
    }
    if lot.remaining_minor == 0 {
        let days_left = compute_days_left(lot.expiry, now, local_today);
        return (LotStatus::Exhausted, days_left, false);
    }

    match lot.expiry {
        LotExpiry::At { at } => {
            if now >= at {
                let past_days = -((now - at).num_days());
                let crossed = recorded_at < at;
                (LotStatus::Expired, Some(past_days), crossed)
            } else {
                let delta = at - now;
                let days_left = ceil_days(delta);
                let status = if delta <= TimeDelta::days(7) {
                    LotStatus::ExpiringSoon
                } else {
                    LotStatus::Active
                };
                (status, Some(days_left), false)
            }
        }
        LotExpiry::Date {
            date,
            tz_offset_minutes,
        } => {
            let lot_today = date_in_tz(now, tz_offset_minutes, local_today);
            let diff = (date - lot_today).num_days();
            if diff < 0 {
                (LotStatus::Expired, Some(diff), true)
            } else if diff <= 7 {
                (LotStatus::ExpiringSoon, Some(diff), false)
            } else {
                (LotStatus::Active, Some(diff), false)
            }
        }
        LotExpiry::Perpetual => (LotStatus::Perpetual, None, false),
        LotExpiry::Unknown => (LotStatus::Unknown, None, false),
    }
}

fn compute_days_left(
    expiry: LotExpiry,
    now: DateTime<Utc>,
    local_today: NaiveDate,
) -> Option<i64> {
    match expiry {
        LotExpiry::At { at } => {
            if now >= at {
                Some(-((now - at).num_days()))
            } else {
                Some(ceil_days(at - now))
            }
        }
        LotExpiry::Date {
            date,
            tz_offset_minutes,
        } => {
            let lot_today = date_in_tz(now, tz_offset_minutes, local_today);
            Some((date - lot_today).num_days())
        }
        LotExpiry::Perpetual | LotExpiry::Unknown => None,
    }
}

fn expiry_urgency(expiry: LotExpiry, now: DateTime<Utc>, local_today: NaiveDate) -> ExpiryUrgency {
    match expiry {
        LotExpiry::At { at } => {
            if now >= at {
                ExpiryUrgency::Expired
            } else {
                let delta = at - now;
                if delta <= TimeDelta::hours(24) {
                    ExpiryUrgency::Urgent
                } else if delta <= TimeDelta::days(7) {
                    ExpiryUrgency::Soon
                } else {
                    ExpiryUrgency::Normal
                }
            }
        }
        LotExpiry::Date {
            date,
            tz_offset_minutes,
        } => {
            let lot_today = date_in_tz(now, tz_offset_minutes, local_today);
            let diff = (date - lot_today).num_days();
            if diff < 0 {
                ExpiryUrgency::Expired
            } else if diff <= 1 {
                ExpiryUrgency::Urgent
            } else if diff <= 7 {
                ExpiryUrgency::Soon
            } else {
                ExpiryUrgency::Normal
            }
        }
        LotExpiry::Perpetual => ExpiryUrgency::Perpetual,
        LotExpiry::Unknown => ExpiryUrgency::Unknown,
    }
}

fn compute_nearest_expiry(
    lots: &[EvaluatedLot],
    remaining_minor: Option<u64>,
    local_today: NaiveDate,
) -> Option<NearestExpiry> {
    let mut best: Option<(LotExpiry, Option<i64>, u64)> = None;
    for lot in lots {
        if !matches!(lot.status, LotStatus::Active | LotStatus::ExpiringSoon)
            || lot.remaining_minor == 0
        {
            continue;
        }
        if !matches!(lot.expiry, LotExpiry::At { .. } | LotExpiry::Date { .. }) {
            continue;
        }
        match best {
            None => best = Some((lot.expiry, lot.days_left, lot.remaining_minor)),
            Some((cur_exp, cur_days, cur_sum)) => {
                match compare_expiry(lot.expiry, cur_exp, local_today) {
                    Ordering::Less => {
                        best = Some((lot.expiry, lot.days_left, lot.remaining_minor));
                    }
                    Ordering::Equal => {
                        best = Some((cur_exp, cur_days, cur_sum.saturating_add(lot.remaining_minor)));
                    }
                    Ordering::Greater => {}
                }
            }
        }
    }

    best.map(|(expiry, days_left, expiring_minor)| NearestExpiry {
        expiry,
        expiring_minor,
        days_left,
        partial: remaining_minor.is_some_and(|rem| expiring_minor < rem),
    })
}

fn compare_evaluated_lots(
    a: &EvaluatedLot,
    b: &EvaluatedLot,
    local_today: NaiveDate,
) -> Ordering {
    lot_status_rank(a.status)
        .cmp(&lot_status_rank(b.status))
        .then_with(|| compare_expiry(a.expiry, b.expiry, local_today))
        .then_with(|| a.scope.cmp(&b.scope))
        .then_with(|| a.source.cmp(&b.source))
        .then_with(|| a.lot_id.cmp(&b.lot_id))
}

fn lot_status_rank(status: LotStatus) -> u8 {
    match status {
        LotStatus::ExpiringSoon => 0,
        LotStatus::Active => 1,
        LotStatus::Unknown => 2,
        LotStatus::Perpetual => 3,
        LotStatus::Pending => 4,
        LotStatus::Exhausted => 5,
        LotStatus::Expired => 6,
    }
}

fn compare_expiry(a: LotExpiry, b: LotExpiry, _local_today: NaiveDate) -> Ordering {
    expiry_kind_rank(a)
        .cmp(&expiry_kind_rank(b))
        .then_with(|| match (a, b) {
            (LotExpiry::At { at: a }, LotExpiry::At { at: b }) => a.cmp(&b),
            (
                LotExpiry::Date {
                    date: da,
                    tz_offset_minutes: ta,
                },
                LotExpiry::Date {
                    date: db,
                    tz_offset_minutes: tb,
                },
            ) => date_sort_instant(da, ta).cmp(&date_sort_instant(db, tb)),
            (
                LotExpiry::At { at },
                LotExpiry::Date {
                    date,
                    tz_offset_minutes,
                },
            ) => at.cmp(&date_sort_instant(date, tz_offset_minutes)),
            (
                LotExpiry::Date {
                    date,
                    tz_offset_minutes,
                },
                LotExpiry::At { at },
            ) => date_sort_instant(date, tz_offset_minutes).cmp(&at),
            _ => Ordering::Equal,
        })
}

fn expiry_kind_rank(expiry: LotExpiry) -> u8 {
    match expiry {
        LotExpiry::At { .. } | LotExpiry::Date { .. } => 0,
        LotExpiry::Unknown => 1,
        LotExpiry::Perpetual => 2,
    }
}

fn date_sort_instant(date: NaiveDate, tz_offset_minutes: Option<i32>) -> DateTime<Utc> {
    let end_of_day = date
        .and_hms_opt(23, 59, 59)
        .expect("valid end of day")
        .and_utc();
    let offset = TimeDelta::minutes(i64::from(tz_offset_minutes.unwrap_or(0)));
    end_of_day - offset
}

fn date_in_tz(
    now: DateTime<Utc>,
    tz_offset_minutes: Option<i32>,
    fallback_local_today: NaiveDate,
) -> NaiveDate {
    match tz_offset_minutes.and_then(|m| FixedOffset::east_opt(m * 60)) {
        Some(tz) => now.with_timezone(&tz).date_naive(),
        None => fallback_local_today,
    }
}

fn ceil_days(delta: TimeDelta) -> i64 {
    let secs = delta.num_seconds();
    if secs <= 0 {
        0
    } else {
        (secs + 86_399) / 86_400
    }
}

fn safe_pct(remaining: Option<u64>, total: Option<u64>) -> Option<f64> {
    let (rem, tot) = (remaining?, total?);
    (tot > 0 && rem <= tot).then(|| (100.0 * (rem as f64) / (tot as f64)).clamp(0.0, 100.0))
}

fn pow10(scale: u8) -> u64 {
    10u64.pow(u32::from(scale))
}

fn group_thousands(value: u64) -> String {
    let text = value.to_string();
    let mut out = String::with_capacity(text.len() + text.len() / 3);
    let len = text.len();
    for (idx, ch) in text.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

pub(crate) fn sanitize_text(value: Option<&str>, max_chars: usize) -> Option<String> {
    let text: String = value?
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect();
    (!text.is_empty()).then_some(text)
}

fn valid_pool_text(text: &str, max_chars: usize) -> bool {
    let trimmed = text.trim();
    (1..=max_chars).contains(&trimmed.chars().count()) && !text.chars().any(char::is_control)
}

fn valid_https_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    !authority.is_empty()
        && !authority.contains('@')
        && url.chars().count() <= 512
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn valid_env_var_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn validate_pool_harness(harness: &HarnessConfig) -> Result<(), &'static str> {
    match harness {
        HarnessConfig::Cli { executable, .. } => {
            if !executable.is_absolute() {
                return Err("INVALID_HARNESS");
            }
        }
        HarnessConfig::File { path } => {
            if !path.is_absolute() {
                return Err("INVALID_HARNESS");
            }
        }
        HarnessConfig::Http {
            url,
            auth_header_env,
        } => {
            let Some((_, rest)) = url.split_once("://") else {
                return Err("INVALID_HARNESS");
            };
            let scheme = &url[..url.len() - rest.len() - 3];
            let authority = rest.split(['/', '\\', '?', '#']).next().unwrap_or_default();
            if !matches!(scheme, "https" | "http")
                || authority.is_empty()
                || authority.contains('@')
                || url.contains('#')
                || url.chars().any(|c| c.is_control() || c.is_whitespace())
            {
                return Err("INVALID_HARNESS");
            }
            if auth_header_env
                .as_deref()
                .is_some_and(|name| !valid_env_var_name(name))
            {
                return Err("INVALID_HARNESS");
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn format_and_parse_minor_preserve_exact_integer_precision() {
        assert_eq!(format_minor(4250, 2, Unit::Usd, false), "$42.50");
        assert_eq!(format_minor(0, 2, Unit::Usd, true), "$0.00");
        assert_eq!(format_minor(120000, 2, Unit::Usd, false), "$1,200.00");
        assert_eq!(format_minor(2460, 2, Unit::Cny, false), "¥24.60");
        assert_eq!(format_minor(245000, 2, Unit::Credit, false), "2,450 积分");
        assert_eq!(format_minor(245000, 2, Unit::Credit, true), "2,450 credits");
        assert_eq!(
            format_minor(298745, 2, Unit::Credit, false),
            "2,987.45 积分"
        );
        assert_eq!(format_minor(3000, 0, Unit::Credit, true), "3,000 credits");
        assert_eq!(format_minor(50, 0, Unit::Request, true), "50 req");
        assert_eq!(format_minor(50, 0, Unit::Request, false), "50 次");

        assert_eq!(parse_minor("42.50", 2), Ok(4250));
        assert_eq!(parse_minor("2,450", 2), Ok(245000));
        assert_eq!(parse_minor("2450.5", 2), Ok(245050));
        assert_eq!(parse_minor("3000", 0), Ok(3000));
        assert_eq!(parse_minor("3000.5", 0), Err("INVALID_AMOUNT_PRECISION"));
        assert_eq!(parse_minor("-1", 2), Err("INVALID_AMOUNT"));
        assert_eq!(parse_minor("", 2), Err("INVALID_AMOUNT"));
    }

    #[test]
    fn daily_checkin_d1_to_d61_fixed_clock_replay_and_31_lot_overlap() {
        // Matches docs/credit-pools.md: daily check-in +100 credits at UTC 00:00,
        // each lot valid for continuous 720 hours [effective_at, effective_at + 720h).
        let d1 = utc("2026-01-01T00:00:00Z");
        let make_lot = |day_index: i64, eff: DateTime<Utc>| CreditLot {
            lot_id: Some(format!("d{}", day_index + 1)),
            source: Some("checkin".into()),
            scope: None,
            total_minor: Some(100),
            remaining_minor: 100,
            received_on: Some(eff.date_naive()),
            effective_at: Some(eff),
            expiry: LotExpiry::At {
                at: eff + TimeDelta::hours(720),
            },
        };
        let eval_at = |lots: Vec<CreditLot>, now: DateTime<Utc>| {
            let snap = CreditPoolSnapshot {
                schema_version: CREDIT_POOL_SCHEMA_VERSION,
                pool_id: TRAE_CN_POOL_ID.into(),
                provider: "trae-cn".into(),
                label: "Trae CN".into(),
                short_label: "TC".into(),
                organization: None,
                unit: Unit::Credit,
                scale: 0,
                automatic: true,
                total_minor: None,
                remaining_minor: None,
                lots,
                deduction_order: None,
                recorded_at: now,
            };
            evaluate_pool(TRAE_CN_POOL_ID, Some(&snap), None, now, now.date_naive())
        };

        // D1 -> 100
        let d1_eval = eval_at(vec![make_lot(0, d1)], d1);
        assert_eq!(d1_eval.remaining_minor, Some(100));
        assert_eq!(d1_eval.active_lot_count, 1);
        assert!(d1_eval.available);

        // D2 -> 200
        let d2 = d1 + TimeDelta::days(1);
        let d2_eval = eval_at(vec![make_lot(0, d1), make_lot(1, d2)], d2);
        assert_eq!(d2_eval.remaining_minor, Some(200));

        // D30 -> 3000 (30 lots)
        let d30 = d1 + TimeDelta::days(29);
        let lots_30: Vec<_> = (0..30)
            .map(|i| make_lot(i, d1 + TimeDelta::days(i)))
            .collect();
        let d30_eval = eval_at(lots_30.clone(), d30);
        assert_eq!(d30_eval.remaining_minor, Some(3000));
        assert_eq!(d30_eval.active_lot_count, 30);

        // Half-open boundary: 1 second BEFORE D31 (D1 expiry) -> D1 STILL active!
        let before_d31 = d1 + TimeDelta::hours(720) - TimeDelta::seconds(1);
        let before_eval = eval_at(lots_30.clone(), before_d31);
        assert_eq!(before_eval.remaining_minor, Some(3000));
        assert_eq!(before_eval.active_lot_count, 30);
        assert_eq!(before_eval.urgency, ExpiryUrgency::Urgent);
        let ne = before_eval.nearest_expiry.unwrap();
        assert_eq!(ne.expiring_minor, 100);
        assert!(ne.partial);

        // Exact D31 instant + D31 check-in -> D1 expired, D2..D31 active = 3000!
        let d31 = d1 + TimeDelta::days(30);
        let mut lots_31 = lots_30.clone();
        lots_31.push(make_lot(30, d31));
        let d31_eval = eval_at(lots_31.clone(), d31);
        assert_eq!(d31_eval.remaining_minor, Some(3000));
        assert_eq!(d31_eval.active_lot_count, 30);
        assert_eq!(d31_eval.expired_lot_count, 1);

        // 31 overlapping lots: D1 evening (22:00) + D31 morning (08:00), evaluated at D31 10:00 -> 3100!
        let mut overlap_lots = vec![make_lot(0, d1 + TimeDelta::hours(22))];
        for i in 1..30 {
            overlap_lots.push(make_lot(i, d1 + TimeDelta::days(i)));
        }
        overlap_lots.push(make_lot(30, d31 + TimeDelta::hours(8)));
        let overlap_eval = eval_at(overlap_lots, d31 + TimeDelta::hours(10));
        assert_eq!(overlap_eval.remaining_minor, Some(3100));
        assert_eq!(overlap_eval.active_lot_count, 31);

        // D32 (stopped check-ins after D31) -> D1 & D2 expired -> 2900!
        let d32 = d1 + TimeDelta::days(31);
        let d32_eval = eval_at(lots_31.clone(), d32);
        assert_eq!(d32_eval.remaining_minor, Some(2900));
        assert_eq!(d32_eval.active_lot_count, 29);
        assert_eq!(d32_eval.expired_lot_count, 2);

        // D61 (exact expiry of D31 lot) -> 0 active, available = false, urgency = Expired!
        let d61 = d1 + TimeDelta::days(60);
        let d61_eval = eval_at(lots_31, d61);
        assert_eq!(d61_eval.remaining_minor, Some(0));
        assert_eq!(d61_eval.active_lot_count, 0);
        assert_eq!(d61_eval.expired_lot_count, 31);
        assert!(!d61_eval.available);
        assert_eq!(d61_eval.urgency, ExpiryUrgency::Expired);
    }

    #[test]
    fn date_only_timezone_boundary_without_fabricating_midnight() {
        let lot = CreditLot {
            lot_id: Some("month-end".into()),
            source: Some("checkin".into()),
            scope: None,
            total_minor: None,
            remaining_minor: 35000,
            received_on: Some(ymd(2026, 12, 1)),
            effective_at: None,
            expiry: LotExpiry::Date {
                date: ymd(2026, 12, 31),
                tz_offset_minutes: Some(480), // Asia/Shanghai UTC+8
            },
        };
        let snap = build_manual_snapshot(
            WORKBUDDY_CN_POOL_ID,
            None,
            Some(35000),
            vec![lot],
            None,
            utc("2026-12-31T10:00:00Z"),
        )
        .unwrap();

        // 2026-12-31 15:59:59Z == 2026-12-31 23:59:59+08 -> still valid today (days_left = 0, Urgent).
        let before_end = utc("2026-12-31T15:59:59Z");
        let eval_before = evaluate_pool(
            WORKBUDDY_CN_POOL_ID,
            Some(&snap),
            None,
            before_end,
            ymd(2026, 12, 31),
        );
        assert!(eval_before.available);
        assert_eq!(eval_before.urgency, ExpiryUrgency::Urgent);
        assert_eq!(eval_before.nearest_expiry.unwrap().days_left, Some(0));
        assert_eq!(eval_before.pct, None); // No denominator -> no fake percentage.

        // 2026-12-31 16:00:00Z == 2027-01-01 00:00:00+08 -> expired in Asia/Shanghai!
        let after_end = utc("2026-12-31T16:00:00Z");
        let eval_after = evaluate_pool(
            WORKBUDDY_CN_POOL_ID,
            Some(&snap),
            None,
            after_end,
            ymd(2026, 12, 31),
        );
        assert!(!eval_after.available);
        assert!(eval_after.stale);
        assert_eq!(eval_after.freshness, PoolFreshness::StalePastExpiry);
        assert_eq!(eval_after.urgency, ExpiryUrgency::Expired);
    }

    #[test]
    fn exhausted_vs_perpetual_vs_unknown_vs_stale_past_expiry() {
        let now = utc("2026-12-29T12:00:00Z");
        let today = ymd(2026, 12, 29);

        // 1. $0.00 exhausted must report Exhausted (never Unknown).
        let empty = aggregate_reader_ok(
            OPENAI_CREDITS_POOL_ID,
            &CreditReaderOk {
                organization: Some("Acme".into()),
                total_minor: Some(0),
                remaining_minor: Some(0),
                lots: vec![],
            },
            now,
        )
        .unwrap();
        let eval_empty = evaluate_pool(OPENAI_CREDITS_POOL_ID, Some(&empty), None, now, today);
        assert!(eval_empty.exhausted);
        assert!(!eval_empty.available);
        assert_eq!(eval_empty.urgency, ExpiryUrgency::Exhausted);
        assert_eq!(eval_empty.remaining_text_en.as_deref(), Some("$0.00"));

        // 2. Perpetual lot reports Perpetual.
        let perp = aggregate_reader_ok(
            OPENAI_CREDITS_POOL_ID,
            &CreditReaderOk {
                organization: None,
                total_minor: None,
                remaining_minor: None,
                lots: vec![CreditReaderLot {
                    lot_id: None,
                    source: Some("grant".into()),
                    scope: None,
                    total_minor: Some(10000),
                    remaining_minor: 7500,
                    received_on: Some(ymd(2026, 12, 1)),
                    expires_on: None,
                    expires_at: None,
                    perpetual: true,
                }],
            },
            now,
        )
        .unwrap();
        let eval_perp = evaluate_pool(OPENAI_CREDITS_POOL_ID, Some(&perp), None, now, today);
        assert!(eval_perp.available);
        assert_eq!(eval_perp.urgency, ExpiryUrgency::Perpetual);
        assert_eq!(eval_perp.nearest_expiry, None);
        assert_eq!(eval_perp.pct, Some(75.0));

        // 3. Headline total without lots reports Unknown expiry (never fabricates perpetual).
        let manual_unknown = build_manual_snapshot(
            TRAE_CN_POOL_ID,
            Some(4000),
            Some(2450),
            vec![],
            None,
            now,
        )
        .unwrap();
        let eval_unk = evaluate_pool(TRAE_CN_POOL_ID, Some(&manual_unknown), None, now, today);
        assert!(eval_unk.available);
        assert!(!eval_unk.stale);
        assert_eq!(eval_unk.freshness, PoolFreshness::Manual);
        assert_eq!(eval_unk.urgency, ExpiryUrgency::Unknown);

        // 4. Crossing expiry offline stops treating cached value as live available.
        let past_snap = aggregate_reader_ok(
            OPENAI_CREDITS_POOL_ID,
            &CreditReaderOk {
                organization: None,
                total_minor: None,
                remaining_minor: None,
                lots: vec![CreditReaderLot {
                    lot_id: None,
                    source: Some("grant".into()),
                    scope: None,
                    total_minor: Some(5000),
                    remaining_minor: 2500,
                    received_on: Some(ymd(2026, 11, 1)),
                    expires_on: Some(ymd(2026, 12, 28)),
                    expires_at: None,
                    perpetual: false,
                }],
            },
            utc("2026-12-27T12:00:00Z"),
        )
        .unwrap();
        let eval_past = evaluate_pool(OPENAI_CREDITS_POOL_ID, Some(&past_snap), None, now, today);
        assert!(!eval_past.available);
        assert!(eval_past.stale);
        assert_eq!(eval_past.freshness, PoolFreshness::StalePastExpiry);
        assert_eq!(eval_past.urgency, ExpiryUrgency::Expired);
    }

    #[test]
    fn lot_sum_mismatch_preserves_official_total_and_flags_difference() {
        let now = utc("2026-12-29T12:00:00Z");
        let today = ymd(2026, 12, 29);
        let snap = build_manual_snapshot(
            TRAE_CN_POOL_ID,
            None,
            Some(500),
            vec![CreditLot {
                lot_id: None,
                source: Some("reward".into()),
                scope: None,
                total_minor: None,
                remaining_minor: 300,
                received_on: None,
                effective_at: None,
                expiry: LotExpiry::Date {
                    date: ymd(2027, 1, 15),
                    tz_offset_minutes: Some(480),
                },
            }],
            None,
            now,
        )
        .unwrap();
        let eval = evaluate_pool(TRAE_CN_POOL_ID, Some(&snap), None, now, today);
        assert_eq!(eval.remaining_minor, Some(500));
        assert!(eval.lot_sum_mismatch);
        assert!(eval.nearest_expiry.unwrap().partial);
    }

    #[test]
    fn legacy_openai_hydration_round_trips_losslessly() {
        let recorded = utc("2026-12-29T11:50:00Z");
        let now = utc("2026-12-29T12:00:00Z");
        let today = ymd(2026, 12, 29);
        let legacy = OpenaiGrant {
            automatic: true,
            expires_on: Some(ymd(2027, 1, 4)),
            expiring_cents: Some(1500),
            total_cents: 10000,
            remaining_cents: Some(7500),
            recorded_at: recorded,
        };
        let mut store = CreditPoolStore::default();
        assert!(hydrate_legacy_openai(&mut store, Some(legacy), Some(true), Some(true)));
        // Second call is a no-op and never overwrites migrated state.
        assert!(!hydrate_legacy_openai(&mut store, Some(legacy), Some(false), Some(false)));

        let entry = store.pools.get(OPENAI_CREDITS_POOL_ID).unwrap();
        assert!(entry.config.enabled);
        assert!(entry.config.widget);
        let snap = entry.snapshot.as_ref().unwrap();
        assert_eq!(snap.lots.len(), 2);

        let eval = evaluate_pool(OPENAI_CREDITS_POOL_ID, Some(snap), None, now, today);
        assert!(eval.available);
        assert!(!eval.stale);
        assert!(!eval.lot_sum_mismatch);
        assert_eq!(eval.remaining_minor, Some(7500));
        assert_eq!(eval.total_minor, Some(10000));
        assert_eq!(eval.pct, Some(75.0));
        let ne = eval.nearest_expiry.unwrap();
        assert_eq!(ne.expiring_minor, 1500);
        assert!(ne.partial);
        assert_eq!(eval.urgency, ExpiryUrgency::Soon);

        let restored = to_legacy_openai_grant(&eval).unwrap();
        assert_eq!(restored.automatic, legacy.automatic);
        assert_eq!(restored.total_cents, legacy.total_cents);
        assert_eq!(restored.remaining_cents, legacy.remaining_cents);
        assert_eq!(restored.expires_on, legacy.expires_on);
        assert_eq!(restored.expiring_cents, legacy.expiring_cents);
        assert_eq!(restored.recorded_at, legacy.recorded_at);
    }

    #[test]
    fn aggregate_reader_ok_merges_nearest_and_rejects_invalid_rows() {
        let now = utc("2026-12-29T12:00:00Z");
        let today = ymd(2026, 12, 29);
        let snap = aggregate_reader_ok(
            OPENAI_CREDITS_POOL_ID,
            &CreditReaderOk {
                organization: Some("  Studio Org \n ".into()),
                total_minor: None,
                remaining_minor: None,
                lots: vec![
                    CreditReaderLot {
                        lot_id: None,
                        source: Some("grant".into()),
                        scope: None,
                        total_minor: Some(10000),
                        remaining_minor: 7500,
                        received_on: Some(ymd(2026, 12, 1)),
                        expires_on: Some(ymd(2027, 1, 22)),
                        expires_at: None,
                        perpetual: false,
                    },
                    CreditReaderLot {
                        lot_id: None,
                        source: Some("grant".into()),
                        scope: None,
                        total_minor: Some(500),
                        remaining_minor: 200,
                        received_on: Some(ymd(2026, 12, 1)),
                        expires_on: Some(ymd(2027, 1, 4)),
                        expires_at: None,
                        perpetual: false,
                    },
                    CreditReaderLot {
                        lot_id: None,
                        source: Some("grant".into()),
                        scope: None,
                        total_minor: Some(800),
                        remaining_minor: 300,
                        received_on: Some(ymd(2026, 12, 2)),
                        expires_on: Some(ymd(2027, 1, 4)),
                        expires_at: None,
                        perpetual: false,
                    },
                ],
            },
            now,
        )
        .unwrap();
        assert_eq!(snap.organization.as_deref(), Some("Studio Org"));
        assert_eq!(snap.lots.len(), 3);
        let eval = evaluate_pool(OPENAI_CREDITS_POOL_ID, Some(&snap), None, now, today);
        assert_eq!(eval.remaining_minor, Some(8000));
        assert_eq!(eval.total_minor, Some(11300));
        let ne = eval.nearest_expiry.unwrap();
        assert_eq!(ne.expiring_minor, 500);
        assert_eq!(
            ne.expiry,
            LotExpiry::Date {
                date: ymd(2027, 1, 4),
                tz_offset_minutes: None
            }
        );

        // Reject remaining > total and expires < received.
        assert_eq!(
            aggregate_reader_ok(
                OPENAI_CREDITS_POOL_ID,
                &CreditReaderOk {
                    organization: None,
                    total_minor: None,
                    remaining_minor: None,
                    lots: vec![CreditReaderLot {
                        lot_id: None,
                        source: None,
                        scope: None,
                        total_minor: Some(100),
                        remaining_minor: 200,
                        received_on: Some(ymd(2026, 12, 1)),
                        expires_on: Some(ymd(2027, 1, 1)),
                        expires_at: None,
                        perpetual: false,
                    }],
                },
                now,
            ),
            Err("INVALID_LOT_AMOUNT")
        );
        assert_eq!(
            aggregate_reader_ok(
                OPENAI_CREDITS_POOL_ID,
                &CreditReaderOk {
                    organization: None,
                    total_minor: None,
                    remaining_minor: None,
                    lots: vec![CreditReaderLot {
                        lot_id: None,
                        source: None,
                        scope: None,
                        total_minor: Some(100),
                        remaining_minor: 50,
                        received_on: Some(ymd(2026, 12, 10)),
                        expires_on: Some(ymd(2026, 12, 1)),
                        expires_at: None,
                        perpetual: false,
                    }],
                },
                now,
            ),
            Err("INVALID_LOT_DATES")
        );
    }

    #[test]
    fn sync_delay_state_machine_pauses_auth_backs_off_and_avoids_cold_start_storm() {
        let now = utc("2026-12-29T12:00:00Z");

        // AuthRequired always pauses.
        assert_eq!(
            next_sync_delay(PoolSyncStatus::AuthRequired, 1, Some(now), now, true),
            None
        );
        assert_eq!(
            next_sync_delay(PoolSyncStatus::AuthRequired, 1, Some(now), now, false),
            None
        );

        // Startup with fresh observation (3m old) waits remaining 12m instead of 2s!
        assert_eq!(
            next_sync_delay(
                PoolSyncStatus::Idle,
                0,
                Some(now - TimeDelta::seconds(180)),
                now,
                true
            ),
            Some(Duration::from_secs(720))
        );
        // Startup with almost-due observation (895s old) clamps floor to 20s.
        assert_eq!(
            next_sync_delay(
                PoolSyncStatus::Idle,
                0,
                Some(now - TimeDelta::seconds(895)),
                now,
                true
            ),
            Some(Duration::from_secs(20))
        );
        // Startup with stale or missing observation waits 25s.
        assert_eq!(
            next_sync_delay(PoolSyncStatus::Idle, 0, None, now, true),
            Some(Duration::from_secs(25))
        );
        assert_eq!(
            next_sync_delay(
                PoolSyncStatus::Idle,
                0,
                Some(now - TimeDelta::seconds(1200)),
                now,
                true
            ),
            Some(Duration::from_secs(25))
        );

        // Exponential backoff 15m -> 30m -> 60m (capped at 60m).
        assert_eq!(
            next_sync_delay(PoolSyncStatus::Offline, 1, Some(now), now, false),
            Some(Duration::from_secs(900))
        );
        assert_eq!(
            next_sync_delay(PoolSyncStatus::Offline, 2, Some(now), now, false),
            Some(Duration::from_secs(1800))
        );
        assert_eq!(
            next_sync_delay(PoolSyncStatus::ParseError, 3, Some(now), now, false),
            Some(Duration::from_secs(3600))
        );
        assert_eq!(
            next_sync_delay(PoolSyncStatus::Offline, 10, Some(now), now, false),
            Some(Duration::from_secs(3600))
        );

        // Healthy / Cancelled return steady 15m cadence.
        assert_eq!(
            next_sync_delay(PoolSyncStatus::Synced, 0, Some(now), now, false),
            Some(Duration::from_secs(900))
        );
        assert_eq!(
            next_sync_delay(PoolSyncStatus::Cancelled, 0, Some(now), now, false),
            Some(Duration::from_secs(900))
        );
    }

    #[test]
    fn trae_international_usd_pool_coexists_with_trae_cn_credits_pool() {
        let now = utc("2026-12-29T12:00:00Z");
        let today = ymd(2026, 12, 29);

        let desc_ai = pool_descriptor(TRAE_AI_POOL_ID).expect("trae-ai-credits builtin");
        assert_eq!(desc_ai.provider, "trae-ai");
        assert_eq!(desc_ai.label, "Trae");
        assert_eq!(desc_ai.short_label, "TR");
        assert_eq!(desc_ai.unit, Unit::Usd);
        assert_eq!(desc_ai.scale, 2);
        assert!(!desc_ai.supports_web_sync);
        assert_eq!(desc_ai.browser_dir, "credit-browsers/trae-ai-credits");
        assert_eq!(
            desc_ai.console_url,
            "https://www.trae.ai/account-setting#usage"
        );

        let snap_ai = build_manual_snapshot(
            TRAE_AI_POOL_ID,
            Some(2000),
            Some(1450),
            vec![CreditLot {
                lot_id: None,
                source: Some("plan_base".into()),
                scope: None,
                total_minor: Some(2000),
                remaining_minor: 1450,
                received_on: None,
                effective_at: None,
                expiry: LotExpiry::Date {
                    date: ymd(2027, 1, 20),
                    tz_offset_minutes: None,
                },
            }],
            None,
            now,
        )
        .unwrap();
        let eval_ai = evaluate_pool(TRAE_AI_POOL_ID, Some(&snap_ai), None, now, today);
        assert!(eval_ai.available);
        assert_eq!(eval_ai.provider, "trae-ai");
        assert_eq!(eval_ai.unit, Unit::Usd);
        assert_eq!(eval_ai.scale, 2);
        assert_eq!(eval_ai.remaining_minor, Some(1450));
        assert_eq!(eval_ai.total_minor, Some(2000));
        assert_eq!(eval_ai.remaining_text_zh.as_deref(), Some("$14.50"));
        assert_eq!(eval_ai.remaining_text_en.as_deref(), Some("$14.50"));
        assert_eq!(eval_ai.total_text_en.as_deref(), Some("$20.00"));
        assert_eq!(eval_ai.pct, Some(72.5));
        assert_eq!(eval_ai.freshness, PoolFreshness::Manual);

        let snap_cn = build_manual_snapshot(
            TRAE_CN_POOL_ID,
            Some(4000),
            Some(3200),
            vec![],
            None,
            now,
        )
        .unwrap();
        let eval_cn = evaluate_pool(TRAE_CN_POOL_ID, Some(&snap_cn), None, now, today);
        assert_eq!(eval_cn.provider, "trae-cn");
        assert_eq!(eval_cn.unit, Unit::Credit);
        assert_eq!(eval_cn.scale, 0);
        assert_eq!(eval_cn.remaining_text_zh.as_deref(), Some("3,200 积分"));
        assert_eq!(eval_cn.remaining_text_en.as_deref(), Some("3,200 credits"));
    }

    #[test]
    fn format_minor_lang_localizes_all_ten_languages_without_cjk_leaks() {
        for lang in Language::ALL {
            let credit = format_minor_lang(245000, 2, Unit::Credit, lang);
            let req = format_minor_lang(50, 0, Unit::Request, lang);
            assert!(credit.starts_with("2,450 "), "{lang:?}: {credit}");
            assert!(req.starts_with("50 "), "{lang:?}: {req}");
            assert_eq!(format_minor_lang(4250, 2, Unit::Usd, lang), "$42.50");
            assert_eq!(format_minor_lang(2460, 2, Unit::Cny, lang), "¥24.60");
            if matches!(
                lang,
                Language::En | Language::Ru | Language::De | Language::Fr | Language::Es | Language::PtBr
            ) {
                let has_cjk = |s: &str| {
                    s.chars()
                        .any(|c| ('\u{3000}'..='\u{9FFF}').contains(&c) || ('\u{AC00}'..='\u{D7AF}').contains(&c))
                };
                assert!(!has_cjk(&credit), "CJK leak in {lang:?}: {credit}");
                assert!(!has_cjk(&req), "CJK leak in {lang:?}: {req}");
            }
        }
        assert_eq!(
            format_minor_lang(245000, 2, Unit::Credit, Language::ZhTw),
            "2,450 積分"
        );
        assert_eq!(
            format_minor_lang(245000, 2, Unit::Credit, Language::Ja),
            "2,450 クレジット"
        );
        assert_eq!(
            format_minor_lang(245000, 2, Unit::Credit, Language::Ko),
            "2,450 크레딧"
        );
    }

    #[test]
    fn custom_credit_pool_definition_validates_resolves_and_evaluates_with_custom_ttl() {
        let now = utc("2026-12-29T12:00:00Z");
        let today = ymd(2026, 12, 29);

        let def = CustomCreditPoolDefinition {
            pool_id: "my-cloud-credits".into(),
            provider: "my-cloud".into(),
            label: "My Cloud Credits".into(),
            short_label: "MCC".into(),
            unit: Unit::Credit,
            scale: 2,
            console_url: Some("https://example.com/billing".into()),
            deduction_order: Some("Expiring first".into()),
            harness: Some(HarnessConfig::Http {
                url: "https://example.com/credits.json".into(),
                auth_header_env: Some("MY_CLOUD_AUTH".into()),
            }),
            poll_seconds: 120,
            ttl_seconds: 600,
        };
        def.validate().unwrap();

        // Reject builtin ID collision, invalid poll_seconds, invalid scale, invalid short label, and invalid harness.
        let mut bad = def.clone();
        bad.pool_id = OPENAI_CREDITS_POOL_ID.into();
        assert_eq!(bad.validate(), Err("BUILTIN_POOL_CONFLICT"));

        let mut bad_poll = def.clone();
        bad_poll.poll_seconds = 10;
        assert_eq!(bad_poll.validate(), Err("INVALID_POLL_SECONDS"));

        let mut bad_scale = def.clone();
        bad_scale.scale = 10;
        assert_eq!(bad_scale.validate(), Err("INVALID_SCALE"));

        let mut bad_short = def.clone();
        bad_short.short_label = "x".repeat(21);
        assert_eq!(bad_short.validate(), Err("INVALID_POOL_SHORT_LABEL"));

        let mut bad_harness = def.clone();
        bad_harness.harness = Some(HarnessConfig::Http {
            url: "https://user:pass@example.com/credits.json".into(),
            auth_header_env: None,
        });
        assert_eq!(bad_harness.validate(), Err("INVALID_HARNESS"));

        // Store round-trip + backward compatibility with v1 JSON omitting `definition`.
        let mut store = CreditPoolStore::default();
        store.pools.insert(
            def.pool_id.clone(),
            StoredCreditPool {
                config: PoolSyncConfig {
                    enabled: true,
                    widget: true,
                    region: None,
                },
                definition: Some(def.clone()),
                snapshot: None,
            },
        );
        let wire = serde_json::to_string(&store).unwrap();
        let restored: CreditPoolStore = serde_json::from_str(&wire).unwrap();
        assert_eq!(restored, store);

        let legacy_store_json = r#"{"schemaVersion":1,"pools":{"openai-credits":{"config":{"enabled":true,"widget":true}}}}"#;
        let legacy_store: CreditPoolStore = serde_json::from_str(legacy_store_json).unwrap();
        assert_eq!(legacy_store.pools[OPENAI_CREDITS_POOL_ID].definition, None);

        let spec = resolve_pool_spec("my-cloud-credits", &store).unwrap();
        assert!(spec.custom);
        assert!(spec.harness.is_some());
        assert_eq!(spec.ttl_seconds, 600);

        let manual = build_manual_snapshot_for(&spec, Some(500000), Some(245050), vec![], None, now)
            .unwrap();
        assert_eq!(manual.pool_id, "my-cloud-credits");
        assert!(!manual.automatic);

        let auto = aggregate_reader_ok_for(
            &spec,
            &CreditReaderOk {
                organization: Some("Cloud Team".into()),
                total_minor: Some(500000),
                remaining_minor: Some(245050),
                lots: vec![],
            },
            now - TimeDelta::seconds(601),
        )
        .unwrap();
        let eval_stale = evaluate_pool_with_spec(&spec, Some(&auto), None, now, today);
        assert_eq!(eval_stale.freshness, PoolFreshness::StaleAge);
        assert!(eval_stale.stale);

        // Verify canonical credit-pool-snapshot.v1.schema.json parses as valid JSON.
        let schema: serde_json::Value =
            serde_json::from_str(include_str!("../../../contracts/credit-pool-snapshot.v1.schema.json"))
                .unwrap();
        assert_eq!(schema["title"], "CreditPoolSnapshot v1");
    }
}
