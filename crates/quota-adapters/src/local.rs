use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use quota_core::{
    config::{AccountConfig, CredentialRef, HarnessConfig, DEFAULT_POLL_SECONDS},
    Account, QuotaSnapshot, Source,
};

use crate::{antigravity, credentials, RESPONSE_LIMIT};

pub const CLAUDE_CODE_PROVIDER: &str = "claude-code";
pub const ANTIGRAVITY_POLL_SECONDS: u64 = 300;
const CLAUDE_CODE_POLL_SECONDS: u64 = 30;

pub const BUILTIN_PROVIDERS: &[&str] = &[
    "opencode-go",
    "codex",
    "opendesign",
    "deepseek",
    "command-code",
    antigravity::PROVIDER,
];

pub fn default_key_env(provider: &str) -> Option<&'static str> {
    let names: &[&str] = match provider {
        "deepseek" => &["DEEPSEEK_API_KEY", "DeepSeekAPIKey", "DeepSeekAPI"],
        "command-code" => &["COMMAND_CODE_API_KEY"],
        _ => return None,
    };
    names.iter().copied().find(|name| credentials::read_environment(name).is_ok())
}

pub fn discover_local_accounts(existing: &[AccountConfig]) -> Vec<AccountConfig> {
    let env = |name: &str| CredentialRef::Environment {
        var_name: name.into(),
    };
    let mut local = Vec::new();
    for candidate in [
        local_account(
            "opencode-go",
            "opencode-go-app",
            "OpenCode Go",
            DEFAULT_POLL_SECONDS,
            CredentialRef::LocalOpenCodeGo,
        ),
        local_account(
            "opencode-go",
            "opencode-go-gog",
            "OpenCode GoG",
            DEFAULT_POLL_SECONDS,
            env("OpenCodeGoKeyG"),
        ),
        local_account(
            "opencode-go",
            "opencode-go-env",
            "OpenCode Go（环境）",
            DEFAULT_POLL_SECONDS,
            env("OPENCODE_GO_API_KEY"),
        ),
        local_account(
            "opendesign",
            "opendesign-local",
            "OpenDesign",
            DEFAULT_POLL_SECONDS,
            CredentialRef::LocalOpenDesign,
        ),
        local_account(
            "deepseek",
            "deepseek-local",
            "本机 DeepSeek",
            DEFAULT_POLL_SECONDS,
            env(default_key_env("deepseek").unwrap_or("DEEPSEEK_API_KEY")),
        ),
        local_account(
            "command-code",
            "command-code-local",
            "Command Code",
            DEFAULT_POLL_SECONDS,
            env("COMMAND_CODE_API_KEY"),
        ),
        local_account(
            "codex",
            "codex-local",
            "本机 Codex",
            DEFAULT_POLL_SECONDS,
            CredentialRef::LocalCodex,
        ),
    ] {
        let secret = credentials::resolve(&candidate).ok();
        if candidate.credential == CredentialRef::LocalCodex {
            if !crate::codex::local_login_available() {
                continue;
            }
        } else if secret.is_none() {
            continue;
        }
        if !existing.iter().chain(&local).any(|old| {
            old.account.id == candidate.account.id
                || (old.account.provider == candidate.account.provider
                    && old.harness.is_none()
                    && (old.credential == candidate.credential
                        || (old.base_url.is_none()
                            && secret.as_ref().is_some_and(|key| {
                                credentials::resolve(old)
                                    .is_ok_and(|other| key.expose() == other.expose())
                            }))))
        }) {
            local.push(candidate);
        }
    }

    if let Some(dir) = claude_code_snapshot_dir() {
        let already: Vec<AccountConfig> = existing.iter().chain(&local).cloned().collect();
        local.extend(discover_claude_code_accounts_in(&dir, &already));
    }

    local
}

pub fn claude_code_snapshot_dir() -> Option<PathBuf> {
    std::env::home_dir().map(|home| home.join(".quotamochi").join(CLAUDE_CODE_PROVIDER))
}

fn canonical_path_eq(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a == b,
    }
}

pub fn discover_claude_code_accounts_in(
    dir: &Path,
    existing: &[AccountConfig],
) -> Vec<AccountConfig> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let lower = name.to_ascii_lowercase();
            if !lower.ends_with(".json") || lower.ends_with(".meta.json") {
                return None;
            }
            entry.file_type().ok()?.is_file().then_some((name, entry.path()))
        })
        .collect();
    files.sort_by(|(a, _), (b, _)| a.cmp(b));

    let mut discovered = Vec::new();
    for (_, path) in files {
        let Ok(file) = fs::File::open(&path) else {
            continue;
        };
        let mut bytes = Vec::new();
        if file
            .take(RESPONSE_LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .is_err()
            || bytes.len() > RESPONSE_LIMIT
        {
            continue;
        }
        let Ok(snapshot) = serde_json::from_slice::<QuotaSnapshot>(&bytes) else {
            continue;
        };
        if snapshot.schema_version != 1
            || snapshot.source != Source::Harness
            || snapshot.account.provider != CLAUDE_CODE_PROVIDER
            || snapshot.validate().is_err()
        {
            continue;
        }
        let absolute = if path.is_absolute() {
            path
        } else if let Ok(canonical) = fs::canonicalize(&path) {
            canonical
        } else {
            continue;
        };
        let duplicate = existing.iter().chain(&discovered).any(|old| {
            old.account.id == snapshot.account.id
                || (old.account.provider == CLAUDE_CODE_PROVIDER
                    && matches!(
                        &old.harness,
                        Some(HarnessConfig::File { path: old_path })
                            if canonical_path_eq(old_path, &absolute)
                    ))
        });
        if duplicate {
            continue;
        }
        discovered.push(AccountConfig {
            account: Account {
                id: snapshot.account.id,
                alias: snapshot.account.alias,
                name: snapshot.account.name,
                provider: CLAUDE_CODE_PROVIDER.into(),
            },
            enabled: true,
            credential: CredentialRef::None,
            harness: Some(HarnessConfig::File { path: absolute }),
            base_url: None,
            cli_path: None,
            poll_seconds: CLAUDE_CODE_POLL_SECONDS,
            ttl_seconds: 1200,
        });
    }
    discovered
}

pub fn antigravity_account() -> AccountConfig {
    local_account(
        antigravity::PROVIDER,
        antigravity::LOCAL_ACCOUNT_ID,
        "Antigravity",
        ANTIGRAVITY_POLL_SECONDS,
        CredentialRef::None,
    )
}

pub fn local_account(
    provider: &str,
    id: &str,
    alias: &str,
    poll_seconds: u64,
    credential: CredentialRef,
) -> AccountConfig {
    AccountConfig {
        account: Account {
            id: id.into(),
            alias: alias.into(),
            name: alias.into(),
            provider: provider.into(),
        },
        enabled: true,
        credential,
        harness: None,
        base_url: None,
        cli_path: None,
        poll_seconds,
        ttl_seconds: 1200,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use quota_core::Batch;

    fn claude_snapshot(id: &str, provider: &str) -> QuotaSnapshot {
        let mut snap = Batch::demo_at(Utc::now()).accounts.remove(0);
        snap.source = Source::Harness;
        snap.account = Account {
            id: id.into(),
            provider: provider.into(),
            alias: "Claude Code".into(),
            name: "Claude Code".into(),
        };
        snap
    }

    #[test]
    fn antigravity_account_uses_300s_default_poll_interval() {
        let cfg = antigravity_account();
        assert_eq!(cfg.account.provider, antigravity::PROVIDER);
        assert_eq!(cfg.poll_seconds, 300);
    }

    #[test]
    fn discovers_valid_claude_code_snapshots_and_skips_sidecars_invalid_and_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let valid_a = dir.path().join("claude-code-local.json");
        let valid_b = dir.path().join("claude-work.json");
        let sidecar = dir.path().join("claude-code-local.json.meta.json");
        let wrong_provider = dir.path().join("other-provider.json");
        let malformed = dir.path().join("broken.json");

        fs::write(
            &valid_a,
            serde_json::to_vec(&claude_snapshot("claude-code-local", CLAUDE_CODE_PROVIDER))
                .unwrap(),
        )
        .unwrap();
        fs::write(
            &valid_b,
            serde_json::to_vec(&claude_snapshot("claude-work", CLAUDE_CODE_PROVIDER)).unwrap(),
        )
        .unwrap();
        fs::write(
            &sidecar,
            br#"{"version":1,"account":"claude-code-local","observedAt":"2026-12-01T00:00:00Z"}"#,
        )
        .unwrap();
        fs::write(
            &wrong_provider,
            serde_json::to_vec(&claude_snapshot("other-acc", "opencode-go")).unwrap(),
        )
        .unwrap();
        fs::write(&malformed, b"{not json").unwrap();

        let found = discover_claude_code_accounts_in(dir.path(), &[]);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].account.id, "claude-code-local");
        assert_eq!(found[0].account.provider, CLAUDE_CODE_PROVIDER);
        assert_eq!(
            found[0].harness,
            Some(HarnessConfig::File {
                path: valid_a.clone()
            })
        );
        assert_eq!(found[1].account.id, "claude-work");
        assert_eq!(
            found[1].harness,
            Some(HarnessConfig::File {
                path: valid_b.clone()
            })
        );

        // Deduplicates against existing accounts by ID or canonical file path.
        let mut renamed_same_file = found[0].clone();
        renamed_same_file.account.id = "custom-claude-alias".into();
        let deduped = discover_claude_code_accounts_in(dir.path(), &[renamed_same_file]);
        assert_eq!(deduped.len(), 1);
        assert_eq!(deduped[0].account.id, "claude-work");
    }
}
