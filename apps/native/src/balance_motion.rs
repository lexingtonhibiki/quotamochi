use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use quota_core::{
    format::amount_text, valid_decimal, Limit, Meter, QuotaSnapshot, Reset, Source, Status, Unit,
};

pub const EFFECT_DURATION: Duration = Duration::from_millis(4200);

pub type BalanceDebits = HashMap<String, HashMap<String, Debit>>;

pub struct Debit {
    pub fragments: Vec<String>,
    pub started: Instant,
}

pub fn for_observation(
    account: &QuotaSnapshot,
    meter: &Meter,
    previous: Option<&QuotaSnapshot>,
    detected_at: Instant,
) -> Option<Debit> {
    let previous = previous?;
    let observed = account.observed_at?;
    if previous.observed_at? >= observed
        || account.status != Status::Healthy
        || previous.status != Status::Healthy
        || account.source == Source::Mock
        || previous.source != account.source
        || previous.account.id != account.account.id
        || previous.account.provider != account.account.provider
    {
        return None;
    }
    let old_meter = previous.meters.iter().find(|old| old.id == meter.id)?;
    if !matches!((&old_meter.reset, &meter.reset), (Reset::None, Reset::None)) {
        return None;
    }
    let (
        Limit::Balance {
            unit: old_unit,
            remaining: before,
            ..
        },
        Limit::Balance {
            unit,
            remaining: after,
            ..
        },
    ) = (&old_meter.limit, &meter.limit)
    else {
        return None;
    };
    if old_unit != unit || !matches!(unit, Unit::Usd | Unit::Cny) {
        return None;
    }
    let fragments = debit_fragments(before, after, *unit)?;
    Some(Debit {
        fragments,
        started: detected_at,
    })
}

fn debit_fragments(before: &str, after: &str, unit: Unit) -> Option<Vec<String>> {
    let (before, before_scale) = decimal(before)?;
    let (after, after_scale) = decimal(after)?;
    let mut scale = before_scale.max(after_scale).max(2);
    let mut debit = (before * 10_u128.pow(scale - before_scale))
        .checked_sub(after * 10_u128.pow(scale - after_scale))?;
    if debit == 0 {
        return None;
    }
    while scale > 2 && debit.is_multiple_of(10) {
        debit /= 10;
        scale -= 1;
    }
    let count = debit.min(5);
    let base = debit / count;
    let remainder = debit % count;
    let divisor = 10_u128.pow(scale);
    let fragments = (0..count)
        .map(|index| {
            let part = base + u128::from(index < remainder);
            let whole = part / divisor;
            let fraction = part % divisor;
            let decimal = format!("{whole}.{fraction:0width$}", width = scale as usize);
            format!("-{}", amount_text(&decimal, unit))
        })
        .collect();
    Some(fragments)
}

fn decimal(value: &str) -> Option<(u128, u32)> {
    if !valid_decimal(value) {
        return None;
    }
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    let scale = fraction.len() as u32;
    let whole: u128 = whole.parse().ok()?;
    Some((
        whole * 10_u128.pow(scale) + fraction.parse::<u128>().unwrap_or(0),
        scale,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_cents_and_subcents_without_rounding_or_float_cancellation() {
        let cents = debit_fragments("72.96", "72.89", Unit::Cny).unwrap();
        assert_eq!(cents, ["-¥0.02", "-¥0.02", "-¥0.01", "-¥0.01", "-¥0.01"]);
        let small = debit_fragments(
            "999999999999999.001000001",
            "999999999999999.001",
            Unit::Usd,
        );
        assert_eq!(small.unwrap(), ["-$0.000000001"]);
        assert_eq!(
            debit_fragments("23.1010", "23.081", Unit::Usd).unwrap(),
            ["-$0.01", "-$0.01"]
        );
        assert!(debit_fragments("0.04", "0.10", Unit::Cny).is_none());
        assert!(debit_fragments("0.02", "0.0200", Unit::Cny).is_none());
    }
}
