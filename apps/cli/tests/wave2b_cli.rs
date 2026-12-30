use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

use chrono::{Local, TimeDelta, Utc};
use quota_core::{
    config::{AccountConfig, CredentialRef},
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
            "quotamochi_wave2b_{label}_{}_{}",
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

fn run_aqd_with_home(profile_dir: &Path, home_dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_aqd"))
        .args(args)
        .env("AI_QUOTA_PROFILE_DIR", profile_dir)
        .env("USERPROFILE", home_dir)
        .env("HOME", home_dir)
        .env_remove("CLAUDE_CONFIG_DIR")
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

#[test]
fn custom_credit_pool_crud_template_and_file_harness_refresh() {
    let dir = TempDir::new("custom_pools");
    let profile = dir.path().join("profile");
    let future_date = (Local::now().date_naive() + TimeDelta::days(30))
        .format("%Y-%m-%d")
        .to_string();

    // 1. `credits pool list` on non-existent profile lists all 5 built-ins without creating files
    let out_list0 = run_aqd(&profile, &["credits", "pool", "list", "--json"]);
    assert!(out_list0.status.success());
    let json_list0 = parse_json(&out_list0);
    assert_eq!(json_list0["ok"], true);
    assert_eq!(json_list0["operation"], "credits.pool.list");
    assert_eq!(json_list0["pools"].as_array().unwrap().len(), 5);
    assert!(json_list0["pools"]
        .as_array()
        .unwrap()
        .iter()
        .all(|p| p["custom"] == false && p["hasHarness"] == false));
    assert!(!profile.exists(), "pool list must not create profile dir");

    // 2. `credits pool template` outputs a valid CreditPoolSnapshot v1 template
    let out_tpl = run_aqd(
        &profile,
        &[
            "credits",
            "pool",
            "template",
            "--id",
            "acme-credits",
            "--name",
            "Acme Credits",
            "--provider",
            "acme",
            "--unit",
            "USD",
            "--scale",
            "2",
            "--json",
        ],
    );
    assert!(out_tpl.status.success());
    let json_tpl = parse_json(&out_tpl);
    assert_eq!(json_tpl["schemaVersion"], 1);
    assert_eq!(json_tpl["poolId"], "acme-credits");
    assert_eq!(json_tpl["provider"], "acme");
    assert_eq!(json_tpl["unit"], "USD");
    assert_eq!(json_tpl["scale"], 2);
    assert_eq!(json_tpl["lots"].as_array().unwrap().len(), 1);

    // 3. Reject built-in collision, invalid poll < 30s with harness, non-HTTPS console URL
    let out_builtin = run_aqd(
        &profile,
        &[
            "credits",
            "pool",
            "add",
            "--id",
            "openai-credits",
            "--name",
            "Collision",
            "--json",
        ],
    );
    assert!(!out_builtin.status.success());
    assert_eq!(parse_json(&out_builtin)["error"]["code"], "INVALID_POOL");

    let harness_file = dir.path().join("acme-auto.json");
    let payload_v1 = json!({
        "organization": "Acme Labs",
        "lots": [
            {
                "lotId": "lot-1",
                "source": "grant",
                "totalMinor": 10000,
                "remainingMinor": 4250,
                "expiresOn": future_date
            }
        ]
    });
    fs::write(&harness_file, serde_json::to_vec_pretty(&payload_v1).unwrap()).unwrap();

    let out_fast_poll = run_aqd(
        &profile,
        &[
            "credits",
            "pool",
            "add",
            "--id",
            "acme-auto",
            "--name",
            "Acme Auto",
            "--file",
            harness_file.to_str().unwrap(),
            "--poll",
            "10",
            "--json",
        ],
    );
    assert!(!out_fast_poll.status.success());
    assert_eq!(parse_json(&out_fast_poll)["error"]["code"], "INVALID_ARGUMENT");

    // 4. Dry-run add does NOT persist
    let out_dry = run_aqd(
        &profile,
        &[
            "credits",
            "pool",
            "add",
            "--id",
            "acme-manual",
            "--name",
            "Acme Manual",
            "--short",
            "AM",
            "--provider",
            "acme",
            "--unit",
            "credit",
            "--scale",
            "2",
            "--dry-run",
            "--json",
        ],
    );
    assert!(out_dry.status.success());
    assert_eq!(parse_json(&out_dry)["dryRun"], true);
    assert!(!profile.join("credit-pools.json").exists());

    // 5. Add manual custom pool + record balance + query
    let out_add_manual = run_aqd(
        &profile,
        &[
            "credits",
            "pool",
            "add",
            "--id",
            "acme-manual",
            "--name",
            "Acme Manual",
            "--short",
            "AM",
            "--provider",
            "acme",
            "--unit",
            "credit",
            "--scale",
            "2",
            "--console-url",
            "https://acme.example.com/credits",
            "--deduction-order",
            "Soonest expiry first",
            "--json",
        ],
    );
    assert!(out_add_manual.status.success());
    let json_add_manual = parse_json(&out_add_manual);
    assert_eq!(json_add_manual["ok"], true);
    assert_eq!(json_add_manual["operation"], "credits.pool.add");
    assert_eq!(json_add_manual["poolId"], "acme-manual");

    let out_rec = run_aqd(
        &profile,
        &[
            "credits",
            "record",
            "--pool",
            "acme-manual",
            "--remaining",
            "325.50",
            "--total",
            "500",
            "--expires",
            &future_date,
            "--json",
        ],
    );
    assert!(out_rec.status.success());
    let json_rec = parse_json(&out_rec);
    assert_eq!(json_rec["pool"]["remainingMinor"], 32550);
    assert_eq!(json_rec["pool"]["remainingTextEn"], "325.50 credits");

    // 6. Add file-harness custom pool -> probes immediately and persists `$42.50`
    let out_add_auto = run_aqd(
        &profile,
        &[
            "credits",
            "pool",
            "add",
            "--id",
            "acme-auto",
            "--name",
            "Acme Auto",
            "--short",
            "AA",
            "--provider",
            "acme",
            "--unit",
            "USD",
            "--scale",
            "2",
            "--file",
            harness_file.to_str().unwrap(),
            "--poll",
            "60",
            "--ttl",
            "600",
            "--json",
        ],
    );
    assert!(out_add_auto.status.success());
    let json_add_auto = parse_json(&out_add_auto);
    assert_eq!(json_add_auto["pool"]["poolId"], "acme-auto");
    assert_eq!(json_add_auto["pool"]["remainingMinor"], 4250);
    assert_eq!(json_add_auto["pool"]["remainingTextEn"], "$42.50");
    assert_eq!(json_add_auto["pool"]["organization"], "Acme Labs");

    // 7. Update file payload to `$31.25` and refresh via `aqd credits list --refresh`
    let payload_v2 = json!({
        "organization": "Acme Labs",
        "lots": [
            {
                "lotId": "lot-1",
                "source": "grant",
                "totalMinor": 10000,
                "remainingMinor": 3125,
                "expiresOn": future_date
            }
        ]
    });
    fs::write(&harness_file, serde_json::to_vec_pretty(&payload_v2).unwrap()).unwrap();

    let out_ref_list = run_aqd(
        &profile,
        &["credits", "list", "--pool", "acme-auto", "--refresh", "--json"],
    );
    assert!(out_ref_list.status.success());
    let json_ref_list = parse_json(&out_ref_list);
    assert_eq!(json_ref_list["refreshedPools"], json!(["acme-auto"]));
    assert_eq!(json_ref_list["pools"][0]["remainingMinor"], 3125);
    assert_eq!(json_ref_list["pools"][0]["remainingTextEn"], "$31.25");

    // 8. Update file payload to `$19.00` and refresh via `aqd quota query --include-credits --refresh`
    let payload_v3 = json!({
        "organization": "Acme Labs",
        "lots": [
            {
                "lotId": "lot-1",
                "source": "grant",
                "totalMinor": 10000,
                "remainingMinor": 1900,
                "expiresOn": future_date
            }
        ]
    });
    fs::write(&harness_file, serde_json::to_vec_pretty(&payload_v3).unwrap()).unwrap();

    let out_q_ref = run_aqd(
        &profile,
        &[
            "quota",
            "query",
            "--include-credits",
            "--provider",
            "acme",
            "--refresh",
            "--json",
        ],
    );
    assert!(out_q_ref.status.success());
    let json_q_ref = parse_json(&out_q_ref);
    assert_eq!(json_q_ref["refreshedPools"], json!(["acme-auto"]));
    let auto_target = json_q_ref["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == "acme-auto")
        .expect("acme-auto in query targets");
    assert_eq!(auto_target["creditPool"]["remainingTextEn"], "$19.00");

    // 9. `credits pool list` shows built-ins + both custom pools with metadata
    let out_list1 = run_aqd(&profile, &["credits", "pool", "list", "--json"]);
    assert!(out_list1.status.success());
    let pools_arr = parse_json(&out_list1)["pools"].as_array().unwrap().clone();
    assert_eq!(pools_arr.len(), 7);
    let auto_meta = pools_arr.iter().find(|p| p["poolId"] == "acme-auto").unwrap();
    assert_eq!(auto_meta["custom"], true);
    assert_eq!(auto_meta["hasHarness"], true);
    assert_eq!(auto_meta["pollSeconds"], 60);
    assert_eq!(auto_meta["ttlSeconds"], 600);

    let out_list_tbl = run_aqd(&profile, &["credits", "pool", "list", "--format", "table"]);
    assert!(out_list_tbl.status.success());
    let tbl = stdout_str(&out_list_tbl);
    assert!(tbl.contains("acme-auto") && tbl.contains("custom"));

    // 10. `credits pool update` protects built-ins and supports `--clear-harness`
    let out_upd_builtin = run_aqd(
        &profile,
        &[
            "credits",
            "pool",
            "update",
            "--id",
            "openai-credits",
            "--name",
            "Blocked",
            "--json",
        ],
    );
    assert!(!out_upd_builtin.status.success());
    assert_eq!(parse_json(&out_upd_builtin)["error"]["code"], "INVALID_POOL");

    let out_upd = run_aqd(
        &profile,
        &[
            "credits",
            "pool",
            "update",
            "--id",
            "acme-auto",
            "--name",
            "Acme Renamed",
            "--clear-harness",
            "--json",
        ],
    );
    assert!(out_upd.status.success());
    let json_upd = parse_json(&out_upd);
    assert_eq!(json_upd["changed"], true);
    assert_eq!(json_upd["definition"]["label"], "Acme Renamed");
    assert!(json_upd["definition"].get("harness").is_none());

    // 11. `credits pool remove` protects built-ins, honors `--dry-run`, and deletes custom pool
    let out_rm_builtin = run_aqd(
        &profile,
        &["credits", "pool", "remove", "--id", "trae-cn-credits", "--json"],
    );
    assert!(!out_rm_builtin.status.success());
    assert_eq!(parse_json(&out_rm_builtin)["error"]["code"], "INVALID_POOL");

    let out_rm_dry = run_aqd(
        &profile,
        &[
            "credits",
            "pool",
            "remove",
            "--id",
            "acme-auto",
            "--dry-run",
            "--json",
        ],
    );
    assert!(out_rm_dry.status.success());
    assert_eq!(parse_json(&out_rm_dry)["dryRun"], true);

    let out_rm = run_aqd(
        &profile,
        &["credits", "pool", "remove", "--id", "acme-auto", "--json"],
    );
    assert!(out_rm.status.success());
    assert_eq!(parse_json(&out_rm)["changed"], true);

    let out_rm_again = run_aqd(
        &profile,
        &["credits", "pool", "remove", "--id", "acme-auto", "--json"],
    );
    assert!(!out_rm_again.status.success());
    assert_eq!(parse_json(&out_rm_again)["error"]["code"], "POOL_NOT_FOUND");
}

#[test]
fn display_set_short_alias_sets_clears_and_honors_dry_run_and_revision() {
    let dir = TempDir::new("short_alias");
    let now = Utc::now();
    {
        let storage = Storage::open(dir.path()).expect("open db");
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
                    remaining_percent: 80.0,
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

    // 1. Validation errors (neither/both flags, >20 chars)
    for bad_args in [
        &["display", "set-short-alias", "--item", "display:opendesign-local:main", "--json"][..],
        &[
            "display",
            "set-short-alias",
            "--item",
            "display:opendesign-local:main",
            "--short",
            "OD",
            "--clear",
            "--json",
        ][..],
    ] {
        let out = run_aqd(dir.path(), bad_args);
        assert!(!out.status.success());
        assert_eq!(parse_json(&out)["error"]["code"], "INVALID_ARGUMENT");
    }

    let out_too_long = run_aqd(
        dir.path(),
        &[
            "display",
            "set-short-alias",
            "--item",
            "display:opendesign-local:main",
            "--short",
            "123456789012345678901",
            "--json",
        ],
    );
    assert!(!out_too_long.status.success());
    assert_eq!(
        parse_json(&out_too_long)["error"]["code"],
        "DISPLAY_SHORT_ALIAS_INVALID"
    );

    // 2. --dry-run previews without persisting
    let out_dry = run_aqd(
        dir.path(),
        &[
            "display",
            "set-short-alias",
            "--item",
            "display:opendesign-local:main",
            "--short",
            "MyOD",
            "--dry-run",
            "--json",
        ],
    );
    assert!(out_dry.status.success());
    let json_dry = parse_json(&out_dry);
    assert_eq!(json_dry["ok"], true);
    assert_eq!(json_dry["operation"], "display.set-short-alias");
    assert_eq!(json_dry["changed"], true);
    assert_eq!(json_dry["dryRun"], true);
    assert_eq!(json_dry["shortAlias"], "MyOD");

    let q_before = parse_json(&run_aqd(
        dir.path(),
        &["quota", "query", "--provider", "opendesign", "--json"],
    ));
    assert_eq!(q_before["targets"][0]["shortLabel"], "OD");

    // 3. Persist short alias and verify compact shortLabel vs full alias
    let out_set = run_aqd(
        dir.path(),
        &[
            "display",
            "set-short-alias",
            "--item",
            "display:opendesign-local:main",
            "--short",
            "MyOD",
            "--json",
        ],
    );
    assert!(out_set.status.success());
    let json_set = parse_json(&out_set);
    assert_eq!(json_set["changed"], true);
    assert_eq!(json_set["shortAlias"], "MyOD");
    let rev = json_set["revision"].as_u64().unwrap();

    let q_after = parse_json(&run_aqd(
        dir.path(),
        &["quota", "query", "--provider", "opendesign", "--json"],
    ));
    assert_eq!(q_after["targets"][0]["shortLabel"], "MyOD");
    assert_eq!(q_after["targets"][0]["alias"], "OpenDesign");

    // 4. Stale --if-revision rejected
    let out_conflict = run_aqd(
        dir.path(),
        &[
            "display",
            "set-short-alias",
            "--item",
            "display:opendesign-local:main",
            "--clear",
            "--if-revision",
            &(rev - 1).to_string(),
            "--json",
        ],
    );
    assert!(!out_conflict.status.success());
    assert_eq!(
        parse_json(&out_conflict)["error"]["code"],
        "DISPLAY_REVISION_CONFLICT"
    );

    // 5. --clear restores default short label
    let out_clear = run_aqd(
        dir.path(),
        &[
            "display",
            "set-short-alias",
            "--item",
            "display:opendesign-local:main",
            "--clear",
            "--if-revision",
            &rev.to_string(),
            "--json",
        ],
    );
    assert!(out_clear.status.success());
    let json_clear = parse_json(&out_clear);
    assert_eq!(json_clear["changed"], true);
    assert!(json_clear["shortAlias"].is_null());

    let q_cleared = parse_json(&run_aqd(
        dir.path(),
        &["quota", "query", "--provider", "opendesign", "--json"],
    ));
    assert_eq!(q_cleared["targets"][0]["shortLabel"], "OD");
}

#[test]
fn claude_code_install_dry_run_forward_preserve_and_idempotency() {
    let dir = TempDir::new("claude_install");
    let profile = dir.path().join("profile");
    let home = dir.path().join("home");
    fs::create_dir_all(&home).unwrap();

    // 1. --dry-run creates zero files and zero DB
    let out_dry = run_aqd_with_home(
        &profile,
        &home,
        &["claude-code", "install", "--dry-run", "--json"],
    );
    assert!(out_dry.status.success());
    let json_dry = parse_json(&out_dry);
    assert_eq!(json_dry["ok"], true);
    assert_eq!(json_dry["operation"], "claude-code.install");
    assert_eq!(json_dry["dryRun"], true);
    assert_eq!(json_dry["changed"], true);
    assert_eq!(json_dry["accountId"], "claude-code-local");
    assert!(json_dry["command"]
        .as_str()
        .unwrap()
        .contains("--account claude-code-local --output"));
    assert!(!profile.exists());
    assert!(!home.join(".claude").exists());
    assert!(!home.join(".quotamochi").exists());

    // 2. Seed pre-existing ~/.claude/settings.json with unrelated keys + existing statusLine command
    let claude_dir = home.join(".claude");
    fs::create_dir_all(&claude_dir).unwrap();
    let settings_path = claude_dir.join("settings.json");
    fs::write(
        &settings_path,
        serde_json::to_string_pretty(&json!({
            "theme": "dark",
            "statusLine": {
                "type": "command",
                "command": "my-custom-statusline --compact"
            }
        }))
        .unwrap(),
    )
    .unwrap();

    // 3. Real install preserves existing keys, wraps pre-existing command with `--forward |`,
    //    writes statusline.cjs, and registers the claude-code File Harness account!
    let out_install = run_aqd_with_home(&profile, &home, &["claude-code", "install", "--json"]);
    assert!(out_install.status.success());
    let json_install = parse_json(&out_install);
    assert_eq!(json_install["ok"], true);
    assert_eq!(json_install["changed"], true);
    assert_eq!(json_install["dryRun"], false);
    assert_eq!(
        json_install["preservedForward"],
        "my-custom-statusline --compact"
    );
    let cmd = json_install["command"].as_str().unwrap();
    assert!(
        cmd.contains("--forward | my-custom-statusline --compact"),
        "expected preserved --forward pipe in command: {cmd}"
    );

    let script_path = home
        .join(".quotamochi")
        .join("claude-code")
        .join("statusline.cjs");
    assert!(script_path.is_file(), "statusline.cjs must be installed");

    let saved_settings: Value =
        serde_json::from_str(&fs::read_to_string(&settings_path).unwrap()).unwrap();
    assert_eq!(saved_settings["theme"], "dark");
    assert_eq!(saved_settings["statusLine"]["type"], "command");
    assert_eq!(saved_settings["statusLine"]["command"], cmd);

    // Account registered in Storage
    let out_accounts = run_aqd(&profile, &["account", "list", "--json"]);
    assert!(out_accounts.status.success());
    let accounts_json = parse_json(&out_accounts);
    assert_eq!(accounts_json["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(accounts_json["accounts"][0]["id"], "claude-code-local");
    assert_eq!(accounts_json["accounts"][0]["provider"], "claude-code");

    // 4. Re-running install is 100% idempotent (changed: false, no nested --forward pipes!)
    let out_again = run_aqd_with_home(&profile, &home, &["claude-code", "install", "--json"]);
    assert!(out_again.status.success());
    let json_again = parse_json(&out_again);
    assert_eq!(json_again["changed"], false);
    assert_eq!(json_again["command"], cmd);
    assert_eq!(
        json_again["preservedForward"],
        "my-custom-statusline --compact"
    );

    // 5. Corrupt settings.json fails safely without overwriting
    let dir2 = TempDir::new("claude_corrupt");
    let home2 = dir2.path().join("home");
    let claude2 = home2.join(".claude");
    fs::create_dir_all(&claude2).unwrap();
    fs::write(claude2.join("settings.json"), "{not valid json").unwrap();
    let out_corrupt = run_aqd_with_home(
        &dir2.path().join("profile"),
        &home2,
        &["claude-code", "install", "--json"],
    );
    assert!(!out_corrupt.status.success());
    assert_eq!(
        parse_json(&out_corrupt)["error"]["code"],
        "STORAGE_UNAVAILABLE"
    );
    assert_eq!(
        fs::read_to_string(claude2.join("settings.json")).unwrap(),
        "{not valid json"
    );
}
