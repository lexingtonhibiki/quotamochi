use std::{fs::File, io::Read, path::Path};

use chrono::Utc;
use quota_core::{
    config::AccountConfig,
    display::{DisplayCatalog, DisplayConfig, DisplayEdit, LegacyWidgetSelection},
    QuotaSnapshot,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde::Deserialize;

use crate::{
    clear_snapshots, db, decode, encode, put_config, put_snapshot, table_exists, validate_config,
    Result, Storage,
};

pub struct AccountEdit<'a> {
    pub previous: Option<&'a AccountConfig>,
    pub candidate: &'a AccountConfig,
    pub observation: Option<&'a QuotaSnapshot>,
    pub catalog: &'a DisplayCatalog,
    pub display_edits: &'a [DisplayEdit],
    pub reset_history: bool,
}

impl Storage {
    pub fn edit_account_and_display(
        &mut self,
        expected_revision: Option<u64>,
        edit: AccountEdit<'_>,
        dry_run: bool,
    ) -> Result<(DisplayConfig, bool)> {
        validate_config(edit.candidate)?;
        edit.catalog.validate()?;
        let account_id = &edit.candidate.account.id;
        if let Some(observation) = edit.observation {
            observation.validate()?;
            if observation.account.id != *account_id
                || observation.account.provider != edit.candidate.account.provider
            {
                return Err("ACCOUNT_OBSERVATION_MISMATCH".into());
            }
        }
        let transaction = db(self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate))?;
        let mut display = read_config(&transaction)?.unwrap_or_else(|| DisplayConfig {
            legacy_widget: legacy_widget(&self.profile_dir),
            ..DisplayConfig::default()
        });
        if expected_revision.is_some_and(|expected| expected != display.revision) {
            return Err("DISPLAY_REVISION_CONFLICT".into());
        }
        let stored: Option<String> = db(transaction
            .query_row(
                "SELECT json FROM account_configs WHERE account_id=?1",
                [account_id],
                |row| row.get(0),
            )
            .optional())?;
        let stored = stored.as_deref().map(decode::<AccountConfig>).transpose()?;
        let stored_json = stored.as_ref().map(encode).transpose()?;
        if stored_json != edit.previous.map(encode).transpose()? {
            return Err(if edit.previous.is_none() {
                "ACCOUNT_ALREADY_EXISTS"
            } else {
                "ACCOUNT_CONFLICT"
            }
            .into());
        }
        let candidate_json = encode(edit.candidate)?;
        let account_changed = stored_json.as_deref() != Some(candidate_json.as_str());
        let mut display_changed = display.reconcile(edit.catalog);
        for display_edit in edit.display_edits {
            display_changed |= display.apply(display_edit)?;
        }
        let changed = account_changed || display_changed || edit.observation.is_some() || edit.reset_history;
        if changed {
            display.next_revision()?;
        }
        if changed && !dry_run {
            if account_changed {
                put_config(&transaction, edit.candidate)?;
            }
            let rebind = stored.as_ref().is_none_or(|before| {
                before.credential != edit.candidate.credential
                    || before.harness != edit.candidate.harness
                    || before.base_url != edit.candidate.base_url
                    || before.cli_path != edit.candidate.cli_path
                    || (!before.enabled && edit.candidate.enabled)
            });
            if rebind || edit.reset_history {
                clear_snapshots(&transaction, account_id)?;
            }
            if let Some(observation) = edit.observation {
                put_snapshot(&transaction, observation, Utc::now())?;
            }
            write_config(&transaction, &display)?;
        }
        db(transaction.commit())?;
        Ok((display, changed))
    }

    pub fn display_config(&self) -> Result<Option<DisplayConfig>> {
        read_config(&self.connection)
    }

    pub fn reconcile_display(&mut self, catalog: &DisplayCatalog) -> Result<DisplayConfig> {
        catalog.validate()?;
        if let Some(mut current) = self.display_config()? {
            if !current.reconcile(catalog) {
                return Ok(current);
            }
        }
        let transaction = db(self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate))?;
        let stored = read_config(&transaction)?;
        let new_profile = stored.is_none();
        let mut config = stored.unwrap_or_else(|| DisplayConfig {
            legacy_widget: legacy_widget(&self.profile_dir),
            ..DisplayConfig::default()
        });
        let changed = config.reconcile(catalog);
        if changed && !new_profile {
            config.next_revision()?;
        }
        if changed || new_profile {
            write_config(&transaction, &config)?;
        }
        db(transaction.commit())?;
        Ok(config)
    }

    pub fn edit_display(
        &mut self,
        expected_revision: Option<u64>,
        edit: &DisplayEdit,
        dry_run: bool,
    ) -> Result<(DisplayConfig, bool)> {
        let transaction = db(self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate))?;
        let mut config = read_config(&transaction)?.ok_or("DISPLAY_CONFIG_NOT_INITIALIZED")?;
        if expected_revision.is_some_and(|expected| expected != config.revision) {
            return Err("DISPLAY_REVISION_CONFLICT".into());
        }
        let changed = config.apply(edit)?;
        if changed {
            config.next_revision()?;
            if !dry_run {
                write_config(&transaction, &config)?;
            }
        }
        db(transaction.commit())?;
        Ok((config, changed))
    }
}

fn read_config(connection: &Connection) -> Result<Option<DisplayConfig>> {
    if !table_exists(connection, "display_config")? {
        return Ok(None);
    }
    let json: Option<String> = db(connection
        .query_row("SELECT json FROM display_config WHERE id=1", [], |row| {
            row.get(0)
        })
        .optional())?;
    json.as_deref()
        .map(|json| {
            let config: DisplayConfig = decode(json)?;
            config.validate()?;
            Ok(config)
        })
        .transpose()
}

fn write_config(connection: &Connection, config: &DisplayConfig) -> Result<()> {
    config.validate()?;
    db(connection.execute(
        "INSERT INTO display_config(id,json) VALUES(1,?1)
         ON CONFLICT(id) DO UPDATE SET json=excluded.json",
        [encode(config)?],
    ))?;
    Ok(())
}

pub(super) fn bump_revision(connection: &Connection) -> Result<()> {
    if let Some(mut config) = read_config(connection)? {
        config.next_revision()?;
        write_config(connection, &config)?;
    }
    Ok(())
}

fn legacy_widget(profile: &Path) -> LegacyWidgetSelection {
    // Only the widget selection is migrated. The native app still validates the complete layout.
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct LegacyLayout {
        version: Option<u8>,
        widget: LegacyWidgetFields,
    }

    #[derive(Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct LegacyWidgetFields {
        accounts: Option<Vec<String>>,
        show_balances: bool,
    }

    impl Default for LegacyWidgetFields {
        fn default() -> Self {
            let defaults = LegacyWidgetSelection::default();
            Self {
                accounts: defaults.accounts,
                show_balances: defaults.show_balances,
            }
        }
    }

    const LAYOUT_LIMIT: usize = 32 * 1024;
    let read = || {
        let mut bytes = Vec::new();
        File::open(profile.join("native-layout.json"))
            .ok()?
            .take(LAYOUT_LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > LAYOUT_LIMIT {
            return None;
        }
        let json = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
        let layout: LegacyLayout = serde_json::from_slice(json).ok()?;
        if layout.version.unwrap_or(1) != 1 {
            return None;
        }
        let selection = LegacyWidgetSelection {
            accounts: layout.widget.accounts,
            show_balances: layout.widget.show_balances,
        };
        selection.validate().ok()?;
        Some(selection)
    };
    read().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, fs, sync::Barrier, thread};

    use quota_core::display::{
        DisplayGroup, DisplayItem, DisplayItemId, DisplayMetric, DisplayScope, Placement,
        ScalarKind,
    };

    use super::*;

    fn group(account: &str, group: &str) -> DisplayItem {
        DisplayItem {
            id: DisplayItemId::group(account, group),
            label: format!("{account} {group}"),
            short_label: None,
            default_enabled: true,
            metric: DisplayMetric::Group {
                group: DisplayGroup {
                    windows: BTreeMap::new(),
                },
            },
        }
    }

    fn balance(account: &str, meter: &str, default_enabled: bool) -> DisplayItem {
        DisplayItem {
            id: DisplayItemId::meter(account, ScalarKind::Balance, meter),
            label: meter.into(),
            short_label: None,
            default_enabled,
            metric: DisplayMetric::Balance {
                meter_id: meter.into(),
            },
        }
    }

    fn catalog() -> DisplayCatalog {
        DisplayCatalog::new(vec![
            group("cx", "main"),
            balance("cx", "credits", false),
            group("od", "main"),
            group("agy", "gemini"),
            group("agy", "others"),
            balance("ds", "balance-usd", true),
        ])
    }

    fn move_codex() -> DisplayEdit {
        DisplayEdit::Move {
            item: DisplayItemId::group("cx", "main"),
            anchor: DisplayItemId::group("od", "main"),
            placement: Placement::After,
        }
    }

    #[test]
    fn v1_database_migrates_once_with_existing_widget_selection() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let original = Storage::open(path).unwrap();
        original
            .save_window_prefs(&quota_core::config::WindowPrefs::default())
            .unwrap();
        original
            .connection
            .execute_batch("DROP TABLE display_config;")
            .unwrap();
        drop(original);
        fs::write(
            path.join("native-layout.json"),
            r#"{"version":1,"widget":{"accounts":["agy","cx"],"showBalances":false,"width":347}}"#,
        )
        .unwrap();
        let mut storage = Storage::open(path).unwrap();
        assert!(storage.window_prefs().unwrap().is_some());
        let migrated = storage.reconcile_display(&catalog()).unwrap();
        let widgets: Vec<_> = migrated
            .items
            .iter()
            .filter(|i| i.enabled && i.widget_enabled)
            .map(|i| i.id.as_str())
            .collect();
        assert_eq!(
            widgets,
            [
                "display:cx:main",
                "display:agy:gemini",
                "display:agy:others"
            ]
        );
        assert!(migrated.items[2].enabled); // Legacy widget filtering leaves overview access.
        assert!(!migrated.items[5].enabled);
        assert_eq!(migrated.revision, 1);

        fs::write(
            path.join("native-layout.json"),
            r#"{"version":1,"widget":{"accounts":null,"showBalances":true}}"#,
        )
        .unwrap();
        drop(storage);
        let mut reopened = Storage::open(path).unwrap();
        assert_eq!(reopened.reconcile_display(&catalog()).unwrap(), migrated);
    }

    #[test]
    fn configuration_edits_use_compare_and_swap_and_preserve_hidden_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut gui = Storage::open(dir.path()).unwrap();
        let config = gui.reconcile_display(&catalog()).unwrap();
        assert!(config.items[5].enabled);
        let (preview, changed) = gui
            .edit_display(Some(config.revision), &move_codex(), true)
            .unwrap();
        assert!(changed);
        assert_eq!(preview.revision, config.revision + 1);
        assert_eq!(gui.display_config().unwrap(), Some(config.clone()));

        let barrier = Barrier::new(2);
        let results = thread::scope(|scope| {
            let db_path = dir.path();
            let first = scope.spawn(|| {
                let mut database = Storage::open(db_path).unwrap();
                barrier.wait();
                database.edit_display(Some(config.revision), &move_codex(), false)
            });
            let second = scope.spawn(|| {
                let mut database = Storage::open(db_path).unwrap();
                barrier.wait();
                database.edit_display(
                    Some(config.revision),
                    &DisplayEdit::SetEnabled {
                        item: DisplayItemId::group("agy", "others"),
                        scope: DisplayScope::Global,
                        enabled: false,
                    },
                    false,
                )
            });
            [first.join().unwrap(), second.join().unwrap()]
        });
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        assert!(results.iter().any(|result| result
            .as_ref()
            .err()
            .is_some_and(|e| e == "DISPLAY_REVISION_CONFLICT")));

        let latest = gui.display_config().unwrap().unwrap();
        assert_eq!(latest.revision, config.revision + 1);
        let (moved, _) = gui
            .edit_display(Some(latest.revision), &move_codex(), false)
            .unwrap();
        let ids: Vec<_> = moved
            .items
            .iter()
            .take(3)
            .map(|entry| entry.id.as_str())
            .collect();
        assert_eq!(
            ids,
            [
                "display:cx:balance:credits",
                "display:od:main",
                "display:cx:main"
            ]
        );
        let reopened = Storage::open(dir.path()).unwrap();
        assert_eq!(reopened.display_config().unwrap(), Some(moved));
    }

    #[test]
    fn failed_write_rolls_back_the_revision_and_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut storage = Storage::open(dir.path()).unwrap();
        let original = storage.reconcile_display(&catalog()).unwrap();
        storage
            .connection
            .execute_batch(
                "CREATE TEMP TRIGGER reject_display BEFORE UPDATE ON display_config
             BEGIN SELECT RAISE(ABORT, 'simulated write failure'); END;",
            )
            .unwrap();
        let error = storage
            .edit_display(Some(original.revision), &move_codex(), false)
            .unwrap_err();
        assert_eq!(error, "quota database error (ConstraintViolation)");
        assert_eq!(storage.display_config().unwrap(), Some(original));
    }

    #[test]
    fn account_edit_applies_short_alias_atomically_and_rolls_back_invalid_edit() {
        use quota_core::{config::CredentialRef, Account};

        let dir = tempfile::tempdir().unwrap();
        let mut storage = Storage::open(dir.path()).unwrap();
        let candidate = AccountConfig {
            account: Account {
                id: "cx".into(),
                alias: "Work Codex".into(),
                name: "Work Codex".into(),
                provider: "codex".into(),
            },
            enabled: true,
            credential: CredentialRef::LocalCodex,
            harness: None,
            base_url: None,
            cli_path: None,
            poll_seconds: 60,
            ttl_seconds: 600,
        };
        let cat = DisplayCatalog::new(vec![group("cx", "main")]);
        let item_id = DisplayItemId::group("cx", "main");
        let set_short = [DisplayEdit::SetShortAlias {
            item: item_id.clone(),
            short_alias: Some("CX-Work".into()),
        }];

        let (display, changed) = storage
            .edit_account_and_display(
                None,
                AccountEdit {
                    previous: None,
                    candidate: &candidate,
                    observation: None,
                    catalog: &cat,
                    display_edits: &set_short,
                    reset_history: false,
                },
                false,
            )
            .unwrap();
        assert!(changed);
        assert_eq!(display.revision, 2);
        assert_eq!(display.items[0].short_alias.as_deref(), Some("CX-Work"));
        assert_eq!(storage.display_config().unwrap(), Some(display.clone()));

        // Invalid short alias rolls back BOTH account change and display change atomically.
        let mut renamed = candidate.clone();
        renamed.account.alias = "Renamed Codex".into();
        let invalid_short = [DisplayEdit::SetShortAlias {
            item: item_id.clone(),
            short_alias: Some("x".repeat(21)),
        }];
        let err = storage
            .edit_account_and_display(
                Some(display.revision),
                AccountEdit {
                    previous: Some(&candidate),
                    candidate: &renamed,
                    observation: None,
                    catalog: &cat,
                    display_edits: &invalid_short,
                    reset_history: false,
                },
                false,
            )
            .unwrap_err();
        assert_eq!(err, "DISPLAY_SHORT_ALIAS_INVALID");
        assert_eq!(storage.account_configs().unwrap()[0].account.alias, "Work Codex");
        assert_eq!(storage.display_config().unwrap(), Some(display.clone()));

        // Clearing short_alias without changing account commits cleanly in one revision bump.
        let clear_short = [DisplayEdit::SetShortAlias {
            item: item_id,
            short_alias: Some("".into()),
        }];
        let (cleared, changed) = storage
            .edit_account_and_display(
                Some(display.revision),
                AccountEdit {
                    previous: Some(&candidate),
                    candidate: &candidate,
                    observation: None,
                    catalog: &cat,
                    display_edits: &clear_short,
                    reset_history: false,
                },
                false,
            )
            .unwrap();
        assert!(changed);
        assert_eq!(cleared.revision, display.revision + 1);
        assert_eq!(cleared.items[0].short_alias, None);
    }
}
