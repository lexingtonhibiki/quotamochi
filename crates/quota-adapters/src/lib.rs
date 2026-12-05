use std::{path::Path, process::Stdio, time::Duration};

use chrono::{DateTime, TimeDelta, Utc};
use quota_core::{
    config::AccountConfig, state_machine::FetchOutcome, Meter, QuotaSnapshot, Source, Status,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
};

pub mod antigravity;
pub mod codex;
pub mod command_code;
pub mod credentials;
pub mod deepseek;
pub mod display;
pub mod harness;
pub mod local;
pub mod opencode_go;
pub mod opendesign;
pub mod scheduler;

mod http;
pub mod releases;

pub const RESPONSE_LIMIT: usize = 256 * 1024;
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(10);

pub async fn fetch_account(
    config: &AccountConfig,
    accounts: &[AccountConfig],
    codex_bin: Option<&Path>,
) -> FetchOutcome {
    if let Some(harness) = &config.harness {
        return harness::fetch(config, harness).await;
    }
    match config.account.provider.as_str() {
        "opencode-go" => opencode_go::fetch(config).await,
        "deepseek" => deepseek::fetch(config).await,
        "command-code" => command_code::fetch(config).await,
        "codex" => codex::fetch(config, accounts, codex_bin).await,
        "opendesign" => opendesign::fetch(config).await,
        antigravity::PROVIDER => antigravity::fetch(config).await,
        _ => FetchOutcome::AdapterError {
            code: "unsupported".into(),
            attempted_at: Utc::now(),
            preserve_history: false,
        },
    }
}

/// Probe an unsaved API key without putting it into the system credential store.
pub async fn probe_account(
    config: &AccountConfig,
    accounts: &[AccountConfig],
    key: Option<&credentials::SecretString>,
) -> FetchOutcome {
    if let Some(key) = key.filter(|_| config.harness.is_none()) {
        return fetch_api_with_key(config, key).await;
    }
    fetch_account(config, accounts, None).await
}

async fn fetch_api_with_key(config: &AccountConfig, key: &credentials::SecretString) -> FetchOutcome {
    let attempted_at = Utc::now();
    let result = match config.account.provider.as_str() {
        "opencode-go" => opencode_go::read(config, key).await,
        "deepseek" => deepseek::read(config, key).await,
        "opendesign" => opendesign::read(key).await,
        "command-code" => command_code::read(config, key).await,
        _ => Err(Fault::Auth("credential_unavailable")),
    };
    sample(config, Source::Live, attempted_at, result)
}

#[derive(Clone, Copy, Debug)]
enum Fault {
    Transient(&'static str),
    Adapter(&'static str),
    Auth(&'static str),
    RateLimited(Option<DateTime<Utc>>),
}

impl Fault {
    fn outcome(self, attempted_at: DateTime<Utc>) -> FetchOutcome {
        match self {
            Self::Transient(code) => FetchOutcome::TransientError {
                code: code.into(),
                attempted_at,
            },
            Self::Adapter(code) => FetchOutcome::AdapterError {
                code: code.into(),
                attempted_at,
                preserve_history: true,
            },
            Self::Auth(code) => FetchOutcome::AuthExpired {
                code: code.into(),
                attempted_at,
            },
            Self::RateLimited(retry_at) => FetchOutcome::RateLimited {
                code: "http_429".into(),
                attempted_at,
                retry_at: retry_at.unwrap_or_else(|| Utc::now() + TimeDelta::seconds(30)),
            },
        }
    }
}

fn sample(
    config: &AccountConfig,
    source: Source,
    attempted_at: DateTime<Utc>,
    result: Result<Vec<Meter>, Fault>,
) -> FetchOutcome {
    match result {
        Ok(meters) => {
            let snapshot = QuotaSnapshot {
                schema_version: 1,
                revision: 1,
                account: config.account.clone(),
                source,
                status: Status::Healthy,
                observed_at: Some(Utc::now()),
                attempted_at: Some(attempted_at),
                retry_at: None,
                problem: None,
                meters,
                model_usage: Vec::new(),
            };
            match snapshot.validate() {
                Ok(()) => FetchOutcome::Success(snapshot),
                Err(_) => Fault::Adapter("invalid_response").outcome(attempted_at),
            }
        }
        Err(fault) => fault.outcome(attempted_at),
    }
}

async fn bounded_read(reader: impl AsyncRead + Unpin) -> Result<Vec<u8>, Fault> {
    let mut payload = Vec::new();
    reader
        .take(RESPONSE_LIMIT as u64 + 1)
        .read_to_end(&mut payload)
        .await
        .map_err(|_| Fault::Transient("network_error"))?;
    if payload.len() > RESPONSE_LIMIT {
        return Err(Fault::Adapter("response_too_large"));
    }
    Ok(payload)
}

fn isolated_command(executable: &Path) -> Command {
    let mut command = Command::new(executable);
    command
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for key in ["SystemRoot", "WINDIR", "TEMP", "TMP", "PATHEXT", "ComSpec"] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    #[cfg(windows)]
    command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    command
}

fn native_executable(path: &Path) -> Option<std::path::PathBuf> {
    let path = path.canonicalize().ok()?;
    #[cfg(windows)]
    if !path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("com"))
    {
        return None;
    }
    path.is_file().then_some(path)
}
