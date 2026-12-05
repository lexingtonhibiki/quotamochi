use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex},
    time::Duration,
};

use chrono::{DateTime, TimeDelta, Utc};
use quota_core::{
    config::{AccountConfig, DESKTOP_POLL_RANGE},
    state_machine::{apply_outcome, apply_staleness},
    QuotaSnapshot, Source, Status,
};
use quota_storage::{AuditKind, Storage};
use tokio::{
    sync::{Mutex as AsyncMutex, OwnedMutexGuard, Semaphore},
    task::{JoinHandle, JoinSet},
};

use crate::fetch_account;

const MAX_CONCURRENT: usize = 3;

type OnUpdate = dyn Fn(&QuotaSnapshot) + Send + Sync;

#[derive(Clone)]
pub struct Scheduler(Arc<Inner>);

struct Inner {
    storage: Arc<Mutex<Storage>>,
    configs: Vec<AccountConfig>,
    accounts: HashMap<String, AccountPoll>,
    codex_bin: Option<PathBuf>,
    concurrency: Semaphore,
    shared_interval_seconds: AtomicU64,
    on_update: Box<OnUpdate>,
}

struct AccountPoll {
    config_index: usize,
    in_flight: Arc<Semaphore>,
    state: Arc<AsyncMutex<PollState>>,
}

struct PollState {
    enabled: bool,
    credential_version: u64,
    auth_paused: bool,
    failures: u32,
    next_due: DateTime<Utc>,
    last_successful_start: Option<DateTime<Utc>>,
    retry_at: Option<DateTime<Utc>>,
    snapshot: Option<QuotaSnapshot>,
}

impl Scheduler {
    pub fn new(
        storage: Storage,
        configs: Vec<AccountConfig>,
        codex_bin: Option<PathBuf>,
        on_update: impl Fn(&QuotaSnapshot) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let mut accounts = HashMap::new();
        for (config_index, config) in configs.iter().enumerate() {
            config.account.validate()?;
            if accounts.contains_key(&config.account.id) {
                return Err("duplicate account id".into());
            }
            let snapshot = storage.snapshot(&config.account.id)?;
            let matching = snapshot
                .as_ref()
                .filter(|s| s.account.provider == config.account.provider);
            let auth_paused = matching.is_some_and(|s| s.status == Status::AuthExpired);
            let retry_at = matching.and_then(|s| s.retry_at);
            accounts.insert(
                config.account.id.clone(),
                AccountPoll {
                    config_index,
                    in_flight: Arc::new(Semaphore::new(1)),
                    state: Arc::new(AsyncMutex::new(PollState {
                        enabled: config.enabled,
                        credential_version: 0,
                        auth_paused,
                        failures: 0,
                        next_due: Utc::now(),
                        last_successful_start: None,
                        retry_at,
                        snapshot,
                    })),
                },
            );
        }
        Ok(Self(Arc::new(Inner {
            storage: Arc::new(Mutex::new(storage)),
            configs,
            accounts,
            codex_bin,
            concurrency: Semaphore::new(MAX_CONCURRENT),
            shared_interval_seconds: AtomicU64::new(0),
            on_update: Box::new(on_update),
        })))
    }

    pub fn set_shared_interval(&self, seconds: u64) {
        debug_assert!(DESKTOP_POLL_RANGE.contains(&seconds));
        self.0.shared_interval_seconds.store(seconds, Ordering::Relaxed);
    }

    fn shared_interval(&self) -> u64 {
        self.0.shared_interval_seconds.load(Ordering::Relaxed)
    }

    /// Retain the handle to stop the loop with abort; dropping the scheduler also stops it.
    pub fn start(&self) -> JoinHandle<()> {
        let scheduler = Arc::downgrade(&self.0);
        tokio::spawn(async move {
            let mut timer = tokio::time::interval(Duration::from_secs(1));
            timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut pending = JoinSet::new();
            loop {
                tokio::select! {
                    _ = timer.tick() => {
                        let Some(inner) = scheduler.upgrade() else { break; };
                        let scheduler = Self(inner);
                        for (id, account) in &scheduler.0.accounts {
                            let Ok(state) = account.state.clone().try_lock_owned() else { continue; };
                            let config = &scheduler.0.configs[account.config_index];
                            let now = Utc::now();
                            let due = state.can_refresh(now, false)
                                && state.due_at(scheduler.shared_interval()) <= now;
                            if let Some(stale) = state.snapshot.as_ref()
                                .filter(|s| s.account.provider == config.account.provider)
                                .and_then(|s| apply_staleness(s, config.ttl_seconds, now))
                            {
                                let scheduler = scheduler.clone();
                                pending.spawn(async move {
                                    let _ = scheduler.persist(state, stale, AuditKind::Stale, now, None).await;
                                });
                            } else {
                                drop(state);
                            }
                            if let Some(in_flight) = due.then(|| account.in_flight.clone().try_acquire_owned().ok()).flatten() {
                                let scheduler = scheduler.clone();
                                let id = id.clone();
                                pending.spawn(async move {
                                    let _in_flight = in_flight;
                                    let account = &scheduler.0.accounts[&id];
                                    if scheduler.refresh(account, false, true).await.is_err() {
                                        let mut state = account.state.lock().await;
                                        state.next_due = after(Utc::now(), 30);
                                        state.last_successful_start = None;
                                    }
                                });
                            }
                        }
                    }
                    _ = pending.join_next(), if !pending.is_empty() => {}
                }
            }
        })
    }

    pub async fn refresh_now(
        &self,
        account_id: &str,
        force: bool,
    ) -> Result<Option<QuotaSnapshot>, String> {
        let account = self.account(account_id)?;
        let Ok(_in_flight) = account.in_flight.try_acquire() else {
            return Ok(None);
        };
        self.refresh(account, force, false).await
    }

    pub async fn bump_credential_version(&self, account_id: &str) -> Result<(), String> {
        let mut state = self.account(account_id)?.state.lock().await;
        state.reset_credential();
        Ok(())
    }

    pub async fn set_enabled(&self, account_id: &str, enabled: bool) -> Result<(), String> {
        let mut state = self.account(account_id)?.state.lock().await;
        if enabled && !state.enabled {
            state.reset_credential();
        }
        state.enabled = enabled;
        Ok(())
    }

    fn account(&self, id: &str) -> Result<&AccountPoll, String> {
        self.0
            .accounts
            .get(id)
            .ok_or_else(|| "unknown account".into())
    }

    async fn refresh(
        &self,
        account: &AccountPoll,
        force: bool,
        automatic: bool,
    ) -> Result<Option<QuotaSnapshot>, String> {
        let credential_version = {
            let state = account.state.lock().await;
            let now = Utc::now();
            if !state.can_refresh(now, force)
                || (automatic && state.due_at(self.shared_interval()) > now)
            {
                return Ok(None);
            }
            state.credential_version
        };
        let _permit = self
            .0
            .concurrency
            .acquire()
            .await
            .map_err(|_| "scheduler stopped")?;
        {
            let state = account.state.lock().await;
            let now = Utc::now();
            if !state.can_refresh(now, force)
                || state.credential_version != credential_version
                || (automatic && state.due_at(self.shared_interval()) > now)
            {
                return Ok(None);
            }
        }
        let config = &self.0.configs[account.config_index];
        let started_at = Utc::now();
        let outcome = fetch_account(config, &self.0.configs, self.0.codex_bin.as_deref()).await;
        drop(_permit);
        let state = account.state.clone().lock_owned().await;
        if !state.enabled || state.credential_version != credential_version {
            return Ok(None);
        }
        let now = Utc::now();
        let source = if config.harness.is_some() {
            Source::Harness
        } else {
            Source::Live
        };
        let mut snapshot =
            apply_outcome(state.snapshot.as_ref(), &config.account, source, outcome)?;
        let (kind, failures, retry_at) = match snapshot.status {
            Status::Healthy => (AuditKind::Collected, 0, None),
            Status::AuthExpired => (AuditKind::Failed, 0, None),
            _ => {
                let failures = state.failures.saturating_add(1);
                let delay = 30_u64 * (1 << failures.saturating_sub(1).min(7));
                let local = after(now, delay.min(3600));
                let retry_at = Some(snapshot.retry_at.map_or(local, |server| server.max(local)));
                (AuditKind::Failed, failures, retry_at)
            }
        };
        snapshot.retry_at = retry_at;
        let next_due =
            retry_at.unwrap_or_else(|| after(now, poll_delay(config, snapshot.revision)));
        let snapshot = self
            .persist(state, snapshot, kind, now, Some((failures, next_due, started_at)))
            .await?;
        Ok(Some(snapshot))
    }

    async fn persist(
        &self,
        mut state: OwnedMutexGuard<PollState>,
        snapshot: QuotaSnapshot,
        kind: AuditKind,
        now: DateTime<Utc>,
        schedule: Option<(u32, DateTime<Utc>, DateTime<Utc>)>,
    ) -> Result<QuotaSnapshot, String> {
        let storage = self.0.storage.clone();
        let inner = self.0.clone();
        tokio::task::spawn_blocking(move || {
            storage
                .lock()
                .map_err(|_| "quota database unavailable")?
                .save_poll_update(&snapshot, kind, now)?;
            if let Some((failures, next_due, started_at)) = schedule {
                state.auth_paused = snapshot.status == Status::AuthExpired;
                state.failures = failures;
                state.retry_at = snapshot.retry_at;
                state.next_due = next_due;
                state.last_successful_start = (snapshot.status == Status::Healthy).then_some(started_at);
            }
            state.snapshot = Some(snapshot.clone());
            (inner.on_update)(&snapshot);
            Ok(snapshot)
        })
        .await
        .map_err(|_| "quota persistence task failed".to_owned())?
    }
}

impl PollState {
    fn due_at(&self, shared_interval: u64) -> DateTime<Utc> {
        match (shared_interval, self.last_successful_start) {
            (0, _) | (_, None) => self.next_due,
            (seconds, Some(started_at)) => after(started_at, seconds),
        }
    }

    fn can_refresh(&self, now: DateTime<Utc>, force: bool) -> bool {
        self.enabled
            && !self.auth_paused
            && (force || self.retry_at.is_none_or(|retry| now >= retry))
    }

    fn reset_credential(&mut self) {
        self.credential_version = self.credential_version.wrapping_add(1);
        self.auth_paused = false;
        self.failures = 0;
        self.retry_at = None;
        self.next_due = Utc::now();
        self.last_successful_start = None;
    }
}

fn poll_delay(config: &AccountConfig, revision: u64) -> u64 {
    let interval = config.poll_interval_seconds();
    let mut seed = DefaultHasher::new();
    (&config.account.id, revision).hash(&mut seed);
    let delta = interval / 10;
    interval
        .saturating_sub(delta)
        .saturating_add(seed.finish() % (2 * delta + 1))
}

fn after(now: DateTime<Utc>, seconds: u64) -> DateTime<Utc> {
    let latest = DateTime::from_timestamp(253_402_300_799, 0).expect("last v1 timestamp");
    i64::try_from(seconds)
        .ok()
        .and_then(TimeDelta::try_seconds)
        .and_then(|delta| now.checked_add_signed(delta))
        .unwrap_or(latest)
        .min(latest)
}
