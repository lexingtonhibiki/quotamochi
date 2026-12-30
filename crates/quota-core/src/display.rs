use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt,
    str::FromStr,
};

use serde::{Deserialize, Serialize};

use crate::{valid_id, validation::MAX_REVISION, Meter, MeterKind, QuotaSnapshot};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(transparent)]
pub struct DisplayItemId(String);

impl DisplayItemId {
    pub fn group(account_id: &str, group_id: &str) -> Self {
        Self(format!("display:{account_id}:{group_id}"))
    }

    pub fn meter(account_id: &str, kind: ScalarKind, meter_id: &str) -> Self {
        let namespace = match kind {
            ScalarKind::Balance => "balance",
            ScalarKind::Other => "other",
        };
        Self(format!("display:{account_id}:{namespace}:{meter_id}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn account_id(&self) -> &str {
        self.0.split(':').nth(1).unwrap_or_default()
    }

    pub fn suffix(&self) -> &str {
        self.0.splitn(3, ':').nth(2).unwrap_or_default()
    }

    pub fn scalar(&self) -> Option<(ScalarKind, &str)> {
        let (namespace, meter) = self.suffix().split_once(':')?;
        let kind = match namespace {
            "balance" => ScalarKind::Balance,
            "other" => ScalarKind::Other,
            _ => return None,
        };
        Some((kind, meter))
    }

    pub fn is_valid(&self) -> bool {
        self.0.starts_with("display:")
            && valid_id(self.account_id())
            && (valid_id(self.suffix()) || self.scalar().is_some_and(|(_, id)| valid_id(id)))
    }
}

impl fmt::Display for DisplayItemId {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.as_str())
    }
}

impl FromStr for DisplayItemId {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let id = Self(value.into());
        if id.is_valid() {
            Ok(id)
        } else {
            Err("DISPLAY_ID_INVALID")
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScalarKind {
    Balance,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
pub enum WindowKey {
    #[serde(rename = "5h")]
    FiveHours,
    #[serde(rename = "1w")]
    Week,
    #[serde(rename = "1m")]
    Month,
}

impl WindowKey {
    pub const ALL: [Self; 3] = [Self::FiveHours, Self::Week, Self::Month];

    pub const fn label(self) -> &'static str {
        match self {
            Self::FiveHours => "5h",
            Self::Week => "1w",
            Self::Month => "1m",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PeriodSemantics {
    RollingDuration,
    FixedDuration,
    Calendar,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WindowBinding {
    pub meter_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period_semantics: Option<PeriodSemantics>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<u32>,
}

impl WindowBinding {
    pub fn new(meter_id: &str) -> Self {
        Self {
            meter_id: meter_id.into(),
            period_semantics: None,
            duration_seconds: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayGroup {
    pub windows: BTreeMap<WindowKey, WindowBinding>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum DisplayMetric {
    Group { group: DisplayGroup },
    Balance { meter_id: String },
    Other { meter_id: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DisplayItem {
    pub id: DisplayItemId,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_label: Option<String>,
    pub default_enabled: bool,
    pub metric: DisplayMetric,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayCatalog {
    pub version: u8,
    pub items: Vec<DisplayItem>,
}

impl DisplayCatalog {
    pub fn new(items: Vec<DisplayItem>) -> Self {
        Self { version: 1, items }
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != 1 {
            return Err("DISPLAY_CATALOG_VERSION");
        }
        let mut ids = HashSet::new();
        let mut bindings = HashSet::new();
        for item in &self.items {
            if !item.id.is_valid()
                || !ids.insert(&item.id)
                || !valid_label(&item.label, 96)
                || item
                    .short_label
                    .as_deref()
                    .is_some_and(|s| !valid_label(s, 20))
            {
                return Err("DISPLAY_CATALOG_ITEM_INVALID");
            }
            let mut bind = |meter: &str| {
                if !valid_id(meter)
                    || !bindings.insert((item.id.account_id().to_owned(), meter.to_owned()))
                {
                    return Err("DISPLAY_METER_BINDING_INVALID");
                }
                Ok(())
            };
            match &item.metric {
                DisplayMetric::Group { group } => {
                    if item.id.scalar().is_some() {
                        return Err("DISPLAY_GROUP_ID_INVALID");
                    }
                    for binding in group.windows.values() {
                        if binding.duration_seconds == Some(0)
                            || (binding.period_semantics == Some(PeriodSemantics::Calendar)
                                && binding.duration_seconds.is_some())
                        {
                            return Err("DISPLAY_WINDOW_DURATION_INVALID");
                        }
                        bind(&binding.meter_id)?;
                    }
                }
                DisplayMetric::Balance { meter_id } | DisplayMetric::Other { meter_id } => {
                    let kind = if matches!(item.metric, DisplayMetric::Balance { .. }) {
                        ScalarKind::Balance
                    } else {
                        ScalarKind::Other
                    };
                    if item
                        .id
                        .scalar()
                        .is_some_and(|scalar| scalar != (kind, meter_id.as_str()))
                    {
                        return Err("DISPLAY_SCALAR_ID_INVALID");
                    }
                    bind(meter_id)?;
                }
            }
        }
        Ok(())
    }
}

fn valid_label(text: &str, max: usize) -> bool {
    (1..=max).contains(&text.chars().count()) && !text.chars().any(char::is_control)
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct LegacyWidgetSelection {
    pub accounts: Option<Vec<String>>,
    pub show_balances: bool,
}

impl Default for LegacyWidgetSelection {
    fn default() -> Self {
        Self {
            accounts: None,
            show_balances: true,
        }
    }
}

impl LegacyWidgetSelection {
    pub fn validate(&self) -> Result<(), &'static str> {
        if let Some(accounts) = &self.accounts {
            let mut seen = HashSet::new();
            if accounts.iter().any(|id| !valid_id(id) || !seen.insert(id)) {
                return Err("DISPLAY_LEGACY_ACCOUNTS_INVALID");
            }
        }
        Ok(())
    }

    fn contains(&self, account_id: &str) -> bool {
        self.accounts
            .as_ref()
            .is_none_or(|ids| ids.iter().any(|id| id == account_id))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DisplayEntry {
    pub id: DisplayItemId,
    pub enabled: bool,
    pub widget_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_alias: Option<String>,
}

pub type DisplayOrder = Vec<DisplayEntry>;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DisplayConfig {
    pub version: u8,
    pub revision: u64,
    pub items: DisplayOrder,
    #[serde(default)]
    pub legacy_widget: LegacyWidgetSelection,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            version: 1,
            revision: 1,
            items: Vec::new(),
            legacy_widget: LegacyWidgetSelection::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayScope {
    Global,
    Widget,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisplayEdit {
    Move {
        item: DisplayItemId,
        anchor: DisplayItemId,
        placement: Placement,
    },
    MoveAccount {
        account_id: String,
        anchor_account_id: String,
        placement: Placement,
    },
    SetEnabled {
        item: DisplayItemId,
        scope: DisplayScope,
        enabled: bool,
    },
    SetAlias {
        item: DisplayItemId,
        alias: Option<String>,
    },
    SetShortAlias {
        item: DisplayItemId,
        short_alias: Option<String>,
    },
}

impl DisplayConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != 1 || !(1..=MAX_REVISION).contains(&self.revision) {
            return Err("DISPLAY_CONFIG_VERSION_OR_REVISION");
        }
        self.legacy_widget.validate()?;
        let mut ids = HashSet::new();
        for item in &self.items {
            if !item.id.is_valid() || !ids.insert(&item.id) {
                return Err("DISPLAY_CONFIG_ITEM_INVALID");
            }
            if item
                .alias
                .as_deref()
                .is_some_and(|alias| !valid_label(alias, 20))
            {
                return Err("DISPLAY_ALIAS_INVALID");
            }
            if item
                .short_alias
                .as_deref()
                .is_some_and(|short_alias| !valid_label(short_alias, 20))
            {
                return Err("DISPLAY_SHORT_ALIAS_INVALID");
            }
        }
        Ok(())
    }

    pub fn reconcile(&mut self, catalog: &DisplayCatalog) -> bool {
        let seen: HashSet<_> = self.items.iter().map(|item| &item.id).collect();
        let new: Vec<_> = catalog
            .items
            .iter()
            .filter(|item| !seen.contains(&item.id))
            .map(|item| {
                let balance = matches!(item.metric, DisplayMetric::Balance { .. });
                DisplayEntry {
                    id: item.id.clone(),
                    enabled: item.default_enabled && (!balance || self.legacy_widget.show_balances),
                    widget_enabled: self.legacy_widget.contains(item.id.account_id()),
                    alias: None,
                    short_alias: None,
                }
            })
            .collect();
        let changed = !new.is_empty();
        self.items.extend(new);
        changed
    }

    pub fn next_revision(&mut self) -> Result<(), &'static str> {
        if self.revision >= MAX_REVISION {
            return Err("DISPLAY_REVISION_EXHAUSTED");
        }
        self.revision += 1;
        Ok(())
    }

    pub fn apply(&mut self, edit: &DisplayEdit) -> Result<bool, &'static str> {
        if let DisplayEdit::MoveAccount {
            account_id,
            anchor_account_id,
            placement,
        } = edit
        {
            if !valid_id(account_id)
                || !self
                    .items
                    .iter()
                    .any(|entry| entry.id.account_id() == account_id)
            {
                return Err("DISPLAY_ITEM_NOT_FOUND");
            }
            if !valid_id(anchor_account_id)
                || !self
                    .items
                    .iter()
                    .any(|entry| entry.id.account_id() == anchor_account_id)
            {
                return Err("DISPLAY_ANCHOR_NOT_FOUND");
            }
            if account_id == anchor_account_id {
                return Ok(false);
            }
            let mut moving = Vec::new();
            let mut remaining = Vec::with_capacity(self.items.len());
            for entry in &self.items {
                if entry.id.account_id() == account_id {
                    moving.push(entry.clone());
                } else {
                    remaining.push(entry.clone());
                }
            }
            let insert_at = match placement {
                Placement::Before => remaining
                    .iter()
                    .position(|entry| entry.id.account_id() == anchor_account_id)
                    .ok_or("DISPLAY_ANCHOR_NOT_FOUND")?,
                Placement::After => {
                    remaining
                        .iter()
                        .rposition(|entry| entry.id.account_id() == anchor_account_id)
                        .ok_or("DISPLAY_ANCHOR_NOT_FOUND")?
                        + 1
                }
            };
            let mut reordered = Vec::with_capacity(self.items.len());
            reordered.extend_from_slice(&remaining[..insert_at]);
            reordered.extend(moving);
            reordered.extend_from_slice(&remaining[insert_at..]);
            if reordered == self.items {
                return Ok(false);
            }
            self.items = reordered;
            return Ok(true);
        }

        let item_id = match edit {
            DisplayEdit::Move { item, .. }
            | DisplayEdit::SetEnabled { item, .. }
            | DisplayEdit::SetAlias { item, .. }
            | DisplayEdit::SetShortAlias { item, .. } => item,
            DisplayEdit::MoveAccount { .. } => unreachable!(),
        };
        let index = self
            .items
            .iter()
            .position(|entry| &entry.id == item_id)
            .ok_or("DISPLAY_ITEM_NOT_FOUND")?;
        match edit {
            DisplayEdit::Move {
                anchor, placement, ..
            } => {
                let anchor_index = self
                    .items
                    .iter()
                    .position(|entry| &entry.id == anchor)
                    .ok_or("DISPLAY_ANCHOR_NOT_FOUND")?;
                if index == anchor_index {
                    return Ok(false);
                }
                let target = anchor_index - usize::from(index < anchor_index)
                    + usize::from(*placement == Placement::After);
                if index == target {
                    return Ok(false);
                }
                let entry = self.items.remove(index);
                self.items.insert(target, entry);
                Ok(true)
            }
            DisplayEdit::SetEnabled { scope, enabled, .. } => {
                let entry = &mut self.items[index];
                let previous = (entry.enabled, entry.widget_enabled);
                match scope {
                    DisplayScope::Global => entry.enabled = *enabled,
                    DisplayScope::Widget => {
                        entry.widget_enabled = *enabled;
                        entry.enabled |= *enabled;
                    }
                }
                Ok(previous != (entry.enabled, entry.widget_enabled))
            }
            DisplayEdit::SetAlias { alias, .. } => {
                if alias
                    .as_deref()
                    .is_some_and(|value| !valid_label(value, 20))
                {
                    return Err("DISPLAY_ALIAS_INVALID");
                }
                let entry = &mut self.items[index];
                if entry.alias == *alias {
                    return Ok(false);
                }
                entry.alias.clone_from(alias);
                Ok(true)
            }
            DisplayEdit::SetShortAlias { short_alias, .. } => {
                let normalized = short_alias
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned);
                if normalized
                    .as_deref()
                    .is_some_and(|value| !valid_label(value, 20))
                {
                    return Err("DISPLAY_SHORT_ALIAS_INVALID");
                }
                let entry = &mut self.items[index];
                if entry.short_alias == normalized {
                    return Ok(false);
                }
                entry.short_alias = normalized;
                Ok(true)
            }
            DisplayEdit::MoveAccount { .. } => unreachable!(),
        }
    }
}

pub struct ResolvedDisplayItem<'a> {
    pub item: &'a DisplayItem,
    pub selection: &'a DisplayEntry,
    pub snapshot: &'a QuotaSnapshot,
    pub windows: [Option<&'a Meter>; 3],
    pub scalar: Option<&'a Meter>,
}

impl ResolvedDisplayItem<'_> {
    pub fn label(&self, compact: bool) -> &str {
        if compact {
            self.selection
                .short_alias
                .as_deref()
                .or(self.selection.alias.as_deref())
                .or(self.item.short_label.as_deref())
                .unwrap_or(&self.item.label)
        } else {
            self.selection
                .alias
                .as_deref()
                .unwrap_or(&self.item.label)
        }
    }

    pub fn visible_in_widget(&self) -> bool {
        self.selection.enabled && self.selection.widget_enabled
    }

    pub fn meters(&self) -> impl Iterator<Item = &Meter> {
        self.windows.into_iter().flatten().chain(self.scalar)
    }
}

pub fn resolve_display_items<'a>(
    snapshots: &'a [QuotaSnapshot],
    catalog: &'a DisplayCatalog,
    config: &'a DisplayConfig,
) -> Vec<ResolvedDisplayItem<'a>> {
    let snapshots: HashMap<_, _> = snapshots
        .iter()
        .map(|s| (s.account.id.as_str(), s))
        .collect();
    let items: HashMap<_, _> = catalog.items.iter().map(|item| (&item.id, item)).collect();
    config
        .items
        .iter()
        .filter_map(|selection| {
            let item = *items.get(&selection.id)?;
            let snapshot = *snapshots.get(item.id.account_id())?;
            let find = |id: &str, balance| {
                snapshot
                    .meters
                    .iter()
                    .find(|meter| meter.id == id && (meter.kind == MeterKind::Balance) == balance)
            };
            let mut windows = [None; 3];
            let mut scalar = None;
            match &item.metric {
                DisplayMetric::Group { group } => {
                    windows = WindowKey::ALL.map(|key| {
                        group
                            .windows
                            .get(&key)
                            .and_then(|binding| find(&binding.meter_id, false))
                    });
                }
                DisplayMetric::Balance { meter_id } => scalar = find(meter_id, true),
                DisplayMetric::Other { meter_id } => scalar = find(meter_id, false),
            }
            Some(ResolvedDisplayItem {
                item,
                selection,
                snapshot,
                windows,
                scalar,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Account, Source, Status};

    fn sample_snapshot(id: &str, alias: &str) -> QuotaSnapshot {
        QuotaSnapshot {
            schema_version: 1,
            revision: 1,
            account: Account {
                id: id.into(),
                alias: alias.into(),
                name: alias.into(),
                provider: "codex".into(),
            },
            source: Source::Live,
            status: Status::Healthy,
            observed_at: Some(chrono::Utc::now()),
            attempted_at: Some(chrono::Utc::now()),
            retry_at: None,
            problem: None,
            meters: Vec::new(),
            model_usage: Vec::new(),
        }
    }

    #[test]
    fn short_alias_overrides_compact_label_without_altering_full_label() {
        let id = DisplayItemId::group("codex-local", "main");
        let catalog = DisplayCatalog::new(vec![DisplayItem {
            id: id.clone(),
            label: "Work Codex".into(),
            short_label: Some("CX".into()),
            default_enabled: true,
            metric: DisplayMetric::Group {
                group: DisplayGroup {
                    windows: BTreeMap::new(),
                },
            },
        }]);
        let mut config = DisplayConfig::default();
        config.reconcile(&catalog);
        let snapshots = [sample_snapshot("codex-local", "Work Codex")];

        // Default compact falls back to item.short_label ("CX"), full uses item.label ("Work Codex").
        let rows = resolve_display_items(&snapshots, &catalog, &config);
        assert_eq!(rows[0].label(true), "CX");
        assert_eq!(rows[0].label(false), "Work Codex");

        // SetShortAlias overrides compact only; full stays untouched.
        assert!(config
            .apply(&DisplayEdit::SetShortAlias {
                item: id.clone(),
                short_alias: Some("  CX-Pro  ".into()),
            })
            .unwrap());
        assert!(!config
            .apply(&DisplayEdit::SetShortAlias {
                item: id.clone(),
                short_alias: Some("CX-Pro".into()),
            })
            .unwrap());
        config.validate().unwrap();
        let rows = resolve_display_items(&snapshots, &catalog, &config);
        assert_eq!(rows[0].label(true), "CX-Pro");
        assert_eq!(rows[0].label(false), "Work Codex");

        // Setting alias changes full label while explicit short_alias still wins for compact.
        assert!(config
            .apply(&DisplayEdit::SetAlias {
                item: id.clone(),
                alias: Some("Overview Nick".into()),
            })
            .unwrap());
        let rows = resolve_display_items(&snapshots, &catalog, &config);
        assert_eq!(rows[0].label(true), "CX-Pro");
        assert_eq!(rows[0].label(false), "Overview Nick");

        // Empty / whitespace SetShortAlias clears back to fallback (alias -> short_label -> label).
        assert!(config
            .apply(&DisplayEdit::SetShortAlias {
                item: id.clone(),
                short_alias: Some("   ".into()),
            })
            .unwrap());
        let rows = resolve_display_items(&snapshots, &catalog, &config);
        assert_eq!(rows[0].label(true), "Overview Nick");
        assert!(config
            .apply(&DisplayEdit::SetAlias {
                item: id.clone(),
                alias: None,
            })
            .unwrap());
        let rows = resolve_display_items(&snapshots, &catalog, &config);
        assert_eq!(rows[0].label(true), "CX");
        assert_eq!(rows[0].label(false), "Work Codex");

        // Validation rejects > 20 chars or control characters.
        assert_eq!(
            config.apply(&DisplayEdit::SetShortAlias {
                item: id.clone(),
                short_alias: Some("a".repeat(21)),
            }),
            Err("DISPLAY_SHORT_ALIAS_INVALID")
        );
        assert_eq!(
            config.apply(&DisplayEdit::SetShortAlias {
                item: id.clone(),
                short_alias: Some("bad\nshort".into()),
            }),
            Err("DISPLAY_SHORT_ALIAS_INVALID")
        );

        // Backward-compatible deserialization of legacy DisplayConfig JSON without shortAlias.
        let legacy_json = r#"{"version":1,"revision":1,"items":[{"id":"display:codex-local:main","enabled":true,"widgetEnabled":true}]}"#;
        let parsed: DisplayConfig = serde_json::from_str(legacy_json).unwrap();
        parsed.validate().unwrap();
        assert_eq!(parsed.items[0].short_alias, None);
    }

    #[test]
    fn move_account_reorders_multi_group_entries_atomically_and_preserves_intra_order() {
        let mk_group = |acct: &str, group: &str| DisplayItem {
            id: DisplayItemId::group(acct, group),
            label: format!("{acct} {group}"),
            short_label: None,
            default_enabled: true,
            metric: DisplayMetric::Group {
                group: DisplayGroup {
                    windows: BTreeMap::new(),
                },
            },
        };
        let mk_bal = |acct: &str, meter: &str| DisplayItem {
            id: DisplayItemId::meter(acct, ScalarKind::Balance, meter),
            label: format!("{acct} {meter}"),
            short_label: None,
            default_enabled: false,
            metric: DisplayMetric::Balance {
                meter_id: meter.into(),
            },
        };
        let catalog = DisplayCatalog::new(vec![
            mk_group("codex-local", "main"),
            mk_bal("codex-local", "credits"),
            mk_group("antigravity-local", "gemini"),
            mk_group("antigravity-local", "others"),
            mk_group("opendesign-local", "main"),
        ]);
        let mut config = DisplayConfig::default();
        config.reconcile(&catalog);
        let ids = |cfg: &DisplayConfig| -> Vec<String> {
            cfg.items.iter().map(|e| e.id.as_str().to_owned()).collect()
        };

        // Move antigravity-local before codex-local: both gemini & others move together in order.
        assert!(config
            .apply(&DisplayEdit::MoveAccount {
                account_id: "antigravity-local".into(),
                anchor_account_id: "codex-local".into(),
                placement: Placement::Before,
            })
            .unwrap());
        assert_eq!(
            ids(&config),
            vec![
                "display:antigravity-local:gemini",
                "display:antigravity-local:others",
                "display:codex-local:main",
                "display:codex-local:balance:credits",
                "display:opendesign-local:main",
            ]
        );

        // Repeating the exact same move is a no-op (returns Ok(false)).
        assert!(!config
            .apply(&DisplayEdit::MoveAccount {
                account_id: "antigravity-local".into(),
                anchor_account_id: "codex-local".into(),
                placement: Placement::Before,
            })
            .unwrap());

        // Move codex-local after opendesign-local: main + credits stay contiguous.
        assert!(config
            .apply(&DisplayEdit::MoveAccount {
                account_id: "codex-local".into(),
                anchor_account_id: "opendesign-local".into(),
                placement: Placement::After,
            })
            .unwrap());
        assert_eq!(
            ids(&config),
            vec![
                "display:antigravity-local:gemini",
                "display:antigravity-local:others",
                "display:opendesign-local:main",
                "display:codex-local:main",
                "display:codex-local:balance:credits",
            ]
        );

        // Self-anchor is a no-op; missing account or anchor returns expected errors.
        assert!(!config
            .apply(&DisplayEdit::MoveAccount {
                account_id: "codex-local".into(),
                anchor_account_id: "codex-local".into(),
                placement: Placement::After,
            })
            .unwrap());
        assert_eq!(
            config.apply(&DisplayEdit::MoveAccount {
                account_id: "missing".into(),
                anchor_account_id: "codex-local".into(),
                placement: Placement::Before,
            }),
            Err("DISPLAY_ITEM_NOT_FOUND")
        );
        assert_eq!(
            config.apply(&DisplayEdit::MoveAccount {
                account_id: "codex-local".into(),
                anchor_account_id: "missing".into(),
                placement: Placement::Before,
            }),
            Err("DISPLAY_ANCHOR_NOT_FOUND")
        );
    }
}
