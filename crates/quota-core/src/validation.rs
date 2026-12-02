use std::collections::HashSet;

use chrono::Datelike;

use crate::{Account, Limit, MeterKind, QuotaSnapshot, Reset, Status};

pub(crate) const MAX_REVISION: u64 = 9_007_199_254_740_991;

pub fn valid_id(value: &str) -> bool {
    let alphanumeric = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    let mut bytes = value.bytes();
    value.len() <= 64
        && bytes.next().is_some_and(alphanumeric)
        && bytes.all(|byte| alphanumeric(byte) || matches!(byte, b'_' | b'-'))
}

pub fn valid_decimal(value: &str) -> bool {
    let (whole, fraction) = value
        .split_once('.')
        .map_or((value, None), |(whole, fraction)| (whole, Some(fraction)));
    (1..=15).contains(&whole.len())
        && (whole.len() == 1 || !whole.starts_with('0'))
        && whole.bytes().all(|byte| byte.is_ascii_digit())
        && fraction.is_none_or(|fraction| {
            (1..=9).contains(&fraction.len()) && fraction.bytes().all(|byte| byte.is_ascii_digit())
        })
}

fn valid_text(value: &str, max: usize) -> bool {
    (1..=max).contains(&value.chars().count())
}

impl Account {
    pub fn validate(&self) -> Result<(), String> {
        if valid_id(&self.id)
            && valid_id(&self.provider)
            && valid_text(&self.alias, 20)
            && valid_text(&self.name, 96)
        {
            Ok(())
        } else {
            Err("invalid_account".into())
        }
    }
}

impl QuotaSnapshot {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 1 || !(1..=MAX_REVISION).contains(&self.revision) {
            return Err("invalid_snapshot_version_or_revision".into());
        }
        self.account.validate()?;
        if self.meters.len() > 32 || self.model_usage.len() > 40 {
            return Err("too_many_snapshot_entries".into());
        }
        if self.observed_at.is_none() && (!self.meters.is_empty() || !self.model_usage.is_empty()) {
            return Err("entries_without_observation".into());
        }
        if self.status == Status::Healthy {
            if self.observed_at.is_none()
                || self.attempted_at.is_none()
                || self.retry_at.is_some()
                || self.problem.is_some()
            {
                return Err("invalid_healthy_snapshot".into());
            }
        } else if !self.problem.as_deref().is_some_and(valid_id) {
            return Err("invalid_problem_code".into());
        }
        if self.status == Status::StaleCache && self.observed_at.is_none() {
            return Err("stale_without_observation".into());
        }
        if [self.observed_at, self.attempted_at, self.retry_at]
            .into_iter()
            .flatten()
            .any(|at| !(0..=9999).contains(&at.year()))
        {
            return Err("invalid_snapshot_timestamp".into());
        }

        let mut ids = HashSet::new();
        for meter in &self.meters {
            if !valid_id(&meter.id) || !ids.insert(&meter.id) || !valid_text(&meter.label, 24) {
                return Err("invalid_meter_id_or_label".into());
            }
            if !matches!(
                (meter.kind, &meter.limit, &meter.reset),
                (MeterKind::Balance, Limit::Balance { .. }, Reset::None)
                    | (
                        MeterKind::Rolling | MeterKind::Periodic,
                        Limit::Ratio { .. } | Limit::Amount { .. },
                        Reset::At { .. } | Reset::Unknown
                    )
            ) {
                return Err("invalid_meter_shape".into());
            }
            if let Reset::At { at } = meter.reset {
                if !(0..=9999).contains(&at.year()) {
                    return Err("invalid_reset_timestamp".into());
                }
            }
            let valid = match &meter.limit {
                Limit::Ratio { remaining_percent } => (0.0..=100.0).contains(remaining_percent),
                Limit::Amount {
                    remaining,
                    used,
                    total,
                    ..
                } => [remaining, used, total]
                    .into_iter()
                    .all(|value| valid_decimal(value)),
                Limit::Balance { remaining, .. } => valid_decimal(remaining),
            };
            if !valid {
                return Err("invalid_limit_value".into());
            }
        }
        if self
            .model_usage
            .iter()
            .any(|entry| !valid_text(&entry.model, 120) || !valid_decimal(&entry.amount))
        {
            return Err("invalid_model_usage".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Batch, ModelUsage, Unit};
    use chrono::{TimeZone, Utc};

    #[test]
    fn fixture_and_required_wire_fields() {
        for snapshot in Batch::demo_at(Utc::now()).accounts {
            snapshot.validate().unwrap();
            for key in ["observedAt", "attemptedAt", "retryAt", "problem"] {
                let mut json = serde_json::to_value(&snapshot).unwrap();
                json.as_object_mut().unwrap().remove(key);
                assert!(
                    serde_json::from_value::<QuotaSnapshot>(json).is_err(),
                    "{key}"
                );
            }
        }
    }

    #[test]
    fn rejects_invalid_snapshot_boundaries() {
        let snapshot = Batch::demo_at(Utc::now()).accounts.remove(0);
        let rejects = |change: fn(&mut QuotaSnapshot)| {
            let mut candidate = snapshot.clone();
            change(&mut candidate);
            assert!(candidate.validate().is_err(), "{candidate:?}");
        };
        rejects(|s| s.schema_version = 2);
        rejects(|s| s.revision = 0);
        rejects(|s| s.revision = MAX_REVISION + 1);
        rejects(|s| s.account.id = "-bad".into());
        rejects(|s| s.account.provider = "Unicode-中文".into());
        rejects(|s| s.account.alias = "🙂".repeat(21));
        rejects(|s| s.account.name.clear());
        rejects(|s| s.attempted_at = None);
        rejects(|s| s.retry_at = s.attempted_at);
        rejects(|s| s.problem = Some("other".into()));
        rejects(|s| s.status = Status::AuthExpired);
        rejects(|s| {
            s.status = Status::AuthExpired;
            s.problem = Some("contains space".into());
        });
        rejects(|s| {
            s.status = Status::StaleCache;
            s.problem = Some("stale".into());
            s.observed_at = None;
            s.meters.clear();
            s.model_usage.clear();
        });
        rejects(|s| {
            s.status = Status::AdapterError;
            s.problem = Some("cold".into());
            s.observed_at = None;
        });
        rejects(|s| s.observed_at = Utc.with_ymd_and_hms(10_000, 1, 1, 0, 0, 0).single());
        rejects(|s| s.meters.push(s.meters[0].clone()));
        rejects(|s| {
            let meter = s.meters[0].clone();
            s.meters.resize(33, meter);
        });
        rejects(|s| s.meters[0].id = "bad.id".into());
        rejects(|s| s.meters[0].label = "长".repeat(25));
        rejects(|s| s.meters[0].reset = Reset::None);
        rejects(|s| s.meters[0].kind = MeterKind::Balance);
        for remaining_percent in [f64::NAN, f64::INFINITY, -0.1, 100.1] {
            let mut bad = snapshot.clone();
            bad.meters[0].limit = Limit::Ratio { remaining_percent };
            assert!(bad.validate().is_err());
        }
        rejects(|s| {
            s.meters[0].limit = Limit::Amount {
                unit: Unit::Request,
                remaining: "1".into(),
                used: "00".into(),
                total: "2".into(),
            }
        });
        rejects(|s| s.model_usage[0].amount = "1e2".into());
        rejects(|s| s.model_usage[0].model = "模".repeat(121));
        rejects(|s| {
            s.model_usage.resize(
                41,
                ModelUsage {
                    model: "model".into(),
                    amount: "0".into(),
                    unit: Unit::Token,
                },
            )
        });
    }

    #[test]
    fn decimal_grammar_keeps_exact_precision() {
        for value in ["0", "0.00", "999999999999999.123456789"] {
            assert!(valid_decimal(value), "{value}");
        }
        for value in [
            "",
            "00",
            "-0",
            "+1",
            "1e2",
            ".1",
            "1.",
            "1.0.0",
            "1.1234567890",
            "1000000000000000",
            "1\n",
            "١",
        ] {
            assert!(!valid_decimal(value), "{value}");
        }
    }
}
