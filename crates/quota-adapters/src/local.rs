use quota_core::{
    config::{AccountConfig, CredentialRef},
    Account,
};

use crate::{antigravity, credentials};

pub const BUILTIN_PROVIDERS: &[&str] = &[
    "opencode-go",
    "codex",
    "opendesign",
    "deepseek",
    antigravity::PROVIDER,
];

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
            300,
            CredentialRef::LocalOpenCodeGo,
        ),
        local_account(
            "opencode-go",
            "opencode-go-gog",
            "OpenCode GoG",
            300,
            env("OpenCodeGoKeyG"),
        ),
        local_account(
            "opencode-go",
            "opencode-go-env",
            "OpenCode Go（环境）",
            300,
            env("OPENCODE_GO_API_KEY"),
        ),
        local_account(
            "opendesign",
            "opendesign-local",
            "OpenDesign",
            300,
            CredentialRef::LocalOpenDesign,
        ),
        local_account(
            "deepseek",
            "deepseek-local",
            "本机 DeepSeek",
            300,
            env("DEEPSEEK_API_KEY"),
        ),
        local_account(
            "codex",
            "codex-local",
            "本机 Codex",
            600,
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
        300,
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
