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
                if let Some((kind, meter_id)) = entry.id.scalar() {
                    if snapshot.meters.iter().all(|meter| meter.id != meter_id) {
                        account_items.push(scalar_item(snapshot, kind, meter_id, meter_id, false));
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
