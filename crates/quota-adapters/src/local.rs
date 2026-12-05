use quota_core::{
    config::{AccountConfig, CredentialRef, DEFAULT_POLL_SECONDS},
    Account,
};

use crate::{antigravity, credentials};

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
    local
}

pub fn antigravity_account() -> AccountConfig {
    local_account(
        antigravity::PROVIDER,
        antigravity::LOCAL_ACCOUNT_ID,
        "Antigravity",
        DEFAULT_POLL_SECONDS,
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
