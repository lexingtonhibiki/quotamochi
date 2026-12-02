use std::{
    collections::BTreeMap,
    env,
    path::{Path, PathBuf},
    process::Stdio,
};

use chrono::{DateTime, Datelike, Utc};
use quota_core::{
    config::{AccountConfig, CredentialRef},
    state_machine::FetchOutcome,
    valid_decimal, valid_id, Limit, Meter, MeterKind, Reset, Source, Unit,
};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin},
    time::timeout,
};

use crate::{
    credentials::validate_profile_path, isolated_command, native_executable, sample, Fault,
    FETCH_TIMEOUT, RESPONSE_LIMIT,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RateLimits {
    rate_limits: Bucket,
    rate_limits_by_limit_id: Option<BTreeMap<String, Bucket>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Bucket {
    primary: Option<Window>,
    secondary: Option<Window>,
    credits: Option<Credits>,
}

#[derive(Deserialize)]
struct Credits {
    balance: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    used_percent: i32,
    window_duration_mins: Option<i64>,
    resets_at: Option<i64>,
}

pub async fn fetch(
    config: &AccountConfig,
    accounts: &[AccountConfig],
    override_bin: Option<&Path>,
) -> FetchOutcome {
    let attempted_at = Utc::now();
    let result = read(config, accounts, override_bin).await;
    sample(config, Source::Live, attempted_at, result)
}

pub fn local_login_available() -> bool {
    local_login_home().is_some() && locate_binary(None).is_some()
}

fn local_login_home() -> Option<PathBuf> {
    let home = std::env::home_dir()?.join(".codex").canonicalize().ok()?;
    home.join("auth.json").is_file().then_some(home)
}

async fn read(
    config: &AccountConfig,
    accounts: &[AccountConfig],
    override_bin: Option<&Path>,
) -> Result<Vec<Meter>, Fault> {
    let profile = match config.credential {
        CredentialRef::LocalCodex => local_login_home().ok_or(Fault::Auth("auth_required"))?,
        _ => validate_profile_path(config, accounts).map_err(Fault::Adapter)?,
    };
    let executable = locate_binary(override_bin.or(config.cli_path.as_deref()))
        .ok_or(Fault::Adapter("process_unavailable"))?;
    let mut child = isolated_command(&executable)
        .args(["app-server", "-c", r#"cli_auth_credentials_store="file""#])
        .env("CODEX_HOME", profile)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|_| Fault::Adapter("process_unavailable"))?;
    let result = timeout(FETCH_TIMEOUT, rate_limits(&mut child)).await;
    let _ = child.kill().await;
    let limits = result.map_err(|_| Fault::Transient("timeout"))??;
    normalize(limits)
}

pub fn locate_binary(override_bin: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = override_bin {
        return native_executable(path);
    }
    if let Some(path) = env::var_os("AI_QUOTA_CODEX_BIN") {
        return native_executable(Path::new(&path));
    }
    let name = if cfg!(windows) { "codex.exe" } else { "codex" };
    if let Some(paths) = env::var_os("PATH") {
        if let Some(binary) = env::split_paths(&paths)
            .filter(|dir| dir.is_absolute())
            .find_map(|directory| native_executable(&directory.join(name)))
        {
            return Some(binary);
        }
    }
    #[cfg(windows)]
    {
        installed_windows_codex()
    }
    #[cfg(not(windows))]
    None
}

#[cfg(windows)]
fn installed_windows_codex() -> Option<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr};
    use windows_sys::Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS},
        Storage::Packaging::Appx::{GetPackagePathByFullName, GetPackagesByPackageFamily},
    };

    let family: Vec<u16> = "OpenAI.Codex_2p2nqsd0c76g0\0".encode_utf16().collect();
    let mut count = 0;
    let mut length = 0;
    // Use the current user's package registration, which works from Explorer without listing WindowsApps.
    let status = unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            ptr::null_mut(),
            &mut length,
            ptr::null_mut(),
        )
    };
    if status != ERROR_INSUFFICIENT_BUFFER || count == 0 || length == 0 {
        return None;
    }
    let mut names = vec![ptr::null_mut(); count as usize];
    let mut buffer = vec![0; length as usize];
    let status = unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            names.as_mut_ptr(),
            &mut length,
            buffer.as_mut_ptr(),
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    names.truncate(count as usize);
    names
        .into_iter()
        .filter(|name| !name.is_null())
        .find_map(|name| {
            // The name pointers remain valid while the package-name buffer is in scope.
            let mut length = 0;
            let status = unsafe { GetPackagePathByFullName(name, &mut length, ptr::null_mut()) };
            if status != ERROR_INSUFFICIENT_BUFFER || length == 0 {
                return None;
            }
            let mut path = vec![0; length as usize];
            if unsafe { GetPackagePathByFullName(name, &mut length, path.as_mut_ptr()) }
                != ERROR_SUCCESS
            {
                return None;
            }
            let directory = OsString::from_wide(path.get(..length.checked_sub(1)? as usize)?);
            native_executable(&PathBuf::from(directory).join(r"app\resources\codex.exe"))
        })
}

async fn rate_limits(child: &mut Child) -> Result<RateLimits, Fault> {
    let mut input = child.stdin.take().expect("piped stdin");
    let output = child.stdout.take().expect("piped stdout");
    let mut output = BufReader::new(output).take(RESPONSE_LIMIT as u64 + 1);
    let mut line = Vec::new();

    send(
        &mut input,
        json!({
            "method": "initialize", "id": 1,
            "params": { "clientInfo": { "name": "ai-quota-dashboard", "version": "0.1.0" }}
        }),
    )
    .await?;
    reply(&mut output, &mut line, 1).await?;
    send(&mut input, json!({ "method": "initialized", "params": {} })).await?;
    send(
        &mut input,
        json!({ "method": "account/rateLimits/read", "id": 2 }),
    )
    .await?;
    let result = reply(&mut output, &mut line, 2).await?;
    serde_json::from_value(result).map_err(|_| Fault::Adapter("invalid_response"))
}

async fn send(input: &mut ChildStdin, value: Value) -> Result<(), Fault> {
    let mut bytes = serde_json::to_vec(&value).expect("checked RPC request");
    bytes.push(b'\n');
    input
        .write_all(&bytes)
        .await
        .map_err(|_| Fault::Transient("process_failed"))?;
    input
        .flush()
        .await
        .map_err(|_| Fault::Transient("process_failed"))
}

async fn reply(
    output: &mut tokio::io::Take<impl tokio::io::AsyncBufRead + Unpin>,
    line: &mut Vec<u8>,
    id: i64,
) -> Result<Value, Fault> {
    loop {
        line.clear();
        if output
            .read_until(b'\n', line)
            .await
            .map_err(|_| Fault::Transient("process_failed"))?
            == 0
        {
            return Err(Fault::Transient("process_failed"));
        }
        if output.limit() == 0 {
            return Err(Fault::Adapter("response_too_large"));
        }
        if !line.ends_with(b"\n") {
            return Err(Fault::Adapter("invalid_response"));
        }
        let mut message: Value =
            serde_json::from_slice(line).map_err(|_| Fault::Adapter("invalid_response"))?;
        if message["id"].as_i64() != Some(id) || message.get("method").is_some() {
            continue;
        }
        if let Some(error) = message.get("error") {
            return Err(match (error["code"].as_i64(), error["message"].as_str()) {
                (Some(401), _)
                | (
                    Some(-32600),
                    Some(
                        "codex account authentication required to read rate limits"
                        | "chatgpt authentication required to read rate limits",
                    ),
                ) => Fault::Auth("auth_required"),
                (Some(429), _) => Fault::RateLimited(None),
                _ => Fault::Adapter("rpc_error"),
            });
        }
        return message
            .as_object_mut()
            .and_then(|message| message.remove("result"))
            .ok_or(Fault::Adapter("invalid_response"));
    }
}

fn normalize(limits: RateLimits) -> Result<Vec<Meter>, Fault> {
    let buckets: Vec<(String, Bucket)> = match limits.rate_limits_by_limit_id {
        Some(buckets) if !buckets.is_empty() => {
            let mut buckets: Vec<_> = buckets.into_iter().collect();
            buckets.sort_by_key(|(key, _)| key != "codex");
            buckets
        }
        _ => vec![("codex".into(), limits.rate_limits)],
    };
    let mut meters = Vec::new();
    for (key, bucket) in buckets {
        let prefix = if key == "codex" {
            String::new()
        } else if key.len() <= 48 && valid_id(&key) && !key.starts_with("bucket-") {
            key
        } else {
            // Keep a stable ID for v2 bucket keys that cannot fit into a v1 meter ID.
            let hash = key.bytes().fold(0xcbf29ce484222325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            });
            format!("bucket-{hash:016x}")
        };
        let id_for = |id: &str| {
            if prefix.is_empty() {
                id.into()
            } else {
                format!("{}-{id}", &prefix[..prefix.len().min(63 - id.len())])
            }
        };
        let label_for = |label: &str| {
            if prefix.is_empty() {
                label.into()
            } else {
                format!("{} {label}", &prefix[..prefix.len().min(23 - label.len())])
            }
        };
        let mut primary_id = None;
        for (index, window) in [bucket.primary, bucket.secondary].into_iter().enumerate() {
            let Some(window) = window else {
                continue;
            };
            let (label, kind) = match window.window_duration_mins {
                Some(300) => ("5h".to_owned(), MeterKind::Rolling),
                Some(10080) => ("1w".to_owned(), MeterKind::Periodic),
                Some(minutes) if minutes > 0 => (format!("{minutes}m"), MeterKind::Periodic),
                _ if index == 0 => ("primary".into(), MeterKind::Rolling),
                _ => ("secondary".into(), MeterKind::Periodic),
            };
            let mut id = id_for(&label);
            if primary_id.as_ref() == Some(&id) {
                id.truncate(54);
                id.push_str("-secondary");
            }
            if index == 0 {
                primary_id = Some(id.clone());
            }
            meters.push(Meter {
                id,
                label: label_for(&label),
                kind,
                limit: Limit::Ratio {
                    remaining_percent: (100.0 - f64::from(window.used_percent)).clamp(0.0, 100.0),
                },
                reset: window
                    .resets_at
                    .and_then(|at| DateTime::from_timestamp(at, 0))
                    .filter(|at| (0..=9999).contains(&at.year()))
                    .map_or(Reset::Unknown, |at| Reset::At { at }),
            });
        }
        if let Some(remaining) = bucket
            .credits
            .and_then(|credits| credits.balance)
            .filter(|value| valid_decimal(value))
        {
            meters.push(Meter {
                id: id_for("credits"),
                label: label_for("Credits"),
                kind: MeterKind::Balance,
                limit: Limit::Balance {
                    unit: Unit::Credit,
                    remaining,
                },
                reset: Reset::None,
            });
        }
        if meters.len() > 32 {
            return Err(Fault::Adapter("invalid_response"));
        }
    }
    Ok(meters)
}
