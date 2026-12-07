use std::{collections::HashMap, time::Instant};

use chrono::{DateTime, Local, TimeDelta, Utc};
use egui::{pos2, vec2, Align2, Color32, Id, Pos2, Rect, RichText, Sense, Stroke, Ui};
use quota_core::{
    display::{DisplayMetric, ResolvedDisplayItem, WindowKey},
    format::{countdown, limit_text, percentage, status_text},
    Limit, Meter, QuotaSnapshot, Reset, Source, Status, Theme, Unit,
};

use super::{
    burn,
    chrome::{at, text},
    ring,
    tokens::{font, number, Palette},
};
use crate::{appearance::Appearance, model::AccountFilter};
use quota_adapters::antigravity;

/// The largest ring the floating widget draws, so a tall row never inflates it.
const RING_SIDE: f32 = 22.0;
/// The space between a ring and the countdown beside it.
const RING_GAP: f32 = 4.0;
/// The countdown beside a ring.
const RING_CAPTION: f32 = 10.5;

pub const PROVIDERS: [&str; 6] = [
    "opencode-go",
    "codex",
    "opendesign",
    "deepseek",
    "command-code",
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
            Self::Critical => crate::i18n::tr("危急"),
            Self::Low => crate::i18n::tr("紧迫"),
            Self::Attention => crate::i18n::tr("上次采样"),
            Self::Healthy => crate::i18n::tr("正常"),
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

pub fn weekly_exhausted(item: &ResolvedDisplayItem<'_>) -> bool {
    item.snapshot.status == Status::Healthy
        && item.windows[1]
            .is_some_and(|meter| percentage(&meter.limit).is_some_and(|remaining| remaining <= 0.0))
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

#[cfg(test)]
pub struct Focus<'a> {
    pub account: &'a QuotaSnapshot,
    pub meter: &'a Meter,
    pub severity: Severity,
    pub reset_first: bool,
}

#[cfg(test)]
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

#[cfg(test)]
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
        Reset::At { at } if theme.show_countdown && crate::i18n::english() => {
            if at <= now {
                "Due".into()
            } else {
                compact_reset(meter, theme, now)
            }
        }
        Reset::At { at } if theme.show_countdown => countdown(at, now).replace(' ', ""),
        Reset::At { at } => short_time(at),
        Reset::Unknown => crate::i18n::tr("时间未知").into(),
        Reset::None => String::new(),
    }
}

pub fn value(meter: &Meter, theme: &Theme, show_used: bool) -> String {
    localized_units(limit_text(&meter.limit, theme.value_mode, show_used))
}

pub fn amount_text(amount: &str, unit: Unit) -> String {
    localized_units(quota_core::format::amount_text(amount, unit))
}

pub fn row_label<'a>(item: &'a ResolvedDisplayItem<'_>, compact: bool) -> &'a str {
    let label = item.label(compact);
    if item.selection.alias.is_some() || !matches!(item.item.metric, DisplayMetric::Balance { .. }) {
        return label;
    }
    label
        .strip_suffix(" · CNY")
        .or_else(|| label.strip_suffix(" · USD"))
        .unwrap_or(label)
}

fn localized_units(value: String) -> String {
    if crate::i18n::english() {
        if let Some(requests) = value.strip_suffix(" 次") {
            return format!("{requests} req");
        }
    }
    value
}

pub fn status_label(snapshot: &QuotaSnapshot) -> &'static str {
    match snapshot.problem.as_deref() {
        Some("disabled") => crate::i18n::tr("已停用"),
        Some("antigravity_cli_missing") => crate::i18n::tr("需要安装 CLI"),
        Some("antigravity_login_required") => crate::i18n::tr("等待登录"),
        Some("antigravity_usage_unavailable") => crate::i18n::tr("无法读取额度"),
        Some("antigravity_no_quota") => crate::i18n::tr("暂无可用额度"),
        Some("unsupported") => crate::i18n::tr("不支持自动查询"),
        Some("not_fetched") => crate::i18n::tr("等待首次采样"),
        Some("credential_missing" | "credential_unavailable") => crate::i18n::tr("缺少凭据"),
        Some("opendesign_control_required") => crate::i18n::tr("需要账号授权"),
        Some("entitlement_required") => crate::i18n::tr("套餐权限不足"),
        Some("process_unavailable") => crate::i18n::tr("找不到 Codex CLI"),
        Some("cache_stale") => crate::i18n::tr("采样已过期"),
        _ if snapshot.status == Status::StaleCache => crate::i18n::tr("更新失败"),
        _ => crate::i18n::tr(status_text(snapshot.status)),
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
                crate::i18n::format!("上次 {time}", "Last {time}")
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

pub(super) fn compact_reset(meter: &Meter, theme: &Theme, now: DateTime<Utc>) -> String {
    match meter.reset {
        // A window whose reset has already come round is due, not "0m" away:
        // the countdown has nothing left to count and the reading is stale.
        Reset::At { at } if at <= now => crate::i18n::text("待刷新", "Due").into(),
        Reset::At { at } if theme.show_countdown => compact_time(
            at.signed_duration_since(now)
                .num_milliseconds()
                .saturating_add(999)
                .div_euclid(1000),
        ),
        Reset::At { at } => short_time(at),
        Reset::Unknown => crate::i18n::text("未知", "n/a").into(),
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
    if previous.status != Status::Healthy
        || current.status != Status::Healthy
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
    pub preview: Option<burn::Preview>,
    pub reduce_motion: bool,
    pub balance_debits: Option<&'a crate::balance_motion::BalanceDebits>,
}

fn contrast_on(a: Color32, b: Color32) -> f32 {
    let luminance = |color| {
        let linear = egui::Rgba::from(color);
        0.2126 * linear.r() + 0.7152 * linear.g() + 0.0722 * linear.b()
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn readable_tint(tint: Color32, background: Color32, ink: Color32) -> Color32 {
    for weight in [0, 1, 2, 3] {
        let shade = |color: u8, contrast: u8| {
            ((u16::from(color) * (4 - weight) + u16::from(contrast) * weight) / 4) as u8
        };
        let adjusted = Color32::from_rgb(
            shade(tint.r(), ink.r()),
            shade(tint.g(), ink.g()),
            shade(tint.b(), ink.b()),
        );
        if contrast_on(adjusted, background) >= 4.5 {
            return adjusted;
        }
    }
    ink
}

fn brighten(color: Color32, shimmer: f32) -> Color32 {
    if shimmer <= 0.0 {
        return color;
    }
    let scale = 1.0 + shimmer;
    let channel = |value: u8| (f32::from(value) * scale).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(
        channel(color.r()),
        channel(color.g()),
        channel(color.b()),
        color.a(),
    )
}

impl RowStyle<'_> {
    pub fn monetary_balance(&self, ui: &Ui, row: Rect, account: &QuotaSnapshot, meter: &Meter) -> bool {
        let Limit::Balance { remaining, unit: unit @ (Unit::Cny | Unit::Usd), .. } = &meter.limit else {
            return false;
        };
        let p = self.p;
        let ink = if account.status == Status::Healthy { p.ink } else { p.secondary };
        let size = if self.compact { 12.5 } else { 16.0 };
        let symbol_amount = amount_text(remaining, *unit);
        let currency = if *unit == Unit::Usd { "USD" } else { "CNY" };
        let label_galley = ui.painter().layout_no_wrap(crate::i18n::tr("余额").into(), font(11.0), p.secondary);
        let inset = if self.compact { 6.0 } else { 15.0 };
        let label_end = row.left() + inset + 14.0 + label_galley.size().x;
        let full = (!self.compact || row.width() >= 170.0).then(|| {
            ui.painter().layout_no_wrap(format!("{symbol_amount} {currency}"), number(size), ink)
        });
        let amount = full
            .filter(|galley| galley.size().x + 12.0 <= row.width())
            .unwrap_or_else(|| ui.painter().layout_no_wrap(symbol_amount, number(size), ink));
        let value = Align2::CENTER_CENTER.align_size_within_rect(amount.size(), row);
        let show_label = label_end + 6.0 < value.left();
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(row));
        let show_icon = row.left() + inset + 13.0 < value.left();
        if show_icon {
            let coin = pos2(row.left() + inset + 4.5, row.center().y);
            let stroke = Stroke::new(0.9_f32, p.secondary);
            painter.circle_stroke(coin, 4.1, stroke);
            painter.line_segment([coin + vec2(0.0, -1.9), coin + vec2(0.0, 1.9)], stroke);
        }
        if show_label {
            painter.galley(pos2(row.left() + inset + 14.0, row.center().y - label_galley.size().y * 0.5), label_galley, p.secondary);
        }
        if !self.reduce_motion && ui.is_rect_visible(row) {
            let debit = self.balance_debits.and_then(|debits| debits.get(&account.account.id))
                .and_then(|meters| meters.get(&meter.id));
            if let Some(debit) = debit {
                let left = if show_label {
                    label_end
                } else if show_icon {
                    row.left() + inset + 12.0
                } else {
                    row.left()
                };
                if burn::paint_balance_debit(
                    ui,
                    row,
                    value,
                    left + 3.0,
                    debit,
                    self.compact,
                    p.light,
                    &self.appearance.effects,
                ) {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
                }
            }
        }
        painter.galley(value.min, amount, ink);
        true
    }

    pub fn quota_color(&self, remaining: f64) -> Color32 {
        if self.appearance.quota_colors.is_default() {
            if remaining <= f64::from(self.theme.low_threshold) {
                self.p.critical
            } else if remaining <= f64::from(self.appearance.quota_colors.watch_at) {
                self.p.warning
            } else {
                self.p.live
            }
        } else {
            let [r, g, b] = self
                .appearance
                .quota_colors
                .color(remaining, self.theme.low_threshold);
            Color32::from_rgb(r, g, b)
        }
    }

    fn projected_deficit(
        &self,
        account: &QuotaSnapshot,
        meter: &Meter,
        remaining: f64,
    ) -> Option<(i64, f32)> {
        if account.status != Status::Healthy || remaining <= 0.0 {
            return None;
        }
        let Reset::At { at } = meter.reset else {
            return None;
        };
        if at <= self.now {
            return None;
        }
        let change = self.change(account, meter)?;
        if change.seconds < *quota_core::config::DESKTOP_POLL_RANGE.start() as i64
            || change.percent <= 0.0
        {
            return None;
        }
        let rate_per_sec = change.percent / change.seconds as f64;
        let secs_to_empty = (remaining / rate_per_sec).round() as i64;
        let secs_to_reset = (at - self.now).num_seconds();
        (secs_to_empty > 0 && secs_to_empty < secs_to_reset).then(|| {
            (
                secs_to_empty,
                (secs_to_empty as f32 / secs_to_reset as f32).clamp(0.05, 0.95),
            )
        })
    }

    fn recovery_motion(
        &self,
        ui: &Ui,
        account: &QuotaSnapshot,
        meter: &Meter,
        ratio: f64,
    ) -> (f64, Option<f32>) {
        if account.status != Status::Healthy || account.source == Source::Mock {
            return (ratio, None);
        }
        type RecoveryMap = HashMap<(String, String), (f64, Option<(f64, f64, Instant)>)>;
        let id = Id::new("quota-recovery-state");
        let key = (account.account.id.clone(), meter.id.clone());
        let mut active_anim: Option<(f64, Option<f32>)> = None;
        ui.ctx().data_mut(|data| {
            let mut map = data.get_temp::<RecoveryMap>(id).unwrap_or_default();
            let entry = map.entry(key).or_insert((ratio, None));
            if self.reduce_motion {
                entry.0 = ratio;
                entry.1 = None;
            } else {
                if ratio > entry.0 + 0.5 {
                    entry.1 = Some((entry.0, ratio, Instant::now()));
                    entry.0 = ratio;
                } else if ratio < entry.0 - 0.5 {
                    entry.0 = ratio;
                    entry.1 = None;
                } else if (ratio - entry.0).abs() > 0.01 {
                    entry.0 = ratio;
                }
                if let Some((from, to, start)) = entry.1 {
                    let elapsed = start.elapsed().as_secs_f32();
                    if elapsed < 0.48 {
                        let u = (elapsed / 0.48).clamp(0.0, 1.0);
                        let ease = 1.0 - (1.0 - u).powi(3);
                        let display = from + (to - from) * f64::from(ease);
                        let sheen = (elapsed < 0.36).then(|| elapsed / 0.36);
                        active_anim = Some((display, sheen));
                    } else {
                        entry.1 = None;
                    }
                }
            }
            data.insert_temp(id, map);
        });
        if let Some(anim) = active_anim {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
            anim
        } else {
            (ratio, None)
        }
    }

    fn live_motion(&self, account: &QuotaSnapshot, meter: &Meter) -> Option<burn::Motion> {
        if account.status != Status::Healthy
            || !matches!(meter.reset, Reset::At { at } if at > self.now)
        {
            return None;
        }
        let windows = self.heat?.get(&account.account.id)?;
        let index = burn::METERS.iter().position(|id| *id == meter.id)?;
        windows[index]?.motion(Instant::now())
    }

    pub fn row_marker(&self, account: &QuotaSnapshot, severity: Severity) -> Option<Color32> {
        if severity == Severity::Healthy {
            self.account_color(account)
        } else {
            Some(severity.color(self.p))
        }
    }

    pub fn account_color(&self, account: &QuotaSnapshot) -> Option<Color32> {
        self.appearance
            .account_colors
            .get(&account.account.id)
            .map(|&[r, g, b]| Color32::from_rgb(r, g, b))
    }

    pub fn change(&self, account: &QuotaSnapshot, meter: &Meter) -> Option<RecentUsage> {
        let previous = self.recent?.get(&account.account.id)?;
        recent_usage(previous, account, meter, self.now)
    }

    fn paint_deficit_tick(
        &self,
        ui: &Ui,
        cell_rect: Rect,
        track_rect: Rect,
        account: &QuotaSnapshot,
        meter: &Meter,
        secs: i64,
        frac: f32,
    ) {
        if track_rect.width() < 6.0 {
            return;
        }
        let scale = ui.ctx().pixels_per_point();
        let snap = |v: f32| (v * scale).round() / scale;
        let mark_x = snap(track_rect.left() + track_rect.width() * frac)
            .clamp(track_rect.left() + 1.0, track_rect.right() - 1.0);
        let tick_painter = ui
            .painter()
            .with_clip_rect(ui.clip_rect().intersect(track_rect.expand2(vec2(0.0, 3.0))));
        let warn = self.p.warning;
        for (y0, y1) in [
            (track_rect.top() - 1.5, track_rect.center().y - 0.5),
            (track_rect.center().y + 0.5, track_rect.bottom() + 1.5),
        ] {
            tick_painter.line_segment(
                [pos2(mark_x, y0), pos2(mark_x, y1)],
                Stroke::new(1.5_f32, warn),
            );
        }

        let half_w = 5.0_f32.min(track_rect.width() * 0.5);
        let hit_rect = Rect::from_min_max(
            pos2(
                (mark_x - half_w).max(track_rect.left()),
                (track_rect.top() - 3.0).max(cell_rect.top()),
            ),
            pos2(
                (mark_x + half_w).min(track_rect.right()),
                (track_rect.bottom() + 3.0).min(cell_rect.bottom()),
            ),
        )
        .intersect(ui.clip_rect());
        let id = ui.make_persistent_id((
            "deficit-tick",
            account.account.id.as_str(),
            meter.id.as_str(),
            self.compact,
        ));
        self.forecast_tip(ui, hit_rect, id, secs);
    }

    /// The estimate behind a forecast mark, and only while the pointer rests on
    /// the mark itself. A window that pops text over its readings is worse than
    /// a window that is simply read, so nothing here reacts to the cell, the row
    /// or the window as a whole.
    fn forecast_tip(&self, ui: &Ui, hit_rect: Rect, id: Id, secs: i64) {
        if !hit_rect.is_positive() {
            return;
        }
        let p = self.p;
        ui.interact(hit_rect, id, Sense::hover()).on_hover_ui(|ui| {
            let screen = ui.ctx().screen_rect();
            ui.set_max_width((screen.width() - 16.0).clamp(112.0, 240.0));
            ui.label(
                RichText::new(deficit_forecast(secs))
                    .font(font(11.5))
                    .color(p.ink),
            );
            if screen.width() >= 200.0 && screen.height() >= 80.0 {
                ui.label(
                    RichText::new(crate::i18n::text(
                        "刻度表示按当前速度在重置前预计耗尽的位置。",
                        "The tick marks when quota would run out before reset.",
                    ))
                    .font(font(11.0))
                    .color(p.secondary),
                );
            }
        });
    }

    /// The same forecast mark on a ring: a hairline across the band, at the
    /// point the current pace would run the quota out.
    ///
    /// It stays inside the ring, so it can never sit on the countdown beside it,
    /// and it is the only place in the widget that answers the pointer.
    #[allow(clippy::too_many_arguments)]
    fn paint_ring_deficit_tick(
        &self,
        ui: &Ui,
        cell_rect: Rect,
        center: Pos2,
        radius: f32,
        band: f32,
        account: &QuotaSnapshot,
        meter: &Meter,
        secs: i64,
        frac: f32,
    ) {
        if radius < 2.0 {
            return;
        }
        let angle =
            -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * frac.clamp(0.0, 1.0);
        let mark = center + vec2(angle.cos(), angle.sin()) * radius;
        let half = (band * 0.5 + 1.5).max(3.0);
        let (top, bottom) = (mark.y - half, mark.y + half);
        ui.painter()
            .with_clip_rect(ui.clip_rect().intersect(cell_rect))
            .line_segment(
                [pos2(mark.x, top), pos2(mark.x, bottom)],
                Stroke::new(1.5_f32, self.p.warning),
            );
        let hit_rect = Rect::from_min_max(
            pos2(mark.x - 4.0, top - 2.0),
            pos2(mark.x + 4.0, bottom + 2.0),
        )
        .intersect(cell_rect)
        .intersect(ui.clip_rect());
        let id = ui.make_persistent_id((
            "deficit-ring",
            account.account.id.as_str(),
            meter.id.as_str(),
        ));
        self.forecast_tip(ui, hit_rect, id, secs);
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
        let color =
            if account.status == Status::Healthy && meter.kind != quota_core::MeterKind::Balance {
                self.quota_color(percentage(&meter.limit).unwrap_or(ratio))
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
    }

    /// What a window's ring should say, decided in one place so the widget and
    /// the overview can never disagree about the same reading.
    pub fn ring_reading(
        &self,
        account: &QuotaSnapshot,
        meter: &Meter,
    ) -> (ring::RingKind, Color32, String, Color32) {
        let p = self.p;
        let cached = account.status != Status::Healthy;
        let ratio = percentage(&meter.limit);
        let exhausted = !cached && ratio.is_some_and(|r| r <= 0.0);
        let critical =
            !cached && ratio.is_some_and(|r| r <= f64::from(self.theme.low_threshold));
        match ratio {
            Some(_) if exhausted => (
                ring::RingKind::Exhausted,
                p.critical,
                ring::percent_text(0.0),
                readable_tint(p.critical, p.surface, p.ink),
            ),
            Some(remaining) => (
                ring::RingKind::Quota,
                if cached { p.tertiary } else { self.quota_color(remaining) },
                ring::percent_text(remaining),
                if cached {
                    p.secondary
                } else if critical {
                    readable_tint(p.critical, p.surface, p.ink)
                } else {
                    p.ink
                },
            ),
            None => (
                // The meter is here but has no percentage, such as a balance:
                // a thin closed ring, which the dashed ring of an absent window
                // can never be mistaken for.
                ring::RingKind::Scalar,
                p.tertiary,
                "—".to_owned(),
                p.tertiary,
            ),
        }
    }

    /// One window in the floating widget: a ring carrying the share that is
    /// left, and the reset countdown beside it.
    ///
    /// The ring holds the percentage and the caption holds the time, so the two
    /// can never be read for each other. The window's own tint keeps a column
    /// identifiable even when no header is on screen, and the ring's shape tells
    /// a missing window apart from a used-up one.
    pub fn hud_cell(
        &self,
        ui: &Ui,
        rect: Rect,
        account: &QuotaSnapshot,
        window: WindowKey,
        meter: Option<&Meter>,
    ) {
        let p = self.p;
        let side = ring::side(rect).min(RING_SIDE);
        if side < 8.0 {
            return;
        }
        let ring_rect = if rect.width() > side + 2.0 {
            Rect::from_min_size(
                pos2(rect.left(), rect.center().y - side * 0.5),
                vec2(side, side),
            )
        } else {
            Rect::from_center_size(rect.center(), vec2(side, side))
        };
        let tint = ring::window_tint(window, p);
        let Some(meter) = meter else {
            ring::paint(
                ui,
                ring_rect,
                &ring::Ring {
                    kind: ring::RingKind::Missing,
                    ratio: None,
                    arc: p.tertiary,
                    base: tint.gamma_multiply(0.50),
                    center: "—",
                    center_font: ring::center_font(side, false),
                    center_color: p.tertiary,
                },
            );
            return;
        };

        let cached = account.status != Status::Healthy;
        let ratio = percentage(&meter.limit);
        let exhausted = !cached && ratio.is_some_and(|r| r <= 0.0);
        let motion = self.live_motion(account, meter).or_else(|| {
            (account.source == Source::Mock && !cached)
                .then_some(self.preview?)?
                .motion(window, Instant::now(), self.appearance.effects.sensitivity)
        });
        let (display_ratio, sheen) = match ratio {
            Some(ratio) => self.recovery_motion(ui, account, meter, ratio),
            None => (0.0, None),
        };
        let shimmer = crate::renderer::theme_text_shimmer(ui.ctx());

        let (kind, arc, center, center_color) = self.ring_reading(account, meter);
        // A recovery takes the same light on the ring as it does on a bar.
        let arc = brighten(arc, sheen.map_or(0.0, |sweep| 0.40 * (1.0 - sweep)));
        let center_font = ring::center_font(side, center.is_ascii());
        let square = ring::paint(
            ui,
            ring_rect,
            &ring::Ring {
                kind,
                ratio: ratio.map(|_| display_ratio),
                arc,
                base: if cached {
                    tint.gamma_multiply(0.32)
                } else {
                    tint.gamma_multiply(0.55)
                },
                center: &center,
                center_font,
                center_color: brighten(center_color, shimmer),
            },
        );

        // The forecast keeps its mark on the ring, so the capability survives the
        // move from a bar to a ring without ever covering the countdown.
        if let Some((secs, frac)) = ratio.and_then(|remaining| {
            self.projected_deficit(account, meter, remaining)
        }) {
            self.paint_ring_deficit_tick(
                ui,
                rect,
                square.center(),
                (side - ring::thickness(side)) * 0.5,
                ring::thickness(side),
                account,
                meter,
                secs,
                frac,
            );
        }

        let caption_rect = Rect::from_min_max(
            pos2(square.right() + RING_GAP, rect.top()),
            pos2(rect.right(), rect.bottom()),
        );
        if caption_rect.width() >= 10.0 {
            let caption = match ratio {
                Some(_) if !self.show_reset => String::new(),
                Some(_) if exhausted => match meter.reset {
                    Reset::At { at } if at > self.now => crate::i18n::format!(
                        "{} 后恢复",
                        "in {}",
                        compact_time((at - self.now).num_seconds())
                    ),
                    _ => compact_reset(meter, self.theme, self.now),
                },
                Some(_) => compact_reset(meter, self.theme, self.now),
                None => value(meter, self.theme, self.show_used),
            };
            if !caption.is_empty() {
                let caption_font = if caption.is_ascii() {
                    number(RING_CAPTION)
                } else {
                    font(RING_CAPTION)
                };
                let measured = ui
                    .painter()
                    .layout_no_wrap(caption.clone(), caption_font.clone(), p.secondary)
                    .size()
                    .x;
                if measured <= caption_rect.width() {
                    text(
                        ui,
                        caption_rect,
                        Align2::RIGHT_CENTER,
                        caption,
                        caption_font,
                        p.secondary,
                    );
                }
            }
        }

        // The widget never raises a bubble of its own: a HUD that pops text over
        // the readings is worse than a HUD that is simply read. The countdown
        // is already on the row, and the detail lives in the main window.
        if let Some(motion) = motion {
            let radius = ring::arc_radius(side);
            burn::paint_ring(
                ui,
                square.center(),
                radius,
                display_ratio,
                Some(burn::QuotaAnchor {
                    number: square,
                    primary: window == WindowKey::FiveHours,
                }),
                &account.account.id,
                motion,
                &self.appearance.effects,
                p.light,
                self.reduce_motion,
            );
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
                self.p.secondary,
            );
            return;
        };
        let cached = account.status != Status::Healthy;
        let remaining_pct = percentage(&meter.limit);
        let exhausted = !cached && remaining_pct.is_some_and(|r| r <= 0.0);
        let deficit = remaining_pct.and_then(|r| self.projected_deficit(account, meter, r));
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
        let reset_color = self.p.secondary;
        let reset = if !self.show_reset {
            String::new()
        } else if exhausted {
            match meter.reset {
                Reset::At { at } if at > self.now => crate::i18n::format!(
                    "{} 后恢复",
                    "Resets in {}",
                    compact_time((at - self.now).num_seconds())
                ),
                _ => reset_caption(meter, self.theme, self.now),
            }
        } else if self.compact {
            compact_reset(meter, self.theme, self.now)
        } else {
            reset_caption(meter, self.theme, self.now)
        };
        let num_font = number(if self.compact { 12.0 } else { 16.0 });
        let shimmer = crate::renderer::theme_text_shimmer(ui.ctx());
        let value_color = brighten(
            if cached {
                self.p.secondary
            } else if exhausted {
                readable_tint(self.p.critical, self.p.canvas, self.p.ink)
            } else {
                remaining_pct.map_or(self.p.ink, |ratio| {
                    readable_tint(self.quota_color(ratio), self.p.canvas, self.p.ink)
                })
            },
            shimmer,
        );
        let is_balance = matches!(meter.limit, Limit::Balance { .. });
        let time_font = font(if self.compact { 11.0 } else { 12.0 });
        let time_width = if reset.is_empty() || is_balance {
            0.0
        } else {
            ui.painter()
                .layout_no_wrap(reset.clone(), time_font.clone(), reset_color)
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
        let number_rect = at(rect, x, y, number_w, line_h);
        text(
            ui,
            number_rect,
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
                reset_color,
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
        if let Some(remaining) = remaining_pct {
            let remaining = if self.show_used {
                100.0 - remaining
            } else {
                remaining
            };
            self.bar(ui, bar, account, meter, remaining, severity.color(self.p));
            if let Some((secs, frac)) = deficit {
                self.paint_deficit_tick(ui, rect, bar, account, meter, secs, frac);
            }
            // The overview carries the same burn as the widget, driven by the
            // same real samples; only the studio preview stays out of here.
            if let Some(motion) = self.live_motion(account, meter) {
                burn::paint_quota(
                    ui,
                    bar,
                    remaining,
                    Some(burn::QuotaAnchor {
                        number: number_rect,
                        primary: burn::window_for(&meter.id) == Some(WindowKey::FiveHours),
                    }),
                    &account.account.id,
                    motion,
                    &self.appearance.effects,
                    self.p.light,
                    self.reduce_motion,
                );
            }
        }
    }
}


pub fn paint_exhausted_hatch(painter: &egui::Painter, rect: Rect, color: Color32, rounding: f32) {
    painter.rect_filled(rect, rounding, color.gamma_multiply(0.12));
    let inner = rect.shrink2(vec2(1.0, 0.5));
    if !inner.is_positive() {
        return;
    }
    let stripe = painter.with_clip_rect(painter.clip_rect().intersect(inner));
    let mut x = inner.left() - inner.height();
    while x < inner.right() {
        stripe.line_segment(
            [pos2(x, inner.bottom()), pos2(x + inner.height(), inner.top())],
            Stroke::new(1.0_f32, color.gamma_multiply(0.34)),
        );
        x += 5.0;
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
    let rounding = (rect.height() * 0.5).min(3.0);
    ui.painter().rect_filled(rect, rounding, p.track);
    if ratio <= 0.0 && !cached {
        paint_exhausted_hatch(ui.painter(), rect, p.critical, rounding);
        return;
    }
    let width = pixel(rect.width() * ratio.clamp(0.0, 100.0) as f32 / 100.0);
    if width <= 0.0 {
        return;
    }
    let filled = at(rect, 0.0, 0.0, width, rect.height());
    ui.painter()
        .with_clip_rect(ui.clip_rect().intersect(filled))
        .rect_filled(rect, rounding, if cached { p.tertiary } else { fill });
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

fn deficit_forecast(secs: i64) -> String {
    crate::i18n::format!(
        "按最近采样速度，约 {} 用完",
        "At the recent rate, estimated to run out in {}",
        compact_time(secs)
    )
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
