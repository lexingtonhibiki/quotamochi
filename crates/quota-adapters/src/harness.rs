use std::{path::Path, time::Duration};

use chrono::Utc;
use quota_core::{
    config::{AccountConfig, HarnessConfig},
    state_machine::FetchOutcome,
    QuotaSnapshot, Source, Status,
};
use reqwest::header::{HeaderValue, AUTHORIZATION};
use tokio::{
    fs::File,
    time::{sleep, timeout},
};

use crate::{
    bounded_read, credentials, http, isolated_command, native_executable, Fault, FETCH_TIMEOUT,
};

pub async fn fetch(account: &AccountConfig, harness: &HarnessConfig) -> FetchOutcome {
    let now = Utc::now();
    match load_snapshot(account, harness).await {
        Ok(snapshot) => match snapshot.status {
            Status::Healthy => FetchOutcome::Success(snapshot),
            Status::StaleCache => Fault::Transient("harness_stale").outcome(now),
            Status::RateLimited => Fault::RateLimited(snapshot.retry_at).outcome(now),
            Status::AuthExpired => Fault::Auth("auth_required").outcome(now),
            Status::AdapterError => Fault::Adapter("harness_error").outcome(now),
        },
        Err(fault) => fault.outcome(now),
    }
}

async fn load_snapshot(
    account: &AccountConfig,
    harness: &HarnessConfig,
) -> Result<QuotaSnapshot, Fault> {
    account
        .account
        .validate()
        .map_err(|_| Fault::Adapter("invalid_response"))?;
    let bytes = match harness {
        HarnessConfig::Cli { executable, args } => read_cli(executable, args).await?,
        HarnessConfig::Http {
            url,
            auth_header_env,
        } => {
            let mut request = http::client()?.get(http::url(url)?);
            if let Some(name) = auth_header_env {
                let secret = credentials::read_environment(name).map_err(Fault::Auth)?;
                let mut value = HeaderValue::from_str(secret.expose())
                    .map_err(|_| Fault::Adapter("credential_unavailable"))?;
                value.set_sensitive(true);
                request = request.header(AUTHORIZATION, value);
            }
            let response = request.send().await.map_err(http::transport_error)?;
            http::check_status(&response, "forbidden")?;
            http::body(response).await?
        }
        HarnessConfig::File { path } => timeout(FETCH_TIMEOUT, read_file(path))
            .await
            .map_err(|_| Fault::Transient("timeout"))??,
    };
    let mut snapshot: QuotaSnapshot =
        serde_json::from_slice(&bytes).map_err(|_| Fault::Adapter("invalid_response"))?;
    snapshot
        .validate()
        .map_err(|_| Fault::Adapter("invalid_response"))?;
    if (
        snapshot.account.id.as_str(),
        snapshot.account.provider.as_str(),
    ) != (
        account.account.id.as_str(),
        account.account.provider.as_str(),
    ) {
        return Err(Fault::Adapter("invalid_response"));
    }
    snapshot.account = account.account.clone();
    snapshot.source = Source::Harness;
    Ok(snapshot)
}

async fn read_cli(executable: &Path, args: &[String]) -> Result<Vec<u8>, Fault> {
    let executable = native_executable(executable).ok_or(Fault::Adapter("process_unavailable"))?;
    let mut child = isolated_command(&executable)
        .args(args)
        .spawn()
        .map_err(|_| Fault::Adapter("process_unavailable"))?;
    let reader = child.stdout.take().expect("piped stdout");
    let result = timeout(FETCH_TIMEOUT, async {
        let output = bounded_read(reader).await?;
        if child.wait().await.is_ok_and(|status| status.success()) {
            Ok(output)
        } else {
            Err(Fault::Transient("process_failed"))
        }
    })
    .await
    .unwrap_or(Err(Fault::Transient("timeout")));
    if result.is_err() {
        let _ = child.kill().await;
    }
    result
}

async fn read_file(path: &Path) -> Result<Vec<u8>, Fault> {
    for attempt in 0..3 {
        let file = match tokio::fs::metadata(path).await {
            Ok(metadata) if metadata.is_file() => File::open(path).await,
            Ok(_) => return Err(Fault::Adapter("file_unavailable")),
            Err(error) => Err(error),
        };
        match file {
            Ok(file) => return bounded_read(file).await,
            Err(_) if attempt < 2 => sleep(Duration::from_millis(25)).await,
            Err(_) => return Err(Fault::Transient("file_unavailable")),
        }
    }
    unreachable!()
}
