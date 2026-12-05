use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use quota_core::{
    config::AccountConfig, state_machine::FetchOutcome, Limit, Meter, MeterKind, Reset,
    Unit,
};
use reqwest::{
    header::{ACCEPT, USER_AGENT},
    RequestBuilder,
};
use serde::{de::DeserializeOwned, Deserialize};

use crate::{
    credentials::{self, SecretString},
    http, Fault,
};

mod device;
pub use device::DeviceAuthorization;

const BASE_URL: &str = "https://amr-api.open-design.ai";

pub(crate) fn local_control_key() -> Result<SecretString, &'static str> {
    let home = std::env::var_os("AMR_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".amr")))
        .ok_or("credential_missing")?;
    read_control_key(&home.join("config.json"))
}

pub fn local_authorization_available() -> bool {
    local_control_key().is_ok()
}

fn read_control_key(path: &Path) -> Result<SecretString, &'static str> {
    #[derive(Deserialize)]
    struct Config {
        profiles: Profiles,
    }
    #[derive(Deserialize)]
    struct Profiles {
        prod: Option<Profile>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Profile {
        api_url: Option<String>,
        control_key: Option<String>,
    }

    let config: Config = credentials::read_login_json(path)?;
    let profile = config.profiles.prod.ok_or("credential_missing")?;
    if profile
        .api_url
        .is_some_and(|url| url.trim_end_matches('/') != BASE_URL)
    {
        return Err("credential_unavailable");
    }
    let secret = SecretString::new(profile.control_key.ok_or("credential_missing")?);
    validate_control_key(&secret)?;
    Ok(secret)
}

pub fn is_control_key(value: &str) -> bool {
    value.strip_prefix("vela_ctrl_").is_some_and(|suffix| {
        !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_graphic())
    })
}

fn validate_control_key(secret: &SecretString) -> Result<(), &'static str> {
    if is_control_key(secret.expose()) {
        Ok(())
    } else {
        Err("opendesign_control_required")
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Workspace {
    workspace_id: String,
    workspace_member_id: String,
    permissions: Permissions,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Permissions {
    can_view_usage: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Billing {
    schema_version: u32,
    workspace_id: String,
    workspace_member_id: String,
    coding_plan: Option<CodingPlan>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodingPlan {
    workspace_id: String,
    eligible: bool,
    windows: Vec<Window>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    duration_seconds: u64,
    remaining_credits: String,
    used_credits: String,
    limit_credits: String,
    resets_at: Option<DateTime<Utc>>,
}

pub async fn fetch(config: &AccountConfig) -> FetchOutcome {
    match credentials::resolve(config) {
        Ok(key) => crate::fetch_api_with_key(config, &key).await,
        Err(code) => Fault::Auth(code).outcome(Utc::now()),
    }
}

pub(crate) async fn read(secret: &SecretString) -> Result<Vec<Meter>, Fault> {
    validate_control_key(secret).map_err(Fault::Auth)?;
    let client = http::client()?;
    let get = |url| {
        client
            .get(url)
            .bearer_auth(secret.expose())
            .header(ACCEPT, "application/json")
            .header(
                USER_AGENT,
                concat!("QuotaMochi/", env!("CARGO_PKG_VERSION")),
            )
    };
    let workspace: Workspace =
        read_json(get(http::endpoint(BASE_URL, "api/v1/workspaces/current")?)).await?;
    if !workspace.permissions.can_view_usage {
        return Err(Fault::Adapter("entitlement_required"));
    }
    let id = workspace.workspace_id.as_str();
    if id.is_empty()
        || workspace.workspace_member_id.is_empty()
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(Fault::Adapter("invalid_response"));
    }
    let mut url = http::endpoint(BASE_URL, "api/v1/workspaces")?;
    url.path_segments_mut()
        .map_err(|_| Fault::Adapter("invalid_response"))?
        .extend([id, "billing", "preflight"]);
    let billing = read_json(get(url).header("x-vela-workspace-id", id)).await?;
    quota_meters(&workspace, billing)
}

async fn read_json<T: DeserializeOwned>(request: RequestBuilder) -> Result<T, Fault> {
    let response = request.send().await.map_err(http::transport_error)?;
    http::check_status(&response, "entitlement_required")?;
    let body = http::body(response).await?;
    serde_json::from_slice(&body).map_err(|_| Fault::Adapter("invalid_response"))
}

fn quota_meters(workspace: &Workspace, billing: Billing) -> Result<Vec<Meter>, Fault> {
    if billing.schema_version != 1
        || billing.workspace_id != workspace.workspace_id
        || billing.workspace_member_id != workspace.workspace_member_id
    {
        return Err(Fault::Adapter("invalid_response"));
    }
    let plan = billing
        .coding_plan
        .ok_or(Fault::Adapter("entitlement_required"))?;
    if plan.workspace_id != workspace.workspace_id {
        return Err(Fault::Adapter("invalid_response"));
    }
    if !plan.eligible {
        return Err(Fault::Adapter("entitlement_required"));
    }
    let mut meters = Vec::with_capacity(2);
    for (seconds, id, label, kind) in [
        (5 * 3600, "5h", "5h", MeterKind::Rolling),
        (7 * 86400, "1w", "7d", MeterKind::Periodic),
    ] {
        let mut windows = plan
            .windows
            .iter()
            .filter(|window| window.duration_seconds == seconds);
        let Some(window) = windows.next() else {
            continue;
        };
        if windows.next().is_some()
            || !window
                .limit_credits
                .parse::<u128>()
                .is_ok_and(|total| total > 0)
        {
            return Err(Fault::Adapter("invalid_response"));
        }
        meters.push(Meter {
            id: id.into(),
            label: label.into(),
            kind,
            limit: Limit::Amount {
                unit: Unit::Credit,
                remaining: window.remaining_credits.clone(),
                used: window.used_credits.clone(),
                total: window.limit_credits.clone(),
            },
            reset: window
                .resets_at
                .map_or(Reset::Unknown, |at| Reset::At { at }),
        });
    }
    if meters.is_empty() {
        return Err(Fault::Adapter("invalid_response"));
    }
    Ok(meters)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalizes_real_window_shapes_and_rejects_another_members_usage() {
        let workspace = Workspace {
            workspace_id: "workspace-test".into(),
            workspace_member_id: "member-test".into(),
            permissions: Permissions {
                can_view_usage: true,
            },
        };
        let mut billing = json!({
            "schemaVersion": 1, "workspaceId": "workspace-test", "workspaceMemberId": "member-test",
            "codingPlan": { "workspaceId": "workspace-test", "eligible": true, "windows": [
                { "durationSeconds": 18000, "remainingCredits": "27", "usedCredits": "3",
                  "limitCredits": "30", "resetsAt": null },
                { "durationSeconds": 604800, "remainingCredits": "130", "usedCredits": "20",
                  "limitCredits": "150", "resetsAt": "2026-12-03T00:00:00Z" }
            ] }
        });
        let meters =
            quota_meters(&workspace, serde_json::from_value(billing.clone()).unwrap()).unwrap();
        assert_eq!(
            meters
                .iter()
                .map(|meter| meter.id.as_str())
                .collect::<Vec<_>>(),
            ["5h", "1w"]
        );
        assert!(matches!(meters[0].reset, Reset::Unknown));
        assert!(matches!(meters[1].reset, Reset::At { .. }));
        assert!(matches!(&meters[0].limit, Limit::Amount { remaining, .. } if remaining == "27"));
        billing["workspaceMemberId"] = json!("another-member");
        assert!(matches!(
            quota_meters(&workspace, serde_json::from_value(billing).unwrap()),
            Err(Fault::Adapter("invalid_response"))
        ));
    }
}
