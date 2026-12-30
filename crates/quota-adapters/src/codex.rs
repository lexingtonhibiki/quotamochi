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
    #[serde(default)]
    #[allow(dead_code)]
    plan_type: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Bucket {
    primary: Option<Window>,
    secondary: Option<Window>,
    credits: Option<Credits>,
    #[serde(default)]
    #[allow(dead_code)]
    plan_type: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Credits {
    balance: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    has_credits: Option<bool>,
    #[serde(default)]
    unlimited: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    used_percent: f64,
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
        locate_windows_codex_binary()
    }
    #[cfg(not(windows))]
    None
}

#[cfg(windows)]
fn locate_windows_codex_binary() -> Option<PathBuf> {
    let local_app_data = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let app_data = env::var_os("APPDATA").map(PathBuf::from);
    let home_dir = env::home_dir();
    let path_dirs: Vec<PathBuf> = env::var_os("PATH")
        .map(|paths| {
            env::split_paths(&paths)
                .filter(|dir| dir.is_absolute())
                .collect()
        })
        .unwrap_or_default();

    // 1. Official standalone / PowerShell installer.
    if let Some(dir) = local_app_data.as_deref() {
        for candidate in official_windows_installer_paths(dir) {
            if let Some(exe) = native_executable(&candidate) {
                return Some(exe);
            }
        }
    }
    // 2. Microsoft Store / MSIX Codex package.
    if let Some(exe) = installed_windows_codex() {
        return Some(exe);
    }
    // 3. npm global `@openai/codex` native binary & VS Code `openai.chatgpt-*` extension.
    discover_windows_fallback_codex(app_data.as_deref(), home_dir.as_deref(), &path_dirs)
}

#[cfg(any(windows, test))]
fn official_windows_installer_paths(local_app_data: &Path) -> [PathBuf; 2] {
    [
        local_app_data.join(r"Programs\OpenAI\Codex\bin\codex.exe"),
        local_app_data.join(r"Programs\OpenAI\Codex\codex.exe"),
    ]
}

#[cfg(any(windows, test))]
fn windows_arch_targets() -> &'static [(&'static str, &'static str, &'static str)] {
    #[cfg(target_arch = "aarch64")]
    {
        &[
            ("arm64", "aarch64-pc-windows-msvc", "windows-aarch64"),
            ("x64", "x86_64-pc-windows-msvc", "windows-x86_64"),
        ]
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        &[("x64", "x86_64-pc-windows-msvc", "windows-x86_64")]
    }
}

#[cfg(any(windows, test))]
fn npm_codex_candidates(node_modules: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    for &(arch, triple, _) in windows_arch_targets() {
        candidates.push(
            node_modules
                .join("@openai")
                .join(format!("codex-win32-{arch}"))
                .join("vendor")
                .join(triple)
                .join("codex")
                .join("codex.exe"),
        );
        candidates.push(
            node_modules
                .join("@openai")
                .join("codex")
                .join("node_modules")
                .join("@openai")
                .join(format!("codex-win32-{arch}"))
                .join("vendor")
                .join(triple)
                .join("codex")
                .join("codex.exe"),
        );
        candidates.push(
            node_modules
                .join("@openai")
                .join("codex")
                .join("vendor")
                .join(triple)
                .join("codex")
                .join("codex.exe"),
        );
    }
    candidates.push(
        node_modules
            .join("@openai")
            .join("codex")
            .join("bin")
            .join("codex.exe"),
    );
    candidates
}

#[cfg(any(windows, test))]
fn parse_extension_version_key(name: &str) -> (Vec<u64>, String) {
    let lower = name.to_ascii_lowercase();
    let suffix = lower.strip_prefix("openai.chatgpt-").unwrap_or(&lower);
    let numeric_part = suffix.split('-').next().unwrap_or("");
    let nums = numeric_part
        .split('.')
        .filter_map(|part| part.parse::<u64>().ok())
        .collect();
    (nums, lower)
}

#[cfg(any(windows, test))]
fn vscode_codex_candidates(extensions_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(extensions_dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if !name.to_ascii_lowercase().starts_with("openai.chatgpt-") {
                return None;
            }
            entry.file_type().ok()?.is_dir().then_some((name, entry.path()))
        })
        .collect();
    dirs.sort_by(|(a, _), (b, _)| {
        parse_extension_version_key(b).cmp(&parse_extension_version_key(a))
    });

    let mut candidates = Vec::new();
    for (_, ext_dir) in dirs {
        for &(arch, _, vs_arch) in windows_arch_targets() {
            candidates.push(ext_dir.join("bin").join(vs_arch).join("codex.exe"));
            candidates.push(
                ext_dir
                    .join("bin")
                    .join(format!("win32-{arch}"))
                    .join("codex.exe"),
            );
        }
        candidates.push(ext_dir.join("bin").join("codex.exe"));
    }
    candidates
}

#[cfg(any(windows, test))]
fn discover_windows_fallback_codex(
    app_data: Option<&Path>,
    home_dir: Option<&Path>,
    path_dirs: &[PathBuf],
) -> Option<PathBuf> {
    let mut node_module_roots = Vec::new();
    if let Some(dir) = app_data {
        node_module_roots.push(dir.join("npm").join("node_modules"));
    }
    for dir in path_dirs {
        let candidate_root = dir.join("node_modules");
        if !node_module_roots.contains(&candidate_root) {
            node_module_roots.push(candidate_root);
        }
    }
    for root in node_module_roots {
        for candidate in npm_codex_candidates(&root) {
            if let Some(exe) = native_executable(&candidate) {
                return Some(exe);
            }
        }
    }
    if let Some(home) = home_dir {
        for folder in [".vscode", ".vscode-insiders"] {
            let ext_dir = home.join(folder).join("extensions");
            for candidate in vscode_codex_candidates(&ext_dir) {
                if let Some(exe) = native_executable(&candidate) {
                    return Some(exe);
                }
            }
        }
    }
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
            if !window.used_percent.is_finite() {
                return Err(Fault::Adapter("invalid_response"));
            }
            let used_percent = window.used_percent.clamp(0.0, 100.0);
            let remaining_percent =
                ((100.0 - used_percent) * 1_000_000.0).round() / 1_000_000.0;
            let (label, kind) = match window.window_duration_mins {
                Some(300) => ("5h".to_owned(), MeterKind::Rolling),
                Some(10080) => ("1w".to_owned(), MeterKind::Periodic),
                Some(40320..=44640) => ("1m".to_owned(), MeterKind::Periodic),
                Some(minutes) if minutes > 0 => {
                    (format_window_minutes(minutes), MeterKind::Periodic)
                }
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
                limit: Limit::Ratio { remaining_percent },
                reset: window
                    .resets_at
                    .and_then(|at| DateTime::from_timestamp(at, 0))
                    .filter(|at| (0..=9999).contains(&at.year()))
                    .map_or(Reset::Unknown, |at| Reset::At { at }),
            });
        }
        if let Some(remaining) = bucket
            .credits
            .filter(|credits| !credits.unlimited.unwrap_or(false))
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

fn format_window_minutes(minutes: i64) -> String {
    if minutes >= 1440 && minutes % 1440 == 0 {
        format!("{}d", minutes / 1440)
    } else if minutes >= 60 && minutes % 60 == 0 {
        format!("{}h", minutes / 60)
    } else {
        format!("{minutes}m")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn normalize_maps_monthly_windows_to_1m_and_formats_other_durations_cleanly() {
        for monthly_mins in [40320_i64, 41760, 43200, 44640] {
            let payload: RateLimits = serde_json::from_value(json!({
                "rateLimits": {
                    "primary": {"usedPercent": 20, "windowDurationMins": 300},
                    "secondary": {"usedPercent": 35, "windowDurationMins": monthly_mins}
                }
            }))
            .unwrap();
            let meters = normalize(payload).unwrap();
            assert_eq!(meters.len(), 2);
            assert_eq!(meters[0].id, "5h");
            assert_eq!(meters[0].kind, MeterKind::Rolling);
            assert_eq!(meters[1].id, "1m", "minutes={monthly_mins}");
            assert_eq!(meters[1].label, "1m", "minutes={monthly_mins}");
            assert_eq!(meters[1].kind, MeterKind::Periodic);
            assert!(matches!(
                meters[1].limit,
                Limit::Ratio { remaining_percent } if remaining_percent == 65.0
            ));
        }

        // Daily, hourly, and sub-hour/non-whole-hour durations format cleanly.
        let payload: RateLimits = serde_json::from_value(json!({
            "rateLimits": {
                "primary": {"usedPercent": 10, "windowDurationMins": 1440},
                "secondary": {"usedPercent": 25, "windowDurationMins": 120}
            }
        }))
        .unwrap();
        let meters = normalize(payload).unwrap();
        assert_eq!(meters[0].id, "1d");
        assert_eq!(meters[0].label, "1d");
        assert_eq!(meters[0].kind, MeterKind::Periodic);
        assert_eq!(meters[1].id, "2h");
        assert_eq!(meters[1].label, "2h");
        assert_eq!(meters[1].kind, MeterKind::Periodic);

        assert_eq!(format_window_minutes(2880), "2d");
        assert_eq!(format_window_minutes(60), "1h");
        assert_eq!(format_window_minutes(45), "45m");
        assert_eq!(format_window_minutes(90), "90m");
    }

    #[test]
    fn normalize_supports_float_used_percent_clamps_and_rejects_non_finite() {
        let payload: RateLimits = serde_json::from_value(json!({
            "planType": "plus",
            "accountEmail": "hidden@example.test",
            "rateLimits": {
                "planType": "plus",
                "primary": {"usedPercent": 23.4, "windowDurationMins": 300},
                "secondary": {"usedPercent": 115.5, "windowDurationMins": 10080},
                "credits": {"hasCredits": true, "unlimited": true, "balance": "0"}
            }
        }))
        .unwrap();
        let meters = normalize(payload).unwrap();
        assert_eq!(meters.len(), 2, "unlimited credits should not emit misleading 0 balance");
        assert!(matches!(
            meters[0].limit,
            Limit::Ratio { remaining_percent } if (remaining_percent - 76.6).abs() < 1e-6
        ));
        assert!(matches!(
            meters[1].limit,
            Limit::Ratio { remaining_percent } if remaining_percent == 0.0
        ));
        let serialized = serde_json::to_string(&meters).unwrap();
        assert!(!serialized.contains("hidden@example.test"));
        assert!(!serialized.contains("plus"));

        // Negative usedPercent clamps to 100% remaining.
        let negative: RateLimits = serde_json::from_value(json!({
            "rateLimits": {
                "primary": {"usedPercent": -4.5, "windowDurationMins": 300}
            }
        }))
        .unwrap();
        let neg_meters = normalize(negative).unwrap();
        assert!(matches!(
            neg_meters[0].limit,
            Limit::Ratio { remaining_percent } if remaining_percent == 100.0
        ));

        // Non-finite values are rejected cleanly.
        let nan_limits = RateLimits {
            rate_limits: Bucket {
                primary: Some(Window {
                    used_percent: f64::NAN,
                    window_duration_mins: Some(300),
                    resets_at: None,
                }),
                secondary: None,
                credits: None,
                plan_type: None,
            },
            rate_limits_by_limit_id: None,
            plan_type: None,
        };
        assert!(matches!(
            normalize(nan_limits),
            Err(Fault::Adapter("invalid_response"))
        ));
    }

    #[test]
    fn windows_codex_discovery_finds_installer_npm_and_newest_vscode_extension() {
        let dir = tempfile::tempdir().unwrap();

        // 1. Official installer location.
        let local_app_data = dir.path().join("LocalAppData");
        let installer_exe = local_app_data.join(r"Programs\OpenAI\Codex\bin\codex.exe");
        fs::create_dir_all(installer_exe.parent().unwrap()).unwrap();
        fs::write(&installer_exe, b"exe").unwrap();
        let found_installer = official_windows_installer_paths(&local_app_data)
            .into_iter()
            .find_map(|p| native_executable(&p));
        assert_eq!(found_installer, Some(installer_exe.canonicalize().unwrap()));

        // 2. npm global `@openai/codex` native .exe (ignores .cmd shims).
        let app_data = dir.path().join("Roaming");
        let npm_bin = app_data.join("npm");
        fs::create_dir_all(&npm_bin).unwrap();
        fs::write(npm_bin.join("codex.cmd"), b"@echo off").unwrap();
        let &(arch, triple, vs_arch) = &windows_arch_targets()[0];
        let npm_exe = npm_bin
            .join("node_modules")
            .join("@openai")
            .join(format!("codex-win32-{arch}"))
            .join("vendor")
            .join(triple)
            .join("codex")
            .join("codex.exe");
        fs::create_dir_all(npm_exe.parent().unwrap()).unwrap();
        fs::write(&npm_exe, b"exe").unwrap();
        assert_eq!(
            discover_windows_fallback_codex(Some(&app_data), None, &[]),
            Some(npm_exe.canonicalize().unwrap())
        );

        // 3. VS Code `openai.chatgpt-*` extension picks newest semver version.
        let home = dir.path().join("Home");
        let ext_root = home.join(".vscode").join("extensions");
        let old_exe = ext_root
            .join("openai.chatgpt-0.9.5-win32-x64")
            .join("bin")
            .join(vs_arch)
            .join("codex.exe");
        let new_exe = ext_root
            .join("openai.chatgpt-0.10.1-win32-x64")
            .join("bin")
            .join(vs_arch)
            .join("codex.exe");
        fs::create_dir_all(old_exe.parent().unwrap()).unwrap();
        fs::create_dir_all(new_exe.parent().unwrap()).unwrap();
        fs::write(&old_exe, b"old").unwrap();
        fs::write(&new_exe, b"new").unwrap();
        assert_eq!(
            discover_windows_fallback_codex(None, Some(&home), &[]),
            Some(new_exe.canonicalize().unwrap())
        );
    }
}
