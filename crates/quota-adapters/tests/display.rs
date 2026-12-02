use quota_adapters::display::catalog;
use quota_core::{
    display::{
        resolve_display_items, DisplayConfig, DisplayEdit, DisplayItemId, DisplayMetric,
        DisplayScope, Placement, ScalarKind,
    },
    format::percentage,
    Limit, MeterKind, QuotaSnapshot, Reset, Source, Status,
};

fn snapshots() -> Vec<QuotaSnapshot> {
    let samples: Vec<QuotaSnapshot> =
        serde_json::from_str(include_str!("fixtures/display/ledger-snapshots.v1.json")).unwrap();
    for sample in &samples {
        sample.validate().unwrap();
    }
    samples
}

#[test]
fn time_slots_follow_semantics_and_balances_are_opt_in() {
    let samples = snapshots();
    let mut config = DisplayConfig::default();
    let catalog = catalog(&samples, &config);
    catalog.validate().unwrap();
    config.reconcile(&catalog);
    let credit_id = DisplayItemId::meter("codex-local", ScalarKind::Balance, "credits");
    let rows = resolve_display_items(&samples, &catalog, &config);
    let codex = &rows[0];
    assert_eq!(codex.snapshot.account.id, "codex-local");
    assert!(codex.windows[0].is_none() && codex.windows[2].is_none());
    assert_eq!(codex.windows[1].map(|m| m.id.as_str()), Some("1w"));
    let credits = rows.iter().find(|row| row.item.id == credit_id).unwrap();
    assert!(!credits.selection.enabled && !credits.visible_in_widget());
    assert!(credits.windows.iter().all(Option::is_none));
    assert!(matches!(
        &credits.scalar.unwrap().limit,
        Limit::Balance { remaining, .. } if remaining == "0"
    ));
    assert_eq!(percentage(&credits.scalar.unwrap().limit), None);

    config
        .apply(&DisplayEdit::SetEnabled {
            item: credit_id.clone(),
            scope: DisplayScope::Widget,
            enabled: true,
        })
        .unwrap();
    let rows = resolve_display_items(&samples, &catalog, &config);
    assert!(rows
        .iter()
        .find(|row| row.item.id == credit_id)
        .unwrap()
        .visible_in_widget());
    let codes: Vec<_> = rows
        .iter()
        .filter(|r| r.snapshot.account.provider == "opencode-go")
        .map(|r| {
            (
                r.snapshot.account.id.as_str(),
                percentage(&r.windows[1].unwrap().limit),
            )
        })
        .collect();
    assert_eq!(
        codes,
        [
            ("opencode-go-app", Some(87.0)),
            ("opencode-go-local", Some(93.0))
        ]
    );
    let deepseek = rows
        .iter()
        .find(|row| row.snapshot.account.provider == "deepseek")
        .unwrap();
    assert!(deepseek.visible_in_widget());
    assert!(matches!(
        &deepseek.scalar.unwrap().limit,
        Limit::Balance { remaining, .. } if remaining == "18.42"
    ));
}

#[test]
fn antigravity_matches_groups_before_windows_and_preserves_missing_groups() {
    let mut samples = snapshots();
    let mut config = DisplayConfig::default();
    let descriptions = catalog(&samples, &config);
    config.reconcile(&descriptions);
    let gemini_id = DisplayItemId::group("antigravity-local", "gemini");
    let others_id = DisplayItemId::group("antigravity-local", "others");
    let rows = resolve_display_items(&samples, &descriptions, &config);
    for (id, expected) in [
        (&gemini_id, [("gemini-5h", 30.0), ("gemini-weekly", 85.0)]),
        (&others_id, [("3p-5h", 80.0), ("3p-weekly", 9.0)]),
    ] {
        let row = rows.iter().find(|row| &row.item.id == id).unwrap();
        assert!(row.visible_in_widget());
        let [five_hours, week, month] = &row.windows;
        for (meter, (meter_id, remaining)) in [five_hours, week].into_iter().zip(expected) {
            let meter = meter.unwrap();
            assert_eq!(
                (&*meter.id, percentage(&meter.limit)),
                (meter_id, Some(remaining))
            );
            assert!(matches!(meter.reset, Reset::At { .. }));
        }
        assert!(month.is_none());
    }
    config
        .apply(&DisplayEdit::SetEnabled {
            item: gemini_id.clone(),
            scope: DisplayScope::Widget,
            enabled: false,
        })
        .unwrap();
    let rows = resolve_display_items(&samples, &descriptions, &config);
    let visible: Vec<_> = rows
        .iter()
        .filter(|r| r.snapshot.account.provider == "antigravity" && r.visible_in_widget())
        .map(|r| r.item.id.clone())
        .collect();
    assert_eq!(visible, [others_id.clone()]);

    let snapshot = samples
        .iter_mut()
        .find(|s| s.account.id == "antigravity-local")
        .unwrap();
    snapshot.meters.clear();
    snapshot.status = Status::AuthExpired;
    snapshot.problem = Some("login_required".into());
    let descriptions = catalog(&samples, &config);
    assert!(!config.reconcile(&descriptions));
    let rows = resolve_display_items(&samples, &descriptions, &config);
    let others = rows.iter().find(|row| row.item.id == others_id).unwrap();
    assert!(others.visible_in_widget() && others.windows.iter().all(Option::is_none));
    assert_eq!(others.snapshot.status, Status::AuthExpired);
}

#[test]
fn filtering_does_not_reorder_hidden_items_or_depend_on_input_order() {
    let mut samples = snapshots();
    let mut config = DisplayConfig::default();
    config.reconcile(&catalog(&samples, &config));
    let codex = DisplayItemId::group("codex-local", "main");
    let credits = DisplayItemId::meter("codex-local", ScalarKind::Balance, "credits");
    let design = DisplayItemId::group("opendesign-local", "main");

    let edit = DisplayEdit::Move {
        item: codex.clone(),
        anchor: design.clone(),
        placement: Placement::After,
    };
    assert!(config.apply(&edit).unwrap());
    assert!(!config.apply(&edit).unwrap());
    samples.reverse();
    let definitions = catalog(&samples, &config);
    let rows = resolve_display_items(&samples, &definitions, &config);
    let widget: Vec<_> = rows
        .iter()
        .filter(|r| r.visible_in_widget())
        .map(|r| &r.item.id)
        .collect();
    let overview: Vec<_> = rows
        .iter()
        .filter(|r| r.selection.enabled)
        .map(|r| &r.item.id)
        .collect();
    assert_eq!(widget, overview);
    assert_eq!(rows[0].item.id, credits);
    assert_eq!(widget[2], &design);
    assert_eq!(widget[3], &codex);

    config
        .apply(&DisplayEdit::SetEnabled {
            item: credits.clone(),
            scope: DisplayScope::Global,
            enabled: true,
        })
        .unwrap();
    assert_eq!(config.items[0].id, credits);
    assert!(config.items[0].enabled);
    samples
        .iter_mut()
        .find(|s| s.account.id == "codex-local")
        .unwrap()
        .account
        .alias = "Renamed".into();
    let definitions = catalog(&samples, &config);
    let rows = resolve_display_items(&samples, &definitions, &config);
    assert_eq!(
        rows.iter()
            .find(|r| r.item.id == codex)
            .unwrap()
            .label(false),
        "Renamed"
    );
}

#[test]
fn external_windows_and_missing_observations_are_kept_separate() {
    let mut samples: Vec<QuotaSnapshot> =
        serde_json::from_str(include_str!("fixtures/display/ledger-edge-cases.v1.json")).unwrap();
    for sample in &samples {
        sample.validate().unwrap();
    }
    let mut custom = samples[0].clone();
    custom.account.id = "external".into();
    custom.account.provider = "example".into();
    custom.source = Source::Harness;
    custom.meters[0].id = "fixed-30d".into();
    custom.meters[0].label = "30 days".into();
    custom.meters[0].kind = MeterKind::Periodic;
    samples.push(custom);
    let mut config = DisplayConfig::default();
    let catalog = catalog(&samples, &config);
    catalog.validate().unwrap();
    config.reconcile(&catalog);
    let rows = resolve_display_items(&samples, &catalog, &config);
    assert_eq!(percentage(&rows[0].windows[0].unwrap().limit), Some(0.0));
    assert!(matches!(rows[0].windows[1].unwrap().reset, Reset::Unknown));
    assert_eq!(rows[1].snapshot.status, Status::StaleCache);
    assert!(rows[1].snapshot.observed_at.is_some());
    assert!(rows[2].snapshot.observed_at.is_none() && rows[2].windows.iter().all(Option::is_none));
    assert!(rows[3].windows[0].is_none() && rows[3].windows[2].is_none());
    assert!(matches!(rows[4].item.metric, DisplayMetric::Other { .. }));
    assert_eq!(rows[4].scalar.unwrap().id, "fixed-30d");

    let mut invalid = catalog;
    let mut duplicate = invalid.items[0].clone();
    duplicate.id = DisplayItemId::group("edge-open-code", "copy");
    invalid.items.push(duplicate);
    assert_eq!(invalid.validate(), Err("DISPLAY_METER_BINDING_INVALID"));
}
