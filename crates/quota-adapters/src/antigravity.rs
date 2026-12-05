use std::{
    env,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use chrono::{DateTime, Utc};
use quota_core::{
    config::AccountConfig, display::WindowKey, state_machine::FetchOutcome, valid_decimal,
    valid_id, Limit, Meter, MeterKind, Reset, Source, Unit,
};
use serde::Deserialize;
use serde_json::Value;
use tokio::time::timeout;

use crate::{bounded_read, isolated_command, native_executable, sample, Fault};

pub const PROVIDER: &str = "antigravity";
pub const LOCAL_ACCOUNT_ID: &str = "antigravity-local";
const USAGE_ARGS: [&str; 2] = ["usage", "--json"];

pub(crate) struct DisplayGroupSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub short_label: &'static str,
    pub windows: &'static [(WindowKey, &'static str)],
}

pub(crate) const DISPLAY_GROUPS: &[DisplayGroupSpec] = &[
    DisplayGroupSpec {
        id: "gemini",
        label: "Agy-Gemini",
        short_label: "Agy-G",
        windows: &[
            (WindowKey::FiveHours, "gemini-5h"),
            (WindowKey::Week, "gemini-weekly"),
        ],
    },
    DisplayGroupSpec {
        id: "others",
        label: "Agy-Others",
        short_label: "Agy-O",
        windows: &[
            (WindowKey::FiveHours, "3p-5h"),
            (WindowKey::Week, "3p-weekly"),
        ],
    },
];

#[derive(Deserialize)]
struct Report {
    status: String,
    num_turns: u64,
    usage: Usage,
    command: Option<UsageCommand>,
}

#[derive(Deserialize)]
struct Usage {
    total_tokens: u64,
}

#[derive(Deserialize)]
struct UsageCommand {
    name: String,
    data: UsageData,
}

#[derive(Deserialize)]
struct UsageData {
    groups: Vec<Group>,
}

#[derive(Deserialize)]
struct Group {
    buckets: Vec<Bucket>,
}

#[derive(Deserialize)]
struct Bucket {
    id: String,
    window: Option<String>,
    remaining_fraction: Option<f64>,
    remaining_amount: Option<Value>,
    reset_time: Option<DateTime<Utc>>,
    #[serde(default)]
    disabled: bool,
}

pub fn locate_binary(override_bin: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = override_bin {
        return native_executable(path);
    }
    let path = env::var_os("PATH").unwrap_or_default();
    let name = if cfg!(windows) { "agy.exe" } else { "agy" };
    let local =
        env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("agy/bin").join(name));
    let home = env::home_dir().into_iter().flat_map(|dir| {
        [
            dir.join(".gemini/bin").join(name),
            dir.join(".local/bin").join(name),
        ]
    });
    local
        .into_iter()
        .chain(home)
        .chain(
            env::split_paths(&path)
                .filter(|dir| dir.is_absolute())
                .map(|dir| dir.join(name)),
        )
        .find_map(|file| native_executable(&file))
}

pub async fn fetch(config: &AccountConfig) -> FetchOutcome {
    let attempted_at = Utc::now();
    sample(
        config,
        Source::Live,
        attempted_at,
        read_usage(config.cli_path.as_deref()).await,
    )
}

async fn read_usage(override_bin: Option<&Path>) -> Result<Vec<Meter>, Fault> {
    let executable =
        locate_binary(override_bin).ok_or(Fault::Adapter("antigravity_cli_missing"))?;
    let mut command = isolated_command(&executable);
    // AGY uses the current Windows user's own login. The child needs only the profile
    // directories, not the dashboard's provider API keys and other environment values.
    for key in [
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "HOME",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
    ] {
        if let Some(value) = env::var_os(key) {
            command.env(key, value);
        }
    }
    // `agy usage --json` is the dedicated read-only command. Do not fall back to
    // sending `/usage` as a model prompt: older or unsupported CLIs must fail closed.
    let mut child = command
        .args(USAGE_ARGS)
        .current_dir(env::temp_dir())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| Fault::Adapter("antigravity_cli_missing"))?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let (output, diagnostics, status) = timeout(Duration::from_secs(18), async {
        tokio::try_join!(bounded_read(stdout), bounded_read(stderr), async {
            child
                .wait()
                .await
                .map_err(|_| Fault::Transient("antigravity_process_failed"))
        })
    })
    .await
    .map_err(|_| Fault::Transient("antigravity_timeout"))??;
    let result = if status.success() {
        normalize(&output)
    } else {
        Err(Fault::Transient("antigravity_process_failed"))
    };
    if result.is_err() {
        let needs_login = [output.as_slice(), diagnostics.as_slice()]
            .iter()
            .any(|bytes| {
                let message = String::from_utf8_lossy(bytes).to_ascii_lowercase();
                [
                    "sign in",
                    "not logged in",
                    "not authenticated",
                    "authentication required",
                    "please log in",
                    "please login",
                    "run agy interactively",
                ]
                .iter()
                .any(|phrase| message.contains(phrase))
            });
        if needs_login {
            return Err(Fault::Auth("antigravity_login_required"));
        }
    }
    result
}

fn normalize(bytes: &[u8]) -> Result<Vec<Meter>, Fault> {
    let report: Report = serde_json::from_slice(bytes)
        .map_err(|_| Fault::Adapter("antigravity_usage_unavailable"))?;
    if report.status != "SUCCESS" || report.num_turns != 0 || report.usage.total_tokens != 0 {
        return Err(Fault::Adapter("antigravity_usage_unavailable"));
    }
    let command = report
        .command
        .filter(|run| run.name == "usage")
        .ok_or(Fault::Adapter("antigravity_usage_unavailable"))?;
    let mut meters = Vec::new();
    for bucket in command
        .data
        .groups
        .into_iter()
        .flat_map(|group| group.buckets)
    {
        let id = bucket.id;
        if bucket.disabled || !valid_id(&id) || meters.iter().any(|m: &Meter| m.id == id) {
            continue;
        }
        let label = match id.as_str() {
            "gemini-5h" => "Gemini 5h".to_owned(),
            "gemini-weekly" => "Gemini 1w".to_owned(),
            "3p-5h" => "Claude/GPT 5h".to_owned(),
            "3p-weekly" => "Claude/GPT 1w".to_owned(),
            "ai-credits" => "AI Credits".to_owned(),
            other => other.chars().take(24).collect(),
        };
        let (kind, limit, reset) = if let Some(fraction) = bucket
            .remaining_fraction
            .filter(|fraction| (0.0..=1.0).contains(fraction))
        {
            (
                if bucket.window.as_deref() == Some("5h") {
                    MeterKind::Rolling
                } else {
                    MeterKind::Periodic
                },
                Limit::Ratio {
                    remaining_percent: (fraction * 10_000.0).round() / 100.0,
                },
                bucket
                    .reset_time
                    .map_or(Reset::Unknown, |at| Reset::At { at }),
            )
        } else if let Some(amount) = bucket.remaining_amount {
            let remaining = amount
                .as_str()
                .map_or_else(|| amount.to_string(), str::to_owned);
            if !valid_decimal(&remaining) {
                continue;
            }
            (
                MeterKind::Balance,
                Limit::Balance {
                    remaining,
                    unit: Unit::Credit,
                },
                Reset::None,
            )
        } else {
            continue;
        };
        meters.push(Meter {
            id,
            label,
            kind,
            limit,
            reset,
        });
        if meters.len() == 32 {
            break;
        }
    }
    if meters.is_empty() {
        return Err(Fault::Adapter("antigravity_no_quota"));
    }
    Ok(meters)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn uses_structured_quota_only_and_keeps_independent_resets() {
        let mut report = json!({
            "status":"SUCCESS","num_turns":0,"usage":{"total_tokens":0},
            "response":"this text is not an input to the quota parser",
            "command":{"name":"usage","data":{"groups":[
                {"buckets":[{"id":"gemini-5h","window":"5h","remaining_fraction":0.9378,
                    "reset_time":"2026-12-02T02:30:00Z"}]},
                {"buckets":[{"id":"3p-weekly","window":"weekly","remaining_fraction":0.0,
                    "reset_time":"2026-12-06T10:00:00Z"},
                    {"id":"disabled","disabled":true,"remaining_fraction":1.0}]}
            ]}}
        });
        let meters = normalize(&serde_json::to_vec(&report).unwrap()).unwrap();
        assert_eq!(meters.len(), 2);
        assert_eq!(meters[0].id, "gemini-5h");
        assert!(
            matches!(meters[0].limit, Limit::Ratio { remaining_percent } if remaining_percent == 93.78)
        );
        assert!(
            matches!(meters[1].limit, Limit::Ratio { remaining_percent } if remaining_percent == 0.0)
        );
        assert!(
            matches!(meters[1].reset, Reset::At { at } if at.to_rfc3339() == "2026-12-06T10:00:00+00:00")
        );
        report["num_turns"] = json!(1);
        assert!(normalize(&serde_json::to_vec(&report).unwrap()).is_err());
    }
}
