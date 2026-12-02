use std::path::PathBuf;

use chrono::{DateTime, Utc};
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

impl AccountConfig {
    pub fn poll_interval_seconds(&self) -> u64 {
        match self.poll_seconds {
            0 if self.account.provider == "codex" && self.harness.is_none() => 600,
            0 => 300,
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
            data_mode: DataMode::Mock,
            onboarding_dismissed: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
