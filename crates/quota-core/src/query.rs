use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashMap, HashSet},
};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    credits::{
        expiry_sort_instant, EvaluatedCreditPool, ExpiryUrgency, PoolFreshness,
    },
    display::{DisplayItem, DisplayItemId, DisplayMetric, ResolvedDisplayItem, WindowKey},
    format::percentage,
    valid_decimal, Limit, Meter, MeterKind, Reset, Status, Unit,
};

pub const QUERY_SCHEMA_VERSION: u8 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuerySort {
    #[default]
    Order,
    Reset,
    Remaining,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct QueryOptions {
    pub windows: Vec<WindowKey>,
    pub only_available: bool,
    pub strict_fresh: bool,
    pub include_balances: bool,
    pub include_credits: bool,
    pub sort: QuerySort,
    pub sort_window: Option<WindowKey>,
    pub providers: Vec<String>,
    pub accounts: Vec<String>,
    pub targets: Vec<String>,
}

impl Default for QueryOptions {
    fn default() -> Self {
        Self {
            windows: vec![WindowKey::FiveHours, WindowKey::Week],
            only_available: false,
            strict_fresh: false,
            include_balances: false,
            include_credits: false,
            sort: QuerySort::Order,
            sort_window: None,
            providers: Vec::new(),
            accounts: Vec::new(),
            targets: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Subscription,
    Balance,
    CreditPool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AvailabilityState {
    Available,
    Exhausted,
    Stale,
    RateLimited,
    AuthExpired,
    Error,
    Disabled,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowReading {
    pub meter_id: String,
    pub kind: MeterKind,
    pub remaining_percent: Option<f64>,
    pub exhausted: bool,
    pub reset_at: Option<DateTime<Utc>>,
    pub resets_in_seconds: Option<i64>,
    pub reset_passed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<Unit>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BalanceReading {
    pub meter_id: String,
    pub label: String,
    pub remaining: String,
    pub unit: Unit,
    pub exhausted: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Availability {
    pub available: bool,
    pub state: AvailabilityState,
    pub reason: Option<String>,
    pub evaluated_windows: Vec<WindowKey>,
    pub blocking_windows: Vec<WindowKey>,
    pub blocked_by: Option<WindowKey>,
    pub unblock_at: Option<DateTime<Utc>>,
    pub unblock_in_seconds: Option<i64>,
    pub effective_remaining_percent: Option<f64>,
    pub limiting_window: Option<WindowKey>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NextReset {
    pub window: WindowKey,
    pub at: DateTime<Utc>,
    pub in_seconds: i64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaTarget {
    pub id: String,
    pub display_id: DisplayItemId,
    pub account_id: String,
    pub group_id: Option<String>,
    pub provider: String,
    pub alias: String,
    pub short_label: String,
    pub kind: TargetKind,
    pub enabled: bool,
    pub status: Status,
    pub observed_at: Option<DateTime<Utc>>,
    pub age_seconds: Option<i64>,
    pub stale: bool,
    pub available: bool,
    pub availability: Availability,
    pub next_reset: Option<NextReset>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub windows: BTreeMap<WindowKey, Option<WindowReading>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance: Option<BalanceReading>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credit_pool: Option<EvaluatedCreditPool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuerySummary {
    pub total: usize,
    pub available: usize,
    pub unavailable: usize,
    pub stale: usize,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaQueryReport {
    pub schema_version: u8,
    pub generated_at: DateTime<Utc>,
    pub requested_windows: Vec<WindowKey>,
    pub sort: QuerySort,
    pub summary: QuerySummary,
    pub recommended: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unmatched_targets: Vec<String>,
    pub targets: Vec<QuotaTarget>,
}

pub fn parse_window_key(raw: &str) -> Option<WindowKey> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "5h" => Some(WindowKey::FiveHours),
        "1w" => Some(WindowKey::Week),
        "1m" => Some(WindowKey::Month),
        _ => None,
    }
}

/// Returns the canonical target ID and optional group ID for a display item.
///
/// Single `"main"` subscription groups collapse to `"{account_id}"` with `group_id = None`,
/// while multi-group accounts (such as Antigravity `gemini` / `others`) keep independent
/// `"{account_id}:{group_id}"` IDs with `group_id = Some(group_id)`.
/// Balance and other scalar items use `"{account_id}:balance:{meter_id}"` /
/// `"{account_id}:other:{meter_id}"` with `group_id = None` so they never collide with groups.
pub fn canonical_target_id(item: &DisplayItem) -> (String, Option<String>) {
    let account_id = item.id.account_id();
    match &item.metric {
        DisplayMetric::Group { .. } => {
            let group = item.id.suffix();
            if group == "main" {
                (account_id.to_owned(), None)
            } else {
                (format!("{account_id}:{group}"), Some(group.to_owned()))
            }
        }
        DisplayMetric::Balance { meter_id } => (format!("{account_id}:balance:{meter_id}"), None),
        DisplayMetric::Other { meter_id } => (format!("{account_id}:other:{meter_id}"), None),
    }
}

/// Matches a provider selector against a target's provider ID.
///
/// Exact case-insensitive match, plus family alias `"trae"` matching both
/// `"trae-ai"` (Trae International) and `"trae-cn"` (Trae CN).
pub fn provider_matches(provider: &str, selector: &str) -> bool {
    let selector = selector.trim();
    if selector.is_empty() {
        return false;
    }
    selector.eq_ignore_ascii_case(provider)
        || (selector.eq_ignore_ascii_case("trae")
            && (provider.eq_ignore_ascii_case("trae-ai")
                || provider.eq_ignore_ascii_case("trae-cn")))
}

/// Matches a user-supplied target selector against a display target.
///
/// Accepts canonical target IDs (`opendesign-local`, `antigravity-local:gemini`,
/// `deepseek-local:balance:balance-usd`), full `DisplayItemId`s (`display:...`),
/// `display:`-stripped IDs (`opendesign-local:main`), account IDs (`antigravity-local`,
/// `deepseek-local`), and `{account_id}:{meter_id}` shorthands for scalar balances.
pub fn target_matches(
    target_id: &str,
    display_id: &DisplayItemId,
    account_id: &str,
    group_id: Option<&str>,
    selector: &str,
) -> bool {
    let selector = selector.trim();
    if selector.is_empty() {
        return false;
    }
    if selector.eq_ignore_ascii_case(target_id)
        || selector.eq_ignore_ascii_case(display_id.as_str())
        || selector.eq_ignore_ascii_case(account_id)
    {
        return true;
    }
    if let Some(without_prefix) = display_id.as_str().strip_prefix("display:") {
        if selector.eq_ignore_ascii_case(without_prefix) {
            return true;
        }
    }
    if let Some(group) = group_id {
        if let Some(rest) = strip_ascii_prefix_colon(selector, account_id) {
            if rest.eq_ignore_ascii_case(group) {
                return true;
            }
        }
    }
    if let Some((_, meter_id)) = display_id.scalar() {
        if let Some(rest) = strip_ascii_prefix_colon(selector, account_id) {
            if rest.eq_ignore_ascii_case(meter_id) {
                return true;
            }
        }
    }
    false
}

pub fn evaluate_query(
    rows: &[ResolvedDisplayItem<'_>],
    account_enabled: &HashMap<String, bool>,
    options: &QueryOptions,
    now: DateTime<Utc>,
) -> QuotaQueryReport {
    evaluate_query_with_credits(rows, account_enabled, &[], options, now)
}

pub fn evaluate_query_with_credits(
    rows: &[ResolvedDisplayItem<'_>],
    account_enabled: &HashMap<String, bool>,
    credit_pools: &[EvaluatedCreditPool],
    options: &QueryOptions,
    now: DateTime<Utc>,
) -> QuotaQueryReport {
    let requested_windows = normalize_windows(&options.windows);
    let provider_filters = clean_selectors(&options.providers);
    let account_filters = clean_selectors(&options.accounts);
    let target_filters = clean_selectors(&options.targets);
    let has_explicit_selector =
        !provider_filters.is_empty() || !account_filters.is_empty() || !target_filters.is_empty();

    let accounts_with_subscription_window: HashSet<&str> = rows
        .iter()
        .filter(|row| {
            matches!(row.item.metric, DisplayMetric::Group { .. })
                && row.windows.iter().flatten().any(|meter| {
                    meter.kind != MeterKind::Balance && !matches!(meter.limit, Limit::Balance { .. })
                })
        })
        .map(|row| row.snapshot.account.id.as_str())
        .collect();

    let accounts_with_balance: HashSet<&str> = rows
        .iter()
        .filter(|row| {
            matches!(row.item.metric, DisplayMetric::Balance { .. })
                && row
                    .scalar
                    .is_some_and(|meter| matches!(meter.limit, Limit::Balance { .. }))
        })
        .map(|row| row.snapshot.account.id.as_str())
        .collect();

    let mut matched_target_selectors = HashSet::<usize>::new();
    let mut evaluated_rows: Vec<(usize, QuotaTarget, BTreeMap<WindowKey, WindowReading>)> =
        Vec::new();

    for (index, row) in rows.iter().enumerate() {
        let kind = match row.item.metric {
            DisplayMetric::Group { .. } => TargetKind::Subscription,
            DisplayMetric::Balance { .. } => TargetKind::Balance,
            DisplayMetric::Other { .. } => continue,
        };

        let account_id = row.snapshot.account.id.as_str();
        let is_balance_only_account = !accounts_with_subscription_window.contains(account_id)
            && accounts_with_balance.contains(account_id);
        if kind == TargetKind::Subscription && is_balance_only_account {
            continue;
        }
        let (target_id, group_id) = canonical_target_id(row.item);

        if !provider_filters.is_empty()
            && !provider_filters
                .iter()
                .any(|p| provider_matches(&row.snapshot.account.provider, p))
        {
            continue;
        }
        if !account_filters.is_empty()
            && !account_filters
                .iter()
                .any(|a| a.eq_ignore_ascii_case(account_id))
        {
            continue;
        }

        let matching_target_indices: Vec<usize> = target_filters
            .iter()
            .enumerate()
            .filter_map(|(sel_idx, sel)| {
                target_matches(
                    &target_id,
                    &row.item.id,
                    account_id,
                    group_id.as_deref(),
                    sel,
                )
                .then_some(sel_idx)
            })
            .collect();

        if !target_filters.is_empty() && matching_target_indices.is_empty() {
            continue;
        }

        if kind == TargetKind::Balance && !options.include_balances {
            let explicitly_targeted_balance = matching_target_indices
                .iter()
                .any(|&sel_idx| !target_filters[sel_idx].eq_ignore_ascii_case(account_id));
            if !(is_balance_only_account && has_explicit_selector) && !explicitly_targeted_balance
            {
                continue;
            }
        }

        for sel_idx in matching_target_indices {
            matched_target_selectors.insert(sel_idx);
        }

        let enabled = account_enabled
            .get(account_id)
            .copied()
            .unwrap_or_else(|| row.snapshot.problem.as_deref() != Some("disabled"));

        let (target, all_windows) = match kind {
            TargetKind::Subscription => evaluate_subscription_target(
                row,
                target_id,
                group_id,
                enabled,
                &requested_windows,
                options,
                now,
            ),
            TargetKind::Balance => (
                evaluate_balance_target(row, target_id, enabled, options, now),
                BTreeMap::new(),
            ),
            TargetKind::CreditPool => unreachable!("display rows never yield credit pools"),
        };

        if options.only_available && !target.available {
            continue;
        }
        evaluated_rows.push((index, target, all_windows));
    }

    for (pool_offset, pool) in credit_pools.iter().enumerate() {
        let display_id = DisplayItemId::group(&pool.pool_id, "credits");

        if !provider_filters.is_empty()
            && !provider_filters
                .iter()
                .any(|p| provider_matches(&pool.provider, p))
        {
            continue;
        }
        if !account_filters.is_empty()
            && !account_filters
                .iter()
                .any(|a| a.eq_ignore_ascii_case(&pool.pool_id))
        {
            continue;
        }

        let matching_target_indices: Vec<usize> = target_filters
            .iter()
            .enumerate()
            .filter_map(|(sel_idx, sel)| {
                credit_pool_matches(pool, &display_id, sel).then_some(sel_idx)
            })
            .collect();

        if !target_filters.is_empty() && matching_target_indices.is_empty() {
            continue;
        }

        if !options.include_credits && !has_explicit_selector {
            continue;
        }

        for sel_idx in matching_target_indices {
            matched_target_selectors.insert(sel_idx);
        }

        let target = evaluate_credit_pool_target(pool, display_id, options, now);
        if options.only_available && !target.available {
            continue;
        }
        evaluated_rows.push((rows.len() + pool_offset, target, BTreeMap::new()));
    }

    match options.sort {
        QuerySort::Order => {}
        QuerySort::Reset => {
            evaluated_rows.sort_by(|(idx_a, a, eval_a), (idx_b, b, eval_b)| {
                (!a.available)
                    .cmp(&(!b.available))
                    .then_with(|| {
                        if a.available {
                            let (tier_a, at_a) =
                                available_reset_key(a, eval_a, options.sort_window, now);
                            let (tier_b, at_b) =
                                available_reset_key(b, eval_b, options.sort_window, now);
                            tier_a
                                .cmp(&tier_b)
                                .then_with(|| cmp_opt_time_asc(at_a, at_b))
                                .then_with(|| {
                                    cmp_opt_f64_desc(
                                        a.availability.effective_remaining_percent,
                                        b.availability.effective_remaining_percent,
                                    )
                                })
                        } else {
                            cmp_opt_time_asc(
                                a.availability.unblock_at,
                                b.availability.unblock_at,
                            )
                        }
                    })
                    .then_with(|| idx_a.cmp(idx_b))
            });
        }
        QuerySort::Remaining => {
            evaluated_rows.sort_by(|(idx_a, a, _), (idx_b, b, _)| {
                (!a.available)
                    .cmp(&(!b.available))
                    .then_with(|| {
                        cmp_opt_f64_desc(
                            a.availability.effective_remaining_percent,
                            b.availability.effective_remaining_percent,
                        )
                    })
                    .then_with(|| {
                        let at_a = target_upcoming_instant(a, now);
                        let at_b = target_upcoming_instant(b, now);
                        cmp_opt_time_asc(at_a, at_b)
                    })
                    .then_with(|| idx_a.cmp(idx_b))
            });
        }
    }

    let targets: Vec<QuotaTarget> = evaluated_rows.into_iter().map(|(_, t, _)| t).collect();
    let total = targets.len();
    let available = targets.iter().filter(|t| t.available).count();
    let unavailable = total - available;
    let stale = targets.iter().filter(|t| t.stale).count();
    let recommended = targets.iter().find(|t| t.available).map(|t| t.id.clone());

    let mut seen_unmatched = HashSet::new();
    let unmatched_targets = target_filters
        .iter()
        .enumerate()
        .filter(|(idx, _)| !matched_target_selectors.contains(idx))
        .filter_map(|(_, sel)| {
            seen_unmatched
                .insert(sel.to_ascii_lowercase())
                .then(|| (*sel).to_owned())
        })
        .collect();

    QuotaQueryReport {
        schema_version: QUERY_SCHEMA_VERSION,
        generated_at: now,
        requested_windows,
        sort: options.sort,
        summary: QuerySummary {
            total,
            available,
            unavailable,
            stale,
        },
        recommended,
        unmatched_targets,
        targets,
    }
}

fn evaluate_subscription_target(
    row: &ResolvedDisplayItem<'_>,
    target_id: String,
    group_id: Option<String>,
    enabled: bool,
    requested_windows: &[WindowKey],
    options: &QueryOptions,
    now: DateTime<Utc>,
) -> (QuotaTarget, BTreeMap<WindowKey, WindowReading>) {
    let mut evaluated = BTreeMap::<WindowKey, WindowReading>::new();
    let mut invalid_limit = false;

    for (key, maybe_meter) in WindowKey::ALL.into_iter().zip(row.windows) {
        let Some(meter) = maybe_meter else {
            continue;
        };
        if meter.kind == MeterKind::Balance || matches!(meter.limit, Limit::Balance { .. }) {
            continue;
        }
        let (reading, capacity_valid) = build_window_reading(meter, now);
        if !capacity_valid {
            invalid_limit = true;
        }
        evaluated.insert(key, reading);
    }

    let evaluated_windows: Vec<WindowKey> = evaluated.keys().copied().collect();
    let blocking_windows: Vec<WindowKey> = evaluated
        .iter()
        .filter_map(|(&key, reading)| reading.exhausted.then_some(key))
        .collect();

    let (blocked_by, unblock_at, unblock_in_seconds) =
        compute_blocking_details(&blocking_windows, &evaluated, now);

    let (effective_remaining_percent, limiting_window) = if !blocking_windows.is_empty() {
        (Some(0.0), blocked_by)
    } else {
        let mut best: Option<(WindowKey, f64)> = None;
        for (&key, reading) in &evaluated {
            if let Some(pct) = reading.remaining_percent {
                if best.is_none_or(|(_, current)| pct < current) {
                    best = Some((key, pct));
                }
            }
        }
        match best {
            Some((key, pct)) => (Some(pct), Some(key)),
            None => (None, None),
        }
    };

    let has_passed_reset = evaluated.values().any(|reading| reading.reset_passed);
    let stale = row.snapshot.status == Status::StaleCache || has_passed_reset;

    let (available, state, reason) = if !enabled {
        (
            false,
            AvailabilityState::Disabled,
            Some("disabled".into()),
        )
    } else {
        match row.snapshot.status {
            Status::AuthExpired => (
                false,
                AvailabilityState::AuthExpired,
                row.snapshot
                    .problem
                    .clone()
                    .or_else(|| Some("auth_expired".into())),
            ),
            Status::RateLimited => (
                false,
                AvailabilityState::RateLimited,
                row.snapshot
                    .problem
                    .clone()
                    .or_else(|| Some("rate_limited".into())),
            ),
            Status::AdapterError => (
                false,
                AvailabilityState::Error,
                row.snapshot
                    .problem
                    .clone()
                    .or_else(|| Some("adapter_error".into())),
            ),
            Status::Healthy | Status::StaleCache => {
                if row.snapshot.observed_at.is_none() || evaluated_windows.is_empty() {
                    let fallback = if row.snapshot.observed_at.is_none() {
                        "no_observation"
                    } else {
                        "no_subscription_windows"
                    };
                    (
                        false,
                        AvailabilityState::Unknown,
                        row.snapshot
                            .problem
                            .clone()
                            .or_else(|| Some(fallback.into())),
                    )
                } else if !blocking_windows.is_empty() {
                    let blocker = blocked_by.map_or("quota", WindowKey::label);
                    (
                        false,
                        AvailabilityState::Exhausted,
                        Some(format!("window_exhausted:{blocker}")),
                    )
                } else if invalid_limit {
                    (
                        false,
                        AvailabilityState::Unknown,
                        Some("invalid_limit".into()),
                    )
                } else if stale && options.strict_fresh {
                    let fallback = if row.snapshot.status == Status::StaleCache {
                        "cache_stale"
                    } else {
                        "reset_passed"
                    };
                    (
                        false,
                        AvailabilityState::Stale,
                        row.snapshot
                            .problem
                            .clone()
                            .or_else(|| Some(fallback.into())),
                    )
                } else {
                    (true, AvailabilityState::Available, None)
                }
            }
        }
    };

    let next_reset = compute_next_reset(requested_windows, &evaluated, now);

    let mut windows = BTreeMap::new();
    for &key in requested_windows {
        windows.insert(key, evaluated.get(&key).cloned());
    }

    let availability = Availability {
        available,
        state,
        reason,
        evaluated_windows,
        blocking_windows,
        blocked_by,
        unblock_at,
        unblock_in_seconds,
        effective_remaining_percent,
        limiting_window,
    };

    let target = QuotaTarget {
        id: target_id,
        display_id: row.item.id.clone(),
        account_id: row.snapshot.account.id.clone(),
        group_id,
        provider: row.snapshot.account.provider.clone(),
        alias: row.label(false).to_owned(),
        short_label: row.label(true).to_owned(),
        kind: TargetKind::Subscription,
        enabled,
        status: row.snapshot.status,
        observed_at: row.snapshot.observed_at,
        age_seconds: age_seconds(row.snapshot.observed_at, now),
        stale,
        available,
        availability,
        next_reset,
        windows,
        balance: None,
        credit_pool: None,
    };

    (target, evaluated)
}

fn evaluate_balance_target(
    row: &ResolvedDisplayItem<'_>,
    target_id: String,
    enabled: bool,
    options: &QueryOptions,
    now: DateTime<Utc>,
) -> QuotaTarget {
    let (balance, capacity_valid) = match row.scalar {
        Some(meter) => match &meter.limit {
            Limit::Balance { remaining, unit } => {
                let is_zero = is_decimal_zero(remaining);
                let reading = BalanceReading {
                    meter_id: meter.id.clone(),
                    label: meter.label.clone(),
                    remaining: remaining.clone(),
                    unit: *unit,
                    exhausted: is_zero == Some(true),
                };
                (Some(reading), is_zero.is_some())
            }
            _ => (None, false),
        },
        None => (None, false),
    };

    let stale = row.snapshot.status == Status::StaleCache;

    let (available, state, reason) = if !enabled {
        (
            false,
            AvailabilityState::Disabled,
            Some("disabled".into()),
        )
    } else {
        match row.snapshot.status {
            Status::AuthExpired => (
                false,
                AvailabilityState::AuthExpired,
                row.snapshot
                    .problem
                    .clone()
                    .or_else(|| Some("auth_expired".into())),
            ),
            Status::RateLimited => (
                false,
                AvailabilityState::RateLimited,
                row.snapshot
                    .problem
                    .clone()
                    .or_else(|| Some("rate_limited".into())),
            ),
            Status::AdapterError => (
                false,
                AvailabilityState::Error,
                row.snapshot
                    .problem
                    .clone()
                    .or_else(|| Some("adapter_error".into())),
            ),
            Status::Healthy | Status::StaleCache => {
                if row.snapshot.observed_at.is_none() || balance.is_none() {
                    let fallback = if row.snapshot.observed_at.is_none() {
                        "no_observation"
                    } else {
                        "no_balance_meter"
                    };
                    (
                        false,
                        AvailabilityState::Unknown,
                        row.snapshot
                            .problem
                            .clone()
                            .or_else(|| Some(fallback.into())),
                    )
                } else if balance.as_ref().is_some_and(|b| b.exhausted) {
                    (
                        false,
                        AvailabilityState::Exhausted,
                        Some("balance_exhausted".into()),
                    )
                } else if !capacity_valid {
                    (
                        false,
                        AvailabilityState::Unknown,
                        Some("invalid_limit".into()),
                    )
                } else if stale && options.strict_fresh {
                    (
                        false,
                        AvailabilityState::Stale,
                        row.snapshot
                            .problem
                            .clone()
                            .or_else(|| Some("cache_stale".into())),
                    )
                } else {
                    (true, AvailabilityState::Available, None)
                }
            }
        }
    };

    let availability = Availability {
        available,
        state,
        reason,
        evaluated_windows: Vec::new(),
        blocking_windows: Vec::new(),
        blocked_by: None,
        unblock_at: None,
        unblock_in_seconds: None,
        effective_remaining_percent: None,
        limiting_window: None,
    };

    QuotaTarget {
        id: target_id,
        display_id: row.item.id.clone(),
        account_id: row.snapshot.account.id.clone(),
        group_id: None,
        provider: row.snapshot.account.provider.clone(),
        alias: row.label(false).to_owned(),
        short_label: row.label(true).to_owned(),
        kind: TargetKind::Balance,
        enabled,
        status: row.snapshot.status,
        observed_at: row.snapshot.observed_at,
        age_seconds: age_seconds(row.snapshot.observed_at, now),
        stale,
        available,
        availability,
        next_reset: None,
        windows: BTreeMap::new(),
        balance,
        credit_pool: None,
    }
}

fn credit_pool_matches(
    pool: &EvaluatedCreditPool,
    display_id: &DisplayItemId,
    selector: &str,
) -> bool {
    let selector = selector.trim();
    if selector.is_empty() {
        return false;
    }
    if selector.eq_ignore_ascii_case(&pool.pool_id)
        || selector.eq_ignore_ascii_case(display_id.as_str())
    {
        return true;
    }
    if let Some(without_prefix) = display_id.as_str().strip_prefix("display:") {
        if selector.eq_ignore_ascii_case(without_prefix) {
            return true;
        }
    }
    if let Some(rest) = strip_ascii_prefix_colon(selector, "credit") {
        if rest.eq_ignore_ascii_case(&pool.pool_id) {
            return true;
        }
    }
    false
}

fn evaluate_credit_pool_target(
    pool: &EvaluatedCreditPool,
    display_id: DisplayItemId,
    options: &QueryOptions,
    now: DateTime<Utc>,
) -> QuotaTarget {
    let status = if pool.recorded_at.is_none() {
        Status::AdapterError
    } else if pool.stale || pool.freshness == PoolFreshness::StaleOffline {
        Status::StaleCache
    } else {
        Status::Healthy
    };

    let (available, state, reason) =
        if pool.recorded_at.is_none() || pool.remaining_minor.is_none() {
            (
                false,
                AvailabilityState::Unknown,
                Some("no_observation".into()),
            )
        } else if pool.exhausted || pool.remaining_minor == Some(0) {
            (
                false,
                AvailabilityState::Exhausted,
                Some("credits_exhausted".into()),
            )
        } else if pool.freshness == PoolFreshness::StalePastExpiry
            || pool.urgency == ExpiryUrgency::Expired
        {
            (
                false,
                AvailabilityState::Stale,
                Some("credits_expired".into()),
            )
        } else if pool.stale && options.strict_fresh {
            (
                false,
                AvailabilityState::Stale,
                Some("cache_stale".into()),
            )
        } else {
            (true, AvailabilityState::Available, None)
        };

    let availability = Availability {
        available,
        state,
        reason,
        evaluated_windows: Vec::new(),
        blocking_windows: Vec::new(),
        blocked_by: None,
        unblock_at: None,
        unblock_in_seconds: None,
        effective_remaining_percent: pool.pct,
        limiting_window: None,
    };

    QuotaTarget {
        id: pool.pool_id.clone(),
        display_id,
        account_id: pool.pool_id.clone(),
        group_id: None,
        provider: pool.provider.clone(),
        alias: pool.label.clone(),
        short_label: pool.short_label.clone(),
        kind: TargetKind::CreditPool,
        enabled: true,
        status,
        observed_at: pool.recorded_at,
        age_seconds: age_seconds(pool.recorded_at, now),
        stale: pool.stale,
        available,
        availability,
        next_reset: None,
        windows: BTreeMap::new(),
        balance: None,
        credit_pool: Some(pool.clone()),
    }
}

fn build_window_reading(meter: &Meter, now: DateTime<Utc>) -> (WindowReading, bool) {
    let remaining_percent = percentage(&meter.limit);
    let (exhausted, capacity_valid, remaining, used, total, unit) = match &meter.limit {
        Limit::Ratio { remaining_percent } => {
            if remaining_percent.is_finite() {
                (*remaining_percent <= 0.0, true, None, None, None, None)
            } else {
                (false, false, None, None, None, None)
            }
        }
        Limit::Amount {
            unit,
            remaining,
            used,
            total,
        } => {
            let is_zero = is_decimal_zero(remaining);
            (
                is_zero == Some(true),
                is_zero.is_some(),
                Some(remaining.clone()),
                Some(used.clone()),
                Some(total.clone()),
                Some(*unit),
            )
        }
        Limit::Balance { .. } => (false, false, None, None, None, None),
    };

    let (reset_at, resets_in_seconds, reset_passed) = match meter.reset {
        Reset::At { at } => {
            let secs = at.signed_duration_since(now).num_seconds().max(0);
            (Some(at), Some(secs), at <= now)
        }
        Reset::Unknown | Reset::None => (None, None, false),
    };

    (
        WindowReading {
            meter_id: meter.id.clone(),
            kind: meter.kind,
            remaining_percent,
            exhausted,
            reset_at,
            resets_in_seconds,
            reset_passed,
            remaining,
            used,
            total,
            unit,
        },
        capacity_valid,
    )
}

fn compute_blocking_details(
    blocking_windows: &[WindowKey],
    evaluated: &BTreeMap<WindowKey, WindowReading>,
    now: DateTime<Utc>,
) -> (Option<WindowKey>, Option<DateTime<Utc>>, Option<i64>) {
    if blocking_windows.is_empty() {
        return (None, None, None);
    }

    let all_known = blocking_windows
        .iter()
        .all(|key| evaluated.get(key).and_then(|r| r.reset_at).is_some());

    if all_known {
        let mut chosen: Option<(WindowKey, DateTime<Utc>)> = None;
        for &key in blocking_windows {
            let at = evaluated[&key].reset_at.expect("checked all_known");
            let replace = match chosen {
                None => true,
                Some((prev_key, prev_at)) => {
                    at > prev_at || (at == prev_at && horizon_rank(key) > horizon_rank(prev_key))
                }
            };
            if replace {
                chosen = Some((key, at));
            }
        }
        let (blocked_by, unblock_at) = chosen.expect("non-empty blocking_windows");
        let unblock_in_seconds = unblock_at.signed_duration_since(now).num_seconds().max(0);
        (
            Some(blocked_by),
            Some(unblock_at),
            Some(unblock_in_seconds),
        )
    } else {
        let blocked_by = blocking_windows
            .iter()
            .copied()
            .max_by_key(|&key| horizon_rank(key));
        (blocked_by, None, None)
    }
}

fn compute_next_reset(
    requested_windows: &[WindowKey],
    evaluated: &BTreeMap<WindowKey, WindowReading>,
    now: DateTime<Utc>,
) -> Option<NextReset> {
    let pick_from = |keys: &[WindowKey]| -> Option<NextReset> {
        let mut best: Option<(WindowKey, DateTime<Utc>)> = None;
        for &key in keys {
            let Some(reading) = evaluated.get(&key) else {
                continue;
            };
            if !has_positive_capacity(reading) {
                continue;
            }
            let Some(at) = reading.reset_at.filter(|&at| at > now) else {
                continue;
            };
            if best.is_none_or(|(_, current)| at < current) {
                best = Some((key, at));
            }
        }
        best.map(|(window, at)| NextReset {
            window,
            at,
            in_seconds: at.signed_duration_since(now).num_seconds().max(0),
        })
    };

    pick_from(requested_windows).or_else(|| pick_from(&WindowKey::ALL))
}

fn target_upcoming_instant(target: &QuotaTarget, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    if let Some(next) = target.next_reset.as_ref().filter(|n| n.at > now) {
        return Some(next.at);
    }
    target
        .credit_pool
        .as_ref()
        .and_then(|pool| pool.nearest_expiry)
        .and_then(|ne| expiry_sort_instant(ne.expiry, now))
}

fn available_reset_key(
    target: &QuotaTarget,
    evaluated: &BTreeMap<WindowKey, WindowReading>,
    sort_window: Option<WindowKey>,
    now: DateTime<Utc>,
) -> (u8, Option<DateTime<Utc>>) {
    if let Some(window) = sort_window {
        if let Some(at) = evaluated
            .get(&window)
            .filter(|reading| has_positive_capacity(reading))
            .and_then(|reading| reading.reset_at)
            .filter(|&at| at > now)
        {
            return (0, Some(at));
        }
        return match target_upcoming_instant(target, now) {
            Some(at) => (1, Some(at)),
            None => (2, None),
        };
    }
    match target_upcoming_instant(target, now) {
        Some(at) => (0, Some(at)),
        None => (1, None),
    }
}

fn horizon_rank(key: WindowKey) -> u8 {
    match key {
        WindowKey::FiveHours => 0,
        WindowKey::Week => 1,
        WindowKey::Month => 2,
    }
}

fn is_decimal_zero(value: &str) -> Option<bool> {
    if !valid_decimal(value) {
        return None;
    }
    Some(value.bytes().all(|b| b == b'0' || b == b'.'))
}

fn has_positive_capacity(reading: &WindowReading) -> bool {
    if reading.exhausted {
        return false;
    }
    if let Some(remaining) = reading.remaining.as_deref() {
        is_decimal_zero(remaining) == Some(false)
    } else {
        reading
            .remaining_percent
            .is_some_and(|pct| pct.is_finite() && pct > 0.0)
    }
}

fn normalize_windows(windows: &[WindowKey]) -> Vec<WindowKey> {
    if windows.is_empty() {
        return vec![WindowKey::FiveHours, WindowKey::Week];
    }
    WindowKey::ALL
        .into_iter()
        .filter(|key| windows.contains(key))
        .collect()
}

fn clean_selectors(values: &[String]) -> Vec<&str> {
    values
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .collect()
}

fn strip_ascii_prefix_colon<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    let bytes = value.as_bytes();
    let prefix_bytes = prefix.as_bytes();
    if bytes.len() <= prefix_bytes.len() || bytes[prefix_bytes.len()] != b':' {
        return None;
    }
    if !value[..prefix_bytes.len()].eq_ignore_ascii_case(prefix) {
        return None;
    }
    Some(&value[prefix_bytes.len() + 1..])
}

fn age_seconds(observed_at: Option<DateTime<Utc>>, now: DateTime<Utc>) -> Option<i64> {
    observed_at.map(|at| now.signed_duration_since(at).num_seconds().max(0))
}

fn cmp_opt_time_asc(a: Option<DateTime<Utc>>, b: Option<DateTime<Utc>>) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn cmp_opt_f64_desc(a: Option<f64>, b: Option<f64>) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => b.total_cmp(&a),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;

    use super::*;
    use crate::{
        display::{
            resolve_display_items, DisplayCatalog, DisplayConfig, DisplayGroup, DisplayItem,
            DisplayItemId, DisplayMetric, ScalarKind, WindowBinding,
        },
        Account, QuotaSnapshot, Source,
    };

    fn base_time() -> DateTime<Utc> {
        "2026-12-29T12:00:00Z".parse().unwrap()
    }

    fn ratio_meter(id: &str, pct: f64, reset: Reset) -> Meter {
        Meter {
            id: id.into(),
            label: id.into(),
            kind: if id == "5h" {
                MeterKind::Rolling
            } else {
                MeterKind::Periodic
            },
            limit: Limit::Ratio {
                remaining_percent: pct,
            },
            reset,
        }
    }

    fn amount_meter(
        id: &str,
        unit: Unit,
        remaining: &str,
        used: &str,
        total: &str,
        reset: Reset,
    ) -> Meter {
        Meter {
            id: id.into(),
            label: id.into(),
            kind: if id == "5h" {
                MeterKind::Rolling
            } else {
                MeterKind::Periodic
            },
            limit: Limit::Amount {
                unit,
                remaining: remaining.into(),
                used: used.into(),
                total: total.into(),
            },
            reset,
        }
    }

    fn balance_meter(id: &str, label: &str, unit: Unit, remaining: &str) -> Meter {
        Meter {
            id: id.into(),
            label: label.into(),
            kind: MeterKind::Balance,
            limit: Limit::Balance {
                unit,
                remaining: remaining.into(),
            },
            reset: Reset::None,
        }
    }

    fn make_snapshot(
        id: &str,
        provider: &str,
        alias: &str,
        status: Status,
        observed_at: Option<DateTime<Utc>>,
        problem: Option<&str>,
        meters: Vec<Meter>,
    ) -> QuotaSnapshot {
        QuotaSnapshot {
            schema_version: 1,
            revision: 1,
            account: Account {
                id: id.into(),
                alias: alias.into(),
                name: alias.into(),
                provider: provider.into(),
            },
            source: Source::Live,
            status,
            observed_at,
            attempted_at: observed_at,
            retry_at: None,
            problem: problem.map(str::to_owned),
            meters,
            model_usage: Vec::new(),
        }
    }

    fn group_item(
        account_id: &str,
        group_id: &str,
        label: &str,
        short: Option<&str>,
        bindings: &[(WindowKey, &str)],
    ) -> DisplayItem {
        let windows = bindings
            .iter()
            .map(|&(key, meter_id)| (key, WindowBinding::new(meter_id)))
            .collect();
        DisplayItem {
            id: DisplayItemId::group(account_id, group_id),
            label: label.into(),
            short_label: short.map(str::to_owned),
            default_enabled: true,
            metric: DisplayMetric::Group {
                group: DisplayGroup { windows },
            },
        }
    }

    fn balance_item(
        account_id: &str,
        meter_id: &str,
        label: &str,
        short: Option<&str>,
        default_enabled: bool,
    ) -> DisplayItem {
        DisplayItem {
            id: DisplayItemId::meter(account_id, ScalarKind::Balance, meter_id),
            label: label.into(),
            short_label: short.map(str::to_owned),
            default_enabled,
            metric: DisplayMetric::Balance {
                meter_id: meter_id.into(),
            },
        }
    }

    fn run_eval(
        snapshots: &[QuotaSnapshot],
        items: Vec<DisplayItem>,
        enabled: &[(&str, bool)],
        options: &QueryOptions,
        now: DateTime<Utc>,
    ) -> QuotaQueryReport {
        let catalog = DisplayCatalog::new(items);
        let mut config = DisplayConfig::default();
        config.reconcile(&catalog);
        let rows = resolve_display_items(snapshots, &catalog, &config);
        let map: HashMap<String, bool> = enabled
            .iter()
            .map(|&(id, flag)| (id.to_owned(), flag))
            .collect();
        evaluate_query(&rows, &map, options, now)
    }

    #[test]
    fn conjunctive_law_blocks_when_weekly_exhausted_even_if_5h_is_full() {
        let now = base_time();
        let reset_5h = now + TimeDelta::hours(2);
        let reset_1w = now + TimeDelta::days(3);
        let snapshot = make_snapshot(
            "opendesign-local",
            "opendesign",
            "OpenDesign",
            Status::Healthy,
            Some(now - TimeDelta::seconds(30)),
            None,
            vec![
                ratio_meter("5h", 100.0, Reset::At { at: reset_5h }),
                ratio_meter("1w", 0.0, Reset::At { at: reset_1w }),
            ],
        );
        let item = group_item(
            "opendesign-local",
            "main",
            "OpenDesign",
            Some("OD"),
            &[(WindowKey::FiveHours, "5h"), (WindowKey::Week, "1w")],
        );
        let report = run_eval(
            &[snapshot],
            vec![item],
            &[("opendesign-local", true)],
            &QueryOptions::default(),
            now,
        );
        assert_eq!(report.schema_version, 1);
        assert_eq!(report.recommended, None);
        assert_eq!(report.summary.total, 1);
        assert_eq!(report.summary.available, 0);
        assert_eq!(report.summary.unavailable, 1);

        let target = &report.targets[0];
        assert_eq!(target.id, "opendesign-local");
        assert_eq!(target.group_id, None);
        assert!(!target.available);
        assert_eq!(target.availability.state, AvailabilityState::Exhausted);
        assert_eq!(
            target.availability.evaluated_windows,
            vec![WindowKey::FiveHours, WindowKey::Week]
        );
        assert_eq!(target.availability.blocking_windows, vec![WindowKey::Week]);
        assert_eq!(target.availability.blocked_by, Some(WindowKey::Week));
        assert_eq!(target.availability.unblock_at, Some(reset_1w));
        assert_eq!(target.availability.unblock_in_seconds, Some(3 * 86400));
        assert_eq!(target.availability.effective_remaining_percent, Some(0.0));
        assert_eq!(target.availability.limiting_window, Some(WindowKey::Week));
        assert_eq!(target.age_seconds, Some(30));
    }

    #[test]
    fn hidden_monthly_exhaustion_blocks_default_5h_1w_query_without_leaking_1m_column() {
        let now = base_time();
        let reset_5h = now + TimeDelta::hours(4);
        let reset_1w = now + TimeDelta::days(5);
        let reset_1m = now + TimeDelta::days(12);
        let snapshot = make_snapshot(
            "opencode-go-app",
            "opencode-go",
            "OpenCode Go",
            Status::Healthy,
            Some(now - TimeDelta::minutes(1)),
            None,
            vec![
                ratio_meter("5h", 100.0, Reset::At { at: reset_5h }),
                ratio_meter("1w", 80.0, Reset::At { at: reset_1w }),
                ratio_meter("1m", 0.0, Reset::At { at: reset_1m }),
            ],
        );
        let item = group_item(
            "opencode-go-app",
            "main",
            "OpenCode Go",
            Some("OCG"),
            &[
                (WindowKey::FiveHours, "5h"),
                (WindowKey::Week, "1w"),
                (WindowKey::Month, "1m"),
            ],
        );
        let report = run_eval(
            &[snapshot],
            vec![item],
            &[("opencode-go-app", true)],
            &QueryOptions::default(),
            now,
        );
        assert_eq!(
            report.requested_windows,
            vec![WindowKey::FiveHours, WindowKey::Week]
        );
        let target = &report.targets[0];
        assert!(!target.available);
        assert_eq!(target.availability.state, AvailabilityState::Exhausted);
        assert_eq!(
            target.availability.evaluated_windows,
            vec![WindowKey::FiveHours, WindowKey::Week, WindowKey::Month]
        );
        assert_eq!(target.availability.blocking_windows, vec![WindowKey::Month]);
        assert_eq!(target.availability.blocked_by, Some(WindowKey::Month));
        assert_eq!(target.availability.unblock_at, Some(reset_1m));
        assert_eq!(target.availability.effective_remaining_percent, Some(0.0));
        assert_eq!(
            target.windows.keys().copied().collect::<Vec<_>>(),
            vec![WindowKey::FiveHours, WindowKey::Week]
        );
        assert!(!target.windows.contains_key(&WindowKey::Month));
    }

    #[test]
    fn multiple_blockers_use_max_unblock_and_never_fabricate_when_any_blocker_reset_unknown() {
        let now = base_time();
        let reset_5h = now + TimeDelta::hours(2);
        let reset_1w = now + TimeDelta::days(3);

        // Both resets known -> unblock_at = max(reset_at) = reset_1w, blocked_by = Week.
        let both_known = make_snapshot(
            "acct-a",
            "opencode-go",
            "A",
            Status::Healthy,
            Some(now),
            None,
            vec![
                ratio_meter("5h", 0.0, Reset::At { at: reset_5h }),
                ratio_meter("1w", 0.0, Reset::At { at: reset_1w }),
            ],
        );
        // 5h known, 1w unknown -> unblock_at = None, blocked_by = Week (broadest horizon).
        let one_unknown = make_snapshot(
            "acct-b",
            "opencode-go",
            "B",
            Status::Healthy,
            Some(now),
            None,
            vec![
                ratio_meter("5h", 0.0, Reset::At { at: reset_5h }),
                ratio_meter("1w", 0.0, Reset::Unknown),
            ],
        );
        // Equal reset timestamps -> blocked_by breaks tie by broadest horizon (Week > FiveHours).
        let tied = make_snapshot(
            "acct-c",
            "opencode-go",
            "C",
            Status::Healthy,
            Some(now),
            None,
            vec![
                ratio_meter("5h", 0.0, Reset::At { at: reset_5h }),
                ratio_meter("1w", 0.0, Reset::At { at: reset_5h }),
            ],
        );
        let items = vec![
            group_item(
                "acct-a",
                "main",
                "A",
                None,
                &[(WindowKey::FiveHours, "5h"), (WindowKey::Week, "1w")],
            ),
            group_item(
                "acct-b",
                "main",
                "B",
                None,
                &[(WindowKey::FiveHours, "5h"), (WindowKey::Week, "1w")],
            ),
            group_item(
                "acct-c",
                "main",
                "C",
                None,
                &[(WindowKey::FiveHours, "5h"), (WindowKey::Week, "1w")],
            ),
        ];
        let report = run_eval(
            &[both_known, one_unknown, tied],
            items,
            &[("acct-a", true), ("acct-b", true), ("acct-c", true)],
            &QueryOptions::default(),
            now,
        );
        let a = &report.targets[0].availability;
        assert_eq!(
            a.blocking_windows,
            vec![WindowKey::FiveHours, WindowKey::Week]
        );
        assert_eq!(a.blocked_by, Some(WindowKey::Week));
        assert_eq!(a.unblock_at, Some(reset_1w));
        assert_eq!(a.unblock_in_seconds, Some(3 * 86400));

        let b = &report.targets[1].availability;
        assert_eq!(
            b.blocking_windows,
            vec![WindowKey::FiveHours, WindowKey::Week]
        );
        assert_eq!(b.blocked_by, Some(WindowKey::Week));
        assert_eq!(b.unblock_at, None);
        assert_eq!(b.unblock_in_seconds, None);

        let c = &report.targets[2].availability;
        assert_eq!(c.blocked_by, Some(WindowKey::Week));
        assert_eq!(c.unblock_at, Some(reset_5h));
    }

    #[test]
    fn codex_weekly_only_leaves_5h_null_and_keeps_credits_out_of_windows() {
        let now = base_time();
        let reset_1w = now + TimeDelta::days(2);
        let snapshot = make_snapshot(
            "codex-local",
            "codex",
            "本机 Codex",
            Status::Healthy,
            Some(now),
            None,
            vec![
                ratio_meter("1w", 72.0, Reset::At { at: reset_1w }),
                balance_meter("credits", "Credits", Unit::Credit, "500"),
            ],
        );
        let items = vec![
            group_item(
                "codex-local",
                "main",
                "本机 Codex",
                Some("CX"),
                &[(WindowKey::Week, "1w")],
            ),
            balance_item("codex-local", "credits", "本机 Codex · Credits", Some("CX"), false),
        ];

        // Default query excludes credits balance and keeps 5h as None.
        let report = run_eval(
            &[snapshot.clone()],
            items.clone(),
            &[("codex-local", true)],
            &QueryOptions::default(),
            now,
        );
        assert_eq!(report.targets.len(), 1);
        let target = &report.targets[0];
        assert_eq!(target.kind, TargetKind::Subscription);
        assert!(target.available);
        assert_eq!(target.windows.get(&WindowKey::FiveHours), Some(&None));
        assert!(target.windows.get(&WindowKey::Week).unwrap().is_some());
        assert_eq!(target.balance, None);
        let json = serde_json::to_value(target).unwrap();
        assert!(json["windows"]["5h"].is_null());
        assert!(json.get("balance").is_none());

        // include_balances adds the separate Balance target with empty/omitted windows.
        let report_with_bal = run_eval(
            &[snapshot],
            items,
            &[("codex-local", true)],
            &QueryOptions {
                include_balances: true,
                ..QueryOptions::default()
            },
            now,
        );
        assert_eq!(report_with_bal.targets.len(), 2);
        let bal = &report_with_bal.targets[1];
        assert_eq!(bal.id, "codex-local:balance:credits");
        assert_eq!(bal.kind, TargetKind::Balance);
        assert!(bal.available);
        assert!(bal.windows.is_empty());
        let bal_json = serde_json::to_value(bal).unwrap();
        assert!(bal_json.get("windows").is_none());
        assert_eq!(bal_json["balance"]["remaining"], "500");
    }

    #[test]
    fn opendesign_amount_credits_expose_percent_raw_amounts_and_exact_zero_check() {
        let now = base_time();
        let reset_5h = now + TimeDelta::hours(3);
        let reset_1w = now + TimeDelta::days(4);
        let tiny_positive = make_snapshot(
            "opendesign-local",
            "opendesign",
            "OpenDesign",
            Status::Healthy,
            Some(now),
            None,
            vec![
                amount_meter(
                    "5h",
                    Unit::Credit,
                    "0.0001",
                    "999.9999",
                    "1000",
                    Reset::At { at: reset_5h },
                ),
                amount_meter(
                    "1w",
                    Unit::Credit,
                    "2500",
                    "2500",
                    "5000",
                    Reset::At { at: reset_1w },
                ),
            ],
        );
        let item = group_item(
            "opendesign-local",
            "main",
            "OpenDesign",
            Some("OD"),
            &[(WindowKey::FiveHours, "5h"), (WindowKey::Week, "1w")],
        );
        let report = run_eval(
            &[tiny_positive],
            vec![item.clone()],
            &[("opendesign-local", true)],
            &QueryOptions::default(),
            now,
        );
        let target = &report.targets[0];
        assert!(target.available);
        let w5 = target.windows[&WindowKey::FiveHours].as_ref().unwrap();
        assert!(!w5.exhausted);
        assert_eq!(w5.remaining.as_deref(), Some("0.0001"));
        assert_eq!(w5.used.as_deref(), Some("999.9999"));
        assert_eq!(w5.total.as_deref(), Some("1000"));
        assert_eq!(w5.unit, Some(Unit::Credit));
        assert!(w5.remaining_percent.unwrap() > 0.0);

        let w1w = target.windows[&WindowKey::Week].as_ref().unwrap();
        assert_eq!(w1w.remaining_percent, Some(50.0));
        assert_eq!(w1w.remaining.as_deref(), Some("2500"));

        // Exact decimal zero ("0.00") MUST be detected as exhausted.
        let exact_zero = make_snapshot(
            "opendesign-local",
            "opendesign",
            "OpenDesign",
            Status::Healthy,
            Some(now),
            None,
            vec![
                amount_meter("5h", Unit::Credit, "0.00", "1000", "1000", Reset::At { at: reset_5h }),
                amount_meter("1w", Unit::Credit, "2500", "2500", "5000", Reset::At { at: reset_1w }),
            ],
        );
        let zero_report = run_eval(
            &[exact_zero],
            vec![item],
            &[("opendesign-local", true)],
            &QueryOptions::default(),
            now,
        );
        assert!(!zero_report.targets[0].available);
        assert_eq!(
            zero_report.targets[0].availability.state,
            AvailabilityState::Exhausted
        );
        assert_eq!(
            zero_report.targets[0].availability.blocked_by,
            Some(WindowKey::FiveHours)
        );
    }

    #[test]
    fn antigravity_groups_are_independent_targets() {
        let now = base_time();
        let snapshot = make_snapshot(
            "antigravity-local",
            "antigravity",
            "Antigravity",
            Status::Healthy,
            Some(now),
            None,
            vec![
                ratio_meter("gemini-5h", 100.0, Reset::At { at: now + TimeDelta::hours(2) }),
                ratio_meter("gemini-1w", 0.0, Reset::At { at: now + TimeDelta::days(2) }),
                ratio_meter("others-5h", 65.0, Reset::At { at: now + TimeDelta::hours(3) }),
                ratio_meter("others-1w", 80.0, Reset::At { at: now + TimeDelta::days(5) }),
            ],
        );
        let items = vec![
            group_item(
                "antigravity-local",
                "gemini",
                "Antigravity · Gemini",
                Some("AG-G"),
                &[
                    (WindowKey::FiveHours, "gemini-5h"),
                    (WindowKey::Week, "gemini-1w"),
                ],
            ),
            group_item(
                "antigravity-local",
                "others",
                "Antigravity · Others",
                Some("AG-O"),
                &[
                    (WindowKey::FiveHours, "others-5h"),
                    (WindowKey::Week, "others-1w"),
                ],
            ),
        ];
        let report = run_eval(
            &[snapshot],
            items,
            &[("antigravity-local", true)],
            &QueryOptions::default(),
            now,
        );
        assert_eq!(report.targets.len(), 2);
        let gemini = &report.targets[0];
        let others = &report.targets[1];
        assert_eq!(gemini.id, "antigravity-local:gemini");
        assert_eq!(gemini.group_id.as_deref(), Some("gemini"));
        assert!(!gemini.available);
        assert_eq!(gemini.availability.state, AvailabilityState::Exhausted);

        assert_eq!(others.id, "antigravity-local:others");
        assert_eq!(others.group_id.as_deref(), Some("others"));
        assert!(others.available);
        assert_eq!(others.availability.state, AvailabilityState::Available);
        assert_eq!(report.recommended.as_deref(), Some("antigravity-local:others"));
    }

    #[test]
    fn past_reset_never_fabricates_recovery_and_marks_stale() {
        let now = base_time();
        let past_reset = now - TimeDelta::minutes(15);
        let snapshot = make_snapshot(
            "opendesign-local",
            "opendesign",
            "OpenDesign",
            Status::Healthy,
            Some(now - TimeDelta::minutes(20)),
            None,
            vec![
                ratio_meter("5h", 0.0, Reset::At { at: past_reset }),
                ratio_meter("1w", 80.0, Reset::At { at: now + TimeDelta::days(3) }),
            ],
        );
        let item = group_item(
            "opendesign-local",
            "main",
            "OpenDesign",
            Some("OD"),
            &[(WindowKey::FiveHours, "5h"), (WindowKey::Week, "1w")],
        );
        let report = run_eval(
            &[snapshot],
            vec![item],
            &[("opendesign-local", true)],
            &QueryOptions::default(),
            now,
        );
        let target = &report.targets[0];
        assert!(!target.available);
        assert_eq!(target.availability.state, AvailabilityState::Exhausted);
        assert!(target.stale);
        assert_eq!(report.summary.stale, 1);
        let w5 = target.windows[&WindowKey::FiveHours].as_ref().unwrap();
        assert!(w5.reset_passed);
        assert_eq!(w5.resets_in_seconds, Some(0));
        assert_eq!(w5.reset_at, Some(past_reset));
    }

    #[test]
    fn strict_fresh_rejects_stale_cache_while_default_allows_it() {
        let now = base_time();
        let snapshot = make_snapshot(
            "codex-local",
            "codex",
            "Codex",
            Status::StaleCache,
            Some(now - TimeDelta::hours(2)),
            Some("cache_stale"),
            vec![ratio_meter("1w", 55.0, Reset::At { at: now + TimeDelta::days(2) })],
        );
        let item = group_item(
            "codex-local",
            "main",
            "Codex",
            Some("CX"),
            &[(WindowKey::Week, "1w")],
        );

        let relaxed = run_eval(
            &[snapshot.clone()],
            vec![item.clone()],
            &[("codex-local", true)],
            &QueryOptions {
                strict_fresh: false,
                ..QueryOptions::default()
            },
            now,
        );
        assert!(relaxed.targets[0].available);
        assert!(relaxed.targets[0].stale);
        assert_eq!(relaxed.targets[0].availability.state, AvailabilityState::Available);

        let strict = run_eval(
            &[snapshot],
            vec![item],
            &[("codex-local", true)],
            &QueryOptions {
                strict_fresh: true,
                ..QueryOptions::default()
            },
            now,
        );
        assert!(!strict.targets[0].available);
        assert!(strict.targets[0].stale);
        assert_eq!(strict.targets[0].availability.state, AvailabilityState::Stale);
        assert_eq!(strict.recommended, None);
    }

    #[test]
    fn reset_and_remaining_sorts_rank_available_first_with_proper_tiebreaks() {
        let now = base_time();
        let s_exhausted_late = make_snapshot(
            "acct-ex-late",
            "codex",
            "ExLate",
            Status::Healthy,
            Some(now),
            None,
            vec![ratio_meter("1w", 0.0, Reset::At { at: now + TimeDelta::days(4) })],
        );
        let s_exhausted_soon = make_snapshot(
            "acct-ex-soon",
            "codex",
            "ExSoon",
            Status::Healthy,
            Some(now),
            None,
            vec![ratio_meter("1w", 0.0, Reset::At { at: now + TimeDelta::hours(6) })],
        );
        let s_avail_late_high = make_snapshot(
            "acct-late-high",
            "opendesign",
            "LateHigh",
            Status::Healthy,
            Some(now),
            None,
            vec![
                ratio_meter("5h", 90.0, Reset::At { at: now + TimeDelta::hours(1) }),
                ratio_meter("1w", 90.0, Reset::At { at: now + TimeDelta::days(5) }),
            ],
        );
        let s_avail_soon_low = make_snapshot(
            "acct-soon-low",
            "codex",
            "SoonLow",
            Status::Healthy,
            Some(now),
            None,
            vec![ratio_meter("1w", 30.0, Reset::At { at: now + TimeDelta::days(1) })],
        );
        let s_avail_soon_high = make_snapshot(
            "acct-soon-high",
            "opencode-go",
            "SoonHigh",
            Status::Healthy,
            Some(now),
            None,
            vec![
                ratio_meter("5h", 80.0, Reset::At { at: now + TimeDelta::hours(4) }),
                ratio_meter("1w", 75.0, Reset::At { at: now + TimeDelta::days(1) }),
            ],
        );
        let snapshots = vec![
            s_exhausted_late,
            s_exhausted_soon,
            s_avail_late_high,
            s_avail_soon_low,
            s_avail_soon_high,
        ];
        let items = vec![
            group_item("acct-ex-late", "main", "ExLate", None, &[(WindowKey::Week, "1w")]),
            group_item("acct-ex-soon", "main", "ExSoon", None, &[(WindowKey::Week, "1w")]),
            group_item(
                "acct-late-high",
                "main",
                "LateHigh",
                None,
                &[(WindowKey::FiveHours, "5h"), (WindowKey::Week, "1w")],
            ),
            group_item("acct-soon-low", "main", "SoonLow", None, &[(WindowKey::Week, "1w")]),
            group_item(
                "acct-soon-high",
                "main",
                "SoonHigh",
                None,
                &[(WindowKey::FiveHours, "5h"), (WindowKey::Week, "1w")],
            ),
        ];
        let enabled = [
            ("acct-ex-late", true),
            ("acct-ex-soon", true),
            ("acct-late-high", true),
            ("acct-soon-low", true),
            ("acct-soon-high", true),
        ];

        // Reset sort with sort_window = Week:
        // Available first: acct-soon-high (1d, 75%) > acct-soon-low (1d, 30%) > acct-late-high (5d, 90%)
        // Unavailable next: acct-ex-soon (6h) > acct-ex-late (4d)
        let reset_report = run_eval(
            &snapshots,
            items.clone(),
            &enabled,
            &QueryOptions {
                sort: QuerySort::Reset,
                sort_window: Some(WindowKey::Week),
                ..QueryOptions::default()
            },
            now,
        );
        let ids: Vec<_> = reset_report.targets.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "acct-soon-high",
                "acct-soon-low",
                "acct-late-high",
                "acct-ex-soon",
                "acct-ex-late",
            ]
        );
        assert_eq!(reset_report.recommended.as_deref(), Some("acct-soon-high"));

        // Remaining sort:
        // Available first by effective_remaining_percent desc:
        // acct-late-high (90%) > acct-soon-high (75%) > acct-soon-low (30%)
        let rem_report = run_eval(
            &snapshots,
            items,
            &enabled,
            &QueryOptions {
                sort: QuerySort::Remaining,
                only_available: true,
                ..QueryOptions::default()
            },
            now,
        );
        let rem_ids: Vec<_> = rem_report.targets.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(rem_ids, vec!["acct-late-high", "acct-soon-high", "acct-soon-low"]);
        assert_eq!(rem_report.recommended.as_deref(), Some("acct-late-high"));
        assert_eq!(rem_report.summary.total, 3);
        assert_eq!(rem_report.summary.unavailable, 0);
    }

    #[test]
    fn target_filtering_balance_only_inclusion_and_unmatched_selectors() {
        let now = base_time();
        let s_od = make_snapshot(
            "opendesign-local",
            "opendesign",
            "OpenDesign",
            Status::Healthy,
            Some(now),
            None,
            vec![ratio_meter("5h", 80.0, Reset::At { at: now + TimeDelta::hours(2) })],
        );
        let s_ds = make_snapshot(
            "deepseek-local",
            "deepseek",
            "DeepSeek",
            Status::Healthy,
            Some(now),
            None,
            vec![balance_meter("balance-usd", "USD", Unit::Usd, "12.50")],
        );
        let s_disabled = make_snapshot(
            "disabled-local",
            "codex",
            "Disabled",
            Status::Healthy,
            Some(now),
            None,
            vec![ratio_meter("1w", 100.0, Reset::At { at: now + TimeDelta::days(3) })],
        );
        let items = vec![
            group_item("opendesign-local", "main", "OpenDesign", Some("OD"), &[(WindowKey::FiveHours, "5h")]),
            balance_item("deepseek-local", "balance-usd", "DeepSeek · USD", Some("DS"), true),
            group_item("disabled-local", "main", "Disabled", None, &[(WindowKey::Week, "1w")]),
        ];
        let snapshots = vec![s_od, s_ds, s_disabled];
        let enabled = [
            ("opendesign-local", true),
            ("deepseek-local", true),
            ("disabled-local", false),
        ];

        // Default query excludes balance-only deepseek, includes disabled subscription as Disabled.
        let default_report = run_eval(&snapshots, items.clone(), &enabled, &QueryOptions::default(), now);
        assert_eq!(default_report.targets.len(), 2);
        assert_eq!(default_report.targets[0].id, "opendesign-local");
        assert_eq!(default_report.targets[1].id, "disabled-local");
        assert!(!default_report.targets[1].available);
        assert_eq!(
            default_report.targets[1].availability.state,
            AvailabilityState::Disabled
        );

        // Explicit --provider deepseek automatically includes balance-only deepseek without --include-balances.
        let ds_report = run_eval(
            &snapshots,
            items.clone(),
            &enabled,
            &QueryOptions {
                providers: vec!["deepseek".into()],
                ..QueryOptions::default()
            },
            now,
        );
        assert_eq!(ds_report.targets.len(), 1);
        assert_eq!(ds_report.targets[0].id, "deepseek-local:balance:balance-usd");
        assert!(ds_report.targets[0].available);

        // Target selector matching + unmatched_targets tracking.
        let filtered = run_eval(
            &snapshots,
            items,
            &enabled,
            &QueryOptions {
                targets: vec![
                    "opendesign-local".into(),
                    "deepseek-local".into(),
                    "ghost-target".into(),
                    "ghost-target".into(),
                ],
                ..QueryOptions::default()
            },
            now,
        );
        assert_eq!(filtered.targets.len(), 2);
        assert_eq!(filtered.unmatched_targets, vec!["ghost-target"]);
    }

    #[test]
    fn non_healthy_statuses_missing_observations_and_balance_zero_states() {
        let now = base_time();
        let s_auth = make_snapshot(
            "acct-auth",
            "codex",
            "Auth",
            Status::AuthExpired,
            Some(now - TimeDelta::minutes(5)),
            Some("auth_required"),
            vec![ratio_meter("1w", 80.0, Reset::At { at: now + TimeDelta::days(2) })],
        );
        let s_rl = make_snapshot(
            "acct-rl",
            "codex",
            "RL",
            Status::RateLimited,
            Some(now - TimeDelta::minutes(2)),
            Some("http_429"),
            vec![ratio_meter("1w", 50.0, Reset::At { at: now + TimeDelta::days(2) })],
        );
        let s_err = make_snapshot(
            "acct-err",
            "codex",
            "Err",
            Status::AdapterError,
            None,
            Some("not_fetched"),
            vec![],
        );
        let s_empty = make_snapshot(
            "acct-empty",
            "codex",
            "Empty",
            Status::Healthy,
            Some(now),
            None,
            vec![],
        );
        let s_bal_zero = make_snapshot(
            "ds-zero",
            "deepseek",
            "DS Zero",
            Status::Healthy,
            Some(now),
            None,
            vec![balance_meter("balance-usd", "USD", Unit::Usd, "0.00")],
        );
        let s_bal_tiny = make_snapshot(
            "ds-tiny",
            "deepseek",
            "DS Tiny",
            Status::Healthy,
            Some(now),
            None,
            vec![balance_meter("balance-usd", "USD", Unit::Usd, "0.0001")],
        );
        let items = vec![
            group_item("acct-auth", "main", "Auth", None, &[(WindowKey::Week, "1w")]),
            group_item("acct-rl", "main", "RL", None, &[(WindowKey::Week, "1w")]),
            group_item("acct-err", "main", "Err", None, &[]),
            group_item("acct-empty", "main", "Empty", None, &[]),
            balance_item("ds-zero", "balance-usd", "DS Zero · USD", None, true),
            balance_item("ds-tiny", "balance-usd", "DS Tiny · USD", None, true),
        ];
        let enabled = [
            ("acct-auth", true),
            ("acct-rl", true),
            ("acct-err", true),
            ("acct-empty", true),
            ("ds-zero", true),
            ("ds-tiny", true),
        ];
        let report = run_eval(
            &[s_auth, s_rl, s_err, s_empty, s_bal_zero, s_bal_tiny],
            items,
            &enabled,
            &QueryOptions {
                include_balances: true,
                ..QueryOptions::default()
            },
            now,
        );
        let states: Vec<_> = report
            .targets
            .iter()
            .map(|t| (t.id.as_str(), t.available, t.availability.state))
            .collect();
        assert_eq!(
            states,
            vec![
                ("acct-auth", false, AvailabilityState::AuthExpired),
                ("acct-rl", false, AvailabilityState::RateLimited),
                ("acct-err", false, AvailabilityState::Error),
                ("acct-empty", false, AvailabilityState::Unknown),
                ("ds-zero:balance:balance-usd", false, AvailabilityState::Exhausted),
                ("ds-tiny:balance:balance-usd", true, AvailabilityState::Available),
            ]
        );
        assert_eq!(
            report.recommended.as_deref(),
            Some("ds-tiny:balance:balance-usd")
        );
    }

    #[test]
    fn next_reset_falls_back_to_evaluated_windows_and_only_available_keeps_matched_selectors() {
        let now = base_time();
        let reset_1w = now + TimeDelta::days(2);
        let s_codex = make_snapshot(
            "codex-local",
            "codex",
            "Codex",
            Status::Healthy,
            Some(now),
            None,
            vec![ratio_meter("1w", 70.0, Reset::At { at: reset_1w })],
        );
        let s_exhausted = make_snapshot(
            "ocg-local",
            "opencode-go",
            "OCG",
            Status::Healthy,
            Some(now),
            None,
            vec![ratio_meter("5h", 0.0, Reset::At { at: now + TimeDelta::hours(1) })],
        );
        let items = vec![
            group_item("codex-local", "main", "Codex", None, &[(WindowKey::Week, "1w")]),
            group_item("ocg-local", "main", "OCG", None, &[(WindowKey::FiveHours, "5h")]),
        ];

        // Request only [5h], but codex only has 1w -> next_reset falls back to evaluated 1w.
        // Also ocg-local matches --target before --only-available filters it out, so unmatched_targets is empty.
        let report = run_eval(
            &[s_codex, s_exhausted],
            items,
            &[("codex-local", true), ("ocg-local", true)],
            &QueryOptions {
                windows: vec![WindowKey::FiveHours],
                only_available: true,
                targets: vec!["codex-local:main".into(), "ocg-local".into()],
                ..QueryOptions::default()
            },
            now,
        );
        assert_eq!(report.requested_windows, vec![WindowKey::FiveHours]);
        assert!(report.unmatched_targets.is_empty());
        assert_eq!(report.targets.len(), 1);
        let next = report.targets[0].next_reset.as_ref().unwrap();
        assert_eq!(next.window, WindowKey::Week);
        assert_eq!(next.at, reset_1w);
        assert_eq!(next.in_seconds, 2 * 86400);
    }

    #[test]
    fn window_normalization_and_selector_matching_helpers() {
        assert_eq!(parse_window_key("5h"), Some(WindowKey::FiveHours));
        assert_eq!(parse_window_key(" 1W "), Some(WindowKey::Week));
        assert_eq!(parse_window_key("1m"), Some(WindowKey::Month));
        assert_eq!(parse_window_key("24h"), None);

        assert_eq!(
            normalize_windows(&[]),
            vec![WindowKey::FiveHours, WindowKey::Week]
        );
        assert_eq!(
            normalize_windows(&[WindowKey::Month, WindowKey::FiveHours, WindowKey::Month]),
            vec![WindowKey::FiveHours, WindowKey::Month]
        );

        let ag = group_item("antigravity-local", "gemini", "AG Gemini", None, &[]);
        let (tid, gid) = canonical_target_id(&ag);
        assert_eq!(tid, "antigravity-local:gemini");
        assert_eq!(gid.as_deref(), Some("gemini"));
        assert!(target_matches(
            &tid,
            &ag.id,
            "antigravity-local",
            gid.as_deref(),
            "antigravity-local:gemini"
        ));
        assert!(target_matches(
            &tid,
            &ag.id,
            "antigravity-local",
            gid.as_deref(),
            "display:antigravity-local:gemini"
        ));
        assert!(target_matches(
            &tid,
            &ag.id,
            "antigravity-local",
            gid.as_deref(),
            "antigravity-local"
        ));
        assert!(!target_matches(
            &tid,
            &ag.id,
            "antigravity-local",
            gid.as_deref(),
            "antigravity-local:others"
        ));

        let bal = balance_item("deepseek-local", "balance-usd", "DS USD", None, true);
        let (btid, bgid) = canonical_target_id(&bal);
        assert_eq!(btid, "deepseek-local:balance:balance-usd");
        assert_eq!(bgid, None);
        assert!(target_matches(
            &btid,
            &bal.id,
            "deepseek-local",
            None,
            "deepseek-local:balance-usd"
        ));
        assert!(target_matches(
            &btid,
            &bal.id,
            "deepseek-local",
            None,
            "deepseek-local"
        ));
    }

    #[test]
    fn report_json_wire_shape_and_round_trip() {
        let now = base_time();
        let reset_5h = now + TimeDelta::hours(2);
        let reset_1w = now + TimeDelta::days(3);
        let s_od = make_snapshot(
            "opendesign-local",
            "opendesign",
            "OpenDesign",
            Status::Healthy,
            Some(now - TimeDelta::seconds(10)),
            None,
            vec![
                amount_meter("5h", Unit::Credit, "300", "200", "500", Reset::At { at: reset_5h }),
                ratio_meter("1w", 80.0, Reset::At { at: reset_1w }),
            ],
        );
        let s_ds = make_snapshot(
            "deepseek-local",
            "deepseek",
            "DeepSeek",
            Status::Healthy,
            Some(now - TimeDelta::seconds(5)),
            None,
            vec![balance_meter("balance-usd", "USD", Unit::Usd, "15.25")],
        );
        let items = vec![
            group_item(
                "opendesign-local",
                "main",
                "OpenDesign",
                Some("OD"),
                &[(WindowKey::FiveHours, "5h"), (WindowKey::Week, "1w")],
            ),
            balance_item("deepseek-local", "balance-usd", "DeepSeek · USD", Some("DS"), true),
        ];
        let report = run_eval(
            &[s_od, s_ds],
            items,
            &[("opendesign-local", true), ("deepseek-local", true)],
            &QueryOptions {
                include_balances: true,
                ..QueryOptions::default()
            },
            now,
        );
        let wire = serde_json::to_value(&report).unwrap();
        assert_eq!(wire["schemaVersion"], 1);
        assert_eq!(wire["requestedWindows"], serde_json::json!(["5h", "1w"]));
        assert_eq!(wire["sort"], "order");
        assert!(wire.get("unmatchedTargets").is_none());
        assert_eq!(wire["targets"][0]["kind"], "subscription");
        assert_eq!(wire["targets"][0]["windows"]["5h"]["unit"], "credit");
        assert!(wire["targets"][0]["windows"]["1w"].get("unit").is_none());
        assert!(wire["targets"][0].get("balance").is_none());
        assert_eq!(wire["targets"][1]["kind"], "balance");
        assert!(wire["targets"][1].get("windows").is_none());
        assert_eq!(wire["targets"][1]["balance"]["unit"], "USD");

        let round_tripped: QuotaQueryReport = serde_json::from_value(wire).unwrap();
        assert_eq!(round_tripped, report);
    }

    #[test]
    fn strict_fresh_rejects_healthy_snapshot_with_passed_reset_while_exhausted_stays_exhausted() {
        let now = base_time();
        let past_reset = now - TimeDelta::minutes(5);
        let future_reset = now + TimeDelta::days(3);

        // Non-exhausted Healthy snapshot with a passed reset timestamp.
        let passed_non_exhausted = make_snapshot(
            "opendesign-local",
            "opendesign",
            "OpenDesign",
            Status::Healthy,
            Some(now - TimeDelta::minutes(10)),
            None,
            vec![
                ratio_meter("5h", 45.0, Reset::At { at: past_reset }),
                ratio_meter("1w", 80.0, Reset::At { at: future_reset }),
            ],
        );
        // Exhausted Healthy snapshot with a passed reset timestamp.
        let passed_exhausted = make_snapshot(
            "opencode-go-app",
            "opencode-go",
            "OpenCode Go",
            Status::Healthy,
            Some(now - TimeDelta::minutes(10)),
            None,
            vec![
                ratio_meter("5h", 0.0, Reset::At { at: past_reset }),
                ratio_meter("1w", 80.0, Reset::At { at: future_reset }),
            ],
        );
        let items = vec![
            group_item(
                "opendesign-local",
                "main",
                "OpenDesign",
                Some("OD"),
                &[(WindowKey::FiveHours, "5h"), (WindowKey::Week, "1w")],
            ),
            group_item(
                "opencode-go-app",
                "main",
                "OpenCode Go",
                Some("OCG"),
                &[(WindowKey::FiveHours, "5h"), (WindowKey::Week, "1w")],
            ),
        ];
        let snapshots = vec![passed_non_exhausted, passed_exhausted];
        let enabled = [("opendesign-local", true), ("opencode-go-app", true)];

        // strict_fresh: false -> non-exhausted passed reset stays available (but stale: true);
        // exhausted passed reset stays Exhausted (never fabricates recovery).
        let relaxed = run_eval(
            &snapshots,
            items.clone(),
            &enabled,
            &QueryOptions {
                strict_fresh: false,
                ..QueryOptions::default()
            },
            now,
        );
        assert!(relaxed.targets[0].available);
        assert!(relaxed.targets[0].stale);
        assert_eq!(relaxed.targets[0].availability.state, AvailabilityState::Available);
        assert!(!relaxed.targets[1].available);
        assert!(relaxed.targets[1].stale);
        assert_eq!(relaxed.targets[1].availability.state, AvailabilityState::Exhausted);

        // strict_fresh: true -> non-exhausted passed reset becomes Stale (reason: "reset_passed");
        // exhausted passed reset STILL stays Exhausted (never downgraded to Stale).
        let strict = run_eval(
            &snapshots,
            items,
            &enabled,
            &QueryOptions {
                strict_fresh: true,
                ..QueryOptions::default()
            },
            now,
        );
        assert!(!strict.targets[0].available);
        assert!(strict.targets[0].stale);
        assert_eq!(strict.targets[0].availability.state, AvailabilityState::Stale);
        assert_eq!(
            strict.targets[0].availability.reason.as_deref(),
            Some("reset_passed")
        );
        assert!(!strict.targets[1].available);
        assert!(strict.targets[1].stale);
        assert_eq!(strict.targets[1].availability.state, AvailabilityState::Exhausted);
        assert_eq!(strict.recommended, None);
    }

    #[test]
    fn balance_only_account_with_empty_main_group_skips_ghost_subscription_and_exposes_balances() {
        let now = base_time();
        let s_cc = make_snapshot(
            "command-code-local",
            "command-code",
            "Command Code",
            Status::Healthy,
            Some(now - TimeDelta::seconds(10)),
            None,
            vec![
                balance_meter("included-credits", "Included", Unit::Credit, "120"),
                balance_meter("purchased-credits", "Purchased", Unit::Credit, "0"),
                balance_meter("free-credits", "Free", Unit::Credit, "50"),
            ],
        );
        let s_od = make_snapshot(
            "opendesign-local",
            "opendesign",
            "OpenDesign",
            Status::Healthy,
            Some(now - TimeDelta::seconds(5)),
            None,
            vec![ratio_meter("1w", 80.0, Reset::At { at: now + TimeDelta::days(3) })],
        );
        let s_cold_err = make_snapshot(
            "broken-local",
            "command-code",
            "Broken",
            Status::AdapterError,
            None,
            Some("not_fetched"),
            vec![],
        );
        let items = vec![
            // Simulates quota_adapters::display::catalog emitting an empty main group alongside balances.
            group_item("command-code-local", "main", "Command Code", Some("CC"), &[]),
            balance_item(
                "command-code-local",
                "included-credits",
                "Command Code · Included",
                Some("CC"),
                true,
            ),
            balance_item(
                "command-code-local",
                "purchased-credits",
                "Command Code · Purchased",
                Some("CC"),
                true,
            ),
            balance_item(
                "command-code-local",
                "free-credits",
                "Command Code · Free",
                Some("CC"),
                true,
            ),
            group_item(
                "opendesign-local",
                "main",
                "OpenDesign",
                Some("OD"),
                &[(WindowKey::Week, "1w")],
            ),
            // Empty group with NO balances (cold AdapterError) must NOT be skipped.
            group_item("broken-local", "main", "Broken", Some("BR"), &[]),
        ];
        let snapshots = vec![s_cc, s_od, s_cold_err];
        let enabled = [
            ("command-code-local", true),
            ("opendesign-local", true),
            ("broken-local", true),
        ];

        // 1. Default query omits the ghost command-code main group and its balances, while keeping broken-local.
        let default_report = run_eval(&snapshots, items.clone(), &enabled, &QueryOptions::default(), now);
        let default_ids: Vec<_> = default_report.targets.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(default_ids, vec!["opendesign-local", "broken-local"]);
        assert_eq!(default_report.targets[1].availability.state, AvailabilityState::Error);

        // 2. --include-balances exposes all 3 balance rows and NO ghost unknown subscription row.
        let with_balances = run_eval(
            &snapshots,
            items.clone(),
            &enabled,
            &QueryOptions {
                include_balances: true,
                ..QueryOptions::default()
            },
            now,
        );
        let bal_ids: Vec<_> = with_balances.targets.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            bal_ids,
            vec![
                "command-code-local:balance:included-credits",
                "command-code-local:balance:purchased-credits",
                "command-code-local:balance:free-credits",
                "opendesign-local",
                "broken-local",
            ]
        );
        assert!(with_balances.targets[0].available);
        assert!(!with_balances.targets[1].available);
        assert_eq!(
            with_balances.targets[1].availability.state,
            AvailabilityState::Exhausted
        );
        assert!(with_balances.targets[2].available);

        // 3. Explicit --provider command-code returns all 3 balances (and broken-local) without ghost unknown row.
        let by_provider = run_eval(
            &snapshots,
            items.clone(),
            &enabled,
            &QueryOptions {
                providers: vec!["command-code".into()],
                ..QueryOptions::default()
            },
            now,
        );
        let provider_ids: Vec<_> = by_provider.targets.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            provider_ids,
            vec![
                "command-code-local:balance:included-credits",
                "command-code-local:balance:purchased-credits",
                "command-code-local:balance:free-credits",
                "broken-local",
            ]
        );

        // 4. Explicit --target command-code-local matches all 3 balances with empty unmatched_targets.
        let by_target = run_eval(
            &snapshots,
            items,
            &enabled,
            &QueryOptions {
                targets: vec!["command-code-local".into()],
                ..QueryOptions::default()
            },
            now,
        );
        assert!(by_target.unmatched_targets.is_empty());
        assert_eq!(by_target.targets.len(), 3);
        assert!(by_target
            .targets
            .iter()
            .all(|t| t.kind == TargetKind::Balance));
    }

    #[test]
    fn sort_reset_with_sort_window_prioritizes_targets_having_that_window_over_fallback() {
        let now = base_time();
        // Target A: has upcoming 1w in 20h (Tier 0)
        let s_a = make_snapshot(
            "target-a-1w-20h",
            "opendesign",
            "A",
            Status::Healthy,
            Some(now),
            None,
            vec![
                ratio_meter("5h", 90.0, Reset::At { at: now + TimeDelta::hours(4) }),
                ratio_meter("1w", 80.0, Reset::At { at: now + TimeDelta::hours(20) }),
            ],
        );
        // Target B: 5h-only resetting in 2h, NO 1w window (Tier 1 fallback)
        let s_b = make_snapshot(
            "target-b-5h-2h",
            "opencode-go",
            "B",
            Status::Healthy,
            Some(now),
            None,
            vec![ratio_meter("5h", 95.0, Reset::At { at: now + TimeDelta::hours(2) })],
        );
        // Target C: has upcoming 1w in 30h (Tier 0)
        let s_c = make_snapshot(
            "target-c-1w-30h",
            "codex",
            "C",
            Status::Healthy,
            Some(now),
            None,
            vec![ratio_meter("1w", 70.0, Reset::At { at: now + TimeDelta::hours(30) })],
        );
        // Target D: 1w reset unknown, 5h resetting in 1h (Tier 1 fallback)
        let s_d = make_snapshot(
            "target-d-1w-unk-5h-1h",
            "opencode-go",
            "D",
            Status::Healthy,
            Some(now),
            None,
            vec![
                ratio_meter("5h", 60.0, Reset::At { at: now + TimeDelta::hours(1) }),
                ratio_meter("1w", 60.0, Reset::Unknown),
            ],
        );
        // Target E: 1w reset unknown, no other window (Tier 2)
        let s_e = make_snapshot(
            "target-e-no-reset",
            "codex",
            "E",
            Status::Healthy,
            Some(now),
            None,
            vec![ratio_meter("1w", 50.0, Reset::Unknown)],
        );
        let items = vec![
            group_item("target-b-5h-2h", "main", "B", None, &[(WindowKey::FiveHours, "5h")]),
            group_item("target-e-no-reset", "main", "E", None, &[(WindowKey::Week, "1w")]),
            group_item("target-c-1w-30h", "main", "C", None, &[(WindowKey::Week, "1w")]),
            group_item(
                "target-d-1w-unk-5h-1h",
                "main",
                "D",
                None,
                &[(WindowKey::FiveHours, "5h"), (WindowKey::Week, "1w")],
            ),
            group_item(
                "target-a-1w-20h",
                "main",
                "A",
                None,
                &[(WindowKey::FiveHours, "5h"), (WindowKey::Week, "1w")],
            ),
        ];
        let report = run_eval(
            &[s_b, s_e, s_c, s_d, s_a],
            items,
            &[
                ("target-a-1w-20h", true),
                ("target-b-5h-2h", true),
                ("target-c-1w-30h", true),
                ("target-d-1w-unk-5h-1h", true),
                ("target-e-no-reset", true),
            ],
            &QueryOptions {
                sort: QuerySort::Reset,
                sort_window: Some(WindowKey::Week),
                ..QueryOptions::default()
            },
            now,
        );
        let ids: Vec<_> = report.targets.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "target-a-1w-20h",
                "target-c-1w-30h",
                "target-d-1w-unk-5h-1h",
                "target-b-5h-2h",
                "target-e-no-reset",
            ]
        );
        assert_eq!(report.recommended.as_deref(), Some("target-a-1w-20h"));
    }

    #[test]
    fn credit_pools_integrate_cleanly_without_polluting_windows_and_sort_by_expiry() {
        use crate::credits::{
            build_manual_snapshot, evaluate_pool, CreditLot, LotExpiry, OPENAI_CREDITS_POOL_ID,
            TRAE_CN_POOL_ID, WORKBUDDY_AI_POOL_ID,
        };
        use chrono::NaiveDate;

        let now = base_time();
        let today = now.date_naive();

        let s_od = make_snapshot(
            "opendesign-local",
            "opendesign",
            "OpenDesign",
            Status::Healthy,
            Some(now),
            None,
            vec![ratio_meter("1w", 80.0, Reset::At { at: now + TimeDelta::days(5) })],
        );
        let items = vec![group_item(
            "opendesign-local",
            "main",
            "OpenDesign",
            Some("OD"),
            &[(WindowKey::Week, "1w")],
        )];
        let catalog = DisplayCatalog::new(items);
        let mut config = DisplayConfig::default();
        config.reconcile(&catalog);
        let rows = resolve_display_items(std::slice::from_ref(&s_od), &catalog, &config);
        let enabled: HashMap<String, bool> = [("opendesign-local".into(), true)].into_iter().collect();

        // Pool 1: WorkBuddy expiring in 2 days (soonest!)
        let wb_snap = build_manual_snapshot(
            WORKBUDDY_AI_POOL_ID,
            Some(500000),
            Some(245000),
            vec![CreditLot {
                lot_id: None,
                source: Some("checkin".into()),
                scope: None,
                total_minor: None,
                remaining_minor: 50000,
                received_on: None,
                effective_at: None,
                expiry: LotExpiry::Date {
                    date: NaiveDate::from_ymd_opt(2026, 12, 31).unwrap(),
                    tz_offset_minutes: Some(480),
                },
            }],
            None,
            now,
        )
        .unwrap();
        let wb_pool = evaluate_pool(WORKBUDDY_AI_POOL_ID, Some(&wb_snap), None, now, today);

        // Pool 2: Trae CN expiring in 10 days
        let tc_snap = build_manual_snapshot(
            TRAE_CN_POOL_ID,
            Some(4000),
            Some(3200),
            vec![CreditLot {
                lot_id: None,
                source: Some("membership".into()),
                scope: None,
                total_minor: Some(4000),
                remaining_minor: 3200,
                received_on: None,
                effective_at: None,
                expiry: LotExpiry::Date {
                    date: NaiveDate::from_ymd_opt(2027, 1, 8).unwrap(),
                    tz_offset_minutes: Some(480),
                },
            }],
            None,
            now,
        )
        .unwrap();
        let tc_pool = evaluate_pool(TRAE_CN_POOL_ID, Some(&tc_snap), None, now, today);

        // Pool 3: OpenAI exhausted ($0.00)
        let oa_snap = build_manual_snapshot(
            OPENAI_CREDITS_POOL_ID,
            Some(10000),
            Some(0),
            vec![],
            None,
            now,
        )
        .unwrap();
        let oa_pool = evaluate_pool(OPENAI_CREDITS_POOL_ID, Some(&oa_snap), None, now, today);

        let pools = vec![tc_pool, oa_pool, wb_pool];

        // 1. Default query excludes credit pools (100% backward compatible).
        let default_report = evaluate_query_with_credits(
            &rows,
            &enabled,
            &pools,
            &QueryOptions::default(),
            now,
        );
        assert_eq!(default_report.targets.len(), 1);
        assert_eq!(default_report.targets[0].id, "opendesign-local");

        // 2. Explicit --provider trae-cn auto-includes Trae CN even without include_credits.
        let by_provider = evaluate_query_with_credits(
            &rows,
            &enabled,
            &pools,
            &QueryOptions {
                providers: vec!["trae-cn".into()],
                ..QueryOptions::default()
            },
            now,
        );
        assert_eq!(by_provider.targets.len(), 1);
        let tc = &by_provider.targets[0];
        assert_eq!(tc.id, TRAE_CN_POOL_ID);
        assert_eq!(tc.kind, TargetKind::CreditPool);
        assert!(tc.available);
        assert!(tc.windows.is_empty());
        assert!(tc.next_reset.is_none());
        let tc_json = serde_json::to_value(tc).unwrap();
        assert!(tc_json.get("windows").is_none());
        assert_eq!(tc_json["creditPool"]["remainingMinor"], 3200);

        // 3. include_credits + --sort reset ranks soonest expiring pool ahead of later resets/expiries,
        //    and puts exhausted OpenAI pool last.
        let sorted = evaluate_query_with_credits(
            &rows,
            &enabled,
            &pools,
            &QueryOptions {
                include_credits: true,
                sort: QuerySort::Reset,
                ..QueryOptions::default()
            },
            now,
        );
        let ids: Vec<_> = sorted.targets.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                WORKBUDDY_AI_POOL_ID,
                "opendesign-local",
                TRAE_CN_POOL_ID,
                OPENAI_CREDITS_POOL_ID,
            ]
        );
        assert!(!sorted.targets[3].available);
        assert_eq!(
            sorted.targets[3].availability.state,
            AvailabilityState::Exhausted
        );

        // 4. Explicit --target workbuddy-ai matches without unmatched_targets.
        let by_target = evaluate_query_with_credits(
            &rows,
            &enabled,
            &pools,
            &QueryOptions {
                targets: vec![WORKBUDDY_AI_POOL_ID.into()],
                ..QueryOptions::default()
            },
            now,
        );
        assert!(by_target.unmatched_targets.is_empty());
        assert_eq!(by_target.targets.len(), 1);
        assert_eq!(by_target.targets[0].id, WORKBUDDY_AI_POOL_ID);
    }

    #[test]
    fn trae_provider_filters_distinguish_editions_and_support_trae_family_alias() {
        use crate::credits::{
            build_manual_snapshot, evaluate_pool, TRAE_AI_POOL_ID, TRAE_CN_POOL_ID,
            WORKBUDDY_AI_POOL_ID, WORKBUDDY_CN_POOL_ID,
        };

        let now = base_time();
        let today = now.date_naive();

        let snap_ai =
            build_manual_snapshot(TRAE_AI_POOL_ID, Some(2000), Some(1450), vec![], None, now)
                .unwrap();
        let snap_cn =
            build_manual_snapshot(TRAE_CN_POOL_ID, Some(4000), Some(3200), vec![], None, now)
                .unwrap();
        let snap_wb_ai = build_manual_snapshot(
            WORKBUDDY_AI_POOL_ID,
            Some(200000),
            Some(150000),
            vec![],
            None,
            now,
        )
        .unwrap();
        let snap_wb_cn = build_manual_snapshot(
            WORKBUDDY_CN_POOL_ID,
            Some(400000),
            Some(300000),
            vec![],
            None,
            now,
        )
        .unwrap();
        let pools = vec![
            evaluate_pool(TRAE_AI_POOL_ID, Some(&snap_ai), None, now, today),
            evaluate_pool(TRAE_CN_POOL_ID, Some(&snap_cn), None, now, today),
            evaluate_pool(WORKBUDDY_AI_POOL_ID, Some(&snap_wb_ai), None, now, today),
            evaluate_pool(WORKBUDDY_CN_POOL_ID, Some(&snap_wb_cn), None, now, today),
        ];
        let enabled = HashMap::new();

        // --provider trae-ai matches ONLY trae-ai-credits.
        let ai_only = evaluate_query_with_credits(
            &[],
            &enabled,
            &pools,
            &QueryOptions {
                providers: vec!["trae-ai".into()],
                ..QueryOptions::default()
            },
            now,
        );
        let ai_ids: Vec<_> = ai_only.targets.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ai_ids, vec![TRAE_AI_POOL_ID]);

        // --provider trae-cn matches ONLY trae-cn-credits.
        let cn_only = evaluate_query_with_credits(
            &[],
            &enabled,
            &pools,
            &QueryOptions {
                providers: vec!["trae-cn".into()],
                ..QueryOptions::default()
            },
            now,
        );
        let cn_ids: Vec<_> = cn_only.targets.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(cn_ids, vec![TRAE_CN_POOL_ID]);

        // --provider trae matches BOTH trae-ai-credits and trae-cn-credits.
        let both_trae = evaluate_query_with_credits(
            &[],
            &enabled,
            &pools,
            &QueryOptions {
                providers: vec!["trae".into()],
                ..QueryOptions::default()
            },
            now,
        );
        let both_ids: Vec<_> = both_trae.targets.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(both_ids, vec![TRAE_AI_POOL_ID, TRAE_CN_POOL_ID]);

        // --provider workbuddy continues matching both workbuddy-ai and workbuddy-cn.
        let both_wb = evaluate_query_with_credits(
            &[],
            &enabled,
            &pools,
            &QueryOptions {
                providers: vec!["workbuddy".into()],
                ..QueryOptions::default()
            },
            now,
        );
        let wb_ids: Vec<_> = both_wb.targets.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(wb_ids, vec![WORKBUDDY_AI_POOL_ID, WORKBUDDY_CN_POOL_ID]);
    }
}
