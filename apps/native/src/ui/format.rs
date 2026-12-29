//! Time, number and state rules, shared with `apps/web-host/ui/format.js`
//! (design §3.5 and §4).
//!
//! Pure functions only: nothing here reads a clock, paints, or keeps state, so
//! the floating widget, the overview and the studio preview can never disagree
//! about the same reading. The Web module and this one are meant to be read side
//! by side; the fixtures at the bottom of each file are the same fixtures.

use chrono::{DateTime, Utc};
use quota_core::{format::percentage, Meter, QuotaSnapshot, Reset, Status};

/// U+2212 MINUS SIGN: the only minus the product draws.
#[cfg(test)]
pub const MINUS: char = '\u{2212}';
/// The forecast mark. An estimate is never written as a measurement.
pub const APPROX: &str = "\u{2248}";
/// The em dash that stands for "no reading".
pub const DASH: &str = "\u{2014}";

/* ---------- time ---------- */

/// The fixed time format (design §3.5): `<1h → 43m`, `<24h → 1h23m`,
/// `≥24h → 6d15h`.
///
/// Never seconds, so a countdown never jitters and its slot never changes
/// width. Minutes are rounded up: a window that still has 40 seconds left is not
/// over yet.
pub fn span(seconds: i64) -> String {
    if seconds <= 0 {
        return "0m".to_owned();
    }
    let minutes = (seconds + 59) / 60;
    if seconds < 3600 {
        return format!("{minutes}m");
    }
    if seconds < 86_400 {
        let (hours, rest) = (minutes / 60, minutes % 60);
        return format!("{hours}h{rest:02}m");
    }
    let (days, hours) = (minutes / 1440, (minutes % 1440) / 60);
    format!("{days}d{hours}h")
}

/// The same span cut to its largest unit, rounded up: what a slot too narrow for
/// the full countdown can still hold without misstating the time left.
pub fn span_short(seconds: i64) -> String {
    if seconds <= 0 {
        return "0m".to_owned();
    }
    if seconds < 3600 {
        return format!("{}m", (seconds + 59) / 60);
    }
    if seconds < 86_400 {
        return format!("{}h", (seconds + 3599) / 3600);
    }
    format!("{}d", (seconds + 86_399) / 86_400)
}

/// Seconds until a window resets, or `None` when the reset is unknown or has
/// already come round.
pub fn until_reset(meter: &Meter, now: DateTime<Utc>) -> Option<i64> {
    match meter.reset {
        Reset::At { at } if at > now => Some((at - now).num_seconds()),
        _ => None,
    }
}

/// The reset slot of a window: the span, or "due" when the window has come
/// round. `None` when there is no reset time at all.
pub fn reset_text(meter: &Meter, now: DateTime<Utc>) -> Option<String> {
    match meter.reset {
        Reset::At { at } if at <= now => Some(crate::i18n::text("待刷新", "Due").to_owned()),
        Reset::At { at } => Some(span((at - now).num_seconds())),
        _ => None,
    }
}

/// The same slot cut to its largest unit, for a cell that cannot hold the full
/// countdown. `None` when there is no reset time at all.
pub fn reset_short(meter: &Meter, now: DateTime<Utc>) -> Option<String> {
    match meter.reset {
        Reset::At { at } if at <= now => reset_text(meter, now),
        Reset::At { at } => Some(span_short((at - now).num_seconds())),
        _ => None,
    }
}

/// How long ago a sample was taken, in the same fixed format.
pub fn ago(seconds: i64) -> String {
    span(seconds.max(0))
}

/* ---------- numbers ---------- */

/// The percentage main value. One rule for both ends: a reading between 0 and 1
/// is written `<1`, never `0`.
pub fn percent_text(pct: f64) -> String {
    super::ring::percent_text(pct)
}

/// The drop that just happened, as `−2%` (U+2212).
#[cfg(test)]
pub fn delta_text(delta: f64) -> String {
    let value = (delta.abs() * 10.0).round() / 10.0;
    let text = if (value - value.round()).abs() < 1e-6 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    };
    format!("{MINUS}{text}%")
}

/// A rate in percentage points per minute, as `3.2%/m`.
#[cfg(test)]
pub fn rate_text(rate: f32) -> String {
    if !rate.is_finite() {
        return DASH.to_owned();
    }
    if rate < 0.005 {
        return "0%/m".to_owned();
    }
    if rate < 10.0 {
        format!("{rate:.1}%/m")
    } else {
        format!("{rate:.0}%/m")
    }
}

/* ---------- the state matrix (design §4) ---------- */

/// Every way a window can read. Each one has a texture or a line of its own,
/// so none of them depends on colour alone.
///
/// The design also lists "limited by a parent window" (OpenDesign 5h at 100%
/// while the weekly window is at 0%). No host field says which window limits
/// which, and inferring it from "one window is empty and the other is full"
/// would state a correlation as a cause, so this build does not implement it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowState {
    /// The account has no such window at all.
    None,
    /// Nothing has ever been sampled for this account.
    Pending,
    /// The window exists but this sample did not carry it.
    Missing,
    /// A cached sample that is still inside its interval.
    Cached,
    /// A cached sample that is too old to trust.
    Stale,
    /// The account needs attention before anything can be read.
    Auth,
    /// The account cannot be read right now, but an earlier observation is on
    /// record: the reading is kept, drawn as an old value, and never judged.
    LastSeen,
    /// The window is used up.
    Exhausted,
    /// At or below the urgent threshold.
    Critical,
    /// At or below the watch threshold.
    Low,
    /// Normal.
    Ok,
}

impl WindowState {
    /// True when the reading cannot be trusted as a live percentage.
    pub fn degraded(self) -> bool {
        matches!(
            self,
            Self::Cached
                | Self::Stale
                | Self::Missing
                | Self::Pending
                | Self::None
                | Self::Auth
                | Self::LastSeen
        )
    }
}

/// The state of one window of one account.
///
/// `low_at` is the urgent threshold and `watch_at` the watch threshold; both are
/// percentages of what is left. `interval_seconds` is the sampling interval the
/// cache is judged against.
pub fn window_state(
    account: &QuotaSnapshot,
    meter: Option<&Meter>,
    now: DateTime<Utc>,
    interval_seconds: i64,
    low_at: u8,
    watch_at: u8,
) -> WindowState {
    let Some(meter) = meter else {
        return WindowState::None;
    };
    match account.status {
        Status::AuthExpired | Status::AdapterError => {
            return WindowState::Auth;
        }
        Status::RateLimited => {
            // Throttling says "not now", not "nothing to read": the previous
            // observation is still evidence, so the window keeps it, drawn as
            // an old value and never judged. With no observation on record, or
            // with a window that carries no percentage, there is nothing to
            // keep and the placeholder stays.
            return if account.observed_at.is_some() && percentage(&meter.limit).is_some() {
                WindowState::LastSeen
            } else {
                WindowState::Auth
            };
        }
        Status::StaleCache => {
            let age = account
                .observed_at
                .map_or(i64::MAX, |at| (now - at).num_seconds());
            let limit = interval_seconds.max(1) * 5 / 4;
            return if age <= limit {
                WindowState::Cached
            } else {
                WindowState::Stale
            };
        }
        Status::Healthy => {}
    }
    let Some(pct) = percentage(&meter.limit) else {
        return if account.observed_at.is_some() {
            WindowState::Missing
        } else {
            WindowState::Pending
        };
    };
    if pct <= 0.0 {
        WindowState::Exhausted
    } else if pct <= f64::from(low_at) {
        WindowState::Critical
    } else if pct <= f64::from(watch_at) {
        WindowState::Low
    } else {
        WindowState::Ok
    }
}

/// Why an account cannot be read. The host only reports a status, so no detail
/// is invented beyond it.
pub fn account_reason(status: Status) -> Option<&'static str> {
    match status {
        Status::AuthExpired => Some(crate::i18n::text("登录失效", "Sign-in expired")),
        Status::AdapterError => Some(crate::i18n::text("采集失败", "Collection failed")),
        Status::RateLimited => Some(crate::i18n::text("请求限流", "Rate limited")),
        _ => None,
    }
}

/// How loud a meta line is. The tone never replaces the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Nothing is written; the line still occupies its height.
    Empty,
    Muted,
    Low,
    Critical,
}

/// One meta line under a bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    pub text: String,
    pub tone: Tone,
}

impl Meta {
    fn new(text: String, tone: Tone) -> Self {
        Self { text, tone }
    }

    fn empty() -> Self {
        Self::new(String::new(), Tone::Empty)
    }
}

/// Everything the meta line may need. Borrowed, so the caller keeps ownership
/// of the strings it already built.
#[derive(Clone, Copy, Debug)]
pub struct MetaInput<'a> {
    pub state: WindowState,
    /// The window's own label, for "No 5h".
    pub window: &'a str,
    /// The reset slot text, when there is one.
    pub reset: Option<&'a str>,
    /// How old the sample is, for the cached and stale lines.
    pub ago: Option<&'a str>,
    /// Seconds until a forecast runs the window out.
    pub forecast_secs: Option<i64>,
    /// Seconds until the window resets.
    pub reset_secs: Option<i64>,
    /// The host's reason for an account that cannot be read.
    pub reason: Option<&'a str>,
}

/// The meta line of a window. An empty line still has a tone, so the row never
/// collapses when there is nothing to say.
pub fn meta_of(input: MetaInput<'_>) -> Meta {
    use crate::i18n::text;
    match input.state {
        WindowState::None => Meta::new(
            crate::i18n::format!("无 {}", "No {}", input.window),
            Tone::Muted,
        ),
        WindowState::Pending => Meta::new(
            text("等待首次采样", "Waiting for the first sample").to_owned(),
            Tone::Muted,
        ),
        WindowState::Missing => Meta::new(
            text("本次未返回", "Not returned this time").to_owned(),
            Tone::Muted,
        ),
        WindowState::Cached => Meta::new(
            crate::i18n::format!("缓存 · {}", "Cached · {}", input.ago.unwrap_or("—")),
            Tone::Muted,
        ),
        WindowState::Stale => Meta::new(
            crate::i18n::format!("数据过期 · {}", "Stale · {}", input.ago.unwrap_or("—")),
            Tone::Muted,
        ),
        WindowState::Auth => Meta::new(
            input
                .reason
                .unwrap_or(text("需要重新授权", "Re-authorization needed"))
                .to_owned(),
            Tone::Critical,
        ),
        // The reading is on screen, so the line says why it is old and how old
        // it is; it never turns the old number into an alarm of its own.
        WindowState::LastSeen => {
            let base = input.reason.unwrap_or(text("上次观测", "Last sample"));
            Meta::new(
                match input.ago {
                    Some(ago) => crate::i18n::format!("{base} · {ago}", "{base} · {ago}"),
                    None => base.to_owned(),
                },
                Tone::Muted,
            )
        }
        WindowState::Exhausted => {
            let base = text("已用尽", "Used up");
            Meta::new(
                match input.reset {
                    Some(reset) => crate::i18n::format!("{base} · {reset}", "{base} · {reset}"),
                    None => base.to_owned(),
                },
                Tone::Critical,
            )
        }
        _ => {
            if input.reset.is_none() && input.reset_secs.is_none() {
                return Meta::new(
                    text("恢复时间未知", "Reset time unknown").to_owned(),
                    Tone::Muted,
                );
            }
            if let (Some(forecast), Some(reset)) = (input.forecast_secs, input.reset_secs) {
                if forecast > 0 && forecast < reset {
                    let left = span(forecast);
                    return Meta::new(
                        crate::i18n::format!("{APPROX}{left} 用尽", "{APPROX}{left} left"),
                        Tone::Low,
                    );
                }
            }
            Meta::empty()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeDelta;
    use quota_core::{Batch, Limit, MeterKind};

    fn snapshot_at(now: DateTime<Utc>) -> QuotaSnapshot {
        let mut account = Batch::demo_at(now).accounts.remove(0);
        account.status = Status::Healthy;
        account.observed_at = Some(now);
        account
    }

    fn ratio_meter(remaining: f64, reset_in: i64, now: DateTime<Utc>) -> Meter {
        Meter {
            id: "5h".into(),
            label: "5h".into(),
            kind: MeterKind::Rolling,
            limit: Limit::Ratio {
                remaining_percent: remaining,
            },
            reset: Reset::At {
                at: now + TimeDelta::seconds(reset_in),
            },
        }
    }

    #[test]
    fn the_time_format_never_shows_seconds_and_keeps_its_slot_width() {
        // The three shapes the design names, and nothing between them.
        assert_eq!(span(43 * 60), "43m");
        assert_eq!(span(83 * 60), "1h23m");
        assert_eq!(span(6 * 86_400 + 15 * 3600), "6d15h");
        // Rounding up: 40 seconds left is not over.
        assert_eq!(span(40), "1m");
        assert_eq!(span(0), "0m");
        assert_eq!(span(-5), "0m");
        // The minute slot is padded only where a second unit follows it.
        assert_eq!(span(3600 + 5 * 60), "1h05m");
        assert_eq!(span(86_400), "1d0h");
    }

    #[test]
    fn a_short_span_keeps_the_largest_unit_and_rounds_up() {
        assert_eq!(span_short(43 * 60), "43m");
        assert_eq!(span_short(83 * 60), "2h");
        assert_eq!(span_short(6 * 86_400 + 15 * 3600), "7d");
        assert_eq!(span_short(40), "1m");
        assert_eq!(span_short(0), "0m");
    }

    #[test]
    fn a_percentage_between_zero_and_one_is_never_written_as_zero() {
        assert_eq!(percent_text(0.0), "0");
        assert_eq!(percent_text(0.4), "<1");
        assert_eq!(percent_text(72.4), "72");
        assert_eq!(percent_text(99.6), "100");
        assert_eq!(percent_text(-3.0), "0");
    }

    #[test]
    fn a_drop_uses_the_real_minus_and_one_decimal_at_most() {
        assert_eq!(delta_text(2.0), "\u{2212}2%");
        assert_eq!(delta_text(-1.25), "\u{2212}1.3%");
        assert_eq!(delta_text(0.04), "\u{2212}0%");
    }

    #[test]
    fn a_rate_reads_as_points_per_minute() {
        assert_eq!(rate_text(0.0), "0%/m");
        assert_eq!(rate_text(0.001), "0%/m");
        assert_eq!(rate_text(3.24), "3.2%/m");
        assert_eq!(rate_text(12.0), "12%/m");
        assert_eq!(rate_text(f32::NAN), "\u{2014}");
    }

    #[test]
    fn a_healthy_window_is_told_apart_by_its_thresholds() {
        let now = Utc::now();
        let account = snapshot_at(now);
        let state = |remaining| {
            window_state(
                &account,
                Some(&ratio_meter(remaining, 3600, now)),
                now,
                60,
                10,
                25,
            )
        };
        assert_eq!(state(56.0), WindowState::Ok);
        assert_eq!(state(25.0), WindowState::Low);
        assert_eq!(state(10.0), WindowState::Critical);
        assert_eq!(state(0.0), WindowState::Exhausted);
        // The thresholds are inclusive, so a reading exactly on one belongs to it.
        assert_eq!(state(10.1), WindowState::Low);
    }

    #[test]
    fn a_window_the_account_does_not_have_is_not_a_missing_sample() {
        let now = Utc::now();
        let account = snapshot_at(now);
        assert_eq!(
            window_state(&account, None, now, 60, 10, 25),
            WindowState::None
        );
        let mut never = account.clone();
        never.observed_at = None;
        let mut scalar = ratio_meter(50.0, 3600, now);
        scalar.limit = Limit::Balance {
            unit: quota_core::Unit::Usd,
            remaining: "18.42".into(),
        };
        assert_eq!(
            window_state(&never, Some(&scalar), now, 60, 10, 25),
            WindowState::Pending
        );
        assert_eq!(
            window_state(&account, Some(&scalar), now, 60, 10, 25),
            WindowState::Missing
        );
    }

    #[test]
    fn a_cached_sample_turns_stale_after_one_and_a_quarter_intervals() {
        let now = Utc::now();
        let mut account = snapshot_at(now);
        account.status = Status::StaleCache;
        let meter = ratio_meter(50.0, 3600, now);
        let state = |age: i64| {
            let mut account = account.clone();
            account.observed_at = Some(now - TimeDelta::seconds(age));
            window_state(&account, Some(&meter), now, 60, 10, 25)
        };
        assert_eq!(state(30), WindowState::Cached);
        assert_eq!(state(75), WindowState::Cached);
        assert_eq!(state(76), WindowState::Stale);
        // A cached sample never triggers an effect and never reads as live.
        assert!(WindowState::Cached.degraded());
        assert!(WindowState::Stale.degraded());
        assert!(!WindowState::Ok.degraded());
    }

    #[test]
    fn an_account_that_needs_attention_outranks_its_numbers() {
        let now = Utc::now();
        let mut account = snapshot_at(now);
        let meter = ratio_meter(90.0, 3600, now);
        for status in [Status::AuthExpired, Status::AdapterError, Status::RateLimited] {
            account.status = status;
            assert_eq!(account_reason(status).is_some(), true);
        }
        // The two that say nothing about the reading keep the placeholder.
        for status in [Status::AuthExpired, Status::AdapterError] {
            account.status = status;
            assert_eq!(
                window_state(&account, Some(&meter), now, 60, 10, 25),
                WindowState::Auth
            );
        }
        // A throttled account with nothing on record has nothing to keep.
        account.status = Status::RateLimited;
        account.observed_at = None;
        assert_eq!(
            window_state(&account, Some(&meter), now, 60, 10, 25),
            WindowState::Auth
        );
    }

    /// od-2 of the recovered 252px build: rate limited, with a last observation
    /// of 5h 0% and 1w 32%. Both readings are evidence and stay on screen; they
    /// are drawn as old values and are never judged, so nothing reads as urgent.
    #[test]
    fn a_rate_limited_account_keeps_the_last_observation_it_has_evidence_for() {
        let now = Utc::now();
        let mut account = snapshot_at(now);
        account.status = Status::RateLimited;
        account.observed_at = Some(now - TimeDelta::minutes(12));
        let state = |remaining| {
            window_state(
                &account,
                Some(&ratio_meter(remaining, 1200, now)),
                now,
                60,
                10,
                25,
            )
        };
        // 0% and 32% alike: neither becomes exhausted, critical or low.
        assert_eq!(state(0.0), WindowState::LastSeen);
        assert_eq!(state(32.0), WindowState::LastSeen);
        assert!(WindowState::LastSeen.degraded());
        // A window that carries no percentage has nothing to keep.
        let mut scalar = ratio_meter(50.0, 3600, now);
        scalar.limit = Limit::Balance {
            unit: quota_core::Unit::Usd,
            remaining: "18.42".into(),
        };
        assert_eq!(
            window_state(&account, Some(&scalar), now, 60, 10, 25),
            WindowState::Auth
        );
        // The line says why the reading is old, and how old it is.
        let meta = meta_of(MetaInput {
            state: WindowState::LastSeen,
            window: "5h",
            reset: Some("20m"),
            ago: Some("12m"),
            forecast_secs: None,
            reset_secs: Some(1200),
            reason: account_reason(account.status),
        });
        assert_eq!(meta.tone, Tone::Muted);
        assert!(meta.text.starts_with(account_reason(Status::RateLimited).unwrap()));
        assert!(meta.text.contains("12m"));
    }

    #[test]
    fn the_meta_line_always_has_a_tone_even_when_it_has_nothing_to_say() {
        let base = MetaInput {
            state: WindowState::Ok,
            window: "5h",
            reset: Some("1h23m"),
            ago: None,
            forecast_secs: None,
            reset_secs: Some(4980),
            reason: None,
        };
        // Nothing to say, but the line still exists.
        assert_eq!(meta_of(base).tone, Tone::Empty);
        assert!(meta_of(base).text.is_empty());

        let forecast = MetaInput {
            forecast_secs: Some(2400),
            ..base
        };
        let meta = meta_of(forecast);
        assert_eq!(meta.tone, Tone::Low);
        assert!(meta.text.starts_with('\u{2248}'));
        assert!(meta.text.contains("40m"));

        // A forecast later than the reset is not a warning.
        let late = MetaInput {
            forecast_secs: Some(6000),
            ..base
        };
        assert_eq!(meta_of(late).tone, Tone::Empty);

        let unknown = MetaInput {
            reset: None,
            reset_secs: None,
            ..base
        };
        assert_eq!(meta_of(unknown).tone, Tone::Muted);

        let none = MetaInput {
            state: WindowState::None,
            ..base
        };
        assert!(meta_of(none).text.contains("5h"));
    }
}
