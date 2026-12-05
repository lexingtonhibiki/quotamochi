use chrono::{DateTime, Utc};
use quota_core::{
    config::AccountConfig, state_machine::FetchOutcome, Limit, Meter, MeterKind, Reset, Unit,
};
use serde::{de::DeserializeOwned, Deserialize};

use crate::{
    credentials::{self, SecretString},
    http, Fault,
};

const BASE_URL: &str = "https://api.commandcode.ai";

#[derive(Deserialize)]
struct Identity {
    org: Option<Organization>,
}

#[derive(Deserialize)]
struct Organization {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Billing {
    window_limits: Option<Windows>,
    credits: Credits,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Windows {
    five_hour: Option<Window>,
    weekly: Option<Window>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    used: f64,
    cap: f64,
    reset_at: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Credits {
    monthly_credits: Option<f64>,
    purchased_credits: Option<f64>,
    free_credits: Option<f64>,
}

pub async fn fetch(config: &AccountConfig) -> FetchOutcome {
    match credentials::resolve(config) {
        Ok(key) => crate::fetch_api_with_key(config, &key).await,
        Err(code) => Fault::Auth(code).outcome(Utc::now()),
    }
}

pub(crate) async fn read(config: &AccountConfig, key: &SecretString) -> Result<Vec<Meter>, Fault> {
    // These read-only routes are used by the official CLI's /usage view.
    let base = config.base_url.as_deref().unwrap_or(BASE_URL);
    let mut whoami = http::endpoint(base, "alpha/whoami")?;
    whoami.query_pairs_mut().append_pair("limits", "1");
    let identity: Identity = request(whoami, key).await?;
    let mut billing = http::endpoint(base, "alpha/billing/credits")?;
    if let Some(org) = identity.org.filter(|org| !org.id.is_empty()) {
        billing.query_pairs_mut().append_pair("orgId", &org.id);
    }
    meters(request(billing, key).await?)
}

async fn request<T: DeserializeOwned>(url: reqwest::Url, key: &SecretString) -> Result<T, Fault> {
    let response = http::client()?
        .get(url)
        .header(reqwest::header::USER_AGENT, "cli")
        .bearer_auth(key.expose().trim())
        .send()
        .await
        .map_err(http::transport_error)?;
    http::check_status(&response, "entitlement_required")?;
    serde_json::from_slice(&http::body(response).await?)
        .map_err(|_| Fault::Adapter("invalid_response"))
}

fn meters(billing: Billing) -> Result<Vec<Meter>, Fault> {
    let mut meters = Vec::new();
    if let Some(windows) = billing.window_limits {
        for (id, kind, window) in [
            ("5h", MeterKind::Rolling, windows.five_hour),
            ("1w", MeterKind::Periodic, windows.weekly),
        ] {
            let Some(window) = window else { continue };
            if window.used < 0.0 || window.cap < 0.0 {
                return Err(Fault::Adapter("invalid_response"));
            }
            if window.cap == 0.0 {
                continue;
            }
            let reset = window
                .reset_at
                .filter(|&time| time > 0)
                .and_then(DateTime::from_timestamp_millis)
                .map_or(Reset::Unknown, |at| Reset::At { at });
            meters.push(Meter {
                id: id.into(),
                label: id.into(),
                kind,
                limit: Limit::Ratio {
                    remaining_percent: (1.0 - window.used / window.cap).clamp(0.0, 1.0) * 100.0,
                },
                reset,
            });
        }
    }
    for (id, label, amount) in [
        (
            "included-credits",
            "Included",
            billing.credits.monthly_credits,
        ),
        (
            "purchased-credits",
            "On-demand",
            billing.credits.purchased_credits,
        ),
        ("free-credits", "Free", billing.credits.free_credits),
    ] {
        let Some(amount) = amount else { continue };
        let formatted = format!("{amount:.8}");
        let remaining = formatted.trim_end_matches('0').trim_end_matches('.');
        if !quota_core::valid_decimal(remaining) {
            return Err(Fault::Adapter("invalid_response"));
        }
        meters.push(Meter {
            id: id.into(),
            label: label.into(),
            kind: MeterKind::Balance,
            limit: Limit::Balance {
                unit: Unit::Credit,
                remaining: remaining.into(),
            },
            reset: Reset::None,
        });
    }
    if meters.is_empty() {
        return Err(Fault::Adapter("invalid_response"));
    }
    Ok(meters)
}
