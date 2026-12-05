//! The two charts of the overview: the pace comparison at the top of the page and
//! the per-window trend inside an expanded row.
//!
//! Both draw only what the backend observed. A projected segment is always
//! dashed and always named in the legend, and a sparse window keeps its plot
//! empty rather than inventing a line.

use chrono::{DateTime, TimeDelta, Utc};
use egui::{pos2, vec2, Align2, Color32, Id, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui};
use quota_core::{
    display::{ResolvedDisplayItem, WindowKey},
    format::percentage,
    Limit, Meter, MeterKind, Reset, Source, Status,
};

use super::{
    chrome::{at, hit, px, text},
    dashboard_view,
    ledger::{self, compact_time, short_time},
    tokens::{font, number, semibold, Palette},
};
use crate::model::{AccountFilter, Model};

const PACE_WINDOW: &str = "dashboard-pace-window";
const TREND_CARD_H: f32 = 172.0;
const TREND_GAP: f32 = 10.0;
const LEGEND_W: f32 = 136.0;

/// One account's observed trajectory in a single window.
struct Series {
    item_id: String,
    account_id: String,
    label: String,
    points: Vec<(DateTime<Utc>, f64)>,
    current: f64,
    color: Color32,
}

/// The comparison at the top of the overview: every account that has real
/// samples in one window, drawn on a shared axis.
pub(super) fn pace(
    ui: &Ui,
    rect: Rect,
    model: &mut Model,
    items: &[ResolvedDisplayItem<'_>],
    now: DateTime<Utc>,
) {
    let p = Palette::new(&model.theme);
    let windows = model.appearance.window_count();
    let mut by_window: Vec<Vec<Series>> = (0..windows).map(|_| Vec::new()).collect();
    for item in items.iter().filter(|item| item.visible_in_widget()) {
        if item.snapshot.status != Status::Healthy {
            continue;
        }
        for (index, _key) in WindowKey::ALL.into_iter().take(windows).enumerate() {
            let Some(meter) = item.windows[index] else {
                continue;
            };
            if meter.kind == MeterKind::Balance || matches!(meter.limit, Limit::Balance { .. }) {
                continue;
            }
            let Some(trend) = model.usage_trend(item.snapshot, meter, now) else {
                continue;
            };
            if trend.points.is_empty() {
                continue;
            }
            let Some(remaining) = percentage(&meter.limit) else {
                continue;
            };
            by_window[index].push(Series {
                item_id: item.item.id.as_str().to_owned(),
                account_id: item.snapshot.account.id.clone(),
                label: crate::i18n::account_label(
                    item.snapshot.account.id.as_str(),
                    ledger::row_label(item, true),
                )
                .to_owned(),
                points: trend.points,
                current: remaining,
                color: Color32::TRANSPARENT,
            });
        }
    }

    let available: Vec<usize> = (0..windows).filter(|index| !by_window[*index].is_empty()).collect();
    let chosen_id = Id::new(PACE_WINDOW);
    let stored = ui.ctx().data(|data| data.get_temp::<usize>(chosen_id));
    let index = stored
        .filter(|index| available.contains(index))
        .or_else(|| available.iter().copied().max_by_key(|index| by_window[*index].len()))
        .unwrap_or(0);

    let title = crate::i18n::text("走势对比", "Pace comparison");
    text(
        ui,
        at(rect, 0.0, 0.0, 120.0, 20.0),
        Align2::LEFT_CENTER,
        title,
        semibold(13.0),
        p.ink,
    );
    if available.len() > 1 {
        let mut x = 124.0;
        for candidate in available {
            let label = WindowKey::ALL[candidate].label();
            let width = ui
                .painter()
                .layout_no_wrap(label.into(), font(11.5), p.ink)
                .size()
                .x
                .ceil()
                + 16.0;
            let cell = at(rect, x, 1.0, width, 18.0);
            let active = candidate == index;
            let response = hit(ui, cell, ("pace-window", candidate), label);
            if active {
                ui.painter().rect_filled(cell, 9.0, p.accent_tint);
            } else if response.hovered() {
                ui.painter().rect_filled(cell, 9.0, p.hover);
            }
            text(
                ui,
                cell,
                Align2::CENTER_CENTER,
                label,
                if active { semibold(11.5) } else { font(11.5) },
                if active { p.accent } else { p.secondary },
            );
            if response.clicked() {
                ui.ctx().data_mut(|data| data.insert_temp(chosen_id, candidate));
                ui.ctx().request_repaint();
            }
            x += width + 4.0;
        }
    }

    let Some(mut series) = by_window.into_iter().nth(index).filter(|series| !series.is_empty()) else {
        pace_empty(ui, rect, p);
        return;
    };

    series.sort_by(|left, right| left.current.total_cmp(&right.current));
    let count = series.len();
    for (order, entry) in series.iter_mut().enumerate() {
        entry.color = series_color(model, entry, order, count, p);
    }
    let measure = if model.show_used {
        crate::i18n::text("已用 %", "Used %")
    } else {
        crate::i18n::text("剩余 %", "Remaining %")
    };
    let scope = crate::i18n::format!(
        "{} · {} · {}",
        "{} · {} · {}",
        WindowKey::ALL[index].label(),
        measure,
        crate::i18n::format!("{} 个账号有采样", "{} accounts sampled", count)
    );
    text(
        ui,
        at(rect, 0.0, 0.0, (rect.width() - 4.0).max(40.0), 20.0),
        Align2::RIGHT_CENTER,
        scope,
        font(11.0),
        p.tertiary,
    );

    let legend_w = if rect.width() >= 460.0 { LEGEND_W } else { 0.0 };
    // The plot keeps its own left gutter, so no axis label is drawn over a line.
    let plot = Rect::from_min_max(
        pos2(rect.left() + 26.0, rect.top() + 28.0),
        pos2(rect.right() - legend_w - if legend_w > 0.0 { 14.0 } else { 0.0 }, rect.bottom() - 18.0),
    );
    if !plot.is_positive() {
        return;
    }
    let start = series
        .iter()
        .filter_map(|entry| entry.points.first().map(|point| point.0))
        .min()
        .unwrap_or(now - TimeDelta::hours(1));
    let end = series
        .iter()
        .filter_map(|entry| entry.points.last().map(|point| point.0))
        .max()
        .unwrap_or(now)
        .max(now);
    let span = (end - start).num_seconds().max(1) as f64;
    let x_at = |at: DateTime<Utc>| {
        plot.left() + (((at - start).num_seconds() as f64 / span).clamp(0.0, 1.0) as f32) * plot.width()
    };
    // Copied out of the model so the legend click below can still borrow it.
    let show_used = model.show_used;
    let display = move |used: f64| if show_used { used } else { 100.0 - used };
    let y_at = |value: f64| plot.bottom() - (value.clamp(0.0, 100.0) / 100.0) as f32 * plot.height();

    for (value, color) in [(100.0, p.row), (50.0, p.row), (0.0, p.line)] {
        let y = y_at(value);
        ui.painter().line_segment(
            [pos2(plot.left(), y), pos2(plot.right(), y)],
            Stroke::new(px(ui), color),
        );
    }
    for (value, label) in [(100.0, "100"), (50.0, "50"), (0.0, "0")] {
        text(
            ui,
            Rect::from_min_max(pos2(rect.left(), y_at(value) - 7.0), pos2(plot.left() - 5.0, y_at(value) + 7.0)),
            Align2::RIGHT_CENTER,
            label,
            number(10.0),
            p.tertiary,
        );
    }

    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(plot));
    // The most urgent series is drawn last so it stays on top of the bundle.
    for entry in series.iter().rev() {
        let points: Vec<Pos2> = entry
            .points
            .iter()
            .map(|(at, used)| pos2(x_at(*at), y_at(display(*used))))
            .collect();
        if points.len() >= 2 {
            painter.add(Shape::line(points.clone(), Stroke::new(1.4_f32, entry.color)));
        }
        if let Some(last) = points.last() {
            painter.circle_filled(*last, 2.2, entry.color);
        }
    }

    text(
        ui,
        Rect::from_min_max(pos2(plot.left(), plot.bottom() + 3.0), pos2(plot.left() + 60.0, plot.bottom() + 16.0)),
        Align2::LEFT_TOP,
        short_time(start),
        number(10.0),
        p.tertiary,
    );
    text(
        ui,
        Rect::from_min_max(pos2(plot.right() - 60.0, plot.bottom() + 3.0), pos2(plot.right(), plot.bottom() + 16.0)),
        Align2::RIGHT_TOP,
        short_time(end),
        number(10.0),
        p.tertiary,
    );

    if legend_w > 0.0 {
        let legend = Rect::from_min_max(
            pos2(rect.right() - legend_w, plot.top() - 2.0),
            pos2(rect.right(), plot.bottom()),
        );
        let mut y = legend.top();
        for (order, entry) in series.iter().take(4).enumerate() {
            let row = Rect::from_min_max(pos2(legend.left(), y), pos2(legend.right(), y + 17.0));
            let response = hit(ui, row, ("pace-legend", order), &entry.label);
            if response.hovered() {
                ui.painter().rect_filled(row, 3.0, p.hover);
            }
            ui.painter()
                .circle_filled(pos2(row.left() + 4.0, row.center().y), 2.5, entry.color);
            text(
                ui,
                at(row, 12.0, 0.0, (row.width() - 58.0).max(10.0), row.height()),
                Align2::LEFT_CENTER,
                entry.label.as_str(),
                font(11.5),
                p.ink,
            );
            text(
                ui,
                at(row, row.width() - 46.0, 0.0, 44.0, row.height()),
                Align2::RIGHT_CENTER,
                format!("{:.0}%", display(100.0 - entry.current)),
                number(11.5),
                p.secondary,
            );
            if response.clicked() {
                locate(model, ui.ctx(), &entry.item_id);
            }
            y += 17.0;
        }
        if series.len() > 4 {
            text(
                ui,
                Rect::from_min_max(pos2(legend.left(), y), pos2(legend.right(), y + 16.0)),
                Align2::LEFT_CENTER,
                crate::i18n::format!("+{} 个账号", "+{} more", series.len() - 4),
                font(11.0),
                p.tertiary,
            );
        }
    }

    let response = ui.interact(plot, Id::new("pace-plot"), Sense::hover());
    if let Some(position) = response.hover_pos().filter(|position| plot.contains(*position)) {
        let x = position.x.clamp(plot.left(), plot.right());
        ui.painter().line_segment(
            [pos2(x, plot.top()), pos2(x, plot.bottom())],
            Stroke::new(1.0_f32, p.strong.gamma_multiply(0.60)),
        );
        let fraction = ((x - plot.left()) / plot.width()).clamp(0.0, 1.0) as f64;
        let at = start + TimeDelta::try_seconds((span * fraction).round() as i64).unwrap_or_else(TimeDelta::zero);
        response.on_hover_ui(|ui| {
            ui.set_max_width(220.0);
            ui.label(RichText::new(short_time(at)).font(number(11.5)).color(p.secondary));
            for entry in series.iter().take(4) {
                let Some((_, used)) = entry
                    .points
                    .iter()
                    .min_by_key(|(sample, _)| (*sample - at).num_seconds().abs())
                else {
                    continue;
                };
                ui.label(
                    RichText::new(format!("{} · {:.0}%", entry.label, display(*used)))
                        .font(font(11.5))
                        .color(p.ink),
                );
            }
        });
    }
}

fn pace_empty(ui: &Ui, rect: Rect, p: Palette) {
    text(
        ui,
        at(rect, 0.0, 30.0, rect.width().max(20.0), 22.0),
        Align2::LEFT_CENTER,
        crate::i18n::text("暂无采样走势", "No sampled trend yet"),
        semibold(14.0),
        p.ink,
    );
    text(
        ui,
        at(rect, 0.0, 54.0, rect.width().max(20.0), 20.0),
        Align2::LEFT_CENTER,
        crate::i18n::text(
            "下一次采样后，这里会按窗口比较各账号的实测走势。",
            "After the next reading this compares each account's measured trend per window.",
        ),
        font(12.0),
        p.secondary,
    );
    ledger::dash(
        ui,
        at(rect, 0.0, (rect.height() - 8.0).max(80.0), rect.width().max(1.0), 1.0),
        p.line,
    );
}

/// The most urgent series takes its semantic tone; the rest share one quiet ramp
/// so the bundle reads as context rather than as a rainbow.
fn series_color(model: &Model, entry: &Series, order: usize, total: usize, p: Palette) -> Color32 {
    if let Some(&[r, g, b]) = model.appearance.account_colors.get(&entry.account_id) {
        return Color32::from_rgb(r, g, b);
    }
    if order == 0 {
        return if entry.current <= f64::from(model.theme.low_threshold) {
            p.critical
        } else if entry.current <= f64::from(model.appearance.quota_colors.watch_at) {
            p.warning
        } else {
            p.live
        };
    }
    let t = if total <= 2 { 0.5 } else { order as f32 / (total - 1) as f32 };
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    Color32::from_rgb(
        mix(p.tertiary.r(), p.secondary.r()),
        mix(p.tertiary.g(), p.secondary.g()),
        mix(p.tertiary.b(), p.secondary.b()),
    )
}

fn locate(model: &mut Model, ctx: &egui::Context, item_id: &str) {
    model.selected = Some(item_id.to_owned());
    model.account_filter = AccountFilter::All;
    dashboard_view::scroll_to_account(ctx, item_id);
    ctx.request_repaint();
}

/// Window trends under the selected row. Only non-balance windows are drawn.
pub(super) fn draw_trends(
    ui: &mut Ui,
    item: &ResolvedDisplayItem<'_>,
    model: &Model,
    now: DateTime<Utc>,
    p: Palette,
) {
    let windows: Vec<(WindowKey, &Meter)> = WindowKey::ALL
        .into_iter()
        .take(model.appearance.window_count())
        .enumerate()
        .filter_map(|(index, key)| {
            let meter = item.windows[index]?;
            (meter.kind != MeterKind::Balance && !matches!(meter.limit, Limit::Balance { .. }))
                .then_some((key, meter))
        })
        .collect();
    if windows.is_empty() {
        return;
    }

    let width = ui.available_width().max(1.0);
    let columns = if width >= 624.0 {
        windows.len().min(3)
    } else {
        1
    };
    let card_width = if columns > 1 {
        ((width - TREND_GAP * (columns as f32 - 1.0)) / columns as f32).max(1.0)
    } else {
        width
    };

    for chunk in windows.chunks(columns) {
        let (row, _) = ui.allocate_exact_size(vec2(width, TREND_CARD_H), Sense::hover());
        for (index, (key, meter)) in chunk.iter().enumerate() {
            let card = Rect::from_min_size(
                pos2(row.left() + index as f32 * (card_width + TREND_GAP), row.top()),
                vec2(card_width, TREND_CARD_H),
            );
            draw_trend_card(ui, card, item, *key, meter, model, now, p);
        }
        ui.add_space(TREND_GAP);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_trend_card(
    ui: &Ui,
    card: Rect,
    item: &ResolvedDisplayItem<'_>,
    key: WindowKey,
    meter: &Meter,
    model: &Model,
    now: DateTime<Utc>,
    p: Palette,
) {
    if !card.is_positive() {
        return;
    }
    ui.painter().rect_filled(card, 5.0, p.canvas);
    ui.painter()
        .rect_stroke(card, 5.0, Stroke::new(px(ui), p.line), egui::StrokeKind::Inside);

    let gated = ledger::weekly_exhausted(item);
    let blocked = gated || item.snapshot.status != Status::Healthy;
    let trend = (item.snapshot.status == Status::Healthy)
        .then(|| model.usage_trend(item.snapshot, meter, now))
        .flatten();
    let samples = trend.as_ref().map_or(0, |trend| trend.points.len());

    // Header: what this window is, what it reads now, and when it comes back.
    text(
        ui,
        at(card, 12.0, 8.0, 60.0, 18.0),
        Align2::LEFT_CENTER,
        key.label(),
        semibold(12.5),
        p.ink,
    );
    let reset_text = match meter.reset {
        Reset::At { at } if at > now => crate::i18n::format!(
            "{} 后恢复",
            "resets in {}",
            compact_time((at - now).num_seconds())
        ),
        Reset::At { at } => crate::i18n::format!("重置 {}", "reset {}", short_time(at)),
        Reset::Unknown => crate::i18n::tr("时间未知").to_owned(),
        Reset::None => String::new(),
    };
    let value_text = ledger::value(meter, &model.theme, model.show_used);
    let head_right = at(card, card.width() - 12.0 - 200.0, 8.0, 200.0, 18.0);
    text(
        ui,
        head_right,
        Align2::RIGHT_CENTER,
        if reset_text.is_empty() {
            value_text
        } else {
            format!("{value_text} · {reset_text}")
        },
        font(12.0),
        p.secondary,
    );

    // Legend: everything that would otherwise be a label fighting for the plot.
    let mut legend_x = 12.0;
    let legend_y = card.top() + 28.0;
    let measured = crate::i18n::text("实测", "Measured");
    let projected = crate::i18n::text("推测", "Projected");
    let reset_label = crate::i18n::text("重置", "Reset");
    let threshold_label = crate::i18n::format!("阈值 {}%", "Threshold {}%", model.theme.low_threshold);
    let mut entries: Vec<(&str, bool)> = vec![(measured, true)];
    if trend.as_ref().is_some_and(|trend| trend.forecast.is_some()) && !blocked {
        entries.push((projected, false));
    }
    if matches!(meter.reset, Reset::At { at } if at > now) {
        entries.push((reset_label, false));
    }
    if !blocked {
        entries.push((&threshold_label, false));
    }
    for (label, solid) in entries {
        let width = ui
            .painter()
            .layout_no_wrap(label.to_owned(), font(10.5), p.tertiary)
            .size()
            .x
            .ceil();
        if legend_x + 22.0 + width > card.width() - 12.0 {
            break;
        }
        let y = legend_y + 6.0;
        if solid {
            ui.painter().line_segment(
                [pos2(card.left() + legend_x, y), pos2(card.left() + legend_x + 16.0, y)],
                Stroke::new(1.6_f32, p.secondary),
            );
        } else {
            dashed_segment(
                &ui.painter(),
                pos2(card.left() + legend_x, y),
                pos2(card.left() + legend_x + 16.0, y),
                p.strong,
                1.2,
                3.0,
                2.0,
            );
        }
        text(
            ui,
            Rect::from_min_max(
                pos2(card.left() + legend_x + 20.0, legend_y),
                pos2(card.left() + legend_x + 22.0 + width, legend_y + 12.0),
            ),
            Align2::LEFT_CENTER,
            label,
            font(10.5),
            p.tertiary,
        );
        legend_x += 26.0 + width;
    }
    if blocked {
        let label = crate::i18n::text("不可用", "Unavailable");
        text(
            ui,
            at(card, card.width() - 76.0, legend_y, 64.0, 12.0),
            Align2::RIGHT_CENTER,
            label,
            font(10.5),
            p.critical,
        );
    }

    // The plot keeps its own gutters, so no label is ever drawn over the data.
    let plot = Rect::from_min_max(
        pos2(card.left() + 34.0, card.top() + 48.0),
        pos2(
            (card.right() - 14.0).max(card.left() + 35.0),
            card.top() + 128.0,
        ),
    );
    if !plot.is_positive() {
        return;
    }

    let first = trend.as_ref().and_then(|trend| trend.points.first().map(|point| point.0));
    let latest = trend.as_ref().and_then(|trend| trend.points.last().map(|point| point.0));
    let reset = trend
        .as_ref()
        .and_then(|trend| trend.reset_at)
        .or_else(|| match meter.reset {
            Reset::At { at } if at > now => Some(at),
            _ => None,
        })
        .filter(|at| *at > now && first.is_none_or(|start| *at > start));
    let start = first.unwrap_or(now - TimeDelta::minutes(30));
    let mut end = reset.unwrap_or_else(|| now + TimeDelta::minutes(30));
    if let Some(latest) = latest {
        if latest >= end {
            end = latest + TimeDelta::minutes(30);
        }
    }
    if end <= start {
        end = start + TimeDelta::minutes(30);
    }

    let span = (end - start).num_seconds().max(1) as f64;
    let x_at = |at: DateTime<Utc>| {
        plot.left() + (((at - start).num_seconds() as f64 / span).clamp(0.0, 1.0) as f32) * plot.width()
    };
    let display = |used: f64| if model.show_used { used } else { 100.0 - used };
    let y_at = |value: f64| plot.bottom() - (value.clamp(0.0, 100.0) / 100.0) as f32 * plot.height();

    for (value, label) in [(100.0_f64, "100"), (50.0, "50"), (0.0, "0")] {
        let y = y_at(value);
        ui.painter().line_segment(
            [pos2(plot.left(), y), pos2(plot.right(), y)],
            Stroke::new(px(ui), if value == 0.0 { p.line } else { p.row }),
        );
        text(
            ui,
            Rect::from_min_max(pos2(card.left() + 8.0, y - 7.0), pos2(plot.left() - 5.0, y + 7.0)),
            Align2::RIGHT_CENTER,
            label,
            number(10.0),
            p.tertiary,
        );
    }

    let threshold = f64::from(model.theme.low_threshold);
    let threshold_value = if model.show_used { 100.0 - threshold } else { threshold };
    if !blocked && (0.0..=100.0).contains(&threshold_value) {
        dashed_segment(
            &ui.painter(),
            pos2(plot.left(), y_at(threshold_value)),
            pos2(plot.right(), y_at(threshold_value)),
            p.strong.gamma_multiply(0.55),
            1.0,
            3.0,
            3.0,
        );
    }
    if let Some(reset) = reset {
        let x = x_at(reset);
        dashed_segment(
            &ui.painter(),
            pos2(x, plot.top()),
            pos2(x, plot.bottom()),
            p.strong,
            1.0,
            2.0,
            2.0,
        );
        ui.painter().add(Shape::convex_polygon(
            vec![pos2(x - 3.5, plot.top() - 1.0), pos2(x + 3.5, plot.top() - 1.0), pos2(x, plot.top() + 4.0)],
            p.strong,
            Stroke::NONE,
        ));
    }

    // Time ticks: only the ones that fit, never stacked on top of each other.
    let mut ticks = vec![start, now];
    if let Some(reset) = reset {
        ticks.push(reset);
    }
    if plot.width() >= 220.0 {
        ticks.push(start + TimeDelta::try_seconds((end - start).num_seconds() / 2).unwrap_or_else(TimeDelta::zero));
    }
    ticks.retain(|at| *at >= start && *at <= end);
    ticks.sort();
    ticks.dedup_by_key(|at| at.timestamp());
    let mut kept: Vec<DateTime<Utc>> = Vec::new();
    for at in ticks {
        if kept.last().is_none_or(|previous| (x_at(at) - x_at(*previous)).abs() >= 40.0) {
            kept.push(at);
        }
    }
    for at in kept {
        let x = x_at(at);
        text(
            ui,
            Rect::from_min_max(pos2(x - 26.0, plot.bottom() + 4.0), pos2(x + 26.0, plot.bottom() + 17.0)),
            Align2::CENTER_TOP,
            short_time(at),
            number(10.0),
            p.tertiary,
        );
    }

    let line_color = if item.snapshot.status != Status::Healthy {
        p.tertiary
    } else if gated {
        p.disabled
    } else {
        percentage(&meter.limit).map_or(p.live, |remaining| quota_tone(model, remaining, p))
    };
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(plot));

    if let Some(trend) = &trend {
        if !trend.points.is_empty() {
            let points = downsample(&trend.points, 64);
            let positions: Vec<Pos2> = points
                .iter()
                .map(|(at, used)| pos2(x_at(*at), y_at(display(*used))))
                .collect();
            if positions.len() >= 2 {
                painter.add(Shape::line(positions.clone(), Stroke::new(1.6_f32, line_color)));
            }
            // Sparse samples stay honest: every reading keeps its own mark.
            if points.len() <= 24 {
                for point in &positions {
                    painter.circle_filled(*point, 1.8, line_color);
                }
            }
            if let Some(last) = positions.last() {
                painter.circle_stroke(*last, 4.0, Stroke::new(1.0_f32, p.canvas));
                painter.circle_filled(*last, 2.4, line_color);
            }
        }
        if !blocked {
            if let (Some((last_at, last_used)), Some((forecast_at, forecast_used))) =
                (trend.points.last().copied(), trend.forecast)
            {
                let end_at = reset.map_or(forecast_at, |reset| forecast_at.min(reset));
                if end_at > last_at {
                    let from = pos2(x_at(last_at), y_at(display(last_used)));
                    let to = pos2(x_at(end_at), y_at(display(forecast_used)));
                    dashed_segment(&painter, from, to, line_color.gamma_multiply(0.75), 1.3, 4.0, 3.0);
                    painter.circle_stroke(to, 3.0, Stroke::new(1.3_f32, line_color));
                    if let Some(exhaust) = trend
                        .exhaust_at
                        .filter(|at| *at >= last_at && *at <= end_at)
                    {
                        let point = pos2(x_at(exhaust), y_at(display(100.0)));
                        painter.add(Shape::convex_polygon(
                            vec![
                                pos2(point.x, point.y - 4.0),
                                pos2(point.x - 3.5, point.y + 2.0),
                                pos2(point.x + 3.5, point.y + 2.0),
                            ],
                            p.warning,
                            Stroke::new(1.0_f32, p.warning),
                        ));
                    }
                }
            }
        }
    }

    if blocked {
        hatch(&painter, plot, p.critical.gamma_multiply(0.18));
    }

    if samples == 0 {
        text(
            ui,
            Rect::from_center_size(pos2(plot.center().x, plot.center().y - 7.0), vec2(plot.width(), 18.0)),
            Align2::CENTER_CENTER,
            crate::i18n::text("暂无采样", "No samples"),
            font(12.0),
            p.secondary,
        );
        text(
            ui,
            Rect::from_center_size(pos2(plot.center().x, plot.center().y + 11.0), vec2(plot.width(), 16.0)),
            Align2::CENTER_CENTER,
            crate::i18n::text("下一次采样后显示走势", "The trend appears after the next reading"),
            font(11.0),
            p.tertiary,
        );
    }

    text(
        ui,
        at(card, 12.0, TREND_CARD_H - 22.0, (card.width() - 24.0).max(20.0), 14.0),
        Align2::LEFT_CENTER,
        trend_footnote(item, trend.as_ref(), gated),
        font(11.0),
        p.tertiary,
    );

    let response = ui.interact(
        plot,
        ui.make_persistent_id(("insights-trend", item.item.id.as_str(), meter.id.as_str())),
        Sense::hover(),
    );
    if let Some(position) = response
        .hover_pos()
        .filter(|position| plot.contains(*position))
    {
        let x = position.x.clamp(plot.left(), plot.right());
        ui.painter().line_segment(
            [pos2(x, plot.top()), pos2(x, plot.bottom())],
            Stroke::new(1.0_f32, p.strong.gamma_multiply(0.60)),
        );
        let fraction = ((x - plot.left()) / plot.width()).clamp(0.0, 1.0) as f64;
        let at = start + TimeDelta::try_seconds((span * fraction).round() as i64).unwrap_or_else(TimeDelta::zero);
        let measure = if model.show_used {
            crate::i18n::text("已用", "Used")
        } else {
            crate::i18n::text("剩余", "Remaining")
        };
        let mut label = None;
        if !blocked {
            if let Some(trend) = &trend {
                if let (Some((last_at, last_used)), Some((forecast_at, forecast_used))) =
                    (trend.points.last().copied(), trend.forecast)
                {
                    if at > last_at && forecast_at > last_at && at <= forecast_at {
                        let share = (at - last_at).num_seconds() as f64
                            / (forecast_at - last_at).num_seconds().max(1) as f64;
                        let used = last_used + (forecast_used - last_used) * share;
                        label = Some(crate::i18n::format!(
                            "推测 {} · {} {:.0}%（按最近速度 ×1.25）",
                            "Projected {} · {} {:.0}% (recent rate ×1.25)",
                            short_time(at),
                            measure,
                            display(used)
                        ));
                    }
                }
                if label.is_none() {
                    if let Some((sample, used)) = trend
                        .points
                        .iter()
                        .min_by_key(|(sample, _)| (*sample - at).num_seconds().abs())
                    {
                        label = Some(crate::i18n::format!(
                            "{} · {} {:.0}%",
                            "{} · {} {:.0}%",
                            short_time(*sample),
                            measure,
                            display(*used)
                        ));
                    }
                }
            }
        }
        if let Some(label) = label {
            response.on_hover_ui(|ui| {
                let screen = ui.ctx().screen_rect();
                ui.set_max_width((screen.width() - 16.0).clamp(112.0, 260.0));
                ui.label(RichText::new(label).font(font(11.5)).color(p.ink));
            });
        }
    }
}

fn trend_footnote(
    item: &ResolvedDisplayItem<'_>,
    trend: Option<&crate::usage_history::UsageTrend>,
    gated: bool,
) -> String {
    if item.snapshot.source == Source::Mock {
        return crate::i18n::text("演示数据 · 不做推测", "Demo data · no estimate").to_owned();
    }
    if item.snapshot.status == Status::StaleCache {
        let observed = item.snapshot.observed_at.map_or_else(
            || crate::i18n::tr("采样已过期").to_owned(),
            |at| crate::i18n::format!("采样已过期 {}", "Reading expired {}", short_time(at)),
        );
        return format!(
            "{} · {}",
            observed,
            crate::i18n::text("不做推测", "no estimate")
        );
    }
    if item.snapshot.status != Status::Healthy || gated {
        return crate::i18n::text(
            "恢复前不可用 · 不做推测",
            "Unavailable until reset · no estimate",
        )
        .to_owned();
    }
    let Some(trend) = trend else {
        return crate::i18n::text(
            "暂无采样 · 下一次采样后显示走势",
            "No reading · the trend appears after the next sample",
        )
        .to_owned();
    };
    match trend.points.len() {
        0 => crate::i18n::text(
            "暂无采样 · 下一次采样后显示走势",
            "No reading · the trend appears after the next sample",
        )
        .to_owned(),
        1 => {
            let mut text =
                crate::i18n::text("仅 1 次采样 · 暂无走势", "Only 1 sample · no trend yet").to_owned();
            if trend.forecast.is_some() {
                text.push_str(" · ");
                text.push_str(crate::i18n::text(
                    "推测基于 1 次采样",
                    "projection based on 1 sample",
                ));
            }
            text
        }
        samples => {
            let coverage = trend
                .points
                .first()
                .map(|point| point.0)
                .zip(trend.points.last().map(|point| point.0))
                .zip(trend.reset_at)
                .and_then(|((first, last), reset)| {
                    let total = (reset - first).num_seconds();
                    (total > 0).then(|| {
                        ((last - first).num_seconds() as f64 / total as f64 * 100.0).clamp(0.0, 100.0)
                    })
                });
            let mut text = match coverage {
                Some(coverage) => crate::i18n::format!(
                    "样本 {} · 覆盖窗口 {:.0}%",
                    "{} samples · {:.0}% of window covered",
                    samples,
                    coverage
                ),
                None => crate::i18n::format!("样本 {}", "{} samples", samples),
            };
            text.push_str(" · ");
            text.push_str(if trend.forecast.is_some() {
                crate::i18n::text("虚线为推测", "dashed line is projected")
            } else {
                crate::i18n::text("暂无推测", "no projection")
            });
            if coverage.is_some_and(|coverage| coverage < 10.0) {
                text.push_str(" · ");
                text.push_str(crate::i18n::text("样本偏少", "sparse samples"));
            }
            text
        }
    }
}

fn quota_tone(model: &Model, remaining: f64, p: Palette) -> Color32 {
    if model.appearance.quota_colors.is_default() {
        if remaining <= f64::from(model.theme.low_threshold) {
            p.critical
        } else if remaining <= f64::from(model.appearance.quota_colors.watch_at) {
            p.warning
        } else {
            p.live
        }
    } else {
        let [red, green, blue] = model
            .appearance
            .quota_colors
            .color(remaining, model.theme.low_threshold);
        Color32::from_rgb(red, green, blue)
    }
}

fn downsample(points: &[(DateTime<Utc>, f64)], max: usize) -> Vec<(DateTime<Utc>, f64)> {
    if points.len() <= max || max < 3 {
        return points.to_vec();
    }
    let buckets = (max - 2) / 2;
    let inner = points.len() - 2;
    let mut out = Vec::with_capacity(max + 2);
    out.push(points[0]);
    for bucket in 0..buckets {
        let start = 1 + inner * bucket / buckets;
        let end = 1 + inner * (bucket + 1) / buckets;
        if start >= end {
            continue;
        }
        let (mut low, mut high) = (points[start], points[start]);
        for point in &points[start..end] {
            if point.1 < low.1 {
                low = *point;
            }
            if point.1 > high.1 {
                high = *point;
            }
        }
        out.push(if low.0 <= high.0 { low } else { high });
        if low.0 != high.0 {
            out.push(if low.0 <= high.0 { high } else { low });
        }
    }
    out.push(points[points.len() - 1]);
    out.sort_by_key(|point| point.0);
    out.dedup_by_key(|point| point.0);
    out
}

fn unit(v: egui::Vec2) -> egui::Vec2 {
    let length = v.length();
    if length > 1e-4 {
        v / length
    } else {
        vec2(1.0, 0.0)
    }
}

fn dashed_segment(
    painter: &egui::Painter,
    from: Pos2,
    to: Pos2,
    color: Color32,
    width: f32,
    dash: f32,
    gap: f32,
) {
    let delta = to - from;
    let length = delta.length();
    if length < 0.5 {
        return;
    }
    let step = unit(delta);
    let mut at = 0.0_f32;
    while at < length {
        let end = (at + dash).min(length);
        painter.line_segment([from + step * at, from + step * end], Stroke::new(width, color));
        at += dash + gap;
    }
}

fn hatch(painter: &egui::Painter, plot: Rect, color: Color32) {
    let mut x = plot.left() - plot.height();
    while x < plot.right() {
        painter.line_segment(
            [pos2(x, plot.bottom()), pos2(x + plot.height(), plot.top())],
            Stroke::new(1.0_f32, color),
        );
        x += 6.0;
    }
}
