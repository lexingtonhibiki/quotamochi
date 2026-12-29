use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

use chrono::{DateTime, TimeDelta, Utc};
use quota_core::{
    config::{AccountConfig, CredentialRef, HarnessConfig},
    Account, Limit, Meter, MeterKind, QuotaSnapshot, Reset, Source, Status, Unit,
};
use quota_storage::Storage;
use serde_json::Value;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "quotamochi_cli_test_{label}_{}_{}",
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create isolated test temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn run_aqd(profile_dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_aqd"))
        .args(args)
        .env("AI_QUOTA_PROFILE_DIR", profile_dir)
        .output()
        .expect("spawn aqd binary")
}

fn stdout_str(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("utf8 stdout")
}

fn parse_json(output: &Output) -> Value {
    let text = stdout_str(output);
    serde_json::from_str(&text)
        .unwrap_or_else(|err| panic!("invalid JSON stdout ({err}): {text}"))
}

fn ratio_meter(id: &str, label: &str, kind: MeterKind, pct: f64, reset: Reset) -> Meter {
    Meter {
        id: id.into(),
        label: label.into(),
        kind,
        limit: Limit::Ratio {
            remaining_percent: pct,
        },
        reset,
    }
}

fn amount_credit_meter(
    id: &str,
    label: &str,
    kind: MeterKind,
    remaining: &str,
    used: &str,
    total: &str,
    reset: Reset,
) -> Meter {
    Meter {
        id: id.into(),
        label: label.into(),
        kind,
        limit: Limit::Amount {
            unit: Unit::Credit,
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

fn live_account(
    id: &str,
    provider: &str,
    alias: &str,
    name: &str,
    credential: CredentialRef,
) -> AccountConfig {
    AccountConfig {
        account: Account {
            id: id.into(),
            alias: alias.into(),
            name: name.into(),
            provider: provider.into(),
        },
        enabled: true,
        credential,
        harness: None,
        base_url: None,
        cli_path: None,
        poll_seconds: 300,
        ttl_seconds: 1200,
    }
}

fn healthy_snapshot(
    account: &Account,
    source: Source,
    observed_at: DateTime<Utc>,
    meters: Vec<Meter>,
) -> QuotaSnapshot {
    let snapshot = QuotaSnapshot {
        schema_version: 1,
        revision: 1,
        account: account.clone(),
        source,
        status: Status::Healthy,
        observed_at: Some(observed_at),
        attempted_at: Some(observed_at),
        retry_at: None,
        problem: None,
        meters,
        model_usage: Vec::new(),
    };
    snapshot.validate().expect("valid test snapshot");
    snapshot
}

fn seed_full_fixture(profile_dir: &Path, now: DateTime<Utc>) {
    let storage = Storage::open(profile_dir).expect("open fixture db");

    // 1. OpenDesign: 5h + 1w credit amounts
    let opendesign_cfg = live_account(
        "opendesign-local",
        "opendesign",
        "OpenDesign",
        "OpenDesign",
        CredentialRef::LocalOpenDesign,
    );
    let opendesign_snap = healthy_snapshot(
        &opendesign_cfg.account,
        Source::Live,
        now - TimeDelta::seconds(15),
        vec![
            amount_credit_meter(
                "5h",
                "5h",
                MeterKind::Rolling,
                "80",
                "20",
                "100",
                Reset::At {
                    at: now + TimeDelta::minutes(44),
                },
            ),
            amount_credit_meter(
                "1w",
                "1w",
                MeterKind::Periodic,
                "285",
                "15",
                "300",
                Reset::At {
                    at: now + TimeDelta::days(6) + TimeDelta::hours(8),
                },
            ),
        ],
    );

    // 2. OpenCode Go: 5h=100%, 1w=80%, 1m=0% (hidden monthly blocker!)
    let opencode_cfg = live_account(
        "opencode-go-app",
        "opencode-go",
        "OpenCode Go",
        "OpenCode Go",
        CredentialRef::LocalOpenCodeGo,
    );
    let opencode_snap = healthy_snapshot(
        &opencode_cfg.account,
        Source::Live,
        now - TimeDelta::seconds(20),
        vec![
            ratio_meter("5h", "5h", MeterKind::Rolling, 100.0, Reset::Unknown),
            ratio_meter(
                "1w",
                "1w",
                MeterKind::Periodic,
                80.0,
                Reset::At {
                    at: now + TimeDelta::days(5),
                },
            ),
            ratio_meter(
                "1m",
                "1m",
                MeterKind::Periodic,
                0.0,
                Reset::At {
                    at: now + TimeDelta::days(19),
                },
            ),
        ],
    );

    // 3. Codex: 1w-only (23%, resets in 4d) + Credits balance (0)
    let codex_cfg = live_account(
        "codex-local",
        "codex",
        "Codex",
        "Codex",
        CredentialRef::LocalCodex,
    );
    let codex_snap = healthy_snapshot(
        &codex_cfg.account,
        Source::Live,
        now - TimeDelta::seconds(25),
        vec![
            ratio_meter(
                "1w",
                "1w",
                MeterKind::Periodic,
                23.0,
                Reset::At {
                    at: now + TimeDelta::days(4),
                },
            ),
            balance_meter("credits", "Credits", Unit::Credit, "0"),
        ],
    );

    // 4. Antigravity: Gemini exhausted on 1w (0%), Others healthy (1w resets in 3d)
    let agy_cfg = live_account(
        "antigravity-local",
        "antigravity",
        "Antigravity",
        "Antigravity",
        CredentialRef::None,
    );
    let agy_snap = healthy_snapshot(
        &agy_cfg.account,
        Source::Live,
        now - TimeDelta::seconds(10),
        vec![
            ratio_meter(
                "gemini-5h",
                "Gemini 5h",
                MeterKind::Rolling,
                30.0,
                Reset::At {
                    at: now + TimeDelta::hours(2),
                },
            ),
            ratio_meter(
                "gemini-weekly",
                "Gemini 1w",
                MeterKind::Periodic,
                0.0,
                Reset::At {
                    at: now + TimeDelta::days(6),
                },
            ),
            ratio_meter(
                "3p-5h",
                "Claude/GPT 5h",
                MeterKind::Rolling,
                80.0,
                Reset::At {
                    at: now + TimeDelta::minutes(55),
                },
            ),
            ratio_meter(
                "3p-weekly",
                "Claude/GPT 1w",
                MeterKind::Periodic,
                9.0,
                Reset::At {
                    at: now + TimeDelta::days(3),
                },
            ),
        ],
    );

    // 5. DeepSeek: balance-only
    let deepseek_cfg = live_account(
        "deepseek-api",
        "deepseek",
        "DeepSeek API",
        "DeepSeek API",
        CredentialRef::Environment {
            var_name: "DEEPSEEK_API_KEY".into(),
        },
    );
    let deepseek_snap = healthy_snapshot(
        &deepseek_cfg.account,
        Source::Live,
        now - TimeDelta::seconds(30),
        vec![balance_meter("balance-usd", "USD", Unit::Usd, "18.42")],
    );

    for (cfg, snap) in [
        (opendesign_cfg, opendesign_snap),
        (opencode_cfg, opencode_snap),
        (codex_cfg, codex_snap),
        (agy_cfg, agy_snap),
        (deepseek_cfg, deepseek_snap),
    ] {
        storage.save_account_config(&cfg).expect("save account");
        storage.save_snapshot(&snap).expect("save snapshot");
    }
}

fn find_target<'a>(json: &'a Value, id: &str) -> &'a Value {
    json["targets"]
        .as_array()
        .expect("targets array")
        .iter()
        .find(|target| target["id"] == id)
        .unwrap_or_else(|| panic!("target `{id}` not found in {}", json))
}

#[test]
fn empty_nonexistent_profile_returns_empty_report_without_creating_db() {
    let parent = TempDir::new("empty_profile");
    let missing_profile = parent.path().join("does-not-exist-yet");
    assert!(!missing_profile.exists());

    let out = run_aqd(&missing_profile, &["quota", "query", "--json"]);
    assert!(out.status.success(), "stderr: {:?}", String::from_utf8_lossy(&out.stderr));
    let stdout = stdout_str(&out);
    assert_eq!(stdout.trim().lines().count(), 1, "must be single-line JSON");

    let json = parse_json(&out);
    assert_eq!(json["ok"], true);
    assert_eq!(json["operation"], "quota.query");
    assert_eq!(json["schemaVersion"], 1);
    assert_eq!(json["requestedWindows"], serde_json::json!(["5h", "1w"]));
    assert_eq!(json["sort"], "order");
    assert_eq!(json["summary"]["total"], 0);
    assert_eq!(json["summary"]["available"], 0);
    assert!(json["recommended"].is_null());
    assert_eq!(json["targets"], serde_json::json!([]));
    assert!(json.get("refreshedAccounts").is_none());

    // Even with --refresh or --max-age, an empty/missing profile must NOT create quota.db!
    let out_refresh = run_aqd(&missing_profile, &["quota", "query", "--refresh", "--json"]);
    assert!(out_refresh.status.success());
    let out_max_age = run_aqd(
        &missing_profile,
        &["quota", "query", "--max-age", "60", "--format", "table"],
    );
    assert!(out_max_age.status.success());
    assert!(stdout_str(&out_max_age).contains("No matching quota targets."));

    assert!(
        !missing_profile.exists(),
        "read-only query must not create profile directory or quota.db"
    );
}

#[test]
fn full_fixture_default_windows_enforces_hidden_monthly_blocker_and_readonly_db() {
    let dir = TempDir::new("full_fixture");
    let now = Utc::now();
    seed_full_fixture(dir.path(), now);

    // Confirm display_config is not yet persisted in SQLite.
    {
        let ro = Storage::open_read_only(dir.path())
            .expect("open_read_only")
            .expect("db exists");
        assert!(ro.display_config().expect("display_config").is_none());
    }

    let out = run_aqd(dir.path(), &["quota", "query", "--json"]);
    assert!(out.status.success());
    let json = parse_json(&out);

    assert_eq!(json["ok"], true);
    assert_eq!(json["operation"], "quota.query");
    assert_eq!(json["schemaVersion"], 1);
    assert_eq!(json["requestedWindows"], serde_json::json!(["5h", "1w"]));
    assert!(json.get("refreshedAccounts").is_none());

    // 5 subscription targets (DeepSeek balance-only excluded by default).
    let targets = json["targets"].as_array().expect("targets array");
    assert_eq!(targets.len(), 5, "got targets: {json}");
    assert!(targets.iter().all(|t| t["accountId"] != "deepseek-api"));

    // OpenCode Go: 5h=100%, 1w=80%, 1m=0% => hidden 1m STILL blocks availability!
    let ocg = find_target(&json, "opencode-go-app");
    assert_eq!(ocg["available"], false);
    assert_eq!(ocg["availability"]["state"], "exhausted");
    assert_eq!(ocg["availability"]["blockedBy"], "1m");
    assert_eq!(ocg["availability"]["blockingWindows"], serde_json::json!(["1m"]));
    assert_eq!(
        ocg["availability"]["evaluatedWindows"],
        serde_json::json!(["5h", "1w", "1m"])
    );
    assert!(ocg["availability"]["unblockAt"].is_string());
    assert_eq!(ocg["availability"]["effectiveRemainingPercent"], 0.0);
    // Output windows map contains ONLY requested 5h & 1w, NOT 1m.
    let ocg_windows = ocg["windows"].as_object().expect("windows map");
    assert_eq!(ocg_windows.len(), 2);
    assert!(ocg_windows.contains_key("5h"));
    assert!(ocg_windows.contains_key("1w"));
    assert!(!ocg_windows.contains_key("1m"));
    assert_eq!(ocg_windows["5h"]["remainingPercent"], 100.0);
    assert_eq!(ocg_windows["1w"]["remainingPercent"], 80.0);

    // Antigravity: Gemini exhausted on 1w, Others healthy!
    let agy_gemini = find_target(&json, "antigravity-local:gemini");
    assert_eq!(agy_gemini["available"], false);
    assert_eq!(agy_gemini["availability"]["state"], "exhausted");
    assert_eq!(agy_gemini["availability"]["blockedBy"], "1w");
    let agy_others = find_target(&json, "antigravity-local:others");
    assert_eq!(agy_others["available"], true);
    assert_eq!(agy_others["availability"]["state"], "available");

    // Codex: 1w-only (5h is null, Credits balance does NOT pollute windows)
    let codex = find_target(&json, "codex-local");
    assert_eq!(codex["available"], true);
    assert!(codex["windows"]["5h"].is_null());
    assert_eq!(codex["windows"]["1w"]["remainingPercent"], 23.0);
    assert!(codex.get("balance").is_none());

    // OpenDesign: credit amounts preserved alongside percentage
    let od = find_target(&json, "opendesign-local");
    assert_eq!(od["available"], true);
    assert_eq!(od["windows"]["5h"]["remainingPercent"], 80.0);
    assert_eq!(od["windows"]["5h"]["remaining"], "80");
    assert_eq!(od["windows"]["5h"]["total"], "100");
    assert_eq!(od["windows"]["5h"]["unit"], "credit");
    assert_eq!(od["windows"]["1w"]["remainingPercent"], 95.0);
    assert_eq!(od["windows"]["1w"]["remaining"], "285");

    // Verify display_config was NOT written during quota query!
    {
        let ro = Storage::open_read_only(dir.path())
            .expect("open_read_only")
            .expect("db exists");
        assert!(
            ro.display_config().expect("display_config").is_none(),
            "quota query must never write display_config to SQLite"
        );
    }

    // Request all 3 windows via both explicit list and `all`
    for win_arg in ["5h,1w,1m", "all"] {
        let out_all = run_aqd(dir.path(), &["quota", "query", "--windows", win_arg, "--json"]);
        assert!(out_all.status.success());
        let json_all = parse_json(&out_all);
        assert_eq!(
            json_all["requestedWindows"],
            serde_json::json!(["5h", "1w", "1m"])
        );
        let ocg_all = find_target(&json_all, "opencode-go-app");
        let w = ocg_all["windows"].as_object().expect("windows");
        assert_eq!(w.len(), 3);
        assert_eq!(w["1m"]["remainingPercent"], 0.0);
        assert_eq!(w["1m"]["exhausted"], true);
    }
}

#[test]
fn filtering_sorting_balances_and_table_output() {
    let dir = TempDir::new("filter_sort");
    let now = Utc::now();
    seed_full_fixture(dir.path(), now);

    // 1. --target comma-separated selection
    let out_target = run_aqd(
        dir.path(),
        &[
            "quota",
            "query",
            "--target",
            "opendesign-local,antigravity-local:others",
            "--json",
        ],
    );
    assert!(out_target.status.success());
    let json_target = parse_json(&out_target);
    let ids: Vec<&str> = json_target["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["antigravity-local:others", "opendesign-local"]);

    // Repeatable --target + unmatched target reporting
    let out_repeat = run_aqd(
        dir.path(),
        &[
            "quota",
            "query",
            "--target",
            "opendesign-local",
            "--target",
            "missing-account",
            "--json",
        ],
    );
    assert!(out_repeat.status.success());
    let json_repeat = parse_json(&out_repeat);
    assert_eq!(json_repeat["targets"].as_array().unwrap().len(), 1);
    assert_eq!(
        json_repeat["unmatchedTargets"],
        serde_json::json!(["missing-account"])
    );

    // 2. --provider opendesign --json single-line with weekly remaining & resetAt
    let out_od = run_aqd(
        dir.path(),
        &["quota", "query", "--provider", "opendesign", "--json"],
    );
    assert!(out_od.status.success());
    let od_stdout = stdout_str(&out_od);
    assert_eq!(od_stdout.trim().lines().count(), 1);
    let json_od = parse_json(&out_od);
    assert_eq!(json_od["targets"].as_array().unwrap().len(), 1);
    let od = &json_od["targets"][0];
    assert_eq!(od["id"], "opendesign-local");
    assert_eq!(od["windows"]["1w"]["remaining"], "285");
    assert!(od["windows"]["1w"]["resetAt"].is_string());

    // 3. --only-available --sort reset --sort-window 1w
    let out_sort = run_aqd(
        dir.path(),
        &[
            "quota",
            "query",
            "--only-available",
            "--sort",
            "reset",
            "--sort-window",
            "1w",
            "--json",
        ],
    );
    assert!(out_sort.status.success());
    let json_sort = parse_json(&out_sort);
    let ranked: Vec<&str> = json_sort["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    // 1w resets: antigravity-local:others (3d) < codex-local (4d) < opendesign-local (6d8h)
    assert_eq!(
        ranked,
        vec![
            "antigravity-local:others",
            "codex-local",
            "opendesign-local"
        ]
    );
    assert_eq!(json_sort["recommended"], "antigravity-local:others");
    assert_eq!(json_sort["summary"]["available"], 3);
    assert_eq!(json_sort["summary"]["unavailable"], 0);

    // 3b. --only-available --sort remaining ranks highest effective remaining first
    let out_rem = run_aqd(
        dir.path(),
        &[
            "quota",
            "query",
            "--only-available",
            "--sort",
            "remaining",
            "--json",
        ],
    );
    assert!(out_rem.status.success());
    let json_rem = parse_json(&out_rem);
    let ranked_rem: Vec<&str> = json_rem["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    // Effective remaining: opendesign-local (80%) > codex-local (23%) > antigravity-local:others (9%)
    assert_eq!(
        ranked_rem,
        vec![
            "opendesign-local",
            "codex-local",
            "antigravity-local:others"
        ]
    );
    assert_eq!(json_rem["recommended"], "opendesign-local");

    // 3c. Repeatable --provider and --account flags, plus pretty JSON default
    let out_multi_prov = run_aqd(
        dir.path(),
        &[
            "quota",
            "query",
            "--provider",
            "opendesign",
            "--provider",
            "codex",
        ],
    );
    assert!(out_multi_prov.status.success());
    assert!(
        stdout_str(&out_multi_prov).trim().lines().count() > 1,
        "default --format json without --json should be pretty-printed"
    );
    let json_multi_prov = parse_json(&out_multi_prov);
    let prov_ids: Vec<&str> = json_multi_prov["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(prov_ids, vec!["codex-local", "opendesign-local"]);

    // 3d. Explicit --provider deepseek returns balance-only account even without --include-balances
    let out_ds_only = run_aqd(
        dir.path(),
        &["quota", "query", "--provider", "deepseek", "--json"],
    );
    assert!(out_ds_only.status.success());
    let json_ds_only = parse_json(&out_ds_only);
    assert_eq!(json_ds_only["targets"].as_array().unwrap().len(), 1);
    assert_eq!(json_ds_only["targets"][0]["id"], "deepseek-api:balance:balance-usd");

    // 4. --include-balances includes DeepSeek without polluting windows
    let out_bal = run_aqd(
        dir.path(),
        &["quota", "query", "--include-balances", "--json"],
    );
    assert!(out_bal.status.success());
    let json_bal = parse_json(&out_bal);
    let ds = find_target(&json_bal, "deepseek-api:balance:balance-usd");
    assert_eq!(ds["kind"], "balance");
    assert_eq!(ds["available"], true);
    assert_eq!(ds["balance"]["remaining"], "18.42");
    assert_eq!(ds["balance"]["unit"], "USD");
    assert!(
        ds.get("windows").is_none(),
        "balance target must not pollute windows"
    );

    // 5. --format table outputs aligned human-readable table
    let out_table = run_aqd(dir.path(), &["quota", "query", "--format", "table"]);
    assert!(out_table.status.success());
    let table = stdout_str(&out_table);
    assert!(table.contains("TARGET"), "table missing header:\n{table}");
    assert!(table.contains("STATE"), "table missing header:\n{table}");
    assert!(table.contains("5H"), "table missing 5H:\n{table}");
    assert!(table.contains("1W"), "table missing 1W:\n{table}");
    assert!(!table.contains("1M"), "default table should omit 1M:\n{table}");
    assert!(table.contains("NEXT RESET / UNBLOCK"), "table:\n{table}");
    assert!(table.contains("AGE"), "table:\n{table}");
    assert!(
        table.contains("exhausted(1m)"),
        "table should surface hidden 1m blocker:\n{table}"
    );
    assert!(table.contains("Summary: 3/5 available"), "table:\n{table}");

    // Table with --windows all --include-balances includes 1M and BALANCE columns
    let out_table_full = run_aqd(
        dir.path(),
        &[
            "quota",
            "query",
            "--windows",
            "all",
            "--include-balances",
            "--format",
            "table",
        ],
    );
    assert!(out_table_full.status.success());
    let table_full = stdout_str(&out_table_full);
    assert!(table_full.contains("1M"), "table_full:\n{table_full}");
    assert!(table_full.contains("BALANCE"), "table_full:\n{table_full}");
    assert!(table_full.contains("$18.42"), "table_full:\n{table_full}");
    // Exhausted balance (codex 0 credits) must NOT render a fake "unblock quota ?" timer
    assert!(
        !table_full.contains("unblock quota"),
        "exhausted balance must not show fake unblock timer:\n{table_full}"
    );
}

#[test]
fn strict_fresh_marks_stale_cache_unavailable() {
    let dir = TempDir::new("strict_fresh");
    let now = Utc::now();
    let storage = Storage::open(dir.path()).expect("open db");
    let cfg = live_account(
        "opendesign-local",
        "opendesign",
        "OpenDesign",
        "OpenDesign",
        CredentialRef::LocalOpenDesign,
    );
    let stale_snap = healthy_snapshot(
        &cfg.account,
        Source::Live,
        now - TimeDelta::seconds(2000), // > ttl_seconds (1200)
        vec![ratio_meter(
            "5h",
            "5h",
            MeterKind::Rolling,
            75.0,
            Reset::At {
                at: now + TimeDelta::hours(2),
            },
        )],
    );
    storage.save_account_config(&cfg).unwrap();
    storage.save_snapshot(&stale_snap).unwrap();

    // Default allows stale cache as available=true (with stale=true)
    let out_default = run_aqd(dir.path(), &["quota", "query", "--json"]);
    assert!(out_default.status.success());
    let json_default = parse_json(&out_default);
    assert_eq!(json_default["targets"][0]["stale"], true);
    assert_eq!(json_default["targets"][0]["available"], true);

    // --strict-fresh marks stale cache as unavailable
    let out_strict = run_aqd(
        dir.path(),
        &["quota", "query", "--strict-fresh", "--json"],
    );
    assert!(out_strict.status.success());
    let json_strict = parse_json(&out_strict);
    assert_eq!(json_strict["targets"][0]["stale"], true);
    assert_eq!(json_strict["targets"][0]["available"], false);
    assert_eq!(json_strict["targets"][0]["availability"]["state"], "stale");
}

#[test]
fn max_age_skips_fresh_refreshes_stale_and_tolerates_partial_failure() {
    let dir = TempDir::new("max_age_refresh");
    let now = Utc::now();

    let fresh_file = dir.path().join("fresh-harness.json");
    let stale_file = dir.path().join("stale-harness.json");
    let missing_file = dir.path().join("missing-harness.json");

    let make_harness_cfg = |id: &str, file: &Path| AccountConfig {
        account: Account {
            id: id.into(),
            alias: id.into(),
            name: id.into(),
            provider: "custom-harness".into(),
        },
        enabled: true,
        credential: CredentialRef::None,
        harness: Some(HarnessConfig::File {
            path: file.to_path_buf(),
        }),
        base_url: None,
        cli_path: None,
        poll_seconds: 300,
        ttl_seconds: 1200,
    };

    let fresh_cfg = make_harness_cfg("harness-fresh", &fresh_file);
    let stale_cfg = make_harness_cfg("harness-stale", &stale_file);
    let broken_cfg = make_harness_cfg("harness-broken", &missing_file);

    let fresh_cached = healthy_snapshot(
        &fresh_cfg.account,
        Source::Harness,
        now - TimeDelta::seconds(5),
        vec![ratio_meter(
            "5h",
            "5h",
            MeterKind::Rolling,
            66.0,
            Reset::At {
                at: now + TimeDelta::hours(3),
            },
        )],
    );
    let stale_cached = healthy_snapshot(
        &stale_cfg.account,
        Source::Harness,
        now - TimeDelta::seconds(300),
        vec![ratio_meter(
            "5h",
            "5h",
            MeterKind::Rolling,
            12.0,
            Reset::At {
                at: now + TimeDelta::hours(3),
            },
        )],
    );
    let broken_cached = healthy_snapshot(
        &broken_cfg.account,
        Source::Harness,
        now - TimeDelta::seconds(300),
        vec![ratio_meter(
            "5h",
            "5h",
            MeterKind::Rolling,
            40.0,
            Reset::At {
                at: now + TimeDelta::hours(3),
            },
        )],
    );

    // Write fresh updated snapshot for stale_file ONLY (fresh_file intentionally does NOT exist!).
    let stale_updated = healthy_snapshot(
        &stale_cfg.account,
        Source::Harness,
        now,
        vec![ratio_meter(
            "5h",
            "5h",
            MeterKind::Rolling,
            88.0,
            Reset::At {
                at: now + TimeDelta::hours(4),
            },
        )],
    );
    fs::write(
        &stale_file,
        serde_json::to_string_pretty(&stale_updated).unwrap(),
    )
    .expect("write harness snapshot");

    {
        let storage = Storage::open(dir.path()).expect("open db");
        storage.save_account_config(&fresh_cfg).unwrap();
        storage.save_snapshot(&fresh_cached).unwrap();
        storage.save_account_config(&stale_cfg).unwrap();
        storage.save_snapshot(&stale_cached).unwrap();
        storage.save_account_config(&broken_cfg).unwrap();
        storage.save_snapshot(&broken_cached).unwrap();
    }

    // 1. Fresh account within --max-age 60: must skip refresh (fresh_file doesn't even exist!).
    let out_skip = run_aqd(
        dir.path(),
        &[
            "quota",
            "query",
            "--account",
            "harness-fresh",
            "--max-age",
            "60",
            "--json",
        ],
    );
    assert!(out_skip.status.success());
    let json_skip = parse_json(&out_skip);
    assert!(
        json_skip.get("refreshedAccounts").is_none(),
        "fresh account must not trigger refresh: {json_skip}"
    );
    assert_eq!(
        find_target(&json_skip, "harness-fresh")["windows"]["5h"]["remainingPercent"],
        66.0
    );

    // 2. Query both fresh & stale with --max-age 60: refreshes ONLY harness-stale!
    let out_mixed = run_aqd(
        dir.path(),
        &[
            "quota",
            "query",
            "--account",
            "harness-fresh,harness-stale",
            "--max-age",
            "60",
            "--json",
        ],
    );
    assert!(out_mixed.status.success());
    let json_mixed = parse_json(&out_mixed);
    assert_eq!(
        json_mixed["refreshedAccounts"],
        serde_json::json!(["harness-stale"])
    );
    assert_eq!(
        find_target(&json_mixed, "harness-fresh")["windows"]["5h"]["remainingPercent"],
        66.0
    );
    assert_eq!(
        find_target(&json_mixed, "harness-stale")["windows"]["5h"]["remainingPercent"],
        88.0
    );

    // 3. Remove stale_file and re-query with --max-age 60: now cached as fresh, skips refresh!
    fs::remove_file(&stale_file).unwrap();
    let out_cached = run_aqd(
        dir.path(),
        &[
            "quota",
            "query",
            "--account",
            "harness-stale",
            "--max-age",
            "60",
            "--json",
        ],
    );
    assert!(out_cached.status.success());
    let json_cached = parse_json(&out_cached);
    assert!(json_cached.get("refreshedAccounts").is_none());
    assert_eq!(
        find_target(&json_cached, "harness-stale")["windows"]["5h"]["remainingPercent"],
        88.0
    );

    // 4. --refresh with one succeeding harness and one failing harness does NOT abort the query.
    let stale_v2 = healthy_snapshot(
        &stale_cfg.account,
        Source::Harness,
        Utc::now(),
        vec![ratio_meter(
            "5h",
            "5h",
            MeterKind::Rolling,
            91.0,
            Reset::At {
                at: now + TimeDelta::hours(4),
            },
        )],
    );
    fs::write(
        &stale_file,
        serde_json::to_string_pretty(&stale_v2).unwrap(),
    )
    .unwrap();
    let out_partial = run_aqd(
        dir.path(),
        &[
            "quota",
            "query",
            "--account",
            "harness-stale,harness-broken",
            "--refresh",
            "--strict-fresh",
            "--json",
        ],
    );
    assert!(out_partial.status.success());
    let json_partial = parse_json(&out_partial);
    assert_eq!(json_partial["ok"], true);
    let refreshed: Vec<&str> = json_partial["refreshedAccounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(refreshed, vec!["harness-broken", "harness-stale"]);
    assert_eq!(find_target(&json_partial, "harness-stale")["status"], "healthy");
    assert_eq!(
        find_target(&json_partial, "harness-stale")["windows"]["5h"]["remainingPercent"],
        91.0
    );
    let broken = find_target(&json_partial, "harness-broken");
    assert_eq!(broken["status"], "stale_cache");
    assert_eq!(broken["available"], false);

    // 5. Disabled account is NEVER probed even on --refresh; cold-start enabled account IS probed on --max-age.
    let mut disabled_cfg = make_harness_cfg("harness-disabled", &missing_file);
    disabled_cfg.enabled = false;
    let cold_file = dir.path().join("cold-harness.json");
    let cold_cfg = make_harness_cfg("harness-cold", &cold_file);
    let cold_snap = healthy_snapshot(
        &cold_cfg.account,
        Source::Harness,
        Utc::now(),
        vec![ratio_meter(
            "5h",
            "5h",
            MeterKind::Rolling,
            55.0,
            Reset::At {
                at: now + TimeDelta::hours(2),
            },
        )],
    );
    fs::write(&cold_file, serde_json::to_string_pretty(&cold_snap).unwrap()).unwrap();
    {
        let storage = Storage::open(dir.path()).expect("open db");
        storage.save_account_config(&disabled_cfg).unwrap();
        storage.save_account_config(&cold_cfg).unwrap();
    }

    let out_disabled = run_aqd(
        dir.path(),
        &[
            "quota",
            "query",
            "--account",
            "harness-disabled",
            "--refresh",
            "--json",
        ],
    );
    assert!(out_disabled.status.success());
    let json_disabled = parse_json(&out_disabled);
    assert!(
        json_disabled.get("refreshedAccounts").is_none(),
        "disabled account must never be refreshed: {json_disabled}"
    );
    assert_eq!(
        find_target(&json_disabled, "harness-disabled")["availability"]["state"],
        "disabled"
    );

    let out_cold = run_aqd(
        dir.path(),
        &[
            "quota",
            "query",
            "--account",
            "harness-cold",
            "--max-age",
            "60",
            "--json",
        ],
    );
    assert!(out_cold.status.success());
    let json_cold = parse_json(&out_cold);
    assert_eq!(
        json_cold["refreshedAccounts"],
        serde_json::json!(["harness-cold"])
    );
    assert_eq!(
        find_target(&json_cold, "harness-cold")["windows"]["5h"]["remainingPercent"],
        55.0
    );

    // 6. Sub-target --target <id>:balance:<meter> recovers from cached cold-start AdapterError
    //    (observed_at: None, meters: []) on both --refresh and --max-age!
    let cold_bal_file = dir.path().join("cold-balance-harness.json");
    let cold_bal_cfg = make_harness_cfg("harness-bal-err", &cold_bal_file);
    let cold_err_snap = QuotaSnapshot {
        schema_version: 1,
        revision: 1,
        account: cold_bal_cfg.account.clone(),
        source: Source::Harness,
        status: Status::AdapterError,
        observed_at: None,
        attempted_at: Some(now - TimeDelta::seconds(30)),
        retry_at: None,
        problem: Some("file_unavailable".into()),
        meters: Vec::new(),
        model_usage: Vec::new(),
    };
    cold_err_snap.validate().expect("valid cold error snapshot");
    {
        let storage = Storage::open(dir.path()).expect("open db");
        storage.save_account_config(&cold_bal_cfg).unwrap();
        storage.save_snapshot(&cold_err_snap).unwrap();
    }

    // Now the harness file becomes available with a balance meter.
    let recovered_bal_snap = healthy_snapshot(
        &cold_bal_cfg.account,
        Source::Harness,
        Utc::now(),
        vec![balance_meter("balance-usd", "USD", Unit::Usd, "42.50")],
    );
    fs::write(
        &cold_bal_file,
        serde_json::to_string_pretty(&recovered_bal_snap).unwrap(),
    )
    .unwrap();

    let out_recover = run_aqd(
        dir.path(),
        &[
            "quota",
            "query",
            "--target",
            "harness-bal-err:balance:balance-usd",
            "--refresh",
            "--json",
        ],
    );
    assert!(out_recover.status.success());
    let json_recover = parse_json(&out_recover);
    assert_eq!(
        json_recover["refreshedAccounts"],
        serde_json::json!(["harness-bal-err"])
    );
    assert!(
        json_recover.get("unmatchedTargets").is_none(),
        "recovered balance sub-target must not be unmatched: {json_recover}"
    );
    let bal_target = find_target(&json_recover, "harness-bal-err:balance:balance-usd");
    assert_eq!(bal_target["kind"], "balance");
    assert_eq!(bal_target["available"], true);
    assert_eq!(bal_target["balance"]["remaining"], "42.50");

    // Re-seed cached cold AdapterError and verify --max-age also recovers the sub-target!
    {
        let storage = Storage::open(dir.path()).expect("open db");
        storage.save_snapshot(&cold_err_snap).unwrap();
    }
    let out_recover_age = run_aqd(
        dir.path(),
        &[
            "quota",
            "query",
            "--target",
            "harness-bal-err:balance:balance-usd",
            "--max-age",
            "60",
            "--json",
        ],
    );
    assert!(out_recover_age.status.success());
    let json_recover_age = parse_json(&out_recover_age);
    assert_eq!(
        json_recover_age["refreshedAccounts"],
        serde_json::json!(["harness-bal-err"])
    );
    assert!(json_recover_age.get("unmatchedTargets").is_none());
    assert_eq!(
        find_target(&json_recover_age, "harness-bal-err:balance:balance-usd")["balance"]
            ["remaining"],
        "42.50"
    );
}

#[test]
fn invalid_arguments_and_backward_compatibility() {
    let dir = TempDir::new("compat_and_errors");
    let now = Utc::now();
    seed_full_fixture(dir.path(), now);

    // Error code checks
    let cases = [
        (&["quota", "query", "--windows", "2h", "--json"][..], "INVALID_WINDOW"),
        (&["quota", "query", "--windows", "", "--json"][..], "INVALID_WINDOW"),
        (&["quota", "query", "--sort-window", "all", "--json"][..], "INVALID_WINDOW"),
        (&["quota", "query", "--sort", "bogus", "--json"][..], "INVALID_ARGUMENT"),
        (&["quota", "query", "--format", "table", "--json"][..], "INVALID_ARGUMENT"),
        (&["quota", "query", "--format", "yaml", "--json"][..], "INVALID_ARGUMENT"),
        (&["quota", "query", "--max-age", "-1", "--json"][..], "INVALID_ARGUMENT"),
        (&["quota", "query", "--provider", "BAD!", "--json"][..], "INVALID_PROVIDER"),
    ];
    for (args, expected_code) in cases {
        let out = run_aqd(dir.path(), args);
        assert!(!out.status.success(), "args {args:?} should fail");
        let stdout = stdout_str(&out);
        assert_eq!(stdout.trim().lines().count(), 1, "error with --json must be single-line");
        let json = parse_json(&out);
        assert_eq!(json["ok"], false);
        assert_eq!(json["changed"], false);
        assert_eq!(json["error"]["code"], expected_code, "args: {args:?}");
    }

    // Backward compatibility: `aqd quota list --json`
    let out_list = run_aqd(dir.path(), &["quota", "list", "--json"]);
    assert!(out_list.status.success());
    let json_list = parse_json(&out_list);
    assert_eq!(json_list["ok"], true);
    assert_eq!(json_list["operation"], "quota.list");
    assert_eq!(json_list["accounts"].as_array().unwrap().len(), 5);

    let out_list_od = run_aqd(
        dir.path(),
        &["quota", "list", "--provider", "opendesign", "--json"],
    );
    assert!(out_list_od.status.success());
    let json_list_od = parse_json(&out_list_od);
    assert_eq!(json_list_od["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(json_list_od["accounts"][0]["id"], "opendesign-local");

    // Help mentions `aqd quota list`, `aqd quota query` (--include-credits), and `aqd credits`
    let out_help = run_aqd(dir.path(), &["--help"]);
    assert!(out_help.status.success());
    let help = stdout_str(&out_help);
    assert!(help.contains("aqd quota list"));
    assert!(help.contains("aqd quota query"));
    assert!(help.contains("--include-credits"));
    assert!(help.contains("aqd credits list"));
}
