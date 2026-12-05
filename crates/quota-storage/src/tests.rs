use super::*;

#[test]
fn theme_and_rotation_commit_together_without_changing_legacy_window_json() {
    use quota_core::config::StudioPreset;

    let folder = tempfile::tempdir().unwrap();
    let db = Storage::open(folder.path()).unwrap();
    let old = Theme::default();
    let mut prefs = WindowPrefs::default();
    prefs.theme_rotation.active = Some(StudioPreset::Paper);
    prefs.theme_rotation.restart(Utc::now());
    db.save_theme_and_window_prefs(&old, &prefs).unwrap();
    let json: String = db.connection.query_row("SELECT json FROM window_state", [], |row| row.get(0)).unwrap();
    assert!(!json.contains("themeRotation"));
    assert_eq!(db.window_prefs().unwrap(), Some(prefs.clone()));
    db.connection.execute_batch(
        "CREATE TEMP TRIGGER reject_rotation BEFORE INSERT ON theme_rotation
         BEGIN SELECT RAISE(ABORT, 'test rollback'); END;",
    ).unwrap();
    let new = Theme { low_threshold: 35, ..old.clone() };
    let mut changed = prefs.clone();
    changed.theme_rotation.active = Some(StudioPreset::Jade);
    assert!(db.save_theme_and_window_prefs(&new, &changed).is_err());
    assert_eq!(db.theme().unwrap(), Some(old));
    assert_eq!(db.window_prefs().unwrap(), Some(prefs));
}

use quota_core::{config::DataMode, Batch};

#[test]
fn adding_discovered_accounts_keeps_existing_names_and_observations() {
    let dir = tempfile::tempdir().unwrap();
    let mut storage = Storage::open(dir.path()).unwrap();
    let mut demo = Batch::demo_at(Utc::now()).accounts;
    let original = demo.remove(0);
    let config = |account| AccountConfig {
        account,
        enabled: true,
        credential: CredentialRef::None,
        harness: None,
        base_url: None,
        cli_path: None,
        poll_seconds: 300,
        ttl_seconds: 800,
    };
    storage
        .save_account_config(&config(original.account.clone()))
        .unwrap();
    storage.save_snapshot(&original).unwrap();
    let mut duplicate = original.account.clone();
    duplicate.alias = "discovered".into();
    assert_eq!(
        storage
            .add_account_configs(&[config(duplicate), config(demo.remove(0).account)])
            .unwrap(),
        1
    );
    let accounts = storage.account_configs().unwrap();
    let existing = accounts
        .iter()
        .find(|item| item.account.id == original.account.id)
        .unwrap();
    assert_eq!(existing.account.alias, original.account.alias);
    assert_eq!(accounts.len(), 2);
    assert_eq!(
        storage.snapshots().unwrap()[0].account.id,
        original.account.id
    );
}

#[test]
fn database_uses_wal_and_persists_each_record_across_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Storage::open(dir.path()).unwrap();
    let pragma = |key| {
        db.connection
            .pragma_query_value(None, key, |row| row.get::<_, i64>(0))
            .unwrap()
    };
    let mode: String = db
        .connection
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    assert_eq!(pragma("synchronous"), 1);
    assert_eq!(pragma("busy_timeout"), 5000);
    assert_eq!(pragma("user_version"), 1);

    let now = Utc::now();
    let snapshot = Batch::demo_at(now).accounts.remove(0);
    let config = AccountConfig {
        account: snapshot.account.clone(),
        enabled: true,
        credential: CredentialRef::Environment {
            var_name: "QUOTA_TEST_KEY".into(),
        },
        harness: None,
        base_url: None,
        cli_path: None,
        poll_seconds: 0,
        ttl_seconds: 650,
    };
    let window = WindowPrefs {
        widget_x: Some(-1400),
        data_mode: DataMode::Mixed,
        ..WindowPrefs::default()
    };
    let theme = Theme {
        low_threshold: 22,
        ..Theme::default()
    };

    db.save_theme(&theme).unwrap();
    db.replace_account_configs(std::slice::from_ref(&config))
        .unwrap();
    assert!(db
        .replace_account_configs(&[config.clone(), config.clone()])
        .is_err());
    let mut invalid_config = config.clone();
    invalid_config.credential = CredentialRef::WindowsCredential {
        target: "raw-token".into(),
    };
    assert!(db.save_account_config(&invalid_config).is_err());
    db.save_window_prefs(&window).unwrap();
    db.save_poll_update(&snapshot, AuditKind::Collected, now)
        .unwrap();
    let mut invalid_snapshot = snapshot.clone();
    invalid_snapshot.revision = 0;
    assert!(db
        .save_poll_update(&invalid_snapshot, AuditKind::Failed, now)
        .is_err());
    drop(db);

    let db = Storage::open(dir.path()).unwrap();
    assert_eq!(db.theme().unwrap(), Some(theme));
    assert_eq!(db.window_prefs().unwrap(), Some(window));
    assert_eq!(db.account_configs().unwrap().len(), 1);
    assert_eq!(
        db.account_configs().unwrap()[0].credential,
        config.credential
    );
    assert_eq!(db.snapshots().unwrap().len(), 1);
    let restored = db.snapshot(&snapshot.account.id).unwrap().unwrap();
    assert_eq!(encode(&restored).unwrap(), encode(&snapshot).unwrap());
    let events = db.audit_events().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_kind, "collected");
    db.delete_snapshot(&snapshot.account.id).unwrap();
    db.delete_account_config(&snapshot.account.id).unwrap();
    db.clear_window_prefs().unwrap();
    db.clear_theme().unwrap();
    db.clear_audit_events().unwrap();
    assert!(db.snapshots().unwrap().is_empty());
    assert!(db.account_configs().unwrap().is_empty());
    assert!(db.theme().unwrap().is_none() && db.window_prefs().unwrap().is_none());
    assert!(db.audit_events().unwrap().is_empty());
}

#[test]
fn invalid_theme_import_preserves_last_theme_and_export_replaces_target() {
    let dir = tempfile::tempdir().unwrap();
    let db = Storage::open(dir.path()).unwrap();
    let path = dir.path().join("theme.json");
    let invalid = Theme {
        accent: "#000000".into(),
        ..Theme::default()
    };
    let valid = Theme {
        low_threshold: 23,
        ..Theme::default()
    };
    db.save_theme(&valid).unwrap();
    fs::write(&path, encode(&invalid).unwrap()).unwrap();
    assert!(db.import_theme_from_path(&path).is_err());
    assert!(db.save_theme(&invalid).is_err());
    assert_eq!(db.theme().unwrap(), Some(valid.clone()));
    db.export_theme_to_path(&path).unwrap();
    assert_eq!(
        Theme::from_json(&fs::read_to_string(&path).unwrap()).unwrap(),
        valid
    );
    db.clear_theme().unwrap();
    assert_eq!(db.import_theme_from_path(&path).unwrap(), valid);
    assert_eq!(db.theme().unwrap(), Some(valid));
}

#[test]
fn audit_caps_rows_and_never_writes_arbitrary_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Storage::open(dir.path()).unwrap();
    let account = Account {
        id: "local-1".into(),
        provider: "codex".into(),
        alias: "alias@example.test".into(),
        name: "user@example.test".into(),
    };
    for index in 0..205 {
        let code = match index % 3 {
            0 => "http_429",
            1 => "authorization_bearer_topsecret",
            _ => r#"{"authorization":"Bearer TOPSECRET","email":"user@example.test"}"#,
        };
        db.record_event(Utc::now(), &account, AuditKind::Failed, Some(code))
            .unwrap();
    }
    let events = db.audit_events().unwrap();
    assert_eq!(events.len(), 200);
    assert_eq!(events.first().unwrap().id, 205);
    assert_eq!(events.last().unwrap().id, 6);
    assert!(events.iter().all(|event| {
        event.account_id == "local-1"
            && event.provider == "codex"
            && matches!(event.code.as_str(), "http_429" | "adapter_error")
            && event.summary == "Quota collection failed"
    }));
    assert!(events.iter().any(|event| event.code == "adapter_error"));
}

#[test]
fn previous_observation_survives_restart_and_is_cleared_when_rebinding() {
    let dir = tempfile::tempdir().unwrap();
    let start = Utc::now();
    let mut old = quota_core::Batch::demo_at(start).accounts.remove(0);
    old.status = quota_core::Status::Healthy;
    old.source = quota_core::Source::Live;
    old.observed_at = Some(start);
    old.attempted_at = Some(start);
    let mut latest = old.clone();
    let later = start + chrono::TimeDelta::minutes(5);
    latest.observed_at = Some(later);
    latest.attempted_at = Some(later);
    let mut db = Storage::open(dir.path()).unwrap();
    db.save_poll_update(&old, AuditKind::Collected, start)
        .unwrap();
    db.save_poll_update(&latest, AuditKind::Collected, later)
        .unwrap();
    db.save_poll_update(&latest, AuditKind::Collected, later)
        .unwrap();
    drop(db);

    let db = Storage::open(dir.path()).unwrap();
    let id = &old.account.id;
    assert_eq!(
        db.previous_snapshot(id).unwrap().unwrap().observed_at,
        Some(start)
    );
    assert_eq!(db.snapshot(id).unwrap().unwrap().observed_at, Some(later));
    db.delete_snapshot(id).unwrap();
    assert!(db.previous_snapshot(id).unwrap().is_none());
}
