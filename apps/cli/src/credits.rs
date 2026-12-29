use std::{
    cmp::Ordering,
    collections::HashSet,
    fs,
    io,
    path::Path,
};

use chrono::{DateTime, Local, NaiveDate, Utc};
use quota_core::{
    credits::{
        build_manual_snapshot, evaluate_pool, format_minor, hydrate_legacy_openai, parse_minor,
        pool_descriptor, CreditLot, CreditPoolStore, EvaluatedCreditPool, ExpiryUrgency,
        LotExpiry, PoolFreshness, StoredCreditPool, BUILTIN_CREDIT_POOLS,
        CREDIT_POOL_SCHEMA_VERSION, OPENAI_CREDITS_POOL_ID,
    },
    dashboard::OpenaiGrant,
    query::provider_matches,
    valid_id,
};
use serde_json::{json, Value};

use crate::{
    commands::{CommandOutput, Result},
    query::{display_width, format_table_row},
};

const STORE_FILE: &str = "credit-pools.json";
const LEGACY_GRANT_FILE: &str = "openai-grant.json";
const LEGACY_SYNC_FILE: &str = "openai-sync.json";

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
            for entry in parsed.pools.values() {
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

/// Loads and evaluates all recorded credit pools in canonical deterministic order.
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
                evaluated.push(evaluate_pool(
                    desc.pool_id,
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
        if let Some(snapshot) = &stored.snapshot {
            evaluated.push(evaluate_pool(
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

pub(crate) fn run_list(args: &[String]) -> Result<CommandOutput> {
    let parsed = parse_list_args(args)?;
    let profile = quota_storage::profile_dir().map_err(|_| "PROFILE_UNAVAILABLE")?;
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
            Ok(CommandOutput::Json(json!({
                "ok": true,
                "operation": "credits.list",
                "schemaVersion": CREDIT_POOL_SCHEMA_VERSION,
                "generatedAt": now,
                "sort": parsed.sort.as_str(),
                "summary": {
                    "total": total,
                    "available": available,
                    "unavailable": unavailable,
                    "stale": stale,
                },
                "pools": pools_json,
            })))
        }
        OutputFormat::Table => Ok(CommandOutput::Text(render_list_table(
            &pools,
            available,
            total,
            stale,
            parsed.strict_fresh,
        ))),
    }
}

pub(crate) fn run_record(args: &[String]) -> Result<CommandOutput> {
    let parsed = parse_record_args(args)?;
    let desc = pool_descriptor(&parsed.pool_id).ok_or("INVALID_POOL")?;
    let profile = quota_storage::profile_dir().map_err(|_| "PROFILE_UNAVAILABLE")?;
    let mut store = load_store(&profile)?;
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
        if changed && !parsed.dry_run {
            save_store(&profile, &store)?;
        }
        return Ok(CommandOutput::Json(json!({
            "ok": true,
            "operation": "credits.record",
            "changed": changed,
            "dryRun": parsed.dry_run,
            "poolId": parsed.pool_id,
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
            .map(|snap| evaluate_pool(&parsed.pool_id, Some(snap), None, now, local_today));
        if changed && !parsed.dry_run {
            save_store(&profile, &store)?;
        }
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
            "pool": pool_json,
        })));
    }

    let remaining_minor = parsed
        .remaining
        .as_deref()
        .map(|raw| parse_minor(raw, desc.scale).map_err(|_| "INVALID_ARGUMENT"))
        .transpose()?;
    let total_minor = parsed
        .total
        .as_deref()
        .map(|raw| parse_minor(raw, desc.scale).map_err(|_| "INVALID_ARGUMENT"))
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
            parse_lot_json_arg(raw, desc.scale, &mut parsed_lots)?;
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

    let snapshot = build_manual_snapshot(
        &parsed.pool_id,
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

    if !parsed.dry_run {
        save_store(&profile, &store)?;
    }

    let evaluated = evaluate_pool(&parsed.pool_id, Some(&snapshot), None, now, local_today);
    let pool_json = serde_json::to_value(&evaluated).map_err(|_| "STORAGE_UNAVAILABLE")?;

    Ok(CommandOutput::Json(json!({
        "ok": true,
        "operation": "credits.record",
        "changed": true,
        "dryRun": parsed.dry_run,
        "poolId": parsed.pool_id,
        "pool": pool_json,
    })))
}

fn parse_list_args(args: &[String]) -> Result<ListArgs> {
    let mut providers = Vec::new();
    let mut pools = Vec::new();
    let mut seen_single = HashSet::new();
    let mut only_available = false;
    let mut strict_fresh = false;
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
        sort,
        format,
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
    out.push(format!(
        "Summary: {available}/{total} available ({stale} stale)"
    ));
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
