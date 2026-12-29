use std::{collections::HashMap, time::Instant};

use chrono::{DateTime, Local, TimeDelta, Utc};
use egui::{pos2, vec2, Align2, Color32, Id, Rect, RichText, Sense, Stroke, Ui};
use quota_core::{
    display::{DisplayMetric, ResolvedDisplayItem, WindowKey},
    format::{countdown, limit_text, percentage, status_text},
    Limit, Meter, QuotaSnapshot, Reset, Source, Status, Theme, Unit,
};

use super::{
    burn,
    chrome::{at, text},
    tokens::{font, number, Palette},
};
use crate::{appearance::Appearance, model::AccountFilter};
use quota_adapters::antigravity;

/// How a floating-widget cell is laid out (design §6.1 and §6.2).
///
/// The two forms are chosen by the width the window actually has, because the
/// window geometry itself lives outside this directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellForm {
    /// Bar with the value cut at the edge, and a fixed time slot beside it.
    Narrow,
    /// Value and reset on one line, the bar under them, and a meta line.
    Expanded,
}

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
        let tick_painter = ui.painter().with_clip_rect(
            ui.clip_rect()
                .intersect(track_rect.expand2(vec2(0.0, 3.0)))
                .intersect(cell_rect),
        );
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

    /// One window of the floating widget, drawn as the product's signature bar.
    ///
    /// The narrow form is the bar with the value cut at the edge and the reset in
    /// a fixed slot beside it (design §6.1). The expanded form is value and reset
    /// on one line, the bar under them, and a meta line that keeps its height
    /// even when it has nothing to say (design §6.2).
    ///
    /// The geometry is decided before the state is, so a reading never moves when
    /// the state changes, and nothing here paints outside the cell it was given.
    #[allow(clippy::too_many_arguments)]
    pub fn edge_cell(
        &self,
        ui: &Ui,
        rect: Rect,
        account: &QuotaSnapshot,
        window: WindowKey,
        meter: Option<&Meter>,
        form: CellForm,
    ) {
        use super::format::{self, Tone, WindowState};
        let p = self.p;
        let Some(meter) = meter else {
            super::meter::paint_absent(ui, rect, p.tertiary);
            return;
        };
        let interval = self.appearance.sample_interval_seconds as i64;
        let state = format::window_state(
            account,
            Some(meter),
            self.now,
            interval,
            self.theme.low_threshold,
            self.appearance.quota_colors.watch_at,
        );
        let ratio = percentage(&meter.limit);
        let reset = format::reset_text(meter, self.now);
        let reset_secs = format::until_reset(meter, self.now);
        let forecast = ratio.and_then(|left| self.projected_deficit(account, meter, left));
        let ago = account
            .observed_at
            .map(|at| format::ago((self.now - at).num_seconds()));
        let meta = format::meta_of(format::MetaInput {
            state,
            window: window.label(),
            reset: reset.as_deref(),
            ago: ago.as_deref(),
            forecast_secs: forecast.map(|(secs, _)| secs),
            reset_secs,
            reason: format::account_reason(account.status),
        });
        let motion = self.live_motion(account, meter).or_else(|| {
            (account.source == Source::Mock && account.status == Status::Healthy)
                .then_some(self.preview?)?
                .motion(window, Instant::now(), self.appearance.effects.sensitivity)
        });

        let degraded = state.degraded();
        let (display_ratio, _sheen) = match ratio {
            Some(left) => self.recovery_motion(ui, account, meter, left),
            None => (0.0, None),
        };
        let fill = if degraded {
            p.tertiary
        } else {
            match ratio {
                Some(left) if left <= 0.0 => p.critical,
                Some(left) => self.quota_color(left),
                None => p.tertiary,
            }
        };
        let value_text = match state {
            WindowState::Pending => "\u{2026}".to_owned(),
            WindowState::Missing | WindowState::Auth => format::DASH.to_owned(),
            _ => match ratio {
                Some(_) => format!("{}%", format::percent_text(display_ratio)),
                None => format::DASH.to_owned(),
            },
        };
        let value_color = match state {
            WindowState::Low => p.warning,
            WindowState::Critical | WindowState::Exhausted => p.critical,
            _ if degraded => p.secondary,
            _ => p.ink,
        };
        let reset_shown = self.show_reset.then(|| reset.clone()).flatten();
        let reset_color = if state == WindowState::Exhausted {
            p.ink
        } else {
            p.secondary
        };

        // Geometry first, state second: the reading gets its own space, the reset
        // gets its own slot beside it, and the bar gets its own line under them.
        // A narrow cell is two lines inside itself, measured from the glyphs it
        // will actually paint, so nothing is ever painted into the rows above or
        // below, and the reading never sits on the bar: it can neither split into
        // two background colours nor lose contrast on a light fill.
        let value_font = match form {
            CellForm::Narrow => number(11.0),
            CellForm::Expanded => number(15.0),
        };
        let value_galley = ui
            .painter()
            .layout_no_wrap(value_text.clone(), value_font.clone(), p.ink);
        let value_w = value_galley.size().x;
        let reset_font = number(11.0);
        let reset_width = |shown: &str| {
            ui.painter()
                .layout_no_wrap(shown.to_owned(), reset_font.clone(), reset_color)
                .size()
                .x
        };
        // The countdown is drawn whole or not at all: a countdown cut by a clip
        // rect would read as a different time. A cell too narrow for the full
        // span gets the largest unit, and a cell too narrow for that gets none.
        let available = match form {
            CellForm::Narrow => rect.width() - value_w - 5.0,
            CellForm::Expanded => rect.width() - value_w - 10.0,
        };
        let reset_shown = reset_shown
            .filter(|shown| reset_width(shown) <= available)
            .or_else(|| {
                self.show_reset
                    .then(|| format::reset_short(meter, self.now))
                    .flatten()
                    .filter(|short| reset_width(short) <= available)
            });
        let reset_w = reset_shown.as_deref().map_or(0.0, reset_width);
        let (value_rect, bar, meta_rect, slot) = match form {
            CellForm::Narrow => {
                // The line is as tall as the glyphs it holds; the bar and the gap
                // take what the cell has left, so the group never outgrows a
                // squeezed row.
                let line_h = value_galley.size().y;
                let bar_h = 3.0_f32.min((rect.height() - line_h - 1.0).max(0.0));
                let gap = (rect.height() - line_h - bar_h).clamp(0.0, 2.0);
                let group = line_h + gap + bar_h;
                let top = rect.center().y - group * 0.5;
                let line = Rect::from_min_max(
                    pos2(rect.left(), top),
                    pos2(rect.right(), top + line_h),
                );
                let value = Rect::from_min_max(
                    pos2(rect.left(), line.top()),
                    pos2(rect.left() + value_w + 2.0, line.bottom()),
                );
                // The countdown keeps its own slot to the right of the reading.
                let slot_left = (rect.right() - reset_w - 1.0).max(value.right() + 2.0);
                (
                    value,
                    Rect::from_min_max(
                        pos2(rect.left(), top + line_h + gap),
                        pos2(rect.right(), top + group),
                    ),
                    Rect::ZERO,
                    Rect::from_min_max(
                        pos2(slot_left, line.top()),
                        pos2(rect.right(), line.bottom()),
                    ),
                )
            }
            CellForm::Expanded => (
                at(rect, 0.0, 0.0, rect.width(), 20.0),
                at(rect, 0.0, 23.0, rect.width(), 4.0),
                at(rect, 0.0, 30.0, rect.width(), 14.0),
                Rect::from_min_max(
                    pos2(rect.right() - 56.0, rect.top()),
                    pos2(rect.right(), rect.top() + 20.0),
                ),
            ),
        };
        let bar = super::meter::aligned(ui, bar);

        match state {
            WindowState::Pending | WindowState::Missing => {
                super::meter::paint_pending(ui, bar, p.tertiary);
            }
            _ => {
                super::meter::paint_track(ui, bar, p, false);
                match state {
                    WindowState::Exhausted => {
                        super::meter::paint_hatch(ui, bar, p.critical, 0.10, 0.22);
                    }
                    // A reading that is no longer live takes the stale texture
                    // instead of a fill: the number stays, the bar says "old".
                    WindowState::Stale | WindowState::LastSeen => {
                        super::meter::paint_hatch(ui, bar, p.tertiary, 0.0, 0.16);
                    }
                    _ => {
                        if ratio.is_some() {
                            super::meter::paint_fill(ui, bar, display_ratio, fill, false);
                        }
                    }
                }
            }
        }

        // The residue is the amount: the stretch between the last two edges stays
        // hatched until the next sample, so a drop is readable with no animation.
        if self.show_recent && !degraded {
            if let (Some(left), Some(change)) = (ratio, self.change(account, meter)) {
                recent_track(ui, bar, left, change.percent, self.show_used, p);
            }
        }

        let (edge, edge_width) = match state {
            WindowState::Critical | WindowState::Exhausted => (p.critical, 2.0),
            WindowState::Low => (p.warning, 2.0),
            _ => match motion.map(|motion| motion.level()) {
                Some(burn::Level::Blaze) => (p.critical, 2.0),
                Some(burn::Level::Hot) => (p.warning, 2.0),
                _ => (
                    p.ink.gamma_multiply(if p.light { 0.38 } else { 0.65 }),
                    1.5,
                ),
            },
        };
        if !degraded {
            super::meter::paint_edge(ui, bar, display_ratio, edge, edge_width);
            if let Some((secs, frac)) = forecast {
                // The forecast keeps its mark inside the track and its estimate
                // behind a hover on that mark alone, so nothing ever covers the
                // countdown beside it.
                self.paint_deficit_tick(ui, rect, bar, account, meter, secs, frac);
            }
        }

        // The reading is never drawn over the bar in the narrow form, so it can
        // neither split into two background colours nor lose contrast on a
        // light fill.
        match form {
            CellForm::Narrow => {
                text(
                    ui,
                    value_rect,
                    Align2::LEFT_CENTER,
                    value_text.clone(),
                    number(11.0),
                    value_color,
                );
            }
            CellForm::Expanded => {
                text(
                    ui,
                    value_rect,
                    Align2::LEFT_CENTER,
                    value_text.clone(),
                    number(15.0),
                    value_color,
                );
            }
        }

        if let Some(reset_text) = &reset_shown {
            match form {
                CellForm::Narrow => {
                    text(
                        ui,
                        slot,
                        Align2::RIGHT_CENTER,
                        reset_text.clone(),
                        number(11.0),
                        reset_color,
                    );
                }
                CellForm::Expanded => {
                    let galley = ui
                        .painter()
                        .layout_no_wrap(reset_text.clone(), number(11.0), reset_color);
                    let x = slot.right() - galley.size().x;
                    let y = value_rect.center().y - galley.size().y * 0.5;
                    // The mark only goes where it clears the reading; without
                    // that room the countdown stands on its own.
                    if x - 10.0 > rect.left() + value_w + 2.0 {
                        super::meter::paint_reset_mark(
                            ui,
                            pos2(x - 7.0, value_rect.center().y),
                            3.2,
                            reset_color,
                        );
                    }
                    ui.painter().galley(pos2(x, y), galley, reset_color);
                }
            }
        }

        if form == CellForm::Expanded {
            let meta_color = match meta.tone {
                Tone::Critical => p.critical,
                Tone::Low => p.warning,
                _ => p.tertiary,
            };
            text(ui, meta_rect, Align2::LEFT_CENTER, meta.text, font(11.0), meta_color);
        }

        if let Some(motion) = motion {
            burn::paint_quota(
                ui,
                bar,
                display_ratio,
                Some(burn::QuotaAnchor {
                    number: value_rect,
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

    #[test]
    fn rest_edge_uses_subtle_needle_and_preserves_full_saturation_on_low_and_critical() {
        let now = Utc.with_ymd_and_hms(2026, 12, 2, 1, 0, 0).unwrap();
        let make_account = |remaining: f64| {
            let mut account = Batch::demo_at(now).accounts.remove(0);
            account.source = Source::Live;
            account.status = Status::Healthy;
            account.observed_at = Some(now);
            account.meters[0].id = "5h".into();
            account.meters[0].limit = Limit::Ratio {
                remaining_percent: remaining,
            };
            account.meters[0].reset = Reset::At {
                at: now + TimeDelta::hours(2),
            };
            account
        };
        let render = |theme: &Theme, remaining: f64| {
            let p = Palette::new(theme);
            let appearance = Appearance::default();
            let account = make_account(remaining);
            let style = RowStyle {
                p,
                theme,
                appearance: &appearance,
                now,
                show_used: false,
                compact: true,
                show_reset: false,
                recent: None,
                show_recent: false,
                heat: None,
                preview: None,
                reduce_motion: true,
                balance_debits: None,
            };
            let ctx = egui::Context::default();
            let mut defs = egui::FontDefinitions::default();
            let proportional = defs.families[&egui::FontFamily::Proportional].clone();
            defs.families
                .insert(egui::FontFamily::Name("Numbers".into()), proportional.clone());
            defs.families
                .insert(egui::FontFamily::Name("Semibold".into()), proportional);
            ctx.set_fonts(defs);
            ctx.set_pixels_per_point(1.0);
            let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(80.0, 22.0));
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        style.edge_cell(
                            ui,
                            rect,
                            &account,
                            WindowKey::FiveHours,
                            Some(&account.meters[0]),
                            CellForm::Narrow,
                        );
                    });
                },
            );
            (p, output.shapes)
        };

        let light_theme = crate::ui::default_theme();
        let (p_light, light_rest) = render(&light_theme, 80.0);
        let expected_light = p_light.ink.gamma_multiply(0.38);
        assert!(
            light_rest.iter().any(|s| matches!(
                &s.shape,
                egui::Shape::Rect(r) if r.fill == expected_light && (r.rect.width() - 1.5).abs() < 0.05
            )),
            "expected subtle 1.5px light rest needle {expected_light:?}"
        );
        // Must NOT draw solid 100% p.ink block at rest in Light mode.
        assert!(!light_rest.iter().any(|s| matches!(
            &s.shape,
            egui::Shape::Rect(r) if r.fill == p_light.ink && r.rect.height() <= 4.0
        )));

        let dark_theme = crate::ui::preset_theme(
            quota_core::config::StudioPreset::Graphite,
            &light_theme,
            &quota_core::config::ThemeRotation::default(),
        );
        let (p_dark, dark_rest) = render(&dark_theme, 80.0);
        let expected_dark = p_dark.ink.gamma_multiply(0.65);
        assert!(
            dark_rest.iter().any(|s| matches!(
                &s.shape,
                egui::Shape::Rect(r) if r.fill == expected_dark && (r.rect.width() - 1.5).abs() < 0.05
            )),
            "expected subtle 1.5px dark rest needle {expected_dark:?}"
        );

        let (p_low, low_shapes) = render(&light_theme, 20.0);
        assert!(
            low_shapes.iter().any(|s| matches!(
                &s.shape,
                egui::Shape::Rect(r) if r.fill == p_low.warning && (r.rect.width() - 2.0).abs() < 0.05
            )),
            "expected full-saturation 2.0px warning edge on Low"
        );

        let (p_crit, crit_shapes) = render(&light_theme, 5.0);
        assert!(
            crit_shapes.iter().any(|s| matches!(
                &s.shape,
                egui::Shape::Rect(r) if r.fill == p_crit.critical && (r.rect.width() - 2.0).abs() < 0.05
            )),
            "expected full-saturation 2.0px critical edge on Critical"
        );
    }
}
