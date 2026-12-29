use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};

pub mod config;
pub mod credits;
pub mod dashboard;
pub mod display;
pub mod format;
pub mod query;
pub mod state_machine;
mod validation;

pub use validation::{valid_decimal, valid_id};

const MOCK: &str = include_str!("../../../contracts/fixtures/quota-snapshot.v1.mock.json");
const DEFAULT_THEME: &str = include_str!("../../../contracts/fixtures/theme.v1.default.json");

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QuotaSnapshot {
    pub schema_version: u8,
    pub revision: u64,
    pub account: Account,
    pub source: Source,
    pub status: Status,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub observed_at: Option<DateTime<Utc>>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub attempted_at: Option<DateTime<Utc>>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub retry_at: Option<DateTime<Utc>>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub problem: Option<String>,
    pub meters: Vec<Meter>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub model_usage: Vec<ModelUsage>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Account {
    pub id: String,
    pub alias: String,
    pub name: String,
    pub provider: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Mock,
    Live,
    Harness,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Healthy,
    StaleCache,
    RateLimited,
    AuthExpired,
    AdapterError,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Meter {
    pub id: String,
    pub label: String,
    pub kind: MeterKind,
    pub limit: Limit,
    pub reset: Reset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MeterKind {
    Rolling,
    Periodic,
    Balance,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Limit {
    Ratio {
        remaining_percent: f64,
    },
    Amount {
        unit: Unit,
        remaining: String,
        used: String,
        total: String,
    },
    Balance {
        unit: Unit,
        remaining: String,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Reset {
    At { at: DateTime<Utc> },
    Unknown,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum Unit {
    #[serde(rename = "USD")]
    Usd,
    #[serde(rename = "CNY")]
    Cny,
    #[serde(rename = "token")]
    Token,
    #[serde(rename = "request")]
    Request,
    #[serde(rename = "credit")]
    Credit,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ModelUsage {
    pub model: String,
    pub amount: String,
    pub unit: Unit,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Batch {
    pub sequence: u64,
    pub accounts: Vec<QuotaSnapshot>,
}

impl Batch {
    pub fn demo_at(now: DateTime<Utc>) -> Self {
        let mut accounts: Vec<QuotaSnapshot> =
            serde_json::from_str(MOCK).expect("checked mock fixture");
        let base = accounts[0].observed_at.expect("checked sample timestamp");
        let shift = now.signed_duration_since(base);
        for snapshot in &mut accounts {
            shift_time(&mut snapshot.observed_at, shift);
            shift_time(&mut snapshot.attempted_at, shift);
            shift_time(&mut snapshot.retry_at, shift);
            for meter in &mut snapshot.meters {
                if let Reset::At { at } = &mut meter.reset {
                    *at += shift;
                }
            }
        }
        Self {
            sequence: 1,
            accounts,
        }
    }

    pub fn refresh_demo(&mut self, now: DateTime<Utc>) -> Self {
        self.sequence += 1;
        let index = [0, 2, 4][((self.sequence - 2) % 3) as usize];
        let changed = &mut self.accounts[index];
        changed.revision += 1;
        changed.observed_at = Some(now);
        changed.attempted_at = Some(now);
        if let Limit::Ratio { remaining_percent } = &mut changed.meters[0].limit {
            *remaining_percent = (*remaining_percent - 3.0).max(0.0);
        }
        Self {
            sequence: self.sequence,
            accounts: vec![changed.clone()],
        }
    }
}

fn shift_time(time: &mut Option<DateTime<Utc>>, shift: TimeDelta) {
    if let Some(instant) = time {
        *instant += shift;
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Theme {
    pub version: u8,
    pub accent: String,
    pub background: String,
    pub surface: String,
    pub density: Density,
    pub value_mode: ValueMode,
    pub show_countdown: bool,
    pub low_threshold: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    Comfortable,
    Compact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueMode {
    Percent,
    Absolute,
}

impl Default for Theme {
    fn default() -> Self {
        serde_json::from_str(DEFAULT_THEME).expect("checked default theme")
    }
}

impl Theme {
    pub fn from_json(text: &str) -> Result<Self, String> {
        if text.len() > 16 * 1024 {
            return Err("主题 JSON 不能超过 16 KiB。".into());
        }
        let theme: Self =
            serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|error| {
                format!(
                    "主题 JSON 字段或格式无效（第 {} 行，第 {} 列）。",
                    error.line(),
                    error.column()
                )
            })?;
        theme.validate()?;
        Ok(theme)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 || !(5..=50).contains(&self.low_threshold) {
            return Err("主题版本或低额度阈值无效。".into());
        }
        let value =
            |color: &str| luminance(color).ok_or_else(|| "颜色必须采用 #RRGGBB 格式。".to_string());
        let accent = value(&self.accent)?;
        let background = value(&self.background)?;
        for base in [&self.background, &self.surface] {
            let luminance = value(base)?;
            if (luminance >= 0.35) != (background >= 0.35) {
                return Err("画布和面板需要同为浅色或同为深色。".into());
            }
            if (accent.max(luminance) + 0.05) / (accent.min(luminance) + 0.05) < 3.0 {
                return Err("强调色与底色的对比度至少需要达到 3:1。".into());
            }
        }
        Ok(())
    }
}

pub fn luminance(color: &str) -> Option<f64> {
    let hex = color.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let channels = [0, 2, 4].map(|index| {
        let srgb = f64::from(u8::from_str_radix(&hex[index..index + 2], 16).expect("hex")) / 255.0;
        if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        }
    });
    Some(channels[0] * 0.2126 + channels[1] * 0.7152 + channels[2] * 0.0722)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_time() -> DateTime<Utc> {
        "2026-12-01T12:00:00Z".parse().unwrap()
    }

    #[test]
    fn fixture_round_trips_in_rust() {
        let input: Vec<QuotaSnapshot> = serde_json::from_str(MOCK).unwrap();
        let batch = Batch::demo_at(fixture_time());
        assert_eq!(
            serde_json::to_value(batch.accounts).unwrap(),
            serde_json::to_value(input).unwrap()
        );
    }

    #[test]
    fn demo_refresh_is_one_changed_account_and_preserves_reset() {
        let now = fixture_time();
        let mut batch = Batch::demo_at(now);
        let before = serde_json::to_value(&batch.accounts[0].meters[0].reset).unwrap();
        let delta = batch.refresh_demo(now + TimeDelta::minutes(1));
        let account = &delta.accounts[0];
        assert_eq!(delta.sequence, 2);
        assert_eq!(delta.accounts.len(), 1);
        assert_eq!(batch.accounts.len(), 8);
        assert_eq!(account.account.id, "oc-1");
        assert_eq!(account.revision, 2);
        assert_eq!(
            serde_json::to_value(&account.meters[0].reset).unwrap(),
            before
        );
        assert_eq!(batch.accounts[3].status, Status::StaleCache);
    }

    #[test]
    fn theme_round_trips_and_rejects_invalid_or_unreadable_input() {
        let theme = Theme::default();
        assert_eq!(
            Theme::from_json(&serde_json::to_string(&theme).unwrap()).unwrap(),
            theme
        );
        assert!(Theme::from_json(&DEFAULT_THEME.replace("#7c9afc", "#100000")).is_err());
        assert!(Theme::from_json(&DEFAULT_THEME.replace("#10131c", "#ffffff")).is_err());
        assert!(Theme::from_json(&DEFAULT_THEME.replace('"', "'")).is_err());
        assert!(
            Theme::from_json(&DEFAULT_THEME.replace("\"version\": 1", "\"version\": 2")).is_err()
        );
    }
}
