use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Local, Utc};
use quota_adapters::{display::catalog, fetch_account};
use quota_core::{
    config::AccountConfig,
    credits::{EvaluatedCreditPool, ExpiryUrgency},
    display::{resolve_display_items, DisplayConfig, WindowKey},
    format::amount_text,
    query::{
        evaluate_query_with_credits, parse_window_key, AvailabilityState, QueryOptions, QuerySort,
        QuotaQueryReport, QuotaTarget, TargetKind,
    },
    state_machine::{apply_outcome, apply_staleness, FetchOutcome},
    valid_id, QuotaSnapshot, Source, Status,
};
use quota_storage::{AuditKind, Storage};
use serde_json::Value;
use tokio::task::JoinSet;

use crate::commands::{storage_error, CommandOutput, Result};

const MAX_CONCURRENT_REFRESH: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputFormat {
    Json,
    Table,
}

#[derive(Debug)]
struct QueryArgs {
    options: QueryOptions,
    max_age: Option<u64>,
    refresh: bool,
    format: OutputFormat,
}

pub(crate) fn run(args: &[String]) -> Result<CommandOutput> {
    let parsed = parse_args(args)?;
    let profile = quota_storage::profile_dir().map_err(|_| "PROFILE_UNAVAILABLE")?;
    let initial_now = Utc::now();

    let refreshed_pools = if parsed.refresh || parsed.max_age.is_some() {
        crate::credits::refresh_harness_credit_pools(
            &profile,
            &crate::credits::PoolRefreshRequest {
                providers: &parsed.options.providers,
                pools: &parsed.options.accounts,
                targets: &parsed.options.targets,
                include_credits: parsed.options.include_credits,
                force: parsed.refresh,
                max_age: parsed.max_age,
                now: initial_now,
            },
        )?
    } else {
        Vec::new()
    };

    let now = Utc::now();
    let local_today = Local::now().date_naive();
    let credit_pools = crate::credits::load_evaluated_pools(&profile, now, local_today)?;

    let ro_storage = Storage::open_read_only(&profile).map_err(storage_error)?;
    let Some(ro_storage) = ro_storage else {
        let report = evaluate_query_with_credits(
            &[],
            &HashMap::new(),
            &credit_pools,
            &parsed.options,
            now,
        );
        return format_output(&report, &[], &refreshed_pools, parsed.format);
    };

    let accounts = ro_storage.account_configs().map_err(storage_error)?;
    let cached_vec = ro_storage.snapshots().map_err(storage_error)?;
    let display_config = ro_storage
        .display_config()
        .map_err(storage_error)?
        .unwrap_or_default();

    let cached_map: HashMap<String, QuotaSnapshot> = cached_vec
        .into_iter()
        .map(|snap| (snap.account.id.clone(), snap))
        .collect();

    let to_refresh = if parsed.refresh || parsed.max_age.is_some() {
        select_accounts_to_refresh(
            &accounts,
            &cached_map,
            &display_config,
            &credit_pools,
            &parsed,
            now,
        )
    } else {
        Vec::new()
    };

    if to_refresh.is_empty() {
        let report = evaluate_in_memory(
            &accounts,
            &cached_map,
            &display_config,
            &credit_pools,
            &parsed.options,
            now,
        );
        return format_output(&report, &[], &refreshed_pools, parsed.format);
    }

    // Release read-only connection before performing targeted writes.
    drop(ro_storage);

    let refreshed_accounts =
        refresh_targeted_accounts(&profile, &accounts, &to_refresh)?;

    // Reload freshly persisted state (never writing display_config during query).
    let final_now = Utc::now();
    let final_today = Local::now().date_naive();
    let final_credit_pools =
        crate::credits::load_evaluated_pools(&profile, final_now, final_today)?;
    let final_storage = Storage::open_read_only(&profile).map_err(storage_error)?;
    let Some(final_storage) = final_storage else {
        let report = evaluate_query_with_credits(
            &[],
            &HashMap::new(),
            &final_credit_pools,
            &parsed.options,
            final_now,
        );
        return format_output(&report, &refreshed_accounts, &refreshed_pools, parsed.format);
    };

    let final_accounts = final_storage.account_configs().map_err(storage_error)?;
    let final_cached: HashMap<String, QuotaSnapshot> = final_storage
        .snapshots()
        .map_err(storage_error)?
        .into_iter()
        .map(|snap| (snap.account.id.clone(), snap))
        .collect();
    let final_display = final_storage
        .display_config()
        .map_err(storage_error)?
        .unwrap_or_default();

    let report = evaluate_in_memory(
        &final_accounts,
        &final_cached,
        &final_display,
        &final_credit_pools,
        &parsed.options,
        final_now,
    );
    format_output(&report, &refreshed_accounts, &refreshed_pools, parsed.format)
}

fn parse_args(args: &[String]) -> Result<QueryArgs> {
    let mut options = QueryOptions::default();
    let mut seen_single = HashSet::new();
    let mut max_age: Option<u64> = None;
    let mut refresh = false;
    let mut format: Option<OutputFormat> = None;
    let mut single_line_json = false;

    let mut iter = args.iter().map(String::as_str);
    while let Some(flag) = iter.next() {
        match flag {
            "--provider" => {
                let raw = next_value(&mut iter)?;
                parse_id_list(raw, &mut options.providers, "INVALID_PROVIDER")?;
            }
            "--account" => {
                let raw = next_value(&mut iter)?;
                parse_id_list(raw, &mut options.accounts, "INVALID_ARGUMENT")?;
            }
            "--target" => {
                let raw = next_value(&mut iter)?;
                parse_target_list(raw, &mut options.targets)?;
            }
            "--windows" => {
                ensure_unique(&mut seen_single, flag)?;
                let raw = next_raw_arg(&mut iter, "INVALID_ARGUMENT")?;
                options.windows = parse_windows_list(raw)?;
            }
            "--only-available" => {
                ensure_unique(&mut seen_single, flag)?;
                options.only_available = true;
            }
            "--strict-fresh" => {
                ensure_unique(&mut seen_single, flag)?;
                options.strict_fresh = true;
            }
            "--include-balances" => {
                ensure_unique(&mut seen_single, flag)?;
                options.include_balances = true;
            }
            "--include-credits" => {
                ensure_unique(&mut seen_single, flag)?;
                options.include_credits = true;
            }
            "--sort" => {
                ensure_unique(&mut seen_single, flag)?;
                let raw = next_value(&mut iter)?;
                options.sort = match raw {
                    "order" => QuerySort::Order,
                    "reset" => QuerySort::Reset,
                    "remaining" => QuerySort::Remaining,
                    _ => return Err("INVALID_ARGUMENT"),
                };
            }
            "--sort-window" => {
                ensure_unique(&mut seen_single, flag)?;
                let raw = next_raw_arg(&mut iter, "INVALID_ARGUMENT")?;
                let key = parse_window_key(raw).ok_or("INVALID_WINDOW")?;
                options.sort_window = Some(key);
            }
            "--max-age" => {
                ensure_unique(&mut seen_single, flag)?;
                let raw = next_value(&mut iter)?;
                let secs = raw.parse::<u64>().map_err(|_| "INVALID_ARGUMENT")?;
                max_age = Some(secs);
            }
            "--refresh" => {
                ensure_unique(&mut seen_single, flag)?;
                refresh = true;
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

    Ok(QueryArgs {
        options,
        max_age,
        refresh,
        format,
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

fn next_raw_arg<'a>(
    iter: &mut impl Iterator<Item = &'a str>,
    missing_code: &'static str,
) -> Result<&'a str> {
    iter.next()
        .filter(|arg| !arg.starts_with("--"))
        .ok_or(missing_code)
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

fn parse_target_list(raw: &str, out: &mut Vec<String>) -> Result<()> {
    let mut added = false;
    for part in raw.split(',') {
        let token = part.trim();
        if !valid_target_selector(token) {
            return Err("INVALID_ARGUMENT");
        }
        if !out
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(token))
        {
            out.push(token.to_owned());
        }
        added = true;
    }
    if added {
        Ok(())
    } else {
        Err("INVALID_ARGUMENT")
    }
}

fn valid_target_selector(token: &str) -> bool {
    if token.is_empty() || token.len() > 200 {
        return false;
    }
    let parts: Vec<&str> = token.split(':').collect();
    (1..=4).contains(&parts.len())
        && parts
            .into_iter()
            .all(|seg| !seg.is_empty() && valid_id(&seg.to_ascii_lowercase()))
}

fn parse_windows_list(raw: &str) -> Result<Vec<WindowKey>> {
    if raw.trim().is_empty() {
        return Err("INVALID_WINDOW");
    }
    let mut selected = [false; 3];
    for part in raw.split(',') {
        let token = part.trim();
        if token.is_empty() {
            return Err("INVALID_WINDOW");
        }
        if token.eq_ignore_ascii_case("all") {
            selected = [true; 3];
        } else {
            let key = parse_window_key(token).ok_or("INVALID_WINDOW")?;
            let index = match key {
                WindowKey::FiveHours => 0,
                WindowKey::Week => 1,
                WindowKey::Month => 2,
            };
            selected[index] = true;
        }
    }
    let windows: Vec<WindowKey> = WindowKey::ALL
        .into_iter()
        .enumerate()
        .filter_map(|(i, key)| selected[i].then_some(key))
        .collect();
    if windows.is_empty() {
        return Err("INVALID_WINDOW");
    }
    Ok(windows)
}

fn evaluate_in_memory(
    accounts: &[AccountConfig],
    cached: &HashMap<String, QuotaSnapshot>,
    base_display: &DisplayConfig,
    credit_pools: &[EvaluatedCreditPool],
    options: &QueryOptions,
    now: DateTime<Utc>,
) -> QuotaQueryReport {
    let snapshots: Vec<QuotaSnapshot> = accounts
        .iter()
        .map(|cfg| cfg.display_snapshot(cached.get(&cfg.account.id), now))
        .collect();
    let mut display = base_display.clone();
    let definitions = catalog(&snapshots, &display);
    // In-memory reconciliation only: never mutate SQLite display_config during quota query.
    display.reconcile(&definitions);
    let rows = resolve_display_items(&snapshots, &definitions, &display);
    let account_enabled: HashMap<String, bool> = accounts
        .iter()
        .map(|cfg| (cfg.account.id.clone(), cfg.enabled))
        .collect();
    evaluate_query_with_credits(&rows, &account_enabled, credit_pools, options, now)
}

fn select_accounts_to_refresh(
    accounts: &[AccountConfig],
    cached: &HashMap<String, QuotaSnapshot>,
    base_display: &DisplayConfig,
    credit_pools: &[EvaluatedCreditPool],
    parsed: &QueryArgs,
    now: DateTime<Utc>,
) -> Vec<AccountConfig> {
    // Evaluate with only_available=false so stale/exhausted/error matched targets are eligible for refresh.
    let mut pre_options = parsed.options.clone();
    pre_options.only_available = false;
    pre_options.sort = QuerySort::Order;
    let pre_report = evaluate_in_memory(
        accounts,
        cached,
        base_display,
        credit_pools,
        &pre_options,
        now,
    );

    let mut matched_ids = HashSet::<String>::new();
    for target in &pre_report.targets {
        matched_ids.insert(target.account_id.clone());
    }

    // Unmatched sub-target fallback: if a user explicitly targeted a scalar/sub-item whose meter
    // is not yet in the catalog (e.g., unfetched account or previously failed cold-start with
    // cached AdapterError and empty meters), match the owning account so targeted refresh can
    // probe and recover it. Freshness and enabled filtering are still enforced by needs_refresh.
    if !pre_report.unmatched_targets.is_empty() {
        for cfg in accounts {
            if !cfg.enabled {
                continue;
            }
            if !parsed.options.providers.is_empty()
                && !parsed
                    .options
                    .providers
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(&cfg.account.provider))
            {
                continue;
            }
            if !parsed.options.accounts.is_empty()
                && !parsed
                    .options
                    .accounts
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(&cfg.account.id))
            {
                continue;
            }
            if pre_report
                .unmatched_targets
                .iter()
                .any(|sel| selector_mentions_account(sel, &cfg.account.id))
            {
                matched_ids.insert(cfg.account.id.clone());
            }
        }
    }

    accounts
        .iter()
        .filter(|cfg| {
            matched_ids.contains(&cfg.account.id)
                && needs_refresh(
                    cfg,
                    cached.get(&cfg.account.id),
                    parsed.refresh,
                    parsed.max_age,
                    now,
                )
        })
        .cloned()
        .collect()
}

fn selector_mentions_account(selector: &str, account_id: &str) -> bool {
    let trimmed = selector.trim();
    if trimmed.eq_ignore_ascii_case(account_id) {
        return true;
    }
    let without_display = if trimmed
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("display:"))
    {
        &trimmed[8..]
    } else {
        trimmed
    };
    without_display
        .split(':')
        .next()
        .is_some_and(|head| head.eq_ignore_ascii_case(account_id))
}

fn needs_refresh(
    cfg: &AccountConfig,
    cached: Option<&QuotaSnapshot>,
    force: bool,
    max_age: Option<u64>,
    now: DateTime<Utc>,
) -> bool {
    if !cfg.enabled {
        return false;
    }
    if force {
        return true;
    }
    let Some(max_age_secs) = max_age else {
        return false;
    };
    let display_snap = cfg.display_snapshot(cached, now);
    if display_snap.status != Status::Healthy {
        return true;
    }
    apply_staleness(&display_snap, max_age_secs, now).is_some()
}

fn refresh_targeted_accounts(
    profile: &std::path::Path,
    all_accounts: &[AccountConfig],
    to_refresh: &[AccountConfig],
) -> Result<Vec<String>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "FETCH_UNAVAILABLE")?;

    let order_index: HashMap<String, usize> = to_refresh
        .iter()
        .enumerate()
        .map(|(idx, cfg)| (cfg.account.id.clone(), idx))
        .collect();

    let mut fetched: Vec<(AccountConfig, FetchOutcome)> = runtime.block_on(async {
        let mut join_set = JoinSet::new();
        let mut pending = to_refresh.iter().cloned();
        let mut outcomes = Vec::with_capacity(to_refresh.len());

        for cfg in pending.by_ref().take(MAX_CONCURRENT_REFRESH) {
            let configs = all_accounts.to_vec();
            join_set.spawn(async move {
                let outcome = fetch_account(&cfg, &configs, None).await;
                (cfg, outcome)
            });
        }

        while let Some(joined) = join_set.join_next().await {
            if let Ok(pair) = joined {
                outcomes.push(pair);
            }
            if let Some(cfg) = pending.next() {
                let configs = all_accounts.to_vec();
                join_set.spawn(async move {
                    let outcome = fetch_account(&cfg, &configs, None).await;
                    (cfg, outcome)
                });
            }
        }
        outcomes
    });

    fetched.sort_by_key(|(cfg, _)| {
        order_index
            .get(&cfg.account.id)
            .copied()
            .unwrap_or(usize::MAX)
    });

    // Note: Do NOT send IPC Command::ReloadAccounts or Command::Refresh to the desktop app here.
    // Verified in apps/native/src/app.rs (reload_accounts -> sync_scheduler): ReloadAccounts
    // destroys and restarts SchedulerHost (immediately re-polling EVERY enabled account and
    // wiping widget burn/heat history), while Command::Refresh triggers refresh_all(true).
    // Persisting targeted snapshots to SQLite WAL keeps the cache authoritative without
    // triggering a redundant full desktop refresh loop.
    let mut storage = Storage::open(profile).map_err(storage_error)?;
    let mut refreshed_accounts = Vec::with_capacity(fetched.len());

    for (cfg, outcome) in fetched {
        let previous = storage
            .snapshot(&cfg.account.id)
            .map_err(storage_error)?;
        let source = if cfg.harness.is_some() {
            Source::Harness
        } else {
            Source::Live
        };
        let now = Utc::now();
        let snapshot = match apply_outcome(previous.as_ref(), &cfg.account, source, outcome) {
            Ok(snapshot) => snapshot,
            Err(_) => apply_outcome(
                previous.as_ref(),
                &cfg.account,
                source,
                FetchOutcome::AdapterError {
                    code: "invalid_response".into(),
                    attempted_at: now,
                    preserve_history: true,
                },
            )
            .map_err(|_| "STORAGE_UNAVAILABLE")?,
        };
        let audit_kind = if snapshot.status == Status::Healthy {
            AuditKind::Collected
        } else {
            AuditKind::Failed
        };
        storage
            .save_poll_update(&snapshot, audit_kind, now)
            .map_err(storage_error)?;
        refreshed_accounts.push(cfg.account.id);
    }

    Ok(refreshed_accounts)
}

fn format_output(
    report: &QuotaQueryReport,
    refreshed_accounts: &[String],
    refreshed_pools: &[String],
    format: OutputFormat,
) -> Result<CommandOutput> {
    match format {
        OutputFormat::Json => {
            build_json_response(report, refreshed_accounts, refreshed_pools).map(CommandOutput::Json)
        }
        OutputFormat::Table => Ok(CommandOutput::Text(render_table(
            report,
            refreshed_accounts,
            refreshed_pools,
        ))),
    }
}

fn build_json_response(
    report: &QuotaQueryReport,
    refreshed_accounts: &[String],
    refreshed_pools: &[String],
) -> Result<Value> {
    let report_value = serde_json::to_value(report).map_err(|_| "STORAGE_UNAVAILABLE")?;
    let mut map = serde_json::Map::new();
    map.insert("ok".into(), Value::Bool(true));
    map.insert("operation".into(), Value::String("quota.query".into()));
    if let Value::Object(fields) = report_value {
        for (key, value) in fields {
            map.insert(key, value);
        }
    }
    if !refreshed_accounts.is_empty() {
        map.insert(
            "refreshedAccounts".into(),
            Value::Array(
                refreshed_accounts
                    .iter()
                    .cloned()
                    .map(Value::String)
                    .collect(),
            ),
        );
    }
    if !refreshed_pools.is_empty() {
        map.insert(
            "refreshedPools".into(),
            Value::Array(
                refreshed_pools
                    .iter()
                    .cloned()
                    .map(Value::String)
                    .collect(),
            ),
        );
    }
    Ok(Value::Object(map))
}

fn render_table(
    report: &QuotaQueryReport,
    refreshed_accounts: &[String],
    refreshed_pools: &[String],
) -> String {
    let all_refreshed: Vec<&str> = refreshed_accounts
        .iter()
        .chain(refreshed_pools.iter())
        .map(String::as_str)
        .collect();
    if report.targets.is_empty() {
        let mut lines = vec!["No matching quota targets.".to_owned()];
        if !report.unmatched_targets.is_empty() {
            lines.push(format!(
                "Unmatched targets: {}",
                report.unmatched_targets.join(", ")
            ));
        }
        if !all_refreshed.is_empty() {
            lines.push(format!("Refreshed: {}", all_refreshed.join(", ")));
        }
        return lines.join("\n");
    }

    let has_subscription = report
        .targets
        .iter()
        .any(|target| target.kind == TargetKind::Subscription);
    let has_credit_pool = report
        .targets
        .iter()
        .any(|target| target.kind == TargetKind::CreditPool);
    let show_balance_col = report.targets.iter().any(|target| {
        matches!(
            target.kind,
            TargetKind::Balance | TargetKind::CreditPool
        )
    });

    let mut headers: Vec<String> = vec!["TARGET".into(), "STATE".into()];
    let mut right_align: Vec<bool> = vec![false, false];

    if has_subscription {
        for key in &report.requested_windows {
            headers.push(key.label().to_ascii_uppercase());
            right_align.push(true);
        }
    }
    if show_balance_col {
        headers.push("BALANCE".into());
        right_align.push(true);
    }
    let timing_header = if has_subscription && has_credit_pool {
        "NEXT RESET / EXPIRY"
    } else if !has_subscription && has_credit_pool {
        "NEAREST EXPIRY"
    } else {
        "NEXT RESET / UNBLOCK"
    };
    headers.push(timing_header.into());
    right_align.push(false);
    headers.push("AGE".into());
    right_align.push(true);

    let mut rows: Vec<Vec<String>> = Vec::with_capacity(report.targets.len());
    for target in &report.targets {
        let mut row = Vec::with_capacity(headers.len());
        row.push(target.id.clone());
        row.push(format_state(target));
        if has_subscription {
            for key in &report.requested_windows {
                row.push(format_window_cell(target, *key));
            }
        }
        if show_balance_col {
            row.push(format_balance_cell(target));
        }
        row.push(format_reset_or_unblock(
            target,
            report.generated_at,
            has_subscription,
        ));
        row.push(format_age_cell(target.age_seconds));
        rows.push(row);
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

    let mut summary_parts = vec![format!(
        "Summary: {}/{} available ({} stale)",
        report.summary.available, report.summary.total, report.summary.stale
    )];
    if let Some(recommended) = &report.recommended {
        summary_parts.push(format!("Recommended: {recommended}"));
    }
    if !report.unmatched_targets.is_empty() {
        summary_parts.push(format!(
            "Unmatched: {}",
            report.unmatched_targets.join(", ")
        ));
    }
    if !all_refreshed.is_empty() {
        summary_parts.push(format!("Refreshed: {}", all_refreshed.join(", ")));
    }
    out.push(String::new());
    out.push(summary_parts.join(" | "));
    out.join("\n")
}

pub(crate) fn format_table_row(cells: &[String], widths: &[usize], right_align: &[bool]) -> String {
    let last = cells.len().saturating_sub(1);
    let mut line = String::new();
    for (idx, cell) in cells.iter().enumerate() {
        if idx > 0 {
            line.push_str("  ");
        }
        let width = widths[idx];
        let pad = width.saturating_sub(display_width(cell));
        if right_align[idx] {
            for _ in 0..pad {
                line.push(' ');
            }
            line.push_str(cell);
        } else {
            line.push_str(cell);
            if idx < last {
                for _ in 0..pad {
                    line.push(' ');
                }
            }
        }
    }
    line
}

fn format_state(target: &QuotaTarget) -> String {
    if target.kind == TargetKind::CreditPool {
        if target.availability.reason.as_deref() == Some("credits_expired") {
            return "expired".into();
        }
        if target.availability.state == AvailabilityState::Available {
            if let Some(pool) = &target.credit_pool {
                return match pool.urgency {
                    ExpiryUrgency::Urgent => {
                        if target.stale {
                            "urgent(stale)".into()
                        } else {
                            "urgent".into()
                        }
                    }
                    ExpiryUrgency::Soon => {
                        if target.stale {
                            "soon(stale)".into()
                        } else {
                            "soon".into()
                        }
                    }
                    _ => {
                        if target.stale {
                            "ok(stale)".into()
                        } else {
                            "ok".into()
                        }
                    }
                };
            }
        }
    }
    match target.availability.state {
        AvailabilityState::Available => {
            if target.stale {
                "ok(stale)".into()
            } else {
                "ok".into()
            }
        }
        AvailabilityState::Exhausted => match target.availability.blocked_by {
            Some(window) => format!("exhausted({})", window.label()),
            None => "exhausted".into(),
        },
        AvailabilityState::Stale => "stale".into(),
        AvailabilityState::RateLimited => "rate_limited".into(),
        AvailabilityState::AuthExpired => "auth_expired".into(),
        AvailabilityState::Error => "error".into(),
        AvailabilityState::Disabled => "disabled".into(),
        AvailabilityState::Unknown => "unknown".into(),
    }
}

fn format_window_cell(target: &QuotaTarget, key: WindowKey) -> String {
    if target.kind != TargetKind::Subscription {
        return "-".into();
    }
    let Some(Some(reading)) = target.windows.get(&key) else {
        return "-".into();
    };
    if reading.exhausted {
        return "0%".into();
    }
    if let Some(pct) = reading.remaining_percent {
        let rounded = format!("{:.1}", (pct * 10.0).round() / 10.0);
        if pct > 0.0 && rounded == "0.0" {
            return "<0.1%".into();
        }
        return format!("{}%", rounded.trim_end_matches(".0"));
    }
    if let (Some(remaining), Some(unit)) = (&reading.remaining, reading.unit) {
        return amount_text(remaining, unit);
    }
    "-".into()
}

fn format_balance_cell(target: &QuotaTarget) -> String {
    if let Some(balance) = &target.balance {
        return amount_text(&balance.remaining, balance.unit);
    }
    if let Some(pool) = &target.credit_pool {
        return pool
            .remaining_text_en
            .clone()
            .unwrap_or_else(|| "-".into());
    }
    "-".into()
}

fn format_reset_or_unblock(
    target: &QuotaTarget,
    generated_at: DateTime<Utc>,
    prefix_credit_expiry: bool,
) -> String {
    if target.kind == TargetKind::Balance {
        return "-".into();
    }
    if target.kind == TargetKind::CreditPool {
        return target
            .credit_pool
            .as_ref()
            .map(|pool| crate::credits::format_pool_expiry_compact(pool, prefix_credit_expiry))
            .unwrap_or_else(|| "-".into());
    }
    if target.availability.state == AvailabilityState::Exhausted {
        let label = target
            .availability
            .blocked_by
            .map(WindowKey::label)
            .unwrap_or("quota");
        return match (
            target.availability.unblock_at,
            target.availability.unblock_in_seconds,
        ) {
            (Some(at), _) if at <= generated_at => format!("unblock {label} passed"),
            (Some(_), Some(secs)) => format!("unblock {label} {}", format_duration(secs)),
            _ => format!("unblock {label} ?"),
        };
    }
    if let Some(next) = &target.next_reset {
        return format!("{} {}", next.window.label(), format_duration(next.in_seconds));
    }
    if target
        .windows
        .values()
        .flatten()
        .any(|reading| reading.reset_passed)
    {
        return "reset passed".into();
    }
    "-".into()
}

fn format_age_cell(age_seconds: Option<i64>) -> String {
    match age_seconds {
        Some(secs) => format_duration(secs.max(0)),
        None => "-".into(),
    }
}

fn format_duration(seconds: i64) -> String {
    let secs = seconds.max(0);
    if secs < 60 {
        return format!("{secs}s");
    }
    let minutes = secs / 60;
    if minutes < 60 {
        return format!("{minutes}m");
    }
    let hours = minutes / 60;
    let rem_minutes = minutes % 60;
    if hours < 24 {
        return if rem_minutes == 0 {
            format!("{hours}h")
        } else {
            format!("{hours}h{rem_minutes}m")
        };
    }
    let days = hours / 24;
    let rem_hours = hours % 24;
    if rem_hours == 0 {
        format!("{days}d")
    } else {
        format!("{days}d{rem_hours}h")
    }
}

pub(crate) fn display_width(text: &str) -> usize {
    text.chars()
        .map(|ch| {
            if is_wide_char(ch) {
                2
            } else {
                1
            }
        })
        .sum()
}

fn is_wide_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use chrono::TimeDelta;
    use quota_core::{display::DisplayItemId, query::Availability};

    use super::*;

    fn exhausted_target(
        unblock_at: Option<DateTime<Utc>>,
        unblock_in_seconds: Option<i64>,
    ) -> QuotaTarget {
        QuotaTarget {
            id: "test-local".into(),
            display_id: DisplayItemId::group("test-local", "main"),
            account_id: "test-local".into(),
            group_id: None,
            provider: "test".into(),
            alias: "Test".into(),
            short_label: "T".into(),
            kind: TargetKind::Subscription,
            enabled: true,
            status: Status::Healthy,
            observed_at: Some(Utc::now()),
            age_seconds: Some(0),
            stale: false,
            available: false,
            availability: Availability {
                available: false,
                state: AvailabilityState::Exhausted,
                reason: Some("window_exhausted:1w".into()),
                evaluated_windows: vec![WindowKey::Week],
                blocking_windows: vec![WindowKey::Week],
                blocked_by: Some(WindowKey::Week),
                unblock_at,
                unblock_in_seconds,
                effective_remaining_percent: Some(0.0),
                limiting_window: Some(WindowKey::Week),
            },
            next_reset: None,
            windows: BTreeMap::new(),
            balance: None,
            credit_pool: None,
        }
    }

    #[test]
    fn subsecond_future_unblock_is_not_labeled_passed() {
        let now: DateTime<Utc> = "2026-12-29T12:00:00Z".parse().unwrap();

        let subsec_future = exhausted_target(Some(now + TimeDelta::milliseconds(500)), Some(0));
        assert_eq!(
            format_reset_or_unblock(&subsec_future, now, true),
            "unblock 1w 0s"
        );

        let exact_now = exhausted_target(Some(now), Some(0));
        assert_eq!(
            format_reset_or_unblock(&exact_now, now, true),
            "unblock 1w passed"
        );

        let past = exhausted_target(Some(now - TimeDelta::seconds(10)), Some(0));
        assert_eq!(
            format_reset_or_unblock(&past, now, true),
            "unblock 1w passed"
        );

        let unknown = exhausted_target(None, None);
        assert_eq!(format_reset_or_unblock(&unknown, now, true), "unblock 1w ?");
    }

    #[test]
    fn selector_mentions_account_handles_display_prefix_and_utf8() {
        assert!(selector_mentions_account("acct-1", "acct-1"));
        assert!(selector_mentions_account("acct-1:balance:usd", "acct-1"));
        assert!(selector_mentions_account("DISPLAY:ACCT-1:balance:usd", "acct-1"));
        assert!(!selector_mentions_account("中文测试前缀:acct-1", "acct-1"));
    }
}
