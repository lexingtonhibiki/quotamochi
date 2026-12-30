use std::{collections::BTreeMap, path::PathBuf};

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};

use crate::{state_machine::apply_staleness, Account, QuotaSnapshot, Source, Status};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum CredentialRef {
    None,
    WindowsCredential { target: String },
    Environment { var_name: String },
    ProfilePath { path: PathBuf },
    LocalCodex,
    LocalOpenCodeGo,
    LocalOpenDesign,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum HarnessConfig {
    Cli {
        executable: PathBuf,
        args: Vec<String>,
    },
    Http {
        url: String,
        auth_header_env: Option<String>,
    },
    File {
        path: PathBuf,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AccountConfig {
    pub account: Account,
    pub enabled: bool,
    pub credential: CredentialRef,
    pub harness: Option<HarnessConfig>,
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli_path: Option<PathBuf>,
    pub poll_seconds: u64,
    pub ttl_seconds: u64,
}

pub const DEFAULT_POLL_SECONDS: u64 = 60;
pub const DESKTOP_POLL_RANGE: std::ops::RangeInclusive<u64> = 10..=60;

impl AccountConfig {
    pub fn poll_interval_seconds(&self) -> u64 {
        match self.poll_seconds {
            0 => DEFAULT_POLL_SECONDS,
            configured => configured,
        }
    }

    pub fn display_snapshot(
        &self,
        cached: Option<&QuotaSnapshot>,
        now: DateTime<Utc>,
    ) -> QuotaSnapshot {
        let source = if self.harness.is_some() {
            Source::Harness
        } else {
            Source::Live
        };
        let problem = if !self.enabled {
            "disabled"
        } else if let Some(snapshot) = cached.filter(|snapshot| {
            snapshot.account.id == self.account.id
                && snapshot.account.provider == self.account.provider
                && snapshot.source == source
        }) {
            let mut snapshot = apply_staleness(snapshot, self.ttl_seconds, now)
                .unwrap_or_else(|| snapshot.clone());
            snapshot.account = self.account.clone();
            return snapshot;
        } else if self.account.provider == "opendesign"
            && self.harness.is_none()
            && self.credential == CredentialRef::None
        {
            "credential_missing"
        } else {
            "not_fetched"
        };
        QuotaSnapshot {
            schema_version: 1,
            revision: 1,
            account: self.account.clone(),
            source,
            status: Status::AdapterError,
            observed_at: None,
            attempted_at: None,
            retry_at: None,
            problem: Some(problem.into()),
            meters: Vec::new(),
            model_usage: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DataMode {
    #[default]
    Mock,
    Configured,
    Mixed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetInputMode {
    Interactive,
    PassThrough,
    HoverReveal,
    #[default]
    AutoDodge,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub enum Language {
    #[default]
    #[serde(
        rename = "zh-CN",
        alias = "chinese",
        alias = "zh",
        alias = "zh_cn",
        alias = "zh-cn",
        alias = "zh_CN",
        alias = "zh-Hans"
    )]
    ZhCn,
    #[serde(
        rename = "zh-TW",
        alias = "zh_tw",
        alias = "zh-tw",
        alias = "zh_TW",
        alias = "zh-Hant",
        alias = "zh-HK"
    )]
    ZhTw,
    #[serde(
        rename = "en",
        alias = "english",
        alias = "en-US",
        alias = "en_US",
        alias = "en-us",
        alias = "en-GB"
    )]
    En,
    #[serde(rename = "ja", alias = "ja-JP", alias = "ja_JP", alias = "japanese")]
    Ja,
    #[serde(rename = "ko", alias = "ko-KR", alias = "ko_KR", alias = "korean")]
    Ko,
    #[serde(rename = "ru", alias = "ru-RU", alias = "ru_RU", alias = "russian")]
    Ru,
    #[serde(rename = "de", alias = "de-DE", alias = "de_DE", alias = "german")]
    De,
    #[serde(rename = "fr", alias = "fr-FR", alias = "fr_FR", alias = "french")]
    Fr,
    #[serde(rename = "es", alias = "es-ES", alias = "es_ES", alias = "spanish")]
    Es,
    #[serde(
        rename = "pt-BR",
        alias = "pt",
        alias = "pt_br",
        alias = "pt-br",
        alias = "pt_BR",
        alias = "portuguese"
    )]
    PtBr,
}

impl Language {
    pub const ALL: [Self; 10] = [
        Self::ZhCn,
        Self::ZhTw,
        Self::En,
        Self::Ja,
        Self::Ko,
        Self::Ru,
        Self::De,
        Self::Fr,
        Self::Es,
        Self::PtBr,
    ];

    pub const fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::En => "en",
            Self::Ja => "ja",
            Self::Ko => "ko",
            Self::Ru => "ru",
            Self::De => "de",
            Self::Fr => "fr",
            Self::Es => "es",
            Self::PtBr => "pt-BR",
        }
    }

    pub const fn native_name(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::ZhTw => "繁體中文",
            Self::En => "English",
            Self::Ja => "日本語",
            Self::Ko => "한국어",
            Self::Ru => "Русский",
            Self::De => "Deutsch",
            Self::Fr => "Français",
            Self::Es => "Español",
            Self::PtBr => "Português (BR)",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let normalized = raw.trim().to_ascii_lowercase().replace('_', "-");
        match normalized.as_str() {
            "zh-cn" | "zh" | "chinese" | "zh-hans" => Some(Self::ZhCn),
            "zh-tw" | "zh-hant" | "zh-hk" => Some(Self::ZhTw),
            "en" | "english" | "en-us" | "en-gb" => Some(Self::En),
            "ja" | "ja-jp" | "japanese" => Some(Self::Ja),
            "ko" | "ko-kr" | "korean" => Some(Self::Ko),
            "ru" | "ru-ru" | "russian" => Some(Self::Ru),
            "de" | "de-de" | "german" => Some(Self::De),
            "fr" | "fr-fr" | "french" => Some(Self::Fr),
            "es" | "es-es" | "spanish" => Some(Self::Es),
            "pt-br" | "pt" | "portuguese" => Some(Self::PtBr),
            _ => None,
        }
    }

    pub const fn to_u8(self) -> u8 {
        match self {
            Self::ZhCn => 0,
            Self::ZhTw => 1,
            Self::En => 2,
            Self::Ja => 3,
            Self::Ko => 4,
            Self::Ru => 5,
            Self::De => 6,
            Self::Fr => 7,
            Self::Es => 8,
            Self::PtBr => 9,
        }
    }

    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::ZhCn),
            1 => Some(Self::ZhTw),
            2 => Some(Self::En),
            3 => Some(Self::Ja),
            4 => Some(Self::Ko),
            5 => Some(Self::Ru),
            6 => Some(Self::De),
            7 => Some(Self::Fr),
            8 => Some(Self::Es),
            9 => Some(Self::PtBr),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StudioPreset {
    Paper,
    Graphite,
    Dusk,
    Jade,
    HighContrast,
    Personal,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StudioColors {
    pub background: String,
    pub surface: String,
    pub accent: String,
}

impl From<&crate::Theme> for StudioColors {
    fn from(theme: &crate::Theme) -> Self {
        Self {
            background: theme.background.clone(),
            surface: theme.surface.clone(),
            accent: theme.accent.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemeRotation {
    pub enabled: bool,
    pub days: u8,
    pub next_at: Option<DateTime<Utc>>,
    pub included: Vec<StudioPreset>,
    pub active: Option<StudioPreset>,
    pub colors: BTreeMap<StudioPreset, StudioColors>,
    pub reduce_motion: Option<bool>,
}

impl Default for ThemeRotation {
    fn default() -> Self {
        Self {
            enabled: true,
            days: 3,
            next_at: None,
            included: vec![
                StudioPreset::Paper,
                StudioPreset::Graphite,
                StudioPreset::Dusk,
                StudioPreset::Jade,
            ],
            active: None,
            colors: BTreeMap::new(),
            reduce_motion: None,
        }
    }
}

impl ThemeRotation {
    pub const INTERVALS: [u8; 4] = [1, 3, 7, 14];

    pub fn restart(&mut self, now: DateTime<Utc>) {
        self.next_at = self
            .enabled
            .then(|| now + TimeDelta::days(i64::from(self.days.clamp(1, 14))));
    }

    pub fn candidates(&self) -> Vec<StudioPreset> {
        let mut choices = self.included.clone();
        choices.sort_unstable();
        choices.dedup();
        choices.retain(|preset| {
            Some(*preset) != self.active
                && (*preset != StudioPreset::Personal || self.colors.contains_key(preset))
        });
        choices
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WindowPrefs {
    pub last_view: String,
    pub widget_x: Option<i32>,
    pub widget_y: Option<i32>,
    pub dashboard_w: u32,
    pub dashboard_h: u32,
    pub pinned: bool,
    pub snap_enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_expanded_at_edge: bool,
    #[serde(default)]
    pub widget_input_mode: WidgetInputMode,
    #[serde(default = "default_widget_key_wake")]
    pub widget_key_wake: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widget_input_before_passthrough: Option<WidgetInputMode>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub widget_input_suspended: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub widget_guide_dismissed: bool,
    #[serde(default)]
    pub language: Language,
    #[serde(skip)]
    pub theme_rotation: ThemeRotation,
    pub data_mode: DataMode,
    pub onboarding_dismissed: bool,
}

impl Default for WindowPrefs {
    fn default() -> Self {
        Self {
            last_view: "dashboard".into(),
            widget_x: None,
            widget_y: None,
            dashboard_w: 1180,
            dashboard_h: 820,
            pinned: true,
            snap_enabled: true,
            keep_expanded_at_edge: false,
            widget_input_mode: WidgetInputMode::default(),
            widget_key_wake: default_widget_key_wake(),
            widget_input_before_passthrough: None,
            widget_input_suspended: false,
            widget_guide_dismissed: false,
            language: Language::default(),
            theme_rotation: ThemeRotation::default(),
            data_mode: DataMode::Mock,
            onboarding_dismissed: false,
        }
    }
}

impl WindowPrefs {
    pub fn effective_widget_input_mode(&self) -> WidgetInputMode {
        if self.widget_input_suspended {
            WidgetInputMode::Interactive
        } else {
            self.widget_input_mode
        }
    }

}

fn default_widget_key_wake() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_window_preferences_default_to_auto_dodge() {
        let mut json = serde_json::to_value(WindowPrefs::default()).unwrap();
        let keys = json.as_object_mut().unwrap();
        keys.remove("widgetInputMode");
        keys.remove("widgetKeyWake");
        keys.remove("language");
        keys.remove("themeRotation");
        let prefs: WindowPrefs = serde_json::from_value(json).unwrap();
        assert_eq!(prefs.widget_input_mode, WidgetInputMode::AutoDodge);
        assert!(prefs.widget_key_wake);
        assert_eq!(prefs.language, Language::ZhCn);
        assert!(prefs.theme_rotation.enabled);
        assert_eq!(prefs.theme_rotation.days, 3);
    }

    #[test]
    fn languages_serialize_bcp47_accept_legacy_aliases_and_map_indices() {
        assert_eq!(Language::ALL.len(), 10);
        for (idx, lang) in Language::ALL.into_iter().enumerate() {
            assert_eq!(lang.to_u8(), idx as u8);
            assert_eq!(Language::from_u8(idx as u8), Some(lang));
            assert_eq!(Language::parse(lang.code()), Some(lang));
            assert!(!lang.native_name().is_empty());
            let json = serde_json::to_string(&lang).unwrap();
            assert_eq!(json, format!("\"{}\"", lang.code()));
            assert_eq!(serde_json::from_str::<Language>(&json).unwrap(), lang);
        }
        assert_eq!(Language::from_u8(10), None);
        assert_eq!(Language::parse("invalid"), None);

        let aliases = [
            ("chinese", Language::ZhCn),
            ("zh", Language::ZhCn),
            ("zh_cn", Language::ZhCn),
            ("zh-cn", Language::ZhCn),
            ("zh-CN", Language::ZhCn),
            ("zh_tw", Language::ZhTw),
            ("zh-tw", Language::ZhTw),
            ("zh-TW", Language::ZhTw),
            ("zh-Hant", Language::ZhTw),
            ("english", Language::En),
            ("en-US", Language::En),
            ("en_US", Language::En),
            ("pt", Language::PtBr),
            ("pt_br", Language::PtBr),
            ("pt-br", Language::PtBr),
            ("pt-BR", Language::PtBr),
        ];
        for (raw, expected) in aliases {
            assert_eq!(
                serde_json::from_str::<Language>(&format!("\"{raw}\"")).unwrap(),
                expected,
                "serde alias {raw}"
            );
            assert_eq!(Language::parse(raw), Some(expected), "parse alias {raw}");
        }
    }

    #[test]
    fn temporarily_recovering_clicks_preserves_the_chosen_policy() {
        let mut prefs = WindowPrefs {
            widget_input_mode: WidgetInputMode::HoverReveal,
            widget_input_suspended: true,
            ..WindowPrefs::default()
        };
        let saved = serde_json::to_string(&prefs).unwrap();
        assert_eq!(serde_json::from_str::<WindowPrefs>(&saved).unwrap(), prefs);
        assert_eq!(prefs.effective_widget_input_mode(), WidgetInputMode::Interactive);
        prefs.widget_input_suspended = false;
        assert_eq!(prefs.effective_widget_input_mode(), WidgetInputMode::HoverReveal);
    }

    #[test]
    fn rotation_excludes_the_active_theme_and_preserves_custom_colors() {
        let mut rotation = ThemeRotation::default();
        let now = Utc::now();
        rotation.active = Some(StudioPreset::Paper);
        rotation.included.push(StudioPreset::Jade);
        rotation.included.push(StudioPreset::Personal);
        rotation.colors.insert(StudioPreset::Dusk, StudioColors::from(&crate::Theme::default()));
        rotation.restart(now);
        assert_eq!(rotation.next_at, Some(now + TimeDelta::days(3)));
        assert_eq!(rotation.candidates(), vec![StudioPreset::Graphite, StudioPreset::Dusk, StudioPreset::Jade]);
        assert!(rotation.colors.contains_key(&StudioPreset::Dusk));
        rotation.enabled = false;
        rotation.restart(now);
        assert!(rotation.next_at.is_none());
    }

    #[test]
    fn configured_view_keeps_only_the_matching_recent_observation() {
        let now = Utc::now();
        let mut snapshot = crate::Batch::demo_at(now).accounts.remove(0);
        snapshot.source = Source::Live;
        let mut config = AccountConfig {
            account: snapshot.account.clone(),
            enabled: true,
            credential: CredentialRef::None,
            harness: None,
            base_url: None,
            cli_path: None,
            poll_seconds: 300,
            ttl_seconds: 1200,
        };
        assert_eq!(
            config.display_snapshot(Some(&snapshot), now).status,
            Status::Healthy
        );
        let expired = now + chrono::TimeDelta::seconds(1201);
        assert_eq!(
            config.display_snapshot(Some(&snapshot), expired).status,
            Status::StaleCache
        );
        config.enabled = false;
        let disabled = config.display_snapshot(Some(&snapshot), now);
        assert_eq!(disabled.problem.as_deref(), Some("disabled"));
        assert!(disabled.meters.is_empty() && disabled.observed_at.is_none());
        config.enabled = true;
        snapshot.source = Source::Mock;
        let unavailable = config.display_snapshot(Some(&snapshot), now);
        assert_eq!(unavailable.problem.as_deref(), Some("not_fetched"));
        assert!(unavailable.observed_at.is_none());
    }

    #[test]
    fn config_serializes_references_and_window_preferences() {
        let config = AccountConfig {
            account: Account {
                id: "local".into(),
                provider: "codex".into(),
                alias: "Local".into(),
                name: "Local".into(),
            },
            enabled: true,
            credential: CredentialRef::Environment {
                var_name: "LOCAL_KEY".into(),
            },
            harness: Some(HarnessConfig::Http {
                url: "https://example.test".into(),
                auth_header_env: None,
            }),
            base_url: None,
            cli_path: None,
            poll_seconds: 600,
            ttl_seconds: 1200,
        };
        let mut json = serde_json::to_value(&config).unwrap();
        assert_eq!(json["credential"]["kind"], "environment");
        assert_eq!(json["credential"]["varName"], "LOCAL_KEY");
        assert_eq!(json["pollSeconds"], 600);
        let restored: AccountConfig = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(restored.credential, config.credential);
        assert_eq!(restored.harness, config.harness);
        json["credential"]["token"] = "forbidden".into();
        assert!(serde_json::from_value::<AccountConfig>(json).is_err());

        let prefs = WindowPrefs {
            widget_x: Some(-1200),
            keep_expanded_at_edge: true,
            data_mode: DataMode::Mixed,
            ..Default::default()
        };
        let mut wire = serde_json::to_value(&prefs).unwrap();
        assert_eq!(
            serde_json::from_value::<WindowPrefs>(wire.clone()).unwrap(),
            prefs
        );
        wire.as_object_mut().unwrap().remove("keepExpandedAtEdge");
        let previous: WindowPrefs = serde_json::from_value(wire).unwrap();
        assert_eq!(previous.widget_x, prefs.widget_x);
        assert!(!previous.keep_expanded_at_edge);
    }
}
