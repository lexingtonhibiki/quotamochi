//! Offline differential conformance tests verifying 100% agreement between Rust
//! `quota_core::{query, credits, state_machine}` and the Lean 4 verified oracle
//! (`formal/QuotaMochi/*.lean` -> `lake exe qm-oracle` -> `formal/vectors/*.v1.json`).
//!
//! Zero external test dependencies; 100% compatible with
//! `cargo test -p quota-core --test formal_conformance --locked --offline`.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, TimeDelta, Utc};
use quota_core::{
    config::HarnessConfig,
    credits::{
        build_manual_snapshot_for, evaluate_pool_with_spec, parse_minor, CreditLot,
        CreditPoolSnapshot, CustomCreditPoolDefinition, LotExpiry, LotStatus, PoolFreshness,
        ResolvedPoolSpec, CREDIT_POOL_SCHEMA_VERSION, CREDIT_STALE_AGE_SECS,
        DEFAULT_CUSTOM_POOL_POLL_SECONDS, DEFAULT_CUSTOM_POOL_TTL_SECONDS,
    },
    display::{
        resolve_display_items, DisplayCatalog, DisplayConfig, DisplayGroup, DisplayItem,
        DisplayItemId, DisplayMetric, ScalarKind, WindowBinding, WindowKey,
    },
    query::{
        evaluate_query, evaluate_query_with_credits, AvailabilityState, QueryOptions, QuerySort,
    },
    state_machine::{apply_outcome, apply_staleness, FetchOutcome},
    valid_id, Account, Limit, Meter, MeterKind, QuotaSnapshot, Reset, Source, Status, Unit,
};
use serde::Deserialize;

const SPEC_CONSTANTS_JSON: &str = include_str!("../../../formal/vectors/spec-constants.v1.json");
const QUERY_LATTICE_JSON: &str = include_str!("../../../formal/vectors/query-lattice.v1.json");
const CREDIT_POOLS_JSON: &str = include_str!("../../../formal/vectors/credit-pools.v1.json");

const SEC_PER_DAY: i64 = 86_400;

fn ts(secs: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(secs, 0).expect("valid unix timestamp")
}

// ---------------------------------------------------------------------------
// Vector 1: formal/vectors/spec-constants.v1.json
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpecConstantsVector {
    schema_version: u8,
    max_revision: u64,
    max_clock_skew_secs: i64,
    credit_stale_age_secs: i64,
    lot_validity_secs: i64,
    max_widget_credit_pools: usize,
    widget_min: [u32; 2],
    widget_max: [u32; 2],
    external_login_backoff_secs: Vec<u64>,
}

fn sample_healthy_snapshot(observed_at: DateTime<Utc>, revision: u64) -> QuotaSnapshot {
    QuotaSnapshot {
        schema_version: 1,
        revision,
        account: Account {
            id: "conformance-acc".into(),
            alias: "Conf".into(),
            name: "Conformance Account".into(),
            provider: "codex".into(),
        },
        source: Source::Live,
        status: Status::Healthy,
        observed_at: Some(observed_at),
        attempted_at: Some(observed_at),
        retry_at: None,
        problem: None,
        meters: vec![Meter {
            id: "five-hour".into(),
            label: "5h".into(),
            kind: MeterKind::Rolling,
            limit: Limit::Ratio {
                remaining_percent: 75.0,
            },
            reset: Reset::At {
                at: observed_at + TimeDelta::hours(5),
            },
        }],
        model_usage: Vec::new(),
    }
}

#[test]
fn spec_constants_and_state_machine_match_lean_oracle() {
    let spec: SpecConstantsVector =
        serde_json::from_str(SPEC_CONSTANTS_JSON).expect("parse spec-constants.v1.json");

    assert_eq!(spec.schema_version, 1);
    assert_eq!(spec.credit_stale_age_secs, CREDIT_STALE_AGE_SECS);
    assert_eq!(
        spec.credit_stale_age_secs as u64,
        DEFAULT_CUSTOM_POOL_TTL_SECONDS
    );
    assert_eq!(spec.lot_validity_secs, 30 * SEC_PER_DAY);
    assert_eq!(spec.max_widget_credit_pools, 4);
    assert_eq!(spec.widget_min, [140, 44]);
    assert_eq!(spec.widget_max, [720, 640]);
    assert_eq!(
        spec.external_login_backoff_secs,
        vec![60, 120, 240, 480, 900, 900]
    );

    let now = ts(1_798_545_600);

    // 1. MAX_REVISION ceiling: valid at MAX_REVISION, invalid at MAX_REVISION + 1.
    let at_max = sample_healthy_snapshot(now, spec.max_revision);
    assert!(
        at_max.validate().is_ok(),
        "snapshot at Lean MAX_REVISION must validate"
    );
    let over_max = sample_healthy_snapshot(now, spec.max_revision + 1);
    assert!(
        over_max.validate().is_err(),
        "snapshot above Lean MAX_REVISION must fail validation"
    );

    // 2. TTL expiry terminates even at MAX_REVISION (SnapshotScheduler.ttl_expiry_forces_stale_even_at_max_revision).
    let ttl_secs: u64 = 600;
    assert!(
        apply_staleness(&at_max, ttl_secs, now + TimeDelta::seconds(ttl_secs as i64)).is_none(),
        "exact boundary obs + ttl must remain Healthy"
    );
    let stale_at_max = apply_staleness(
        &at_max,
        ttl_secs,
        now + TimeDelta::seconds(ttl_secs as i64 + 1),
    )
    .expect("obs + ttl + 1 must transition to StaleCache even at MAX_REVISION");
    assert_eq!(stale_at_max.status, Status::StaleCache);
    assert_eq!(stale_at_max.revision, spec.max_revision);
    assert_eq!(stale_at_max.problem.as_deref(), Some("cache_stale"));
    assert!(stale_at_max.validate().is_ok());

    // 3. applyStaleness idempotence on non-Healthy snapshots.
    assert!(
        apply_staleness(&stale_at_max, 0, now + TimeDelta::days(365)).is_none(),
        "apply_staleness on StaleCache must return None"
    );

    // 4. Future clock-skew forces StaleCache independently of huge TTL.
    let at_skew_bound =
        sample_healthy_snapshot(now + TimeDelta::seconds(spec.max_clock_skew_secs), 1);
    assert!(
        apply_staleness(&at_skew_bound, 86_400 * 365, now).is_none(),
        "observed_at == now + maxClockSkewSecs must remain Healthy"
    );
    let past_skew_bound =
        sample_healthy_snapshot(now + TimeDelta::seconds(spec.max_clock_skew_secs + 1), 1);
    let skewed = apply_staleness(&past_skew_bound, 86_400 * 365, now)
        .expect("observed_at == now + maxClockSkewSecs + 1 must force StaleCache regardless of TTL");
    assert_eq!(skewed.status, Status::StaleCache);
    assert_eq!(skewed.problem.as_deref(), Some("cache_stale"));
    assert!(skewed.validate().is_ok());

    // 5. apply_outcome preserves snapshot validity across failure and recovery transitions.
    let healthy = sample_healthy_snapshot(now, 1);
    let transient = apply_outcome(
        Some(&healthy),
        &healthy.account,
        Source::Live,
        FetchOutcome::TransientError {
            code: "timeout".into(),
            attempted_at: now + TimeDelta::seconds(10),
        },
    )
    .expect("transient error outcome");
    assert_eq!(transient.status, Status::StaleCache);
    assert!(transient.validate().is_ok());
    assert!(apply_staleness(&transient, 0, now + TimeDelta::seconds(100)).is_none());
}

// ---------------------------------------------------------------------------
// Vector 2: formal/vectors/query-lattice.v1.json
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueryLatticeVector {
    schema_version: u8,
    oracle: String,
    locked_decisions: QueryLockedDecisions,
    subscription_cases: Vec<SubscriptionCase>,
    orthogonality_checks: OrthogonalityChecks,
    routing_sort_cases: RoutingSortCases,
}

#[derive(Deserialize)]
struct QueryLockedDecisions {
    #[serde(rename = "Q5_conservativeExhaustedPastReset")]
    q5_conservative_exhausted_past_reset: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubscriptionCase {
    name: String,
    now: i64,
    strict_fresh: bool,
    requested_windows: Vec<String>,
    input: SubscriptionInput,
    expected: SubscriptionExpected,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubscriptionInput {
    id: String,
    enabled: bool,
    status: String,
    observed_at: Option<i64>,
    win5h: Option<WindowSlotInput>,
    win1w: Option<WindowSlotInput>,
    win1m: Option<WindowSlotInput>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WindowSlotInput {
    valid: bool,
    remaining_bps: u64,
    reset: ResetInput,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ResetInput {
    At { at: i64 },
    Unknown,
    None,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubscriptionExpected {
    available: bool,
    state: String,
    stale: bool,
    evaluated_windows: Vec<String>,
    blocking_windows: Vec<String>,
    blocked_by: Option<String>,
    unblock_at: Option<i64>,
    projection_invariant: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OrthogonalityChecks {
    balance_windows_empty: bool,
    credit_pool_windows_empty: bool,
    balance_only_skips_ghost_sub: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RoutingSortCases {
    reset_order: Vec<String>,
    reset_recommended: Option<String>,
    remaining_order: Vec<String>,
    remaining_recommended: Option<String>,
}

fn parse_window_vec(raw: &[String]) -> Vec<WindowKey> {
    raw.iter()
        .map(|label| match label.as_str() {
            "5h" => WindowKey::FiveHours,
            "1w" => WindowKey::Week,
            "1m" => WindowKey::Month,
            other => panic!("unexpected window key in Lean vector: {other}"),
        })
        .collect()
}

fn parse_status(raw: &str) -> Status {
    match raw {
        "healthy" => Status::Healthy,
        "stale_cache" => Status::StaleCache,
        "rate_limited" => Status::RateLimited,
        "auth_expired" => Status::AuthExpired,
        "adapter_error" => Status::AdapterError,
        other => panic!("unexpected status in Lean vector: {other}"),
    }
}

fn parse_avail_state(raw: &str) -> AvailabilityState {
    match raw {
        "available" => AvailabilityState::Available,
        "exhausted" => AvailabilityState::Exhausted,
        "stale" => AvailabilityState::Stale,
        "rate_limited" => AvailabilityState::RateLimited,
        "auth_expired" => AvailabilityState::AuthExpired,
        "error" => AvailabilityState::Error,
        "disabled" => AvailabilityState::Disabled,
        "unknown" => AvailabilityState::Unknown,
        other => panic!("unexpected availability state in Lean vector: {other}"),
    }
}

fn build_meter(key: WindowKey, slot: &WindowSlotInput) -> Meter {
    let id = match key {
        WindowKey::FiveHours => "m-5h",
        WindowKey::Week => "m-1w",
        WindowKey::Month => "m-1m",
    };
    let kind = match key {
        WindowKey::FiveHours => MeterKind::Rolling,
        WindowKey::Week | WindowKey::Month => MeterKind::Periodic,
    };
    let limit = if slot.valid {
        Limit::Ratio {
            remaining_percent: (slot.remaining_bps as f64) / 100.0,
        }
    } else {
        Limit::Ratio {
            remaining_percent: f64::NAN,
        }
    };
    let reset = match slot.reset {
        ResetInput::At { at } => Reset::At { at: ts(at) },
        ResetInput::Unknown => Reset::Unknown,
        ResetInput::None => Reset::None,
    };
    Meter {
        id: id.into(),
        label: key.label().into(),
        kind,
        limit,
        reset,
    }
}

fn build_subscription_fixture(input: &SubscriptionInput) -> (QuotaSnapshot, DisplayItem) {
    let mut meters = Vec::new();
    let mut bindings = BTreeMap::new();
    for (key, slot_opt) in [
        (WindowKey::FiveHours, input.win5h.as_ref()),
        (WindowKey::Week, input.win1w.as_ref()),
        (WindowKey::Month, input.win1m.as_ref()),
    ] {
        if let Some(slot) = slot_opt {
            let meter = build_meter(key, slot);
            bindings.insert(key, WindowBinding::new(&meter.id));
            meters.push(meter);
        }
    }
    let observed_at = input.observed_at.map(ts);
    let status = parse_status(&input.status);
    let snapshot = QuotaSnapshot {
        schema_version: 1,
        revision: 1,
        account: Account {
            id: input.id.clone(),
            alias: input.id.clone(),
            name: input.id.clone(),
            provider: "codex".into(),
        },
        source: Source::Live,
        status,
        observed_at,
        attempted_at: observed_at,
        retry_at: None,
        problem: (status != Status::Healthy).then(|| input.status.clone()),
        meters,
        model_usage: Vec::new(),
    };
    let item = DisplayItem {
        id: DisplayItemId::group(&input.id, "main"),
        label: input.id.clone(),
        short_label: Some("CX".into()),
        default_enabled: true,
        metric: DisplayMetric::Group {
            group: DisplayGroup { windows: bindings },
        },
    };
    (snapshot, item)
}

#[test]
fn query_lattice_subscription_cases_match_lean_oracle() {
    let vector: QueryLatticeVector =
        serde_json::from_str(QUERY_LATTICE_JSON).expect("parse query-lattice.v1.json");
    assert_eq!(vector.schema_version, 1);
    assert_eq!(vector.oracle, "QuotaMochi.QueryLattice");
    assert!(vector.locked_decisions.q5_conservative_exhausted_past_reset);
    assert_eq!(vector.subscription_cases.len(), 10);

    for case in &vector.subscription_cases {
        let (snapshot, item) = build_subscription_fixture(&case.input);
        let snapshots = [snapshot];
        let catalog = DisplayCatalog::new(vec![item]);
        let mut display = DisplayConfig::default();
        display.reconcile(&catalog);
        let rows = resolve_display_items(&snapshots, &catalog, &display);
        let mut enabled_map = HashMap::new();
        enabled_map.insert(case.input.id.clone(), case.input.enabled);

        let now = ts(case.now);
        let req_windows = parse_window_vec(&case.requested_windows);
        let opts_req = QueryOptions {
            windows: req_windows,
            strict_fresh: case.strict_fresh,
            ..QueryOptions::default()
        };
        let opts_all = QueryOptions {
            windows: WindowKey::ALL.to_vec(),
            strict_fresh: case.strict_fresh,
            ..QueryOptions::default()
        };

        let report_req = evaluate_query(&rows, &enabled_map, &opts_req, now);
        let report_all = evaluate_query(&rows, &enabled_map, &opts_all, now);

        assert_eq!(
            report_req.targets.len(),
            1,
            "case {}: expected 1 target",
            case.name
        );
        let target = &report_req.targets[0];
        let target_all = &report_all.targets[0];

        // Core availability fields must match Lean oracle 1:1.
        assert_eq!(
            target.available, case.expected.available,
            "case {}: available mismatch",
            case.name
        );
        assert_eq!(
            target.availability.state,
            parse_avail_state(&case.expected.state),
            "case {}: state mismatch",
            case.name
        );
        assert_eq!(
            target.stale, case.expected.stale,
            "case {}: stale mismatch",
            case.name
        );

        let expected_eval = parse_window_vec(&case.expected.evaluated_windows);
        assert_eq!(
            target.availability.evaluated_windows, expected_eval,
            "case {}: evaluated_windows mismatch",
            case.name
        );

        let expected_blocking = parse_window_vec(&case.expected.blocking_windows);
        assert_eq!(
            target.availability.blocking_windows, expected_blocking,
            "case {}: blocking_windows mismatch",
            case.name
        );

        let expected_blocked_by = case
            .expected
            .blocked_by
            .as_deref()
            .map(|w| parse_window_vec(&[w.to_owned()])[0]);
        assert_eq!(
            target.availability.blocked_by, expected_blocked_by,
            "case {}: blocked_by mismatch",
            case.name
        );

        let actual_unblock_secs = target.availability.unblock_at.map(|dt| dt.timestamp());
        assert_eq!(
            actual_unblock_secs, case.expected.unblock_at,
            "case {}: unblock_at mismatch",
            case.name
        );

        // Projection invariance: requesting a window subset never alters availability.
        assert!(case.expected.projection_invariant);
        assert_eq!(
            target.availability, target_all.availability,
            "case {}: projection invariance violated between requested windows and ALL",
            case.name
        );
        assert_eq!(
            target.available, target_all.available,
            "case {}: available diverged between requested windows and ALL",
            case.name
        );
        assert_eq!(
            target.stale, target_all.stale,
            "case {}: stale diverged between requested windows and ALL",
            case.name
        );
    }
}

#[test]
fn query_lattice_orthogonality_and_routing_sort_match_lean_oracle() {
    let vector: QueryLatticeVector =
        serde_json::from_str(QUERY_LATTICE_JSON).expect("parse query-lattice.v1.json");
    let now = ts(1_798_545_600);

    // 1. Orthogonality checks: balance-only account with empty placeholder `main` group
    //    emits zero ghost subscription targets; balance & credit pool targets have empty windows.
    assert!(vector.orthogonality_checks.balance_windows_empty);
    assert!(vector.orthogonality_checks.credit_pool_windows_empty);
    assert!(vector.orthogonality_checks.balance_only_skips_ghost_sub);

    let balance_snap = QuotaSnapshot {
        schema_version: 1,
        revision: 1,
        account: Account {
            id: "deepseek-usd".into(),
            alias: "DeepSeek".into(),
            name: "DeepSeek API".into(),
            provider: "deepseek".into(),
        },
        source: Source::Live,
        status: Status::Healthy,
        observed_at: Some(now),
        attempted_at: Some(now),
        retry_at: None,
        problem: None,
        meters: vec![Meter {
            id: "usd".into(),
            label: "USD".into(),
            kind: MeterKind::Balance,
            limit: Limit::Balance {
                unit: Unit::Usd,
                remaining: "24.50".into(),
            },
            reset: Reset::None,
        }],
        model_usage: Vec::new(),
    };
    let catalog = DisplayCatalog::new(vec![
        DisplayItem {
            id: DisplayItemId::group("deepseek-usd", "main"),
            label: "DeepSeek".into(),
            short_label: Some("DS".into()),
            default_enabled: true,
            metric: DisplayMetric::Group {
                group: DisplayGroup {
                    windows: BTreeMap::new(),
                },
            },
        },
        DisplayItem {
            id: DisplayItemId::meter("deepseek-usd", ScalarKind::Balance, "usd"),
            label: "DeepSeek USD".into(),
            short_label: Some("DS".into()),
            default_enabled: true,
            metric: DisplayMetric::Balance {
                meter_id: "usd".into(),
            },
        },
    ]);
    let snapshots = [balance_snap];
    let mut display = DisplayConfig::default();
    display.reconcile(&catalog);
    let rows = resolve_display_items(&snapshots, &catalog, &display);
    let mut enabled_map = HashMap::new();
    enabled_map.insert("deepseek-usd".into(), true);

    let credit_spec = ResolvedPoolSpec::from(
        quota_core::credits::pool_descriptor("openai-credits").expect("builtin openai-credits"),
    );
    let credit_snap = build_manual_snapshot_for(&credit_spec, None, Some(1500), vec![], None, now)
        .expect("manual credit pool snapshot");
    let evaluated_pool = evaluate_pool_with_spec(
        &credit_spec,
        Some(&credit_snap),
        None,
        now,
        now.date_naive(),
    );

    let report = evaluate_query_with_credits(
        &rows,
        &enabled_map,
        &[evaluated_pool],
        &QueryOptions {
            include_balances: true,
            include_credits: true,
            ..QueryOptions::default()
        },
        now,
    );

    assert!(
        report
            .targets
            .iter()
            .all(|t| t.kind != quota_core::query::TargetKind::Subscription),
        "balance-only account must NOT emit a ghost subscription row"
    );
    let bal_target = report
        .targets
        .iter()
        .find(|t| t.kind == quota_core::query::TargetKind::Balance)
        .expect("balance target present");
    assert!(
        bal_target.windows.is_empty(),
        "balance target must have empty windows"
    );
    let cp_target = report
        .targets
        .iter()
        .find(|t| t.kind == quota_core::query::TargetKind::CreditPool)
        .expect("credit pool target present");
    assert!(
        cp_target.windows.is_empty(),
        "credit pool target must have empty windows"
    );

    // 2. Routing sort cases matching Lean `Main.lean` routables exactly:
    //    - unavail-early (0%, unblock +60s)
    //    - avail-low-rem (25%, reset +1800s)
    //    - avail-high-rem (91%, reset +7200s)
    //    - unavail-late (0%, unblock +3600s)
    let make_route_sub = |id: &str, rem_bps: u64, reset_delta: i64| SubscriptionInput {
        id: id.into(),
        enabled: true,
        status: "healthy".into(),
        observed_at: Some(now.timestamp()),
        win5h: Some(WindowSlotInput {
            valid: true,
            remaining_bps: rem_bps,
            reset: ResetInput::At {
                at: now.timestamp() + reset_delta,
            },
        }),
        win1w: None,
        win1m: None,
    };

    let route_inputs = [
        make_route_sub("unavail-early", 0, 60),
        make_route_sub("avail-low-rem", 2500, 1800),
        make_route_sub("avail-high-rem", 9100, 7200),
        make_route_sub("unavail-late", 0, 3600),
    ];
    let mut route_snaps = Vec::new();
    let mut route_items = Vec::new();
    let mut route_enabled = HashMap::new();
    for inp in &route_inputs {
        let (s, i) = build_subscription_fixture(inp);
        route_snaps.push(s);
        route_items.push(i);
        route_enabled.insert(inp.id.clone(), true);
    }
    let route_catalog = DisplayCatalog::new(route_items);
    let mut route_display = DisplayConfig::default();
    route_display.reconcile(&route_catalog);
    let route_rows = resolve_display_items(&route_snaps, &route_catalog, &route_display);

    let reset_report = evaluate_query(
        &route_rows,
        &route_enabled,
        &QueryOptions {
            sort: QuerySort::Reset,
            ..QueryOptions::default()
        },
        now,
    );
    let reset_ids: Vec<String> = reset_report.targets.iter().map(|t| t.id.clone()).collect();
    assert_eq!(reset_ids, vector.routing_sort_cases.reset_order);
    assert_eq!(
        reset_report.recommended,
        vector.routing_sort_cases.reset_recommended
    );

    let rem_report = evaluate_query(
        &route_rows,
        &route_enabled,
        &QueryOptions {
            sort: QuerySort::Remaining,
            ..QueryOptions::default()
        },
        now,
    );
    let rem_ids: Vec<String> = rem_report.targets.iter().map(|t| t.id.clone()).collect();
    assert_eq!(rem_ids, vector.routing_sort_cases.remaining_order);
    assert_eq!(
        rem_report.recommended,
        vector.routing_sort_cases.remaining_recommended
    );
}

// ---------------------------------------------------------------------------
// Vector 3: formal/vectors/credit-pools.v1.json
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreditPoolsVector {
    schema_version: u8,
    oracle: String,
    locked_decisions: CreditLockedDecisions,
    minor_codec_round_trip: Vec<MinorCodecCase>,
    daily_checkin_sliding_window: DailyCheckinVector,
    zero_fabrication_no_total: ZeroFabricationVector,
    past_expiry_harness_pool: PastExpiryVector,
    cross_unit_draft_isolation: CrossUnitVector,
    custom_and_harness_safety: CustomHarnessSafetyVector,
}

#[derive(Deserialize)]
struct CreditLockedDecisions {
    #[serde(rename = "Q2_optionB_plusCustomAndHarness")]
    q2_option_b_plus_custom_and_harness: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MinorCodecCase {
    minor: u64,
    scale: u8,
    formatted: String,
    round_trip_ok: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DailyCheckinVector {
    epoch: i64,
    daily_grant_minor: u64,
    checkpoints: Vec<CheckinCheckpoint>,
    staggered31_overlap: StaggeredOverlapVector,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckinCheckpoint {
    label: String,
    timestamp: i64,
    active_count: usize,
    active_sum: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StaggeredOverlapVector {
    eval_timestamp: i64,
    active_count: usize,
    active_sum: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ZeroFabricationVector {
    pool_id: String,
    remaining_minor: Option<u64>,
    total_minor: Option<u64>,
    pct_bps: Option<u64>,
    freshness: String,
    available: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PastExpiryVector {
    pool_id: String,
    freshness: String,
    stale: bool,
    available: bool,
    expired_lot_count: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CrossUnitVector {
    from_unit: String,
    from_scale: u8,
    to_unit: String,
    to_scale: u8,
    amount_reset_to_empty: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CustomHarnessSafetyVector {
    valid_harness_reg_accepted: bool,
    valid_harness_no_web_sync: bool,
    traversal_pool_id_rejected: bool,
    traversal_hazard_detected: bool,
}

fn mk_daily_lot(epoch: i64, grant: u64, day_idx: i64, offset_secs: i64) -> CreditLot {
    let eff = epoch + day_idx * SEC_PER_DAY + offset_secs;
    let exp = eff + 30 * SEC_PER_DAY;
    CreditLot {
        lot_id: Some(format!("checkin-d{}", day_idx + 1)),
        source: Some("daily_checkin".into()),
        scope: None,
        total_minor: Some(grant),
        remaining_minor: grant,
        received_on: None,
        effective_at: Some(ts(eff)),
        expiry: LotExpiry::At { at: ts(exp) },
    }
}

fn parse_freshness(raw: &str) -> PoolFreshness {
    match raw {
        "fresh" => PoolFreshness::Fresh,
        "stale_age" => PoolFreshness::StaleAge,
        "stale_offline" => PoolFreshness::StaleOffline,
        "stale_past_expiry" => PoolFreshness::StalePastExpiry,
        "manual" => PoolFreshness::Manual,
        other => panic!("unexpected freshness in Lean vector: {other}"),
    }
}

#[test]
fn credit_pools_codec_and_d1_d61_sliding_window_match_lean_oracle() {
    let vector: CreditPoolsVector =
        serde_json::from_str(CREDIT_POOLS_JSON).expect("parse credit-pools.v1.json");
    assert_eq!(vector.schema_version, 1);
    assert_eq!(vector.oracle, "QuotaMochi.CreditPools");
    assert!(vector.locked_decisions.q2_option_b_plus_custom_and_harness);

    // 1. Exact minor-unit codec round-trip across scales 0..=9.
    for case in &vector.minor_codec_round_trip {
        assert!(case.round_trip_ok);
        let parsed = parse_minor(&case.formatted, case.scale).expect("parse Lean formatted amount");
        assert_eq!(
            parsed, case.minor,
            "parse_minor({:?}, {}) mismatch",
            case.formatted, case.scale
        );
    }

    // 2. D1..D61 sliding window conservation & half-open [effective, expiry) boundary.
    let epoch = vector.daily_checkin_sliding_window.epoch;
    let grant = vector.daily_checkin_sliding_window.daily_grant_minor;

    let checkin_def = CustomCreditPoolDefinition {
        pool_id: "daily-checkin-sim".into(),
        provider: "checkin-sim".into(),
        label: "Daily Check-in".into(),
        short_label: "DC".into(),
        unit: Unit::Credit,
        scale: 0,
        console_url: None,
        deduction_order: None,
        harness: None,
        poll_seconds: DEFAULT_CUSTOM_POOL_POLL_SECONDS,
        ttl_seconds: DEFAULT_CUSTOM_POOL_TTL_SECONDS,
    };
    assert!(checkin_def.validate().is_ok());
    let checkin_spec = ResolvedPoolSpec::from(&checkin_def);

    for cp in &vector.daily_checkin_sliding_window.checkpoints {
        let lot_count: i64 = match cp.label.as_str() {
            "D1" => 1,
            "D2" => 2,
            "D15" => 15,
            "D30" => 30,
            _ => 31,
        };
        let lots: Vec<CreditLot> = (0..lot_count)
            .map(|k| mk_daily_lot(epoch, grant, k, 0))
            .collect();
        let eval_now = ts(cp.timestamp);
        let snap = build_manual_snapshot_for(&checkin_spec, None, None, lots, None, eval_now)
            .expect("valid sliding-window snapshot");
        let evaluated =
            evaluate_pool_with_spec(&checkin_spec, Some(&snap), None, eval_now, eval_now.date_naive());

        let active_sum: u64 = evaluated
            .lots
            .iter()
            .filter(|l| {
                matches!(
                    l.status,
                    LotStatus::Active
                        | LotStatus::ExpiringSoon
                        | LotStatus::Perpetual
                        | LotStatus::Unknown
                )
            })
            .map(|l| l.remaining_minor)
            .sum();

        assert_eq!(
            evaluated.active_lot_count, cp.active_count,
            "checkpoint {}: active_lot_count mismatch",
            cp.label
        );
        assert_eq!(
            active_sum, cp.active_sum,
            "checkpoint {}: active_sum mismatch",
            cp.label
        );
        assert_eq!(
            evaluated.remaining_minor,
            Some(cp.active_sum),
            "checkpoint {}: derived remaining_minor mismatch",
            cp.label
        );
    }

    // 3. Staggered 31-lot overlap: D1 claimed at 22:00, D2..D31 claimed at 08:00, evaluated at D31 10:00.
    let mut overlap_lots = Vec::with_capacity(31);
    overlap_lots.push(mk_daily_lot(epoch, grant, 0, 22 * 3600));
    for day_idx in 1..=30 {
        overlap_lots.push(mk_daily_lot(epoch, grant, day_idx, 8 * 3600));
    }
    let overlap_now = ts(vector.daily_checkin_sliding_window.staggered31_overlap.eval_timestamp);
    let overlap_snap =
        build_manual_snapshot_for(&checkin_spec, None, None, overlap_lots, None, overlap_now)
            .expect("valid 31-lot overlap snapshot");
    let overlap_eval = evaluate_pool_with_spec(
        &checkin_spec,
        Some(&overlap_snap),
        None,
        overlap_now,
        overlap_now.date_naive(),
    );
    assert_eq!(
        overlap_eval.active_lot_count,
        vector.daily_checkin_sliding_window.staggered31_overlap.active_count
    );
    assert_eq!(
        overlap_eval.remaining_minor,
        Some(vector.daily_checkin_sliding_window.staggered31_overlap.active_sum)
    );
}

#[test]
fn credit_pools_zero_fabrication_past_expiry_and_custom_safety_match_lean_oracle() {
    let vector: CreditPoolsVector =
        serde_json::from_str(CREDIT_POOLS_JSON).expect("parse credit-pools.v1.json");
    let epoch = vector.daily_checkin_sliding_window.epoch;

    // 1. Zero fabrication: missing totalMinor => pct must be None.
    let manual_def = CustomCreditPoolDefinition {
        pool_id: vector.zero_fabrication_no_total.pool_id.clone(),
        provider: "my-ai".into(),
        label: "Custom Manual Pool".into(),
        short_label: "CM".into(),
        unit: Unit::Credit,
        scale: 0,
        console_url: None,
        deduction_order: None,
        harness: None,
        poll_seconds: DEFAULT_CUSTOM_POOL_POLL_SECONDS,
        ttl_seconds: DEFAULT_CUSTOM_POOL_TTL_SECONDS,
    };
    assert!(manual_def.validate().is_ok());
    let manual_spec = ResolvedPoolSpec::from(&manual_def);
    let manual_snap = build_manual_snapshot_for(
        &manual_spec,
        vector.zero_fabrication_no_total.total_minor,
        vector.zero_fabrication_no_total.remaining_minor,
        vec![],
        None,
        ts(epoch),
    )
    .expect("manual custom pool snapshot");
    let manual_eval = evaluate_pool_with_spec(
        &manual_spec,
        Some(&manual_snap),
        None,
        ts(epoch + 60),
        ts(epoch + 60).date_naive(),
    );
    assert_eq!(manual_eval.pool_id, vector.zero_fabrication_no_total.pool_id);
    assert_eq!(
        manual_eval.remaining_minor,
        vector.zero_fabrication_no_total.remaining_minor
    );
    assert_eq!(
        manual_eval.total_minor,
        vector.zero_fabrication_no_total.total_minor
    );
    assert!(vector.zero_fabrication_no_total.pct_bps.is_none());
    assert!(
        manual_eval.pct.is_none(),
        "total_minor == None must never fabricate pct"
    );
    assert_eq!(
        manual_eval.freshness,
        parse_freshness(&vector.zero_fabrication_no_total.freshness)
    );
    assert_eq!(
        manual_eval.available,
        vector.zero_fabrication_no_total.available
    );

    // 2. Past-expiry harness pool forces StalePastExpiry + stale + unavailable.
    let harness_def = CustomCreditPoolDefinition {
        pool_id: vector.past_expiry_harness_pool.pool_id.clone(),
        provider: "custom-cli".into(),
        label: "Harness Promo".into(),
        short_label: "HP".into(),
        unit: Unit::Usd,
        scale: 2,
        console_url: None,
        deduction_order: None,
        harness: Some(HarnessConfig::Cli {
            executable: std::env::temp_dir().join("aqd-harness"),
            args: vec!["--credits".into()],
        }),
        poll_seconds: DEFAULT_CUSTOM_POOL_POLL_SECONDS,
        ttl_seconds: DEFAULT_CUSTOM_POOL_TTL_SECONDS,
    };
    assert!(harness_def.validate().is_ok());
    let harness_spec = ResolvedPoolSpec::from(&harness_def);
    let harness_snap = CreditPoolSnapshot {
        schema_version: CREDIT_POOL_SCHEMA_VERSION,
        pool_id: harness_spec.pool_id.clone(),
        provider: harness_spec.provider.clone(),
        label: harness_spec.label.clone(),
        short_label: harness_spec.short_label.clone(),
        organization: None,
        unit: Unit::Usd,
        scale: 2,
        automatic: true,
        total_minor: Some(5000),
        remaining_minor: Some(2500),
        lots: vec![CreditLot {
            lot_id: Some("promo-1".into()),
            source: Some("harness".into()),
            scope: Some("claude".into()),
            total_minor: Some(5000),
            remaining_minor: 2500,
            received_on: None,
            effective_at: Some(ts(epoch)),
            expiry: LotExpiry::At {
                at: ts(epoch + 3600),
            },
        }],
        deduction_order: None,
        recorded_at: ts(epoch + 100),
    };
    assert!(harness_snap.validate().is_ok());
    let harness_eval = evaluate_pool_with_spec(
        &harness_spec,
        Some(&harness_snap),
        None,
        ts(epoch + 3600),
        ts(epoch + 3600).date_naive(),
    );
    assert_eq!(harness_eval.pool_id, vector.past_expiry_harness_pool.pool_id);
    assert_eq!(
        harness_eval.freshness,
        parse_freshness(&vector.past_expiry_harness_pool.freshness)
    );
    assert_eq!(harness_eval.stale, vector.past_expiry_harness_pool.stale);
    assert_eq!(
        harness_eval.available,
        vector.past_expiry_harness_pool.available
    );
    assert_eq!(
        harness_eval.expired_lot_count,
        vector.past_expiry_harness_pool.expired_lot_count
    );

    // 3. Cross-unit Trae CN (credit, scale=0) vs Trae Intl (usd, scale=2) invariants.
    let trae_cn = quota_core::credits::pool_descriptor("trae-cn-credits").expect("trae-cn");
    let trae_ai = quota_core::credits::pool_descriptor("trae-ai-credits").expect("trae-ai");
    assert_eq!(vector.cross_unit_draft_isolation.from_unit, "credit");
    assert_eq!(trae_cn.unit, Unit::Credit);
    assert_eq!(trae_cn.scale, vector.cross_unit_draft_isolation.from_scale);
    assert_eq!(vector.cross_unit_draft_isolation.to_unit, "usd");
    assert_eq!(trae_ai.unit, Unit::Usd);
    assert_eq!(trae_ai.scale, vector.cross_unit_draft_isolation.to_scale);
    assert!(vector.cross_unit_draft_isolation.amount_reset_to_empty);
    assert_ne!((trae_cn.unit, trae_cn.scale), (trae_ai.unit, trae_ai.scale));

    // 4. Custom & Harness domain safety (valid harness accepted & no web sync; traversal rejected).
    let valid_custom = CustomCreditPoolDefinition {
        pool_id: "team-harness-credits".into(),
        provider: "internal-llm".into(),
        label: "Team Harness Credits".into(),
        short_label: "TH".into(),
        unit: Unit::Credit,
        scale: 2,
        console_url: None,
        deduction_order: None,
        harness: Some(HarnessConfig::Cli {
            executable: std::env::temp_dir().join("aqd-harness"),
            args: vec!["--credits".into()],
        }),
        poll_seconds: DEFAULT_CUSTOM_POOL_POLL_SECONDS,
        ttl_seconds: DEFAULT_CUSTOM_POOL_TTL_SECONDS,
    };
    assert_eq!(
        valid_custom.validate().is_ok(),
        vector.custom_and_harness_safety.valid_harness_reg_accepted
    );
    let resolved_custom = ResolvedPoolSpec::from(&valid_custom);
    assert_eq!(
        !resolved_custom.supports_web_sync,
        vector.custom_and_harness_safety.valid_harness_no_web_sync
    );

    let traversal_custom = CustomCreditPoolDefinition {
        pool_id: "../escape".into(),
        provider: "bad".into(),
        label: "Escape".into(),
        short_label: "EX".into(),
        unit: Unit::Credit,
        scale: 0,
        console_url: None,
        deduction_order: None,
        harness: None,
        poll_seconds: DEFAULT_CUSTOM_POOL_POLL_SECONDS,
        ttl_seconds: DEFAULT_CUSTOM_POOL_TTL_SECONDS,
    };
    assert_eq!(
        traversal_custom.validate().is_err(),
        vector.custom_and_harness_safety.traversal_pool_id_rejected
    );
    assert_eq!(
        !valid_id("../escape"),
        vector.custom_and_harness_safety.traversal_hazard_detected
    );
}
