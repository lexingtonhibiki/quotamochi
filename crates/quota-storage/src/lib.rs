use std::{
    env,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use quota_core::{
    config::{AccountConfig, CredentialRef, HarnessConfig, ThemeRotation, WindowPrefs},
    Account, QuotaSnapshot, Theme,
};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};

mod display;
pub use display::AccountEdit;

#[cfg(test)]
mod tests;

pub struct Storage {
    connection: Connection,
    profile_dir: PathBuf,
}

pub type Result<T> = std::result::Result<T, String>;

const PROFILE_DIR_NAME: &str = "AIQuotaDashboardNative";

pub fn profile_dir() -> Result<PathBuf> {
    if let Some(dir) = env::var_os("AI_QUOTA_PROFILE_DIR") {
        let path = PathBuf::from(dir);
        return if path.is_absolute() {
            Ok(path)
        } else {
            Err("AI_QUOTA_PROFILE_DIR must be an absolute path".into())
        };
    }
    #[cfg(windows)]
    {
        let base = env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .ok_or("LOCALAPPDATA environment variable is unavailable")?;
        Ok(base.join(PROFILE_DIR_NAME))
    }
    #[cfg(target_os = "macos")]
    {
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or("HOME environment variable is unavailable")?;
        Ok(macos_profile_dir(&home))
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let base = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
            .ok_or("HOME / XDG_DATA_HOME environment variable is unavailable")?;
        Ok(base.join(PROFILE_DIR_NAME))
    }
}

#[cfg(any(target_os = "macos", test))]
fn macos_profile_dir(home: &Path) -> PathBuf {
    let preferred = home
        .join("Library")
        .join("Application Support")
        .join(PROFILE_DIR_NAME);
    let legacy = home.join(".local").join("share").join(PROFILE_DIR_NAME);
    if !preferred.join("quota.db").is_file() && legacy.join("quota.db").is_file() {
        legacy
    } else {
        preferred
    }
}

impl Storage {
    pub fn open(profile_dir: &Path) -> Result<Self> {
        fs::create_dir_all(profile_dir).map_err(|e| io_error("create profile directory", e))?;
        let mut connection = db(Connection::open(profile_dir.join("quota.db")))?;
        db(connection.execute_batch(
            "PRAGMA busy_timeout=5000; PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;",
        ))?;
        let transaction =
            db(connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate))?;
        let version: u32 =
            db(transaction.pragma_query_value(None, "user_version", |row| row.get(0)))?;
        match version {
            0 => db(transaction.execute_batch(
                "CREATE TABLE theme_settings (id INTEGER PRIMARY KEY CHECK (id=1), json TEXT NOT NULL);
                 CREATE TABLE account_configs (account_id TEXT PRIMARY KEY, json TEXT NOT NULL);
                 CREATE TABLE snapshot_cache (account_id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at TEXT NOT NULL);
                 CREATE TABLE window_state (id INTEGER PRIMARY KEY CHECK (id=1), json TEXT NOT NULL);
                 CREATE TABLE audit_events (
                    id INTEGER PRIMARY KEY AUTOINCREMENT, timestamp TEXT NOT NULL,
                    account_id TEXT NOT NULL, provider TEXT NOT NULL, event_kind TEXT NOT NULL,
                    code TEXT NOT NULL, summary TEXT NOT NULL
                 );
                 PRAGMA user_version=1;",
            ))?,
            1 => {}
            _ => return Err("unsupported quota database schema version".into()),
        }
        db(transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS snapshot_previous (account_id TEXT PRIMARY KEY, json TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS quota_history (
               account_id TEXT NOT NULL,
               bucket INTEGER NOT NULL,
               json TEXT NOT NULL,
               PRIMARY KEY(account_id,bucket)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS display_config (id INTEGER PRIMARY KEY CHECK (id=1), json TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS theme_rotation (id INTEGER PRIMARY KEY CHECK (id=1), json TEXT NOT NULL);",
        ))?;
        db(transaction.commit())?;
        Ok(Self {
            connection,
            profile_dir: profile_dir.to_owned(),
        })
    }

    pub fn open_read_only(profile_dir: &Path) -> Result<Option<Self>> {
        let db_path = profile_dir.join("quota.db");
        match db_path.try_exists() {
            Ok(false) => return Ok(None),
            Ok(true) => {}
            Err(error) => return Err(io_error("check quota database", error)),
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection = db(Connection::open_with_flags(&db_path, flags))?;
        db(connection.execute_batch("PRAGMA busy_timeout=5000; PRAGMA query_only=ON;"))?;
        let version: u32 =
            db(connection.pragma_query_value(None, "user_version", |row| row.get(0)))?;
        match version {
            0 => return Ok(None),
            1 => {}
            _ => return Err("unsupported quota database schema version".into()),
        }
        Ok(Some(Self {
            connection,
            profile_dir: profile_dir.to_owned(),
        }))
    }

    pub fn theme(&self) -> Result<Option<Theme>> {
        let theme: Option<String> = db(self
            .connection
            .query_row("SELECT json FROM theme_settings WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional())?;
        theme.map(|json| Theme::from_json(&json)).transpose()
    }

    pub fn save_theme(&self, theme: &Theme) -> Result<()> {
        theme.validate()?;
        db(self.connection.execute(
            "INSERT OR REPLACE INTO theme_settings(id,json) VALUES (1,?1)",
            [encode(theme)?],
        ))?;
        Ok(())
    }

    pub fn save_theme_and_window_prefs(&self, theme: &Theme, prefs: &WindowPrefs) -> Result<()> {
        theme.validate()?;
        let transaction = db(self.connection.unchecked_transaction())?;
        db(transaction.execute(
            "INSERT OR REPLACE INTO theme_settings (id,json) VALUES (1,?1)",
            [encode(theme)?],
        ))?;
        db(transaction.execute(
            "INSERT OR REPLACE INTO window_state (id,json) VALUES (1,?1)",
            [encode(prefs)?],
        ))?;
        put_theme_rotation(&transaction, &prefs.theme_rotation)?;
        db(transaction.commit())
    }

    pub fn clear_theme(&self) -> Result<()> {
        db(self.connection.execute("DELETE FROM theme_settings", []))?;
        Ok(())
    }

    pub fn export_theme_to_path(&self, path: &Path) -> Result<()> {
        let theme = self.theme()?.unwrap_or_default();
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut temp = tempfile::NamedTempFile::new_in(parent)
            .map_err(|e| io_error("create theme export", e))?;
        writeln!(temp, "{}", theme.to_pretty_json()?)
            .map_err(|e| io_error("write theme export", e))?;
        temp.as_file()
            .sync_all()
            .map_err(|e| io_error("flush theme export", e))?;
        temp.persist(path)
            .map_err(|e| io_error("replace theme export", e.error))?;
        Ok(())
    }

    pub fn import_theme_from_path(&self, path: &Path) -> Result<Theme> {
        let mut text = String::new();
        File::open(path)
            .and_then(|file| file.take(16 * 1024 + 1).read_to_string(&mut text))
            .map_err(|e| io_error("read theme import", e))?;
        let theme = Theme::from_json(&text)?;
        self.save_theme(&theme)?;
        Ok(theme)
    }

    pub fn account_configs(&self) -> Result<Vec<AccountConfig>> {
        let mut query = db(self
            .connection
            .prepare("SELECT json FROM account_configs ORDER BY account_id"))?;
        let configs: Vec<AccountConfig> = read_json_rows(&mut query)?;
        for config in &configs {
            validate_config(config)?;
        }
        Ok(configs)
    }

    pub fn save_account_config(&self, config: &AccountConfig) -> Result<()> {
        let transaction = db(rusqlite::Transaction::new_unchecked(
            &self.connection,
            rusqlite::TransactionBehavior::Immediate,
        ))?;
        put_config(&transaction, config)?;
        display::bump_revision(&transaction)?;
        db(transaction.commit())
    }

    pub fn save_account_config_and_clear_snapshot(&mut self, config: &AccountConfig) -> Result<()> {
        let transaction = db(self.connection.transaction())?;
        put_config(&transaction, config)?;
        clear_snapshots(&transaction, &config.account.id)?;
        display::bump_revision(&transaction)?;
        db(transaction.commit())
    }

    pub fn replace_account_configs(&mut self, configs: &[AccountConfig]) -> Result<()> {
        let transaction = db(self.connection.transaction())?;
        db(transaction.execute("DELETE FROM account_configs", []))?;
        let mut ids = std::collections::HashSet::new();
        for config in configs {
            if !ids.insert(&config.account.id) {
                return Err("duplicate account id".into());
            }
            put_config(&transaction, config)?;
        }
        display::bump_revision(&transaction)?;
        db(transaction.commit())
    }

    pub fn add_account_configs(&mut self, configs: &[AccountConfig]) -> Result<usize> {
        let transaction = db(self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate))?;
        let mut added = 0;
        for config in configs {
            validate_config(config)?;
            added += db(transaction.execute(
                "INSERT OR IGNORE INTO account_configs(account_id,json) VALUES (?1,?2)",
                params![config.account.id, encode(config)?],
            ))?;
        }
        if added > 0 {
            display::bump_revision(&transaction)?;
        }
        db(transaction.commit())?;
        Ok(added)
    }

    pub fn delete_account_config(&self, account_id: &str) -> Result<()> {
        let transaction = db(rusqlite::Transaction::new_unchecked(
            &self.connection,
            rusqlite::TransactionBehavior::Immediate,
        ))?;
        let deleted = db(transaction.execute(
            "DELETE FROM account_configs WHERE account_id=?1",
            [account_id],
        ))?;
        if deleted > 0 {
            clear_snapshots(&transaction, account_id)?;
            display::bump_revision(&transaction)?;
        }
        db(transaction.commit())
    }

    pub fn snapshot(&self, account_id: &str) -> Result<Option<QuotaSnapshot>> {
        read_snapshot(
            &self.connection,
            "SELECT json FROM snapshot_cache WHERE account_id=?1",
            account_id,
        )
    }

    pub fn previous_snapshot(&self, account_id: &str) -> Result<Option<QuotaSnapshot>> {
        if !table_exists(&self.connection, "snapshot_previous")? {
            return Ok(None);
        }
        read_snapshot(
            &self.connection,
            "SELECT json FROM snapshot_previous WHERE account_id=?1",
            account_id,
        )
    }

    pub fn snapshots(&self) -> Result<Vec<QuotaSnapshot>> {
        let mut query = db(self
            .connection
            .prepare("SELECT json FROM snapshot_cache ORDER BY account_id"))?;
        let rows = db(query.query_map([], |row| row.get::<_, String>(0)))?;
        rows.map(|row| decode_snapshot(&db(row)?)).collect()
    }

    pub fn save_snapshot(&self, snapshot: &QuotaSnapshot) -> Result<()> {
        let transaction = db(self.connection.unchecked_transaction())?;
        put_snapshot(&transaction, snapshot, Utc::now())?;
        db(transaction.commit())
    }

    pub fn delete_snapshot(&self, account_id: &str) -> Result<()> {
        let transaction = db(self.connection.unchecked_transaction())?;
        clear_snapshots(&transaction, account_id)?;
        db(transaction.commit())
    }

    pub fn window_prefs(&self) -> Result<Option<WindowPrefs>> {
        let json: Option<String> = db(self
            .connection
            .query_row("SELECT json FROM window_state WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional())?;
        let Some(mut prefs) = json.as_deref().map(decode::<WindowPrefs>).transpose()? else {
            return Ok(None);
        };
        let rotation: Option<String> = if table_exists(&self.connection, "theme_rotation")? {
            db(self
                .connection
                .query_row("SELECT json FROM theme_rotation WHERE id=1", [], |row| {
                    row.get(0)
                })
                .optional())?
        } else {
            None
        };
        if let Some(rotation) = rotation {
            prefs.theme_rotation = decode(&rotation)?;
        }
        Ok(Some(prefs))
    }

    pub fn save_window_prefs(&self, preferences: &WindowPrefs) -> Result<()> {
        db(self.connection.execute(
            "INSERT OR REPLACE INTO window_state(id,json) VALUES (1,?1)",
            [encode(preferences)?],
        ))?;
        Ok(())
    }

    pub fn save_theme_rotation(&self, rotation: &ThemeRotation) -> Result<()> {
        put_theme_rotation(&self.connection, rotation)
    }

    pub fn clear_window_prefs(&self) -> Result<()> {
        let transaction = db(self.connection.unchecked_transaction())?;
        db(transaction.execute("DELETE FROM window_state", []))?;
        db(transaction.execute("DELETE FROM theme_rotation", []))?;
        db(transaction.commit())
    }

    pub fn record_event(
        &mut self,
        timestamp: DateTime<Utc>,
        account: &Account,
        kind: AuditKind,
        code: Option<&str>,
    ) -> Result<()> {
        let transaction = db(self.connection.transaction())?;
        put_event(&transaction, timestamp, account, kind, code)?;
        db(transaction.commit())
    }

    pub fn save_poll_update(
        &mut self,
        snapshot: &QuotaSnapshot,
        kind: AuditKind,
        timestamp: DateTime<Utc>,
    ) -> Result<()> {
        let transaction = db(self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate))?;
        if let Some(latest) = snapshot
            .observed_at
            .filter(|_| snapshot.status == quota_core::Status::Healthy)
        {
            let account_id = &snapshot.account.id;
            if let Some(previous) = read_snapshot(
                &transaction,
                "SELECT json FROM snapshot_cache WHERE account_id=?1",
                account_id,
            )?
            .filter(|old| {
                old.source == snapshot.source
                    && old.account.provider == snapshot.account.provider
                    && old.observed_at.is_some_and(|at| at < latest)
            }) {
                db(transaction.execute(
                    "INSERT OR REPLACE INTO snapshot_previous(account_id,json) VALUES (?1,?2)",
                    params![account_id, encode(&previous)?],
                ))?;
            }
        }
        put_snapshot(&transaction, snapshot, timestamp)?;
        put_event(
            &transaction,
            timestamp,
            &snapshot.account,
            kind,
            snapshot.problem.as_deref(),
        )?;
        db(transaction.commit())
    }

    pub fn audit_events(&self) -> Result<Vec<AuditEvent>> {
        let mut query = db(self.connection.prepare(
            "SELECT id,timestamp,account_id,provider,event_kind,code,summary FROM audit_events ORDER BY id DESC",
        ))?;
        let rows = db(query.query_map([], |row| {
            Ok(AuditEvent {
                id: row.get(0)?,
                timestamp: row.get(1)?,
                account_id: row.get(2)?,
                provider: row.get(3)?,
                event_kind: row.get(4)?,
                code: row.get(5)?,
                summary: row.get(6)?,
            })
        }))?;
        db(rows.collect())
    }

    /// Read the retained observations in sampling order. The caller chooses its chart range.
    pub fn quota_history(&self, since: DateTime<Utc>) -> Result<Vec<QuotaSnapshot>> {
        if !table_exists(&self.connection, "quota_history")? {
            return Ok(Vec::new());
        }
        let mut stmt = db(self.connection.prepare(
            "SELECT json FROM quota_history WHERE bucket>=?1 ORDER BY bucket",
        ))?;
        let rows = db(stmt.query_map([since.timestamp().div_euclid(900)], |row| {
            row.get::<_, String>(0)
        }))?;
        rows.map(|row| decode_snapshot(&db(row)?)).collect()
    }

    pub fn clear_audit_events(&self) -> Result<()> {
        db(self.connection.execute("DELETE FROM audit_events", []))?;
        Ok(())
    }
}

fn validate_config(config: &AccountConfig) -> Result<()> {
    config.account.validate()?;
    if config.cli_path.as_ref().is_some_and(|path| {
        !path.is_absolute() || !matches!(config.account.provider.as_str(), "codex" | "antigravity")
    }) {
        return Err("invalid CLI path".into());
    }
    let name_is_valid = |name: &str| {
        let mut bytes = name.bytes();
        bytes
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
            && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
    };
    let valid = match &config.credential {
        CredentialRef::None | CredentialRef::ProfilePath { .. } => true,
        CredentialRef::WindowsCredential { target } => {
            *target
                == format!(
                    "local.aiquotadashboard/{}/{}",
                    config.account.provider, config.account.id,
                )
        }
        CredentialRef::Environment { var_name } => name_is_valid(var_name),
        CredentialRef::LocalCodex => config.account.provider == "codex",
        CredentialRef::LocalOpenCodeGo => config.account.provider == "opencode-go",
        CredentialRef::LocalOpenDesign => config.account.provider == "opendesign",
    };
    if !valid {
        return Err("invalid credential reference".into());
    }
    let has_userinfo = |url: &str| {
        url.split_once("://").is_some_and(|(_, rest)| {
            rest.split(['/', '\\', '?', '#'])
                .next()
                .is_some_and(|authority| authority.contains('@'))
        })
    };
    if config.base_url.as_deref().is_some_and(has_userinfo) {
        return Err("URL credentials are forbidden".into());
    }
    if let Some(HarnessConfig::Http {
        url,
        auth_header_env,
    }) = &config.harness
    {
        if has_userinfo(url)
            || auth_header_env
                .as_deref()
                .is_some_and(|name| !name_is_valid(name))
        {
            return Err("invalid harness credential reference".into());
        }
    }
    Ok(())
}

fn put_theme_rotation(connection: &Connection, rotation: &ThemeRotation) -> Result<()> {
    db(connection.execute(
        "INSERT OR REPLACE INTO theme_rotation (id,json) VALUES (1,?1)",
        [encode(rotation)?],
    ))?;
    Ok(())
}

fn put_config(connection: &Connection, config: &AccountConfig) -> Result<()> {
    validate_config(config)?;
    db(connection.execute(
        "INSERT OR REPLACE INTO account_configs(account_id,json) VALUES (?1,?2)",
        params![config.account.id, encode(config)?],
    ))?;
    Ok(())
}

fn put_snapshot(
    connection: &Connection,
    snapshot: &QuotaSnapshot,
    timestamp: DateTime<Utc>,
) -> Result<()> {
    snapshot.validate()?;
    let json = encode(snapshot)?;
    db(connection.execute(
        "INSERT OR REPLACE INTO snapshot_cache(account_id,json,updated_at) VALUES (?1,?2,?3)",
        params![snapshot.account.id, &json, timestamp.to_rfc3339()],
    ))?;
    if snapshot.status == quota_core::Status::Healthy
        && snapshot.source != quota_core::Source::Mock
        && snapshot.meters.iter().any(|meter| meter.kind != quota_core::MeterKind::Balance)
    {
        if let Some(observed) = snapshot.observed_at {
            let bucket = observed.timestamp().div_euclid(900);
            let inserted = db(connection.execute(
                "INSERT OR IGNORE INTO quota_history(account_id,bucket,json) VALUES (?1,?2,?3)",
                params![snapshot.account.id, bucket, json],
            ))?;
            if inserted != 0 {
                db(connection.execute(
                    "DELETE FROM quota_history WHERE account_id=?1 AND bucket<?2",
                    params![snapshot.account.id, bucket - 7 * 96],
                ))?;
            }
        }
    }
    Ok(())
}

fn clear_snapshots(connection: &Connection, account_id: &str) -> Result<()> {
    db(connection.execute(
        "DELETE FROM snapshot_cache WHERE account_id=?1",
        [account_id],
    ))?;
    db(connection.execute(
        "DELETE FROM snapshot_previous WHERE account_id=?1",
        [account_id],
    ))?;
    db(connection.execute("DELETE FROM quota_history WHERE account_id=?1", [account_id]))?;
    Ok(())
}

fn read_snapshot(
    connection: &Connection,
    query: &str,
    account_id: &str,
) -> Result<Option<QuotaSnapshot>> {
    let value: Option<String> = db(connection
        .query_row(query, [account_id], |row| row.get(0))
        .optional())?;
    value.as_deref().map(decode_snapshot).transpose()
}

fn decode_snapshot(json: &str) -> Result<QuotaSnapshot> {
    let snapshot: QuotaSnapshot = decode(json)?;
    snapshot.validate()?;
    Ok(snapshot)
}

#[derive(Clone, Copy, Debug)]
pub enum AuditKind {
    Collected,
    Failed,
    Stale,
}

#[derive(Debug, PartialEq, Eq)]
pub struct AuditEvent {
    pub id: i64,
    pub timestamp: String,
    pub account_id: String,
    pub provider: String,
    pub event_kind: String,
    pub code: String,
    pub summary: String,
}

fn put_event(
    connection: &Connection,
    timestamp: DateTime<Utc>,
    account: &Account,
    kind: AuditKind,
    code: Option<&str>,
) -> Result<()> {
    account.validate()?;
    let (kind, summary, code) = match kind {
        AuditKind::Collected => ("collected", "Quota observation updated", "ok"),
        AuditKind::Stale => ("stale", "Cached quota observation expired", "cache_stale"),
        AuditKind::Failed => ("failed", "Quota collection failed", redacted_code(code)),
    };
    db(connection.execute(
        "INSERT INTO audit_events(timestamp,account_id,provider,event_kind,code,summary) VALUES (?1,?2,?3,?4,?5,?6)",
        params![timestamp.to_rfc3339(), account.id, account.provider, kind, code, summary],
    ))?;
    db(connection.execute(
        "DELETE FROM audit_events WHERE id <= (SELECT id FROM audit_events ORDER BY id DESC LIMIT 1 OFFSET 200)",
        [],
    ))?;
    Ok(())
}

fn redacted_code(code: Option<&str>) -> &'static str {
    const CODES: &[&str] = &[
        "adapter_error",
        "auth_required",
        "balance_required",
        "credential_missing",
        "credential_unavailable",
        "duplicate_profile",
        "entitlement_required",
        "file_unavailable",
        "forbidden",
        "harness_error",
        "harness_stale",
        "http_429",
        "http_error",
        "invalid_profile",
        "invalid_response",
        "invalid_url",
        "network_error",
        "opendesign_control_required",
        "process_failed",
        "process_unavailable",
        "response_too_large",
        "rpc_error",
        "timeout",
        "unsupported",
    ];
    CODES
        .iter()
        .copied()
        .find(|known| Some(*known) == code)
        .unwrap_or("adapter_error")
}

fn encode(value: &impl Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|_| "invalid quota database JSON".into())
}

fn decode<T: DeserializeOwned>(value: &str) -> Result<T> {
    serde_json::from_str(value).map_err(|_| "invalid quota database JSON".into())
}

fn read_json_rows<T: DeserializeOwned>(query: &mut rusqlite::Statement<'_>) -> Result<Vec<T>> {
    let rows = db(query.query_map([], |row| row.get::<_, String>(0)))?;
    rows.map(|row| decode(&db(row)?)).collect()
}

pub(crate) fn table_exists(connection: &Connection, table: &str) -> Result<bool> {
    let exists: Option<i64> = db(connection
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1",
            [table],
            |row| row.get(0),
        )
        .optional())?;
    Ok(exists.is_some())
}

fn db<T>(result: rusqlite::Result<T>) -> Result<T> {
    result.map_err(|error| match error.sqlite_error_code() {
        Some(code) => format!("quota database error ({code:?})"),
        None => "quota database operation failed".into(),
    })
}

fn io_error(action: &str, error: std::io::Error) -> String {
    format!("{action}: {}", error.kind())
}

#[cfg(test)]
mod macos_profile_tests {
    use super::{macos_profile_dir, PROFILE_DIR_NAME};
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_home() -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "quota-storage-macos-home-{}-{unique}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn macos_profile_prefers_application_support_on_fresh_home() {
        let home = temp_home();
        let resolved = macos_profile_dir(&home);
        assert_eq!(
            resolved,
            home.join("Library")
                .join("Application Support")
                .join(PROFILE_DIR_NAME)
        );
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn macos_profile_ignores_legacy_dir_without_quota_db() {
        let home = temp_home();
        let legacy = home.join(".local").join("share").join(PROFILE_DIR_NAME);
        fs::create_dir_all(&legacy).unwrap();
        let resolved = macos_profile_dir(&home);
        assert_eq!(
            resolved,
            home.join("Library")
                .join("Application Support")
                .join(PROFILE_DIR_NAME)
        );
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn macos_profile_falls_back_to_legacy_when_quota_db_exists() {
        let home = temp_home();
        let legacy = home.join(".local").join("share").join(PROFILE_DIR_NAME);
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join("quota.db"), b"legacy").unwrap();
        let resolved = macos_profile_dir(&home);
        assert_eq!(resolved, legacy);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn macos_profile_prefers_application_support_when_both_have_quota_db() {
        let home = temp_home();
        let preferred = home
            .join("Library")
            .join("Application Support")
            .join(PROFILE_DIR_NAME);
        let legacy = home.join(".local").join("share").join(PROFILE_DIR_NAME);
        fs::create_dir_all(&preferred).unwrap();
        fs::create_dir_all(&legacy).unwrap();
        fs::write(preferred.join("quota.db"), b"new").unwrap();
        fs::write(legacy.join("quota.db"), b"legacy").unwrap();
        let resolved = macos_profile_dir(&home);
        assert_eq!(resolved, preferred);
        let _ = fs::remove_dir_all(&home);
    }
}
