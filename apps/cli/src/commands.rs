use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    process::ExitCode,
};

use chrono::Utc;
use quota_adapters::{antigravity, credentials, display::catalog, fetch_account, local};
use quota_core::{
    config::{AccountConfig, CredentialRef, HarnessConfig},
    display::{resolve_display_items, DisplayEdit, DisplayMetric, DisplayScope, Placement},
    format::provider_meta,
    state_machine::FetchOutcome,
    valid_id, Source,
};
use quota_storage::{AccountEdit, Storage};
use serde_json::{json, Value};

const HELP: &str = "aqd --version
aqd source discover
aqd source templates
aqd account list
aqd account add --provider PROVIDER [--id ID] [--alias NAME] [--auth local|env|credman|profile]
aqd account update --id ID [--alias NAME] [--enabled true|false] [--auth ...]
aqd quota list [--provider PROVIDER]
aqd quota query [--provider LIST] [--account LIST] [--target LIST] [--windows 5h,1w|all] [--only-available] [--strict-fresh] [--include-balances] [--include-credits] [--sort order|reset|remaining] [--sort-window 5h|1w|1m] [--max-age SECONDS] [--refresh] [--format json|table]
aqd credits list [--provider LIST] [--pool LIST] [--only-available] [--strict-fresh] [--sort order|expiry|remaining] [--format json|table]
aqd credits record --pool POOL_ID [--remaining AMOUNT] [--total AMOUNT] [--expires YYYY-MM-DD] [--source SOURCE] [--scope SCOPE] [--org NAME] [--lot-json JSON] [--clear] [--widget true|false]
aqd harness add --id ID --name NAME (--exec EXE | --file FILE | --url URL)
aqd harness update --id ID [--name NAME] [--exec EXE | --file FILE | --url URL]
aqd harness template --id ID --name NAME [--provider ID]
aqd display group list [--account ID]
aqd display order
aqd display show|hide --item ID [--in widget]
aqd display move --item ID (--before ID | --after ID)

Use --key-env NAME with env and --profile PATH with a Codex profile.
Use --cli-path PATH with Codex or Antigravity, or auto to restore discovery.
Use source templates --json for external provider examples and the snapshot contract.
The credman option is available on Windows.
Use --json for one line. Mutations accept --dry-run and --if-revision N.";

pub(crate) type Result<T> = std::result::Result<T, &'static str>;

pub(crate) enum CommandOutput {
    Json(Value),
    Text(String),
}

struct Options<'a> {
    flags: HashSet<&'a str>,
    values: HashMap<&'a str, &'a str>,
}

impl<'a> Options<'a> {
    fn parse(args: &'a [String], allowed: &[&str], mutation: bool) -> Result<Self> {
        let mut options = Self {
            flags: HashSet::new(),
            values: HashMap::new(),
        };
        let mut args = args.iter().map(String::as_str);
        while let Some(flag) = args.next() {
            if flag == "--json" || (mutation && flag == "--dry-run") {
                if !options.flags.insert(flag) {
                    return Err("INVALID_ARGUMENT");
                }
            } else if allowed.contains(&flag) || (mutation && flag == "--if-revision") {
                let value = args
                    .next()
                    .filter(|arg| !arg.is_empty() && !arg.starts_with("--"))
                    .ok_or("INVALID_ARGUMENT")?;
                if options.values.insert(flag, value).is_some() {
                    return Err("INVALID_ARGUMENT");
                }
            } else {
                return Err("INVALID_ARGUMENT");
            }
        }
        Ok(options)
    }

    fn get(&self, name: &str) -> Option<&'a str> {
        self.values.get(name).copied()
    }

    fn require(&self, name: &str) -> Result<&'a str> {
        self.get(name).ok_or("INVALID_ARGUMENT")
    }

    fn dry_run(&self) -> bool {
        self.flags.contains("--dry-run")
    }

    fn revision(&self) -> Result<Option<u64>> {
        self.get("--if-revision")
            .map(|raw| {
                raw.parse::<u64>()
                    .ok()
                    .filter(|n| (1..=9_007_199_254_740_991).contains(n))
                    .ok_or("INVALID_REVISION")
            })
            .transpose()
    }
}

pub fn run() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args == ["--version"] {
        println!("aqd {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    #[cfg(windows)]
    if args == ["--uninstall-cleanup"] {
        return match crate::uninstall::clean() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    if args.is_empty() || args.as_slice() == ["--help"] {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    match execute(&args) {
        Ok(CommandOutput::Json(output)) => {
            if args.iter().any(|arg| arg == "--json") {
                println!("{output}");
            } else {
                println!("{output:#}");
            }
            ExitCode::SUCCESS
        }
        Ok(CommandOutput::Text(text)) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(code) => {
            let output = json!({
                "ok":false, "changed":false, "error":{"code":code,"message":message(code)}
            });
            if args.iter().any(|arg| arg == "--json") {
                println!("{output}");
            } else {
                println!("{output:#}");
            }
            ExitCode::FAILURE
        }
    }
}

fn execute(args: &[String]) -> Result<CommandOutput> {
    let split = args
        .iter()
        .position(|arg| arg.starts_with("--"))
        .unwrap_or(args.len());
    let verb: Vec<_> = args[..split].iter().map(String::as_str).collect();
    if verb.as_slice() == ["quota", "query"] {
        return crate::query::run(&args[split..]);
    }
    if verb.as_slice() == ["credits", "list"] {
        return crate::credits::run_list(&args[split..]);
    }
    if verb.as_slice() == ["credits", "record"] {
        return crate::credits::run_record(&args[split..]);
    }
    execute_legacy(&verb, &args[split..]).map(CommandOutput::Json)
}

fn execute_legacy(verb: &[&str], flag_args: &[String]) -> Result<Value> {
    let (allowed, mutation): (&[&str], bool) = match verb {
        ["source", "discover" | "templates"] | ["account", "list"] | ["display", "order"] => {
            (&[], false)
        }
        ["harness", "template"] => (&["--id", "--name", "--provider"], false),
        ["quota", "list"] => (&["--provider"], false),
        ["display", "group", "list"] => (&["--account"], false),
        ["display", "show" | "hide"] => (&["--item", "--in"], true),
        ["display", "move"] => (&["--item", "--before", "--after"], true),
        ["account", "add"] => (
            &[
                "--provider",
                "--id",
                "--alias",
                "--auth",
                "--key-env",
                "--profile",
                "--cli-path",
            ],
            true,
        ),
        ["account", "update"] => (
            &[
                "--id",
                "--alias",
                "--enabled",
                "--auth",
                "--key-env",
                "--profile",
                "--cli-path",
            ],
            true,
        ),
        ["harness", "add" | "update"] => (
            &[
                "--id",
                "--name",
                "--provider",
                "--template",
                "--exec",
                "--args-json",
                "--file",
                "--url",
                "--auth-header-env",
                "--protocol",
                "--timeout",
            ],
            true,
        ),
        _ => return Err("INVALID_COMMAND"),
    };
    let opts = Options::parse(flag_args, allowed, mutation)?;
    if verb == ["source", "templates"] {
        return Ok(source_templates());
    }
    if verb == ["harness", "template"] {
        let account = harness_identity(&opts)?;
        account.account.validate().map_err(|_| "INVALID_ACCOUNT")?;
        let mut template = account.display_snapshot(None, Utc::now());
        template.source = Source::Harness;
        return serde_json::to_value(template).map_err(|_| "INVALID_HARNESS");
    }
    let expected = opts.revision()?;
    let profile = quota_storage::profile_dir().map_err(|_| "PROFILE_UNAVAILABLE")?;
    let mut storage = Storage::open(&profile).map_err(storage_error)?;
    let accounts = storage.account_configs().map_err(storage_error)?;
    if verb == ["source", "discover"] {
        let mut sources: Vec<_> = local::discover_local_accounts(&accounts).iter().map(|cfg| {
            json!({"provider":cfg.account.provider,"suggestedId":cfg.account.id,"state":"available"})
        }).collect();
        if antigravity::locate_binary(None).is_some() {
            sources.push(json!({"provider":"antigravity","suggestedId":antigravity::LOCAL_ACCOUNT_ID,"state":"installed"}));
        }
        return Ok(json!({"ok":true,"operation":"source.discover","sources":sources}));
    }
    if verb == ["quota", "list"] {
        let provider = opts.get("--provider");
        if provider.is_some_and(|id| !valid_id(id)) {
            return Err("INVALID_PROVIDER");
        }
        let cached = storage.snapshots().map_err(storage_error)?;
        let now = Utc::now();
        let accounts: Vec<_> = accounts
            .iter()
            .filter(|cfg| provider.is_none_or(|id| id == cfg.account.provider.as_str()))
            .map(|cfg| {
                let snapshot = cfg
                    .display_snapshot(cached.iter().find(|s| s.account.id == cfg.account.id), now);
                json!({
                    "id": cfg.account.id,
                    "alias": cfg.account.alias,
                    "provider": cfg.account.provider,
                    "enabled": cfg.enabled,
                    "status": snapshot.status,
                    "observedAt": snapshot.observed_at,
                    "meters": snapshot.meters,
                })
            })
            .collect();
        return Ok(json!({"ok":true,"operation":"quota.list","accounts":accounts}));
    }

    let mut display = storage
        .display_config()
        .map_err(storage_error)?
        .unwrap_or_default();
    let cached: HashMap<_, _> = storage
        .snapshots()
        .map_err(storage_error)?
        .into_iter()
        .map(|snap| (snap.account.id.clone(), snap))
        .collect();
    let now = Utc::now();
    let snapshots: Vec<_> = accounts
        .iter()
        .map(|cfg| cfg.display_snapshot(cached.get(&cfg.account.id), now))
        .collect();
    let definitions = catalog(&snapshots, &display);
    if opts.dry_run() || (mutation && verb[0] != "display") {
        display.reconcile(&definitions);
    } else {
        display = storage
            .reconcile_display(&definitions)
            .map_err(storage_error)?;
    }
    if expected.is_some_and(|revision| revision != display.revision) {
        return Err("DISPLAY_REVISION_CONFLICT");
    }
    let operation = verb.join(".");
    if !mutation {
        let rows = resolve_display_items(&snapshots, &definitions, &display);
        if operation == "account.list" {
            let mut ordered = accounts.iter().collect::<Vec<_>>();
            ordered.sort_by_key(|cfg| {
                rows.iter()
                    .position(|r| r.snapshot.account.id == cfg.account.id)
                    .unwrap_or(usize::MAX)
            });
            let accounts: Vec<_> = ordered.iter().map(|cfg| json!({
                "id":cfg.account.id,"provider":cfg.account.provider,"alias":cfg.account.alias,"enabled":cfg.enabled
            })).collect();
            return Ok(
                json!({"ok":true,"operation":operation,"revision":display.revision,"accounts":accounts}),
            );
        }
        let groups = operation == "display.group.list";
        let items: Vec<_> = rows
            .iter()
            .filter(|row| {
                (!groups || matches!(row.item.metric, DisplayMetric::Group { .. }))
                    && opts
                        .get("--account")
                        .is_none_or(|id| id == row.snapshot.account.id)
            })
            .map(|row| {
                json!({
                    "id":row.item.id,"accountId":row.snapshot.account.id,"label":row.label(false),
                    "enabled":row.selection.enabled,"widgetEnabled":row.selection.widget_enabled,
                    "status":row.snapshot.status,"metric":row.item.metric
                })
            })
            .collect();
        return Ok(
            json!({"ok":true,"operation":operation,"revision":display.revision,"items":items}),
        );
    }

    if verb[0] == "display" {
        let item = opts.require("--item")?.parse()?;
        let edit = if operation == "display.move" {
            let (anchor, placement) = match (opts.get("--before"), opts.get("--after")) {
                (Some(id), None) => (id.parse()?, Placement::Before),
                (None, Some(id)) => (id.parse()?, Placement::After),
                _ => return Err("INVALID_ARGUMENT"),
            };
            DisplayEdit::Move {
                item,
                anchor,
                placement,
            }
        } else {
            let scope = match opts.get("--in") {
                Some("widget") => DisplayScope::Widget,
                None => DisplayScope::Global,
                _ => return Err("INVALID_ARGUMENT"),
            };
            DisplayEdit::SetEnabled {
                item,
                scope,
                enabled: operation == "display.show",
            }
        };
        let (new, changed) = if opts.dry_run() {
            let changed = display.apply(&edit)?;
            if changed {
                display.next_revision()?;
            }
            (display, changed)
        } else {
            storage
                .edit_display(Some(display.revision), &edit, false)
                .map_err(storage_error)?
        };
        let id = opts.require("--item")?;
        let position = new
            .items
            .iter()
            .position(|entry| entry.id.as_str() == id)
            .map(|i| i + 1);
        let notified = changed && !opts.dry_run() && notify(Reload::Display);
        return Ok(json!({
            "ok":true,"operation":operation,"changed":changed,"dryRun":opts.dry_run(),
            "revision":new.revision,"itemId":id,"position":position,"desktopNotified":notified
        }));
    }

    let (config, previous) = match operation.as_str() {
        "harness.add" => {
            let mut config = harness_identity(&opts)?;
            config.harness = Some(harness_transport(&opts)?);
            (config, None)
        }
        "harness.update" => {
            let id = opts.require("--id")?;
            let current = accounts
                .iter()
                .find(|cfg| cfg.account.id == id && cfg.harness.is_some())
                .ok_or("ACCOUNT_NOT_FOUND")?;
            if opts
                .get("--provider")
                .is_some_and(|provider| provider != current.account.provider)
            {
                return Err("INVALID_PROVIDER");
            }
            let mut changed = current.clone();
            if let Some(name) = opts.get("--name") {
                changed.account.name = name.into();
                changed.account.alias = name.chars().take(20).collect();
            }
            if [
                "--exec",
                "--file",
                "--url",
                "--auth-header-env",
                "--args-json",
                "--template",
                "--protocol",
                "--timeout",
            ]
            .iter()
            .any(|flag| opts.get(flag).is_some())
            {
                changed.harness = Some(harness_transport(&opts)?);
            }
            (changed, Some(current))
        }
        "account.add" => (add_account(&opts, &accounts)?, None),
        _ => {
            let id = opts.require("--id")?;
            let current = accounts
                .iter()
                .find(|cfg| cfg.account.id == id)
                .ok_or("ACCOUNT_NOT_FOUND")?;
            let mut changed = current.clone();
            if let Some(alias) = opts.get("--alias") {
                changed.account.alias = alias.into();
            }
            if let Some(enabled) = opts.get("--enabled") {
                changed.enabled = enabled.parse().map_err(|_| "INVALID_ARGUMENT")?;
            }
            if ["--auth", "--key-env", "--profile"]
                .iter()
                .any(|flag| opts.get(flag).is_some())
            {
                changed.credential = auth(&opts, &changed.account.provider, id)?;
            }
            if let Some(path) = opts.get("--cli-path") {
                changed.cli_path = cli_path(&changed.account.provider, path)?;
            }
            (changed, Some(current))
        }
    };
    config.account.validate().map_err(|_| "INVALID_ACCOUNT")?;
    if previous.is_none()
        && accounts
            .iter()
            .any(|cfg| cfg.account.id == config.account.id)
    {
        return Err("ACCOUNT_ALREADY_EXISTS");
    }
    let probe = config.enabled
        && previous.is_none_or(|old| {
            old.credential != config.credential
                || old.cli_path != config.cli_path
                || old.harness != config.harness
                || !old.enabled
        });
    let observation = if probe && !opts.dry_run() {
        let mut configs: Vec<_> = accounts
            .iter()
            .filter(|cfg| cfg.account.id != config.account.id)
            .cloned()
            .collect();
        configs.push(config.clone());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "FETCH_UNAVAILABLE")?;
        match runtime.block_on(fetch_account(&config, &configs, None)) {
            FetchOutcome::Success(observation) => Some(observation),
            FetchOutcome::AuthExpired { .. } => return Err("ACCOUNT_AUTH_FAILED"),
            _ => return Err("FETCH_UNAVAILABLE"),
        }
    } else {
        None
    };
    let cached_observation = (!probe).then(|| cached.get(&config.account.id)).flatten();
    let snapshot = config.display_snapshot(observation.as_ref().or(cached_observation), Utc::now());
    let descriptions = catalog(&[snapshot], &display);
    let edit = AccountEdit {
        previous,
        candidate: &config,
        observation: observation.as_ref(),
        catalog: &descriptions,
        reset_history: false,
    };
    let (new, changed) = storage
        .edit_account_and_display(expected, edit, opts.dry_run())
        .map_err(storage_error)?;
    let notified = changed && !opts.dry_run() && notify(Reload::Accounts);
    Ok(json!({
        "ok":true,"operation":operation,"changed":changed,"dryRun":opts.dry_run(),
        "revision":new.revision,"accountId":config.account.id,"desktopNotified":notified
    }))
}

fn add_account(opts: &Options<'_>, existing: &[AccountConfig]) -> Result<AccountConfig> {
    let provider = opts.require("--provider")?;
    if !local::BUILTIN_PROVIDERS.contains(&provider) {
        return Err("INVALID_PROVIDER");
    }
    let tool = opts
        .get("--cli-path")
        .map(|path| cli_path(provider, path))
        .transpose()?
        .flatten();
    let local_auth = opts.get("--auth").unwrap_or("local") == "local"
        && opts.get("--key-env").is_none()
        && opts.get("--profile").is_none();
    if local_auth {
        let mut config = if provider == antigravity::PROVIDER {
            if antigravity::locate_binary(tool.as_deref()).is_none() {
                return Err("ACCOUNT_AUTH_FAILED");
            }
            local::antigravity_account()
        } else if provider == "codex" && tool.is_some() {
            if existing
                .iter()
                .any(|cfg| cfg.credential == CredentialRef::LocalCodex && cfg.harness.is_none())
            {
                return Err("ACCOUNT_ALREADY_EXISTS");
            }
            local::local_account(
                "codex",
                "codex-local",
                "Codex",
                600,
                CredentialRef::LocalCodex,
            )
        } else {
            local::discover_local_accounts(existing)
                .into_iter()
                .find(|cfg| cfg.account.provider == provider)
                .ok_or("ACCOUNT_AUTH_FAILED")?
        };
        if let Some(id) = opts.get("--id") {
            config.account.id = id.into();
        }
        if let Some(alias) = opts.get("--alias") {
            config.account.alias = alias.into();
        }
        config.cli_path = tool;
        return Ok(config);
    }
    let id = opts.get("--id").map(str::to_owned).unwrap_or_else(|| {
        (1..)
            .map(|n| format!("{provider}-{n}"))
            .find(|id| existing.iter().all(|cfg| cfg.account.id != *id))
            .unwrap()
    });
    let title = provider_meta(provider).name;
    let mut config = local::local_account(
        provider,
        &id,
        opts.get("--alias").unwrap_or(&title),
        0,
        auth(opts, provider, &id)?,
    );
    config.cli_path = tool;
    Ok(config)
}

fn cli_path(provider: &str, value: &str) -> Result<Option<PathBuf>> {
    let lookup = match provider {
        "codex" => quota_adapters::codex::locate_binary,
        antigravity::PROVIDER => antigravity::locate_binary,
        _ => return Err("INVALID_CLI_PATH"),
    };
    if value == "auto" {
        return Ok(None);
    }
    let path = PathBuf::from(value);
    if !path.is_absolute() || lookup(Some(&path)).is_none() {
        return Err("INVALID_CLI_PATH");
    }
    Ok(Some(path))
}

fn auth(opts: &Options<'_>, provider: &str, id: &str) -> Result<CredentialRef> {
    let var = opts.get("--key-env");
    let path = opts.get("--profile");
    let mode = opts
        .get("--auth")
        .unwrap_or(if var.is_some() { "env" } else { "profile" });
    match (mode, provider, var, path) {
        ("env", _, Some(name), None) => Ok(CredentialRef::Environment {
            var_name: name.into(),
        }),
        ("profile", "codex", None, Some(path)) if PathBuf::from(path).is_absolute() => {
            Ok(CredentialRef::ProfilePath { path: path.into() })
        }
        ("credman", _, None, None) if cfg!(windows) => Ok(CredentialRef::WindowsCredential {
            target: credentials::credential_target(provider, id).map_err(|_| "INVALID_AUTH")?,
        }),
        ("local", "codex", None, None) => Ok(CredentialRef::LocalCodex),
        ("local", "opencode-go", None, None) => Ok(CredentialRef::LocalOpenCodeGo),
        ("local", "opendesign", None, None) => Ok(CredentialRef::LocalOpenDesign),
        ("local", antigravity::PROVIDER, None, None) => Ok(CredentialRef::None),
        _ => Err("INVALID_AUTH"),
    }
}

fn harness_identity(opts: &Options<'_>) -> Result<AccountConfig> {
    let id = opts.require("--id")?;
    let name = opts.require("--name")?;
    let provider = opts.get("--provider").unwrap_or("harness");
    if !valid_id(provider) || local::BUILTIN_PROVIDERS.contains(&provider) {
        return Err("INVALID_PROVIDER");
    }
    let alias: String = name.chars().take(20).collect();
    let mut config = local::local_account(provider, id, &alias, 300, CredentialRef::None);
    config.account.name = name.into();
    Ok(config)
}

fn harness_transport(opts: &Options<'_>) -> Result<HarnessConfig> {
    if opts
        .get("--protocol")
        .is_some_and(|protocol| protocol != "quota-snapshot-v1")
        || opts
            .get("--timeout")
            .is_some_and(|timeout| timeout != "10s")
    {
        return Err("INVALID_HARNESS");
    }
    let auth_env = opts.get("--auth-header-env");
    let args = opts
        .get("--args-json")
        .map(|raw| serde_json::from_str::<Vec<String>>(raw).map_err(|_| "INVALID_HARNESS"))
        .transpose()?;
    let file = |arg: &str| {
        let path = PathBuf::from(arg);
        if path.is_absolute() && path.is_file() {
            Ok(path)
        } else {
            Err("INVALID_HARNESS")
        }
    };
    let (template, transport) = match (opts.get("--exec"), opts.get("--file"), opts.get("--url")) {
        (Some(exe), None, None) if auth_env.is_none() => (
            "command",
            HarnessConfig::Cli {
                executable: file(exe)?,
                args: args.unwrap_or_default(),
            },
        ),
        (None, Some(path), None) if auth_env.is_none() && args.is_none() => {
            ("file", HarnessConfig::File { path: file(path)? })
        }
        (None, None, Some(url)) if args.is_none() && !url.contains(['@', '?', '#']) => (
            "http",
            HarnessConfig::Http {
                url: url.into(),
                auth_header_env: auth_env.map(str::to_owned),
            },
        ),
        _ => return Err("INVALID_HARNESS"),
    };
    if opts
        .get("--template")
        .is_some_and(|expected| expected != template)
    {
        return Err("INVALID_HARNESS");
    }
    Ok(transport)
}

fn source_templates() -> Value {
    let schema: Value = serde_json::from_str(include_str!(
        "../../../contracts/quota-snapshot.v1.schema.json"
    ))
    .expect("quota snapshot schema");
    json!({
        "ok": true,
        "operation": "source.templates",
        "builtIn": local::BUILTIN_PROVIDERS,
        "protocol": "quota-snapshot-v1",
        "schema": schema,
        "starter": ["aqd", "harness", "template", "--id", "my-ai", "--name", "My AI", "--provider", "my-provider", "--json"],
        "templates": [
            {"id":"file","arguments":["--template","file","--file","<absolute-quota.json>"]},
            {"id":"http","arguments":["--template","http","--url","https://example.com/quota"], "optional":["--auth-header-env","<ENV_NAME>"]},
            {"id":"command","arguments":["--template","command","--exec","<absolute-executable>"], "optional":["--args-json","[]"]}
        ],
        "add": ["aqd", "harness", "add", "--id", "my-ai", "--name", "My AI", "--provider", "my-provider", "--json"],
        "notes": [
            "Use an identical account.id and account.provider in the snapshot and add command.",
            "The starter snapshot has no observation. Populate meters and timestamps from real usage, then mark it healthy.",
            "Pass Authorization values by environment variable name. Keep secrets out of source URLs, arguments and snapshots."
        ]
    })
}
enum Reload {
    Accounts,
    Display,
}

#[cfg(windows)]
fn notify(reload: Reload) -> bool {
    use quota_win::ipc::{Command, Profile};
    let Ok(profile) = Profile::resolve() else {
        return false;
    };
    let command = match reload {
        Reload::Accounts => Command::ReloadAccounts,
        Reload::Display => Command::ReloadDisplay,
    };
    matches!(profile.acquire(), Ok(None)) && profile.send(&[command]).is_ok()
}

#[cfg(not(windows))]
fn notify(_: Reload) -> bool {
    false
}

pub(crate) fn storage_error(error: String) -> &'static str {
    match error.as_str() {
        "DISPLAY_REVISION_CONFLICT" => "DISPLAY_REVISION_CONFLICT",
        "DISPLAY_ITEM_NOT_FOUND" => "DISPLAY_ITEM_NOT_FOUND",
        "DISPLAY_ANCHOR_NOT_FOUND" => "DISPLAY_ANCHOR_NOT_FOUND",
        "ACCOUNT_ALREADY_EXISTS" => "ACCOUNT_ALREADY_EXISTS",
        "ACCOUNT_CONFLICT" => "ACCOUNT_CONFLICT",
        "invalid credential reference" => "INVALID_AUTH",
        "invalid harness credential reference" => "INVALID_HARNESS",
        "invalid CLI path" => "INVALID_CLI_PATH",
        _ => "STORAGE_UNAVAILABLE",
    }
}

fn message(code: &str) -> &'static str {
    match code {
        "DISPLAY_REVISION_CONFLICT" | "ACCOUNT_CONFLICT" => {
            "The profile changed. Read the latest revision and retry."
        }
        "DISPLAY_ITEM_NOT_FOUND" => "The display item does not exist.",
        "DISPLAY_ANCHOR_NOT_FOUND" => "The target display item does not exist.",
        "ACCOUNT_ALREADY_EXISTS" => "The account ID is already in use.",
        "ACCOUNT_NOT_FOUND" => "The account ID was not found.",
        "ACCOUNT_AUTH_FAILED" => "No authorized quota connection was found.",
        "FETCH_UNAVAILABLE" => "The quota probe failed. The configuration was kept.",
        "PROFILE_UNAVAILABLE" | "STORAGE_UNAVAILABLE" => {
            "The profile could not be opened or saved."
        }
        "INVALID_HARNESS" => {
            "Choose a supported quota protocol and a single valid file, executable or URL."
        }
        "INVALID_AUTH" => {
            "Specify a compatible credential reference. Keep the secret outside the command."
        }
        "INVALID_CLI_PATH" => {
            "Specify an installed Codex or Antigravity executable by absolute path."
        }
        "INVALID_WINDOW" => {
            "Specify a valid window subset of 5h, 1w, 1m, or all."
        }
        "INVALID_POOL" => {
            "Specify a supported credit pool ID (openai-credits, workbuddy-ai, workbuddy-cn, trae-ai-credits, trae-cn-credits)."
        }
        _ => "Check the command and required options with aqd --help.",
    }
}
