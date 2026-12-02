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

pub fn apply_staleness(
    snapshot: &QuotaSnapshot,
    ttl_secs: u64,
    now: DateTime<Utc>,
) -> Option<QuotaSnapshot> {
    let ttl = TimeDelta::try_seconds(i64::try_from(ttl_secs).ok()?)?;
    if snapshot.status != Status::Healthy
        || now - snapshot.observed_at? <= ttl
        || snapshot.revision >= MAX_REVISION
    {
        return None;
    }
    let mut stale = snapshot.clone();
    stale.revision += 1;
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
}
