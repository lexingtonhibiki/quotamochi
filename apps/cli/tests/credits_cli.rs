use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

use chrono::{Local, TimeDelta, Utc};
use quota_core::{
    config::{AccountConfig, CredentialRef},
    dashboard::OpenaiGrant,
    Account, Limit, Meter, MeterKind, QuotaSnapshot, Reset, Source, Status,
};
use quota_storage::Storage;
use serde_json::{json, Value};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "quotamochi_credits_cli_{label}_{}_{}",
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

fn seed_subscription(profile_dir: &Path) {
    let now = Utc::now();
    let storage = Storage::open(profile_dir).expect("open db");
    let cfg = AccountConfig {
        account: Account {
            id: "opendesign-local".into(),
            alias: "OpenDesign".into(),
            name: "OpenDesign".into(),
            provider: "opendesign".into(),
        },
        enabled: true,
        credential: CredentialRef::LocalOpenDesign,
        harness: None,
        base_url: None,
        cli_path: None,
        poll_seconds: 300,
        ttl_seconds: 1200,
    };
    let snap = QuotaSnapshot {
        schema_version: 1,
        revision: 1,
        account: cfg.account.clone(),
        source: Source::Live,
        status: Status::Healthy,
        observed_at: Some(now - TimeDelta::seconds(10)),
        attempted_at: Some(now - TimeDelta::seconds(10)),
        retry_at: None,
        problem: None,
        meters: vec![Meter {
            id: "1w".into(),
            label: "1w".into(),
            kind: MeterKind::Periodic,
            limit: Limit::Ratio {
                remaining_percent: 65.0,
            },
            reset: Reset::At {
                at: now + TimeDelta::days(3),
            },
        }],
        model_usage: Vec::new(),
    };
    snap.validate().unwrap();
    storage.save_account_config(&cfg).unwrap();
    storage.save_snapshot(&snap).unwrap();
}

#[test]
fn empty_profile_credits_list_is_readonly_and_creates_no_files() {
    let parent = TempDir::new("empty");
    let missing = parent.path().join("nonexistent-profile");
    assert!(!missing.exists());

    let out_json = run_aqd(&missing, &["credits", "list", "--json"]);
    assert!(out_json.status.success());
    let stdout = stdout_str(&out_json);
    assert_eq!(stdout.trim().lines().count(), 1);
    let json = parse_json(&out_json);
    assert_eq!(json["ok"], true);
    assert_eq!(json["operation"], "credits.list");
    assert_eq!(json["schemaVersion"], 1);
    assert_eq!(json["summary"]["total"], 0);
    assert_eq!(json["pools"], json!([]));

    let out_table = run_aqd(&missing, &["credits", "list", "--format", "table"]);
    assert!(out_table.status.success());
    assert!(stdout_str(&out_table).contains("No matching credit pools."));

    assert!(
        !missing.exists(),
        "credits list must never create profile directory or credit-pools.json"
    );
}

#[test]
fn legacy_openai_grant_auto_hydrates_for_credits_list_and_quota_query() {
    let dir = TempDir::new("legacy_openai");
    let now = Utc::now();
    let future_date = (Local::now().date_naive()) + TimeDelta::days(120);

    let grant = OpenaiGrant {
        automatic: true,
        expires_on: Some(future_date),
        expiring_cents: Some(7500),
        total_cents: 10000,
        remaining_cents: Some(7500),
        recorded_at: now - TimeDelta::minutes(5),
    };
    assert!(grant.valid());
    fs::write(
        dir.path().join("openai-grant.json"),
        serde_json::to_string_pretty(&grant).unwrap(),
    )
    .unwrap();
    fs::write(
        dir.path().join("openai-sync.json"),
        r#"{"enabled": true, "widget": true}"#,
    )
    .unwrap();

    // 1. `aqd credits list --json` hydrates legacy OpenAI grant without writing credit-pools.json!
    let out_list = run_aqd(dir.path(), &["credits", "list", "--json"]);
    assert!(out_list.status.success());
    let json_list = parse_json(&out_list);
    assert_eq!(json_list["ok"], true);
    assert_eq!(json_list["operation"], "credits.list");
    assert_eq!(json_list["summary"]["total"], 1);
    assert_eq!(json_list["summary"]["available"], 1);
    assert_eq!(json_list["pools"][0]["poolId"], "openai-credits");
    assert_eq!(json_list["pools"][0]["provider"], "openai-credits");
    assert_eq!(json_list["pools"][0]["remainingMinor"], 7500);
    assert_eq!(json_list["pools"][0]["remainingTextEn"], "$75.00");
    assert_eq!(json_list["pools"][0]["freshness"], "fresh");
    assert!(
        !dir.path().join("credit-pools.json").exists(),
        "read-only hydration must not create credit-pools.json"
    );

    // 2. `aqd quota query --include-credits --json` works even WITHOUT quota.db!
    let out_q_inc = run_aqd(dir.path(), &["quota", "query", "--include-credits", "--json"]);
    assert!(out_q_inc.status.success());
    let json_q_inc = parse_json(&out_q_inc);
    assert_eq!(json_q_inc["targets"].as_array().unwrap().len(), 1);
    let target = &json_q_inc["targets"][0];
    assert_eq!(target["id"], "openai-credits");
    assert_eq!(target["kind"], "credit_pool");
    assert_eq!(target["available"], true);
    assert!(target.get("windows").is_none(), "credit pool must not pollute windows");
    assert_eq!(target["creditPool"]["remainingTextEn"], "$75.00");
    assert!(!dir.path().join("quota.db").exists());

    // 3. Seed a subscription account and verify default `aqd quota query` stays pure subscriptions,
    //    while `--provider openai-credits` auto-includes the credit pool!
    seed_subscription(dir.path());
    let out_default = run_aqd(dir.path(), &["quota", "query", "--json"]);
    assert!(out_default.status.success());
    let json_default = parse_json(&out_default);
    let default_ids: Vec<&str> = json_default["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(default_ids, vec!["opendesign-local"]);

    let out_explicit = run_aqd(
        dir.path(),
        &["quota", "query", "--provider", "openai-credits", "--json"],
    );
    assert!(out_explicit.status.success());
    let json_explicit = parse_json(&out_explicit);
    assert_eq!(json_explicit["targets"].as_array().unwrap().len(), 1);
    assert_eq!(json_explicit["targets"][0]["id"], "openai-credits");

    // Table for credit-only explicit query omits dead 5H/1W columns and displays balance + expiry!
    let out_explicit_table = run_aqd(
        dir.path(),
        &[
            "quota",
            "query",
            "--provider",
            "openai-credits",
            "--format",
            "table",
        ],
    );
    assert!(out_explicit_table.status.success());
    let exp_table = stdout_str(&out_explicit_table);
    assert!(exp_table.contains("BALANCE"), "table:\n{exp_table}");
    assert!(exp_table.contains("NEAREST EXPIRY"), "table:\n{exp_table}");
    assert!(exp_table.contains("$75.00"), "table:\n{exp_table}");
    assert!(
        !exp_table.contains("5H") && !exp_table.contains("1W"),
        "credit-only query table should omit empty subscription window columns:\n{exp_table}"
    );

    // Mixed table with --include-credits renders both subscriptions and credit pool cleanly.
    let out_mixed_table = run_aqd(
        dir.path(),
        &["quota", "query", "--include-credits", "--format", "table"],
    );
    assert!(out_mixed_table.status.success());
    let mixed_table = stdout_str(&out_mixed_table);
    assert!(mixed_table.contains("opendesign-local"), "table:\n{mixed_table}");
    assert!(mixed_table.contains("openai-credits"), "table:\n{mixed_table}");
    assert!(mixed_table.contains("$75.00"), "table:\n{mixed_table}");
    assert!(
        mixed_table.contains(&format!("exp {}", future_date.format("%Y-%m-%d"))),
        "table:\n{mixed_table}"
    );
}

#[test]
fn record_workbuddy_and_trae_lots_sort_strict_fresh_dry_run_and_clear() {
    let dir = TempDir::new("record_multi");
    let today = Local::now().date_naive();
    let d_soon = today + TimeDelta::days(3);
    let d_mid = today + TimeDelta::days(15);
    let d_far = today + TimeDelta::days(45);
    let d_past = today - TimeDelta::days(2);

    // 1. --dry-run validates and computes preview WITHOUT creating credit-pools.json
    let out_dry = run_aqd(
        dir.path(),
        &[
            "credits",
            "record",
            "--pool",
            "workbuddy-ai",
            "--remaining",
            "2450.50",
            "--total",
            "5500",
            "--expires",
            &d_mid.format("%Y-%m-%d").to_string(),
            "--source",
            "plan_base",
            "--dry-run",
            "--json",
        ],
    );
    assert!(out_dry.status.success());
    let json_dry = parse_json(&out_dry);
    assert_eq!(json_dry["ok"], true);
    assert_eq!(json_dry["operation"], "credits.record");
    assert_eq!(json_dry["changed"], true);
    assert_eq!(json_dry["dryRun"], true);
    assert_eq!(json_dry["pool"]["remainingMinor"], 245050);
    assert_eq!(json_dry["pool"]["remainingTextEn"], "2,450.50 credits");
    assert!(
        !dir.path().join("credit-pools.json").exists(),
        "--dry-run must not write credit-pools.json"
    );

    // 2. Persist WorkBuddy AI with fractional credits (2450.50) and month-end expiry
    let out_wb = run_aqd(
        dir.path(),
        &[
            "credits",
            "record",
            "--pool",
            "workbuddy-ai",
            "--remaining",
            "2450.50",
            "--total",
            "5500",
            "--expires",
            &d_mid.format("%Y-%m-%d").to_string(),
            "--source",
            "checkin",
            "--scope",
            "general",
            "--org",
            "Personal",
            "--widget",
            "true",
            "--json",
        ],
    );
    assert!(out_wb.status.success());
    let json_wb = parse_json(&out_wb);
    assert_eq!(json_wb["changed"], true);
    assert_eq!(json_wb["dryRun"], false);
    assert_eq!(json_wb["pool"]["remainingMinor"], 245050);
    assert_eq!(json_wb["pool"]["totalMinor"], 550000);
    assert_eq!(json_wb["pool"]["organization"], "Personal");
    assert_eq!(json_wb["pool"]["lots"].as_array().unwrap().len(), 1);
    assert_eq!(json_wb["pool"]["lots"][0]["source"], "checkin");
    assert_eq!(json_wb["pool"]["lots"][0]["scope"], "general");

    // 3. Persist Trae CN with multiple lots (membership + addon + daily check-in) via --lot-json!
    let trae_lots = json!([
        {
            "lotId": "lot-checkin",
            "source": "reward",
            "remaining": "300",
            "total": "300",
            "expiresOn": d_soon.format("%Y-%m-%d").to_string(),
            "tzOffsetMinutes": 480
        },
        {
            "lotId": "lot-membership",
            "source": "membership",
            "remaining": "3200",
            "total": "4000",
            "expiresOn": d_far.format("%Y-%m-%d").to_string(),
            "tzOffsetMinutes": 480
        },
        {
            "lotId": "lot-addon",
            "source": "addon",
            "remaining": "1000",
            "total": "1000",
            "expiresOn": d_far.format("%Y-%m-%d").to_string(),
            "tzOffsetMinutes": 480
        }
    ])
    .to_string();

    let out_trae = run_aqd(
        dir.path(),
        &[
            "credits",
            "record",
            "--pool",
            "trae-cn-credits",
            "--lot-json",
            &trae_lots,
            "--json",
        ],
    );
    assert!(out_trae.status.success());
    let json_trae = parse_json(&out_trae);
    assert_eq!(json_trae["pool"]["poolId"], "trae-cn-credits");
    assert_eq!(json_trae["pool"]["remainingMinor"], 4500);
    assert_eq!(json_trae["pool"]["remainingTextEn"], "4,500 credits");
    assert_eq!(json_trae["pool"]["activeLotCount"], 3);
    assert_eq!(json_trae["pool"]["nearestExpiry"]["expiringMinor"], 300);
    assert_eq!(json_trae["pool"]["nearestExpiry"]["partial"], true);
    assert_eq!(json_trae["pool"]["urgency"], "soon");

    // 4. Add a stale automatic OpenAI grant (45 minutes old -> StaleAge) AND an expired WorkBuddy CN pool
    let stale_openai = OpenaiGrant {
        automatic: true,
        expires_on: Some(d_far),
        expiring_cents: Some(5000),
        total_cents: 10000,
        remaining_cents: Some(5000),
        recorded_at: Utc::now() - TimeDelta::minutes(45),
    };
    fs::write(
        dir.path().join("openai-grant.json"),
        serde_json::to_string_pretty(&stale_openai).unwrap(),
    )
    .unwrap();

    let out_wb_cn = run_aqd(
        dir.path(),
        &[
            "credits",
            "record",
            "--pool",
            "workbuddy-cn",
            "--remaining",
            "500",
            "--expires",
            &d_past.format("%Y-%m-%d").to_string(),
            "--json",
        ],
    );
    assert!(out_wb_cn.status.success());
    let json_wb_cn = parse_json(&out_wb_cn);
    assert_eq!(json_wb_cn["pool"]["available"], false);
    assert_eq!(json_wb_cn["pool"]["freshness"], "stale_past_expiry");

    // 5. `aqd credits list --sort expiry --only-available --json`:
    //    trae-cn-credits (3d) < workbuddy-ai (15d) < openai-credits (45d); expired workbuddy-cn excluded!
    let out_exp = run_aqd(
        dir.path(),
        &[
            "credits",
            "list",
            "--sort",
            "expiry",
            "--only-available",
            "--json",
        ],
    );
    assert!(out_exp.status.success());
    let json_exp = parse_json(&out_exp);
    let exp_ids: Vec<&str> = json_exp["pools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["poolId"].as_str().unwrap())
        .collect();
    assert_eq!(
        exp_ids,
        vec!["trae-cn-credits", "workbuddy-ai", "openai-credits"]
    );

    // 6. `--strict-fresh --only-available` excludes stale `openai-credits` (45m > 30m)!
    let out_strict = run_aqd(
        dir.path(),
        &[
            "credits",
            "list",
            "--strict-fresh",
            "--only-available",
            "--sort",
            "remaining",
            "--json",
        ],
    );
    assert!(out_strict.status.success());
    let json_strict = parse_json(&out_strict);
    let strict_ids: Vec<&str> = json_strict["pools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["poolId"].as_str().unwrap())
        .collect();
    assert_eq!(strict_ids, vec!["trae-cn-credits", "workbuddy-ai"]);

    // 7. `--format table` displays all required columns cleanly!
    let out_table = run_aqd(dir.path(), &["credits", "list", "--format", "table"]);
    assert!(out_table.status.success());
    let table = stdout_str(&out_table);
    for col in [
        "POOL",
        "PROVIDER",
        "STATE",
        "REMAINING",
        "NEAREST EXPIRY",
        "LOTS",
        "FRESHNESS",
    ] {
        assert!(table.contains(col), "missing col {col}:\n{table}");
    }
    assert!(table.contains("trae-cn-credits"), "table:\n{table}");
    assert!(table.contains("4,500 credits"), "table:\n{table}");
    assert!(table.contains("2,450.50 credits"), "table:\n{table}");
    assert!(table.contains("3 active"), "table:\n{table}");

    // 8. Non-pollution check: `aqd quota query --include-credits --json` keeps credit pools out of windows
    let out_q = run_aqd(dir.path(), &["quota", "query", "--include-credits", "--json"]);
    assert!(out_q.status.success());
    let json_q = parse_json(&out_q);
    for target in json_q["targets"].as_array().unwrap() {
        assert_eq!(target["kind"], "credit_pool");
        assert!(target.get("windows").is_none());
    }

    // 9. `--clear` removes recorded snapshot cleanly without affecting other pools
    let out_clear = run_aqd(
        dir.path(),
        &["credits", "record", "--pool", "workbuddy-ai", "--clear", "--json"],
    );
    assert!(out_clear.status.success());
    let json_clear = parse_json(&out_clear);
    assert_eq!(json_clear["changed"], true);
    assert!(json_clear["pool"].is_null());

    // Clearing again is idempotent (changed: false)
    let out_clear2 = run_aqd(
        dir.path(),
        &["credits", "record", "--pool", "workbuddy-ai", "--clear", "--json"],
    );
    assert!(out_clear2.status.success());
    assert_eq!(parse_json(&out_clear2)["changed"], false);

    // Clearing `openai-credits` does NOT get resurrected by legacy `openai-grant.json`!
    let out_clear_oa = run_aqd(
        dir.path(),
        &[
            "credits",
            "record",
            "--pool",
            "openai-credits",
            "--clear",
            "--json",
        ],
    );
    assert!(out_clear_oa.status.success());
    let out_after_clear = run_aqd(dir.path(), &["credits", "list", "--json"]);
    let json_after_clear = parse_json(&out_after_clear);
    let after_ids: Vec<&str> = json_after_clear["pools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["poolId"].as_str().unwrap())
        .collect();
    assert!(!after_ids.contains(&"workbuddy-ai"));
    assert!(!after_ids.contains(&"openai-credits"));
    assert!(after_ids.contains(&"trae-cn-credits"));
}

#[test]
fn credits_validation_errors_and_help_text() {
    let dir = TempDir::new("errors");

    let cases = [
        (&["credits", "record", "--pool", "unknown-pool", "--remaining", "10", "--json"][..], "INVALID_POOL"),
        // Trae CN scale=0 rejects fractional credits!
        (&["credits", "record", "--pool", "trae-cn-credits", "--remaining", "12.5", "--json"][..], "INVALID_ARGUMENT"),
        // WorkBuddy scale=2 rejects 3 decimal places!
        (&["credits", "record", "--pool", "workbuddy-ai", "--remaining", "12.345", "--json"][..], "INVALID_ARGUMENT"),
        // remaining > total rejected
        (&["credits", "record", "--pool", "workbuddy-ai", "--remaining", "200", "--total", "100", "--json"][..], "INVALID_ARGUMENT"),
        // invalid date rejected
        (&["credits", "record", "--pool", "workbuddy-ai", "--remaining", "100", "--expires", "2026-02-30", "--json"][..], "INVALID_ARGUMENT"),
        // --clear combined with --remaining rejected
        (&["credits", "record", "--pool", "workbuddy-ai", "--clear", "--remaining", "10", "--json"][..], "INVALID_ARGUMENT"),
        // --format table combined with --json rejected
        (&["credits", "list", "--format", "table", "--json"][..], "INVALID_ARGUMENT"),
        // invalid sort
        (&["credits", "list", "--sort", "bogus", "--json"][..], "INVALID_ARGUMENT"),
        // invalid provider
        (&["credits", "list", "--provider", "BAD!", "--json"][..], "INVALID_PROVIDER"),
    ];

    for (args, expected_code) in cases {
        let out = run_aqd(dir.path(), args);
        assert!(!out.status.success(), "args {args:?} should fail");
        let stdout = stdout_str(&out);
        assert_eq!(stdout.trim().lines().count(), 1);
        let json = parse_json(&out);
        assert_eq!(json["ok"], false);
        assert_eq!(json["changed"], false);
        assert_eq!(json["error"]["code"], expected_code, "args: {args:?}");
    }

    let out_help = run_aqd(dir.path(), &["--help"]);
    assert!(out_help.status.success());
    let help = stdout_str(&out_help);
    assert!(help.contains("aqd credits list"));
    assert!(help.contains("aqd credits record"));
    assert!(help.contains("--include-credits"));
}

#[test]
fn trae_ai_usd_and_trae_cn_credits_side_by_side_and_provider_filtering() {
    let dir = TempDir::new("trae_intl_and_cn");
    let today = Local::now().date_naive();
    let d_intl = (today + TimeDelta::days(18)).format("%Y-%m-%d").to_string();
    let d_cn = (today + TimeDelta::days(10)).format("%Y-%m-%d").to_string();

    // 1. Exact cents validation on trae-ai-credits (Unit::Usd, scale: 2)
    let out_bad_prec = run_aqd(
        dir.path(),
        &[
            "credits",
            "record",
            "--pool",
            "trae-ai-credits",
            "--remaining",
            "14.505",
            "--json",
        ],
    );
    assert!(!out_bad_prec.status.success());
    assert_eq!(parse_json(&out_bad_prec)["error"]["code"], "INVALID_ARGUMENT");

    let out_over_total = run_aqd(
        dir.path(),
        &[
            "credits",
            "record",
            "--pool",
            "trae-ai-credits",
            "--remaining",
            "25.00",
            "--total",
            "20.00",
            "--json",
        ],
    );
    assert!(!out_over_total.status.success());
    assert_eq!(parse_json(&out_over_total)["error"]["code"], "INVALID_ARGUMENT");

    // 2. Record Trae International (USD, scale 2)
    let out_ai = run_aqd(
        dir.path(),
        &[
            "credits",
            "record",
            "--pool",
            "trae-ai-credits",
            "--remaining",
            "14.50",
            "--total",
            "20.00",
            "--expires",
            &d_intl,
            "--source",
            "plan_base",
            "--json",
        ],
    );
    assert!(out_ai.status.success());
    let json_ai = parse_json(&out_ai);
    assert_eq!(json_ai["ok"], true);
    assert_eq!(json_ai["poolId"], "trae-ai-credits");
    assert_eq!(json_ai["pool"]["provider"], "trae-ai");
    assert_eq!(json_ai["pool"]["label"], "Trae");
    assert_eq!(json_ai["pool"]["shortLabel"], "TR");
    assert_eq!(json_ai["pool"]["unit"], "USD");
    assert_eq!(json_ai["pool"]["scale"], 2);
    assert_eq!(json_ai["pool"]["remainingMinor"], 1450);
    assert_eq!(json_ai["pool"]["totalMinor"], 2000);
    assert_eq!(json_ai["pool"]["remainingTextEn"], "$14.50");
    assert_eq!(json_ai["pool"]["totalTextEn"], "$20.00");
    assert_eq!(
        json_ai["pool"]["consoleUrl"],
        "https://www.trae.ai/account-setting#usage"
    );

    // 3. Record Trae CN (integer credits, scale 0) alongside
    let out_cn = run_aqd(
        dir.path(),
        &[
            "credits",
            "record",
            "--pool",
            "trae-cn-credits",
            "--remaining",
            "3200",
            "--total",
            "4000",
            "--expires",
            &d_cn,
            "--source",
            "membership",
            "--json",
        ],
    );
    assert!(out_cn.status.success());
    let json_cn = parse_json(&out_cn);
    assert_eq!(json_cn["pool"]["provider"], "trae-cn");
    assert_eq!(json_cn["pool"]["unit"], "credit");
    assert_eq!(json_cn["pool"]["scale"], 0);
    assert_eq!(json_cn["pool"]["remainingTextEn"], "3,200 credits");

    // 4. `aqd credits list` provider filtering: `trae-ai`, `trae-cn`, and umbrella `trae`
    let list_ai = parse_json(&run_aqd(
        dir.path(),
        &["credits", "list", "--provider", "trae-ai", "--json"],
    ));
    let ai_ids: Vec<&str> = list_ai["pools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["poolId"].as_str().unwrap())
        .collect();
    assert_eq!(ai_ids, vec!["trae-ai-credits"]);

    let list_cn = parse_json(&run_aqd(
        dir.path(),
        &["credits", "list", "--provider", "trae-cn", "--json"],
    ));
    let cn_ids: Vec<&str> = list_cn["pools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["poolId"].as_str().unwrap())
        .collect();
    assert_eq!(cn_ids, vec!["trae-cn-credits"]);

    let list_both = parse_json(&run_aqd(
        dir.path(),
        &["credits", "list", "--provider", "trae", "--json"],
    ));
    let both_ids: Vec<&str> = list_both["pools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["poolId"].as_str().unwrap())
        .collect();
    assert_eq!(both_ids, vec!["trae-ai-credits", "trae-cn-credits"]);

    let out_list_table = run_aqd(
        dir.path(),
        &["credits", "list", "--provider", "trae", "--format", "table"],
    );
    assert!(out_list_table.status.success());
    let list_table = stdout_str(&out_list_table);
    assert!(list_table.contains("trae-ai-credits"), "table:\n{list_table}");
    assert!(list_table.contains("$14.50"), "table:\n{list_table}");
    assert!(list_table.contains("trae-cn-credits"), "table:\n{list_table}");
    assert!(list_table.contains("3,200 credits"), "table:\n{list_table}");

    // 5. `aqd quota query` provider filtering: `trae-ai`, `trae-cn`, and umbrella `trae`
    let q_ai = parse_json(&run_aqd(
        dir.path(),
        &["quota", "query", "--provider", "trae-ai", "--json"],
    ));
    let q_ai_ids: Vec<&str> = q_ai["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(q_ai_ids, vec!["trae-ai-credits"]);
    assert_eq!(q_ai["targets"][0]["kind"], "credit_pool");
    assert!(q_ai["targets"][0].get("windows").is_none());

    let q_cn = parse_json(&run_aqd(
        dir.path(),
        &["quota", "query", "--provider", "trae-cn", "--json"],
    ));
    let q_cn_ids: Vec<&str> = q_cn["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(q_cn_ids, vec!["trae-cn-credits"]);

    let q_both = parse_json(&run_aqd(
        dir.path(),
        &["quota", "query", "--provider", "trae", "--json"],
    ));
    let q_both_ids: Vec<&str> = q_both["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(q_both_ids, vec!["trae-ai-credits", "trae-cn-credits"]);

    let out_q_table = run_aqd(
        dir.path(),
        &["quota", "query", "--provider", "trae", "--format", "table"],
    );
    assert!(out_q_table.status.success());
    let q_table = stdout_str(&out_q_table);
    assert!(q_table.contains("$14.50"), "table:\n{q_table}");
    assert!(q_table.contains("3,200 credits"), "table:\n{q_table}");
    assert!(
        !q_table.contains("5H") && !q_table.contains("1W"),
        "credit-only query table must omit empty subscription window columns:\n{q_table}"
    );

    // 6. Multi-lot USD recording (plan_base + plan_bonus) on trae-ai-credits
    let lots = json!([
        {
            "source": "plan_base",
            "remaining": "12.25",
            "total": "20.00",
            "expiresOn": d_intl
        },
        {
            "source": "plan_bonus",
            "remaining": "3.75",
            "expiresOn": d_intl
        }
    ])
    .to_string();
    let out_lots = run_aqd(
        dir.path(),
        &[
            "credits",
            "record",
            "--pool",
            "trae-ai-credits",
            "--lot-json",
            &lots,
            "--json",
        ],
    );
    assert!(out_lots.status.success());
    let json_lots = parse_json(&out_lots);
    assert_eq!(json_lots["pool"]["remainingMinor"], 1600);
    assert_eq!(json_lots["pool"]["remainingTextEn"], "$16.00");
    assert_eq!(json_lots["pool"]["activeLotCount"], 2);
}
