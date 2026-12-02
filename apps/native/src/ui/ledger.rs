use std::{collections::HashMap, time::Instant};

use chrono::{DateTime, Local, TimeDelta, Utc};
use egui::{pos2, Align2, Color32, Rect, Stroke, Ui};
use quota_core::{
    display::ResolvedDisplayItem,
    format::{amount_text, countdown, limit_text, percentage, status_text},
    Limit, Meter, QuotaSnapshot, Reset, Source, Status, Theme, Unit,
};

use super::{
    burn,
    chrome::{at, text},
    tokens::{font, number, Palette},
};
use crate::{appearance::Appearance, model::AccountFilter};
use quota_adapters::antigravity;

pub const PROVIDERS: [&str; 5] = [
    "opencode-go",
    "codex",
    "opendesign",
    "deepseek",
    antigravity::PROVIDER,
];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Critical,
    Low,
    Attention,
    Healthy,
}

impl Severity {
    pub fn color(self, p: Palette) -> Color32 {
        match self {
            Self::Critical => p.critical,
            Self::Low => p.warning,
            Self::Attention => p.tertiary,
            Self::Healthy => p.bar,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Critical => "危急",
            Self::Low => "紧迫",
            Self::Attention => "上次采样",
            Self::Healthy => "正常",
        }
    }
}

pub fn meter_severity(_account: &QuotaSnapshot, meter: &Meter, threshold: u8) -> Severity {
    if let Some(remaining) = percentage(&meter.limit) {
        if remaining <= 5.0 {
            Severity::Critical
        } else if remaining <= f64::from(threshold) {
            Severity::Low
        } else {
            Severity::Healthy
        }
    } else {
        Severity::Healthy
    }
}

pub fn item_severity(item: &ResolvedDisplayItem<'_>, threshold: u8) -> Severity {
    match item.snapshot.status {
        Status::Healthy => item
            .meters()
            .map(|meter| meter_severity(item.snapshot, meter, threshold))
            .min()
            .unwrap_or(Severity::Healthy),
        Status::RateLimited | Status::AuthExpired => Severity::Critical,
        _ => Severity::Attention,
    }
}

pub fn item_matches(item: &ResolvedDisplayItem<'_>, filter: AccountFilter, threshold: u8) -> bool {
    match filter {
        AccountFilter::All => true,
        AccountFilter::Low => {
            item.snapshot.status == Status::Healthy
                && item_severity(item, threshold) <= Severity::Low
        }
        AccountFilter::Attention => {
            item.snapshot.status != Status::Healthy
                && item.snapshot.problem.as_deref() != Some("disabled")
        }
        AccountFilter::Healthy => {
            item.snapshot.status == Status::Healthy
                && item_severity(item, threshold) == Severity::Healthy
        }
    }
}

#[cfg(test)]
fn account_severity(snapshot: &QuotaSnapshot, threshold: u8) -> Severity {
    match snapshot.status {
        Status::Healthy => snapshot
            .meters
            .iter()
            .map(|m| meter_severity(snapshot, m, threshold))
            .min()
            .unwrap_or(Severity::Attention),
        Status::RateLimited | Status::AuthExpired => Severity::Critical,
        _ => Severity::Attention,
    }
}

pub fn provider_ids(accounts: &[QuotaSnapshot]) -> Vec<&str> {
    let mut ids = PROVIDERS.to_vec();
    for account in accounts {
        let provider = account.account.provider.as_str();
        if !ids.contains(&provider) {
            ids.push(provider);
        }
    }
    ids
}

pub struct Focus<'a> {
    pub account: &'a QuotaSnapshot,
    pub meter: &'a Meter,
    pub severity: Severity,
    pub reset_first: bool,
}

pub fn next_focus<'a>(
    accounts: &'a [QuotaSnapshot],
    theme: &Theme,
    now: DateTime<Utc>,
) -> Option<Focus<'a>> {
    focus_for(
        accounts
            .iter()
            .flat_map(|account| account.meters.iter().map(move |meter| (account, meter))),
        theme,
        now,
    )
}

pub fn focus_for<'a>(
    meters: impl Iterator<Item = (&'a QuotaSnapshot, &'a Meter)>,
    theme: &Theme,
    now: DateTime<Utc>,
) -> Option<Focus<'a>> {
    let mut candidates: Vec<_> = meters
        .filter(|(account, meter)| {
            (account.status == Status::Healthy || account.source == Source::Mock)
                && !matches!(meter.limit, Limit::Balance { .. })
        })
        .map(|(account, meter)| Focus {
            account,
            meter,
            severity: meter_severity(account, meter, theme.low_threshold),
            reset_first: false,
        })
        .collect();
    let reset = |entry: &Focus<'_>| match entry.meter.reset {
        Reset::At { at } if at > now => at.timestamp(),
        _ => i64::MAX,
    };
    candidates.sort_by(|a, b| {
        a.severity
            .cmp(&b.severity)
            .then_with(|| {
                if a.severity < Severity::Attention {
                    percentage(&a.meter.limit)
                        .unwrap_or(101.0)
                        .total_cmp(&percentage(&b.meter.limit).unwrap_or(101.0))
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| reset(a).cmp(&reset(b)))
    });
    candidates.into_iter().next().map(|mut entry| {
        entry.reset_first = entry.severity == Severity::Healthy && reset(&entry) != i64::MAX;
        entry
    })
}

pub fn last_observed(accounts: &[QuotaSnapshot]) -> Option<DateTime<Utc>> {
    accounts
        .iter()
        .filter_map(|account| account.observed_at)
        .max()
}

pub fn short_time(at: DateTime<Utc>) -> String {
    at.with_timezone(&Local).format("%H:%M").to_string()
}

pub fn reset_caption(meter: &Meter, theme: &Theme, now: DateTime<Utc>) -> String {
    match meter.reset {
        Reset::At { at } if theme.show_countdown => countdown(at, now).replace(' ', ""),
        Reset::At { at } => short_time(at),
        Reset::Unknown => "时间未知".into(),
        Reset::None => String::new(),
    }
}

pub fn value(meter: &Meter, theme: &Theme, show_used: bool) -> String {
    limit_text(&meter.limit, theme.value_mode, show_used)
}

pub fn status_label(snapshot: &QuotaSnapshot) -> &'static str {
    match snapshot.problem.as_deref() {
        Some("disabled") => "已停用",
        Some("antigravity_cli_missing") => "需要安装 CLI",
        Some("antigravity_login_required") => "等待登录",
        Some("antigravity_usage_unavailable") => "无法读取额度",
        Some("antigravity_no_quota") => "暂无可用额度",
        Some("unsupported") => "不支持自动查询",
        Some("not_fetched") => "等待首次采样",
        Some("credential_missing" | "credential_unavailable") => "缺少凭据",
        Some("opendesign_control_required") => "需要账号授权",
        Some("entitlement_required") => "套餐权限不足",
        Some("process_unavailable") => "找不到 Codex CLI",
        Some("cache_stale") => "采样已过期",
        _ if snapshot.status == Status::StaleCache => "更新失败",
        _ => status_text(snapshot.status),
    }
}

pub fn observed_label(snapshot: &QuotaSnapshot) -> String {
    snapshot.observed_at.map_or_else(
        || status_label(snapshot).into(),
        |at| {
            let time = short_time(at);
            if snapshot.status == Status::Healthy {
                time
            } else {
                format!("上次 {time}")
            }
        },
    )
}

pub fn compact_time(seconds: i64) -> String {
    let minutes = if seconds > 0 {
        1 + (seconds - 1) / 60
    } else {
        0
    };
    let (days, hours, mins) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    if days > 0 {
        if hours == 0 {
            format!("{days}d")
        } else {
            format!("{days}d{hours}h")
        }
    } else if hours > 0 {
        if mins == 0 {
            format!("{hours}h")
        } else {
            format!("{hours}h{mins}m")
        }
    } else {
        format!("{mins}m")
    }
}

fn compact_reset(meter: &Meter, theme: &Theme, now: DateTime<Utc>) -> String {
    match meter.reset {
        Reset::At { at } if theme.show_countdown => compact_time(
            at.signed_duration_since(now)
                .num_milliseconds()
                .saturating_add(999)
                .div_euclid(1000),
        ),
        Reset::At { at } => short_time(at),
        Reset::Unknown => "未知".into(),
        Reset::None => String::new(),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RecentUsage {
    pub percent: f64,
    pub seconds: i64,
}

pub fn recent_usage(
    previous: &QuotaSnapshot,
    current: &QuotaSnapshot,
    meter: &Meter,
    now: DateTime<Utc>,
) -> Option<RecentUsage> {
    let before = previous.observed_at?;
    let observed = current.observed_at?;
    let interval = observed - before;
    if current.status != Status::Healthy
        || current.source == Source::Mock
        || current.source != previous.source
        || current.account.id != previous.account.id
        || current.account.provider != previous.account.provider
        || interval <= TimeDelta::zero()
        || interval > TimeDelta::minutes(30)
        || observed > now
        || now - observed > TimeDelta::minutes(30)
    {
        return None;
    }
    let old = previous
        .meters
        .iter()
        .find(|old| old.id == meter.id && old.kind == meter.kind)?;
    match (&old.limit, &meter.limit) {
        (Limit::Ratio { .. }, Limit::Ratio { .. }) => {}
        (
            Limit::Amount {
                unit: a, total: t1, ..
            },
            Limit::Amount {
                unit: b, total: t2, ..
            },
        ) if a == b && t1 == t2 => {}
        _ => return None,
    }
    let starting = percentage(&old.limit)?;
    match (&old.reset, &meter.reset) {
        (Reset::At { at: a }, Reset::At { at: b }) if a == b && observed < *b && now < *b => {}
        (Reset::Unknown, Reset::At { at }) if starting == 100.0 && observed < *at && now < *at => {}
        _ => return None,
    }
    let delta = starting - percentage(&meter.limit)?;
    (delta >= 0.01).then_some(RecentUsage {
        percent: delta,
        seconds: interval.num_seconds().max(1),
    })
}

pub struct RowStyle<'a> {
    pub p: Palette,
    pub theme: &'a Theme,
    pub appearance: &'a Appearance,
    pub now: DateTime<Utc>,
    pub show_used: bool,
    pub compact: bool,
    pub show_reset: bool,
    pub recent: Option<&'a HashMap<String, QuotaSnapshot>>,
    pub show_recent: bool,
    pub heat: Option<&'a HashMap<String, burn::AccountHeat>>,
}

impl RowStyle<'_> {
    pub fn row_marker(&self, account: &QuotaSnapshot, severity: Severity) -> Option<Color32> {
        if severity == Severity::Healthy {
            self.account_color(account)
        } else {
            Some(severity.color(self.p))
        }
    }

    fn account_color(&self, account: &QuotaSnapshot) -> Option<Color32> {
        self.appearance
            .account_colors
            .get(&account.account.id)
            .map(|&[r, g, b]| Color32::from_rgb(r, g, b))
    }

    pub fn change(&self, account: &QuotaSnapshot, meter: &Meter) -> Option<RecentUsage> {
        let previous = self.recent?.get(&account.account.id)?;
        recent_usage(previous, account, meter, self.now)
    }

    pub fn tooltip(&self, account: &QuotaSnapshot, meter: &Meter) -> String {
        let mut text = meter_tooltip(meter, self.theme, self.show_used);
        if let Some(change) = self.change(account, meter) {
            text.push_str(&format!(
                " · 最近 {} 消耗 {:.2} 个百分点",
                compact_time(change.seconds),
                change.percent
            ));
        }
        text
    }

    pub fn bar(
        &self,
        ui: &Ui,
        rect: Rect,
        account: &QuotaSnapshot,
        meter: &Meter,
        ratio: f64,
        color: Color32,
    ) {
        let color = if color == self.p.bar {
            self.account_color(account).unwrap_or(color)
        } else {
            color
        };
        track(
            ui,
            rect,
            ratio,
            color,
            self.p,
            account.status != Status::Healthy,
        );
        if let Some(change) = self.change(account, meter).filter(|_| self.show_recent) {
            recent_track(ui, rect, ratio, change.percent, self.show_used, self.p);
        }
        if account.status == Status::Healthy
            && matches!(meter.reset, Reset::At { at } if at > self.now)
        {
            let motion = self
                .heat
                .and_then(|accounts| accounts.get(&account.account.id))
                .and_then(|windows| {
                    let index = burn::METERS.iter().position(|id| *id == meter.id)?;
                    windows[index]?.motion(Instant::now())
                });
            if let Some(motion) = motion {
                burn::paint(ui, rect, ratio, self.show_used, self.p, motion);
            }
        }
    }

    pub fn cell(&self, ui: &Ui, rect: Rect, account: &QuotaSnapshot, meter: Option<&Meter>) {
        let y = if self.compact { 0.0 } else { 4.0 };
        let line_h = if self.compact { 18.0 } else { 22.0 };
        let Some(meter) = meter else {
            text(
                ui,
                at(rect, 0.0, y, rect.width(), line_h),
                Align2::CENTER_CENTER,
                "—",
                font(12.0),
                self.p.tertiary,
            );
            dash(
                ui,
                at(
                    rect,
                    0.0,
                    rect.height() - if self.compact { 6.0 } else { 10.0 },
                    rect.width(),
                    1.0,
                ),
                self.p.strong,
            );
            return;
        };
        let cached = account.status != Status::Healthy;
        let severity = meter_severity(account, meter, self.theme.low_threshold);
        let numerical = match &meter.limit {
            Limit::Amount {
                remaining,
                total,
                used,
                unit,
            } if *unit != Unit::Credit => {
                let amount = if self.show_used { used } else { remaining };
                format!("{amount}/{}", amount_text(total, *unit))
            }
            Limit::Balance {
                remaining,
                unit: unit @ (Unit::Usd | Unit::Cny),
            } => {
                let code = if *unit == Unit::Usd { "USD" } else { "CNY" };
                format!("{} {code}", amount_text(remaining, *unit))
            }
            _ => value(meter, self.theme, self.show_used),
        };
        let reset = if !self.show_reset {
            String::new()
        } else if self.compact {
            compact_reset(meter, self.theme, self.now)
        } else {
            reset_caption(meter, self.theme, self.now)
        };
        let num_font = number(if self.compact { 12.0 } else { 16.0 });
        let value_color = if cached {
            self.p.secondary
        } else if severity != Severity::Healthy {
            severity.color(self.p)
        } else {
            self.p.ink
        };
        let is_balance = matches!(meter.limit, Limit::Balance { .. });
        let time_font = font(if self.compact { 10.5 } else { 12.0 });
        let time_width = if reset.is_empty() || is_balance {
            0.0
        } else {
            ui.painter()
                .layout_no_wrap(reset.clone(), time_font.clone(), self.p.secondary)
                .size()
                .x
                .ceil()
                + 4.0
        };
        let measured_number = ui
            .painter()
            .layout_no_wrap(numerical.clone(), num_font.clone(), value_color)
            .size()
            .x;
        let stacked =
            self.compact && time_width > 0.0 && measured_number + time_width > rect.width();
        let (x, number_w, line_h) = if stacked {
            (0.0, rect.width(), 13.0)
        } else {
            let pair_width = (measured_number.ceil() + time_width).min(rect.width());
            (
                (rect.width() - pair_width) * 0.5,
                (pair_width - time_width).max(0.0),
                line_h,
            )
        };
        text(
            ui,
            at(rect, x, y, number_w, line_h),
            Align2::CENTER_CENTER,
            numerical,
            num_font,
            value_color,
        );
        if !reset.is_empty() {
            text(
                ui,
                if stacked {
                    at(rect, 0.0, y + 11.0, rect.width(), 11.0)
                } else {
                    at(rect, x + number_w + 4.0, y + 1.0, time_width - 4.0, line_h)
                },
                Align2::CENTER_CENTER,
                reset,
                time_font,
                self.p.secondary,
            );
        }
        let bar = at(
            rect,
            0.0,
            rect.height()
                - if stacked {
                    3.0
                } else if self.compact {
                    6.0
                } else {
                    10.0
                },
            rect.width(),
            if self.compact { 3.0 } else { 4.0 },
        );
        if let Some(remaining) = percentage(&meter.limit) {
            let remaining = if self.show_used {
                100.0 - remaining
            } else {
                remaining
            };
            self.bar(ui, bar, account, meter, remaining, severity.color(self.p));
        }
    }
}

pub fn dash(ui: &Ui, rect: Rect, color: Color32) {
    let y = rect.center().y;
    let mut x = rect.left();
    while x < rect.right() {
        ui.painter().line_segment(
            [pos2(x, y), pos2((x + 3.0).min(rect.right()), y)],
            Stroke::new(1.0_f32, color),
        );
        x += 6.0;
    }
}

pub fn track(ui: &Ui, rect: Rect, ratio: f64, fill: Color32, p: Palette, cached: bool) {
    let scale = ui.ctx().pixels_per_point();
    let pixel = |v: f32| (v * scale).round() / scale;
    let rect = Rect::from_min_max(
        pos2(pixel(rect.left()), pixel(rect.top())),
        pos2(pixel(rect.right()), pixel(rect.bottom())),
    );
    ui.painter().rect_filled(rect, 0.0, p.track);
    let width = pixel(rect.width() * ratio.clamp(0.0, 100.0) as f32 / 100.0);
    if width <= 0.0 {
        return;
    }
    let filled = at(rect, 0.0, 0.0, width, rect.height());
    ui.painter()
        .rect_filled(filled, 0.0, if cached { p.tertiary } else { fill });
}

pub fn recent_track(ui: &Ui, bar: Rect, filled: f64, change: f64, used: bool, p: Palette) {
    let begin = if used { filled - change } else { filled };
    let x = |percent: f64| bar.left() + bar.width() * (percent.clamp(0.0, 100.0) as f32 / 100.0);
    let left = x(begin);
    let right = x(begin + change);
    if (right - left) * ui.ctx().pixels_per_point() < 1.0 {
        return;
    }
    let rect = Rect::from_min_max(pos2(left, bar.top()), pos2(right, bar.bottom()));
    let painter = ui.painter().with_clip_rect(rect);
    let base = if used { p.canvas } else { p.track };
    painter.rect_filled(rect, 0.0, base);
    let mut x = rect.left() - rect.height();
    while x < rect.right() {
        painter.line_segment(
            [pos2(x, rect.bottom()), pos2(x + rect.height(), rect.top())],
            Stroke::new(1.0_f32, p.accent),
        );
        x += 3.0;
    }
}

pub fn meter_tooltip(meter: &Meter, theme: &Theme, used: bool) -> String {
    let reset = match meter.reset {
        Reset::At { at } => format!(" · 重置 {}", at.with_timezone(&Local).format("%m/%d %H:%M")),
        Reset::Unknown => " · 重置时间未知".into(),
        Reset::None => String::new(),
    };
    format!("{}  {}{}", meter.label, value(meter, theme, used), reset)
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use quota_core::{Batch, MeterKind, Unit};

    use super::*;

    #[test]
    fn fallback_credit_does_not_change_priority_and_threshold_is_inclusive() {
        let now = Utc.with_ymd_and_hms(2026, 12, 2, 1, 0, 0).unwrap();
        let mut account = Batch::demo_at(now).accounts.remove(0);
        account.account.provider = "codex".into();
        account.status = Status::Healthy;
        account.meters.truncate(1);
        account.meters[0].limit = Limit::Ratio {
            remaining_percent: 10.1,
        };
        let fallback = Meter {
            id: "credits".into(),
            label: "Credits".into(),
            kind: MeterKind::Balance,
            limit: Limit::Balance {
                unit: Unit::Credit,
                remaining: "0".into(),
            },
            reset: Reset::None,
        };
        account.meters.push(fallback);
        assert!(account_severity(&account, 10) == Severity::Healthy);
        let theme = Theme {
            low_threshold: 10,
            ..Theme::default()
        };
        assert_ne!(
            next_focus(&[account.clone()], &theme, now)
                .unwrap()
                .meter
                .id,
            "credits"
        );
        account.meters[0].limit = Limit::Ratio {
            remaining_percent: 10.0,
        };
        assert!(account_severity(&account, 10) == Severity::Low);
    }

    #[test]
    fn recent_usage_requires_a_matching_unreset_window() {
        let now = Utc.with_ymd_and_hms(2026, 12, 2, 1, 0, 0).unwrap();
        let mut old = Batch::demo_at(now).accounts.remove(0);
        old.source = Source::Live;
        old.status = Status::Healthy;
        old.observed_at = Some(now - TimeDelta::minutes(5));
        old.meters[0].limit = Limit::Ratio {
            remaining_percent: 73.0,
        };
        old.meters[0].reset = Reset::At {
            at: now + TimeDelta::hours(1),
        };
        let mut new = old.clone();
        new.observed_at = Some(now);
        new.meters[0].limit = Limit::Ratio {
            remaining_percent: 66.0,
        };
        let change = recent_usage(&old, &new, &new.meters[0], now).unwrap();
        assert_eq!((change.percent, change.seconds), (7.0, 300));
        assert!(recent_usage(&old, &new, &new.meters[0], now + TimeDelta::minutes(31)).is_none());
        new.meters[0].reset = Reset::At {
            at: now + TimeDelta::hours(2),
        };
        assert!(recent_usage(&old, &new, &new.meters[0], now).is_none());
        assert_eq!(compact_time(2 * 3600 + 17 * 60), "2h17m");
        assert_eq!(compact_time(4 * 86400 + 22 * 3600), "4d22h");
    }
}
