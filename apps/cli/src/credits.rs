use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Local, NaiveDate, TimeDelta, Utc};
use quota_adapters::harness::fetch_credit_pool;
use quota_core::{
    config::HarnessConfig,
    credits::{
        build_manual_snapshot_for, evaluate_pool_with_spec, format_minor, hydrate_legacy_openai,
        parse_minor, pool_descriptor, resolve_pool_spec, CreditLot, CreditPoolSnapshot,
        CreditPoolStore, CustomCreditPoolDefinition, EvaluatedCreditPool, ExpiryUrgency,
        LotExpiry, PoolFreshness, PoolSyncConfig, ResolvedPoolSpec, StoredCreditPool,
        BUILTIN_CREDIT_POOLS, CREDIT_POOL_SCHEMA_VERSION, DEFAULT_CUSTOM_POOL_POLL_SECONDS,
        DEFAULT_CUSTOM_POOL_TTL_SECONDS, OPENAI_CREDITS_POOL_ID,
    },
    dashboard::OpenaiGrant,
    query::provider_matches,
    valid_id, Unit,
};
use serde_json::{json, Value};
use tokio::task::JoinSet;

use crate::{
    commands::{notify, CommandOutput, Reload, Result},
    query::{display_width, format_table_row},
};

const STORE_FILE: &str = "credit-pools.json";
const LEGACY_GRANT_FILE: &str = "openai-grant.json";
const LEGACY_SYNC_FILE: &str = "openai-sync.json";
const MAX_CONCURRENT_POOL_REFRESH: usize = 4;
const MAX_CLOCK_SKEW_SECS: i64 = 5 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CreditsSort {
    Order,
    Expiry,
    Remaining,
}

impl CreditsSort {
    fn as_str(self) -> &'static str {
        match self {
            Self::Order => "order",
            Self::Expiry => "expiry",
            Self::Remaining => "remaining",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputFormat {
    Json,
    Table,
}

struct ListArgs {
    providers: Vec<String>,
    pools: Vec<String>,
    only_available: bool,
    strict_fresh: bool,
    refresh: bool,
    sort: CreditsSort,
    format: OutputFormat,
}

struct RecordArgs {
    pool_id: String,
    remaining: Option<String>,
    total: Option<String>,
    expires: Option<String>,
    source: Option<String>,
    scope: Option<String>,
    org: Option<String>,
    lots_json: Vec<String>,
    clear: bool,
    widget: Option<bool>,
    dry_run: bool,
}

struct PoolTemplateArgs {
    pool_id: String,
    name: String,
    provider: String,
    unit: Unit,
    scale: u8,
}

struct PoolMutateArgs {
    pool_id: String,
    name: Option<String>,
    short: Option<String>,
    provider: Option<String>,
    unit: Option<Unit>,
    scale: Option<u8>,
    deduction_order: Option<String>,
    console_url: Option<String>,
    exec: Option<String>,
    args_json: Option<String>,
    file: Option<String>,
    url: Option<String>,
    auth_header_env: Option<String>,
    clear_harness: bool,
    poll_seconds: Option<u64>,
    ttl_seconds: Option<u64>,
    widget: Option<bool>,
    dry_run: bool,
}

struct PoolRemoveArgs {
    pool_id: String,
    dry_run: bool,
}

/// Loads `credit-pools.json` (if present) and auto-hydrates legacy `openai-grant.json` +
/// `openai-sync.json` when `openai-credits` is absent. Strictly read-only: never creates
/// directories or files.
pub(crate) fn load_store(profile_dir: &Path) -> Result<CreditPoolStore> {
    let store_path = profile_dir.join(STORE_FILE);
    let mut store = match fs::read(&store_path) {
        Ok(bytes) => {
            let parsed: CreditPoolStore =
                serde_json::from_slice(&bytes).map_err(|_| "STORAGE_UNAVAILABLE")?;
            if parsed.schema_version != CREDIT_POOL_SCHEMA_VERSION {
                return Err("STORAGE_UNAVAILABLE");
            }
            for (key, entry) in &parsed.pools {
                if let Some(def) = &entry.definition {
                    if def.pool_id != *key || def.validate().is_err() {
                        return Err("STORAGE_UNAVAILABLE");
                    }
                }
                if let Some(snapshot) = &entry.snapshot {
                    snapshot.validate().map_err(|_| "STORAGE_UNAVAILABLE")?;
                }
            }
            parsed
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => CreditPoolStore::default(),
        Err(_) => return Err("STORAGE_UNAVAILABLE"),
    };

    if !store.pools.contains_key(OPENAI_CREDITS_POOL_ID) {
        let legacy_grant = fs::read(profile_dir.join(LEGACY_GRANT_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<OpenaiGrant>(&bytes).ok())
            .filter(OpenaiGrant::valid);
        let (legacy_enabled, legacy_widget) = fs::read(profile_dir.join(LEGACY_SYNC_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .map(|val| {
                (
                    val.get("enabled").and_then(Value::as_bool),
                    val.get("widget").and_then(Value::as_bool),
                )
            })
            .unwrap_or((None, None));
        hydrate_legacy_openai(&mut store, legacy_grant, legacy_enabled, legacy_widget);
    }

    Ok(store)
}

/// Loads and evaluates all recorded credit pools in canonical deterministic order
/// (built-ins first, then custom pools alphabetically), using `evaluate_pool_with_spec`.
/// Strictly read-only (<1ms, zero SQLite locks, zero file writes).
pub(crate) fn load_evaluated_pools(
    profile_dir: &Path,
    now: DateTime<Utc>,
    local_today: NaiveDate,
) -> Result<Vec<EvaluatedCreditPool>> {
    let store = load_store(profile_dir)?;
    let mut evaluated = Vec::new();
    let mut visited = HashSet::<String>::new();

    for desc in BUILTIN_CREDIT_POOLS {
        if let Some(stored) = store.pools.get(desc.pool_id) {
            if let Some(snapshot) = &stored.snapshot {
                let spec = ResolvedPoolSpec::from(&desc);
                evaluated.push(evaluate_pool_with_spec(
                    &spec,
                    Some(snapshot),
                    None,
                    now,
                    local_today,
                ));
            }
            visited.insert(desc.pool_id.to_owned());
        }
    }

    for (pool_id, stored) in &store.pools {
        if visited.contains(pool_id) {
            continue;
        }
        let Some(snapshot) = &stored.snapshot else {
            continue;
        };
        if let Some(spec) = resolve_pool_spec(pool_id, &store) {
            evaluated.push(evaluate_pool_with_spec(
                &spec,
                Some(snapshot),
                None,
                now,
                local_today,
            ));
        } else {
            evaluated.push(quota_core::credits::evaluate_pool(
                pool_id,
                Some(snapshot),
                None,
                now,
                local_today,
            ));
        }
    }

    Ok(evaluated)
}

pub(crate) struct PoolRefreshRequest<'a> {
    pub providers: &'a [String],
    pub pools: &'a [String],
    pub targets: &'a [String],
    pub include_credits: bool,
    pub force: bool,
    pub max_age: Option<u64>,
    pub now: DateTime<Utc>,
}

/// Refreshes matching harness-backed custom credit pools concurrently and persists updated
/// snapshots atomically to `credit-pools.json`. Never aborts the whole query if one pool fails.
pub(crate) fn refresh_harness_credit_pools(
    profile_dir: &Path,
    req: &PoolRefreshRequest<'_>,
) -> Result<Vec<String>> {
    if !req.force && req.max_age.is_none() {
        return Ok(Vec::new());
    }
    let mut store = load_store(profile_dir)?;
    let has_explicit_selector =
        !req.providers.is_empty() || !req.pools.is_empty() || !req.targets.is_empty();
    if !req.include_credits && !has_explicit_selector {
        return Ok(Vec::new());
    }

    let mut to_refresh: Vec<(ResolvedPoolSpec, HarnessConfig)> = Vec::new();
    for (pool_id, stored) in &store.pools {
        let Some(spec) = resolve_pool_spec(pool_id, &store) else {
            continue;
        };
        let Some(harness) = spec.harness.clone() else {
            continue;
        };
        if !req.providers.is_empty()
            && !req
                .providers
                .iter()
                .any(|p| provider_matches(&spec.provider, p))
        {
            continue;
        }
        if !req.pools.is_empty()
            && !req
                .pools
                .iter()
                .any(|id| id.eq_ignore_ascii_case(&spec.pool_id))
        {
            continue;
        }
        if !req.targets.is_empty()
            && !req
                .targets
                .iter()
                .any(|sel| pool_selector_matches(&spec.pool_id, sel))
        {
            continue;
        }
        if !pool_needs_refresh(
            &spec,
            stored.snapshot.as_ref(),
            req.force,
            req.max_age,
            req.now,
        ) {
            continue;
        }
        to_refresh.push((spec, harness));
    }

    if to_refresh.is_empty() {
        return Ok(Vec::new());
    }

    let order_index: HashMap<String, usize> = to_refresh
        .iter()
        .enumerate()
        .map(|(idx, (spec, _))| (spec.pool_id.clone(), idx))
        .collect();

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "FETCH_UNAVAILABLE")?;

    let mut fetched: Vec<(String, std::result::Result<CreditPoolSnapshot, &'static str>)> =
        runtime.block_on(async {
            let mut join_set = JoinSet::new();
            let mut pending = to_refresh.into_iter();
            let mut outcomes = Vec::new();

            for (spec, harness) in pending.by_ref().take(MAX_CONCURRENT_POOL_REFRESH) {
                join_set.spawn(async move {
                    let result = fetch_credit_pool(&spec, &harness, Utc::now()).await;
                    (spec.pool_id, result)
                });
            }

            while let Some(joined) = join_set.join_next().await {
                if let Ok(pair) = joined {
                    outcomes.push(pair);
                }
                if let Some((spec, harness)) = pending.next() {
                    join_set.spawn(async move {
                        let result = fetch_credit_pool(&spec, &harness, Utc::now()).await;
                        (spec.pool_id, result)
                    });
                }
            }
            outcomes
        });

    fetched.sort_by_key(|(id, _)| order_index.get(id).copied().unwrap_or(usize::MAX));

    let mut refreshed = Vec::new();
    let mut any_saved = false;
    for (pool_id, outcome) in fetched {
        if let Ok(snapshot) = outcome {
            if let Some(entry) = store.pools.get_mut(&pool_id) {
                entry.snapshot = Some(snapshot);
                any_saved = true;
            }
            refreshed.push(pool_id);
        }
    }

    if any_saved {
        save_store(profile_dir, &store)?;
        let _ = notify(Reload::Credits);
    }

    Ok(refreshed)
}

fn pool_selector_matches(pool_id: &str, selector: &str) -> bool {
    let trimmed = selector.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.eq_ignore_ascii_case(pool_id) {
        return true;
    }
    let display_full = format!("display:{pool_id}:credits");
    if trimmed.eq_ignore_ascii_case(&display_full) {
        return true;
    }
    if trimmed.eq_ignore_ascii_case(&format!("{pool_id}:credits")) {
        return true;
    }
    if trimmed.eq_ignore_ascii_case(&format!("credit:{pool_id}")) {
        return true;
    }
    false
}

fn pool_needs_refresh(
    spec: &ResolvedPoolSpec,
    snapshot: Option<&CreditPoolSnapshot>,
    force: bool,
    max_age: Option<u64>,
    now: DateTime<Utc>,
) -> bool {
    if force {
        return true;
    }
    let Some(max_age_secs) = max_age else {
        return false;
    };
    let Some(snap) = snapshot else {
        return true;
    };
    let effective_limit = spec.ttl_seconds.min(max_age_secs);
    let age_secs = now.signed_duration_since(snap.recorded_at).num_seconds();
    let future_skew = snap.recorded_at.signed_duration_since(now).num_seconds();
    if future_skew > MAX_CLOCK_SKEW_SECS {
        return true;
    }
    i64::try_from(effective_limit).is_ok_and(|limit| age_secs > limit)
}

pub(crate) fn run_list(args: &[String]) -> Result<CommandOutput> {
    let parsed = parse_list_args(args)?;
    let profile = quota_storage::profile_dir().map_err(|_| "PROFILE_UNAVAILABLE")?;
    let initial_now = Utc::now();

    let refreshed_pools = if parsed.refresh {
        refresh_harness_credit_pools(
            &profile,
            &PoolRefreshRequest {
                providers: &parsed.providers,
                pools: &parsed.pools,
                targets: &[],
                include_credits: true,
                force: true,
                max_age: None,
                now: initial_now,
            },
        )?
    } else {
        Vec::new()
    };

    let now = Utc::now();
    let local_today = Local::now().date_naive();
    let all_pools = load_evaluated_pools(&profile, now, local_today)?;

    let mut filtered: Vec<(usize, EvaluatedCreditPool)> = all_pools
        .into_iter()
        .enumerate()
        .filter(|(_, pool)| {
            if !parsed.providers.is_empty()
                && !parsed
                    .providers
                    .iter()
                    .any(|p| provider_matches(&pool.provider, p))
            {
                return false;
            }
            if !parsed.pools.is_empty()
                && !parsed
                    .pools
                    .iter()
                    .any(|id| id.eq_ignore_ascii_case(&pool.pool_id))
            {
                return false;
            }
            true
        })
        .map(|(idx, mut pool)| {
            if parsed.strict_fresh && pool.stale {
                pool.available = false;
            }
            (idx, pool)
        })
        .filter(|(_, pool)| !parsed.only_available || pool.available)
        .collect();

    match parsed.sort {
        CreditsSort::Order => {}
        CreditsSort::Expiry => {
            filtered.sort_by(|(idx_a, a), (idx_b, b)| {
                (!a.available)
                    .cmp(&(!b.available))
                    .then_with(|| cmp_pool_expiry_asc(a, b, now))
                    .then_with(|| idx_a.cmp(idx_b))
            });
        }
        CreditsSort::Remaining => {
            filtered.sort_by(|(idx_a, a), (idx_b, b)| {
                (!a.available)
                    .cmp(&(!b.available))
                    .then_with(|| cmp_pool_remaining_desc(a, b))
                    .then_with(|| cmp_pool_expiry_asc(a, b, now))
                    .then_with(|| idx_a.cmp(idx_b))
            });
        }
    }

    let pools: Vec<EvaluatedCreditPool> = filtered.into_iter().map(|(_, p)| p).collect();
    let total = pools.len();
    let available = pools.iter().filter(|p| p.available).count();
    let unavailable = total - available;
    let stale = pools.iter().filter(|p| p.stale).count();

    match parsed.format {
        OutputFormat::Json => {
            let pools_json = serde_json::to_value(&pools).map_err(|_| "STORAGE_UNAVAILABLE")?;
            let mut body = serde_json::Map::new();
            body.insert("ok".into(), Value::Bool(true));
            body.insert("operation".into(), Value::String("credits.list".into()));
            body.insert(
                "schemaVersion".into(),
                Value::Number(CREDIT_POOL_SCHEMA_VERSION.into()),
            );
            body.insert(
                "generatedAt".into(),
                serde_json::to_value(now).map_err(|_| "STORAGE_UNAVAILABLE")?,
            );
            body.insert(
                "sort".into(),
                Value::String(parsed.sort.as_str().to_owned()),
            );
            body.insert(
                "summary".into(),
                json!({
                    "total": total,
                    "available": available,
                    "unavailable": unavailable,
                    "stale": stale,
                }),
            );
            body.insert("pools".into(), pools_json);
            if !refreshed_pools.is_empty() {
                body.insert("refreshedPools".into(), json!(refreshed_pools));
            }
            Ok(CommandOutput::Json(Value::Object(body)))
        }
        OutputFormat::Table => Ok(CommandOutput::Text(render_list_table(
            &pools,
            available,
            total,
            stale,
            parsed.strict_fresh,
            &refreshed_pools,
        ))),
    }
}

pub(crate) fn run_pool_list(args: &[String]) -> Result<CommandOutput> {
    let mut seen_single = HashSet::new();
    let mut format: Option<OutputFormat> = None;
    let mut single_line_json = false;
    let mut iter = args.iter().map(String::as_str);
    while let Some(flag) = iter.next() {
        match flag {
            "--format" => {
                ensure_unique(&mut seen_single, flag)?;
                let raw = next_value(&mut iter)?;
                format = Some(match raw {
                    "json" => OutputFormat::Json,
                    "table" => OutputFormat::Table,
                    _ => return Err("INVALID_ARGUMENT"),
                });
            }
            "--json" => {
                ensure_unique(&mut seen_single, flag)?;
                single_line_json = true;
            }
            _ => return Err("INVALID_ARGUMENT"),
        }
    }
    let format = format.unwrap_or(OutputFormat::Json);
    if single_line_json && format == OutputFormat::Table {
        return Err("INVALID_ARGUMENT");
    }

    let profile = quota_storage::profile_dir().map_err(|_| "PROFILE_UNAVAILABLE")?;
    let store = load_store(&profile)?;

    let mut entries: Vec<(ResolvedPoolSpec, bool, bool)> = Vec::new();
    for desc in BUILTIN_CREDIT_POOLS {
        let stored = store.pools.get(desc.pool_id);
        let widget = stored.is_none_or(|s| s.config.widget);
        let has_snapshot = stored.is_some_and(|s| s.snapshot.is_some());
        entries.push((ResolvedPoolSpec::from(&desc), widget, has_snapshot));
    }
    for (pool_id, stored) in &store.pools {
        if pool_descriptor(pool_id).is_some() {
            continue;
        }
        if let Some(def) = &stored.definition {
            entries.push((
                ResolvedPoolSpec::from(def),
                stored.config.widget,
                stored.snapshot.is_some(),
            ));
        }
    }

    match format {
        OutputFormat::Json => {
            let pools: Vec<Value> = entries
                .iter()
                .map(|(spec, widget, has_snapshot)| {
                    let mut obj = json!({
                        "poolId": spec.pool_id,
                        "provider": spec.provider,
                        "label": spec.label,
                        "shortLabel": spec.short_label,
                        "unit": spec.unit,
                        "scale": spec.scale,
                        "custom": spec.custom,
                        "hasHarness": spec.harness.is_some(),
                        "supportsWebSync": spec.supports_web_sync,
                        "pollSeconds": spec.poll_seconds,
                        "ttlSeconds": spec.ttl_seconds,
                        "widget": widget,
                        "hasSnapshot": has_snapshot,
                    });
                    if !spec.console_url.is_empty() {
                        obj["consoleUrl"] = Value::String(spec.console_url.clone());
                    }
                    if let Some(order) = &spec.deduction_order {
                        obj["deductionOrder"] = Value::String(order.clone());
                    }
                    obj
                })
                .collect();
            Ok(CommandOutput::Json(json!({
                "ok": true,
                "operation": "credits.pool.list",
                "schemaVersion": CREDIT_POOL_SCHEMA_VERSION,
                "pools": pools,
            })))
        }
        OutputFormat::Table => Ok(CommandOutput::Text(render_pool_list_table(&entries))),
    }
}

pub(crate) fn run_pool_template(args: &[String]) -> Result<CommandOutput> {
    let parsed = parse_pool_template_args(args)?;
    let now = Utc::now();
    let short_label: String = parsed.name.chars().take(20).collect();
    let unit_scale_factor = 10_u64.pow(u32::from(parsed.scale));
    let total_minor = 1000_u64.saturating_mul(unit_scale_factor);
    let remaining_minor = 750_u64.saturating_mul(unit_scale_factor);
    let expiry_date = (Local::now().date_naive()) + TimeDelta::days(30);

    let template = CreditPoolSnapshot {
        schema_version: CREDIT_POOL_SCHEMA_VERSION,
        pool_id: parsed.pool_id,
        provider: parsed.provider,
        label: parsed.name,
        short_label,
        organization: None,
        unit: parsed.unit,
        scale: parsed.scale,
        automatic: true,
        total_minor: Some(total_minor),
        remaining_minor: Some(remaining_minor),
        lots: vec![CreditLot {
            lot_id: Some("lot-1".into()),
            source: Some("plan_base".into()),
            scope: None,
            total_minor: Some(total_minor),
            remaining_minor,
            received_on: Some(Local::now().date_naive()),
            effective_at: None,
            expiry: LotExpiry::Date {
                date: expiry_date,
                tz_offset_minutes: None,
            },
        }],
        deduction_order: None,
        recorded_at: now,
    };
    template.validate().map_err(|_| "INVALID_ARGUMENT")?;
    let value = serde_json::to_value(template).map_err(|_| "STORAGE_UNAVAILABLE")?;
    Ok(CommandOutput::Json(value))
}

pub(crate) fn run_pool_add(args: &[String]) -> Result<CommandOutput> {
    let parsed = parse_pool_mutate_args(args, false)?;
    if pool_descriptor(&parsed.pool_id).is_some() {
        return Err("INVALID_POOL");
    }
    let name = parsed
        .name
        .as_deref()
        .map(|s| validate_text_arg(s, 96))
        .transpose()?
        .ok_or("INVALID_ARGUMENT")?;
    let short_label = match parsed.short.as_deref() {
        Some(raw) => validate_text_arg(raw, 20)?,
        None => name.chars().take(20).collect(),
    };
    let provider = match parsed.provider.as_deref() {
        Some(raw) => {
            if !valid_id(raw) {
                return Err("INVALID_PROVIDER");
            }
            raw.to_owned()
        }
        None => parsed.pool_id.clone(),
    };
    let unit = parsed.unit.unwrap_or(Unit::Credit);
    let scale = parsed.scale.unwrap_or_else(|| default_scale_for_unit(unit));
    let deduction_order = parsed
        .deduction_order
        .as_deref()
        .map(|s| validate_text_arg(s, 160))
        .transpose()?;
    let console_url = parsed
        .console_url
        .as_deref()
        .map(|s| validate_text_arg(s, 512))
        .transpose()?;
    let harness = parse_optional_pool_harness(&parsed)?;
    let poll_seconds = parsed
        .poll_seconds
        .unwrap_or(DEFAULT_CUSTOM_POOL_POLL_SECONDS);
    let ttl_seconds = parsed
        .ttl_seconds
        .unwrap_or(DEFAULT_CUSTOM_POOL_TTL_SECONDS);

    let definition = CustomCreditPoolDefinition {
        pool_id: parsed.pool_id.clone(),
        provider,
        label: name,
        short_label,
        unit,
        scale,
        console_url,
        deduction_order,
        harness: harness.clone(),
        poll_seconds,
        ttl_seconds,
    };
    definition.validate().map_err(map_pool_validation_error)?;

    let profile = quota_storage::profile_dir().map_err(|_| "PROFILE_UNAVAILABLE")?;
    let mut store = load_store(&profile)?;
    if store
        .pools
        .get(&parsed.pool_id)
        .is_some_and(|entry| entry.definition.is_some())
    {
        return Err("POOL_ALREADY_EXISTS");
    }

    let spec = ResolvedPoolSpec::from(&definition);
    let now = Utc::now();
    let local_today = Local::now().date_naive();

    let snapshot = if let (Some(h), false) = (harness.as_ref(), parsed.dry_run) {
        Some(probe_credit_pool_harness(&spec, h, now)?)
    } else {
        None
    };

    let stored = StoredCreditPool {
        config: PoolSyncConfig {
            enabled: harness.is_some(),
            widget: parsed.widget.unwrap_or(true),
            region: None,
        },
        definition: Some(definition.clone()),
        snapshot: snapshot.clone(),
    };
    store.pools.insert(parsed.pool_id.clone(), stored);

    let notified = if !parsed.dry_run {
        save_store(&profile, &store)?;
        notify(Reload::Credits)
    } else {
        false
    };

    let pool_json = match snapshot.as_ref() {
        Some(snap) => serde_json::to_value(evaluate_pool_with_spec(
            &spec,
            Some(snap),
            None,
            now,
            local_today,
        ))
        .map_err(|_| "STORAGE_UNAVAILABLE")?,
        None => Value::Null,
    };
    let def_json = serde_json::to_value(&definition).map_err(|_| "STORAGE_UNAVAILABLE")?;

    Ok(CommandOutput::Json(json!({
        "ok": true,
        "operation": "credits.pool.add",
        "changed": true,
        "dryRun": parsed.dry_run,
        "poolId": parsed.pool_id,
        "desktopNotified": notified,
        "definition": def_json,
        "pool": pool_json,
    })))
}

pub(crate) fn run_pool_update(args: &[String]) -> Result<CommandOutput> {
    let parsed = parse_pool_mutate_args(args, true)?;
    if pool_descriptor(&parsed.pool_id).is_some() {
        return Err("INVALID_POOL");
    }

    let profile = quota_storage::profile_dir().map_err(|_| "PROFILE_UNAVAILABLE")?;
    let mut store = load_store(&profile)?;
    let existing = store
        .pools
        .get(&parsed.pool_id)
        .filter(|entry| entry.definition.is_some())
        .cloned()
        .ok_or("POOL_NOT_FOUND")?;
    let mut def = existing.definition.clone().ok_or("POOL_NOT_FOUND")?;
    let mut config = existing.config.clone();
    let mut snapshot = existing.snapshot.clone();

    if let Some(raw) = parsed.name.as_deref() {
        def.label = validate_text_arg(raw, 96)?;
    }
    if let Some(raw) = parsed.short.as_deref() {
        def.short_label = validate_text_arg(raw, 20)?;
    }
    if let Some(raw) = parsed.provider.as_deref() {
        if !valid_id(raw) {
            return Err("INVALID_PROVIDER");
        }
        def.provider = raw.to_owned();
    }
    if let Some(unit) = parsed.unit {
        def.unit = unit;
    }
    if let Some(scale) = parsed.scale {
        def.scale = scale;
    }
    if let Some(raw) = parsed.deduction_order.as_deref() {
        def.deduction_order = Some(validate_text_arg(raw, 160)?);
    }
    if let Some(raw) = parsed.console_url.as_deref() {
        def.console_url = Some(validate_text_arg(raw, 512)?);
    }
    if let Some(poll) = parsed.poll_seconds {
        def.poll_seconds = poll;
    }
    if let Some(ttl) = parsed.ttl_seconds {
        def.ttl_seconds = ttl;
    }
    if let Some(widget) = parsed.widget {
        config.widget = widget;
    }

    let prev_harness = def.harness.clone();
    if parsed.clear_harness {
        def.harness = None;
        config.enabled = false;
    } else if let Some(new_harness) = parse_optional_pool_harness(&parsed)? {
        def.harness = Some(new_harness);
        config.enabled = true;
    }

    def.validate().map_err(map_pool_validation_error)?;

    let prev_def = existing.definition.as_ref().unwrap();
    let shape_changed =
        prev_def.unit != def.unit || prev_def.scale != def.scale || prev_def.provider != def.provider;
    let harness_changed = prev_harness != def.harness;

    if shape_changed {
        snapshot = None;
    }

    let spec = ResolvedPoolSpec::from(&def);
    let now = Utc::now();
    let local_today = Local::now().date_naive();

    let should_probe = def.harness.is_some() && (harness_changed || shape_changed);
    if should_probe && !parsed.dry_run {
        let probed = probe_credit_pool_harness(&spec, def.harness.as_ref().unwrap(), now)?;
        snapshot = Some(probed);
    } else if let Some(snap) = snapshot.as_mut() {
        snap.label = def.label.clone();
        snap.short_label = def.short_label.clone();
        snap.deduction_order = def.deduction_order.clone();
    }

    let updated_entry = StoredCreditPool {
        config,
        definition: Some(def.clone()),
        snapshot: snapshot.clone(),
    };
    let changed = updated_entry != existing;
    store.pools.insert(parsed.pool_id.clone(), updated_entry);

    let notified = if changed && !parsed.dry_run {
        save_store(&profile, &store)?;
        notify(Reload::Credits)
    } else {
        false
    };

    let pool_json = match snapshot.as_ref() {
        Some(snap) => serde_json::to_value(evaluate_pool_with_spec(
            &spec,
            Some(snap),
            None,
            now,
            local_today,
        ))
        .map_err(|_| "STORAGE_UNAVAILABLE")?,
        None => Value::Null,
    };
    let def_json = serde_json::to_value(&def).map_err(|_| "STORAGE_UNAVAILABLE")?;

    Ok(CommandOutput::Json(json!({
        "ok": true,
        "operation": "credits.pool.update",
        "changed": changed,
        "dryRun": parsed.dry_run,
        "poolId": parsed.pool_id,
        "desktopNotified": notified,
        "definition": def_json,
        "pool": pool_json,
    })))
}

pub(crate) fn run_pool_remove(args: &[String]) -> Result<CommandOutput> {
    let parsed = parse_pool_remove_args(args)?;
    if pool_descriptor(&parsed.pool_id).is_some() {
        return Err("INVALID_POOL");
    }

    let profile = quota_storage::profile_dir().map_err(|_| "PROFILE_UNAVAILABLE")?;
    let mut store = load_store(&profile)?;
    if !store
        .pools
        .get(&parsed.pool_id)
        .is_some_and(|entry| entry.definition.is_some())
    {
        return Err("POOL_NOT_FOUND");
    }

    store.pools.remove(&parsed.pool_id);

    let notified = if !parsed.dry_run {
        save_store(&profile, &store)?;
        notify(Reload::Credits)
    } else {
        false
    };

    Ok(CommandOutput::Json(json!({
        "ok": true,
        "operation": "credits.pool.remove",
        "changed": true,
        "dryRun": parsed.dry_run,
        "poolId": parsed.pool_id,
        "desktopNotified": notified,
    })))
}

pub(crate) fn run_record(args: &[String]) -> Result<CommandOutput> {
    let parsed = parse_record_args(args)?;
    let profile = quota_storage::profile_dir().map_err(|_| "PROFILE_UNAVAILABLE")?;
    let mut store = load_store(&profile)?;
    let spec = resolve_pool_spec(&parsed.pool_id, &store).ok_or("INVALID_POOL")?;
    let now = Utc::now();
    let local_today = Local::now().date_naive();

    if parsed.clear {
        let entry = store
            .pools
            .entry(parsed.pool_id.clone())
            .or_insert_with(StoredCreditPool::default);
        let widget_changed = parsed
            .widget
            .is_some_and(|widget| entry.config.widget != widget);
        let changed = entry.snapshot.is_some() || widget_changed;
        entry.snapshot = None;
        if let Some(widget) = parsed.widget {
            entry.config.widget = widget;
        }
        let notified = if changed && !parsed.dry_run {
            save_store(&profile, &store)?;
            notify(Reload::Credits)
        } else {
            false
        };
        return Ok(CommandOutput::Json(json!({
            "ok": true,
            "operation": "credits.record",
            "changed": changed,
            "dryRun": parsed.dry_run,
            "poolId": parsed.pool_id,
            "desktopNotified": notified,
            "pool": Value::Null,
        })));
    }

    let has_snapshot_inputs = parsed.remaining.is_some()
        || parsed.total.is_some()
        || parsed.expires.is_some()
        || parsed.source.is_some()
        || parsed.scope.is_some()
        || parsed.org.is_some()
        || !parsed.lots_json.is_empty();

    if !has_snapshot_inputs {
        let Some(widget) = parsed.widget else {
            return Err("INVALID_ARGUMENT");
        };
        let entry = store
            .pools
            .entry(parsed.pool_id.clone())
            .or_insert_with(StoredCreditPool::default);
        let changed = entry.config.widget != widget;
        entry.config.widget = widget;
        let evaluated = entry
            .snapshot
            .as_ref()
            .map(|snap| evaluate_pool_with_spec(&spec, Some(snap), None, now, local_today));
        let notified = if changed && !parsed.dry_run {
            save_store(&profile, &store)?;
            notify(Reload::Credits)
        } else {
            false
        };
        let pool_json = match evaluated {
            Some(ref eval) => serde_json::to_value(eval).map_err(|_| "STORAGE_UNAVAILABLE")?,
            None => Value::Null,
        };
        return Ok(CommandOutput::Json(json!({
            "ok": true,
            "operation": "credits.record",
            "changed": changed,
            "dryRun": parsed.dry_run,
            "poolId": parsed.pool_id,
            "desktopNotified": notified,
            "pool": pool_json,
        })));
    }

    let remaining_minor = parsed
        .remaining
        .as_deref()
        .map(|raw| parse_minor(raw, spec.scale).map_err(|_| "INVALID_ARGUMENT"))
        .transpose()?;
    let total_minor = parsed
        .total
        .as_deref()
        .map(|raw| parse_minor(raw, spec.scale).map_err(|_| "INVALID_ARGUMENT"))
        .transpose()?;

    if let (Some(rem), Some(tot)) = (remaining_minor, total_minor) {
        if rem > tot {
            return Err("INVALID_ARGUMENT");
        }
    }

    let org = parsed
        .org
        .as_deref()
        .map(|raw| validate_text_arg(raw, 64))
        .transpose()?;

    let lots = if !parsed.lots_json.is_empty() {
        if parsed.expires.is_some() || parsed.source.is_some() || parsed.scope.is_some() {
            return Err("INVALID_ARGUMENT");
        }
        let mut parsed_lots = Vec::new();
        for raw in &parsed.lots_json {
            parse_lot_json_arg(raw, spec.scale, &mut parsed_lots)?;
        }
        if parsed_lots.is_empty() {
            return Err("INVALID_ARGUMENT");
        }
        parsed_lots
    } else {
        let Some(rem) = remaining_minor else {
            return Err("INVALID_ARGUMENT");
        };
        let expires = parsed
            .expires
            .as_deref()
            .map(parse_expiry_arg)
            .transpose()?;
        let source = parsed
            .source
            .as_deref()
            .map(|raw| validate_text_arg(raw, 48))
            .transpose()?;
        let scope = parsed
            .scope
            .as_deref()
            .map(|raw| validate_text_arg(raw, 64))
            .transpose()?;

        if expires.is_some() || source.is_some() || scope.is_some() {
            let lot = CreditLot {
                lot_id: None,
                source,
                scope,
                total_minor,
                remaining_minor: rem,
                received_on: None,
                effective_at: None,
                expiry: expires.unwrap_or(LotExpiry::Unknown),
            };
            lot.validate().map_err(|_| "INVALID_ARGUMENT")?;
            vec![lot]
        } else {
            Vec::new()
        }
    };

    let snapshot = build_manual_snapshot_for(
        &spec,
        total_minor,
        remaining_minor,
        lots,
        org,
        now,
    )
    .map_err(|_| "INVALID_ARGUMENT")?;

    let entry = store
        .pools
        .entry(parsed.pool_id.clone())
        .or_insert_with(StoredCreditPool::default);
    if let Some(widget) = parsed.widget {
        entry.config.widget = widget;
    }
    entry.snapshot = Some(snapshot.clone());

    let notified = if !parsed.dry_run {
        save_store(&profile, &store)?;
        notify(Reload::Credits)
    } else {
        false
    };

    let evaluated = evaluate_pool_with_spec(&spec, Some(&snapshot), None, now, local_today);
    let pool_json = serde_json::to_value(&evaluated).map_err(|_| "STORAGE_UNAVAILABLE")?;

    Ok(CommandOutput::Json(json!({
        "ok": true,
        "operation": "credits.record",
        "changed": true,
        "dryRun": parsed.dry_run,
        "poolId": parsed.pool_id,
        "desktopNotified": notified,
        "pool": pool_json,
    })))
}

fn probe_credit_pool_harness(
    spec: &ResolvedPoolSpec,
    harness: &HarnessConfig,
    now: DateTime<Utc>,
) -> Result<CreditPoolSnapshot> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "FETCH_UNAVAILABLE")?;
    runtime
        .block_on(fetch_credit_pool(spec, harness, now))
        .map_err(|_| "FETCH_UNAVAILABLE")
}

fn default_scale_for_unit(unit: Unit) -> u8 {
    match unit {
        Unit::Usd | Unit::Cny => 2,
        Unit::Credit | Unit::Token | Unit::Request => 0,
    }
}

fn parse_unit_arg(raw: &str) -> Result<Unit> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "credit" | "credits" => Ok(Unit::Credit),
        "usd" => Ok(Unit::Usd),
        "cny" => Ok(Unit::Cny),
        "token" | "tokens" => Ok(Unit::Token),
        "request" | "requests" | "req" => Ok(Unit::Request),
        _ => Err("INVALID_ARGUMENT"),
    }
}

fn parse_optional_pool_harness(parsed: &PoolMutateArgs) -> Result<Option<HarnessConfig>> {
    let any_harness_flag = parsed.exec.is_some()
        || parsed.args_json.is_some()
        || parsed.file.is_some()
        || parsed.url.is_some()
        || parsed.auth_header_env.is_some();
    if !any_harness_flag {
        return Ok(None);
    }

    let args = parsed
        .args_json
        .as_deref()
        .map(|raw| serde_json::from_str::<Vec<String>>(raw).map_err(|_| "INVALID_HARNESS"))
        .transpose()?;
    let check_file = |raw: &str| {
        let path = PathBuf::from(raw);
        if path.is_absolute() && path.is_file() {
            Ok(path)
        } else {
            Err("INVALID_HARNESS")
        }
    };

    let transport = match (
        parsed.exec.as_deref(),
        parsed.file.as_deref(),
        parsed.url.as_deref(),
    ) {
        (Some(exe), None, None) if parsed.auth_header_env.is_none() => HarnessConfig::Cli {
            executable: check_file(exe)?,
            args: args.unwrap_or_default(),
        },
        (None, Some(path), None)
            if parsed.auth_header_env.is_none() && parsed.args_json.is_none() =>
        {
            HarnessConfig::File {
                path: check_file(path)?,
            }
        }
        (None, None, Some(url)) if parsed.args_json.is_none() && !url.contains(['@', '?', '#']) => {
            HarnessConfig::Http {
                url: url.to_owned(),
                auth_header_env: parsed.auth_header_env.clone(),
            }
        }
        _ => return Err("INVALID_HARNESS"),
    };
    Ok(Some(transport))
}

fn map_pool_validation_error(code: &'static str) -> &'static str {
    match code {
        "BUILTIN_POOL_CONFLICT" => "INVALID_POOL",
        "INVALID_HARNESS" => "INVALID_HARNESS",
        _ => "INVALID_ARGUMENT",
    }
}

fn parse_list_args(args: &[String]) -> Result<ListArgs> {
    let mut providers = Vec::new();
    let mut pools = Vec::new();
    let mut seen_single = HashSet::new();
    let mut only_available = false;
    let mut strict_fresh = false;
    let mut refresh = false;
    let mut sort = CreditsSort::Order;
    let mut format: Option<OutputFormat> = None;
    let mut single_line_json = false;

    let mut iter = args.iter().map(String::as_str);
    while let Some(flag) = iter.next() {
        match flag {
            "--provider" => {
                let raw = next_value(&mut iter)?;
                parse_id_list(raw, &mut providers, "INVALID_PROVIDER")?;
            }
            "--pool" => {
                let raw = next_value(&mut iter)?;
                parse_id_list(raw, &mut pools, "INVALID_ARGUMENT")?;
            }
            "--only-available" => {
                ensure_unique(&mut seen_single, flag)?;
                only_available = true;
            }
            "--strict-fresh" => {
                ensure_unique(&mut seen_single, flag)?;
                strict_fresh = true;
            }
            "--refresh" => {
                ensure_unique(&mut seen_single, flag)?;
                refresh = true;
            }
            "--sort" => {
                ensure_unique(&mut seen_single, flag)?;
                let raw = next_value(&mut iter)?;
                sort = match raw {
                    "order" => CreditsSort::Order,
                    "expiry" => CreditsSort::Expiry,
                    "remaining" => CreditsSort::Remaining,
                    _ => return Err("INVALID_ARGUMENT"),
                };
            }
            "--format" => {
                ensure_unique(&mut seen_single, flag)?;
                let raw = next_value(&mut iter)?;
                format = Some(match raw {
                    "json" => OutputFormat::Json,
                    "table" => OutputFormat::Table,
                    _ => return Err("INVALID_ARGUMENT"),
                });
            }
            "--json" => {
                ensure_unique(&mut seen_single, flag)?;
                single_line_json = true;
            }
            _ => return Err("INVALID_ARGUMENT"),
        }
    }

    let format = format.unwrap_or(OutputFormat::Json);
    if single_line_json && format == OutputFormat::Table {
        return Err("INVALID_ARGUMENT");
    }

    Ok(ListArgs {
        providers,
        pools,
        only_available,
        strict_fresh,
        refresh,
        sort,
        format,
    })
}

fn parse_pool_template_args(args: &[String]) -> Result<PoolTemplateArgs> {
    let mut seen_single = HashSet::new();
    let mut pool_id: Option<String> = None;
    let mut name: Option<String> = None;
    let mut provider: Option<String> = None;
    let mut unit: Option<Unit> = None;
    let mut scale: Option<u8> = None;

    let mut iter = args.iter().map(String::as_str);
    while let Some(flag) = iter.next() {
        match flag {
            "--id" => {
                ensure_unique(&mut seen_single, flag)?;
                let raw = next_value(&mut iter)?;
                if !valid_id(raw) || pool_descriptor(raw).is_some() {
                    return Err("INVALID_POOL");
                }
                pool_id = Some(raw.to_owned());
            }
            "--name" => {
                ensure_unique(&mut seen_single, flag)?;
                name = Some(validate_text_arg(next_value(&mut iter)?, 96)?);
            }
            "--provider" => {
                ensure_unique(&mut seen_single, flag)?;
                let raw = next_value(&mut iter)?;
                if !valid_id(raw) {
                    return Err("INVALID_PROVIDER");
                }
                provider = Some(raw.to_owned());
            }
            "--unit" => {
                ensure_unique(&mut seen_single, flag)?;
                unit = Some(parse_unit_arg(next_value(&mut iter)?)?);
            }
            "--scale" => {
                ensure_unique(&mut seen_single, flag)?;
                let n = next_value(&mut iter)?
                    .parse::<u8>()
                    .map_err(|_| "INVALID_ARGUMENT")?;
                if n > 9 {
                    return Err("INVALID_ARGUMENT");
                }
                scale = Some(n);
            }
            "--json" => {
                ensure_unique(&mut seen_single, flag)?;
            }
            _ => return Err("INVALID_ARGUMENT"),
        }
    }

    let pool_id = pool_id.ok_or("INVALID_ARGUMENT")?;
    let name = name.ok_or("INVALID_ARGUMENT")?;
    let provider = provider.unwrap_or_else(|| pool_id.clone());
    let unit = unit.unwrap_or(Unit::Credit);
    let scale = scale.unwrap_or_else(|| default_scale_for_unit(unit));

    Ok(PoolTemplateArgs {
        pool_id,
        name,
        provider,
        unit,
        scale,
    })
}

fn parse_pool_mutate_args(args: &[String], allow_clear_harness: bool) -> Result<PoolMutateArgs> {
    let mut seen_single = HashSet::new();
    let mut pool_id: Option<String> = None;
    let mut name: Option<String> = None;
    let mut short: Option<String> = None;
    let mut provider: Option<String> = None;
    let mut unit: Option<Unit> = None;
    let mut scale: Option<u8> = None;
    let mut deduction_order: Option<String> = None;
    let mut console_url: Option<String> = None;
    let mut exec: Option<String> = None;
    let mut args_json: Option<String> = None;
    let mut file: Option<String> = None;
    let mut url: Option<String> = None;
    let mut auth_header_env: Option<String> = None;
    let mut clear_harness = false;
    let mut poll_seconds: Option<u64> = None;
    let mut ttl_seconds: Option<u64> = None;
    let mut widget: Option<bool> = None;
    let mut dry_run = false;

    let mut iter = args.iter().map(String::as_str);
    while let Some(flag) = iter.next() {
        match flag {
            "--id" => {
                ensure_unique(&mut seen_single, flag)?;
                let raw = next_value(&mut iter)?;
                if !valid_id(raw) {
                    return Err("INVALID_POOL");
                }
                pool_id = Some(raw.to_owned());
            }
            "--name" => {
                ensure_unique(&mut seen_single, flag)?;
                name = Some(next_value(&mut iter)?.to_owned());
            }
            "--short" => {
                ensure_unique(&mut seen_single, flag)?;
                short = Some(next_value(&mut iter)?.to_owned());
            }
            "--provider" => {
                ensure_unique(&mut seen_single, flag)?;
                provider = Some(next_value(&mut iter)?.to_owned());
            }
            "--unit" => {
                ensure_unique(&mut seen_single, flag)?;
                unit = Some(parse_unit_arg(next_value(&mut iter)?)?);
            }
            "--scale" => {
                ensure_unique(&mut seen_single, flag)?;
                let n = next_value(&mut iter)?
                    .parse::<u8>()
                    .map_err(|_| "INVALID_ARGUMENT")?;
                if n > 9 {
                    return Err("INVALID_ARGUMENT");
                }
                scale = Some(n);
            }
            "--deduction-order" => {
                ensure_unique(&mut seen_single, flag)?;
                deduction_order = Some(next_value(&mut iter)?.to_owned());
            }
            "--console-url" => {
                ensure_unique(&mut seen_single, flag)?;
                console_url = Some(next_value(&mut iter)?.to_owned());
            }
            "--exec" => {
                ensure_unique(&mut seen_single, flag)?;
                exec = Some(next_value(&mut iter)?.to_owned());
            }
            "--args-json" => {
                ensure_unique(&mut seen_single, flag)?;
                args_json = Some(next_value(&mut iter)?.to_owned());
            }
            "--file" => {
                ensure_unique(&mut seen_single, flag)?;
                file = Some(next_value(&mut iter)?.to_owned());
            }
            "--url" => {
                ensure_unique(&mut seen_single, flag)?;
                url = Some(next_value(&mut iter)?.to_owned());
            }
            "--auth-header-env" => {
                ensure_unique(&mut seen_single, flag)?;
                auth_header_env = Some(next_value(&mut iter)?.to_owned());
            }
            "--clear-harness" if allow_clear_harness => {
                ensure_unique(&mut seen_single, flag)?;
                clear_harness = true;
            }
            "--poll" => {
                ensure_unique(&mut seen_single, flag)?;
                poll_seconds = Some(
                    next_value(&mut iter)?
                        .parse::<u64>()
                        .map_err(|_| "INVALID_ARGUMENT")?,
                );
            }
            "--ttl" => {
                ensure_unique(&mut seen_single, flag)?;
                ttl_seconds = Some(
                    next_value(&mut iter)?
                        .parse::<u64>()
                        .map_err(|_| "INVALID_ARGUMENT")?,
                );
            }
            "--widget" => {
                ensure_unique(&mut seen_single, flag)?;
                widget = Some(match next_value(&mut iter)? {
                    "true" => true,
                    "false" => false,
                    _ => return Err("INVALID_ARGUMENT"),
                });
            }
            "--dry-run" => {
                ensure_unique(&mut seen_single, flag)?;
                dry_run = true;
            }
            "--json" => {
                ensure_unique(&mut seen_single, flag)?;
            }
            _ => return Err("INVALID_ARGUMENT"),
        }
    }

    let pool_id = pool_id.ok_or("INVALID_ARGUMENT")?;
    if clear_harness
        && (exec.is_some()
            || args_json.is_some()
            || file.is_some()
            || url.is_some()
            || auth_header_env.is_some())
    {
        return Err("INVALID_ARGUMENT");
    }

    Ok(PoolMutateArgs {
        pool_id,
        name,
        short,
        provider,
        unit,
        scale,
        deduction_order,
        console_url,
        exec,
        args_json,
        file,
        url,
        auth_header_env,
        clear_harness,
        poll_seconds,
        ttl_seconds,
        widget,
        dry_run,
    })
}

fn parse_pool_remove_args(args: &[String]) -> Result<PoolRemoveArgs> {
    let mut seen_single = HashSet::new();
    let mut pool_id: Option<String> = None;
    let mut dry_run = false;

    let mut iter = args.iter().map(String::as_str);
    while let Some(flag) = iter.next() {
        match flag {
            "--id" => {
                ensure_unique(&mut seen_single, flag)?;
                let raw = next_value(&mut iter)?;
                if !valid_id(raw) {
                    return Err("INVALID_POOL");
                }
                pool_id = Some(raw.to_owned());
            }
            "--dry-run" => {
                ensure_unique(&mut seen_single, flag)?;
                dry_run = true;
            }
            "--json" => {
                ensure_unique(&mut seen_single, flag)?;
            }
            _ => return Err("INVALID_ARGUMENT"),
        }
    }

    Ok(PoolRemoveArgs {
        pool_id: pool_id.ok_or("INVALID_ARGUMENT")?,
        dry_run,
    })
}

fn parse_record_args(args: &[String]) -> Result<RecordArgs> {
    let mut seen_single = HashSet::new();
    let mut pool_id: Option<String> = None;
    let mut remaining: Option<String> = None;
    let mut total: Option<String> = None;
    let mut expires: Option<String> = None;
    let mut source: Option<String> = None;
    let mut scope: Option<String> = None;
    let mut org: Option<String> = None;
    let mut lots_json = Vec::new();
    let mut clear = false;
    let mut widget: Option<bool> = None;
    let mut dry_run = false;

    let mut iter = args.iter().map(String::as_str);
    while let Some(flag) = iter.next() {
        match flag {
            "--pool" => {
                ensure_unique(&mut seen_single, flag)?;
                let raw = next_value(&mut iter)?;
                if !valid_id(raw) {
                    return Err("INVALID_POOL");
                }
                pool_id = Some(raw.to_owned());
            }
            "--remaining" => {
                ensure_unique(&mut seen_single, flag)?;
                remaining = Some(next_value(&mut iter)?.to_owned());
            }
            "--total" => {
                ensure_unique(&mut seen_single, flag)?;
                total = Some(next_value(&mut iter)?.to_owned());
            }
            "--expires" => {
                ensure_unique(&mut seen_single, flag)?;
                expires = Some(next_value(&mut iter)?.to_owned());
            }
            "--source" => {
                ensure_unique(&mut seen_single, flag)?;
                source = Some(next_value(&mut iter)?.to_owned());
            }
            "--scope" => {
                ensure_unique(&mut seen_single, flag)?;
                scope = Some(next_value(&mut iter)?.to_owned());
            }
            "--org" => {
                ensure_unique(&mut seen_single, flag)?;
                org = Some(next_value(&mut iter)?.to_owned());
            }
            "--lot-json" => {
                let raw = next_value(&mut iter)?;
                lots_json.push(raw.to_owned());
            }
            "--clear" => {
                ensure_unique(&mut seen_single, flag)?;
                clear = true;
            }
            "--widget" => {
                ensure_unique(&mut seen_single, flag)?;
                let raw = next_value(&mut iter)?;
                widget = Some(match raw {
                    "true" => true,
                    "false" => false,
                    _ => return Err("INVALID_ARGUMENT"),
                });
            }
            "--dry-run" => {
                ensure_unique(&mut seen_single, flag)?;
                dry_run = true;
            }
            "--json" => {
                ensure_unique(&mut seen_single, flag)?;
            }
            _ => return Err("INVALID_ARGUMENT"),
        }
    }

    let pool_id = pool_id.ok_or("INVALID_ARGUMENT")?;
    if clear
        && (remaining.is_some()
            || total.is_some()
            || expires.is_some()
            || source.is_some()
            || scope.is_some()
            || org.is_some()
            || !lots_json.is_empty())
    {
        return Err("INVALID_ARGUMENT");
    }

    Ok(RecordArgs {
        pool_id,
        remaining,
        total,
        expires,
        source,
        scope,
        org,
        lots_json,
        clear,
        widget,
        dry_run,
    })
}

fn ensure_unique<'a>(seen: &mut HashSet<&'a str>, flag: &'a str) -> Result<()> {
    if seen.insert(flag) {
        Ok(())
    } else {
        Err("INVALID_ARGUMENT")
    }
}

fn next_value<'a>(iter: &mut impl Iterator<Item = &'a str>) -> Result<&'a str> {
    iter.next()
        .filter(|arg| !arg.is_empty() && !arg.starts_with("--"))
        .ok_or("INVALID_ARGUMENT")
}

fn parse_id_list(raw: &str, out: &mut Vec<String>, err_code: &'static str) -> Result<()> {
    let mut added = false;
    for part in raw.split(',') {
        let token = part.trim();
        if token.is_empty() || !valid_id(token) {
            return Err(err_code);
        }
        if !out.iter().any(|existing| existing == token) {
            out.push(token.to_owned());
        }
        added = true;
    }
    if added {
        Ok(())
    } else {
        Err(err_code)
    }
}

fn validate_text_arg(raw: &str, max_chars: usize) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > max_chars
        || trimmed.chars().any(char::is_control)
    {
        return Err("INVALID_ARGUMENT");
    }
    Ok(trimmed.to_owned())
}

fn parse_expiry_arg(raw: &str) -> Result<LotExpiry> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("perpetual") {
        return Ok(LotExpiry::Perpetual);
    }
    if let Ok(date) = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        return Ok(LotExpiry::Date {
            date,
            tz_offset_minutes: None,
        });
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Ok(LotExpiry::At {
            at: dt.with_timezone(&Utc),
        });
    }
    Err("INVALID_ARGUMENT")
}

fn parse_lot_json_arg(raw: &str, scale: u8, out: &mut Vec<CreditLot>) -> Result<()> {
    let value: Value = serde_json::from_str(raw).map_err(|_| "INVALID_ARGUMENT")?;
    match value {
        Value::Object(map) => out.push(parse_lot_object(&map, scale)?),
        Value::Array(items) => {
            for item in items {
                let Value::Object(map) = item else {
                    return Err("INVALID_ARGUMENT");
                };
                out.push(parse_lot_object(&map, scale)?);
            }
        }
        _ => return Err("INVALID_ARGUMENT"),
    }
    Ok(())
}

fn parse_lot_object(map: &serde_json::Map<String, Value>, scale: u8) -> Result<CreditLot> {
    const ALLOWED_KEYS: &[&str] = &[
        "lotId",
        "source",
        "scope",
        "remaining",
        "remainingMinor",
        "total",
        "totalMinor",
        "receivedOn",
        "effectiveAt",
        "expiresOn",
        "expiresAt",
        "tzOffsetMinutes",
        "perpetual",
        "expiry",
    ];
    if map.keys().any(|k| !ALLOWED_KEYS.contains(&k.as_str())) {
        return Err("INVALID_ARGUMENT");
    }

    let remaining_minor = match (map.get("remaining"), map.get("remainingMinor")) {
        (Some(val), None) => parse_json_amount(val, scale)?,
        (None, Some(val)) => val.as_u64().ok_or("INVALID_ARGUMENT")?,
        _ => return Err("INVALID_ARGUMENT"),
    };

    let total_minor = match (map.get("total"), map.get("totalMinor")) {
        (Some(val), None) => Some(parse_json_amount(val, scale)?),
        (None, Some(val)) => Some(val.as_u64().ok_or("INVALID_ARGUMENT")?),
        (None, None) => None,
        (Some(_), Some(_)) => return Err("INVALID_ARGUMENT"),
    };

    let lot_id = opt_json_text(map, "lotId", 64)?;
    let source = opt_json_text(map, "source", 48)?;
    let scope = opt_json_text(map, "scope", 64)?;

    let received_on = match map.get("receivedOn") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            Some(NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").map_err(|_| "INVALID_ARGUMENT")?)
        }
        _ => return Err("INVALID_ARGUMENT"),
    };

    let effective_at = match map.get("effectiveAt") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(
            DateTime::parse_from_rfc3339(s.trim())
                .map_err(|_| "INVALID_ARGUMENT")?
                .with_timezone(&Utc),
        ),
        _ => return Err("INVALID_ARGUMENT"),
    };

    let tz_offset_minutes = match map.get("tzOffsetMinutes") {
        None | Some(Value::Null) => None,
        Some(val) => {
            let n = val.as_i64().ok_or("INVALID_ARGUMENT")?;
            let offset = i32::try_from(n).map_err(|_| "INVALID_ARGUMENT")?;
            Some(offset)
        }
    };

    let has_expiry_obj = map.get("expiry").is_some_and(|v| !v.is_null());
    let has_expires_on = map.get("expiresOn").is_some_and(|v| !v.is_null());
    let has_expires_at = map.get("expiresAt").is_some_and(|v| !v.is_null());
    let perpetual = match map.get("perpetual") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        _ => return Err("INVALID_ARGUMENT"),
    };

    let expiry_kinds = usize::from(has_expiry_obj)
        + usize::from(has_expires_on)
        + usize::from(has_expires_at)
        + usize::from(perpetual);
    if expiry_kinds > 1 || (tz_offset_minutes.is_some() && !has_expires_on) {
        return Err("INVALID_ARGUMENT");
    }

    let expiry = if has_expiry_obj {
        serde_json::from_value::<LotExpiry>(map["expiry"].clone()).map_err(|_| "INVALID_ARGUMENT")?
    } else if has_expires_on {
        let s = map["expiresOn"].as_str().ok_or("INVALID_ARGUMENT")?;
        let date = NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").map_err(|_| "INVALID_ARGUMENT")?;
        LotExpiry::Date {
            date,
            tz_offset_minutes,
        }
    } else if has_expires_at {
        let s = map["expiresAt"].as_str().ok_or("INVALID_ARGUMENT")?;
        let at = DateTime::parse_from_rfc3339(s.trim())
            .map_err(|_| "INVALID_ARGUMENT")?
            .with_timezone(&Utc);
        LotExpiry::At { at }
    } else if perpetual {
        LotExpiry::Perpetual
    } else {
        LotExpiry::Unknown
    };

    let lot = CreditLot {
        lot_id,
        source,
        scope,
        total_minor,
        remaining_minor,
        received_on,
        effective_at,
        expiry,
    };
    lot.validate().map_err(|_| "INVALID_ARGUMENT")?;
    Ok(lot)
}

fn opt_json_text(
    map: &serde_json::Map<String, Value>,
    key: &str,
    max_chars: usize,
) -> Result<Option<String>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(validate_text_arg(s, max_chars)?)),
        _ => Err("INVALID_ARGUMENT"),
    }
}

fn parse_json_amount(value: &Value, scale: u8) -> Result<u64> {
    match value {
        Value::String(s) => parse_minor(s, scale).map_err(|_| "INVALID_ARGUMENT"),
        Value::Number(n) => {
            let raw = n.to_string();
            parse_minor(&raw, scale).map_err(|_| "INVALID_ARGUMENT")
        }
        _ => Err("INVALID_ARGUMENT"),
    }
}

fn save_store(profile_dir: &Path, store: &CreditPoolStore) -> Result<()> {
    fs::create_dir_all(profile_dir).map_err(|_| "STORAGE_UNAVAILABLE")?;
    let path = profile_dir.join(STORE_FILE);
    write_atomic_json(&path, store).map_err(|_| "STORAGE_UNAVAILABLE")
}

#[cfg(windows)]
fn write_atomic_json(path: &Path, store: &CreditPoolStore) -> io::Result<()> {
    quota_win::window::write_atomic(path, |file| {
        serde_json::to_writer_pretty(&mut *file, store).map_err(io::Error::other)?;
        file.sync_all()
    })
}

#[cfg(not(windows))]
fn write_atomic_json(path: &Path, store: &CreditPoolStore) -> io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let temp = path.with_file_name(format!(".credit-pools-{}-{id}.tmp", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let write_res = serde_json::to_writer_pretty(&mut file, store)
        .map_err(io::Error::other)
        .and_then(|()| file.sync_all());
    drop(file);
    match write_res.and_then(|()| fs::rename(&temp, path)) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = fs::remove_file(&temp);
            Err(err)
        }
    }
}

fn cmp_pool_expiry_asc(
    a: &EvaluatedCreditPool,
    b: &EvaluatedCreditPool,
    now: DateTime<Utc>,
) -> Ordering {
    let key_a = pool_expiry_sort_key(a, now);
    let key_b = pool_expiry_sort_key(b, now);
    key_a.cmp(&key_b)
}

fn pool_expiry_sort_key(pool: &EvaluatedCreditPool, now: DateTime<Utc>) -> (u8, i64) {
    if let Some(ne) = pool.nearest_expiry {
        match ne.expiry {
            LotExpiry::At { at } => {
                if at > now {
                    return (0, at.timestamp());
                }
            }
            LotExpiry::Date {
                date,
                tz_offset_minutes,
            } => {
                let offset_secs = i64::from(tz_offset_minutes.unwrap_or(0)) * 60;
                if let Some(end_of_day) = date.and_hms_opt(23, 59, 59) {
                    let ts = end_of_day.and_utc().timestamp() - offset_secs;
                    if ne.days_left.is_none_or(|d| d >= 0) {
                        return (0, ts);
                    }
                }
            }
            LotExpiry::Perpetual => return (1, i64::MAX),
            LotExpiry::Unknown => return (2, i64::MAX),
        }
    }
    match pool.urgency {
        ExpiryUrgency::Perpetual => (1, i64::MAX),
        ExpiryUrgency::Unknown => (2, i64::MAX),
        ExpiryUrgency::Expired | ExpiryUrgency::Exhausted => (3, i64::MAX),
        _ => (2, i64::MAX),
    }
}

fn cmp_pool_remaining_desc(a: &EvaluatedCreditPool, b: &EvaluatedCreditPool) -> Ordering {
    let norm = |pool: &EvaluatedCreditPool| -> Option<f64> {
        let minor = pool.remaining_minor?;
        Some((minor as f64) / 10_f64.powi(i32::from(pool.scale)))
    };
    match (norm(a), norm(b)) {
        (Some(va), Some(vb)) => vb.total_cmp(&va),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn render_list_table(
    pools: &[EvaluatedCreditPool],
    available: usize,
    total: usize,
    stale: usize,
    strict_fresh: bool,
    refreshed_pools: &[String],
) -> String {
    if pools.is_empty() {
        return "No matching credit pools.".to_owned();
    }

    let headers: Vec<String> = vec![
        "POOL".into(),
        "PROVIDER".into(),
        "STATE".into(),
        "REMAINING".into(),
        "NEAREST EXPIRY".into(),
        "LOTS".into(),
        "FRESHNESS".into(),
    ];
    let right_align = [false, false, false, true, false, false, false];

    let mut rows = Vec::with_capacity(pools.len());
    for pool in pools {
        rows.push(vec![
            pool.pool_id.clone(),
            pool.provider.clone(),
            format_pool_state(pool, strict_fresh),
            pool.remaining_text_en
                .clone()
                .unwrap_or_else(|| "-".into()),
            format_pool_expiry_compact(pool, false),
            format_lots_cell(pool),
            format_freshness_cell(pool.freshness).into(),
        ]);
    }

    let mut widths: Vec<usize> = headers.iter().map(|h| display_width(h)).collect();
    for row in &rows {
        for (idx, cell) in row.iter().enumerate() {
            widths[idx] = widths[idx].max(display_width(cell));
        }
    }

    let mut out = Vec::with_capacity(rows.len() + 4);
    out.push(format_table_row(&headers, &widths, &right_align));
    out.push(
        widths
            .iter()
            .map(|&w| "-".repeat(w))
            .collect::<Vec<_>>()
            .join("  "),
    );
    for row in &rows {
        out.push(format_table_row(row, &widths, &right_align));
    }

    out.push(String::new());
    let mut summary = format!("Summary: {available}/{total} available ({stale} stale)");
    if !refreshed_pools.is_empty() {
        summary.push_str(&format!(" | Refreshed: {}", refreshed_pools.join(", ")));
    }
    out.push(summary);
    out.join("\n")
}

fn render_pool_list_table(entries: &[(ResolvedPoolSpec, bool, bool)]) -> String {
    let headers: Vec<String> = vec![
        "POOL".into(),
        "PROVIDER".into(),
        "UNIT".into(),
        "SCALE".into(),
        "KIND".into(),
        "HARNESS".into(),
        "POLL".into(),
        "TTL".into(),
    ];
    let right_align = [false, false, false, true, false, false, true, true];
    let mut rows = Vec::with_capacity(entries.len());
    for (spec, _, _) in entries {
        let unit = match spec.unit {
            Unit::Usd => "USD",
            Unit::Cny => "CNY",
            Unit::Token => "token",
            Unit::Request => "request",
            Unit::Credit => "credit",
        };
        rows.push(vec![
            spec.pool_id.clone(),
            spec.provider.clone(),
            unit.into(),
            spec.scale.to_string(),
            if spec.custom { "custom" } else { "builtin" }.into(),
            if spec.harness.is_some() {
                "yes"
            } else {
                "no"
            }
            .into(),
            format!("{}s", spec.poll_seconds),
            format!("{}s", spec.ttl_seconds),
        ]);
    }

    let mut widths: Vec<usize> = headers.iter().map(|h| display_width(h)).collect();
    for row in &rows {
        for (idx, cell) in row.iter().enumerate() {
            widths[idx] = widths[idx].max(display_width(cell));
        }
    }

    let mut out = Vec::with_capacity(rows.len() + 2);
    out.push(format_table_row(&headers, &widths, &right_align));
    out.push(
        widths
            .iter()
            .map(|&w| "-".repeat(w))
            .collect::<Vec<_>>()
            .join("  "),
    );
    for row in &rows {
        out.push(format_table_row(row, &widths, &right_align));
    }
    out.join("\n")
}

pub(crate) fn format_pool_expiry_compact(pool: &EvaluatedCreditPool, with_prefix: bool) -> String {
    if let Some(ne) = pool.nearest_expiry {
        let base = match ne.expiry {
            LotExpiry::Date { date, .. } => date.format("%Y-%m-%d").to_string(),
            LotExpiry::At { at } => at.format("%Y-%m-%d %H:%MZ").to_string(),
            LotExpiry::Perpetual => return "perpetual".into(),
            LotExpiry::Unknown => return "unknown".into(),
        };
        let mut text = if with_prefix {
            format!("exp {base}")
        } else {
            base
        };
        if let Some(days) = ne.days_left {
            if days < 0 {
                text.push_str(" (expired)");
            } else if days == 0 {
                text.push_str(" (today)");
            } else {
                text.push_str(&format!(" ({days}d)"));
            }
        }
        if ne.partial {
            text.push_str(&format!(
                " ({})",
                format_minor(ne.expiring_minor, pool.scale, pool.unit, true)
            ));
        }
        return text;
    }

    match pool.urgency {
        ExpiryUrgency::Perpetual => "perpetual".into(),
        ExpiryUrgency::Expired => "expired".into(),
        ExpiryUrgency::Exhausted => "-".into(),
        _ => {
            if with_prefix {
                "exp unknown".into()
            } else {
                "unknown".into()
            }
        }
    }
}

fn format_pool_state(pool: &EvaluatedCreditPool, strict_fresh: bool) -> String {
    if pool.urgency == ExpiryUrgency::Expired
        || pool.freshness == PoolFreshness::StalePastExpiry
    {
        return "expired".into();
    }
    if pool.exhausted || pool.urgency == ExpiryUrgency::Exhausted {
        return "exhausted".into();
    }
    if !pool.available && strict_fresh && pool.stale {
        return "stale".into();
    }
    if !pool.available {
        return "unknown".into();
    }
    match pool.urgency {
        ExpiryUrgency::Urgent => {
            if pool.stale {
                "urgent(stale)".into()
            } else {
                "urgent".into()
            }
        }
        ExpiryUrgency::Soon => {
            if pool.stale {
                "soon(stale)".into()
            } else {
                "soon".into()
            }
        }
        _ => {
            if pool.stale {
                "ok(stale)".into()
            } else {
                "ok".into()
            }
        }
    }
}

fn format_lots_cell(pool: &EvaluatedCreditPool) -> String {
    if pool.lots.is_empty() {
        return "-".into();
    }
    if pool.expired_lot_count > 0 {
        format!("{} active, {} exp", pool.active_lot_count, pool.expired_lot_count)
    } else if pool.active_lot_count > 0 {
        format!("{} active", pool.active_lot_count)
    } else {
        format!("{} total", pool.lots.len())
    }
}

fn format_freshness_cell(freshness: PoolFreshness) -> &'static str {
    match freshness {
        PoolFreshness::Fresh => "fresh",
        PoolFreshness::Manual => "manual",
        PoolFreshness::StaleAge => "stale(age)",
        PoolFreshness::StaleOffline => "stale(offline)",
        PoolFreshness::StalePastExpiry => "stale(expired)",
    }
}
