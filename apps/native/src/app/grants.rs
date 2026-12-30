use super::*;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufReader, ErrorKind},
    os::windows::fs::MetadataExt,
};

use chrono::{DateTime, Local, NaiveDate, TimeDelta, TimeZone};
use quota_core::{
    credits::{
        self, CreditPoolSnapshot, CreditPoolStore, CreditReaderOk, CreditReaderOutcome,
        CreditReaderRequest, LotExpiry, PoolSyncConfig, PoolSyncState, PoolSyncStatus,
        StoredCreditPool, CREDIT_POOL_SCHEMA_VERSION, CREDIT_STALE_AGE_SECS,
        OPENAI_CREDITS_POOL_ID, TRAE_AI_POOL_ID, TRAE_CN_POOL_ID, WORKBUDDY_AI_POOL_ID,
        WORKBUDDY_CN_POOL_ID,
    },
    dashboard::{CreditPoolView, ManualCreditLotInput, OpenaiGrant},
};
use quota_win::web::{self as pipe, HostJob};
use serde::Deserialize;

const STORE_FILE: &str = "credit-pools.json";
const LEGACY_PREFS: &str = "openai-sync.json";
const LEGACY_CACHE: &str = "openai-grant.json";
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
const FILE_ATTRIBUTE_READONLY: u32 = 0x0000_0001;
const DISCONNECT_REMOVE_ATTEMPTS: usize = 12;
const DISCONNECT_REMOVE_RETRY_MS: u64 = 100;

#[derive(Deserialize)]
struct LegacyOptions {
    #[serde(default)]
    enabled: bool,
    #[serde(default = "default_true")]
    widget: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Default)]
pub(super) struct PoolRuntime {
    pub state: PoolSyncState,
    pub prior_status: Option<PoolSyncStatus>,
    pub job: Option<HostJob>,
    pub generation: u64,
    pub next: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Sync {
    pub store: CreditPoolStore,
    pub runtimes: BTreeMap<String, PoolRuntime>,
    pub workbuddy_intl: bool,
    last_evaluated_date: Option<NaiveDate>,
    next_freshness_at: Option<DateTime<Utc>>,
}

/// Strictly checks directory existence (`%USERPROFILE%\.workbuddy-ai`) with zero file or secret reads.
fn detect_workbuddy_intl() -> bool {
    std::env::var_os("USERPROFILE")
        .map(|home| PathBuf::from(home).join(".workbuddy-ai").is_dir())
        .unwrap_or(false)
}

fn default_region_for(pool_id: &str) -> Option<String> {
    match pool_id {
        WORKBUDDY_AI_POOL_ID | TRAE_AI_POOL_ID => Some("intl".into()),
        WORKBUDDY_CN_POOL_ID | TRAE_CN_POOL_ID => Some("cn".into()),
        _ => None,
    }
}

fn default_tz_offset_for(pool_id: &str) -> Option<i32> {
    match pool_id {
        WORKBUDDY_CN_POOL_ID | TRAE_CN_POOL_ID => Some(480),
        _ => None,
    }
}

fn default_config_for(pool_id: &str) -> PoolSyncConfig {
    PoolSyncConfig {
        enabled: false,
        widget: true,
        region: default_region_for(pool_id),
    }
}

fn min_time<T: Ord>(current: Option<T>, candidate: T) -> Option<T> {
    Some(match current {
        Some(existing) => existing.min(candidate),
        None => candidate,
    })
}

fn next_harness_delay(
    poll_seconds: u64,
    status: PoolSyncStatus,
    failures: u8,
    recorded_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    startup: bool,
) -> Option<Duration> {
    if status == PoolSyncStatus::AuthRequired {
        return None;
    }
    let interval = poll_seconds.max(credits::MIN_CUSTOM_POOL_POLL_SECONDS);
    if startup {
        if let Some(at) = recorded_at {
            let age = now.signed_duration_since(at).num_seconds();
            if (0..interval as i64).contains(&age) {
                let wait = ((interval as i64 - age) as u64).clamp(5, interval);
                return Some(Duration::from_secs(wait));
            }
        }
        return Some(Duration::from_secs(5));
    }
    match status {
        PoolSyncStatus::AuthRequired => None,
        PoolSyncStatus::Offline | PoolSyncStatus::ParseError => {
            let shift = u32::from(failures.saturating_sub(1).min(2));
            let cap = 3600u64.max(interval);
            let secs = interval.saturating_mul(1u64 << shift).min(cap);
            Some(Duration::from_secs(secs))
        }
        PoolSyncStatus::Idle | PoolSyncStatus::Synced | PoolSyncStatus::Cancelled => {
            Some(Duration::from_secs(interval))
        }
    }
}

fn next_delay_for_spec(
    spec: &credits::ResolvedPoolSpec,
    status: PoolSyncStatus,
    failures: u8,
    recorded_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    startup: bool,
) -> Option<Duration> {
    if spec.harness.is_some() {
        next_harness_delay(spec.poll_seconds, status, failures, recorded_at, now, startup)
    } else if spec.supports_web_sync {
        credits::next_sync_delay(status, failures, recorded_at, now, startup)
    } else {
        None
    }
}

fn save_store(dir: &Path, store: &CreditPoolStore) -> Result<(), String> {
    write_atomic(&dir.join(STORE_FILE), |file| {
        serde_json::to_writer_pretty(file, store).map_err(io::Error::other)
    })
    .map_err(|_| i18n::text("无法保存积分池设置。", "Could not save credit pool settings.").to_owned())
}

fn demo_blocked_error() -> String {
    i18n::text(
        "演示模式下已暂停积分池同步与修改，请先退出演示。",
        "Credit pool sync and edits are paused in Demo mode. Exit Demo first.",
    )
    .to_owned()
}

fn unknown_pool_error() -> String {
    i18n::text("未找到此积分池。", "Unknown credit pool.").to_owned()
}

fn manual_validation_error(code: &str) -> String {
    match code {
        "UNKNOWN_CREDIT_POOL" => unknown_pool_error(),
        "MISSING_AMOUNT" => i18n::text(
            "请填写剩余额度或至少一条有效批次。",
            "Enter a remaining balance or at least one credit lot.",
        )
        .to_owned(),
        "INVALID_POOL_TOTAL" | "INVALID_LOT_AMOUNT" => i18n::text(
            "请检查总额与余额，剩余额度不能大于总额。",
            "Check total and remaining amounts; remaining cannot exceed total.",
        )
        .to_owned(),
        "INVALID_LOT_DATES" | "INVALID_LOT_EXPIRY" | "INVALID_TZ_OFFSET" => i18n::text(
            "批次有效期无效，请检查到期日期设置。",
            "Invalid lot expiry. Check the expiration date settings.",
        )
        .to_owned(),
        _ => i18n::text(
            "积分记录无效，请检查输入内容。",
            "Invalid credit pool record. Please check your input.",
        )
        .to_owned(),
    }
}

impl Sync {
    pub fn load(dir: &Path, model: &mut Model) -> Self {
        Self::load_at(
            dir,
            model,
            detect_workbuddy_intl(),
            Utc::now(),
            Local::now().date_naive(),
            Instant::now(),
        )
    }

    fn load_at(
        dir: &Path,
        model: &mut Model,
        workbuddy_intl: bool,
        now: DateTime<Utc>,
        local_today: NaiveDate,
        now_inst: Instant,
    ) -> Self {
        let mut store: CreditPoolStore = fs::read(dir.join(STORE_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<CreditPoolStore>(&bytes).ok())
            .filter(|s| s.schema_version == CREDIT_POOL_SCHEMA_VERSION)
            .unwrap_or_default();

        for stored in store.pools.values_mut() {
            if stored.snapshot.as_ref().is_some_and(|snap| !snap.valid()) {
                stored.snapshot = None;
            }
        }

        // Zero-loss legacy migration: hydrate openai-grant.json + openai-sync.json
        // when openai-credits is absent, preserving openai-browser/ verbatim.
        if !store.pools.contains_key(OPENAI_CREDITS_POOL_ID) {
            let legacy_opts = fs::read(dir.join(LEGACY_PREFS))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<LegacyOptions>(&bytes).ok());
            let legacy_grant = fs::read(dir.join(LEGACY_CACHE))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<OpenaiGrant>(&bytes).ok())
                .filter(OpenaiGrant::valid);
            credits::hydrate_legacy_openai(
                &mut store,
                legacy_grant,
                legacy_opts.as_ref().map(|opts| opts.enabled),
                legacy_opts.as_ref().map(|opts| opts.widget),
            );
        }

        let mut runtimes = BTreeMap::new();
        for (pool_id, stored) in &store.pools {
            let Some(spec) = credits::resolve_pool_spec(pool_id, &store) else {
                continue;
            };
            if stored.config.enabled && (spec.supports_web_sync || spec.harness.is_some()) {
                let recorded_at = stored.snapshot.as_ref().map(|snap| snap.recorded_at);
                let next = next_delay_for_spec(
                    &spec,
                    PoolSyncStatus::Idle,
                    0,
                    recorded_at,
                    now,
                    true,
                )
                .map(|delay| now_inst + delay);
                runtimes.insert(
                    pool_id.clone(),
                    PoolRuntime {
                        next,
                        ..PoolRuntime::default()
                    },
                );
            }
        }

        let mut sync = Self {
            store,
            runtimes,
            workbuddy_intl,
            last_evaluated_date: None,
            next_freshness_at: None,
        };
        sync.refresh_model(model, now, local_today);
        sync
    }

    pub fn ordered_pool_ids(&self) -> Vec<String> {
        let wb_ai_recorded = self
            .store
            .pools
            .get(WORKBUDDY_AI_POOL_ID)
            .is_some_and(|p| p.snapshot.is_some());
        let wb_cn_recorded = self
            .store
            .pools
            .get(WORKBUDDY_CN_POOL_ID)
            .is_some_and(|p| p.snapshot.is_some());
        let prefer_wb_intl = if wb_ai_recorded != wb_cn_recorded {
            wb_ai_recorded
        } else {
            self.workbuddy_intl
        };

        let trae_ai_recorded = self
            .store
            .pools
            .get(TRAE_AI_POOL_ID)
            .is_some_and(|p| p.snapshot.is_some());
        let trae_cn_recorded = self
            .store
            .pools
            .get(TRAE_CN_POOL_ID)
            .is_some_and(|p| p.snapshot.is_some());
        let prefer_trae_intl = if trae_ai_recorded != trae_cn_recorded {
            trae_ai_recorded
        } else {
            true
        };

        let mut ids = vec![OPENAI_CREDITS_POOL_ID.to_owned()];
        if prefer_wb_intl {
            ids.push(WORKBUDDY_AI_POOL_ID.to_owned());
            ids.push(WORKBUDDY_CN_POOL_ID.to_owned());
        } else {
            ids.push(WORKBUDDY_CN_POOL_ID.to_owned());
            ids.push(WORKBUDDY_AI_POOL_ID.to_owned());
        }
        if prefer_trae_intl {
            ids.push(TRAE_AI_POOL_ID.to_owned());
            ids.push(TRAE_CN_POOL_ID.to_owned());
        } else {
            ids.push(TRAE_CN_POOL_ID.to_owned());
            ids.push(TRAE_AI_POOL_ID.to_owned());
        }

        for id in self.store.pools.keys() {
            if !ids.iter().any(|existing| existing == id)
                && credits::resolve_pool_spec(id, &self.store).is_some()
            {
                ids.push(id.clone());
            }
        }
        ids
    }

    pub fn build_views(&self, now: DateTime<Utc>, local_today: NaiveDate) -> Vec<CreditPoolView> {
        let default_state = PoolSyncState::default();
        self.ordered_pool_ids()
            .into_iter()
            .filter_map(|pool_id| {
                let spec = credits::resolve_pool_spec(&pool_id, &self.store)?;
                let stored = self.store.pools.get(&pool_id);
                let config = stored
                    .map(|entry| entry.config.clone())
                    .unwrap_or_else(|| default_config_for(&pool_id));
                let snapshot = stored.and_then(|entry| entry.snapshot.as_ref());
                let sync_state = self
                    .runtimes
                    .get(&pool_id)
                    .map(|rt| &rt.state)
                    .unwrap_or(&default_state);
                let evaluated = credits::evaluate_pool_with_spec(
                    &spec,
                    snapshot,
                    Some(sync_state),
                    now,
                    local_today,
                );
                Some(CreditPoolView::from_spec(&spec, evaluated, &config, sync_state))
            })
            .collect()
    }

    pub fn refresh_model(
        &mut self,
        model: &mut Model,
        now: DateTime<Utc>,
        local_today: NaiveDate,
    ) -> bool {
        let views = self.build_views(now, local_today);
        let changed = model.credit_pools != views;
        model.set_credit_pools(views);
        self.last_evaluated_date = Some(local_today);
        self.next_freshness_at = self.compute_next_freshness_at(now, local_today);
        changed
    }

    pub fn matches_generation(&self, pool_id: &str, generation: u64) -> bool {
        self.runtimes
            .get(pool_id)
            .is_some_and(|rt| rt.generation == generation)
    }

    pub fn should_reevaluate(
        &self,
        now: DateTime<Utc>,
        local_today: NaiveDate,
        has_visible_window: bool,
    ) -> bool {
        if self.last_evaluated_date != Some(local_today) {
            return true;
        }
        has_visible_window && self.next_freshness_at.is_some_and(|at| now >= at)
    }

    pub fn next_deadline(
        &self,
        has_visible_window: bool,
        is_demo: bool,
        now: DateTime<Utc>,
        now_inst: Instant,
    ) -> Option<Instant> {
        let mut earliest: Option<Instant> = None;
        for rt in self.runtimes.values() {
            if rt.job.is_some() || rt.state.pending || (has_visible_window && !is_demo) {
                if let Some(at) = rt.next {
                    earliest = min_time(earliest, at);
                }
            }
        }
        if has_visible_window && !is_demo {
            if let Some(at) = self.next_freshness_at {
                if at > now {
                    if let Ok(wait) = (at - now).to_std() {
                        earliest = min_time(earliest, now_inst + wait);
                    }
                }
            }
        }
        earliest
    }

    fn compute_next_freshness_at(
        &self,
        now: DateTime<Utc>,
        local_today: NaiveDate,
    ) -> Option<DateTime<Utc>> {
        let mut earliest: Option<DateTime<Utc>> = None;
        let mut has_date_expiry = false;

        for (pool_id, stored) in &self.store.pools {
            let Some(snap) = &stored.snapshot else {
                continue;
            };
            if snap.automatic {
                let ttl_secs = credits::resolve_pool_spec(pool_id, &self.store)
                    .and_then(|spec| i64::try_from(spec.ttl_seconds).ok())
                    .filter(|&secs| secs > 0)
                    .unwrap_or(CREDIT_STALE_AGE_SECS);
                let stale_at = snap.recorded_at + TimeDelta::seconds(ttl_secs + 1);
                if stale_at > now {
                    earliest = min_time(earliest, stale_at);
                }
            }
            for lot in &snap.lots {
                if lot.remaining_minor == 0 {
                    continue;
                }
                match lot.expiry {
                    LotExpiry::At { at } => {
                        for boundary in [
                            at - TimeDelta::days(7),
                            at - TimeDelta::hours(24),
                            at + TimeDelta::seconds(1),
                        ] {
                            if boundary > now {
                                earliest = min_time(earliest, boundary);
                            }
                        }
                    }
                    LotExpiry::Date { .. } => {
                        has_date_expiry = true;
                    }
                    LotExpiry::Perpetual | LotExpiry::Unknown => {}
                }
            }
        }

        if has_date_expiry {
            if let Some(tomorrow) = local_today.succ_opt() {
                if let Some(naive_midnight) = tomorrow.and_hms_opt(0, 0, 5) {
                    if let Some(local_dt) = Local.from_local_datetime(&naive_midnight).earliest() {
                        let utc_dt = local_dt.with_timezone(&Utc);
                        if utc_dt > now {
                            earliest = min_time(earliest, utc_dt);
                        }
                    }
                }
            }
        }

        earliest
    }

    fn runtime_mut(&mut self, pool_id: &str) -> &mut PoolRuntime {
        self.runtimes.entry(pool_id.to_owned()).or_default()
    }

    fn pool_enabled(&self, pool_id: &str) -> bool {
        self.store
            .pools
            .get(pool_id)
            .is_some_and(|entry| entry.config.enabled)
    }

    fn pool_recorded_at(&self, pool_id: &str) -> Option<DateTime<Utc>> {
        self.store
            .pools
            .get(pool_id)
            .and_then(|entry| entry.snapshot.as_ref())
            .map(|snap| snap.recorded_at)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_outcome(
        &mut self,
        dir: &Path,
        model: &mut Model,
        pool_id: &str,
        outcome: CreditReaderOutcome,
        now: DateTime<Utc>,
        local_today: NaiveDate,
        now_inst: Instant,
    ) {
        let enabled = self.pool_enabled(pool_id);
        let prior_auth = self
            .runtimes
            .get_mut(pool_id)
            .and_then(|rt| rt.prior_status.take())
            == Some(PoolSyncStatus::AuthRequired);

        if let Some(rt) = self.runtimes.get_mut(pool_id) {
            rt.job = None;
            rt.state.pending = false;
        }

        match outcome {
            CreditReaderOutcome::Ok {
                organization,
                total_minor,
                remaining_minor,
                lots,
            } => {
                let data = CreditReaderOk {
                    organization,
                    total_minor,
                    remaining_minor,
                    lots,
                };
                let aggregated = credits::resolve_pool_spec(pool_id, &self.store)
                    .ok_or("UNKNOWN_CREDIT_POOL")
                    .and_then(|spec| credits::aggregate_reader_ok_for(&spec, &data, now));
                match aggregated {
                    Ok(snapshot) => {
                        let entry = self
                            .store
                            .pools
                            .entry(pool_id.to_owned())
                            .or_insert_with(|| StoredCreditPool {
                                config: default_config_for(pool_id),
                                definition: None,
                                snapshot: None,
                            });
                        let previous_snap = entry.snapshot.clone();
                        let previous_enabled = entry.config.enabled;
                        entry.snapshot = Some(snapshot);
                        entry.config.enabled = true;

                        match save_store(dir, &self.store) {
                            Ok(()) => {
                                let rt = self.runtime_mut(pool_id);
                                rt.state.status = PoolSyncStatus::Synced;
                                rt.state.consecutive_failures = 0;
                                rt.state.error = None;
                                rt.state.last_attempt_at = Some(now);
                                rt.next = credits::next_sync_delay(
                                    PoolSyncStatus::Synced,
                                    0,
                                    Some(now),
                                    now,
                                    false,
                                )
                                .map(|delay| now_inst + delay);
                            }
                            Err(err) => {
                                if let Some(entry) = self.store.pools.get_mut(pool_id) {
                                    entry.snapshot = previous_snap;
                                    entry.config.enabled = previous_enabled;
                                }
                                let rt = self.runtime_mut(pool_id);
                                rt.state.status = PoolSyncStatus::Offline;
                                rt.state.consecutive_failures =
                                    rt.state.consecutive_failures.saturating_add(1);
                                rt.state.error = Some(err);
                                rt.state.last_attempt_at = Some(now);
                                let failures = rt.state.consecutive_failures;
                                let recorded_at = self.pool_recorded_at(pool_id);
                                let rt = self.runtime_mut(pool_id);
                                rt.next = enabled
                                    .then(|| {
                                        credits::next_sync_delay(
                                            PoolSyncStatus::Offline,
                                            failures,
                                            recorded_at,
                                            now,
                                            false,
                                        )
                                    })
                                    .flatten()
                                    .map(|delay| now_inst + delay);
                            }
                        }
                    }
                    Err(_) => {
                        let recorded_at = self.pool_recorded_at(pool_id);
                        let rt = self.runtime_mut(pool_id);
                        rt.state.status = PoolSyncStatus::ParseError;
                        rt.state.consecutive_failures =
                            rt.state.consecutive_failures.saturating_add(1);
                        rt.state.error = Some(
                            i18n::text(
                                "未读到有效赠金表。请重新连接并确认已登录正确组织、可查看赠金表。",
                                "No valid credit grant table found. Reconnect and verify your organization and billing access.",
                            )
                            .to_owned(),
                        );
                        rt.state.last_attempt_at = Some(now);
                        let failures = rt.state.consecutive_failures;
                        rt.next = enabled
                            .then(|| {
                                credits::next_sync_delay(
                                    PoolSyncStatus::ParseError,
                                    failures,
                                    recorded_at,
                                    now,
                                    false,
                                )
                            })
                            .flatten()
                            .map(|delay| now_inst + delay);
                    }
                }
            }
            CreditReaderOutcome::AuthRequired { .. } => {
                let recorded_at = self.pool_recorded_at(pool_id);
                let rt = self.runtime_mut(pool_id);
                rt.state.status = PoolSyncStatus::AuthRequired;
                rt.state.error = Some(
                    i18n::text(
                        "登录已失效，自动同步已暂停。请点击「重新登录」恢复同步。",
                        "Sign-in expired and automatic sync is paused. Click Sign in again to reconnect.",
                    )
                    .to_owned(),
                );
                rt.state.last_attempt_at = Some(now);
                rt.next = credits::next_sync_delay(
                    PoolSyncStatus::AuthRequired,
                    rt.state.consecutive_failures,
                    recorded_at,
                    now,
                    false,
                )
                .map(|delay| now_inst + delay);
            }
            CreditReaderOutcome::Cancelled => {
                let recorded_at = self.pool_recorded_at(pool_id);
                let rt = self.runtime_mut(pool_id);
                rt.state.status = PoolSyncStatus::Cancelled;
                rt.state.error = None;
                rt.next = (enabled && !prior_auth)
                    .then(|| {
                        credits::next_sync_delay(
                            PoolSyncStatus::Cancelled,
                            rt.state.consecutive_failures,
                            recorded_at,
                            now,
                            false,
                        )
                    })
                    .flatten()
                    .map(|delay| now_inst + delay);
            }
            CreditReaderOutcome::Timeout => {
                let recorded_at = self.pool_recorded_at(pool_id);
                let rt = self.runtime_mut(pool_id);
                rt.state.status = PoolSyncStatus::Offline;
                rt.state.consecutive_failures = rt.state.consecutive_failures.saturating_add(1);
                rt.state.error = Some(
                    i18n::text(
                        "读取超时，已保留上次记录，稍后将自动重试。",
                        "Credit sync timed out. Keeping the last reading and will retry later.",
                    )
                    .to_owned(),
                );
                rt.state.last_attempt_at = Some(now);
                let failures = rt.state.consecutive_failures;
                rt.next = enabled
                    .then(|| {
                        credits::next_sync_delay(
                            PoolSyncStatus::Offline,
                            failures,
                            recorded_at,
                            now,
                            false,
                        )
                    })
                    .flatten()
                    .map(|delay| now_inst + delay);
            }
            CreditReaderOutcome::NetworkError { .. } => {
                let recorded_at = self.pool_recorded_at(pool_id);
                let rt = self.runtime_mut(pool_id);
                rt.state.status = PoolSyncStatus::Offline;
                rt.state.consecutive_failures = rt.state.consecutive_failures.saturating_add(1);
                rt.state.error = Some(
                    i18n::text(
                        "暂时无法连接官方页面，已保留上次记录，稍后将自动重试。",
                        "Could not reach the official billing page. Keeping the last reading and will retry later.",
                    )
                    .to_owned(),
                );
                rt.state.last_attempt_at = Some(now);
                let failures = rt.state.consecutive_failures;
                rt.next = enabled
                    .then(|| {
                        credits::next_sync_delay(
                            PoolSyncStatus::Offline,
                            failures,
                            recorded_at,
                            now,
                            false,
                        )
                    })
                    .flatten()
                    .map(|delay| now_inst + delay);
            }
            CreditReaderOutcome::ParseError { .. } => {
                let recorded_at = self.pool_recorded_at(pool_id);
                let rt = self.runtime_mut(pool_id);
                rt.state.status = PoolSyncStatus::ParseError;
                rt.state.consecutive_failures = rt.state.consecutive_failures.saturating_add(1);
                rt.state.error = Some(
                    i18n::text(
                        "未读到赠金表。请重新连接并确认已登录正确组织、可查看赠金表。",
                        "No credit grant table found. Reconnect and verify your organization and billing access.",
                    )
                    .to_owned(),
                );
                rt.state.last_attempt_at = Some(now);
                let failures = rt.state.consecutive_failures;
                rt.next = enabled
                    .then(|| {
                        credits::next_sync_delay(
                            PoolSyncStatus::ParseError,
                            failures,
                            recorded_at,
                            now,
                            false,
                        )
                    })
                    .flatten()
                    .map(|delay| now_inst + delay);
            }
        }

        self.refresh_model(model, now, local_today);
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_harness_outcome(
        &mut self,
        dir: &Path,
        model: &mut Model,
        pool_id: &str,
        outcome: Result<CreditPoolSnapshot, &'static str>,
        now: DateTime<Utc>,
        local_today: NaiveDate,
        now_inst: Instant,
    ) {
        let Some(spec) = credits::resolve_pool_spec(pool_id, &self.store) else {
            return;
        };
        let enabled = self.pool_enabled(pool_id);
        if let Some(rt) = self.runtimes.get_mut(pool_id) {
            rt.job = None;
            rt.state.pending = false;
            rt.prior_status = None;
        }

        match outcome {
            Ok(snapshot) if snapshot.valid() && snapshot.pool_id == pool_id => {
                let previous_snap = self
                    .store
                    .pools
                    .get(pool_id)
                    .and_then(|entry| entry.snapshot.clone());
                let entry = self
                    .store
                    .pools
                    .entry(pool_id.to_owned())
                    .or_insert_with(|| StoredCreditPool {
                        config: default_config_for(pool_id),
                        definition: None,
                        snapshot: None,
                    });
                entry.snapshot = Some(snapshot);

                match save_store(dir, &self.store) {
                    Ok(()) => {
                        let rt = self.runtime_mut(pool_id);
                        rt.state.status = PoolSyncStatus::Synced;
                        rt.state.consecutive_failures = 0;
                        rt.state.error = None;
                        rt.state.last_attempt_at = Some(now);
                        rt.next = enabled
                            .then(|| {
                                next_delay_for_spec(
                                    &spec,
                                    PoolSyncStatus::Synced,
                                    0,
                                    Some(now),
                                    now,
                                    false,
                                )
                            })
                            .flatten()
                            .map(|delay| now_inst + delay);
                    }
                    Err(err) => {
                        if let Some(entry) = self.store.pools.get_mut(pool_id) {
                            entry.snapshot = previous_snap;
                        }
                        let recorded_at = self.pool_recorded_at(pool_id);
                        let rt = self.runtime_mut(pool_id);
                        rt.state.status = PoolSyncStatus::Offline;
                        rt.state.consecutive_failures =
                            rt.state.consecutive_failures.saturating_add(1);
                        rt.state.error = Some(err);
                        rt.state.last_attempt_at = Some(now);
                        let failures = rt.state.consecutive_failures;
                        rt.next = enabled
                            .then(|| {
                                next_delay_for_spec(
                                    &spec,
                                    PoolSyncStatus::Offline,
                                    failures,
                                    recorded_at,
                                    now,
                                    false,
                                )
                            })
                            .flatten()
                            .map(|delay| now_inst + delay);
                    }
                }
            }
            Ok(_) | Err("invalid_response") => {
                let recorded_at = self.pool_recorded_at(pool_id);
                let rt = self.runtime_mut(pool_id);
                rt.state.status = PoolSyncStatus::ParseError;
                rt.state.consecutive_failures = rt.state.consecutive_failures.saturating_add(1);
                rt.state.error = Some(
                    i18n::text(
                        "Harness 返回的积分数据格式无效，已保留上次记录。",
                        "Custom harness returned invalid credit pool data. Keeping the last reading.",
                    )
                    .to_owned(),
                );
                rt.state.last_attempt_at = Some(now);
                let failures = rt.state.consecutive_failures;
                rt.next = enabled
                    .then(|| {
                        next_delay_for_spec(
                            &spec,
                            PoolSyncStatus::ParseError,
                            failures,
                            recorded_at,
                            now,
                            false,
                        )
                    })
                    .flatten()
                    .map(|delay| now_inst + delay);
            }
            Err("auth_required" | "credential_missing" | "credential_unavailable" | "forbidden") => {
                let rt = self.runtime_mut(pool_id);
                rt.state.status = PoolSyncStatus::AuthRequired;
                rt.state.error = Some(
                    i18n::text(
                        "认证失效或缺少凭据，自动同步已暂停。",
                        "Authentication failed or credentials are missing. Automatic sync is paused.",
                    )
                    .to_owned(),
                );
                rt.state.last_attempt_at = Some(now);
                rt.next = None;
            }
            Err("timeout") => {
                let recorded_at = self.pool_recorded_at(pool_id);
                let rt = self.runtime_mut(pool_id);
                rt.state.status = PoolSyncStatus::Offline;
                rt.state.consecutive_failures = rt.state.consecutive_failures.saturating_add(1);
                rt.state.error = Some(
                    i18n::text(
                        "读取超时，已保留上次记录，稍后将自动重试。",
                        "Credit sync timed out. Keeping the last reading and will retry later.",
                    )
                    .to_owned(),
                );
                rt.state.last_attempt_at = Some(now);
                let failures = rt.state.consecutive_failures;
                rt.next = enabled
                    .then(|| {
                        next_delay_for_spec(
                            &spec,
                            PoolSyncStatus::Offline,
                            failures,
                            recorded_at,
                            now,
                            false,
                        )
                    })
                    .flatten()
                    .map(|delay| now_inst + delay);
            }
            Err(_) => {
                let recorded_at = self.pool_recorded_at(pool_id);
                let rt = self.runtime_mut(pool_id);
                rt.state.status = PoolSyncStatus::Offline;
                rt.state.consecutive_failures = rt.state.consecutive_failures.saturating_add(1);
                rt.state.error = Some(
                    i18n::text(
                        "Harness 积分采集失败，已保留上次记录，稍后将自动重试。",
                        "Custom harness credit sync failed. Keeping the last reading and will retry later.",
                    )
                    .to_owned(),
                );
                rt.state.last_attempt_at = Some(now);
                let failures = rt.state.consecutive_failures;
                rt.next = enabled
                    .then(|| {
                        next_delay_for_spec(
                            &spec,
                            PoolSyncStatus::Offline,
                            failures,
                            recorded_at,
                            now,
                            false,
                        )
                    })
                    .flatten()
                    .map(|delay| now_inst + delay);
            }
        }

        self.refresh_model(model, now, local_today);
    }

    fn cancel_sync_at(
        &mut self,
        model: &mut Model,
        pool_id: &str,
        now: DateTime<Utc>,
        local_today: NaiveDate,
        now_inst: Instant,
    ) -> Result<(), String> {
        if model.is_demo() {
            return Err(demo_blocked_error());
        }
        let spec = credits::resolve_pool_spec(pool_id, &self.store).ok_or_else(unknown_pool_error)?;
        let enabled = self.pool_enabled(pool_id);
        let recorded_at = self.pool_recorded_at(pool_id);
        let rt = self.runtime_mut(pool_id);
        if rt.job.is_some() || rt.state.pending {
            let was_auth = rt.prior_status.take() == Some(PoolSyncStatus::AuthRequired);
            rt.generation = rt.generation.wrapping_add(1);
            rt.job = None;
            rt.state.pending = false;
            rt.state.error = None;
            rt.state.status = PoolSyncStatus::Cancelled;
            rt.next = (enabled && !was_auth)
                .then(|| {
                    next_delay_for_spec(
                        &spec,
                        PoolSyncStatus::Cancelled,
                        rt.state.consecutive_failures,
                        recorded_at,
                        now,
                        false,
                    )
                })
                .flatten()
                .map(|delay| now_inst + delay);
        }
        self.refresh_model(model, now, local_today);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn configure_at(
        &mut self,
        dir: &Path,
        model: &mut Model,
        pool_id: &str,
        enabled: bool,
        widget: bool,
        now: DateTime<Utc>,
        local_today: NaiveDate,
        now_inst: Instant,
    ) -> Result<(), String> {
        if model.is_demo() {
            return Err(demo_blocked_error());
        }
        let spec = credits::resolve_pool_spec(pool_id, &self.store).ok_or_else(unknown_pool_error)?;
        let supports_auto = spec.supports_web_sync || spec.harness.is_some();
        if enabled && !supports_auto {
            return Err(i18n::text(
                "此积分池仅支持手动记录，无需开启自动同步。",
                "This credit pool uses manual recording and does not support automatic sync.",
            )
            .to_owned());
        }
        let current_enabled = self.pool_enabled(pool_id);
        if enabled && !current_enabled && spec.supports_web_sync {
            let has_session = resolve_owned_browser_dir(dir, &spec.browser_dir)
                .is_ok_and(|path| path.is_dir())
                || self
                    .store
                    .pools
                    .get(pool_id)
                    .and_then(|entry| entry.snapshot.as_ref())
                    .is_some_and(|snap| snap.automatic);
            if !has_session {
                return Err(i18n::text(
                    "请先点击「登录并同步」完成连接。",
                    "Sign in and sync first to connect this pool.",
                )
                .to_owned());
            }
        }

        let entry = self
            .store
            .pools
            .entry(pool_id.to_owned())
            .or_insert_with(|| StoredCreditPool {
                config: default_config_for(pool_id),
                definition: None,
                snapshot: None,
            });
        let previous_cfg = entry.config.clone();
        entry.config.enabled = enabled;
        entry.config.widget = widget;
        if let Err(err) = save_store(dir, &self.store) {
            if let Some(entry) = self.store.pools.get_mut(pool_id) {
                entry.config = previous_cfg;
            }
            return Err(err);
        }

        let recorded_at = self.pool_recorded_at(pool_id);
        let rt = self.runtime_mut(pool_id);
        if !enabled {
            rt.generation = rt.generation.wrapping_add(1);
            rt.job = None;
            rt.next = None;
            rt.prior_status = None;
            rt.state.pending = false;
            rt.state.error = None;
            rt.state.status = PoolSyncStatus::Idle;
            rt.state.consecutive_failures = 0;
        } else if !current_enabled {
            rt.next = next_delay_for_spec(
                &spec,
                PoolSyncStatus::Idle,
                0,
                recorded_at,
                now,
                spec.harness.is_some(),
            )
            .map(|delay| now_inst + delay);
        }

        self.refresh_model(model, now, local_today);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn save_manual_at(
        &mut self,
        dir: &Path,
        model: &mut Model,
        pool_id: &str,
        total_minor: Option<u64>,
        remaining_minor: Option<u64>,
        lots: Vec<ManualCreditLotInput>,
        clear: bool,
        now: DateTime<Utc>,
        local_today: NaiveDate,
    ) -> Result<(), String> {
        if model.is_demo() {
            return Err(demo_blocked_error());
        }
        let spec = credits::resolve_pool_spec(pool_id, &self.store).ok_or_else(unknown_pool_error)?;
        if self
            .runtimes
            .get(pool_id)
            .is_some_and(|rt| rt.job.is_some() || rt.state.pending)
        {
            return Err(i18n::text(
                "请先等待或取消当前同步。",
                "Wait for or cancel the active sync first.",
            )
            .to_owned());
        }

        if clear {
            let entry = self
                .store
                .pools
                .entry(pool_id.to_owned())
                .or_insert_with(|| StoredCreditPool {
                    config: default_config_for(pool_id),
                    definition: None,
                    snapshot: None,
                });
            let previous_snap = entry.snapshot.clone();
            entry.snapshot = None;
            if let Err(err) = save_store(dir, &self.store) {
                if let Some(entry) = self.store.pools.get_mut(pool_id) {
                    entry.snapshot = previous_snap;
                }
                return Err(err);
            }
            if !self.pool_enabled(pool_id) {
                let rt = self.runtime_mut(pool_id);
                rt.state = PoolSyncState::default();
                rt.next = None;
            }
            self.refresh_model(model, now, local_today);
            return Ok(());
        }

        if (spec.supports_web_sync || spec.harness.is_some()) && self.pool_enabled(pool_id) {
            return Err(i18n::text(
                "自动同步已开启。如需手动记录，请先暂停自动同步。",
                "Automatic sync is active. Pause automatic sync before saving a manual record.",
            )
            .to_owned());
        }

        let default_tz = default_tz_offset_for(pool_id);
        let mut credit_lots = Vec::with_capacity(lots.len());
        for lot in lots {
            credit_lots.push(
                lot.into_credit_lot(default_tz)
                    .map_err(manual_validation_error)?,
            );
        }

        let snapshot = credits::build_manual_snapshot_for(
            &spec,
            total_minor,
            remaining_minor,
            credit_lots,
            None,
            now,
        )
        .map_err(manual_validation_error)?;

        self.persist_manual_snapshot(dir, model, pool_id, snapshot, now, local_today)
    }

    fn save_legacy_openai_at(
        &mut self,
        dir: &Path,
        model: &mut Model,
        total_cents: u32,
        remaining_cents: Option<u32>,
        now: DateTime<Utc>,
        local_today: NaiveDate,
    ) -> Result<(), String> {
        if model.is_demo() {
            return Err(demo_blocked_error());
        }
        if self.pool_enabled(OPENAI_CREDITS_POOL_ID)
            || self
                .runtimes
                .get(OPENAI_CREDITS_POOL_ID)
                .is_some_and(|rt| rt.job.is_some() || rt.state.pending)
        {
            return Err(i18n::text(
                "自动同步已开启或正在同步中，无法覆盖手动记录。",
                "Automatic sync is active or pending; pause it before saving a manual record.",
            )
            .to_owned());
        }
        if total_cents == 0 || remaining_cents.is_some_and(|rem| rem > total_cents) {
            return Err(i18n::text("请检查赠金总额与余额。", "Check grant and balance.").to_owned());
        }
        if let Some(rem) = remaining_cents {
            return self.save_manual_at(
                dir,
                model,
                OPENAI_CREDITS_POOL_ID,
                Some(u64::from(total_cents)),
                Some(u64::from(rem)),
                Vec::new(),
                false,
                now,
                local_today,
            );
        }
        let desc = credits::pool_descriptor(OPENAI_CREDITS_POOL_ID).expect("openai-credits");
        let snapshot = CreditPoolSnapshot {
            schema_version: CREDIT_POOL_SCHEMA_VERSION,
            pool_id: desc.pool_id.into(),
            provider: desc.provider.into(),
            label: desc.label.into(),
            short_label: desc.short_label.into(),
            organization: None,
            unit: desc.unit,
            scale: desc.scale,
            automatic: false,
            total_minor: Some(u64::from(total_cents)),
            remaining_minor: None,
            lots: Vec::new(),
            deduction_order: desc.deduction_order.map(str::to_owned),
            recorded_at: now,
        };
        snapshot.validate().map_err(manual_validation_error)?;
        self.persist_manual_snapshot(dir, model, OPENAI_CREDITS_POOL_ID, snapshot, now, local_today)
    }

    fn persist_manual_snapshot(
        &mut self,
        dir: &Path,
        model: &mut Model,
        pool_id: &str,
        snapshot: CreditPoolSnapshot,
        now: DateTime<Utc>,
        local_today: NaiveDate,
    ) -> Result<(), String> {
        let entry = self
            .store
            .pools
            .entry(pool_id.to_owned())
            .or_insert_with(|| StoredCreditPool {
                config: default_config_for(pool_id),
                definition: None,
                snapshot: None,
            });
        let previous_snap = entry.snapshot.clone();
        entry.snapshot = Some(snapshot);
        if let Err(err) = save_store(dir, &self.store) {
            if let Some(entry) = self.store.pools.get_mut(pool_id) {
                entry.snapshot = previous_snap;
            }
            return Err(err);
        }
        let rt = self.runtime_mut(pool_id);
        rt.state.error = None;
        rt.state.status = PoolSyncStatus::Idle;
        rt.state.consecutive_failures = 0;
        self.refresh_model(model, now, local_today);
        Ok(())
    }

    fn disconnect_at(
        &mut self,
        dir: &Path,
        model: &mut Model,
        pool_id: &str,
        clear_record: bool,
        now: DateTime<Utc>,
        local_today: NaiveDate,
    ) -> Result<(), String> {
        if model.is_demo() {
            return Err(demo_blocked_error());
        }
        let spec = credits::resolve_pool_spec(pool_id, &self.store).ok_or_else(unknown_pool_error)?;

        let had_active_job = {
            let rt = self.runtime_mut(pool_id);
            let active = rt.job.is_some();
            rt.generation = rt.generation.wrapping_add(1);
            rt.job = None;
            rt.next = None;
            rt.prior_status = None;
            rt.state.pending = false;
            active
        };

        if had_active_job {
            // Brief settle pause so WebView2 subprocesses release profile file handles.
            thread::sleep(Duration::from_millis(120));
        }

        remove_owned_browser_dir(dir, &spec.browser_dir)?;

        let entry = self
            .store
            .pools
            .entry(pool_id.to_owned())
            .or_insert_with(|| StoredCreditPool {
                config: default_config_for(pool_id),
                definition: None,
                snapshot: None,
            });
        let previous = entry.clone();
        entry.config.enabled = false;
        if clear_record {
            entry.snapshot = None;
        }
        if let Err(err) = save_store(dir, &self.store) {
            if let Some(entry) = self.store.pools.get_mut(pool_id) {
                *entry = previous;
            }
            return Err(err);
        }

        let rt = self.runtime_mut(pool_id);
        rt.state = PoolSyncState::default();
        rt.next = None;
        self.refresh_model(model, now, local_today);
        Ok(())
    }

    fn validate_start_sync(
        &self,
        model: &Model,
        pool_id: &str,
        interactive: bool,
    ) -> Result<credits::ResolvedPoolSpec, String> {
        if model.is_demo() {
            return Err(demo_blocked_error());
        }
        let spec = credits::resolve_pool_spec(pool_id, &self.store).ok_or_else(unknown_pool_error)?;
        if !spec.supports_web_sync && spec.harness.is_none() {
            return Err(i18n::text(
                "此积分池暂不支持网页自动同步，请使用手动记录。",
                "This credit pool does not support automatic web sync yet. Use manual recording instead.",
            )
            .to_owned());
        }
        if self
            .runtimes
            .get(pool_id)
            .is_some_and(|rt| rt.job.is_some() || rt.state.pending)
        {
            return Err(i18n::text(
                "正在同步中，请稍候或先取消当前同步。",
                "Sync is already in progress. Wait or cancel it first.",
            )
            .to_owned());
        }
        if !interactive && !self.pool_enabled(pool_id) {
            return Err(i18n::text(
                "请先点击「登录并同步」完成连接。",
                "Sign in and sync first to connect this pool.",
            )
            .to_owned());
        }
        Ok(spec)
    }
}

#[derive(Debug)]
enum RemoveError {
    InvalidPath,
    ReparsePoint,
    NotDirectory,
    Io(io::Error),
}

fn is_reparse_point(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

fn is_retryable_remove_io(err: &io::Error) -> bool {
    matches!(err.raw_os_error(), Some(5 | 32 | 33 | 145))
}

#[allow(clippy::permissions_set_readonly_false)]
fn clear_readonly_if_needed(path: &Path, meta: &fs::Metadata) {
    if (meta.file_attributes() & FILE_ATTRIBUTE_READONLY) != 0 {
        let mut perms = meta.permissions();
        perms.set_readonly(false);
        let _ = fs::set_permissions(path, perms);
    }
}

fn resolve_owned_browser_dir(profile_dir: &Path, browser_dir: &str) -> Result<PathBuf, RemoveError> {
    if browser_dir.is_empty() || browser_dir.contains(':') {
        return Err(RemoveError::InvalidPath);
    }
    let rel = Path::new(browser_dir);
    if rel.is_absolute() {
        return Err(RemoveError::InvalidPath);
    }
    let mut out = profile_dir.to_path_buf();
    let mut depth = 0usize;
    for comp in rel.components() {
        match comp {
            std::path::Component::Normal(part) => {
                out.push(part);
                depth += 1;
            }
            _ => return Err(RemoveError::InvalidPath),
        }
    }
    if depth == 0 {
        return Err(RemoveError::InvalidPath);
    }
    Ok(out)
}

fn verify_ancestors_no_reparse(profile_dir: &Path, browser_dir: &str) -> Result<PathBuf, RemoveError> {
    let target = resolve_owned_browser_dir(profile_dir, browser_dir)?;
    let mut cur = profile_dir.to_path_buf();
    for comp in Path::new(browser_dir).components() {
        if let std::path::Component::Normal(part) = comp {
            cur.push(part);
            match fs::symlink_metadata(&cur) {
                Ok(meta) => {
                    if is_reparse_point(&meta) {
                        return Err(RemoveError::ReparsePoint);
                    }
                    if !meta.is_dir() {
                        return Err(RemoveError::NotDirectory);
                    }
                }
                Err(err) if err.kind() == ErrorKind::NotFound => return Ok(target),
                Err(err) => return Err(RemoveError::Io(err)),
            }
        }
    }
    Ok(target)
}

fn verify_tree_no_reparse_points(root: &Path) -> Result<(), RemoveError> {
    let meta = match fs::symlink_metadata(root) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(RemoveError::Io(err)),
    };
    if is_reparse_point(&meta) {
        return Err(RemoveError::ReparsePoint);
    }
    if !meta.is_dir() {
        return Err(RemoveError::NotDirectory);
    }

    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => return Err(RemoveError::Io(err)),
        };
        for entry in entries {
            let entry = entry.map_err(RemoveError::Io)?;
            let path = entry.path();
            let meta = match fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                Err(err) => return Err(RemoveError::Io(err)),
            };
            if is_reparse_point(&meta) {
                return Err(RemoveError::ReparsePoint);
            }
            if meta.is_dir() {
                stack.push(path);
            }
        }
    }
    Ok(())
}

fn remove_dir_reparse_safe_once(dir: &Path) -> Result<(), RemoveError> {
    let meta = match fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(RemoveError::Io(err)),
    };
    if is_reparse_point(&meta) {
        return Err(RemoveError::ReparsePoint);
    }
    if !meta.is_dir() {
        return Err(RemoveError::NotDirectory);
    }

    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(RemoveError::Io(err)),
    };
    for entry in entries {
        let entry = entry.map_err(RemoveError::Io)?;
        let path = entry.path();
        let entry_meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => return Err(RemoveError::Io(err)),
        };
        if is_reparse_point(&entry_meta) {
            return Err(RemoveError::ReparsePoint);
        }
        if entry_meta.is_dir() {
            remove_dir_reparse_safe_once(&path)?;
        } else {
            clear_readonly_if_needed(&path, &entry_meta);
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(err) if err.kind() == ErrorKind::NotFound => {}
                Err(err) => return Err(RemoveError::Io(err)),
            }
        }
    }

    clear_readonly_if_needed(dir, &meta);
    match fs::remove_dir(dir) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(RemoveError::Io(err)),
    }
}

pub(super) fn remove_owned_browser_dir(profile_dir: &Path, browser_dir: &str) -> Result<(), String> {
    let target = verify_ancestors_no_reparse(profile_dir, browser_dir).map_err(map_remove_error)?;
    verify_tree_no_reparse_points(&target).map_err(map_remove_error)?;

    for attempt in 0..DISCONNECT_REMOVE_ATTEMPTS {
        match remove_dir_reparse_safe_once(&target) {
            Ok(()) => return Ok(()),
            Err(RemoveError::Io(err))
                if is_retryable_remove_io(&err) && attempt + 1 < DISCONNECT_REMOVE_ATTEMPTS =>
            {
                thread::sleep(Duration::from_millis(DISCONNECT_REMOVE_RETRY_MS));
            }
            Err(err) => return Err(map_remove_error(err)),
        }
    }
    Err(i18n::text(
        "无法清理浏览器会话目录，文件正被占用。请稍后重试。",
        "Could not clear the browser session folder because files are still in use. Retry shortly.",
    )
    .to_owned())
}

fn map_remove_error(err: RemoveError) -> String {
    match err {
        RemoveError::InvalidPath => {
            i18n::text("无效的浏览器配置目录。", "Invalid browser session directory.").to_owned()
        }
        RemoveError::ReparsePoint => i18n::text(
            "检测到符号链接或目录联接，已拒绝清理以保护本机文件。",
            "Refused to remove a symlink or NTFS junction to protect local files.",
        )
        .to_owned(),
        RemoveError::NotDirectory => i18n::text(
            "会话目录路径不是有效文件夹，已停止清理。",
            "Browser session path is not a directory; cleanup aborted.",
        )
        .to_owned(),
        RemoveError::Io(_) => i18n::text(
            "无法清理浏览器会话目录，请稍后重试。",
            "Could not remove the browser session folder. Try again shortly.",
        )
        .to_owned(),
    }
}

impl App {
    pub(super) fn refresh_credit_pools(&mut self) {
        if self.model.is_demo() {
            return;
        }
        let changed = self
            .grants
            .refresh_model(&mut self.model, Utc::now(), Local::now().date_naive());
        if changed {
            self.sync_widget_size(false);
        }
    }

    pub(super) fn configure_pool(
        &mut self,
        pool_id: &str,
        enabled: bool,
        widget: bool,
    ) -> Result<(), String> {
        self.grants.configure_at(
            &self.profile_dir,
            &mut self.model,
            pool_id,
            enabled,
            widget,
            Utc::now(),
            Local::now().date_naive(),
            Instant::now(),
        )?;
        self.sync_widget_size(false);
        self.redraw();
        Ok(())
    }

    pub(super) fn start_pool_sync(&mut self, pool_id: &str, interactive: bool) -> Result<(), String> {
        let spec = self
            .grants
            .validate_start_sync(&self.model, pool_id, interactive)?;
        if let Some(harness) = spec.harness.clone() {
            let generation = {
                let rt = self.grants.runtime_mut(&spec.pool_id);
                rt.generation = rt.generation.wrapping_add(1);
                rt.generation
            };
            let proxy = self.proxy.clone();
            let pool_id_thread = spec.pool_id.clone();
            let spec_thread = spec.clone();
            thread::Builder::new()
                .name("credit-harness".into())
                .spawn(move || {
                    let outcome = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(|_| "runtime_unavailable")
                        .and_then(|runtime| {
                            runtime.block_on(quota_adapters::harness::fetch_credit_pool(
                                &spec_thread,
                                &harness,
                                Utc::now(),
                            ))
                        });
                    let _ =
                        proxy.send_event(Event::CreditHarness(pool_id_thread, generation, outcome));
                })
                .map_err(|e| e.to_string())?;

            let now_inst = Instant::now();
            {
                let rt = self.grants.runtime_mut(&spec.pool_id);
                rt.prior_status = Some(rt.state.status);
                rt.state.pending = true;
                rt.state.error = None;
                rt.job = None;
                rt.next = Some(now_inst + Duration::from_secs(35));
            }
            self.grants
                .refresh_model(&mut self.model, Utc::now(), Local::now().date_naive());
            self.redraw();
            return Ok(());
        }

        let mut exe = std::env::current_exe().map_err(|e| e.to_string())?;
        exe.set_file_name(pipe::HOST_EXE);
        let mut command = crate::web_dashboard::host_command(exe);
        let mut child = command
            .arg("--credit-grants")
            .spawn()
            .map_err(|e| e.to_string())?;
        let job = HostJob::attach(&child).map_err(|e| {
            let _ = child.kill();
            let _ = child.wait();
            e.to_string()
        })?;
        let request = CreditReaderRequest {
            profile_dir: self.profile_dir.clone(),
            pool_id: spec.pool_id.clone(),
            browser_dir: spec.browser_dir.clone(),
            url: spec.console_url.clone(),
            interactive,
            reader_id: spec.pool_id.clone(),
        };
        pipe::write_json(&mut child.stdin.take().unwrap(), &request).map_err(|e| e.to_string())?;
        let stdout = child.stdout.take().unwrap();
        let proxy = self.proxy.clone();
        let pool_id_thread = spec.pool_id.clone();
        let generation = {
            let rt = self.grants.runtime_mut(&spec.pool_id);
            rt.generation = rt.generation.wrapping_add(1);
            rt.generation
        };
        thread::Builder::new()
            .name("credit-reader".into())
            .spawn(move || {
                let outcome = match pipe::read_json::<CreditReaderOutcome>(
                    &mut BufReader::new(stdout),
                    pipe::REQUEST_LIMIT,
                ) {
                    Ok(Some(outcome)) => outcome,
                    Ok(None) => CreditReaderOutcome::NetworkError {
                        detail: Some("reader_eof".into()),
                    },
                    Err(_) => CreditReaderOutcome::ParseError {
                        detail: Some("invalid_reader_ipc".into()),
                    },
                };
                // Emit immediately after IPC read so slow WebView2 exit never delays or loses data.
                // Parent drops HostJob to terminate the reader and WebView2 subprocess tree cleanly.
                let _ = proxy.send_event(Event::Credits(pool_id_thread, generation, outcome));
                let _ = child.wait();
            })
            .map_err(|e| e.to_string())?;

        let now_inst = Instant::now();
        {
            let rt = self.grants.runtime_mut(&spec.pool_id);
            rt.prior_status = Some(rt.state.status);
            rt.state.pending = true;
            rt.state.error = None;
            rt.job = Some(job);
            rt.next =
                Some(now_inst + Duration::from_secs(if interactive { 610 } else { 55 }));
        }
        self.grants
            .refresh_model(&mut self.model, Utc::now(), Local::now().date_naive());
        self.redraw();
        Ok(())
    }

    pub(super) fn cancel_pool_sync(&mut self, pool_id: &str) -> Result<(), String> {
        self.grants.cancel_sync_at(
            &mut self.model,
            pool_id,
            Utc::now(),
            Local::now().date_naive(),
            Instant::now(),
        )?;
        self.sync_widget_size(false);
        self.redraw();
        Ok(())
    }

    pub(super) fn save_manual_pool(
        &mut self,
        pool_id: &str,
        total_minor: Option<u64>,
        remaining_minor: Option<u64>,
        lots: Vec<ManualCreditLotInput>,
        clear: bool,
    ) -> Result<(), String> {
        self.grants.save_manual_at(
            &self.profile_dir,
            &mut self.model,
            pool_id,
            total_minor,
            remaining_minor,
            lots,
            clear,
            Utc::now(),
            Local::now().date_naive(),
        )?;
        self.sync_widget_size(false);
        self.redraw();
        Ok(())
    }

    pub(super) fn save_legacy_openai_grant(
        &mut self,
        total_cents: u32,
        remaining_cents: Option<u32>,
    ) -> Result<(), String> {
        self.grants.save_legacy_openai_at(
            &self.profile_dir,
            &mut self.model,
            total_cents,
            remaining_cents,
            Utc::now(),
            Local::now().date_naive(),
        )?;
        self.sync_widget_size(false);
        self.redraw();
        Ok(())
    }

    pub(super) fn disconnect_pool(
        &mut self,
        pool_id: &str,
        clear_record: bool,
    ) -> Result<(), String> {
        self.grants.disconnect_at(
            &self.profile_dir,
            &mut self.model,
            pool_id,
            clear_record,
            Utc::now(),
            Local::now().date_naive(),
        )?;
        self.sync_widget_size(false);
        self.redraw();
        Ok(())
    }

    pub(super) fn finish_pool_sync(&mut self, pool_id: &str, outcome: CreditReaderOutcome) {
        self.grants.apply_outcome(
            &self.profile_dir,
            &mut self.model,
            pool_id,
            outcome,
            Utc::now(),
            Local::now().date_naive(),
            Instant::now(),
        );
        self.sync_widget_size(false);
        self.sync_widget_fonts();
        self.redraw();
    }

    pub(super) fn finish_harness_pool_sync(
        &mut self,
        pool_id: &str,
        outcome: Result<CreditPoolSnapshot, &'static str>,
    ) {
        self.grants.apply_harness_outcome(
            &self.profile_dir,
            &mut self.model,
            pool_id,
            outcome,
            Utc::now(),
            Local::now().date_naive(),
            Instant::now(),
        );
        self.sync_widget_size(false);
        self.sync_widget_fonts();
        self.redraw();
    }

    pub(super) fn check_grants(&mut self) {
        let now_inst = Instant::now();
        let now_utc = Utc::now();
        let local_today = Local::now().date_naive();
        let visible = self.has_visible_window();
        let demo = self.model.is_demo();

        let mut timed_out = Vec::new();
        let mut due_silent = Vec::new();
        for (pool_id, rt) in &self.grants.runtimes {
            if rt.next.is_some_and(|at| now_inst >= at) {
                if rt.job.is_some() || rt.state.pending {
                    timed_out.push(pool_id.clone());
                } else if visible && !demo {
                    due_silent.push(pool_id.clone());
                }
            }
        }

        for pool_id in timed_out {
            if let Some(rt) = self.grants.runtimes.get_mut(&pool_id) {
                rt.generation = rt.generation.wrapping_add(1);
            }
            let is_harness = credits::resolve_pool_spec(&pool_id, &self.grants.store)
                .is_some_and(|spec| spec.harness.is_some());
            if is_harness {
                self.finish_harness_pool_sync(&pool_id, Err("timeout"));
            } else {
                self.finish_pool_sync(&pool_id, CreditReaderOutcome::Timeout);
            }
        }

        for pool_id in due_silent {
            if let Err(detail) = self.start_pool_sync(&pool_id, false) {
                let is_harness = credits::resolve_pool_spec(&pool_id, &self.grants.store)
                    .is_some_and(|spec| spec.harness.is_some());
                if is_harness {
                    self.finish_harness_pool_sync(&pool_id, Err("harness_error"));
                } else {
                    self.finish_pool_sync(
                        &pool_id,
                        CreditReaderOutcome::NetworkError {
                            detail: Some(detail),
                        },
                    );
                }
            }
        }

        if !demo && self.grants.should_reevaluate(now_utc, local_today, visible) {
            let changed = self
                .grants
                .refresh_model(&mut self.model, now_utc, local_today);
            if changed {
                self.sync_widget_size(false);
                self.redraw();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quota_core::credits::{CreditReaderLot, PoolFreshness};

    fn temp_profile(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "quotamochi-grants-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn test_model() -> Model {
        let mut model = Model::for_test();
        model.demo_open = false;
        model
    }

    #[test]
    fn legacy_openai_hydration_avoids_cold_start_storm_and_offline_divergence() {
        let dir = temp_profile("hydrate");
        let now: DateTime<Utc> = "2026-12-29T12:00:00Z".parse().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        let expiry = NaiveDate::from_ymd_opt(2027, 1, 22).unwrap();
        let grant = OpenaiGrant {
            automatic: true,
            expires_on: Some(expiry),
            expiring_cents: Some(2500),
            total_cents: 10_000,
            remaining_cents: Some(7_500),
            recorded_at: now - TimeDelta::seconds(180),
        };
        fs::write(
            dir.join(LEGACY_CACHE),
            serde_json::to_vec(&grant).unwrap(),
        )
        .unwrap();
        fs::write(
            dir.join(LEGACY_PREFS),
            br#"{"enabled":true,"widget":true}"#,
        )
        .unwrap();

        let mut model = test_model();
        let now_inst = Instant::now();
        let sync = Sync::load_at(&dir, &mut model, true, now, today, now_inst);

        // Zero-loss hydration + single source of truth: NOT offline on launch!
        assert!(!model.grant_offline);
        assert!(!model.openai_grant_stale());
        assert_eq!(model.openai_grant.and_then(|g| g.remaining_cents), Some(7500));
        let oa = model
            .credit_pools
            .iter()
            .find(|p| p.pool_id == OPENAI_CREDITS_POOL_ID)
            .unwrap();
        assert_eq!(oa.browser_dir, "openai-browser");
        assert_eq!(oa.freshness, PoolFreshness::Fresh);
        assert!(!oa.stale);
        assert_eq!(oa.remaining_text_en.as_deref(), Some("$75.00"));

        // Cold-start delay honors age (900 - 180 = 720s) — never 2s storm!
        let next = sync.runtimes[OPENAI_CREDITS_POOL_ID].next.unwrap();
        let wait = next.duration_since(now_inst);
        assert!(wait >= Duration::from_secs(715) && wait <= Duration::from_secs(725));

        // Hidden in tray returns None for idle silent-sync deadline (zero hidden Chromium spikes!).
        assert_eq!(sync.next_deadline(false, false, now, now_inst), None);
        assert!(sync.next_deadline(true, false, now, now_inst).is_some());
        // Demo mode returns None for idle deadline too.
        assert_eq!(sync.next_deadline(true, true, now, now_inst), None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn demo_mode_blocks_interactive_silent_configure_manual_and_disconnect() {
        let dir = temp_profile("demo-block");
        let now: DateTime<Utc> = "2026-12-29T12:00:00Z".parse().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        let now_inst = Instant::now();
        let mut model = Model::for_test();
        assert!(model.is_demo());
        let mut sync = Sync::load_at(&dir, &mut model, true, now, today, now_inst);

        for err in [
            sync.validate_start_sync(&model, OPENAI_CREDITS_POOL_ID, true)
                .unwrap_err(),
            sync.validate_start_sync(&model, OPENAI_CREDITS_POOL_ID, false)
                .unwrap_err(),
            sync.configure_at(&dir, &mut model, OPENAI_CREDITS_POOL_ID, false, true, now, today, now_inst)
                .unwrap_err(),
            sync.save_manual_at(
                &dir,
                &mut model,
                TRAE_CN_POOL_ID,
                Some(4000),
                Some(3200),
                Vec::new(),
                false,
                now,
                today,
            )
            .unwrap_err(),
            sync.disconnect_at(&dir, &mut model, OPENAI_CREDITS_POOL_ID, true, now, today)
                .unwrap_err(),
        ] {
            assert!(!err.contains("Connect first"));
            assert!(!err.contains("Sync unavailable"));
            assert!(!err.is_empty());
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancelled_preserves_healthy_cache_and_auth_required_pauses_sync() {
        let dir = temp_profile("state-machine");
        let now: DateTime<Utc> = "2026-12-29T12:00:00Z".parse().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        let now_inst = Instant::now();
        let mut model = test_model();
        let mut sync = Sync::load_at(&dir, &mut model, true, now, today, now_inst);

        // Initial healthy sync with synthetic $100 / $75 remaining across 2 lots.
        let ok = CreditReaderOutcome::Ok {
            organization: Some("Acme Org".into()),
            total_minor: Some(10_000),
            remaining_minor: Some(7_500),
            lots: vec![
                CreditReaderLot {
                    lot_id: None,
                    source: Some("grant".into()),
                    scope: None,
                    total_minor: Some(2_500),
                    remaining_minor: 1_500,
                    received_on: Some(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()),
                    expires_on: Some(NaiveDate::from_ymd_opt(2027, 1, 10).unwrap()),
                    expires_at: None,
                    perpetual: false,
                },
                CreditReaderLot {
                    lot_id: None,
                    source: Some("grant".into()),
                    scope: None,
                    total_minor: Some(7_500),
                    remaining_minor: 6_000,
                    received_on: Some(NaiveDate::from_ymd_opt(2026, 12, 10).unwrap()),
                    expires_on: Some(NaiveDate::from_ymd_opt(2027, 2, 15).unwrap()),
                    expires_at: None,
                    perpetual: false,
                },
            ],
        };
        sync.apply_outcome(&dir, &mut model, OPENAI_CREDITS_POOL_ID, ok, now, today, now_inst);
        let oa = model
            .credit_pools
            .iter()
            .find(|p| p.pool_id == OPENAI_CREDITS_POOL_ID)
            .unwrap();
        assert_eq!(oa.sync_status, PoolSyncStatus::Synced);
        assert_eq!(oa.remaining_minor, Some(7_500));
        assert_eq!(oa.organization.as_deref(), Some("Acme Org"));
        assert!(!oa.stale);

        // Cancel preserves healthy snapshot without marking offline or errored.
        sync.runtime_mut(OPENAI_CREDITS_POOL_ID).state.pending = true;
        sync.runtime_mut(OPENAI_CREDITS_POOL_ID).prior_status = Some(PoolSyncStatus::Synced);
        sync.cancel_sync_at(&mut model, OPENAI_CREDITS_POOL_ID, now, today, now_inst)
            .unwrap();
        let oa = model
            .credit_pools
            .iter()
            .find(|p| p.pool_id == OPENAI_CREDITS_POOL_ID)
            .unwrap();
        assert_eq!(oa.sync_status, PoolSyncStatus::Cancelled);
        assert_eq!(oa.remaining_minor, Some(7_500));
        assert!(oa.error.is_none());
        assert!(!oa.stale);
        assert!(!model.grant_offline);
        assert!(sync.runtimes[OPENAI_CREDITS_POOL_ID].next.is_some());

        // Offline backs off 15m -> 30m -> 60m.
        let t1 = now_inst + Duration::from_secs(10);
        sync.apply_outcome(
            &dir,
            &mut model,
            OPENAI_CREDITS_POOL_ID,
            CreditReaderOutcome::Timeout,
            now,
            today,
            t1,
        );
        assert_eq!(
            sync.runtimes[OPENAI_CREDITS_POOL_ID]
                .next
                .unwrap()
                .duration_since(t1),
            Duration::from_secs(900)
        );
        sync.apply_outcome(
            &dir,
            &mut model,
            OPENAI_CREDITS_POOL_ID,
            CreditReaderOutcome::NetworkError { detail: None },
            now,
            today,
            t1,
        );
        assert_eq!(
            sync.runtimes[OPENAI_CREDITS_POOL_ID]
                .next
                .unwrap()
                .duration_since(t1),
            Duration::from_secs(1800)
        );
        sync.apply_outcome(
            &dir,
            &mut model,
            OPENAI_CREDITS_POOL_ID,
            CreditReaderOutcome::ParseError { detail: None },
            now,
            today,
            t1,
        );
        assert_eq!(
            sync.runtimes[OPENAI_CREDITS_POOL_ID]
                .next
                .unwrap()
                .duration_since(t1),
            Duration::from_secs(3600)
        );

        // AuthRequired pauses automatic sync cleanly (`next == None`) while preserving historical reading.
        sync.apply_outcome(
            &dir,
            &mut model,
            OPENAI_CREDITS_POOL_ID,
            CreditReaderOutcome::AuthRequired {
                host: Some("auth.openai.com".into()),
            },
            now,
            today,
            t1,
        );
        assert_eq!(sync.runtimes[OPENAI_CREDITS_POOL_ID].next, None);
        let oa = model
            .credit_pools
            .iter()
            .find(|p| p.pool_id == OPENAI_CREDITS_POOL_ID)
            .unwrap();
        assert_eq!(oa.sync_status, PoolSyncStatus::AuthRequired);
        assert_eq!(oa.freshness, PoolFreshness::StaleOffline);
        assert_eq!(oa.remaining_minor, Some(7_500));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn manual_workbuddy_and_trae_cn_pools_persist_and_respect_edition_order() {
        let dir = temp_profile("manual-pools");
        let now: DateTime<Utc> = "2026-12-29T12:00:00Z".parse().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        let now_inst = Instant::now();
        let mut model = test_model();

        // When `.workbuddy-ai` is absent, WorkBuddy CN is prioritized before WorkBuddy AI.
        let sync_cn = Sync::load_at(&dir, &mut model, false, now, today, now_inst);
        assert_eq!(sync_cn.ordered_pool_ids()[1], WORKBUDDY_CN_POOL_ID);

        // When `.workbuddy-ai` is present, WorkBuddy AI is prioritized first.
        let mut sync = Sync::load_at(&dir, &mut model, true, now, today, now_inst);
        assert_eq!(sync.ordered_pool_ids()[1], WORKBUDDY_AI_POOL_ID);

        sync.save_manual_at(
            &dir,
            &mut model,
            WORKBUDDY_AI_POOL_ID,
            Some(300_000),
            Some(245_050),
            vec![ManualCreditLotInput {
                lot_id: None,
                source: Some("checkin".into()),
                scope: None,
                total_minor: Some(50_000),
                remaining_minor: 45_050,
                received_on: None,
                expires_on: Some(NaiveDate::from_ymd_opt(2026, 12, 31).unwrap()),
                expires_at: None,
                perpetual: false,
            }],
            false,
            now,
            today,
        )
        .unwrap();

        sync.save_manual_at(
            &dir,
            &mut model,
            TRAE_CN_POOL_ID,
            Some(4_000),
            Some(3_200),
            vec![ManualCreditLotInput {
                lot_id: None,
                source: Some("membership".into()),
                scope: None,
                total_minor: Some(4_000),
                remaining_minor: 3_200,
                received_on: None,
                expires_on: Some(NaiveDate::from_ymd_opt(2027, 1, 20).unwrap()),
                expires_at: None,
                perpetual: false,
            }],
            false,
            now,
            today,
        )
        .unwrap();

        // Reload from credit-pools.json to verify atomic persistence.
        let mut reloaded_model = test_model();
        let mut reloaded = Sync::load_at(&dir, &mut reloaded_model, true, now, today, now_inst);
        let wb = reloaded_model
            .credit_pools
            .iter()
            .find(|p| p.pool_id == WORKBUDDY_AI_POOL_ID)
            .unwrap();
        assert_eq!(wb.remaining_text_en.as_deref(), Some("2,450.50 credits"));
        assert_eq!(wb.lots.len(), 1);
        let tc = reloaded_model
            .credit_pools
            .iter()
            .find(|p| p.pool_id == TRAE_CN_POOL_ID)
            .unwrap();
        assert_eq!(tc.remaining_text_en.as_deref(), Some("3,200 credits"));
        assert_eq!(reloaded_model.widget_credit_pools().len(), 2);

        // Clear removes recorded snapshot cleanly.
        reloaded
            .save_manual_at(
                &dir,
                &mut reloaded_model,
                TRAE_CN_POOL_ID,
                None,
                None,
                Vec::new(),
                true,
                now,
                today,
            )
            .unwrap();
        assert_eq!(reloaded_model.widget_credit_pools().len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disconnect_cleanup_removes_owned_dir_and_refuses_reparse_points() {
        let dir = temp_profile("disconnect");
        let now: DateTime<Utc> = "2026-12-29T12:00:00Z".parse().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        let mut model = test_model();

        // 1. Path traversal rejected.
        assert!(remove_owned_browser_dir(&dir, "../outside").is_err());
        assert!(remove_owned_browser_dir(&dir, r"C:\Windows").is_err());
        assert!(remove_owned_browser_dir(&dir, "").is_err());

        // 2. Normal nested directory with read-only file is cleanly removed on disconnect.
        let browser = dir.join("openai-browser");
        let nested = browser.join("EBWebView").join("Default");
        fs::create_dir_all(&nested).unwrap();
        let cookie_file = nested.join("Cookies");
        fs::write(&cookie_file, b"synthetic").unwrap();
        let mut perms = fs::metadata(&cookie_file).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&cookie_file, perms).unwrap();

        let mut sync = Sync::load_at(&dir, &mut model, true, now, today, Instant::now());
        sync.disconnect_at(&dir, &mut model, OPENAI_CREDITS_POOL_ID, true, now, today)
            .unwrap();
        assert!(!browser.exists());

        // 3. Missing directory succeeds cleanly.
        assert!(remove_owned_browser_dir(&dir, "openai-browser").is_ok());

        // 4. External target via NTFS junction at root AND nested level is REFUSED and untouched.
        let outside = temp_profile("outside-target");
        let sentinel = outside.join("keep.txt");
        fs::write(&sentinel, b"must-survive").unwrap();

        // Root junction at `<profile>/openai-browser` -> `outside`.
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &browser.to_string_lossy(),
                &outside.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success());
        assert!(remove_owned_browser_dir(&dir, "openai-browser").is_err());
        assert!(sentinel.exists(), "junction target must never be deleted");
        let _ = fs::remove_dir(&browser);

        // Nested junction inside `<profile>/openai-browser/Cache/link` -> `outside`.
        let cache = browser.join("Cache");
        fs::create_dir_all(&cache).unwrap();
        let nested_link = cache.join("link");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &nested_link.to_string_lossy(),
                &outside.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success());
        assert!(remove_owned_browser_dir(&dir, "openai-browser").is_err());
        assert!(sentinel.exists(), "nested junction target must survive");

        let _ = fs::remove_dir(&nested_link);
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn trae_ai_usd_pool_manual_save_evaluate_tz_disconnect_and_clear() {
        let dir = temp_profile("trae-ai-usd");
        let now: DateTime<Utc> = "2026-12-29T12:00:00Z".parse().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        let now_inst = Instant::now();
        let mut model = test_model();

        // International pools keep tz_offset_minutes = None; mainland CN pools keep Some(480).
        assert_eq!(default_tz_offset_for(TRAE_AI_POOL_ID), None);
        assert_eq!(default_tz_offset_for(WORKBUDDY_AI_POOL_ID), None);
        assert_eq!(default_tz_offset_for(TRAE_CN_POOL_ID), Some(480));
        assert_eq!(default_tz_offset_for(WORKBUDDY_CN_POOL_ID), Some(480));

        let mut sync = Sync::load_at(&dir, &mut model, true, now, today, now_inst);
        assert_eq!(sync.ordered_pool_ids().len(), 5);
        assert_eq!(sync.ordered_pool_ids()[3], TRAE_AI_POOL_ID);
        assert_eq!(sync.ordered_pool_ids()[4], TRAE_CN_POOL_ID);

        // Save manual Trae International USD Dollar Usage ($20.00 total, $14.50 remaining, 2 lots).
        sync.save_manual_at(
            &dir,
            &mut model,
            TRAE_AI_POOL_ID,
            Some(2_000),
            Some(1_450),
            vec![
                ManualCreditLotInput {
                    lot_id: None,
                    source: Some("plan_base".into()),
                    scope: None,
                    total_minor: Some(2_000),
                    remaining_minor: 1_200,
                    received_on: None,
                    expires_on: Some(NaiveDate::from_ymd_opt(2027, 1, 20).unwrap()),
                    expires_at: None,
                    perpetual: false,
                },
                ManualCreditLotInput {
                    lot_id: None,
                    source: Some("plan_bonus".into()),
                    scope: None,
                    total_minor: Some(500),
                    remaining_minor: 250,
                    received_on: None,
                    expires_on: Some(NaiveDate::from_ymd_opt(2027, 1, 10).unwrap()),
                    expires_at: None,
                    perpetual: false,
                },
            ],
            false,
            now,
            today,
        )
        .unwrap();

        // Reload from credit-pools.json to verify atomic persistence & evaluation.
        let mut reloaded_model = test_model();
        let mut reloaded = Sync::load_at(&dir, &mut reloaded_model, true, now, today, now_inst);
        let tr = reloaded_model
            .credit_pools
            .iter()
            .find(|p| p.pool_id == TRAE_AI_POOL_ID)
            .unwrap();
        assert_eq!(tr.provider, "trae-ai");
        assert_eq!(tr.label, "Trae");
        assert_eq!(tr.short_label, "TR");
        assert_eq!(tr.unit, quota_core::Unit::Usd);
        assert_eq!(tr.scale, 2);
        assert_eq!(tr.remaining_text_en.as_deref(), Some("$14.50"));
        assert_eq!(tr.remaining_text_zh.as_deref(), Some("$14.50"));
        assert_eq!(tr.total_text_en.as_deref(), Some("$20.00"));
        assert_eq!(tr.lots.len(), 2);
        assert_eq!(
            tr.lots[0].expiry,
            LotExpiry::Date {
                date: NaiveDate::from_ymd_opt(2027, 1, 10).unwrap(),
                tz_offset_minutes: None,
            }
        );
        assert_eq!(reloaded_model.widget_credit_pools().len(), 1);
        assert_eq!(
            reloaded_model.widget_credit_pools()[0].pool_id,
            TRAE_AI_POOL_ID
        );

        // Disconnect removes credit-browsers/trae-ai-credits cleanly without touching record when clear_record=false.
        let browser = dir.join("credit-browsers").join("trae-ai-credits");
        fs::create_dir_all(&browser).unwrap();
        fs::write(browser.join("session"), b"synthetic").unwrap();
        reloaded
            .disconnect_at(&dir, &mut reloaded_model, TRAE_AI_POOL_ID, false, now, today)
            .unwrap();
        assert!(!browser.exists());
        assert_eq!(reloaded_model.widget_credit_pools().len(), 1);

        // Clear removes recorded snapshot cleanly.
        reloaded
            .save_manual_at(
                &dir,
                &mut reloaded_model,
                TRAE_AI_POOL_ID,
                None,
                None,
                Vec::new(),
                true,
                now,
                today,
            )
            .unwrap();
        assert!(reloaded_model.widget_credit_pools().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn custom_credit_pool_with_file_harness_syncs_evaluates_and_preserves_cache_on_error() {
        use quota_core::{
            config::HarnessConfig,
            credits::CustomCreditPoolDefinition,
            Unit,
        };

        let dir = temp_profile("custom-harness-pool");
        let now: DateTime<Utc> = "2026-12-29T12:00:00Z".parse().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        let now_inst = Instant::now();

        let harness_file = dir.join("acme-pool.json");
        fs::write(
            &harness_file,
            serde_json::to_vec(&serde_json::json!({
                "organization": "Acme Labs",
                "lots": [
                    {
                        "lotId": "lot-1",
                        "source": "grant",
                        "totalMinor": 10000,
                        "remainingMinor": 6400,
                        "receivedOn": "2026-12-01",
                        "expiresOn": "2027-01-15"
                    }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        let def = CustomCreditPoolDefinition {
            pool_id: "acme-credits".into(),
            provider: "acme".into(),
            label: "Acme Credits".into(),
            short_label: "AC".into(),
            unit: Unit::Credit,
            scale: 2,
            console_url: Some("https://acme.example.com/billing".into()),
            deduction_order: Some("Soonest expiry first".into()),
            harness: Some(HarnessConfig::File {
                path: harness_file.clone(),
            }),
            poll_seconds: 120,
            ttl_seconds: 600,
        };
        let mut initial_store = CreditPoolStore::default();
        initial_store.pools.insert(
            "acme-credits".into(),
            StoredCreditPool {
                config: PoolSyncConfig {
                    enabled: true,
                    widget: true,
                    region: None,
                },
                definition: Some(def.clone()),
                snapshot: None,
            },
        );
        save_store(&dir, &initial_store).unwrap();

        let mut model = test_model();
        let mut sync = Sync::load_at(&dir, &mut model, true, now, today, now_inst);

        // Loaded custom pool exposes custom=true & has_harness=true and schedules 5s cold-start.
        let view = model
            .credit_pools
            .iter()
            .find(|p| p.pool_id == "acme-credits")
            .unwrap();
        assert!(view.custom);
        assert!(view.has_harness);
        assert!(view.enabled);
        assert_eq!(
            sync.runtimes["acme-credits"].next.unwrap().duration_since(now_inst),
            Duration::from_secs(5)
        );

        // Fetch via real quota_adapters::harness::fetch_credit_pool and apply outcome.
        let spec = sync.validate_start_sync(&model, "acme-credits", false).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let fetched = rt.block_on(quota_adapters::harness::fetch_credit_pool(
            &spec,
            spec.harness.as_ref().unwrap(),
            now,
        ));
        sync.apply_harness_outcome(&dir, &mut model, "acme-credits", fetched, now, today, now_inst);

        let view = model
            .credit_pools
            .iter()
            .find(|p| p.pool_id == "acme-credits")
            .unwrap();
        assert_eq!(view.sync_status, PoolSyncStatus::Synced);
        assert_eq!(view.remaining_minor, Some(6_400));
        assert_eq!(view.remaining_text_en.as_deref(), Some("64 credits"));
        assert_eq!(view.organization.as_deref(), Some("Acme Labs"));
        assert_eq!(view.freshness, PoolFreshness::Fresh);
        assert_eq!(model.widget_credit_pools().len(), 1);
        assert_eq!(
            sync.runtimes["acme-credits"].next.unwrap().duration_since(now_inst),
            Duration::from_secs(120)
        );

        // Parse error preserves cached snapshot and applies exponential backoff (120s -> 240s).
        let t1 = now_inst + Duration::from_secs(10);
        sync.apply_harness_outcome(
            &dir,
            &mut model,
            "acme-credits",
            Err("invalid_response"),
            now,
            today,
            t1,
        );
        let view = model
            .credit_pools
            .iter()
            .find(|p| p.pool_id == "acme-credits")
            .unwrap();
        assert_eq!(view.sync_status, PoolSyncStatus::ParseError);
        assert_eq!(view.remaining_minor, Some(6_400));
        assert!(view.error.is_some());
        assert_eq!(
            sync.runtimes["acme-credits"].next.unwrap().duration_since(t1),
            Duration::from_secs(120)
        );

        sync.apply_harness_outcome(
            &dir,
            &mut model,
            "acme-credits",
            Err("file_unavailable"),
            now,
            today,
            t1,
        );
        assert_eq!(
            sync.runtimes["acme-credits"].next.unwrap().duration_since(t1),
            Duration::from_secs(240)
        );

        // AuthRequired pauses automatic polling (`next == None`) while preserving cached snapshot.
        sync.apply_harness_outcome(
            &dir,
            &mut model,
            "acme-credits",
            Err("auth_required"),
            now,
            today,
            t1,
        );
        assert_eq!(sync.runtimes["acme-credits"].next, None);
        let view = model
            .credit_pools
            .iter()
            .find(|p| p.pool_id == "acme-credits")
            .unwrap();
        assert_eq!(view.sync_status, PoolSyncStatus::AuthRequired);
        assert_eq!(view.remaining_minor, Some(6_400));

        // Disabling automatic sync allows manual recording, and disconnect keeps definition intact.
        sync.configure_at(&dir, &mut model, "acme-credits", false, true, now, today, t1)
            .unwrap();
        sync.save_manual_at(
            &dir,
            &mut model,
            "acme-credits",
            Some(10_000),
            Some(5_000),
            Vec::new(),
            false,
            now,
            today,
        )
        .unwrap();
        let view = model
            .credit_pools
            .iter()
            .find(|p| p.pool_id == "acme-credits")
            .unwrap();
        assert_eq!(view.remaining_minor, Some(5_000));
        assert!(view.custom);

        sync.disconnect_at(&dir, &mut model, "acme-credits", true, now, today)
            .unwrap();
        assert_eq!(
            sync.store.pools["acme-credits"].definition.as_ref(),
            Some(&def)
        );
        assert!(sync.store.pools["acme-credits"].snapshot.is_none());

        let _ = fs::remove_dir_all(&dir);
    }
}
