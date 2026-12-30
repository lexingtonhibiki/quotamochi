use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use chrono::{TimeDelta, Utc};
use quota_adapters::{
    antigravity, codex, credentials, deepseek, fetch_account, harness, opencode_go, probe_account,
    scheduler::Scheduler, RESPONSE_LIMIT,
};
use quota_core::{
    config::{AccountConfig, CredentialRef, HarnessConfig},
    state_machine::{apply_outcome, FetchOutcome},
    Account, Limit, QuotaSnapshot, Reset, Source, Status, Unit,
};
use quota_storage::{AccountEdit, Storage};
use serde_json::json;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::timeout,
};

fn config(id: &str, provider: &str) -> AccountConfig {
    AccountConfig {
        account: Account {
            id: id.into(),
            provider: provider.into(),
            alias: id.into(),
            name: id.into(),
        },
        enabled: true,
        credential: CredentialRef::None,
        harness: None,
        base_url: None,
        cli_path: None,
        poll_seconds: 0,
        ttl_seconds: 900,
    }
}

fn test_env() -> &'static str {
    if cfg!(windows) {
        "SystemRoot"
    } else {
        "PATH"
    }
}

fn observation(config: &AccountConfig) -> QuotaSnapshot {
    let mut sample = quota_core::Batch::demo_at(Utc::now()).accounts.remove(0);
    sample.account = config.account.clone();
    sample
}

fn success(outcome: FetchOutcome) -> QuotaSnapshot {
    match outcome {
        FetchOutcome::Success(snapshot) => {
            snapshot.validate().unwrap();
            snapshot
        }
        other => panic!("expected a successful observation, got {other:?}"),
    }
}

fn assert_adapter_error(outcome: FetchOutcome, expected: &str) {
    assert!(
        matches!(outcome, FetchOutcome::AdapterError { code, preserve_history: true, .. }
        if code == expected)
    );
}

struct HttpReply {
    status: u16,
    body: Vec<u8>,
    retry_after: Option<String>,
    chunked: bool,
}

impl HttpReply {
    fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            body: body.into(),
            retry_after: None,
            chunked: false,
        }
    }

    fn throttled(after: impl Into<String>) -> Self {
        Self {
            retry_after: Some(after.into()),
            ..Self::new(429, "")
        }
    }
}

async fn request(socket: &mut TcpStream) -> String {
    let mut bytes = Vec::new();
    let mut buffer = [0; 1024];
    while !bytes.ends_with(b"\r\n\r\n") {
        let read = socket.read(&mut buffer).await.unwrap();
        assert!(read > 0 && bytes.len() < 8192, "expected HTTP headers");
        bytes.extend_from_slice(&buffer[..read]);
    }
    String::from_utf8(bytes).unwrap()
}

async fn send(socket: &mut TcpStream, reply: HttpReply) {
    let mut headers = format!("HTTP/1.1 {} Fixture\r\nConnection: close\r\n", reply.status);
    if let Some(after) = reply.retry_after {
        headers.push_str(&format!("Retry-After: {after}\r\n"));
    }
    if reply.chunked {
        headers.push_str("Transfer-Encoding: chunked\r\n\r\n");
        socket.write_all(headers.as_bytes()).await.unwrap();
        for chunk in reply.body.chunks(8192) {
            let size = format!("{:x}\r\n", chunk.len());
            if socket.write_all(size.as_bytes()).await.is_err()
                || socket.write_all(chunk).await.is_err()
                || socket.write_all(b"\r\n").await.is_err()
            {
                return;
            }
        }
        let _ = socket.write_all(b"0\r\n\r\n").await;
    } else {
        headers.push_str(&format!("Content-Length: {}\r\n\r\n", reply.body.len()));
        socket.write_all(headers.as_bytes()).await.unwrap();
        let _ = socket.write_all(&reply.body).await;
    }
}

async fn serve(
    path: &'static str,
    auth: Option<String>,
    replies: Vec<HttpReply>,
) -> (String, JoinHandle<()>) {
    serve_sequence(
        auth,
        replies.into_iter().map(|reply| (path, reply)).collect(),
    )
    .await
}

async fn serve_sequence(
    auth: Option<String>,
    replies: Vec<(&'static str, HttpReply)>,
) -> (String, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move {
        for (path, reply) in replies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let req = request(&mut socket).await;
            assert_eq!(
                req.lines().next(),
                Some(format!("GET {path} HTTP/1.1").as_str())
            );
            let observed = req.lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("authorization")
                    .then(|| value.trim())
            });
            assert!(
                observed == auth.as_deref(),
                "unexpected authorization header"
            );
            send(&mut socket, reply).await;
        }
    });
    (url, handle)
}

async fn finalize(server: JoinHandle<()>) {
    timeout(Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
}

fn set_http(config: &mut AccountConfig, url: String) {
    config.base_url = Some(url);
    config.credential = CredentialRef::Environment {
        var_name: test_env().into(),
    };
}

const OPENCODE_RESPONSE: &str = r#"{
    "usage": {
        "rolling": {"percent":0,"resetsAt":"2026-12-01T15:00:00Z"},
        "weekly": {"percent":100,"resetsAt":"2026-12-05T15:00:00Z"},
        "monthly": {"percent":19}
    }
}"#;

#[tokio::test]
async fn opencode_maps_windows_auth_entitlement_retry_and_malformed_json() {
    let date = httpdate::fmt_http_date(std::time::SystemTime::now() + Duration::from_secs(120));
    let (url, server) = serve(
        "/inference/go/v1/usage",
        Some(format!("Bearer {}", env::var(test_env()).unwrap())),
        vec![
            HttpReply::new(200, OPENCODE_RESPONSE),
            HttpReply::new(401, r#"{"error":"private upstream message"}"#),
            HttpReply::new(403, ""),
            HttpReply::throttled("91"),
            HttpReply::throttled(date.clone()),
            HttpReply::new(200, "{invalid"),
            HttpReply {
                chunked: true,
                ..HttpReply::new(200, vec![b'x'; RESPONSE_LIMIT + 1])
            },
        ],
    )
    .await;
    let mut config = config("oc-test", "opencode-go");
    set_http(&mut config, format!("{url}/"));
    let previous = success(opencode_go::fetch(&config).await);
    assert_eq!(
        previous
            .meters
            .iter()
            .map(|meter| meter.id.as_str())
            .collect::<Vec<_>>(),
        ["5h", "1w", "1m"]
    );
    assert!(matches!(previous.meters[0].reset, Reset::Unknown));
    assert!(matches!(previous.meters[1].reset, Reset::At { .. }));
    assert!(matches!(previous.meters[2].reset, Reset::Unknown));
    assert!(matches!(
        previous.meters[1].limit,
        Limit::Ratio {
            remaining_percent: 0.0
        }
    ));
    assert!(
        matches!(opencode_go::fetch(&config).await, FetchOutcome::AuthExpired { code, .. } if code == "auth_required")
    );
    assert_adapter_error(opencode_go::fetch(&config).await, "entitlement_required");
    assert!(
        matches!(opencode_go::fetch(&config).await, FetchOutcome::RateLimited { attempted_at, retry_at, .. }
        if retry_at - attempted_at >= TimeDelta::seconds(91))
    );
    assert!(
        matches!(opencode_go::fetch(&config).await, FetchOutcome::RateLimited { retry_at, .. }
        if retry_at == chrono::DateTime::<Utc>::from(httpdate::parse_http_date(&date).unwrap()))
    );
    let malformed = opencode_go::fetch(&config).await;
    let state = apply_outcome(Some(&previous), &config.account, Source::Live, malformed).unwrap();
    assert_eq!(state.status, Status::AdapterError);
    assert_eq!(state.problem.as_deref(), Some("invalid_response"));
    assert_eq!(state.observed_at, previous.observed_at);
    assert_eq!(state.meters.len(), 3);
    assert_adapter_error(opencode_go::fetch(&config).await, "response_too_large");
    finalize(server).await;
}

const OPENCODE_GO_PLUS_RESPONSE: &str = r#"{
    "plan": "go_plus",
    "usage": {
        "rolling": {"percent":12.5,"resetsAt":"2026-12-01T15:00:00Z"},
        "weekly": {"percent":45,"resetsAt":"2026-12-05T15:00:00Z"},
        "monthly": {"percent":100}
    }
}"#;

#[tokio::test]
async fn opencode_go_and_go_plus_share_the_documented_usage_shape() {
    let (url, server) = serve(
        "/inference/go/v1/usage",
        Some(format!("Bearer {}", env::var(test_env()).unwrap())),
        vec![
            HttpReply::new(200, OPENCODE_RESPONSE),
            HttpReply::new(200, OPENCODE_GO_PLUS_RESPONSE),
        ],
    )
    .await;
    let mut config = config("oc-plans", "opencode-go");
    set_http(&mut config, url);
    let go = success(opencode_go::fetch(&config).await);
    let plus = success(opencode_go::fetch(&config).await);
    for sample in [&go, &plus] {
        assert_eq!(
            sample
                .meters
                .iter()
                .map(|meter| meter.id.as_str())
                .collect::<Vec<_>>(),
            ["5h", "1w", "1m"]
        );
    }
    assert!(matches!(
        go.meters[2].limit,
        Limit::Ratio {
            remaining_percent: 81.0
        }
    ));
    assert!(matches!(
        plus.meters[0].limit,
        Limit::Ratio {
            remaining_percent: 87.5
        }
    ));
    assert!(
        matches!(plus.meters[2].limit, Limit::Ratio { remaining_percent } if remaining_percent == 0.0)
    );
    assert!(matches!(plus.meters[2].reset, Reset::Unknown));
    finalize(server).await;
}

const DEEPSEEK_RESPONSE: &str = r#"{
    "is_available":false,
    "balance_infos":[
        {"currency":"USD","total_balance":"0.100000001","granted_balance":"0.1","topped_up_balance":"0.000000001"},
        {"currency":"CNY","total_balance":"24.60","granted_balance":"4.00","topped_up_balance":"20.60"}
    ]
}"#;

#[tokio::test]
async fn deepseek_preserves_exact_balances_and_maps_statuses() {
    let (url, server) = serve(
        "/user/balance",
        Some(format!("Bearer {}", env::var(test_env()).unwrap())),
        vec![
            HttpReply::new(200, DEEPSEEK_RESPONSE),
            HttpReply::new(401, ""),
            HttpReply::new(402, ""),
            HttpReply::new(403, ""),
            HttpReply::throttled("45"),
            HttpReply::new(500, ""),
            HttpReply::new(200, DEEPSEEK_RESPONSE.replace("20.60", "-20.60")),
        ],
    )
    .await;
    let mut config = config("ds-test", "deepseek");
    set_http(&mut config, url);
    let sample = success(deepseek::fetch(&config).await);
    for (meter, id, expected, currency) in [
        (&sample.meters[0], "balance-usd", "0.100000001", "USD"),
        (&sample.meters[1], "balance-cny", "24.60", "CNY"),
    ] {
        assert_eq!(meter.id, id);
        assert!(matches!(meter.reset, Reset::None));
        assert!(matches!(&meter.limit, Limit::Balance { remaining, .. } if remaining == expected));
        assert_eq!(
            serde_json::to_value(&meter.limit).unwrap()["unit"],
            currency
        );
    }
    assert!(matches!(
        deepseek::fetch(&config).await,
        FetchOutcome::AuthExpired { .. }
    ));
    assert_adapter_error(deepseek::fetch(&config).await, "balance_required");
    assert_adapter_error(deepseek::fetch(&config).await, "forbidden");
    assert!(matches!(
        deepseek::fetch(&config).await,
        FetchOutcome::RateLimited { .. }
    ));
    assert!(
        matches!(deepseek::fetch(&config).await, FetchOutcome::TransientError { code, .. } if code == "http_error")
    );
    assert_adapter_error(deepseek::fetch(&config).await, "invalid_response");
    finalize(server).await;
}

#[tokio::test]
async fn deepseek_tests_a_pasted_key_before_it_is_saved() {
    let (url, server) = serve(
        "/user/balance",
        Some("Bearer sk-fixture-without-a-saved-credential".into()),
        vec![HttpReply::new(200, DEEPSEEK_RESPONSE)],
    )
    .await;
    let mut config = config("ds-in-memory", "deepseek");
    config.base_url = Some(url);
    assert!(matches!(
        deepseek::fetch(&config).await,
        FetchOutcome::AuthExpired { code, .. } if code == "credential_missing"
    ));
    let key = credentials::SecretString::new("  sk-fixture-without-a-saved-credential\r\n".into());
    let observed = success(probe_account(&config, &[], Some(&key)).await);
    assert_eq!(observed.status, Status::Healthy);
    assert_eq!(observed.meters.len(), 2);
    assert_eq!(config.credential, CredentialRef::None);
    finalize(server).await;
}

#[tokio::test]
async fn command_code_reads_scoped_subscription_and_pay_as_you_go_credits() {
    let reset_millis = 1796151600000_i64;
    let subscribed = json!({
        "windowLimits": {
            "fiveHour": {"used":5, "cap":20, "resetAt":reset_millis},
            "weekly": {"used":55, "cap":50, "resetAt":null}
        },
        "credits": {"monthlyCredits":12.5, "purchasedCredits":0, "freeCredits":0.25}
    });
    let pay_as_you_go = json!({
        "windowLimits": {"fiveHour":{"used":0, "cap":0, "resetAt":null}},
        "credits": {"purchasedCredits":1.125}
    });
    let (url, server) = serve_sequence(
        Some(format!("Bearer {}", env::var(test_env()).unwrap())),
        vec![
            (
                "/alpha/whoami?limits=1",
                HttpReply::new(200, r#"{"org":{"id":"fixture+team"}}"#),
            ),
            (
                "/alpha/billing/credits?orgId=fixture%2Bteam",
                HttpReply::new(200, subscribed.to_string()),
            ),
            (
                "/alpha/whoami?limits=1",
                HttpReply::new(200, r#"{"org":null}"#),
            ),
            (
                "/alpha/billing/credits",
                HttpReply::new(200, pay_as_you_go.to_string()),
            ),
            ("/alpha/whoami?limits=1", HttpReply::new(401, "")),
        ],
    )
    .await;
    let mut config = config("cc-test", "command-code");
    set_http(&mut config, url);
    let secret = credentials::read_environment(test_env()).unwrap();
    let observed = success(probe_account(&config, &[], Some(&secret)).await);
    assert_eq!(
        observed
            .meters
            .iter()
            .map(|meter| meter.id.as_str())
            .collect::<Vec<_>>(),
        [
            "5h",
            "1w",
            "included-credits",
            "purchased-credits",
            "free-credits"
        ]
    );
    assert!(matches!(
        observed.meters[0].limit,
        Limit::Ratio {
            remaining_percent: 75.0
        }
    ));
    assert!(matches!(
        observed.meters[0].reset,
        Reset::At { at } if at.timestamp_millis() == reset_millis
    ));
    assert!(matches!(
        observed.meters[1].limit,
        Limit::Ratio {
            remaining_percent: 0.0
        }
    ));
    assert!(matches!(observed.meters[1].reset, Reset::Unknown));

    let profile = tempfile::tempdir().unwrap();
    let mut storage = Storage::open(profile.path()).unwrap();
    let catalog = quota_adapters::display::catalog(
        std::slice::from_ref(&observed),
        &Default::default(),
    );
    let edit = AccountEdit {
        previous: None,
        candidate: &config,
        observation: Some(&observed),
        catalog: &catalog,
        display_edits: &[],
        reset_history: true,
    };
    let (_, saved) = storage.edit_account_and_display(None, edit, false).unwrap();
    assert!(saved);
    drop(storage);
    let storage = Storage::open(profile.path()).unwrap();
    assert_eq!(storage.account_configs().unwrap()[0].account.id, "cc-test");
    let saved = storage.snapshot("cc-test").unwrap().unwrap();
    assert_eq!(serde_json::to_value(saved).unwrap(), serde_json::to_value(observed).unwrap());

    let observed = success(fetch_account(&config, &[], None).await);
    assert_eq!(observed.meters.len(), 1);
    assert_eq!(observed.meters[0].id, "purchased-credits");
    assert!(matches!(
        &observed.meters[0].limit,
        Limit::Balance { unit: Unit::Credit, remaining } if remaining == "1.125"
    ));
    assert!(matches!(observed.meters[0].reset, Reset::None));
    assert!(matches!(
        fetch_account(&config, &[], None).await,
        FetchOutcome::AuthExpired { code, .. } if code == "auth_required"
    ));
    finalize(server).await;
}

fn fixture_process(dir: &Path) -> PathBuf {
    let output = dir.join(if cfg!(windows) {
        "fixture.exe"
    } else {
        "fixture"
    });
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/fake_process.rs");
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let mut compile = Command::new(rustc);
    if cfg!(all(windows, target_env = "msvc")) {
        compile.args(["-C", "target-feature=+crt-static"]);
    }
    assert!(compile
        .arg(source)
        .arg("-o")
        .arg(&output)
        .status()
        .unwrap()
        .success());
    output
}

fn antigravity_usage_process(dir: &Path) -> PathBuf {
    let output = dir.join(if cfg!(windows) {
        "agy-usage-fixture.exe"
    } else {
        "agy-usage-fixture"
    });
    let source_file = dir.join("agy_usage_fixture.rs");
    fs::write(
        &source_file,
        r##"fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    assert_eq!(args.as_slice(), ["usage", "--json"]);
    assert!(std::env::var_os("PATH").is_none());
    assert!(std::env::var_os("OPENAI_API_KEY").is_none());
    if std::env::current_exe().unwrap().with_extension("signed-out").exists() {
        eprintln!("Not logged in");
        std::process::exit(1);
    }
    print!(r#"{{"status":"SUCCESS","num_turns":0,"usage":{{"total_tokens":0}},
    "command":{{"name":"usage","data":{{"groups":[
        {{"buckets":[{{"id":"gemini-5h","window":"5h","remaining_fraction":0.75,
            "reset_time":"2026-12-02T02:30:00Z"}}]}},
        {{"buckets":[{{"id":"gemini-weekly","window":"weekly","remaining_fraction":0.5,
            "reset_time":"2026-12-06T10:00:00Z"}}]}},
        {{"buckets":[{{"id":"3p-5h","window":"5h","remaining_fraction":0.25,
            "reset_time":"2026-12-02T02:30:00Z"}}]}},
        {{"buckets":[{{"id":"3p-weekly","window":"weekly","remaining_fraction":0.125,
            "reset_time":"2026-12-06T10:00:00Z"}}]}}
    ]}}}}}}"#);
}"##,
    )
    .unwrap();
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let mut compile = Command::new(rustc);
    if cfg!(all(windows, target_env = "msvc")) {
        compile.args(["-C", "target-feature=+crt-static"]);
    }
    assert!(compile
        .arg(&source_file)
        .arg("-o")
        .arg(&output)
        .status()
        .unwrap()
        .success());
    output
}

#[tokio::test]
async fn antigravity_uses_structured_read_only_usage_command() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = config(antigravity::LOCAL_ACCOUNT_ID, antigravity::PROVIDER);
    config.cli_path = Some(antigravity_usage_process(dir.path()));
    let sample = success(antigravity::fetch(&config).await);
    assert_eq!(
        sample
            .meters
            .iter()
            .map(|meter| meter.id.as_str())
            .collect::<Vec<_>>(),
        ["gemini-5h", "gemini-weekly", "3p-5h", "3p-weekly"]
    );
    assert!(matches!(
        sample.meters[0].limit,
        Limit::Ratio {
            remaining_percent: 75.0
        }
    ));
    assert!(sample
        .meters
        .iter()
        .all(|meter| matches!(meter.reset, Reset::At { .. })));
}

#[tokio::test]
async fn agy_reconnects_after_external_login_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    let exe = antigravity_usage_process(dir.path());
    let marker = exe.with_extension("signed-out");
    let mut cfg = quota_adapters::local::antigravity_account();
    cfg.cli_path = Some(exe);
    let id = antigravity::LOCAL_ACCOUNT_ID;
    let make = || Scheduler::new(Storage::open(dir.path()).unwrap(), vec![cfg.clone()], None, |_| {}).unwrap();
    let scheduler = make();
    fs::write(&marker, "").unwrap();
    assert_eq!(scheduler.refresh_now(id, false).await.unwrap().unwrap().status, Status::AuthExpired);
    fs::remove_file(&marker).unwrap();
    assert_eq!(scheduler.refresh_now(id, false).await.unwrap().unwrap().status, Status::Healthy);
    fs::write(&marker, "").unwrap();
    assert_eq!(scheduler.refresh_now(id, false).await.unwrap().unwrap().status, Status::AuthExpired);
    drop(scheduler);
    fs::remove_file(marker).unwrap();
    let restored = make();
    let runner = restored.start();
    timeout(Duration::from_secs(8), async {
        let db = Storage::open(dir.path()).unwrap();
        while db.snapshot(id).unwrap().unwrap().status != Status::Healthy {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }).await.unwrap();
    runner.abort();
}

fn with_profile(id: &str, path: &Path, payload: &str) -> AccountConfig {
    fs::create_dir(path).unwrap();
    fs::write(path.join("fixture.json"), payload).unwrap();
    let mut config = config(id, "codex");
    config.credential = CredentialRef::ProfilePath { path: path.into() };
    config
}

#[tokio::test]
async fn codex_stdio_keeps_profiles_isolated_and_prefers_bucket_map() {
    let dir = tempfile::tempdir().unwrap();
    let binary = fixture_process(dir.path());
    let first_dir = dir.path().join("first");
    let first = with_profile(
        "cx-first",
        &first_dir,
        &json!({
            "accountId": "raw-upstream-user@example.test",
            "rateLimits": {"primary":{"usedPercent":99,"windowDurationMins":300}},
            "rateLimitsByLimitId": {
                "codex": {
                    "primary":{"usedPercent":20,"windowDurationMins":300,"resetsAt":1796144400_i64},
                    "secondary":{"usedPercent":61,"windowDurationMins":10080},
                    "credits":{"hasCredits":true,"unlimited":false,"balance":"12.340"}
                },
                "codex-mini": {"secondary":{"usedPercent":42,"windowDurationMins":300}},
                "gpt-5.1": {"primary":{"usedPercent":10,"windowDurationMins":300}}
            },
        })
        .to_string(),
    );
    let second_dir = dir.path().join("second");
    let second = with_profile("cx-second", &second_dir, &json!({
        "rateLimits": {"limitId":"codex","primary":{"usedPercent":37,"windowDurationMins":10080},"credits":{"balance":""}},
        "rateLimitsByLimitId": null,
    }).to_string());
    let accounts = [first.clone(), second.clone()];
    let (one, two) = tokio::join!(
        codex::fetch(&first, &accounts, Some(&binary)),
        codex::fetch(&second, &accounts, Some(&binary))
    );
    let (one, two) = (success(one), success(two));
    assert_eq!(one.account.id, "cx-first");
    assert_eq!(
        one.meters[..4]
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        ["5h", "1w", "credits", "codex-mini-5h"]
    );
    assert_eq!(one.meters.len(), 5);
    assert!(one.meters[4].id.starts_with("bucket-") && one.meters[4].id.ends_with("-5h"));
    assert!(matches!(
        one.meters[0].limit,
        Limit::Ratio {
            remaining_percent: 80.0
        }
    ));
    assert!(matches!(one.meters[0].reset, Reset::At { at } if at.timestamp() == 1796144400));
    assert!(matches!(one.meters[1].reset, Reset::Unknown));
    assert!(
        matches!(&one.meters[2].limit, Limit::Balance { unit: Unit::Credit, remaining } if remaining == "12.340")
    );
    assert_eq!(two.account.id, "cx-second");
    assert_eq!(two.meters.len(), 1);
    assert_eq!(two.meters[0].id, "1w");
    assert!(matches!(
        two.meters[0].limit,
        Limit::Ratio {
            remaining_percent: 63.0
        }
    ));
    assert!(!serde_json::to_string(&one)
        .unwrap()
        .contains("raw-upstream-user"));

    let mut duplicate = second.clone();
    duplicate.credential = CredentialRef::ProfilePath {
        path: second_dir.join("..").join("first"),
    };
    assert_eq!(
        credentials::validate_profile_path(&first, &[first.clone(), duplicate.clone()]),
        Err("duplicate_profile")
    );
    assert_adapter_error(
        codex::fetch(&duplicate, &[first, duplicate.clone()], Some(&binary)).await,
        "duplicate_profile",
    );

    fs::write(second_dir.join("fixture.json"), "auth").unwrap();
    assert!(matches!(
        codex::fetch(&second, &accounts, Some(&binary)).await,
        FetchOutcome::AuthExpired { .. }
    ));
    if let Some(default) = env::home_dir()
        .map(|home| home.join(".codex"))
        .filter(|path| path.is_dir())
    {
        let mut config = config("cx-default", "codex");
        config.credential = CredentialRef::ProfilePath { path: default };
        assert_eq!(
            credentials::validate_profile_path(&config, &[]),
            Err("invalid_profile")
        );
    }
}

#[tokio::test]
async fn harness_transports_enforce_contract_caps_and_deadlines() {
    let dir = tempfile::tempdir().unwrap();
    let binary = fixture_process(dir.path());
    let config = config("harness-test", "opendesign");
    let sample = observation(&config);
    let bytes = serde_json::to_vec(&sample).unwrap();
    let file = dir.path().join("sample.json");
    fs::write(&file, &bytes).unwrap();
    let harness_file = HarnessConfig::File { path: file.clone() };
    let cli = |args: Vec<String>| HarnessConfig::Cli {
        executable: binary.clone(),
        args,
    };
    let file_arg = file.to_str().unwrap().to_owned();
    let cli_file = cli(vec!["file".into(), file_arg]);

    for transport in [&harness_file, &cli_file] {
        let sample = success(harness::fetch(&config, transport).await);
        assert!(matches!(sample.source, Source::Harness));
    }

    let (url, server) = serve(
        "/quota",
        Some(env::var(test_env()).unwrap()),
        vec![
            HttpReply::new(200, bytes),
            HttpReply::new(200, "{}"),
            HttpReply::new(200, vec![b'x'; RESPONSE_LIMIT + 1]),
        ],
    )
    .await;
    let http = HarnessConfig::Http {
        url: format!("{url}/quota"),
        auth_header_env: Some(test_env().into()),
    };
    assert!(matches!(
        success(harness::fetch(&config, &http).await).source,
        Source::Harness
    ));
    assert_adapter_error(harness::fetch(&config, &http).await, "invalid_response");
    assert_adapter_error(harness::fetch(&config, &http).await, "response_too_large");
    finalize(server).await;

    let mut bad = sample.clone();
    bad.revision = 0;
    let replacement = dir.path().join("next.json");
    fs::write(&replacement, serde_json::to_vec(&bad).unwrap()).unwrap();
    fs::rename(&replacement, &file).unwrap();
    for transport in [&harness_file, &cli_file] {
        let outcome = harness::fetch(&config, transport).await;
        let result =
            apply_outcome(Some(&sample), &config.account, Source::Harness, outcome).unwrap();
        assert_eq!(result.problem.as_deref(), Some("invalid_response"));
        assert_eq!(result.observed_at, sample.observed_at);
    }
    let mut wrong_account = sample;
    wrong_account.account.id = "different-account".into();
    fs::write(&file, serde_json::to_vec(&wrong_account).unwrap()).unwrap();
    assert_adapter_error(
        harness::fetch(&config, &harness_file).await,
        "invalid_response",
    );
    fs::write(&file, vec![b'x'; RESPONSE_LIMIT + 1]).unwrap();
    assert_adapter_error(
        harness::fetch(&config, &harness_file).await,
        "response_too_large",
    );
    assert_adapter_error(
        harness::fetch(&config, &cli(vec!["oversize".into()])).await,
        "response_too_large",
    );
    let invalid = HarnessConfig::Http {
        url: "http://example.test/quota".into(),
        auth_header_env: None,
    };
    assert_adapter_error(harness::fetch(&config, &invalid).await, "invalid_url");

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let http = HarnessConfig::Http {
        url: format!("http://{}/quota", listener.local_addr().unwrap()),
        auth_header_env: None,
    };
    let stalled = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let _ = request(&mut socket).await;
        tokio::time::sleep(Duration::from_secs(30)).await;
    });
    let cli = cli(vec!["sleep".into()]);
    let (cli, http) = tokio::join!(
        harness::fetch(&config, &cli),
        harness::fetch(&config, &http)
    );
    for outcome in [cli, http] {
        assert!(matches!(outcome, FetchOutcome::TransientError { code, .. } if code == "timeout"));
    }
    stalled.abort();
}

#[tokio::test]
async fn scheduler_isolates_rate_auth_crashes_and_ttl() {
    let profile = tempfile::tempdir().unwrap();
    let mut rate = config("limited", "opencode-go");
    let mut auth = config("unauthorized", "opencode-go");
    let mut healthy = config("healthy", "deepseek");
    let mut expired = config("old-cache", "deepseek");
    expired.enabled = false;
    expired.ttl_seconds = 30;
    let mut crash = config("crash", "codex");
    crash.harness = Some(HarnessConfig::Cli {
        executable: fixture_process(profile.path()),
        args: vec!["crash".into()],
    });

    let http_shape = "/inference/go/v1/usage";
    let key = || Some(format!("Bearer {}", env::var(test_env()).unwrap()));
    let (rate_url, rate_server) = serve(
        http_shape,
        key(),
        vec![HttpReply::throttled("120"), HttpReply::throttled("1")],
    )
    .await;
    let (auth_url, auth_server) = serve(
        http_shape,
        key(),
        vec![
            HttpReply::new(401, ""),
            HttpReply::new(200, OPENCODE_RESPONSE),
        ],
    )
    .await;
    let (healthy_url, healthy_server) = serve(
        "/user/balance",
        key(),
        vec![HttpReply::new(200, DEEPSEEK_RESPONSE)],
    )
    .await;
    set_http(&mut rate, rate_url);
    set_http(&mut auth, auth_url);
    set_http(&mut healthy, healthy_url);

    let storage = Storage::open(profile.path()).unwrap();
    let previous = observation(&auth);
    storage.save_snapshot(&previous).unwrap();
    let mut old = observation(&expired);
    old.observed_at = Some(Utc::now() - TimeDelta::minutes(2));
    storage.save_snapshot(&old).unwrap();
    let (update, mut updates) = tokio::sync::mpsc::unbounded_channel();
    let scheduler = Scheduler::new(
        storage,
        vec![rate, auth, healthy, crash, expired],
        None,
        move |snapshot| {
            let _ = update.send((snapshot.account.id.clone(), snapshot.status));
        },
    )
    .unwrap();
    let (limited, auth, healthy, crash) = tokio::join!(
        scheduler.refresh_now("limited", false),
        scheduler.refresh_now("unauthorized", false),
        scheduler.refresh_now("healthy", false),
        scheduler.refresh_now("crash", false),
    );
    let limited = limited.unwrap().unwrap();
    assert_eq!(limited.status, Status::RateLimited);
    assert!(limited.retry_at.unwrap() - limited.attempted_at.unwrap() >= TimeDelta::seconds(120));
    let auth = auth.unwrap().unwrap();
    assert_eq!(auth.status, Status::AuthExpired);
    assert_eq!(auth.observed_at, previous.observed_at);
    assert_eq!(healthy.unwrap().unwrap().status, Status::Healthy);
    assert_eq!(
        crash.unwrap().unwrap().problem.as_deref(),
        Some("process_failed")
    );
    assert!(scheduler
        .refresh_now("limited", false)
        .await
        .unwrap()
        .is_none());
    let second_limit = scheduler
        .refresh_now("limited", true)
        .await
        .unwrap()
        .unwrap();
    assert!(
        second_limit.retry_at.unwrap() - second_limit.attempted_at.unwrap()
            >= TimeDelta::seconds(60)
    );
    assert!(scheduler
        .refresh_now("unauthorized", true)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        scheduler
            .refresh_now("old-cache", false)
            .await
            .unwrap()
            .map(|s| s.status),
        None
    );

    let runner = scheduler.start();
    timeout(Duration::from_secs(5), async {
        while updates.recv().await.unwrap() != ("old-cache".into(), Status::StaleCache) {}
    })
    .await
    .unwrap();
    assert!(scheduler
        .refresh_now("unauthorized", false)
        .await
        .unwrap()
        .is_none());
    scheduler
        .bump_credential_version("unauthorized")
        .await
        .unwrap();
    timeout(Duration::from_secs(5), async {
        while updates.recv().await.unwrap() != ("unauthorized".into(), Status::Healthy) {}
    })
    .await
    .unwrap();
    runner.abort();
    let _ = runner.await;
    drop(scheduler);
    finalize(rate_server).await;
    finalize(auth_server).await;
    finalize(healthy_server).await;

    let storage = Storage::open(profile.path()).unwrap();
    let stale = storage.snapshot("old-cache").unwrap().unwrap();
    assert_eq!(stale.status, Status::StaleCache);
    assert_eq!(stale.observed_at, old.observed_at);
    assert_eq!(stale.revision, old.revision + 1);
    assert_eq!(
        storage.snapshot("unauthorized").unwrap().unwrap().status,
        Status::Healthy
    );
    let events = storage.audit_events().unwrap();
    assert!(events
        .iter()
        .any(|event| event.account_id == "limited" && event.code == "http_429"));
    assert!(events
        .iter()
        .any(|event| event.account_id == "unauthorized" && event.code == "auth_required"));
    assert!(events
        .iter()
        .any(|event| event.account_id == "old-cache" && event.code == "cache_stale"));
}

#[tokio::test]
async fn scheduler_caps_concurrency_and_disallows_duplicate_requests() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/quota", listener.local_addr().unwrap());
    let profile = tempfile::tempdir().unwrap();
    let ids = ["a", "b", "c", "d"];
    let configs = ids
        .iter()
        .map(|id| {
            let mut config = config(id, "opendesign");
            config.harness = Some(HarnessConfig::Http {
                url: format!("{url}/{id}"),
                auth_header_env: None,
            });
            config
        })
        .collect();
    let scheduler = Scheduler::new(
        Storage::open(profile.path()).unwrap(),
        configs,
        None,
        |_| {},
    )
    .unwrap();
    let mut jobs = tokio::task::JoinSet::new();
    for id in ids {
        let scheduler = scheduler.clone();
        jobs.spawn(async move { scheduler.refresh_now(id, false).await.unwrap().unwrap() });
    }

    let mut waiting = Vec::new();
    for _ in 0..3 {
        let (mut socket, _) = timeout(Duration::from_secs(3), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let req = request(&mut socket).await;
        let path = req.split_whitespace().nth(1).unwrap();
        let id = path.strip_prefix("/quota/").unwrap().to_owned();
        assert!(scheduler.refresh_now(&id, true).await.unwrap().is_none());
        waiting.push((socket, id));
    }
    assert!(timeout(Duration::from_millis(150), listener.accept())
        .await
        .is_err());
    let (mut socket, id) = waiting.pop().unwrap();
    send(
        &mut socket,
        HttpReply::new(
            200,
            serde_json::to_vec(&observation(&config(&id, "opendesign"))).unwrap(),
        ),
    )
    .await;
    let (mut fourth, _) = timeout(Duration::from_secs(3), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let req = request(&mut fourth).await;
    let id = req
        .split_whitespace()
        .nth(1)
        .unwrap()
        .strip_prefix("/quota/")
        .unwrap();
    waiting.push((fourth, id.to_owned()));
    for (mut socket, id) in waiting {
        send(
            &mut socket,
            HttpReply::new(
                200,
                serde_json::to_vec(&observation(&config(&id, "opendesign"))).unwrap(),
            ),
        )
        .await;
    }
    while let Some(job) = jobs.join_next().await {
        assert_eq!(job.unwrap().status, Status::Healthy);
    }
}

#[tokio::test]
async fn scheduler_wakes_on_controls_refresh_now_and_shared_interval() {
    let profile = tempfile::tempdir().unwrap();
    let key = Some(format!("Bearer {}", env::var(test_env()).unwrap()));
    let (url, server) = serve(
        "/user/balance",
        key,
        vec![
            HttpReply::new(200, DEEPSEEK_RESPONSE),
            HttpReply::new(200, DEEPSEEK_RESPONSE),
            HttpReply::new(200, DEEPSEEK_RESPONSE),
        ],
    )
    .await;
    let mut acc = config("wake-acc", "deepseek");
    acc.enabled = false;
    acc.poll_seconds = 3600;
    acc.ttl_seconds = 3600;
    set_http(&mut acc, url);

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let scheduler = Scheduler::new(
        Storage::open(profile.path()).unwrap(),
        vec![acc],
        None,
        move |snapshot| {
            let _ = tx.send((snapshot.account.id.clone(), snapshot.status, snapshot.revision));
        },
    )
    .unwrap();
    scheduler.set_shared_interval(60);

    let runner = scheduler.start();
    // With all accounts disabled and no healthy cache, the event-driven loop sleeps indefinitely.
    assert!(timeout(Duration::from_millis(120), rx.recv()).await.is_err());

    // Enabling the account wakes the scheduler immediately.
    scheduler.set_enabled("wake-acc", true).await.unwrap();
    let first = timeout(Duration::from_secs(3), rx.recv())
        .await
        .expect("set_enabled should wake scheduler immediately")
        .unwrap();
    assert_eq!(first, ("wake-acc".into(), Status::Healthy, 1));

    // Manual refresh_now executes immediately without waiting for the 60s/3600s deadline.
    // Wait out the tiny handoff between `on_update` firing and the automatic task releasing `in_flight`.
    let manual = timeout(Duration::from_secs(3), async {
        loop {
            if let Some(snapshot) = scheduler.refresh_now("wake-acc", true).await.unwrap() {
                break snapshot;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("refresh_now should run immediately without waiting for the slow deadline");
    assert_eq!(manual.status, Status::Healthy);
    assert_eq!(manual.revision, 2);
    let second = timeout(Duration::from_secs(3), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(second, ("wake-acc".into(), Status::Healthy, 2));

    // Shortening shared_interval from 60s to 10s wakes and polls on the 10s cadence
    // instead of waiting for the previously scheduled 60s/3600s deadline.
    let started = std::time::Instant::now();
    scheduler.set_shared_interval(10);
    let third = timeout(Duration::from_secs(14), rx.recv())
        .await
        .expect("shortening shared_interval should fire automatic poll at ~10s, not 60s")
        .unwrap();
    assert_eq!(third, ("wake-acc".into(), Status::Healthy, 3));
    assert!(started.elapsed() >= Duration::from_secs(8));
    assert!(started.elapsed() < Duration::from_secs(14));

    // Dropping Scheduler without abort() wakes the loop and terminates it cleanly.
    drop(scheduler);
    timeout(Duration::from_secs(2), runner)
        .await
        .expect("dropping scheduler should stop background loop immediately")
        .unwrap();
    finalize(server).await;
}

#[tokio::test]
async fn scheduler_fires_ttl_staleness_accurately_when_due() {
    let profile = tempfile::tempdir().unwrap();
    let key = Some(format!("Bearer {}", env::var(test_env()).unwrap()));
    let (url, server) = serve(
        "/user/balance",
        key,
        vec![HttpReply::new(200, DEEPSEEK_RESPONSE)],
    )
    .await;

    let mut disabled_cached = config("ttl-disabled", "deepseek");
    disabled_cached.enabled = false;
    disabled_cached.poll_seconds = 3600;
    disabled_cached.ttl_seconds = 30;

    let mut enabled_slow = config("ttl-enabled", "deepseek");
    enabled_slow.enabled = true;
    enabled_slow.poll_seconds = 3600;
    enabled_slow.ttl_seconds = 2;
    set_http(&mut enabled_slow, url);

    let storage = Storage::open(profile.path()).unwrap();
    let mut seeded = observation(&disabled_cached);
    seeded.observed_at = Some(Utc::now() - TimeDelta::seconds(28));
    storage.save_snapshot(&seeded).unwrap();

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let scheduler = Scheduler::new(
        storage,
        vec![disabled_cached, enabled_slow],
        None,
        move |snapshot| {
            let _ = tx.send((snapshot.account.id.clone(), snapshot.status));
        },
    )
    .unwrap();

    let started = std::time::Instant::now();
    let runner = scheduler.start();

    // Enabled account polls immediately at startup and stays Healthy until its 2s TTL expires.
    let initial = timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(initial, ("ttl-enabled".into(), Status::Healthy));

    // Neither account should go stale prematurely before ~1.5s, and both should transition promptly.
    let mut stale_ids = std::collections::HashSet::new();
    timeout(Duration::from_secs(6), async {
        while stale_ids.len() < 2 {
            let (id, status) = rx.recv().await.unwrap();
            assert_eq!(status, Status::StaleCache);
            assert!(
                started.elapsed() >= Duration::from_millis(1200),
                "{id} went stale prematurely after {:?}",
                started.elapsed()
            );
            stale_ids.insert(id);
        }
    })
    .await
    .expect("both disabled and slow-poll accounts should fire TTL staleness promptly");

    assert!(stale_ids.contains("ttl-disabled"));
    assert!(stale_ids.contains("ttl-enabled"));

    runner.abort();
    let _ = runner.await;
    drop(scheduler);
    finalize(server).await;

    let db = Storage::open(profile.path()).unwrap();
    assert_eq!(db.snapshot("ttl-disabled").unwrap().unwrap().status, Status::StaleCache);
    assert_eq!(db.snapshot("ttl-enabled").unwrap().unwrap().status, Status::StaleCache);
    let events = db.audit_events().unwrap();
    assert!(events
        .iter()
        .any(|e| e.account_id == "ttl-disabled" && e.code == "cache_stale"));
    assert!(events
        .iter()
        .any(|e| e.account_id == "ttl-enabled" && e.code == "cache_stale"));
}

#[tokio::test]
async fn scheduler_preserves_agy_external_login_backoff_with_shared_interval() {
    let dir = tempfile::tempdir().unwrap();
    let exe = antigravity_usage_process(dir.path());
    let marker = exe.with_extension("signed-out");
    fs::write(&marker, "").unwrap();

    let mut cfg = quota_adapters::local::antigravity_account();
    cfg.cli_path = Some(exe);
    let id = antigravity::LOCAL_ACCOUNT_ID;

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let scheduler = Scheduler::new(
        Storage::open(dir.path()).unwrap(),
        vec![cfg],
        None,
        move |snapshot| {
            let _ = tx.send(snapshot.status);
        },
    )
    .unwrap();
    scheduler.set_shared_interval(10);

    let runner = scheduler.start();
    // Startup checks once and records AuthExpired, then backs off (60s) instead of spinning.
    let first = timeout(Duration::from_secs(5), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first, Status::AuthExpired);
    assert!(
        timeout(Duration::from_millis(400), rx.recv()).await.is_err(),
        "external_login AuthExpired must back off instead of tight-looping"
    );

    // Interactive refresh_now remains available after signing back in externally.
    fs::remove_file(&marker).unwrap();
    let recovered = timeout(Duration::from_secs(5), scheduler.refresh_now(id, false))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(recovered.status, Status::Healthy);
    assert_eq!(rx.recv().await.unwrap(), Status::Healthy);

    runner.abort();
    let _ = runner.await;
}
