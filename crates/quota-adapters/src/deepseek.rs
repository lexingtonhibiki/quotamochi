use chrono::Utc;
use quota_core::{
    config::AccountConfig, state_machine::FetchOutcome, valid_decimal, Limit, Meter, MeterKind,
    Reset, Unit,
};
use serde::Deserialize;

use crate::{credentials, http, Fault};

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
    match credentials::resolve(config) {
        Ok(key) => crate::fetch_api_with_key(config, &key).await,
        Err(code) => Fault::Auth(code).outcome(Utc::now()),
    }
}

pub(crate) async fn read(
    config: &AccountConfig,
    secret: &credentials::SecretString,
) -> Result<Vec<Meter>, Fault> {
    let base = config.base_url.as_deref().unwrap_or("https://api.deepseek.com");
    let base = match base.trim_end_matches('/') {
        "https://api.deepseek.com/v1" => "https://api.deepseek.com",
        _ => base,
    };
    let url = http::endpoint(base, "user/balance")?;
    let response = http::client()?
        .get(url)
        .bearer_auth(secret.expose().trim())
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
