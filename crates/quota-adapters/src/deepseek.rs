use chrono::Utc;
use quota_core::{
    config::AccountConfig, state_machine::FetchOutcome, valid_decimal, Limit, Meter, MeterKind,
    Reset, Source, Unit,
};
use serde::Deserialize;

use crate::{credentials, http, sample, Fault};

#[derive(Deserialize)]
struct BalanceResponse {
    #[serde(rename = "is_available")]
    _is_available: bool,
    balance_infos: Vec<Balance>,
}

#[derive(Deserialize)]
struct Balance {
    currency: Currency,
    total_balance: String,
    granted_balance: String,
    topped_up_balance: String,
}

#[derive(Deserialize)]
enum Currency {
    #[serde(rename = "USD")]
    Usd,
    #[serde(rename = "CNY")]
    Cny,
}

pub async fn fetch(config: &AccountConfig) -> FetchOutcome {
    let attempted_at = Utc::now();
    sample(config, Source::Live, attempted_at, read(config).await)
}

async fn read(config: &AccountConfig) -> Result<Vec<Meter>, Fault> {
    let url = http::endpoint(
        config
            .base_url
            .as_deref()
            .unwrap_or("https://api.deepseek.com"),
        "user/balance",
    )?;
    let secret = credentials::resolve(config).map_err(Fault::Auth)?;
    let response = http::client()?
        .get(url)
        .bearer_auth(secret.expose())
        .send()
        .await
        .map_err(http::transport_error)?;
    http::check_status(&response, "forbidden")?;
    let payload = http::body(response).await?;
    let value: BalanceResponse =
        serde_json::from_slice(&payload).map_err(|_| Fault::Adapter("invalid_response"))?;
    value
        .balance_infos
        .into_iter()
        .map(|balance| {
            if ![
                &balance.total_balance,
                &balance.granted_balance,
                &balance.topped_up_balance,
            ]
            .into_iter()
            .all(|amount| valid_decimal(amount))
            {
                return Err(Fault::Adapter("invalid_response"));
            }
            let (id, label, unit) = match balance.currency {
                Currency::Usd => ("balance-usd", "USD", Unit::Usd),
                Currency::Cny => ("balance-cny", "CNY", Unit::Cny),
            };
            Ok(Meter {
                id: id.into(),
                label: label.into(),
                kind: MeterKind::Balance,
                limit: Limit::Balance {
                    unit,
                    remaining: balance.total_balance,
                },
                reset: Reset::None,
            })
        })
        .collect()
}
