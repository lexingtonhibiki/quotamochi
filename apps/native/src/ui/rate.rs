//! The consumption-rate model (design §7.1), shared with `apps/web-host/ui/rate.js`.
//!
//! One model, two ends: a sample becomes a raw rate, the raw rate is weighted by
//! its window, and the weighted rate picks a tier. Rising is immediate; falling
//! needs two consecutive samples below 80% of the current tier's threshold.
//! Nothing here reads a clock, so an idle widget pays nothing for it.

// The tier tracker, the impact floor and the afterglow window are written here
// because the Web end uses the same rules, but the native sampling loop lives in
// `app.rs`, outside this directory, so nothing in `ui/` drives them yet.
#![allow(dead_code)]

use std::time::Duration;

use quota_core::display::WindowKey;

/// Weighted-rate thresholds: below the first is rest, then light, fast, extreme.
pub(crate) const TIERS: [f32; 3] = [0.05, 0.33, 1.0];
/// Consecutive samples below the gate before a tier may fall.
const DOWN_SAMPLES: u8 = 2;
const DOWN_FACTOR: f32 = 0.8;
/// The smallest drop that counts as an impact, in percentage points.
pub(crate) const IMPACT_FLOOR: f32 = 0.2;
/// A rise larger than this is a reset, not consumption.
pub(crate) const RESET_RISE: f32 = 5.0;
/// Weight of the newest sample in the smoothed rate.
pub(crate) const ALPHA: f32 = 0.5;

/// How much of a raw rate each window contributes to the weighted rate.
///
/// A short window reacts first: the same drop reads higher on 5h than on 1w.
pub(crate) fn weight_of(window: WindowKey) -> f32 {
    match window {
        WindowKey::FiveHours => 1.0,
        WindowKey::Week => 0.4,
        WindowKey::Month => 0.25,
    }
}

/// The raw-rate thresholds of one window: the shared tiers divided by the
/// window's weight and by the sensitivity (`100` is 1x, `50` is 0.5x).
///
/// A sensitivity of `0` is "unset", not "infinitely sensitive": it reads as 1x,
/// the same fallback `tier_of` uses, so both ends of the product agree.
pub(crate) fn thresholds_for(window: WindowKey, sensitivity: u16) -> [f32; 3] {
    let sensitivity = if sensitivity == 0 { 100 } else { sensitivity };
    let scale = weight_of(window) * f32::from(sensitivity) / 100.0;
    TIERS.map(|tier| tier / scale)
}

/// The tier index a weighted rate lands in right now, ignoring hysteresis.
///
/// `None` is rest; `0` is light, `1` is fast, `2` is extreme.
pub(crate) fn tier_of(weighted: f32, sensitivity: f32) -> Option<usize> {
    let scale = if sensitivity > 0.0 { sensitivity } else { 1.0 };
    TIERS.iter().rposition(|&tier| weighted >= tier / scale)
}

/// One window's tier, with the downgrade hysteresis applied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TierState {
    tier: Option<usize>,
    below: u8,
}

impl TierState {
    /// The tier the last sample settled on.
    pub(crate) fn tier(&self) -> Option<usize> {
        self.tier
    }

    /// Feeds one weighted rate and returns the tier after hysteresis.
    ///
    /// A tier falls only after `DOWN_SAMPLES` consecutive samples below 80% of
    /// its own threshold; a sample above the gate clears the count.
    pub(crate) fn step(&mut self, weighted: Option<f32>, sensitivity: f32) -> Option<usize> {
        let want = weighted.and_then(|rate| tier_of(rate, sensitivity));
        let scale = if sensitivity > 0.0 { sensitivity } else { 1.0 };
        let Some(current) = self.tier else {
            self.tier = want;
            self.below = 0;
            return self.tier;
        };
        if want >= Some(current) {
            self.tier = want;
            self.below = 0;
            return self.tier;
        }
        let count = self.below.saturating_add(1);
        let gate = TIERS[current] / scale * DOWN_FACTOR;
        let under = weighted.is_some_and(|rate| rate < gate);
        if under && count >= DOWN_SAMPLES {
            self.tier = want;
            self.below = 0;
        } else {
            self.below = if under { count } else { 0 };
        }
        self.tier
    }
}

/// The smallest drop that reads as an impact for a reading of this precision.
pub(crate) fn impact_floor(precision: f32) -> f32 {
    IMPACT_FLOOR.max(precision)
}

/// The effective sampling period: the median of the last three real intervals,
/// clamped to [setting, 2 x setting].
pub(crate) fn effective_period(intervals: &[Duration], setting: Duration) -> Duration {
    let base = if setting.is_zero() {
        Duration::from_secs(60)
    } else {
        setting
    };
    if intervals.is_empty() {
        return base;
    }
    let mut sorted: Vec<Duration> = intervals.to_vec();
    sorted.sort_unstable();
    let median = sorted[sorted.len() / 2];
    median.clamp(base, base * 2)
}

/// The afterglow lives while the tier is at least fast and the last sample is
/// younger than 1.25 effective periods.
pub(crate) fn afterglow_alive(
    tier: Option<usize>,
    age: Duration,
    intervals: &[Duration],
    setting: Duration,
) -> bool {
    match tier {
        Some(index) if index >= 1 => age < effective_period(intervals, setting) * 5 / 4,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    fn close_all(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b.iter()).all(|(x, y)| close(*x, *y))
    }

    #[test]
    fn a_short_window_reacts_to_a_smaller_raw_rate() {
        assert_eq!(weight_of(WindowKey::FiveHours), 1.0);
        assert_eq!(weight_of(WindowKey::Week), 0.4);
        assert_eq!(weight_of(WindowKey::Month), 0.25);
        // The same raw rate is one tier higher on 5h than on 1w.
        assert_eq!(tier_of(0.4, 1.0), Some(1));
        assert_eq!(tier_of(0.4 * weight_of(WindowKey::Week), 1.0), Some(0));
    }

    #[test]
    fn thresholds_divide_by_weight_and_by_sensitivity() {
        assert!(close_all(
            thresholds_for(WindowKey::FiveHours, 100),
            [0.05, 0.33, 1.0]
        ));
        assert!(close_all(
            thresholds_for(WindowKey::Week, 100),
            [0.125, 0.825, 2.5]
        ));
        assert!(close_all(
            thresholds_for(WindowKey::Month, 100),
            [0.2, 1.32, 4.0]
        ));
        assert!(close_all(
            thresholds_for(WindowKey::FiveHours, 200),
            [0.025, 0.165, 0.5]
        ));
        // A zero sensitivity falls back to 1x instead of dividing by zero.
        assert!(close_all(
            thresholds_for(WindowKey::FiveHours, 0),
            [0.05, 0.33, 1.0]
        ));
    }

    #[test]
    fn tiers_start_at_their_own_threshold() {
        assert_eq!(tier_of(0.0, 1.0), None);
        assert_eq!(tier_of(0.049, 1.0), None);
        assert_eq!(tier_of(0.05, 1.0), Some(0));
        assert_eq!(tier_of(0.33, 1.0), Some(1));
        assert_eq!(tier_of(1.0, 1.0), Some(2));
        // Sensitivity is a divisor: 2x halves every gate.
        assert_eq!(tier_of(0.165, 2.0), Some(1));
    }

    #[test]
    fn a_tier_rises_at_once_and_falls_only_after_two_quiet_samples() {
        let mut state = TierState::default();
        assert_eq!(state.step(Some(0.4), 1.0), Some(1));
        // One quiet sample only counts.
        assert_eq!(state.step(Some(0.1), 1.0), Some(1));
        // The second one falls to the tier the rate really is in.
        assert_eq!(state.step(Some(0.1), 1.0), Some(0));
        // A sample above the gate clears the count.
        let mut held = TierState::default();
        held.step(Some(0.4), 1.0);
        held.step(Some(0.1), 1.0);
        assert_eq!(held.step(Some(0.30), 1.0), Some(1));
        assert_eq!(held.step(Some(0.1), 1.0), Some(1));
        assert_eq!(held.step(Some(0.1), 1.0), Some(0));
        // No sample at all never falls a tier.
        let mut idle = TierState::default();
        idle.step(Some(1.2), 1.0);
        assert_eq!(idle.step(None, 1.0), Some(2));
    }

    #[test]
    fn a_drop_below_the_floor_is_not_an_impact() {
        assert_eq!(impact_floor(0.0), 0.2);
        assert_eq!(impact_floor(0.5), 0.5);
        assert!(impact_floor(0.2) >= IMPACT_FLOOR);
    }

    #[test]
    fn the_effective_period_is_clamped_to_one_or_two_settings() {
        let setting = Duration::from_secs(60);
        assert_eq!(effective_period(&[], setting), setting);
        assert_eq!(
            effective_period(&[Duration::from_secs(30)], setting),
            setting
        );
        assert_eq!(
            effective_period(&[Duration::from_secs(90)], setting),
            Duration::from_secs(90)
        );
        assert_eq!(
            effective_period(&[Duration::from_secs(300)], setting),
            Duration::from_secs(120)
        );
        // The median of three, not the newest.
        assert_eq!(
            effective_period(
                &[
                    Duration::from_secs(70),
                    Duration::from_secs(90),
                    Duration::from_secs(300)
                ],
                setting
            ),
            Duration::from_secs(90)
        );
    }

    #[test]
    fn the_afterglow_needs_a_fast_tier_and_a_fresh_sample() {
        let setting = Duration::from_secs(60);
        assert!(!afterglow_alive(None, Duration::ZERO, &[], setting));
        assert!(!afterglow_alive(Some(0), Duration::ZERO, &[], setting));
        assert!(afterglow_alive(Some(1), Duration::ZERO, &[], setting));
        assert!(afterglow_alive(Some(2), Duration::from_secs(74), &[], setting));
        assert!(!afterglow_alive(Some(2), Duration::from_secs(76), &[], setting));
    }
}
