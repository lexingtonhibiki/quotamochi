use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use chrono::{DateTime, Utc};
use quota_core::{
    config::{AccountConfig, CredentialRef},
    state_machine::FetchOutcome,
    Limit, Meter, MeterKind, Reset,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::Deserialize;

use crate::{
    credentials::{self, SecretString},
    http, Fault,
};

const BASE_URL: &str = "https://opencode.ai";

#[derive(Deserialize)]
struct ApiKey {
    #[serde(rename = "type")]
    kind: String,
    key: String,
}

impl ApiKey {
    fn into_secret(self) -> Result<SecretString, &'static str> {
        if matches!(self.kind.as_str(), "api" | "key") && !self.key.trim().is_empty() {
            Ok(SecretString::new(self.key))
        } else {
            Err("credential_unavailable")
        }
    }
}

pub(crate) fn local_key() -> Result<SecretString, &'static str> {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".local").join("share")))
        .ok_or("credential_missing")?;
    local_key_from(&data_home.join("opencode"))
}

pub fn local_login_available() -> bool {
    local_key().is_ok()
}

fn local_key_from(dir: &Path) -> Result<SecretString, &'static str> {
    let database = dir.join("opencode.db");
    if database
        .try_exists()
        .map_err(|_| "credential_unavailable")?
    {
        let db = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| "credential_unavailable")?;
        db.busy_timeout(Duration::from_millis(300))
            .map_err(|_| "credential_unavailable")?;
        let has_credentials: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='credential')",
                [],
                |row| row.get(0),
            )
            .map_err(|_| "credential_unavailable")?;
        if has_credentials {
            let value: String = db
                .query_row(
                    "SELECT value FROM credential WHERE integration_id = 'opencode-go' AND active = 1
                     ORDER BY time_updated DESC, id DESC LIMIT 1",
                    [],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|_| "credential_unavailable")?
                .ok_or("credential_missing")?;
            return serde_json::from_str::<ApiKey>(&value)
                .map_err(|_| "credential_unavailable")?
                .into_secret();
        }
    }
    #[derive(Deserialize)]
    struct AuthFile {
        #[serde(rename = "opencode-go")]
        go: Option<ApiKey>,
    }
    let auth: AuthFile = credentials::read_login_json(&dir.join("auth.json"))?;
    auth.go.ok_or("credential_missing")?.into_secret()
}

#[derive(Deserialize)]
struct UsageResponse {
    usage: Usage,
}

#[derive(Deserialize)]
struct Usage {
    rolling: Window,
    weekly: Window,
    monthly: Window,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    percent: f64,
    resets_at: Option<DateTime<Utc>>,
}

pub async fn fetch(config: &AccountConfig) -> FetchOutcome {
    match credentials::resolve(config) {
        Ok(key) => crate::fetch_api_with_key(config, &key).await,
        Err(code) => Fault::Auth(code).outcome(Utc::now()),
    }
}

pub(crate) async fn read(config: &AccountConfig, secret: &SecretString) -> Result<Vec<Meter>, Fault> {
    let base = if config.credential == CredentialRef::LocalOpenCodeGo {
        BASE_URL
    } else {
        config.base_url.as_deref().unwrap_or(BASE_URL)
    };
    let url = http::endpoint(base, "inference/go/v1/usage")?;
    let response = http::client()?
        .get(url)
        .bearer_auth(secret.expose().trim())
        .send()
        .await
        .map_err(http::transport_error)?;
    http::check_status(&response, "entitlement_required")?;
    let payload = http::body(response).await?;
    let UsageResponse { usage } =
        serde_json::from_slice(&payload).map_err(|_| Fault::Adapter("invalid_response"))?;
    Ok([
        ("5h", MeterKind::Rolling, usage.rolling),
        ("1w", MeterKind::Periodic, usage.weekly),
        ("1m", MeterKind::Periodic, usage.monthly),
    ]
    .into_iter()
    .map(|(id, kind, window)| {
        let reset = if matches!(kind, MeterKind::Rolling) && window.percent == 0.0 {
            Reset::Unknown
        } else {
            window
                .resets_at
                .map_or(Reset::Unknown, |at| Reset::At { at })
        };
        Meter {
            id: id.into(),
            label: id.into(),
            kind,
            limit: Limit::Ratio {
                remaining_percent: (100.0 - window.percent).clamp(0.0, 100.0),
            },
            reset,
        }
    })
    .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_the_active_go_account_from_the_wal() {
        let dir = tempfile::tempdir().unwrap();
        let database = dir.path().join("opencode.db");
        let db = Connection::open(&database).unwrap();
        db.execute_batch(
            r#"PRAGMA journal_mode = WAL;
             CREATE TABLE credential (
                 id TEXT PRIMARY KEY, integration_id TEXT, value TEXT, active INTEGER, time_updated INTEGER
             );
             INSERT INTO credential VALUES
                 ('go', 'opencode-go', '{"type":"key","key":"local-test"}', 1, 1),
                 ('inactive', 'opencode-go', '{"type":"key","key":"stale"}', 0, 9),
                 ('other', 'opencode-go-g', '{"type":"key","key":"other"}', 1, 9);"#,
        ).unwrap();
        assert_eq!(local_key_from(dir.path()).unwrap().expose(), "local-test");
        std::fs::write(
            dir.path().join("auth.json"),
            r#"{"opencode-go":{"type":"api","key":"legacy-test"}}"#,
        )
        .unwrap();
        db.execute("UPDATE credential SET active = 0", []).unwrap();
        assert_eq!(
            local_key_from(dir.path()).unwrap_err(),
            "credential_missing"
        );
        db.execute("DROP TABLE credential", []).unwrap();
        assert_eq!(local_key_from(dir.path()).unwrap().expose(), "legacy-test");
    }
}
