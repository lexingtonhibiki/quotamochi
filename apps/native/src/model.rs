use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Instant,
};

use chrono::{DateTime, Local, NaiveDate, TimeDelta, Utc};
pub use quota_adapters::local::{antigravity_account, discover_local_accounts};
use quota_adapters::{antigravity, codex, credentials, local::BUILTIN_PROVIDERS};
use quota_core::{
    config::{AccountConfig, CredentialRef, HarnessConfig, WindowPrefs, DEFAULT_POLL_SECONDS},
    credits::{
        self, CreditLot, CreditPoolSnapshot, LotExpiry, PoolSyncConfig, PoolSyncState,
        PoolSyncStatus, CREDIT_POOL_SCHEMA_VERSION, OPENAI_CREDITS_POOL_ID, TRAE_CN_POOL_ID,
        WORKBUDDY_AI_POOL_ID,
    },
    dashboard::CreditPoolView,
    display::{DisplayCatalog, DisplayConfig},
    format::provider_meta,
    valid_id, Account, Batch, QuotaSnapshot, Theme,
};

use crate::{appearance::Appearance, ui::burn::{AccountHeat, Preview}, updates::Updates};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    Success,
    Info,
    Error,
}

#[derive(Clone, Debug)]
pub struct Notice {
    pub kind: NoticeKind,
    pub text: String,
}

pub use quota_core::dashboard::{CredentialKind, GroupShortName, HarnessKind};

#[derive(Clone)]
pub struct AccountForm {
    pub open: bool,
    pub editing_id: Option<String>,
    pub id: String,
    pub alias: String,
    pub name: String,
    pub short_name: String,
    pub short_name_default: String,
    pub group_short_names: Vec<GroupShortName>,
    pub provider: String,
    pub custom_provider: String,
    pub enabled: bool,
    pub poll_seconds: String,
    pub ttl_seconds: String,
    pub base_url: String,
    pub cli_path: String,
    pub antigravity_pending: Option<u64>,
    pub antigravity_error: Option<String>,
    pub cred_kind: CredentialKind,
    pub cred_env_var: String,
    pub cred_profile_path: String,
    /// Write-only secret buffer; cleared after write and never populated from storage.
    pub cred_secret_input: String,
    pub harness_kind: HarnessKind,
    pub harness_executable: String,
    pub harness_args: String,
    pub harness_url: String,
    pub harness_auth_env: String,
    pub harness_file: String,
    pub agent_source: String,
    pub manual_source: bool,
    pub probe_id: Option<u64>,
    pub browser_login: Option<BrowserLogin>,
}

#[derive(Clone)]
pub struct BrowserLogin {
    pub approval: Option<(String, String)>,
    pub _cancel_when_closed: tokio::sync::watch::Sender<()>,
}

impl Default for AccountForm {
    fn default() -> Self {
        Self::new_for_provider("opencode-go")
    }
}

impl AccountForm {
    pub fn new_for_provider(provider: &str) -> Self {
        let is_claude_code = provider == quota_adapters::local::CLAUDE_CODE_PROVIDER;
        let cred_kind = match provider {
            "codex" => CredentialKind::LocalCodex,
            "opencode-go" => CredentialKind::LocalOpenCodeGo,
            antigravity::PROVIDER | "harness" => CredentialKind::None,
            _ if is_claude_code => CredentialKind::None,
            _ => CredentialKind::WindowsCredential,
        };
        let harness_kind = if provider == "harness" || is_claude_code {
            HarnessKind::File
        } else {
            HarnessKind::None
        };
        let harness_file = if is_claude_code {
            quota_adapters::local::claude_code_snapshot_dir()
                .map(|dir| {
                    dir.join("claude-code-local.json")
                        .to_string_lossy()
                        .into_owned()
                })
                .unwrap_or_default()
        } else {
            String::new()
        };
        let poll_seconds = if is_claude_code {
            "10".into()
        } else {
            DEFAULT_POLL_SECONDS.to_string()
        };
        Self {
            open: false,
            editing_id: None,
            id: String::new(),
            alias: String::new(),
            name: String::new(),
            short_name: String::new(),
            short_name_default: String::new(),
            group_short_names: Vec::new(),
            provider: provider.into(),
            custom_provider: String::new(),
            enabled: true,
            poll_seconds,
            ttl_seconds: "1200".into(),
            base_url: String::new(),
            cli_path: String::new(),
            antigravity_pending: None,
            antigravity_error: None,
            cred_kind,
            cred_env_var: String::new(),
            cred_profile_path: String::new(),
            cred_secret_input: String::new(),
            harness_kind,
            harness_executable: String::new(),
            harness_args: String::new(),
            harness_url: String::new(),
            harness_auth_env: String::new(),
            harness_file,
            agent_source: String::new(),
            manual_source: false,
            probe_id: None,
            browser_login: None,
        }
    }

    pub fn for_add(provider: &str, existing: &[AccountConfig]) -> Self {
        let mut form = Self::new_for_provider(provider);
        let local_already_connected = existing.iter().any(|config| {
            config.account.provider == provider
                && config.harness.is_none()
                && matches!(
                    config.credential,
                    CredentialRef::LocalOpenCodeGo | CredentialRef::LocalOpenDesign
                )
        });
        if local_already_connected
            || (provider == "opencode-go" && !quota_adapters::opencode_go::local_login_available())
        {
            form.cred_kind = CredentialKind::WindowsCredential;
        }
        form.open = true;
        form
    }

    pub fn supports_base_url(&self) -> bool {
        self.provider != "opendesign"
            && self.provider != antigravity::PROVIDER
            && self.provider != quota_adapters::local::CLAUDE_CODE_PROVIDER
            && self.cred_kind != CredentialKind::LocalOpenCodeGo
    }

    pub fn is_external(&self) -> bool {
        !BUILTIN_PROVIDERS.contains(&self.provider.as_str())
    }

    pub fn tool_path(&self) -> Option<&Path> {
        let path = self.cli_path.trim();
        (!path.is_empty()).then(|| Path::new(path))
    }

    pub fn from_config(config: &AccountConfig) -> Self {
        let (cred_kind, cred_env_var, cred_profile_path) = match &config.credential {
            CredentialRef::WindowsCredential { .. } => (
                CredentialKind::WindowsCredential,
                String::new(),
                String::new(),
            ),
            CredentialRef::Environment { var_name } => {
                (CredentialKind::Environment, var_name.clone(), String::new())
            }
            CredentialRef::ProfilePath { path } => (
                CredentialKind::ProfilePath,
                String::new(),
                path.to_string_lossy().into_owned(),
            ),
            CredentialRef::LocalCodex => (CredentialKind::LocalCodex, String::new(), String::new()),
            CredentialRef::LocalOpenCodeGo => (
                CredentialKind::LocalOpenCodeGo,
                String::new(),
                String::new(),
            ),
            CredentialRef::LocalOpenDesign => (
                CredentialKind::LocalOpenDesign,
                String::new(),
                String::new(),
            ),
            CredentialRef::None => (CredentialKind::None, String::new(), String::new()),
        };
        let (
            harness_kind,
            harness_executable,
            harness_args,
            harness_url,
            harness_auth_env,
            harness_file,
        ) = match &config.harness {
            None => (
                HarnessKind::None,
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
            ),
            Some(HarnessConfig::Cli { executable, args }) => (
                HarnessKind::Cli,
                executable.to_string_lossy().into_owned(),
                serde_json::to_string(args).expect("string arguments serialize"),
                String::new(),
                String::new(),
                String::new(),
            ),
            Some(HarnessConfig::Http {
                url,
                auth_header_env,
            }) => (
                HarnessKind::Http,
                String::new(),
                String::new(),
                url.clone(),
                auth_header_env.clone().unwrap_or_default(),
                String::new(),
            ),
            Some(HarnessConfig::File { path }) => (
                HarnessKind::File,
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                path.to_string_lossy().into_owned(),
            ),
        };
        Self {
            open: true,
            editing_id: Some(config.account.id.clone()),
            id: config.account.id.clone(),
            alias: config.account.alias.clone(),
            name: config.account.name.clone(),
            short_name: String::new(),
            short_name_default: String::new(),
            group_short_names: Vec::new(),
            provider: config.account.provider.clone(),
            custom_provider: String::new(),
            enabled: config.enabled,
            poll_seconds: config.poll_seconds.to_string(),
            ttl_seconds: config.ttl_seconds.to_string(),
            base_url: config.base_url.clone().unwrap_or_default(),
            cli_path: config
                .cli_path
                .as_ref()
                .map_or_else(String::new, |path| path.to_string_lossy().into_owned()),
            antigravity_pending: None,
            antigravity_error: None,
            cred_kind,
            cred_env_var,
            cred_profile_path,
            cred_secret_input: String::new(),
            harness_kind,
            harness_executable,
            harness_args,
            harness_url,
            harness_auth_env,
            harness_file,
            agent_source: String::new(),
            manual_source: true,
            probe_id: None,
            browser_login: None,
        }
    }

    pub fn antigravity_config(&self, existing: &[AccountConfig]) -> Result<AccountConfig, String> {
        antigravity_connection(existing, Some(&self.alias), self.tool_path())
    }

    pub fn build_config(
        &self,
        existing: &[AccountConfig],
    ) -> Result<(AccountConfig, Option<String>), String> {
        self.build_config_inner(existing, false)
    }

    pub fn build_opendesign_browser_config(
        &self,
        existing: &[AccountConfig],
    ) -> Result<AccountConfig, String> {
        let mut form = self.clone();
        form.cred_kind = CredentialKind::WindowsCredential;
        form.harness_kind = HarnessKind::None;
        form.cred_secret_input.clear();
        form.enabled = true;
        form.build_config_inner(existing, true).map(|(config, _)| config)
    }

    fn build_config_inner(
        &self,
        existing: &[AccountConfig],
        browser_login: bool,
    ) -> Result<(AccountConfig, Option<String>), String> {
        if self.provider == "harness" && !self.manual_source {
            return crate::agent_source::parse(&self.agent_source, existing).map(|config| (config, None));
        }
        let external = self.is_external();
        let provider = if self.provider == "harness" && !self.custom_provider.trim().is_empty() {
            self.custom_provider.trim().to_owned()
        } else {
            self.provider.clone()
        };
        if external && BUILTIN_PROVIDERS.contains(&provider.as_str()) {
            return Err(crate::i18n::tr("此来源 ID 属于内置平台。请选择其他 ID。").into());
        }
        if external && self.harness_kind == HarnessKind::None {
            return Err(crate::i18n::tr("请选择文件、接口或命令作为用量来源。").into());
        }
        if self.editing_id.as_deref() != Some(antigravity::LOCAL_ACCOUNT_ID)
            && self.id.trim() == antigravity::LOCAL_ACCOUNT_ID
        {
            return Err(
                crate::i18n::tr("此标识已保留给 Antigravity。请留空自动生成账号 ID。").into(),
            );
        }
        let id = if self.id.trim().is_empty() {
            available_name(
                &provider,
                |candidate| existing.iter().any(|c| c.account.id == candidate),
                "-",
            )
        } else {
            self.id.trim().to_owned()
        };
        let alias = if self.alias.trim().is_empty() {
            available_name(
                &provider_meta(&provider).name,
                |candidate| existing.iter().any(|c| c.account.alias == candidate),
                " ",
            )
        } else {
            self.alias.trim().to_owned()
        };
        let name = if self.name.trim().is_empty() {
            alias.clone()
        } else {
            self.name.trim().to_owned()
        };
        let account = Account {
            id: id.clone(),
            alias,
            name,
            provider: provider.clone(),
        };
        account.validate().map_err(|_| {
            crate::i18n::tr("账号 ID/数据源需为小写字母数字及 _/-，别称 1~20 字、名称 1~96 字。")
                .to_owned()
        })?;
        if !valid_id(&id) {
            return Err(crate::i18n::tr("账号 ID 格式无效。").into());
        }
        let poll_seconds: u64 = self
            .poll_seconds
            .trim()
            .parse()
            .map_err(|_| crate::i18n::tr("轮询周期需为非负整数秒。").to_owned())?;
        let ttl_seconds: u64 = self
            .ttl_seconds
            .trim()
            .parse()
            .map_err(|_| crate::i18n::tr("缓存有效期 TTL 需为正整数秒。").to_owned())?;
        if ttl_seconds == 0 {
            return Err(crate::i18n::tr("缓存有效期 TTL 需大于 0 秒。").into());
        }
        let base = self.base_url.trim();
        let base_url = (self.supports_base_url() && !base.is_empty()).then(|| base.to_owned());
        let cli_path = if let Some(path) = self.tool_path() {
            if !path.is_absolute() {
                return Err(crate::i18n::tr("请填写 CLI 程序的绝对路径。").into());
            }
            let found = match provider.as_str() {
                "codex" => codex::locate_binary(Some(path)),
                antigravity::PROVIDER => antigravity::locate_binary(Some(path)),
                _ => None,
            };
            if found.is_none() {
                return Err(
                    crate::i18n::tr("找不到所选的 CLI。请选择本机已安装的可执行文件。").into(),
                );
            }
            Some(path.to_path_buf())
        } else {
            None
        };
        if let Some(url) = &base_url {
            if !url.starts_with("https://")
                && !url.starts_with("http://127.0.0.1")
                && !url.starts_with("http://localhost")
            {
                return Err(
                    crate::i18n::tr("Base URL 必须使用 https:// 或本机 loopback 地址。").into(),
                );
            }
        }
        let old = existing
            .iter()
            .find(|c| Some(c.account.id.as_str()) == self.editing_id.as_deref());
        let secret = (self.cred_kind == CredentialKind::WindowsCredential
            && !self.cred_secret_input.trim().is_empty())
        .then(|| self.cred_secret_input.trim().to_owned());
        let credential = match self.cred_kind {
            CredentialKind::None => CredentialRef::None,
            CredentialKind::LocalCodex if provider == "codex" => CredentialRef::LocalCodex,
            CredentialKind::LocalOpenCodeGo if provider == "opencode-go" => {
                CredentialRef::LocalOpenCodeGo
            }
            CredentialKind::LocalOpenDesign if provider == "opendesign" => {
                CredentialRef::LocalOpenDesign
            }
            CredentialKind::LocalCodex
            | CredentialKind::LocalOpenCodeGo
            | CredentialKind::LocalOpenDesign => {
                return Err(crate::i18n::tr("本机登录必须与提供方匹配。").into());
            }
            CredentialKind::WindowsCredential => {
                if self.harness_kind == HarnessKind::None
                    && provider == "opendesign"
                    && secret
                        .as_deref()
                        .is_some_and(|key| !quota_adapters::opendesign::is_control_key(key))
                {
                    return Err(crate::i18n::tr("请粘贴以 vela_ctrl_ 开头的额度授权密钥。OpenDesign 的 Cloud API 密钥用于调用模型。").into());
                }
                if let Some(old) =
                    old.filter(|c| matches!(c.credential, CredentialRef::WindowsCredential { .. }))
                {
                    old.credential.clone()
                } else {
                    if secret.is_none() && self.harness_kind == HarnessKind::None && !browser_login {
                        return Err(crate::i18n::tr("请先粘贴密钥，再连接账号。").into());
                    }
                    CredentialRef::WindowsCredential {
                        target: credentials::credential_target(&provider, &id).map_err(|_| {
                            crate::i18n::tr("无法生成 Windows 凭据目标名。").to_owned()
                        })?,
                    }
                }
            }
            CredentialKind::Environment => {
                let var = self.cred_env_var.trim();
                if var.is_empty() {
                    return Err(
                        crate::i18n::tr("请填写环境变量名（例如 DEEPSEEK_API_KEY）。").into(),
                    );
                }
                CredentialRef::Environment {
                    var_name: var.to_owned(),
                }
            }
            CredentialKind::ProfilePath => {
                let path = self.cred_profile_path.trim();
                if path.is_empty() {
                    return Err(crate::i18n::tr("请填写 Codex Profile 目录的绝对路径。").into());
                }
                CredentialRef::ProfilePath {
                    path: PathBuf::from(path),
                }
            }
        };
        let harness = match self.harness_kind {
            HarnessKind::None => None,
            HarnessKind::Cli => {
                let exe = self.harness_executable.trim();
                if !Path::new(exe).is_absolute() {
                    return Err(crate::i18n::tr("请填写本地命令的可执行文件绝对路径。").into());
                }
                let raw_args = self.harness_args.trim();
                let args = if raw_args.starts_with('[') {
                    serde_json::from_str(raw_args)
                        .map_err(|_| crate::i18n::tr("命令参数必须是 JSON 字符串数组。"))?
                } else {
                    raw_args.split_whitespace().map(str::to_owned).collect()
                };
                Some(HarnessConfig::Cli {
                    executable: PathBuf::from(exe),
                    args,
                })
            }
            HarnessKind::Http => {
                let url = self.harness_url.trim();
                if url.is_empty() {
                    return Err(crate::i18n::tr("请填写提供用量 JSON 的 Web 地址。").into());
                }
                if url.contains(['@', '?', '#'])
                    && !old.is_some_and(|config| matches!(
                        &config.harness, Some(HarnessConfig::Http { url: saved, .. }) if saved == url
                    ))
                {
                    return Err(crate::i18n::tr("请使用干净的用量接口地址。授权信息通过下方环境变量传入。").into());
                }
                let auth_header_env = (!self.harness_auth_env.trim().is_empty())
                    .then(|| self.harness_auth_env.trim().to_owned());
                Some(HarnessConfig::Http {
                    url: url.to_owned(),
                    auth_header_env,
                })
            }
            HarnessKind::File => {
                let path = self.harness_file.trim();
                if !Path::new(path).is_absolute() {
                    return Err(crate::i18n::tr("请填写用量 JSON 文件的绝对路径。").into());
                }
                Some(HarnessConfig::File {
                    path: PathBuf::from(path),
                })
            }
        };
        Ok((
            AccountConfig {
                account,
                enabled: self.enabled,
                credential,
                harness,
                base_url,
                cli_path,
                poll_seconds,
                ttl_seconds,
            },
            secret,
        ))
    }
}

pub fn validate_short_name(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > 20 || trimmed.chars().any(char::is_control) {
        return Err(crate::i18n::text(
            "短名需为 1~20 字，且不能包含控制字符。",
            "Short name must be 1–20 characters with no control characters.",
        )
        .into());
    }
    Ok(Some(trimmed.to_owned()))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShortNameEdits {
    pub active: bool,
    pub single: Option<String>,
    pub groups: Vec<(quota_core::display::DisplayItemId, Option<String>)>,
}

impl ShortNameEdits {
    pub fn from_form(form: &AccountForm, account_id: &str) -> Result<Self, String> {
        if !form.group_short_names.is_empty() {
            let mut groups = Vec::with_capacity(form.group_short_names.len());
            for group in &form.group_short_names {
                if !group.id.is_valid() || group.id.account_id() != account_id {
                    return Err(crate::i18n::text(
                        "短名对应的分组无效。",
                        "Invalid group identifier for short name.",
                    )
                    .into());
                }
                groups.push((group.id.clone(), validate_short_name(&group.short_name)?));
            }
            return Ok(Self {
                active: true,
                single: None,
                groups,
            });
        }
        Ok(Self {
            active: true,
            single: validate_short_name(&form.short_name)?,
            groups: Vec::new(),
        })
    }

    pub fn to_display_edits(
        &self,
        account_id: &str,
        catalog: &DisplayCatalog,
    ) -> Vec<quota_core::display::DisplayEdit> {
        use quota_core::display::{DisplayEdit, DisplayMetric};

        if !self.active {
            return Vec::new();
        }
        let account_items: Vec<_> = catalog
            .items
            .iter()
            .filter(|item| item.id.account_id() == account_id)
            .collect();
        if !self.groups.is_empty() {
            return self
                .groups
                .iter()
                .filter(|(id, _)| account_items.iter().any(|item| &item.id == id))
                .map(|(id, short_alias)| DisplayEdit::SetShortAlias {
                    item: id.clone(),
                    short_alias: short_alias.clone(),
                })
                .collect();
        }
        let primary = account_items
            .iter()
            .find(|item| matches!(item.metric, DisplayMetric::Group { .. }))
            .or_else(|| account_items.first())
            .copied();
        primary
            .map(|item| {
                vec![DisplayEdit::SetShortAlias {
                    item: item.id.clone(),
                    short_alias: self.single.clone(),
                }]
            })
            .unwrap_or_default()
    }
}

pub fn antigravity_connection(
    existing: &[AccountConfig],
    alias: Option<&str>,
    cli_path: Option<&Path>,
) -> Result<AccountConfig, String> {
    let old = existing
        .iter()
        .find(|config| config.account.id == antigravity::LOCAL_ACCOUNT_ID);
    if old.is_some_and(|config| {
        config.account.provider != antigravity::PROVIDER || config.harness.is_some()
    }) {
        return Err(
            crate::i18n::tr("Antigravity 的本机账号 ID 已被使用，请在高级设置中更换现有账号的 ID。")
                .into(),
        );
    }
    let mut config = old.cloned().unwrap_or_else(antigravity_account);
    if let Some(path) = cli_path {
        if !path.is_absolute() {
            return Err(crate::i18n::tr("请填写 CLI 程序的绝对路径。").into());
        }
        if antigravity::locate_binary(Some(path)).is_none() {
            return Err(crate::i18n::text(
                "找不到所选的 Antigravity CLI。请选择本机已安装的 agy 可执行文件。",
                "The selected Antigravity CLI was not found. Choose an installed agy executable.",
            )
            .into());
        }
        config.cli_path = Some(path.to_path_buf());
    }
    if let Some(alias) = alias.map(str::trim).filter(|alias| !alias.is_empty()) {
        config.account.alias = alias.to_owned();
        if old.is_none() {
            config.account.name = alias.to_owned();
        }
    }
    config.enabled = true;
    config
        .account
        .validate()
        .map_err(|_| crate::i18n::text("账号昵称需为 1~20 字。", "Nickname must be 1–20 characters.").to_owned())?;
    Ok(config)
}

fn available_name(base: &str, used: impl Fn(&str) -> bool, separator: &str) -> String {
    if !used(base) {
        return base.to_owned();
    }
    (2..)
        .map(|index| format!("{base}{separator}{index}"))
        .find(|candidate| !used(candidate))
        .expect("finite set of configured accounts")
}

pub struct Model {
    pub credit_pools: Vec<CreditPoolView>,
    pub demo_credit_pools: Vec<CreditPoolView>,
    pub openai_grant: Option<quota_core::dashboard::OpenaiGrant>,
    pub grant_widget: bool,
    pub grant_offline: bool,
    pub demo_open: bool,
    pub profile_isolated: bool,
    pub mock_batch: Batch,
    pub configured_configs: Vec<AccountConfig>,
    pub configured_snapshots: HashMap<String, QuotaSnapshot>,
    pub(crate) usage_history: Option<crate::usage_history::UsageHistory>,
    pub display_config: DisplayConfig,
    pub demo_display: DisplayConfig,
    pub display_notice: Option<String>,
    pub previous_snapshots: HashMap<String, QuotaSnapshot>,
    pub balance_debits: crate::balance_motion::BalanceDebits,
    pub heat: HashMap<String, AccountHeat>,
    pub preview_burn: Option<Preview>,
    pub hud_return_at: Option<Instant>,
    pub system_reduced_motion: bool,
    pub burn_paused_until: Option<Instant>,
    pub appearance: Appearance,
    pub updates: Updates,
    pub background: Option<egui::ColorImage>,
    pub background_revision: u64,
    pub layout_notice: Option<Notice>,
    pub theme: Theme,
    pub prefs: WindowPrefs,
    pub pinned: bool,
    pub click_through: bool,
    pub widget_toolbar: bool,
    pub widget_awake: bool,
    pub widget_columns: crate::appearance::WidgetColumns,
    pub widget_refresh: Option<(Instant, Option<String>, bool)>,
    pub account_notice: Option<Notice>,
    pub account_form: AccountForm,
}

pub fn update_legacy_gog_label(configs: &mut [AccountConfig]) -> bool {
    if let Some(config) = configs.iter_mut().find(|config| {
        config.account.id == "opencode-go-local"
            && config.account.provider == "opencode-go"
            && config.account.alias == "本机 OpenCode Go"
            && config.account.name == config.account.alias
            && config.harness.is_none()
            && config.base_url.is_none()
            && matches!(&config.credential, CredentialRef::Environment { var_name } if var_name.eq_ignore_ascii_case("OpenCodeGoKeyG"))
    }) {
        config.account.alias = "OpenCode GoG".into();
        config.account.name = config.account.alias.clone();
        true
    } else {
        false
    }
}

impl Model {
    pub fn from_persisted(
        theme: Theme,
        prefs: WindowPrefs,
        configured_configs: Vec<AccountConfig>,
        snapshots: Vec<QuotaSnapshot>,
    ) -> Self {
        let now = Utc::now();
        let local_today = Local::now().date_naive();
        let configured_snapshots = snapshots
            .into_iter()
            .map(|snap| (snap.account.id.clone(), snap))
            .collect();
        let pinned = prefs.pinned;
        let mock_batch = Batch::demo_at(now);
        let demo_credit_pools = demo_credit_pools_at(now, local_today);
        let mut demo_display = DisplayConfig::default();
        demo_display.reconcile(&quota_adapters::display::catalog(
            &mock_batch.accounts,
            &demo_display,
        ));
        Self {
            credit_pools: Vec::new(),
            demo_credit_pools,
            openai_grant: None,
            grant_widget: true,
            grant_offline: false,
            demo_open: false,
            profile_isolated: false,
            mock_batch,
            configured_configs,
            configured_snapshots,
            usage_history: None,
            display_config: DisplayConfig::default(),
            demo_display,
            display_notice: None,
            previous_snapshots: HashMap::new(),
            balance_debits: HashMap::new(),
            heat: HashMap::new(),
            preview_burn: None,
            hud_return_at: None,
            system_reduced_motion: quota_win::window::reduce_motion(),
            burn_paused_until: None,
            appearance: Appearance::default(),
            updates: Updates::default(),
            background: None,
            background_revision: 0,
            layout_notice: None,
            theme,
            prefs,
            pinned,
            click_through: false,
            widget_toolbar: false,
            widget_awake: false,
            widget_columns: crate::appearance::WidgetColumns::default(),
            widget_refresh: None,
            account_notice: None,
            account_form: AccountForm::default(),
        }
    }

    #[cfg(test)]
    pub fn for_test() -> Self {
        let mut model = Self::from_persisted(
            crate::ui::default_theme(),
            WindowPrefs::default(),
            Vec::new(),
            Vec::new(),
        );
        model.demo_open = true;
        model
    }

    pub fn set_credit_pools(&mut self, pools: Vec<CreditPoolView>) {
        if let Some(openai) = pools
            .iter()
            .find(|pool| pool.pool_id == OPENAI_CREDITS_POOL_ID)
        {
            self.openai_grant = credits::to_legacy_openai_grant(&openai.evaluated);
            self.grant_widget = openai.widget;
            self.grant_offline = matches!(
                openai.sync_status,
                PoolSyncStatus::Offline
                    | PoolSyncStatus::AuthRequired
                    | PoolSyncStatus::ParseError
            );
        } else {
            self.openai_grant = None;
            self.grant_widget = true;
            self.grant_offline = false;
        }
        self.credit_pools = pools;
    }

    pub fn active_credit_pools(&self) -> &[CreditPoolView] {
        if self.is_demo() {
            &self.demo_credit_pools
        } else {
            &self.credit_pools
        }
    }

    pub fn refresh_demo_credit_pools(&mut self, now: DateTime<Utc>) {
        self.demo_credit_pools = demo_credit_pools_at(now, Local::now().date_naive());
    }

    pub fn widget_credit_pools(&self) -> Vec<&CreditPoolView> {
        if self.is_demo() || !self.appearance.widget.show_balances {
            return Vec::new();
        }
        self.credit_pools
            .iter()
            .filter(|pool| {
                pool.widget
                    && (pool.remaining_minor.is_some()
                        || pool.recorded_at.is_some()
                        || pool.sync_status == PoolSyncStatus::AuthRequired
                        || pool.error.is_some())
            })
            .collect()
    }

    #[allow(dead_code)]
    pub fn has_widget_credit_pools(&self) -> bool {
        !self.widget_credit_pools().is_empty() || self.visible_openai_grant().is_some()
    }

    pub fn visible_openai_grant(&self) -> Option<&quota_core::dashboard::OpenaiGrant> {
        self.openai_grant.as_ref().filter(|g| !self.is_demo() && self.grant_widget
            && self.appearance.widget.show_balances && g.remaining_cents.is_some())
    }

    #[allow(dead_code)]
    pub fn openai_grant_stale(&self) -> bool {
        if let Some(pool) = self
            .credit_pools
            .iter()
            .find(|pool| pool.pool_id == OPENAI_CREDITS_POOL_ID)
        {
            return pool.stale || !pool.automatic;
        }
        self.openai_grant.is_some_and(|g| !g.automatic || self.grant_offline ||
            chrono::Utc::now() - g.recorded_at >= chrono::Duration::minutes(30)
            || g.expires_on.is_some_and(|d| d < chrono::Local::now().date_naive()))
    }

    pub fn is_demo(&self) -> bool {
        self.demo_open
    }

    pub fn visible_accounts(&self) -> Vec<QuotaSnapshot> {
        if self.is_demo() {
            self.mock_batch.accounts.clone()
        } else {
            self.configured_accounts()
        }
    }

    pub fn active_display_config(&self) -> &DisplayConfig {
        if self.is_demo() {
            &self.demo_display
        } else {
            &self.display_config
        }
    }

    pub fn display_catalog(&self, snapshots: &[QuotaSnapshot]) -> DisplayCatalog {
        quota_adapters::display::catalog(snapshots, self.active_display_config())
    }

    pub fn next_widget_columns(&self) -> crate::appearance::WidgetColumns {
        let mut snapshots = self.visible_accounts();
        // Last-known window identities keep the HUD steady through a temporary fetch failure.
        if !self.is_demo() {
            for snapshot in &mut snapshots {
                if snapshot.status != quota_core::Status::Healthy
                    && snapshot.problem.as_deref() != Some("disabled")
                    && snapshot.meters.is_empty()
                {
                    if let Some(previous) = self.previous_snapshots.get(&snapshot.account.id) {
                        if previous.account.provider == snapshot.account.provider
                            && previous.source == snapshot.source
                        {
                            snapshot.meters = previous.meters.clone();
                        }
                    }
                }
            }
        }
        let catalog = self.display_catalog(&snapshots);
        let rows = quota_core::display::resolve_display_items(
            &snapshots,
            &catalog,
            self.active_display_config(),
        );
        let mut columns =
            crate::appearance::WidgetColumns::from_rows(&rows, self.appearance.widget.show_monthly);
        let pool_count = self.widget_credit_pools().len();
        let effective_count = if pool_count > 0 {
            pool_count
        } else {
            usize::from(self.visible_openai_grant().is_some())
        };
        columns.set_credit_pools(effective_count);
        columns
    }

    pub fn recent_snapshots(&self) -> Option<&HashMap<String, QuotaSnapshot>> {
        ((self.appearance.recent_usage || self.appearance.burn_effect) && !self.is_demo())
            .then_some(&self.previous_snapshots)
    }

    pub(crate) fn usage_trend(
        &self,
        snapshot: &QuotaSnapshot,
        meter: &quota_core::Meter,
        now: DateTime<Utc>,
    ) -> Option<crate::usage_history::UsageTrend> {
        self.usage_history.as_ref()?.trend(
            snapshot,
            meter,
            self.previous_snapshots.get(&snapshot.account.id),
            now,
        )
    }

    pub fn visible_heat(&self) -> Option<&HashMap<String, AccountHeat>> {
        (self.appearance.burn_effect && !self.is_demo() && !self.burn_paused()).then_some(&self.heat)
    }

    pub fn visible_balance_debits(&self) -> Option<&crate::balance_motion::BalanceDebits> {
        (self.appearance.burn_effect && !self.is_demo() && !self.burn_paused())
            .then_some(&self.balance_debits)
    }

    pub fn effect_preview(&self) -> Option<Preview> {
        self.preview_burn.filter(|_| !self.burn_paused() && self.appearance.burn_effect)
    }

    pub fn burn_paused(&self) -> bool {
        self.burn_paused_until.is_some_and(|until| until > Instant::now())
    }

    pub fn reduce_motion(&self) -> bool {
        self.prefs.theme_rotation.reduce_motion.unwrap_or(self.system_reduced_motion)
    }

    pub fn configured_accounts(&self) -> Vec<QuotaSnapshot> {
        let now = Utc::now();
        self.configured_configs
            .iter()
            .map(|config| {
                config.display_snapshot(self.configured_snapshots.get(&config.account.id), now)
            })
            .collect()
    }

    pub fn populate_editor_short_names(&self, form: &mut AccountForm, account_id: Option<&str>) {
        use quota_core::display::{resolve_display_items, DisplayMetric};

        if let Some(id) = account_id {
            if let Some(config) = self
                .configured_configs
                .iter()
                .find(|config| config.account.id == id)
            {
                let snapshot =
                    config.display_snapshot(self.configured_snapshots.get(id), Utc::now());
                let snapshots = [snapshot];
                let catalog = quota_adapters::display::catalog(&snapshots, &self.display_config);
                let rows = resolve_display_items(&snapshots, &catalog, &self.display_config);
                let group_rows: Vec<_> = rows
                    .iter()
                    .filter(|row| matches!(row.item.metric, DisplayMetric::Group { .. }))
                    .collect();
                if group_rows.len() > 1 {
                    form.group_short_names = group_rows
                        .into_iter()
                        .map(|row| GroupShortName {
                            id: row.item.id.clone(),
                            label: row.label(false).to_owned(),
                            short_name: row.selection.short_alias.clone().unwrap_or_default(),
                            default_short: row
                                .selection
                                .alias
                                .clone()
                                .or_else(|| row.item.short_label.clone())
                                .unwrap_or_else(|| row.item.label.clone()),
                        })
                        .collect();
                    form.short_name.clear();
                    form.short_name_default.clear();
                    return;
                }
                if let Some(primary) = group_rows.first().copied().or_else(|| rows.first()) {
                    form.short_name = primary.selection.short_alias.clone().unwrap_or_default();
                    form.short_name_default = primary
                        .selection
                        .alias
                        .clone()
                        .or_else(|| primary.item.short_label.clone())
                        .unwrap_or_else(|| primary.item.label.clone());
                    form.group_short_names.clear();
                    return;
                }
            }
        }
        if form.provider == antigravity::PROVIDER && form.harness_kind == HarnessKind::None {
            let preview = antigravity_account().display_snapshot(None, Utc::now());
            let catalog = quota_adapters::display::catalog(
                std::slice::from_ref(&preview),
                &self.display_config,
            );
            form.group_short_names = catalog
                .items
                .into_iter()
                .filter(|item| matches!(item.metric, DisplayMetric::Group { .. }))
                .map(|item| {
                    let default_short = item.short_label.unwrap_or_else(|| item.label.clone());
                    GroupShortName {
                        id: item.id,
                        label: item.label,
                        short_name: String::new(),
                        default_short,
                    }
                })
                .collect();
            form.short_name.clear();
            form.short_name_default.clear();
        } else {
            form.short_name.clear();
            form.short_name_default = provider_meta(&form.provider).glyph;
            form.group_short_names.clear();
        }
    }
}

pub fn demo_credit_pools_at(now: DateTime<Utc>, local_today: NaiveDate) -> Vec<CreditPoolView> {
    let openai_desc = credits::pool_descriptor(OPENAI_CREDITS_POOL_ID).expect("openai-credits");
    let openai_at = now - TimeDelta::minutes(3);
    let openai_snap = CreditPoolSnapshot {
        schema_version: CREDIT_POOL_SCHEMA_VERSION,
        pool_id: openai_desc.pool_id.into(),
        provider: openai_desc.provider.into(),
        label: openai_desc.label.into(),
        short_label: openai_desc.short_label.into(),
        organization: Some("Demo Workspace".into()),
        unit: openai_desc.unit,
        scale: openai_desc.scale,
        automatic: true,
        total_minor: Some(10_000),
        remaining_minor: Some(7_500),
        lots: vec![
            CreditLot {
                lot_id: Some("demo-oa-1".into()),
                source: Some("grant".into()),
                scope: None,
                total_minor: Some(2_500),
                remaining_minor: 1_500,
                received_on: Some(local_today - TimeDelta::days(20)),
                effective_at: None,
                expiry: LotExpiry::Date {
                    date: local_today + TimeDelta::days(5),
                    tz_offset_minutes: None,
                },
            },
            CreditLot {
                lot_id: Some("demo-oa-2".into()),
                source: Some("grant".into()),
                scope: None,
                total_minor: Some(7_500),
                remaining_minor: 6_000,
                received_on: Some(local_today - TimeDelta::days(10)),
                effective_at: None,
                expiry: LotExpiry::Date {
                    date: local_today + TimeDelta::days(45),
                    tz_offset_minutes: None,
                },
            },
        ],
        deduction_order: openai_desc.deduction_order.map(str::to_owned),
        recorded_at: openai_at,
    };
    let openai_cfg = PoolSyncConfig {
        enabled: true,
        widget: true,
        region: None,
    };
    let openai_state = PoolSyncState {
        status: PoolSyncStatus::Synced,
        pending: false,
        consecutive_failures: 0,
        error: None,
        last_attempt_at: Some(openai_at),
    };
    let openai_view = CreditPoolView::from_parts(
        credits::evaluate_pool(
            OPENAI_CREDITS_POOL_ID,
            Some(&openai_snap),
            Some(&openai_state),
            now,
            local_today,
        ),
        &openai_cfg,
        &openai_state,
    );

    let wb_desc = credits::pool_descriptor(WORKBUDDY_AI_POOL_ID).expect("workbuddy-ai");
    let wb_at = now - TimeDelta::minutes(12);
    let wb_snap = CreditPoolSnapshot {
        schema_version: CREDIT_POOL_SCHEMA_VERSION,
        pool_id: wb_desc.pool_id.into(),
        provider: wb_desc.provider.into(),
        label: wb_desc.label.into(),
        short_label: wb_desc.short_label.into(),
        organization: None,
        unit: wb_desc.unit,
        scale: wb_desc.scale,
        automatic: false,
        total_minor: Some(300_000),
        remaining_minor: Some(240_000),
        lots: vec![
            CreditLot {
                lot_id: Some("demo-wb-checkin".into()),
                source: Some("checkin".into()),
                scope: None,
                total_minor: Some(50_000),
                remaining_minor: 40_000,
                received_on: Some(local_today - TimeDelta::days(10)),
                effective_at: None,
                expiry: LotExpiry::Date {
                    date: local_today + TimeDelta::days(6),
                    tz_offset_minutes: Some(480),
                },
            },
            CreditLot {
                lot_id: Some("demo-wb-plan".into()),
                source: Some("plan_base".into()),
                scope: None,
                total_minor: Some(250_000),
                remaining_minor: 200_000,
                received_on: Some(local_today - TimeDelta::days(6)),
                effective_at: None,
                expiry: LotExpiry::Date {
                    date: local_today + TimeDelta::days(24),
                    tz_offset_minutes: Some(480),
                },
            },
        ],
        deduction_order: wb_desc.deduction_order.map(str::to_owned),
        recorded_at: wb_at,
    };
    let wb_cfg = PoolSyncConfig {
        enabled: false,
        widget: true,
        region: Some("intl".into()),
    };
    let wb_state = PoolSyncState::default();
    let wb_view = CreditPoolView::from_parts(
        credits::evaluate_pool(
            WORKBUDDY_AI_POOL_ID,
            Some(&wb_snap),
            Some(&wb_state),
            now,
            local_today,
        ),
        &wb_cfg,
        &wb_state,
    );

    let trae_desc = credits::pool_descriptor(TRAE_CN_POOL_ID).expect("trae-cn-credits");
    let trae_at = now - TimeDelta::minutes(18);
    let trae_snap = CreditPoolSnapshot {
        schema_version: CREDIT_POOL_SCHEMA_VERSION,
        pool_id: trae_desc.pool_id.into(),
        provider: trae_desc.provider.into(),
        label: trae_desc.label.into(),
        short_label: trae_desc.short_label.into(),
        organization: None,
        unit: trae_desc.unit,
        scale: trae_desc.scale,
        automatic: false,
        total_minor: Some(4_000),
        remaining_minor: Some(3_200),
        lots: vec![
            CreditLot {
                lot_id: Some("demo-tc-reward".into()),
                source: Some("reward".into()),
                scope: None,
                total_minor: Some(1_000),
                remaining_minor: 600,
                received_on: Some(local_today - TimeDelta::days(12)),
                effective_at: None,
                expiry: LotExpiry::Date {
                    date: local_today + TimeDelta::days(9),
                    tz_offset_minutes: Some(480),
                },
            },
            CreditLot {
                lot_id: Some("demo-tc-member".into()),
                source: Some("membership".into()),
                scope: None,
                total_minor: Some(3_000),
                remaining_minor: 2_600,
                received_on: Some(local_today - TimeDelta::days(4)),
                effective_at: None,
                expiry: LotExpiry::Date {
                    date: local_today + TimeDelta::days(26),
                    tz_offset_minutes: Some(480),
                },
            },
        ],
        deduction_order: trae_desc.deduction_order.map(str::to_owned),
        recorded_at: trae_at,
    };
    let trae_cfg = PoolSyncConfig {
        enabled: false,
        widget: true,
        region: Some("cn".into()),
    };
    let trae_state = PoolSyncState::default();
    let trae_view = CreditPoolView::from_parts(
        credits::evaluate_pool(
            TRAE_CN_POOL_ID,
            Some(&trae_snap),
            Some(&trae_state),
            now,
            local_today,
        ),
        &trae_cfg,
        &trae_state,
    );

    vec![openai_view, wb_view, trae_view]
}

#[cfg(test)]
mod tests {
    use quota_adapters::local::local_account;
    use quota_core::Source;

    use super::*;

    #[test]
    fn antigravity_connection_keeps_the_local_identity_and_existing_settings() {
        let mut old = antigravity_account();
        old.account.alias = "我的 Antigravity".into();
        old.account.name = "我的 Antigravity".into();
        old.cli_path = Some(PathBuf::from(r"C:\Tools\agy.exe"));
        let existing = [old.clone()];
        let reused = antigravity_connection(&existing, None, None).unwrap();
        assert_eq!(reused.account.id, antigravity::LOCAL_ACCOUNT_ID);
        assert_eq!(reused.account.alias, "我的 Antigravity");
        assert_eq!(reused.cli_path, old.cli_path);
        assert!(reused.enabled);

        let renamed = antigravity_connection(&existing, Some("工作 Antigravity"), None).unwrap();
        assert_eq!(renamed.account.id, antigravity::LOCAL_ACCOUNT_ID);
        assert_eq!(renamed.account.alias, "工作 Antigravity");
        assert_eq!(renamed.account.name, "我的 Antigravity");

        let mut form = AccountForm::for_add("antigravity", &[]);
        form.alias = "新的 Antigravity".into();
        let added = form.antigravity_config(&[]).unwrap();
        assert_eq!(added.account.id, antigravity::LOCAL_ACCOUNT_ID);
        assert_eq!(added.account.alias, "新的 Antigravity");
        assert_eq!(added.account.name, "新的 Antigravity");

        let mut conflict = old;
        conflict.account.provider = "codex".into();
        assert!(antigravity_connection(&[conflict], None, None).is_err());
    }

    #[test]
    fn antigravity_edit_keeps_cli_created_id_and_can_restore_discovery() {
        let dir = std::env::temp_dir().join(format!(
            "quota-antigravity-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("agy.exe");
        std::fs::write(&exe, b"").unwrap();

        let mut config = antigravity_account();
        config.account.id = "antigravity-cli".into();
        config.account.alias = "CLI Antigravity".into();
        config.account.name = "CLI Antigravity".into();
        config.cli_path = Some(exe.clone());
        let existing = [config.clone()];

        let mut form = AccountForm::from_config(&config);
        form.alias = "改名".into();
        let (renamed, _) = form.build_config(&existing).unwrap();
        assert_eq!(renamed.account.id, "antigravity-cli");
        assert_eq!(renamed.account.name, "CLI Antigravity");
        assert_eq!(renamed.cli_path, Some(exe.clone()));

        form.cli_path.clear();
        let (autodiscovered, _) = form.build_config(&existing).unwrap();
        assert_eq!(autodiscovered.account.id, "antigravity-cli");
        assert_eq!(autodiscovered.cli_path, None);

        let mut local = antigravity_account();
        local.cli_path = Some(exe.clone());
        let added = antigravity_connection(std::slice::from_ref(&local), None, None).unwrap();
        assert_eq!(added.cli_path, Some(exe));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn additional_opendesign_accounts_use_separate_keys_and_generated_ids() {
        let existing = [local_account(
            "opendesign",
            "opendesign",
            "OpenDesign",
            300,
            CredentialRef::LocalOpenDesign,
        )];
        let mut form = AccountForm::for_add("opendesign", &existing);
        assert_eq!(form.cred_kind, CredentialKind::WindowsCredential);
        form.cred_secret_input = "sk-amr-fixture".into();
        let error = form.build_config(&existing).unwrap_err();
        assert!(error.contains("vela_ctrl_"));
        assert!(!error.contains("sk-amr-fixture"));

        form.cred_secret_input = "vela_ctrl_fixture".into();
        let (config, secret) = form.build_config(&existing).unwrap();
        assert_eq!(config.account.id, "opendesign-2");
        assert_eq!(config.account.alias, "OpenDesign 2");
        assert!(matches!(
            config.credential,
            CredentialRef::WindowsCredential { .. }
        ));
        assert_eq!(secret.as_deref(), Some("vela_ctrl_fixture"));
    }

    #[test]
    fn renames_only_the_original_gog_label_and_keeps_its_account_id() {
        let mut configs = [local_account(
            "opencode-go",
            "opencode-go-local",
            "本机 OpenCode Go",
            300,
            CredentialRef::Environment {
                var_name: "OpenCodeGoKeyG".into(),
            },
        )];
        assert!(update_legacy_gog_label(&mut configs));
        assert_eq!(configs[0].account.id, "opencode-go-local");
        assert_eq!(configs[0].account.alias, "OpenCode GoG");

        configs[0].account.alias = "我自己的账号名称".into();
        assert!(!update_legacy_gog_label(&mut configs));
        assert_eq!(configs[0].account.alias, "我自己的账号名称");
    }

    #[test]
    fn data_modes_never_disguise_mock_as_live() {
        let mut model = Model::for_test();
        let mock_list = model.visible_accounts();
        assert_eq!(mock_list.len(), 8);
        assert!(mock_list.iter().all(|s| matches!(s.source, Source::Mock)));
        assert!(model.is_demo());

        model.demo_open = false;
        assert!(model.visible_accounts().is_empty());
        assert!(!model.is_demo());

        model.configured_configs.push(AccountConfig {
            account: Account {
                id: "od-real".into(),
                alias: "OD-Real".into(),
                name: "OpenDesign Real".into(),
                provider: "opendesign".into(),
            },
            enabled: true,
            credential: CredentialRef::None,
            harness: None,
            base_url: None,
            cli_path: None,
            poll_seconds: 300,
            ttl_seconds: 1200,
        });
        let configured = model.visible_accounts();
        assert_eq!(configured.len(), 1);
        assert!(matches!(configured[0].source, Source::Live));
        assert_eq!(configured[0].problem.as_deref(), Some("credential_missing"));
        assert!(!model.is_demo());

        model.prefs.data_mode = quota_core::config::DataMode::Mixed;
        let legacy = model.visible_accounts();
        assert_eq!(legacy.len(), 1);
        assert_eq!(legacy[0].source, Source::Live);
    }

    #[test]
    fn demo_and_widget_credit_pools_follow_single_source_of_truth() {
        let mut model = Model::for_test();
        assert_eq!(model.active_credit_pools().len(), 3);
        assert_eq!(
            model.active_credit_pools()[0].remaining_text_en.as_deref(),
            Some("$75.00")
        );
        assert_eq!(
            model.active_credit_pools()[1].remaining_text_en.as_deref(),
            Some("2,400 credits")
        );
        assert_eq!(
            model.active_credit_pools()[2].remaining_text_en.as_deref(),
            Some("3,200 credits")
        );
        // Demo mode never leaks credit rows into the floating widget.
        assert!(model.widget_credit_pools().is_empty());
        assert!(!model.has_widget_credit_pools());

        model.demo_open = false;
        let pools = demo_credit_pools_at(Utc::now(), Local::now().date_naive());
        model.set_credit_pools(pools);
        assert!(!model.grant_offline);
        assert!(!model.openai_grant_stale());
        assert_eq!(model.openai_grant.and_then(|g| g.remaining_cents), Some(7500));
        assert_eq!(model.widget_credit_pools().len(), 3);
        assert!(model.has_widget_credit_pools());
        let cols = model.next_widget_columns();
        assert_eq!(cols.credit_pools, 3);
        assert!(cols.grant);

        model.appearance.widget.show_balances = false;
        assert!(model.widget_credit_pools().is_empty());
        assert!(!model.has_widget_credit_pools());
    }

    #[test]
    fn short_names_set_clear_and_persist_without_changing_full_alias() {
        use quota_core::display::{resolve_display_items, DisplayEdit, DisplayItemId};
        use quota_storage::{AccountEdit, Storage};

        // Validation guards.
        assert_eq!(validate_short_name("   ").unwrap(), None);
        assert_eq!(validate_short_name(" MyCX ").unwrap().as_deref(), Some("MyCX"));
        assert!(validate_short_name(&"a".repeat(21)).is_err());
        assert!(validate_short_name("bad\nname").is_err());

        let dir = std::env::temp_dir().join(format!(
            "quotamochi-short-names-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut storage = Storage::open(&dir).unwrap();

        let mut model = Model::for_test();
        model.demo_open = false;

        // 1. Single-item account (Codex).
        let codex = local_account(
            "codex",
            "codex-work",
            "Work Codex",
            60,
            CredentialRef::LocalCodex,
        );
        let snap = codex.display_snapshot(None, Utc::now());
        let catalog =
            quota_adapters::display::catalog(std::slice::from_ref(&snap), &model.display_config);
        model.configured_configs.push(codex.clone());
        model.display_config = storage
            .edit_account_and_display(
                None,
                AccountEdit {
                    previous: None,
                    candidate: &codex,
                    observation: None,
                    catalog: &catalog,
                    display_edits: &[],
                    reset_history: false,
                },
                false,
            )
            .unwrap()
            .0;

        let mut form = AccountForm::from_config(&codex);
        model.populate_editor_short_names(&mut form, Some(&codex.account.id));
        assert!(form.group_short_names.is_empty());
        assert_eq!(form.short_name, "");
        assert_eq!(form.short_name_default, "Work Codex");

        form.short_name = "WCX".into();
        let edits = ShortNameEdits::from_form(&form, &codex.account.id)
            .unwrap()
            .to_display_edits(&codex.account.id, &catalog);
        assert_eq!(
            edits,
            vec![DisplayEdit::SetShortAlias {
                item: DisplayItemId::group("codex-work", "main"),
                short_alias: Some("WCX".into()),
            }]
        );
        model.display_config = storage
            .edit_account_and_display(
                None,
                AccountEdit {
                    previous: Some(&codex),
                    candidate: &codex,
                    observation: None,
                    catalog: &catalog,
                    display_edits: &edits,
                    reset_history: false,
                },
                false,
            )
            .unwrap()
            .0;

        let rows = resolve_display_items(
            std::slice::from_ref(&snap),
            &catalog,
            &model.display_config,
        );
        assert_eq!(rows[0].label(false), "Work Codex");
        assert_eq!(rows[0].label(true), "WCX");

        // Reload into editor -> shows saved short name, then clearing restores auto default.
        let mut reloaded_form = AccountForm::from_config(&codex);
        model.populate_editor_short_names(&mut reloaded_form, Some(&codex.account.id));
        assert_eq!(reloaded_form.short_name, "WCX");
        reloaded_form.short_name.clear();
        let clear_edits = ShortNameEdits::from_form(&reloaded_form, &codex.account.id)
            .unwrap()
            .to_display_edits(&codex.account.id, &catalog);
        model.display_config = storage
            .edit_account_and_display(
                None,
                AccountEdit {
                    previous: Some(&codex),
                    candidate: &codex,
                    observation: None,
                    catalog: &catalog,
                    display_edits: &clear_edits,
                    reset_history: false,
                },
                false,
            )
            .unwrap()
            .0;
        let rows = resolve_display_items(
            std::slice::from_ref(&snap),
            &catalog,
            &model.display_config,
        );
        assert_eq!(rows[0].label(false), "Work Codex");
        assert_eq!(rows[0].label(true), "Work Codex");

        // 2. Multi-group account (Antigravity Gemini & Others).
        let agy = antigravity_account();
        let agy_snap = agy.display_snapshot(None, Utc::now());
        let agy_catalog = quota_adapters::display::catalog(
            std::slice::from_ref(&agy_snap),
            &model.display_config,
        );
        model.configured_configs.push(agy.clone());
        model.display_config = storage
            .edit_account_and_display(
                None,
                AccountEdit {
                    previous: None,
                    candidate: &agy,
                    observation: None,
                    catalog: &agy_catalog,
                    display_edits: &[],
                    reset_history: false,
                },
                false,
            )
            .unwrap()
            .0;

        let mut agy_form = AccountForm::from_config(&agy);
        model.populate_editor_short_names(&mut agy_form, Some(&agy.account.id));
        assert_eq!(agy_form.group_short_names.len(), 2);
        assert_eq!(agy_form.group_short_names[0].default_short, "Agy-G");
        assert_eq!(agy_form.group_short_names[1].default_short, "Agy-O");
        agy_form.group_short_names[0].short_name = "Gem".into();
        agy_form.group_short_names[1].short_name = "Oth".into();
        let agy_edits = ShortNameEdits::from_form(&agy_form, &agy.account.id)
            .unwrap()
            .to_display_edits(&agy.account.id, &agy_catalog);
        model.display_config = storage
            .edit_account_and_display(
                None,
                AccountEdit {
                    previous: Some(&agy),
                    candidate: &agy,
                    observation: None,
                    catalog: &agy_catalog,
                    display_edits: &agy_edits,
                    reset_history: false,
                },
                false,
            )
            .unwrap()
            .0;

        let agy_rows = resolve_display_items(
            std::slice::from_ref(&agy_snap),
            &agy_catalog,
            &model.display_config,
        );
        assert_eq!(agy_rows.len(), 2);
        assert_eq!(agy_rows[0].label(true), "Gem");
        assert_eq!(agy_rows[1].label(true), "Oth");
        assert_ne!(agy_rows[0].label(false), "Gem");
        assert_ne!(agy_rows[1].label(false), "Oth");

        drop(storage);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
