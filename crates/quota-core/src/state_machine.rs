use chrono::{DateTime, TimeDelta, Utc};

use crate::{valid_id, validation::MAX_REVISION, Account, QuotaSnapshot, Source, Status};

#[derive(Debug)]
pub enum FetchOutcome {
    Success(QuotaSnapshot),
    TransientError {
        code: String,
        attempted_at: DateTime<Utc>,
    },
    RateLimited {
        code: String,
        attempted_at: DateTime<Utc>,
        retry_at: DateTime<Utc>,
    },
    AuthExpired {
        code: String,
        attempted_at: DateTime<Utc>,
    },
    AdapterError {
        code: String,
        attempted_at: DateTime<Utc>,
        preserve_history: bool,
    },
}

pub fn apply_outcome(
    previous: Option<&QuotaSnapshot>,
    account: &Account,
    source: Source,
    outcome: FetchOutcome,
) -> Result<QuotaSnapshot, String> {
    let previous = previous.filter(|s| s.account.id == account.id);
    let revision = previous.map_or(1, |s| s.revision.saturating_add(1));
    if let FetchOutcome::Success(mut snapshot) = outcome {
        snapshot.validate()?;
        if snapshot.status != Status::Healthy
            || snapshot.account.id != account.id
            || snapshot.account.provider != account.provider
        {
            return Err("invalid_success_snapshot".into());
        }
        snapshot.account = account.clone();
        snapshot.source = source;
        snapshot.revision = revision;
        snapshot.validate()?;
        return Ok(snapshot);
    }

    let history =
        previous.filter(|s| s.account.provider == account.provider && s.observed_at.is_some());
    let (status, code, attempted_at, retry_at, preserve) = match outcome {
        FetchOutcome::Success(_) => unreachable!(),
        FetchOutcome::TransientError { code, attempted_at } => (
            if history.is_some() {
                Status::StaleCache
            } else {
                Status::AdapterError
            },
            code,
            attempted_at,
            None,
            true,
        ),
        FetchOutcome::RateLimited {
            code,
            attempted_at,
            retry_at,
        } => (
            Status::RateLimited,
            code,
            attempted_at,
            Some(retry_at),
            true,
        ),
        FetchOutcome::AuthExpired { code, attempted_at } => {
            (Status::AuthExpired, code, attempted_at, None, true)
        }
        FetchOutcome::AdapterError {
            code,
            attempted_at,
            preserve_history,
        } => (
            Status::AdapterError,
            code,
            attempted_at,
            None,
            preserve_history,
        ),
    };
    let history = history.filter(|_| preserve);
    let code = code.trim().to_ascii_lowercase();
    let snapshot = QuotaSnapshot {
        schema_version: 1,
        revision,
        account: account.clone(),
        source,
        status,
        observed_at: history.and_then(|s| s.observed_at),
        attempted_at: Some(attempted_at),
        retry_at,
        problem: Some(if valid_id(&code) {
            code
        } else {
            "adapter_error".into()
        }),
        meters: history.map_or_else(Vec::new, |s| s.meters.clone()),
        model_usage: history.map_or_else(Vec::new, |s| s.model_usage.clone()),
    };
    snapshot.validate()?;
    Ok(snapshot)
}

// Small allowance for clock drift between the machine that recorded an
// observation and the one displaying it. Anything further ahead cannot be a
// normal sample and must not stay healthy until local time catches up.
const MAX_CLOCK_SKEW_SECS: i64 = 5 * 60;

fn max_clock_skew() -> TimeDelta {
    TimeDelta::seconds(MAX_CLOCK_SKEW_SECS)
}

pub fn apply_staleness(
    snapshot: &QuotaSnapshot,
    ttl_secs: u64,
    now: DateTime<Utc>,
) -> Option<QuotaSnapshot> {
    if snapshot.status != Status::Healthy {
        return None;
    }
    let observed = snapshot.observed_at?;
    // Future-skew checking is independent of TTL, so even a very permissive
    // TTL cannot keep an impossible timestamp healthy.
    if observed.signed_duration_since(now) <= max_clock_skew() {
        let ttl = TimeDelta::try_seconds(i64::try_from(ttl_secs).ok()?)?;
        if now.signed_duration_since(observed) <= ttl {
            return None;
        }
    }
    let mut stale = snapshot.clone();
    // At the revision ceiling the counter cannot advance, but the status and
    // problem still change, so the sample never remains Healthy indefinitely.
    stale.revision = stale.revision.saturating_add(1).min(MAX_REVISION);
    stale.status = Status::StaleCache;
    stale.problem = Some("cache_stale".into());
    Some(stale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Batch;

    #[test]
    fn transitions_preserve_or_clear_observation_as_requested() {
        let now = Utc::now();
        let previous = Batch::demo_at(now).accounts.remove(0);
        let account = &previous.account;
        let attempted_at = now + TimeDelta::seconds(30);
        let retry_at = attempted_at + TimeDelta::minutes(1);
        let cases = [
            (
                FetchOutcome::TransientError {
                    code: " TIMEOUT ".into(),
                    attempted_at,
                },
                Status::StaleCache,
                "timeout",
                true,
            ),
            (
                FetchOutcome::RateLimited {
                    code: "http_429".into(),
                    attempted_at,
                    retry_at,
                },
                Status::RateLimited,
                "http_429",
                true,
            ),
            (
                FetchOutcome::AuthExpired {
                    code: "other@example.test".into(),
                    attempted_at,
                },
                Status::AuthExpired,
                "adapter_error",
                true,
            ),
            (
                FetchOutcome::AdapterError {
                    code: "invalid_response".into(),
                    attempted_at,
                    preserve_history: true,
                },
                Status::AdapterError,
                "invalid_response",
                true,
            ),
            (
                FetchOutcome::AdapterError {
                    code: "unsupported".into(),
                    attempted_at,
                    preserve_history: false,
                },
                Status::AdapterError,
                "unsupported",
                false,
            ),
        ];
        for (outcome, status, code, keeps) in cases {
            let next = apply_outcome(Some(&previous), account, Source::Live, outcome).unwrap();
            assert_eq!(next.status, status);
            assert_eq!(next.revision, previous.revision + 1);
            assert_eq!(next.problem.as_deref(), Some(code));
            assert_eq!(next.attempted_at, Some(attempted_at));
            assert_eq!(
                next.retry_at,
                (status == Status::RateLimited).then_some(retry_at)
            );
            assert_eq!(next.observed_at, keeps.then_some(now));
            assert_eq!(
                next.meters.len(),
                if keeps { previous.meters.len() } else { 0 }
            );
            assert_eq!(
                next.model_usage.len(),
                if keeps { previous.model_usage.len() } else { 0 }
            );
            assert!(apply_staleness(&next, 0, retry_at).is_none());
            let recovered = apply_outcome(
                Some(&next),
                account,
                Source::Live,
                FetchOutcome::Success(previous.clone()),
            )
            .unwrap();
            assert_eq!(recovered.status, Status::Healthy);
            assert_eq!(recovered.revision, next.revision + 1);
            assert!(recovered.problem.is_none() && recovered.retry_at.is_none());
        }
        let cold = apply_outcome(
            None,
            account,
            Source::Live,
            FetchOutcome::TransientError {
                code: "timeout".into(),
                attempted_at,
            },
        )
        .unwrap();
        assert_eq!(cold.status, Status::AdapterError);
        assert_eq!(cold.revision, 1);
        assert!(
            cold.observed_at.is_none() && cold.meters.is_empty() && cold.model_usage.is_empty()
        );
        let mut invalid = previous.clone();
        invalid.meters[0].id.clear();
        assert!(
            apply_outcome(None, account, Source::Live, FetchOutcome::Success(invalid)).is_err()
        );
    }

    #[test]
    fn ttl_is_strict_and_keeps_attempt() {
        let now = Utc::now();
        let snapshot = Batch::demo_at(now).accounts.remove(0);
        let boundary = now + TimeDelta::seconds(60);
        assert!(apply_staleness(&snapshot, 60, boundary).is_none());
        let stale = apply_staleness(&snapshot, 60, boundary + TimeDelta::nanoseconds(1)).unwrap();
        assert_eq!(stale.status, Status::StaleCache);
        assert_eq!(stale.problem.as_deref(), Some("cache_stale"));
        assert_eq!(stale.observed_at, snapshot.observed_at);
        assert_eq!(stale.attempted_at, snapshot.attempted_at);
        assert_eq!(stale.revision, snapshot.revision + 1);
        assert!(apply_staleness(&snapshot, u64::MAX, boundary).is_none());
    }

    #[test]
    fn future_timestamps_beyond_tolerance_are_stale() {
        let now = Utc::now();
        let snapshot = Batch::demo_at(now).accounts.remove(0);
        let observed = snapshot.observed_at.expect("sample observation");
        let skew = max_clock_skew();
        // Timestamps slightly ahead of the local clock tolerate small skew.
        assert!(
            apply_staleness(&snapshot, 3600, observed - skew).is_none(),
            "the documented skew boundary is inclusive"
        );
        let ahead = apply_staleness(&snapshot, 3600, observed - skew - TimeDelta::nanoseconds(1))
            .expect("an observation beyond the skew allowance is stale");
        assert_eq!(ahead.status, Status::StaleCache);
        assert_eq!(ahead.problem.as_deref(), Some("cache_stale"));
        assert_eq!(ahead.observed_at, snapshot.observed_at);
        assert_eq!(ahead.revision, snapshot.revision + 1);

        let far = apply_staleness(&snapshot, u64::MAX, observed - TimeDelta::hours(2))
            .expect("a far-future observation ignores even an unrepresentable TTL");
        assert_eq!(far.status, Status::StaleCache);
        assert_eq!(far.revision, snapshot.revision + 1);

        // Normal recent samples keep their existing strict TTL behavior.
        assert!(apply_staleness(&snapshot, 3600, observed + TimeDelta::seconds(1)).is_none());
        assert!(apply_staleness(&snapshot, 3600, observed + TimeDelta::seconds(3600)).is_none());
        let old = apply_staleness(&snapshot, 3600, observed + TimeDelta::seconds(3601))
            .expect("an old sample still expires");
        assert_eq!(old.status, Status::StaleCache);
    }

    #[test]
    fn revision_ceiling_does_not_keep_expired_samples_healthy() {
        let now = Utc::now();
        let mut snapshot = Batch::demo_at(now).accounts.remove(0);
        snapshot.revision = MAX_REVISION;
        let stale = apply_staleness(&snapshot, 0, now + TimeDelta::seconds(1))
            .expect("a sample at the revision ceiling still becomes stale");
        assert_eq!(stale.status, Status::StaleCache);
        assert_eq!(stale.revision, MAX_REVISION);
        stale.validate().expect("the stale snapshot stays valid");
    }
}
