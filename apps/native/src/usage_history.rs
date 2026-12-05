use std::collections::HashMap;

use chrono::{DateTime, TimeDelta, Utc};
use quota_core::{
    format::percentage, Limit, Meter, MeterKind, QuotaSnapshot, Reset, Source, Status,
};

const CHART_HOURS: i64 = 24;
const PACE_HOURS: i64 = 6;
const BUCKET_SECONDS: i64 = 15 * 60;

#[derive(Default)]
pub(crate) struct UsageHistory(HashMap<String, Vec<QuotaSnapshot>>);

pub(crate) struct UsageTrend {
    /// Observed utilization as a percentage, oldest first.
    pub points: Vec<(DateTime<Utc>, f64)>,
    pub recent_used: f64,
    pub recent_seconds: i64,
    pub reset_at: Option<DateTime<Utc>>,
    pub exhaust_at: Option<DateTime<Utc>>,
    /// A projected endpoint before or at the reset, expressed as percent used.
    pub forecast: Option<(DateTime<Utc>, f64)>,
}

impl UsageHistory {
    pub fn load(observations: Vec<QuotaSnapshot>) -> Self {
        let mut history = Self::default();
        for observation in observations {
            history.record(&observation);
        }
        history
    }

    pub fn since(now: DateTime<Utc>) -> DateTime<Utc> {
        now - TimeDelta::hours(CHART_HOURS)
    }

    pub fn record(&mut self, snapshot: &QuotaSnapshot) {
        let Some(at) = snapshot.observed_at else {
            return;
        };
        if snapshot.status != Status::Healthy
            || snapshot.source == Source::Mock
            || !snapshot
                .meters
                .iter()
                .any(|meter| meter.kind != MeterKind::Balance)
        {
            return;
        }
        let entries = self.0.entry(snapshot.account.id.clone()).or_default();
        let bucket = at.timestamp().div_euclid(BUCKET_SECONDS);
        if entries
            .last()
            .and_then(|entry| entry.observed_at)
            .is_some_and(|last| last.timestamp().div_euclid(BUCKET_SECONDS) >= bucket)
        {
            return;
        }
        let since = Self::since(at);
        entries.retain(|entry| entry.observed_at.is_some_and(|time| time >= since));
        entries.push(snapshot.clone());
    }

    pub fn trend(
        &self,
        current: &QuotaSnapshot,
        meter: &Meter,
        previous: Option<&QuotaSnapshot>,
        now: DateTime<Utc>,
    ) -> Option<UsageTrend> {
        let at = current.observed_at?;
        if at > now || current.source == Source::Mock || meter.kind == MeterKind::Balance {
            return None;
        }
        let used = 100.0 - percentage(&meter.limit)?;
        let reset_at = match meter.reset {
            Reset::At { at } => Some(at),
            Reset::Unknown | Reset::None => None,
        };
        let since = Self::since(at);
        let mut points: Vec<_> = self
            .0
            .get(&current.account.id)
            .into_iter()
            .flatten()
            .chain(previous)
            .filter_map(|sample| {
                let time = sample.observed_at?;
                if time < since
                    || time >= at
                    || sample.status != Status::Healthy
                    || sample.source != current.source
                    || sample.account.provider != current.account.provider
                    || sample.account.id != current.account.id
                {
                    return None;
                }
                let observed = sample
                    .meters
                    .iter()
                    .find(|observed| observed.id == meter.id)?;
                same_window(meter, observed).then_some((time, 100.0 - percentage(&observed.limit)?))
            })
            .collect();
        points.sort_unstable_by_key(|point| point.0);
        points.dedup_by_key(|point| point.0);
        points.push((at, used));
        // A quota refill or rounding discontinuity ends the comparable segment.
        if let Some(index) = points
            .windows(2)
            .rposition(|pair| pair[1].1 + 0.01 < pair[0].1)
        {
            points.drain(..=index);
        }
        let pace_since = at - TimeDelta::hours(PACE_HOURS);
        let recent = &points[points.partition_point(|point| point.0 < pace_since)..];
        let (first_at, first_used) = recent[0];
        let recent_used = (used - first_used).max(0.0);
        let recent_seconds = (at - first_at).num_seconds();
        let forecast = reset_at.filter(|reset| *reset > now).and_then(|reset| {
            if current.status != Status::Healthy
                || used >= 100.0
                || now - at > TimeDelta::minutes(10)
                || recent.len() < 3
                || recent_seconds < BUCKET_SECONDS
                || recent_used < 0.5
                || (at - recent[recent.len() - 2].0) > TimeDelta::minutes(45)
            {
                return None;
            }
            let recent_rate = recent
                .iter()
                .rev()
                .take(3)
                .skip(1)
                .filter_map(|&(time, value)| {
                    let seconds = (at - time).num_seconds();
                    (seconds >= 5 * 60).then(|| (used - value) / seconds as f64)
                })
                .fold(recent_used / recent_seconds as f64, f64::max);
            let rate = 1.25 * recent_rate;
            let until_reset = (reset - at).num_seconds();
            let until_exhausted = ((100.0 - used) / rate).ceil() as i64;
            if until_exhausted < until_reset {
                let deadline = at.checked_add_signed(TimeDelta::try_seconds(until_exhausted)?)?;
                (deadline > now).then_some((deadline, 100.0))
            } else {
                Some((reset, (used + rate * until_reset as f64).min(100.0)))
            }
        });
        let exhaust_at = forecast.and_then(|(at, _)| (Some(at) != reset_at).then_some(at));
        Some(UsageTrend {
            points,
            recent_used,
            recent_seconds,
            reset_at,
            exhaust_at,
            forecast,
        })
    }
}

fn same_window(left: &Meter, right: &Meter) -> bool {
    let same_reset = match (&left.reset, &right.reset) {
        (Reset::At { at: left }, Reset::At { at: right }) => left == right,
        (Reset::Unknown, Reset::Unknown) => true,
        _ => false,
    };
    let same_limit = match (&left.limit, &right.limit) {
        (Limit::Ratio { .. }, Limit::Ratio { .. }) => true,
        (
            Limit::Amount {
                unit: a, total: t, ..
            },
            Limit::Amount {
                unit: b, total: u, ..
            },
        ) => a == b && t == u,
        _ => false,
    };
    same_reset && same_limit && left.kind == right.kind
}
