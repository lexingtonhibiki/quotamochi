use std::collections::{BTreeMap, HashSet};

use quota_core::{
    display::{
        DisplayCatalog, DisplayConfig, DisplayGroup, DisplayItem, DisplayItemId, DisplayMetric,
        PeriodSemantics, ScalarKind, WindowBinding, WindowKey,
    },
    MeterKind, QuotaSnapshot, Source,
};

use crate::antigravity;

pub fn catalog(snapshots: &[QuotaSnapshot], config: &DisplayConfig) -> DisplayCatalog {
    let mut items = Vec::new();
    for snapshot in snapshots {
        let mut account_items = account_catalog(snapshot);
        let account_id = snapshot.account.id.as_str();
        let remembered = config
            .items
            .iter()
            .filter(|entry| entry.id.account_id() == account_id);
        for entry in remembered {
            if !account_items.iter().any(|item| item.id == entry.id) {
                if let Some((ScalarKind::Balance, meter_id)) = entry.id.scalar() {
                    if snapshot.meters.iter().all(|meter| meter.id != meter_id) {
                        account_items.push(scalar_item(
                            snapshot,
                            ScalarKind::Balance,
                            meter_id,
                            meter_id,
                            false,
                        ));
                    }
                }
            }
        }
        if account_items.is_empty() {
            account_items.push(group_item(
                snapshot,
                "main",
                &snapshot.account.alias,
                stock_short_label(snapshot),
                &[],
            ));
        }
        items.extend(account_items);
    }
    DisplayCatalog::new(items)
}

fn account_catalog(snapshot: &QuotaSnapshot) -> Vec<DisplayItem> {
    let provider = snapshot.account.provider.as_str();
    let built_in = snapshot.source != Source::Harness;
    let mut items = if built_in && provider == antigravity::PROVIDER {
        antigravity::DISPLAY_GROUPS
            .iter()
            .map(|group| {
                group_item(
                    snapshot,
                    group.id,
                    group.label,
                    Some(group.short_label),
                    group.windows,
                )
            })
            .collect()
    } else if built_in && provider == "deepseek" {
        Vec::new()
    } else {
        let bindings = WindowKey::ALL.map(|key| (key, key.label()));
        let main = group_item(
            snapshot,
            "main",
            &snapshot.account.alias,
            stock_short_label(snapshot),
            &bindings,
        );
        if built_in
            || matches!(&main.metric, DisplayMetric::Group { group } if !group.windows.is_empty())
        {
            vec![main]
        } else {
            Vec::new()
        }
    };

    let claimed: HashSet<_> = items
        .iter()
        .filter_map(|item| match &item.metric {
            DisplayMetric::Group { group } => Some(group.windows.values()),
            _ => None,
        })
        .flatten()
        .map(|binding| binding.meter_id.clone())
        .collect();

    let has_limits = snapshot
        .meters
        .iter()
        .any(|meter| meter.kind != MeterKind::Balance);
    for meter in &snapshot.meters {
        if claimed.contains(meter.id.as_str()) {
            continue;
        }
        let kind = if meter.kind == MeterKind::Balance {
            ScalarKind::Balance
        } else {
            ScalarKind::Other
        };
        let reserve = built_in && matches!(provider, "codex" | antigravity::PROVIDER);
        let default_enabled = match kind {
            ScalarKind::Balance => !reserve && !has_limits,
            ScalarKind::Other => true,
        };
        items.push(scalar_item(
            snapshot,
            kind,
            &meter.id,
            &meter.label,
            default_enabled,
        ));
    }
    items
}

fn group_item(
    snapshot: &QuotaSnapshot,
    id: &str,
    label: &str,
    short: Option<&str>,
    bindings: &[(WindowKey, &str)],
) -> DisplayItem {
    let mut windows = BTreeMap::new();
    for &(key, meter_id) in bindings {
        let Some(meter) = snapshot
            .meters
            .iter()
            .find(|meter| meter.id == meter_id && meter.kind != MeterKind::Balance)
        else {
            continue;
        };
        let mut binding = WindowBinding::new(meter_id);
        if key == WindowKey::FiveHours && meter.kind == MeterKind::Rolling {
            binding.period_semantics = Some(PeriodSemantics::RollingDuration);
            binding.duration_seconds = Some(5 * 3600);
        } else if key == WindowKey::Week
            && snapshot.account.provider == "opendesign"
            && snapshot.source != Source::Harness
        {
            binding.period_semantics = Some(PeriodSemantics::FixedDuration);
            binding.duration_seconds = Some(7 * 86400);
        }
        windows.insert(key, binding);
    }
    DisplayItem {
        id: DisplayItemId::group(&snapshot.account.id, id),
        label: display_label(label, &snapshot.account.id),
        short_label: short.map(str::to_owned),
        default_enabled: true,
        metric: DisplayMetric::Group {
            group: DisplayGroup { windows },
        },
    }
}

fn scalar_item(
    snapshot: &QuotaSnapshot,
    kind: ScalarKind,
    meter_id: &str,
    meter_label: &str,
    default_enabled: bool,
) -> DisplayItem {
    let alias = display_label(&snapshot.account.alias, &snapshot.account.id);
    let meter_label = display_label(meter_label, meter_id);
    let label = format!("{alias} · {meter_label}")
        .chars()
        .take(96)
        .collect();
    DisplayItem {
        id: DisplayItemId::meter(&snapshot.account.id, kind, meter_id),
        label,
        short_label: Some(
            stock_short_label(snapshot)
                .unwrap_or(&alias)
                .chars()
                .take(20)
                .collect(),
        ),
        default_enabled,
        metric: match kind {
            ScalarKind::Balance => DisplayMetric::Balance {
                meter_id: meter_id.into(),
            },
            ScalarKind::Other => DisplayMetric::Other {
                meter_id: meter_id.into(),
            },
        },
    }
}

fn display_label(label: &str, fallback: &str) -> String {
    let clean: String = label.chars().filter(|c| !c.is_control()).collect();
    if clean.trim().is_empty() {
        fallback.into()
    } else {
        clean
    }
}

fn stock_short_label(snapshot: &QuotaSnapshot) -> Option<&'static str> {
    match (
        snapshot.account.id.as_str(),
        snapshot.account.alias.as_str(),
    ) {
        ("codex-local", "本机 Codex") => Some("CX"),
        ("opencode-go-app", "OpenCode Go") => Some("OCG"),
        ("opencode-go-gog", "OpenCode GoG") => Some("OCGG"),
        ("opendesign-local", "OpenDesign") => Some("OD"),
        ("deepseek-local", "本机 DeepSeek") => Some("DS"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use quota_core::{
        display::{resolve_display_items, DisplayEntry},
        Account, Limit, Meter, Reset, Status,
    };

    fn codex_monthly_snapshot() -> QuotaSnapshot {
        let now = Utc::now();
        QuotaSnapshot {
            schema_version: 1,
            revision: 2,
            account: Account {
                id: "codex-local".into(),
                provider: "codex".into(),
                alias: "本机 Codex".into(),
                name: "本机 Codex".into(),
            },
            source: Source::Live,
            status: Status::Healthy,
            observed_at: Some(now),
            attempted_at: Some(now),
            retry_at: None,
            problem: None,
            meters: vec![
                Meter {
                    id: "5h".into(),
                    label: "5h".into(),
                    kind: MeterKind::Rolling,
                    limit: Limit::Ratio {
                        remaining_percent: 82.0,
                    },
                    reset: Reset::Unknown,
                },
                Meter {
                    id: "1m".into(),
                    label: "1m".into(),
                    kind: MeterKind::Periodic,
                    limit: Limit::Ratio {
                        remaining_percent: 65.0,
                    },
                    reset: Reset::Unknown,
                },
            ],
            model_usage: Vec::new(),
        }
    }

    #[test]
    fn drops_vanished_legacy_other_entry_and_binds_1m_to_month_slot() {
        let snapshot = codex_monthly_snapshot();
        let legacy_other = DisplayItemId::meter("codex-local", ScalarKind::Other, "43200m");
        let remembered_balance = DisplayItemId::meter("codex-local", ScalarKind::Balance, "credits");
        let main_group = DisplayItemId::group("codex-local", "main");

        let mut config = DisplayConfig {
            revision: 1,
            items: vec![
                DisplayEntry {
                    id: main_group.clone(),
                    enabled: true,
                    widget_enabled: true,
                    alias: None,
                    short_alias: None,
                },
                DisplayEntry {
                    id: legacy_other.clone(),
                    enabled: true,
                    widget_enabled: true,
                    alias: None,
                    short_alias: None,
                },
                DisplayEntry {
                    id: remembered_balance.clone(),
                    enabled: false,
                    widget_enabled: false,
                    alias: None,
                    short_alias: None,
                },
            ],
            ..DisplayConfig::default()
        };

        let descriptions = catalog(std::slice::from_ref(&snapshot), &config);
        descriptions.validate().unwrap();

        // Vanished ScalarKind::Other ("43200m") is NOT resurrected as a phantom row.
        assert!(
            descriptions.items.iter().all(|item| item.id != legacy_other),
            "legacy codex-local:other:43200m must be dropped once absent from snapshot.meters"
        );
        // Remembered ScalarKind::Balance ("credits") is still preserved cleanly.
        assert!(descriptions
            .items
            .iter()
            .any(|item| item.id == remembered_balance));

        // Reconcile adds nothing new; resolve_display_items drops the vanished Other entry
        // and binds "1m" cleanly to WindowKey::Month on the main group row.
        assert!(!config.reconcile(&descriptions));

        let rows = resolve_display_items(std::slice::from_ref(&snapshot), &descriptions, &config);
        assert!(rows.iter().all(|row| row.item.id != legacy_other));
        assert!(rows.iter().any(|row| row.item.id == remembered_balance));
        let main_row = rows.iter().find(|row| row.item.id == main_group).unwrap();
        assert_eq!(main_row.windows[0].map(|m| m.id.as_str()), Some("5h"));
        assert!(main_row.windows[1].is_none());
        assert_eq!(main_row.windows[2].map(|m| m.id.as_str()), Some("1m"));
        assert!(rows
            .iter()
            .all(|row| !matches!(row.item.metric, DisplayMetric::Other { .. })));
    }
}
