use std::{path::Path, time::Duration};

use chrono::{DateTime, Utc};
use quota_core::{
    config::{AccountConfig, HarnessConfig},
    credits::{
        aggregate_reader_ok_for, CreditPoolSnapshot, CreditReaderOk, ResolvedPoolSpec,
        CREDIT_POOL_SCHEMA_VERSION,
    },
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

const MAX_CREDIT_POOL_LOTS: usize = 256;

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

pub async fn fetch_credit_pool(
    spec: &ResolvedPoolSpec,
    harness: &HarnessConfig,
    now: DateTime<Utc>,
) -> Result<CreditPoolSnapshot, &'static str> {
    let bytes = load_harness_bytes(harness)
        .await
        .map_err(fault_to_pool_code)?;
    parse_credit_pool_payload(spec, &bytes, now)
}

fn fault_to_pool_code(fault: Fault) -> &'static str {
    match fault {
        Fault::Transient(code) | Fault::Adapter(code) | Fault::Auth(code) => code,
        Fault::RateLimited(_) => "http_429",
    }
}

fn parse_credit_pool_payload(
    spec: &ResolvedPoolSpec,
    bytes: &[u8],
    now: DateTime<Utc>,
) -> Result<CreditPoolSnapshot, &'static str> {
    let raw: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| "invalid_response")?;
    let obj = raw.as_object().ok_or("invalid_response")?;

    if obj.contains_key("schemaVersion") {
        let mut snapshot: CreditPoolSnapshot =
            serde_json::from_value(raw).map_err(|_| "invalid_response")?;
        if snapshot.schema_version != CREDIT_POOL_SCHEMA_VERSION
            || snapshot.pool_id != spec.pool_id
            || snapshot.provider != spec.provider
            || snapshot.unit != spec.unit
            || snapshot.scale != spec.scale
            || snapshot.lots.len() > MAX_CREDIT_POOL_LOTS
        {
            return Err("invalid_response");
        }
        snapshot.label = spec.label.clone();
        snapshot.short_label = spec.short_label.clone();
        snapshot.automatic = true;
        if snapshot.deduction_order.is_none() {
            snapshot.deduction_order = spec.deduction_order.clone();
        }
        snapshot.validate().map_err(|_| "invalid_response")?;
        return Ok(snapshot);
    }

    if !obj.contains_key("totalMinor")
        && !obj.contains_key("remainingMinor")
        && !obj.contains_key("lots")
    {
        return Err("invalid_response");
    }

    let reader_ok: CreditReaderOk =
        serde_json::from_value(raw).map_err(|_| "invalid_response")?;
    if reader_ok.lots.len() > MAX_CREDIT_POOL_LOTS {
        return Err("invalid_response");
    }
    aggregate_reader_ok_for(spec, &reader_ok, now).map_err(|_| "invalid_response")
}

pub(crate) async fn load_harness_bytes(harness: &HarnessConfig) -> Result<Vec<u8>, Fault> {
    match harness {
        HarnessConfig::Cli { executable, args } => read_cli(executable, args).await,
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
            http::body(response).await
        }
        HarnessConfig::File { path } => timeout(FETCH_TIMEOUT, read_file(path))
            .await
            .map_err(|_| Fault::Transient("timeout"))?,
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
    let bytes = load_harness_bytes(harness).await?;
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
    if !path.is_absolute() {
        return Err(Fault::Adapter("file_unavailable"));
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use quota_core::{
        credits::{CustomCreditPoolDefinition, LotExpiry},
        Unit,
    };
    use serde_json::json;

    fn sample_spec() -> ResolvedPoolSpec {
        let def = CustomCreditPoolDefinition {
            pool_id: "acme-credits".into(),
            provider: "acme".into(),
            label: "Acme Credits".into(),
            short_label: "AC".into(),
            unit: Unit::Credit,
            scale: 2,
            console_url: Some("https://acme.example.com/billing".into()),
            deduction_order: Some("Soonest expiry first".into()),
            harness: None,
            poll_seconds: 300,
            ttl_seconds: 1800,
        };
        ResolvedPoolSpec::from(&def)
    }

    #[tokio::test]
    async fn fetch_credit_pool_parses_full_and_lightweight_payloads_and_validates_contract() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pool.json");
        let spec = sample_spec();
        let now = DateTime::parse_from_rfc3339("2026-12-01T12:00:00Z")
            .unwrap()
            .to_utc();
        let harness = HarnessConfig::File { path: file.clone() };

        // 1. Lightweight CreditReaderOk payload.
        let lightweight = json!({
            "organization": "Acme Team",
            "lots": [
                {
                    "lotId": "lot-1",
                    "source": "grant",
                    "totalMinor": 10000,
                    "remainingMinor": 7500,
                    "receivedOn": "2026-11-01",
                    "expiresOn": "2026-12-31"
                }
            ]
        });
        std::fs::write(&file, serde_json::to_vec(&lightweight).unwrap()).unwrap();
        let snap = fetch_credit_pool(&spec, &harness, now).await.unwrap();
        assert_eq!(snap.pool_id, "acme-credits");
        assert_eq!(snap.provider, "acme");
        assert_eq!(snap.organization.as_deref(), Some("Acme Team"));
        assert_eq!(snap.total_minor, Some(10000));
        assert_eq!(snap.remaining_minor, Some(7500));
        assert!(snap.automatic);
        assert_eq!(snap.lots.len(), 1);
        assert_eq!(
            snap.lots[0].expiry,
            LotExpiry::Date {
                date: NaiveDate::from_ymd_opt(2026, 12, 31).unwrap(),
                tz_offset_minutes: None
            }
        );

        // 2. Full CreditPoolSnapshot v1 payload.
        std::fs::write(&file, serde_json::to_vec(&snap).unwrap()).unwrap();
        let full = fetch_credit_pool(&spec, &harness, now).await.unwrap();
        assert_eq!(full, snap);

        // 3. Rejects mismatched pool_id / unit / empty payload.
        let mut wrong_unit = serde_json::to_value(&snap).unwrap();
        wrong_unit["unit"] = json!("USD");
        std::fs::write(&file, serde_json::to_vec(&wrong_unit).unwrap()).unwrap();
        assert_eq!(
            fetch_credit_pool(&spec, &harness, now).await,
            Err("invalid_response")
        );

        std::fs::write(&file, b"{}").unwrap();
        assert_eq!(
            fetch_credit_pool(&spec, &harness, now).await,
            Err("invalid_response")
        );
    }

    #[tokio::test]
    async fn fetch_credit_pool_rejects_ssrf_http_url_and_relative_file() {
        let spec = sample_spec();
        let now = Utc::now();
        let ssrf = HarnessConfig::Http {
            url: "https://169.254.169.254/latest/meta-data/".into(),
            auth_header_env: None,
        };
        assert_eq!(
            fetch_credit_pool(&spec, &ssrf, now).await,
            Err("invalid_url")
        );

        let relative = HarnessConfig::File {
            path: std::path::PathBuf::from("relative-pool.json"),
        };
        assert_eq!(
            fetch_credit_pool(&spec, &relative, now).await,
            Err("file_unavailable")
        );
    }
}
