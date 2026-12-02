use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt,
    str::FromStr,
};

use serde::{Deserialize, Serialize};

use crate::{valid_id, validation::MAX_REVISION, Meter, MeterKind, QuotaSnapshot};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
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
    SetEnabled {
        item: DisplayItemId,
        scope: DisplayScope,
        enabled: bool,
    },
    SetAlias {
        item: DisplayItemId,
        alias: Option<String>,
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
        let item_id = match edit {
            DisplayEdit::Move { item, .. }
            | DisplayEdit::SetEnabled { item, .. }
            | DisplayEdit::SetAlias { item, .. } => item,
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
        self.selection.alias.as_deref().unwrap_or_else(|| {
            if compact {
                self.item.short_label.as_deref().unwrap_or(&self.item.label)
            } else {
                &self.item.label
            }
        })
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
