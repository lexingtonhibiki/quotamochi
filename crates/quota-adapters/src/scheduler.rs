use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex},
    time::Duration,
};

use chrono::{DateTime, TimeDelta, Utc};
use quota_core::{
    config::{AccountConfig, HarnessConfig, DESKTOP_POLL_RANGE},
    state_machine::{apply_outcome, apply_staleness},
    QuotaSnapshot, Source, Status,
};
use quota_storage::{AuditKind, Storage};
use tokio::{
    sync::{Mutex as AsyncMutex, Notify, OwnedMutexGuard, Semaphore},
    task::{JoinHandle, JoinSet},
    time::Instant,
};

use crate::fetch_account;

const MAX_CONCURRENT: usize = 3;
const MAX_SLEEP: Duration = Duration::from_secs(60);
const LOCK_RETRY_DELAY: Duration = Duration::from_millis(50);
const ZERO_RETRY_AFTER_COOLDOWN_SECS: u64 = 300;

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
    wake: Arc<Notify>,
    on_update: Box<OnUpdate>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.wake.notify_waiters();
        self.wake.notify_one();
    }
}

struct NotifyOnDrop<T> {
    permit: Option<T>,
    wake: Arc<Notify>,
}

impl<T> NotifyOnDrop<T> {
    fn new(permit: T, wake: Arc<Notify>) -> Self {
        Self {
            permit: Some(permit),
            wake,
        }
    }
}

impl<T> Drop for NotifyOnDrop<T> {
    fn drop(&mut self) {
        self.permit.take();
        self.wake.notify_one();
    }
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
    external_login: bool,
    failures: u32,
    next_due: DateTime<Utc>,
    last_successful_start: Option<DateTime<Utc>>,
    retry_at: Option<DateTime<Utc>>,
    stale_retry_at: Option<DateTime<Utc>>,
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
            // AGY can be signed back in outside this process without changing
            // the saved account. Recheck once on startup, then back off.
            let external_login = config.account.provider == crate::antigravity::PROVIDER
                && config.harness.is_none();
            let auth_paused =
                !external_login && matching.is_some_and(|s| s.status == Status::AuthExpired);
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
                        external_login,
                        failures: 0,
                        next_due: Utc::now(),
                        last_successful_start: None,
                        retry_at,
                        stale_retry_at: None,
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
            wake: Arc::new(Notify::new()),
            on_update: Box::new(on_update),
        })))
    }

    pub fn set_shared_interval(&self, seconds: u64) {
        debug_assert!(DESKTOP_POLL_RANGE.contains(&seconds));
        self.0
            .shared_interval_seconds
            .store(seconds, Ordering::Release);
        self.notify();
    }

    fn shared_interval(&self) -> u64 {
        self.0.shared_interval_seconds.load(Ordering::Acquire)
    }

    fn notify(&self) {
        self.0.wake.notify_one();
    }

    /// Retain the handle to stop the loop with abort; dropping the scheduler also stops it.
    pub fn start(&self) -> JoinHandle<()> {
        let scheduler = Arc::downgrade(&self.0);
        let wake = self.0.wake.clone();
        tokio::spawn(async move {
            let mut pending = JoinSet::new();
            loop {
                while pending.try_join_next().is_some() {}

                // Register our waiter BEFORE upgrading/reading state so any
                // notification arriving during the scan cannot be lost.
                let mut notified = std::pin::pin!(wake.notified());
                if notified.as_mut().enable() {
                    // Consume any pre-scan permit and re-register cleanly.
                    notified.set(wake.notified());
                    let _ = notified.as_mut().enable();
                }

                let Some(inner) = scheduler.upgrade() else {
                    break;
                };
                let next_sleep = Self(inner).scan_and_schedule(&mut pending);

                match next_sleep {
                    Some(deadline) => {
                        tokio::select! {
                            _ = tokio::time::sleep_until(deadline) => {}
                            _ = &mut notified => {}
                            _ = pending.join_next(), if !pending.is_empty() => {}
                        }
                    }
                    None => {
                        tokio::select! {
                            _ = &mut notified => {}
                            _ = pending.join_next(), if !pending.is_empty() => {}
                        }
                    }
                }
            }
        })
    }

    fn scan_and_schedule(&self, pending: &mut JoinSet<()>) -> Option<Instant> {
        let now = Utc::now();
        let instant_now = Instant::now();
        let shared_interval = self.shared_interval();
        let mut earliest: Option<DateTime<Utc>> = None;
        let mut retry_soon = false;

        for (id, account) in &self.0.accounts {
            let Ok(state) = account.state.clone().try_lock_owned() else {
                retry_soon = true;
                continue;
            };
            let config = &self.0.configs[account.config_index];
            let min_poll = min_poll_seconds(config);

            let next_poll = state.next_poll_at(shared_interval, min_poll);
            let due = next_poll.is_some_and(|at| at <= now);
            let mut refresh_in_flight = false;

            let matching_snapshot = state
                .snapshot
                .as_ref()
                .filter(|s| s.account.provider == config.account.provider);
            let stale_retry_pending = state.stale_retry_at.filter(|&retry| retry > now);
            let stale_snapshot = if stale_retry_pending.is_none() {
                matching_snapshot.and_then(|s| apply_staleness(s, config.ttl_seconds, now))
            } else {
                None
            };
            let next_stale = if stale_snapshot.is_some() {
                None
            } else if let Some(retry) = stale_retry_pending
                .filter(|_| matching_snapshot.is_some_and(|s| s.status == Status::Healthy))
            {
                Some(retry)
            } else {
                matching_snapshot.and_then(|s| next_stale_at(s, config.ttl_seconds))
            };

            if let Some(stale) = stale_snapshot {
                let scheduler = self.clone();
                pending.spawn(async move {
                    let _ = scheduler
                        .persist(state, stale, AuditKind::Stale, now, None)
                        .await;
                });
            } else {
                drop(state);
            }

            if due {
                if let Ok(permit) = account.in_flight.clone().try_acquire_owned() {
                    refresh_in_flight = true;
                    let scheduler = self.clone();
                    let id = id.clone();
                    pending.spawn(async move {
                        let _guard = NotifyOnDrop::new(permit, scheduler.0.wake.clone());
                        let account = &scheduler.0.accounts[&id];
                        if scheduler.refresh(account, false, true).await.is_err() {
                            let mut state = account.state.lock().await;
                            state.next_due = after(Utc::now(), 30);
                            state.last_successful_start = None;
                        }
                    });
                } else {
                    // Already being refreshed; NotifyOnDrop wakes the loop once released.
                    refresh_in_flight = true;
                }
            }

            if !refresh_in_flight {
                if let Some(poll_at) = next_poll {
                    update_earliest(&mut earliest, poll_at);
                }
            }
            if let Some(stale_at) = next_stale {
                update_earliest(&mut earliest, stale_at);
            }
        }

        compute_sleep_deadline(now, instant_now, earliest, retry_soon)
    }

    pub async fn refresh_now(
        &self,
        account_id: &str,
        force: bool,
    ) -> Result<Option<QuotaSnapshot>, String> {
        let account = self.account(account_id)?;
        let Ok(permit) = account.in_flight.try_acquire() else {
            return Ok(None);
        };
        let _guard = NotifyOnDrop::new(permit, self.0.wake.clone());
        self.refresh(account, force, false).await
    }

    pub async fn bump_credential_version(&self, account_id: &str) -> Result<(), String> {
        {
            let mut state = self.account(account_id)?.state.lock().await;
            state.reset_credential();
        }
        self.notify();
        Ok(())
    }

    pub async fn set_enabled(&self, account_id: &str, enabled: bool) -> Result<(), String> {
        {
            let mut state = self.account(account_id)?.state.lock().await;
            if enabled && !state.enabled {
                state.reset_credential();
            }
            state.enabled = enabled;
        }
        self.notify();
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
        let config = &self.0.configs[account.config_index];
        let min_poll = min_poll_seconds(config);
        let credential_version = {
            let state = account.state.lock().await;
            let now = Utc::now();
            if !state.can_refresh(now, force)
                || (automatic && state.due_at(self.shared_interval(), min_poll) > now)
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
                || (automatic && state.due_at(self.shared_interval(), min_poll) > now)
            {
                return Ok(None);
            }
        }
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
            Status::AuthExpired if state.external_login => {
                (AuditKind::Failed, state.failures.saturating_add(1), None)
            }
            Status::AuthExpired => (AuditKind::Failed, 0, None),
            Status::RateLimited => {
                let failures = state.failures.saturating_add(1);
                let retry_at = rate_limit_retry_at(
                    now,
                    snapshot.attempted_at,
                    snapshot.retry_at,
                    failures,
                );
                (AuditKind::Failed, failures, Some(retry_at))
            }
            _ => {
                let failures = state.failures.saturating_add(1);
                let delay = 30_u64 * (1 << failures.saturating_sub(1).min(7));
                let local = after(now, delay.min(3600));
                let retry_at = Some(snapshot.retry_at.map_or(local, |server| server.max(local)));
                (AuditKind::Failed, failures, retry_at)
            }
        };
        snapshot.retry_at = retry_at;
        let next_due = if snapshot.status == Status::AuthExpired && state.external_login {
            // Interactive refresh remains available. Never open a login prompt from polling.
            after(now, external_login_backoff_seconds(failures))
        } else {
            retry_at.unwrap_or_else(|| after(now, poll_delay(config, snapshot.revision)))
        };
        let snapshot = self
            .persist(
                state,
                snapshot,
                kind,
                now,
                Some((failures, next_due, started_at)),
            )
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
        let result = tokio::task::spawn_blocking(move || {
            if let Err(err) = storage
                .lock()
                .map_err(|_| "quota database unavailable".to_owned())
                .and_then(|mut db| db.save_poll_update(&snapshot, kind, now))
            {
                if matches!(kind, AuditKind::Stale) {
                    state.stale_retry_at = Some(after(Utc::now(), 30));
                }
                return Err(err);
            }
            if let Some((failures, next_due, started_at)) = schedule {
                state.auth_paused = !state.external_login && snapshot.status == Status::AuthExpired;
                state.failures = failures;
                state.retry_at = snapshot.retry_at;
                state.next_due = next_due;
                state.last_successful_start =
                    (snapshot.status == Status::Healthy).then_some(started_at);
            }
            state.stale_retry_at = None;
            state.snapshot = Some(snapshot.clone());
            (inner.on_update)(&snapshot);
            Ok(snapshot)
        })
        .await;
        self.notify();
        result.map_err(|_| "quota persistence task failed".to_owned())?
    }
}

impl PollState {
    fn due_at(&self, shared_interval: u64, min_poll: u64) -> DateTime<Utc> {
        match (shared_interval, self.last_successful_start) {
            (0, _) | (_, None) => self.next_due,
            (seconds, Some(started_at)) => after(started_at, seconds.max(min_poll)),
        }
    }

    fn next_poll_at(&self, shared_interval: u64, min_poll: u64) -> Option<DateTime<Utc>> {
        if !self.enabled || self.auth_paused {
            return None;
        }
        let due = self.due_at(shared_interval, min_poll);
        Some(self.retry_at.map_or(due, |retry| due.max(retry)))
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
        self.stale_retry_at = None;
        self.next_due = Utc::now();
        self.last_successful_start = None;
    }
}

fn next_stale_at(snapshot: &QuotaSnapshot, ttl_seconds: u64) -> Option<DateTime<Utc>> {
    if snapshot.status != Status::Healthy {
        return None;
    }
    let observed = snapshot.observed_at?;
    let ttl = TimeDelta::try_seconds(i64::try_from(ttl_seconds).ok()?)?;
    // `apply_staleness` transitions strictly after `observed + ttl` (`now - observed > ttl`).
    // Adding 1ms past the inclusive boundary prevents waking early on sub-ms rounding.
    observed
        .checked_add_signed(ttl)?
        .checked_add_signed(TimeDelta::milliseconds(1))
}

fn update_earliest(earliest: &mut Option<DateTime<Utc>>, candidate: DateTime<Utc>) {
    *earliest = Some(match *earliest {
        Some(current) => current.min(candidate),
        None => candidate,
    });
}

fn compute_sleep_deadline(
    now: DateTime<Utc>,
    instant_now: Instant,
    earliest: Option<DateTime<Utc>>,
    retry_soon: bool,
) -> Option<Instant> {
    let delay = match earliest {
        Some(target) => {
            let wait = target
                .signed_duration_since(now)
                .to_std()
                .unwrap_or(Duration::ZERO);
            let cap = if retry_soon {
                LOCK_RETRY_DELAY
            } else {
                MAX_SLEEP
            };
            Some(wait.min(cap))
        }
        None if retry_soon => Some(LOCK_RETRY_DELAY),
        None => None,
    };
    delay.map(|wait| instant_now + wait)
}

pub fn min_poll_seconds(config: &AccountConfig) -> u64 {
    if matches!(config.harness, Some(HarnessConfig::File { .. })) {
        return 10;
    }
    match config.account.provider.as_str() {
        crate::antigravity::PROVIDER if config.harness.is_none() => 300,
        "codex" if config.harness.is_none() => 60,
        _ => 10,
    }
}

fn rate_limit_retry_at(
    now: DateTime<Utc>,
    attempted_at: Option<DateTime<Utc>>,
    server_retry: Option<DateTime<Utc>>,
    failures: u32,
) -> DateTime<Utc> {
    let delay = 30_u64 * (1 << failures.saturating_sub(1).min(7));
    let local = after(now, delay.min(3600));
    match server_retry {
        Some(server) if server <= now || attempted_at.is_some_and(|at| server <= at) => {
            local.max(after(now, ZERO_RETRY_AFTER_COOLDOWN_SECS))
        }
        Some(server) => server.max(local),
        None => local,
    }
}

fn external_login_backoff_seconds(failures: u32) -> u64 {
    (60_u64 << failures.saturating_sub(1).min(4)).min(900)
}

fn poll_delay(config: &AccountConfig, revision: u64) -> u64 {
    let floor = min_poll_seconds(config);
    let interval = config.poll_interval_seconds().max(floor);
    let mut seed = DefaultHasher::new();
    (&config.account.id, revision).hash(&mut seed);
    let delta = interval / 10;
    interval
        .saturating_sub(delta)
        .saturating_add(seed.finish() % (2 * delta + 1))
        .max(floor)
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

#[cfg(test)]
mod tests {
    use super::*;
    use quota_core::{config::CredentialRef, Account, Batch};

    fn sample_config(id: &str, provider: &str, harness: Option<HarnessConfig>) -> AccountConfig {
        AccountConfig {
            account: Account {
                id: id.into(),
                provider: provider.into(),
                alias: id.into(),
                name: id.into(),
            },
            enabled: true,
            credential: CredentialRef::None,
            harness,
            base_url: None,
            cli_path: None,
            poll_seconds: 0,
            ttl_seconds: 900,
        }
    }

    fn sample_state(now: DateTime<Utc>) -> PollState {
        PollState {
            enabled: true,
            credential_version: 0,
            auth_paused: false,
            external_login: false,
            failures: 0,
            next_due: after(now, 120),
            last_successful_start: Some(now),
            retry_at: None,
            stale_retry_at: None,
            snapshot: None,
        }
    }

    #[test]
    fn next_poll_at_honors_enabled_auth_shared_interval_retry_and_external_login() {
        let now = Utc::now();
        let mut state = sample_state(now);

        assert_eq!(state.next_poll_at(0, 10), Some(after(now, 120)));
        assert_eq!(state.next_poll_at(30, 10), Some(after(now, 30)));

        // Per-provider poll floors clamp aggressive desktop sampling intervals.
        assert_eq!(state.next_poll_at(10, 60), Some(after(now, 60)));
        assert_eq!(state.next_poll_at(10, 300), Some(after(now, 300)));

        // When retry_at is later than due_at (e.g. startup from cached 429), wait for retry_at.
        state.retry_at = Some(after(now, 90));
        assert_eq!(state.next_poll_at(30, 10), Some(after(now, 90)));

        // External login auth failure clears last_successful_start and uses next_due backoff.
        state.retry_at = None;
        state.external_login = true;
        state.last_successful_start = None;
        state.next_due = after(now, external_login_backoff_seconds(3));
        assert_eq!(state.next_poll_at(10, 300), Some(after(now, 240)));

        // Disabled or auth_paused accounts produce no poll deadline.
        state.auth_paused = true;
        assert_eq!(state.next_poll_at(10, 10), None);
        state.auth_paused = false;
        state.enabled = false;
        assert_eq!(state.next_poll_at(10, 10), None);
    }

    #[test]
    fn min_poll_seconds_enforces_provider_floors_and_poll_delay_respects_them() {
        let agy = sample_config("agy", crate::antigravity::PROVIDER, None);
        let codex = sample_config("cx", "codex", None);
        let claude_file = sample_config(
            "claude",
            "claude-code",
            Some(HarnessConfig::File {
                path: PathBuf::from("C:/tmp/claude.json"),
            }),
        );
        let agy_file = sample_config(
            "agy-file",
            crate::antigravity::PROVIDER,
            Some(HarnessConfig::File {
                path: PathBuf::from("C:/tmp/agy.json"),
            }),
        );
        assert_eq!(min_poll_seconds(&agy), 300);
        assert_eq!(min_poll_seconds(&codex), 60);
        assert_eq!(min_poll_seconds(&claude_file), 10);
        assert_eq!(min_poll_seconds(&agy_file), 10);

        for rev in 1..=20 {
            assert!(poll_delay(&agy, rev) >= 300);
            assert!(poll_delay(&codex, rev) >= 60);
        }
    }

    #[test]
    fn rate_limit_retry_after_zero_enforces_300s_cooldown_floor() {
        let now = Utc::now();
        // HTTP 429 with Retry-After: 0 (server <= now) enforces >= 300s cooldown floor.
        assert_eq!(
            rate_limit_retry_at(now, Some(now), Some(now), 1),
            after(now, 300)
        );
        // Past Retry-After HTTP-date also enforces >= 300s cooldown floor.
        assert_eq!(
            rate_limit_retry_at(now, Some(now), Some(now - TimeDelta::seconds(5)), 2),
            after(now, 300)
        );
        // Escalation beyond 300s continues normally on repeated failures.
        assert_eq!(
            rate_limit_retry_at(now, Some(now), Some(now), 5),
            after(now, 480)
        );
        // Explicit positive Retry-After honors server.max(local) without overriding.
        assert_eq!(
            rate_limit_retry_at(now, Some(now), Some(after(now, 120)), 1),
            after(now, 120)
        );
        assert_eq!(
            rate_limit_retry_at(now, Some(now), Some(after(now, 1)), 2),
            after(now, 60)
        );
    }

    #[test]
    fn external_login_backoff_matches_1m_2m_4m_8m_15m_schedule() {
        assert_eq!(external_login_backoff_seconds(1), 60);
        assert_eq!(external_login_backoff_seconds(2), 120);
        assert_eq!(external_login_backoff_seconds(3), 240);
        assert_eq!(external_login_backoff_seconds(4), 480);
        assert_eq!(external_login_backoff_seconds(5), 900);
        assert_eq!(external_login_backoff_seconds(9), 900);
    }

    #[test]
    fn next_stale_at_crosses_apply_staleness_boundary_and_ignores_non_healthy() {
        let now = Utc::now();
        let mut snapshot = Batch::demo_at(now).accounts.remove(0);
        let stale_at = next_stale_at(&snapshot, 60).expect("healthy snapshot has staleness deadline");
        assert!(apply_staleness(&snapshot, 60, after(now, 60)).is_none());
        assert!(apply_staleness(&snapshot, 60, stale_at).is_some());
        assert!(next_stale_at(&snapshot, u64::MAX).is_none());

        snapshot.status = Status::StaleCache;
        assert!(next_stale_at(&snapshot, 60).is_none());
        snapshot.status = Status::AuthExpired;
        assert!(next_stale_at(&snapshot, 60).is_none());
    }

    #[test]
    fn compute_sleep_deadline_caps_long_waits_and_sleeps_indefinitely_when_idle() {
        let now = Utc::now();
        let base = Instant::now();
        assert_eq!(compute_sleep_deadline(now, base, None, false), None);
        assert_eq!(
            compute_sleep_deadline(now, base, None, true),
            Some(base + LOCK_RETRY_DELAY)
        );
        assert_eq!(
            compute_sleep_deadline(now, base, Some(after(now, 15)), false),
            Some(base + Duration::from_secs(15))
        );
        assert_eq!(
            compute_sleep_deadline(now, base, Some(after(now, 900)), false),
            Some(base + MAX_SLEEP)
        );
    }

    #[tokio::test]
    async fn set_shared_interval_shortening_wakes_sleeping_scheduler_immediately() {
        let dir = tempfile::tempdir().unwrap();
        let account = Account {
            id: "interval-wake".into(),
            provider: "opendesign".into(),
            alias: "interval-wake".into(),
            name: "interval-wake".into(),
        };
        let mut sample = Batch::demo_at(Utc::now()).accounts.remove(0);
        sample.account = account.clone();
        let file = dir.path().join("sample.json");
        std::fs::write(&file, serde_json::to_vec(&sample).unwrap()).unwrap();

        let config = AccountConfig {
            account,
            enabled: true,
            credential: CredentialRef::None,
            harness: Some(HarnessConfig::File { path: file }),
            base_url: None,
            cli_path: None,
            poll_seconds: 3600,
            ttl_seconds: 3600,
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let scheduler = Scheduler::new(
            Storage::open(dir.path()).unwrap(),
            vec![config],
            None,
            move |snapshot| {
                let _ = tx.send(snapshot.revision);
            },
        )
        .unwrap();
        scheduler.set_shared_interval(60);

        // Pretend a poll already succeeded 20s ago so shared_interval=60 sleeps 40s,
        // while shortening to shared_interval=10 makes it immediately overdue.
        {
            let now = Utc::now();
            let mut state = scheduler.0.accounts["interval-wake"].state.lock().await;
            state.last_successful_start = Some(now - TimeDelta::seconds(20));
            state.next_due = after(now, 3600);
        }

        let runner = scheduler.start();
        assert!(
            tokio::time::timeout(Duration::from_millis(120), rx.recv())
                .await
                .is_err(),
            "scheduler should be sleeping on the 60s shared interval"
        );

        let started = Instant::now();
        scheduler.set_shared_interval(10);
        let revision = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .expect("shortening shared_interval should wake scheduler immediately")
            .expect("update channel open");
        assert_eq!(revision, 1);
        assert!(started.elapsed() < Duration::from_secs(2));

        // Dropping Scheduler must wake and terminate the loop without abort().
        drop(scheduler);
        tokio::time::timeout(Duration::from_secs(2), runner)
            .await
            .expect("dropping scheduler stops event loop promptly")
            .unwrap();
    }
}
