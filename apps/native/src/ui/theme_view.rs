use std::time::{Duration, Instant};

use chrono::{Datelike, Local, TimeDelta, Timelike, Utc};
use egui::{
    pos2, vec2, Align, Align2, Color32, CursorIcon, Frame, Id, Layout, Margin, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, Ui,
};
use quota_core::{
    config::{Language, StudioPreset, ThemeRotation},
    display::{resolve_display_items, DisplayConfig, WindowKey},
    format::wcag_contrast_ratio,
    Density, Limit, Reset, Status, Theme, ValueMode,
};

use crate::{
    appearance::{Appearance, WidgetColumns},
    effects::{EffectPreset, ParticleStyle},
    i18n::{text, tr},
    model::{Model, ThemeDraft},
};

use super::{
    burn::{self, Level, Playback},
    chrome::{at, px},
    ledger::RowStyle,
    tokens::{self, font, number, semibold, Palette},
    widget_view,
    widgets::draw_notice,
    Action,
};

const SUBTAB_KEY: &str = "appearance-settings-subtab";

pub fn draw(ui: &mut Ui, model: &mut Model, actions: &mut Vec<Action>) {
    let p = Palette::new(&model.theme);
    let before = model.theme_draft.clone();
    let mut appearance = model.appearance.clone();
    let width = ui.available_width();

    let subtab_id = Id::new(SUBTAB_KEY);
    let mut is_settings = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(subtab_id))
        .unwrap_or(false);

    let bar_w = width.min(240.0);
    let (seg_row, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
    let seg_rect = at(seg_row, 0.0, 0.0, bar_w, 32.0);
    if let Some(next_settings) = subtab_segment(
        ui,
        seg_rect,
        [text("外观", "Appearance"), text("设置", "Settings")],
        is_settings,
        p,
    ) {
        is_settings = next_settings;
        ui.ctx().data_mut(|d| d.insert_temp(subtab_id, is_settings));
        ui.ctx().request_repaint();
    }
    ui.add_space(8.0);
    draw_notice(ui, model.theme_notice.as_ref());
    draw_notice(ui, model.layout_notice.as_ref());

    if is_settings {
        model.studio_preview_rect = None;
        model.studio_theme_preview = None;
        settings_scroll(ui, model, &mut appearance, actions);
    } else if width >= 672.0 {
        let preview_w = (width * 0.36).clamp(300.0, 384.0).floor();
        let controls_w = (width - preview_w - 16.0).max(200.0);
        let height = ui.available_height();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            ui.allocate_ui_with_layout(
                vec2(preview_w, height),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_width(preview_w);
                    ui.set_max_width(preview_w);
                    preview(ui, model, false, actions);
                },
            );
            ui.allocate_ui_with_layout(
                vec2(controls_w, height),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_width(controls_w);
                    appearance_scroll(ui, model, &mut appearance, actions);
                },
            );
        });
    } else {
        ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(width);
            preview(ui, model, true, actions);
        });
        ui.add_space(10.0);
        appearance_scroll(ui, model, &mut appearance, actions);
    }

    if appearance != model.appearance {
        actions.push(Action::UpdateAppearance(appearance));
    }
    if model.theme_draft != before
        && model.theme_draft != ThemeDraft::from_state(&model.theme, &model.prefs)
    {
        if let Ok(theme) = studio_theme(&model.theme_draft) {
            actions.push(Action::SaveAndApplyTheme {
                theme,
                snap_enabled: model.theme_draft.snap_enabled,
                pinned_default: model.theme_draft.pinned_default,
            });
        }
    }
}

fn subtab_segment(
    ui: &mut Ui,
    rect: Rect,
    labels: [&str; 2],
    is_settings: bool,
    p: Palette,
) -> Option<bool> {
    ui.painter().rect_filled(rect, 7.0, p.sunken);
    ui.painter()
        .rect_stroke(rect, 7.0, Stroke::new(px(ui), p.line), StrokeKind::Inside);
    let half_w = ((rect.width() - 4.0) * 0.5).max(1.0);
    let tab_h = (rect.height() - 4.0).max(1.0);
    let mut next = None;
    for (i, label) in labels.into_iter().enumerate() {
        let active = (i == 1) == is_settings;
        let tab_rect = at(rect, 2.0 + i as f32 * half_w, 2.0, half_w, tab_h);
        let resp = ui
            .interact(
                tab_rect,
                ui.make_persistent_id(("appearance-subtab", i)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
        if active {
            ui.painter().rect_filled(tab_rect, 5.0, p.surface);
            ui.painter().rect_stroke(
                tab_rect,
                5.0,
                Stroke::new(1.5_f32, p.accent),
                StrokeKind::Inside,
            );
        } else if resp.hovered() || resp.has_focus() {
            ui.painter().rect_filled(tab_rect, 5.0, p.canvas);
            if resp.has_focus() {
                ui.painter().rect_stroke(
                    tab_rect,
                    5.0,
                    Stroke::new(1.0_f32, p.strong),
                    StrokeKind::Inside,
                );
            }
        }
        let color = if active {
            p.accent
        } else if resp.hovered() {
            p.ink
        } else {
            p.secondary
        };
        let font_id = if active { semibold(12.5) } else { font(12.5) };
        super::chrome::text(ui, tab_rect, Align2::CENTER_CENTER, label, font_id, color);
        if resp.clicked() && !active {
            next = Some(i == 1);
        }
    }
    next
}

fn studio_theme(draft: &ThemeDraft) -> Result<Theme, String> {
    let theme = draft.validated_theme()?;
    if contrast(&theme) < 4.5 {
        return Err(text("颜色对比度需达到 4.5:1。", "Colors need at least 4.5:1 contrast.").into());
    }
    Ok(theme)
}

fn contrast(theme: &Theme) -> f64 {
    [&theme.background, &theme.surface].into_iter().map(|base| {
        wcag_contrast_ratio(&theme.accent, base).unwrap_or_default()
    }).fold(f64::INFINITY, f64::min)
}

fn preview(ui: &mut Ui, model: &mut Model, compact_strip: bool, actions: &mut Vec<Action>) {
    let p = Palette::new(&model.theme);
    let now = Instant::now();
    let playback = model.studio_preview;
    let sample = playback.and_then(|preview| preview.sample(now));
    let preview_preset = model.studio_theme_preview;
    let active_theme = studio_theme(&model.theme_draft).unwrap_or_else(|_| model.theme.clone());
    let theme = preview_preset.map_or_else(
        || active_theme.clone(),
        |preset| tokens::preset_theme(preset, &active_theme, &model.prefs.theme_rotation),
    );
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(text("实时预览", "Live preview"))
                .font(semibold(15.0))
                .color(p.ink),
        );
        if let Some(preset) = preview_preset {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(tokens::preset_name(preset))
                        .font(font(11.5))
                        .color(p.accent),
                );
            });
        }
    });
    ui.add_space(6.0);
    ui.label(
        RichText::new(text(
            "圆环显示剩余额度，环色区分窗口；虚线环表示该窗口没有数据，中心为 0 表示已用尽。",
            "A ring shows the quota left and its tint names the window. A dashed ring means no data; a 0 in the centre means used up.",
        ))
        .font(font(11.0))
        .color(p.secondary),
    );
    ui.add_space(4.0);
    let effect = playback.filter(|_| sample.is_some() && model.appearance.burn_effect);
    model.studio_preview_rect = Some(preview_hud(ui, model, &theme, effect, compact_strip));
    let playing = sample.is_some();
    let auditioning = playback.and_then(|preview| match preview.playback {
        Playback::Once(level) if sample.is_some() => Some(level),
        _ => None,
    });
    let tier_colors = model.appearance.effects.colors;
    ui.add_space(if compact_strip { 6.0 } else { 8.0 });
    // A manual scrub has no stage but still names the gear it lands in.
    let manual = playback.is_some_and(|preview| matches!(preview.playback, Playback::Manual { .. }));
    let active_sample = sample.filter(|sample| sample.stage.is_some() || manual);
    let rate = active_sample.and_then(|s| s.rate(WindowKey::FiveHours));
    let manual_rate = playback.and_then(|preview| match preview.playback {
        Playback::Manual { rate, .. } => Some(rate),
        _ => None,
    });
    let sensitivity = model.appearance.effects.sensitivity;
    let threshold = burn::thresholds(WindowKey::FiveHours, sensitivity).unwrap();
    let level = rate.and_then(|rate| burn::level_for_sample("5h", f64::from(rate), 60, sensitivity));
    let status = if let Some(s) = active_sample {
        let stage = match s.stage {
            Some(Level::Warm) => text("低速模拟", "Low sim"),
            Some(Level::Hot) => text("中速模拟", "Mid sim"),
            Some(Level::Blaze) => text("高速模拟", "High sim"),
            None => text("手动模拟", "Manual sim"),
        };
        let judged = match level {
            Some(Level::Warm) => text("余烬", "Ember"),
            Some(Level::Hot) => text("火苗", "Flame"),
            Some(Level::Blaze) => text("喷射", "Jet"),
            None => text("低于门槛", "Below threshold"),
        };
        format!("{stage} → {judged}")
    } else if playing {
        text("间歇", "Resting").to_owned()
    } else {
        text("静止常态", "Idle steady").to_owned()
    };
    let rate_text =
        rate.map(|rate| crate::i18n::format!("{rate:.1} %/分 · 5h", "{rate:.1} pp/min · 5h"));
    let status_w = ui
        .painter()
        .layout_no_wrap(status.clone(), semibold(12.0), p.accent)
        .size()
        .x;
    let rate_w = rate_text.as_ref().map_or(0.0, |text| {
        ui.painter()
            .layout_no_wrap(text.clone(), number(11.5), p.secondary)
            .size()
            .x
    });
    if rate_text.is_none() || status_w + rate_w + 8.0 <= ui.available_width() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(status).font(semibold(12.0)).color(p.accent));
            if let Some(rate_text) = rate_text {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(rate_text).font(number(11.5)).color(p.secondary));
                });
            }
        });
    } else {
        ui.label(RichText::new(status).font(semibold(12.0)).color(p.accent));
        if let Some(rate_text) = rate_text {
            ui.label(RichText::new(rate_text).font(number(11.5)).color(p.secondary));
        }
    }
    rate_scale(ui, threshold, rate, manual_rate, p, actions);
    if let Some(level) = level {
        ui.label(
            RichText::new(level.looks_like())
                .font(font(11.0))
                .color(p.secondary),
        );
    }
    if let Some(change) = sample.and_then(|sample| sample.next_change) {
        ui.ctx().request_repaint_after(change.max(Duration::from_millis(1)));
    }
    ui.add_space(if compact_strip { 4.0 } else { 6.0 });
    preview_controls(ui, p, playing, auditioning, tier_colors, actions);
}

fn preview_hud(
    ui: &mut Ui,
    model: &Model,
    theme: &Theme,
    playback: Option<burn::Preview>,
    compact_strip: bool,
) -> Rect {
    let now = Utc::now();
    let p = Palette::new(theme);
    let row_limit = if compact_strip { 2 } else { 3 };
    let mut accounts: Vec<_> = model
        .mock_batch
        .accounts
        .iter()
        .filter(|s| s.status == Status::Healthy)
        .take(row_limit)
        .cloned()
        .collect();
    let sample = playback.and_then(|preview| preview.sample(Instant::now()));
    for (row, account) in accounts.iter_mut().enumerate() {
        account.observed_at = Some(now);
        for (key, reset, remaining) in [
            (WindowKey::FiveHours, 137 + 23 * row as i64, [67.0, 9.0, 92.0][row]),
            (WindowKey::Week, 7380 + 1540 * row as i64, [49.0, 88.0, 27.0][row]),
        ] {
            if let Some(meter) = account.meters.iter_mut().find(|meter| meter.id == key.label()) {
                let loss = sample
                    .and_then(|s| s.rate(key).map(|rate| f64::from(rate) * (1.0 + s.elapsed.as_secs_f64() / 60.0)))
                    .unwrap_or_default();
                meter.limit = Limit::Ratio {
                    remaining_percent: (remaining - loss).max(0.0),
                };
                meter.reset = Reset::At {
                    at: now + TimeDelta::minutes(reset),
                };
            }
        }
    }
    let mut config = DisplayConfig::default();
    let catalog = quota_adapters::display::catalog(&accounts, &config);
    config.reconcile(&catalog);
    let rows = resolve_display_items(&accounts, &catalog, &config);
    let columns = WidgetColumns::from_rows(&rows, model.appearance.widget.show_monthly);
    let style = RowStyle {
        p,
        theme,
        appearance: &model.appearance,
        now,
        show_used: false,
        compact: true,
        show_reset: model.appearance.widget.show_reset,
        recent: None,
        show_recent: false,
        heat: None,
        preview: playback,
        reduce_motion: model.reduce_motion(),
        balance_debits: None,
    };
    let width = ui.available_width();
    let row_h = 22.0;
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(px(ui), p.line))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width((width - 22.0).max(1.0));
            let row_width = ui.available_width();
            let size = vec2(row_width, 18.0 + rows.len() as f32 * row_h);
            super::paint_background(ui, Rect::from_min_size(ui.cursor().min, size), model);
            let header = ui
                .allocate_exact_size(vec2(row_width, 18.0), Sense::hover())
                .0;
            widget_view::draw_headers(ui, header, columns, row_width, p);
            widget_view::draw_ledger(ui, &rows, &style, columns, row_h, None, None, &mut Vec::new());
        })
        .response
        .rect
}

fn quantize_rate(value: f32, max_rate: f32) -> f32 {
    let rounded = (value.clamp(0.0, max_rate) * 10.0).round() / 10.0;
    if rounded == 0.0 {
        0.0
    } else {
        rounded.clamp(0.0, max_rate)
    }
}

fn rate_scale(
    ui: &mut Ui,
    threshold: [f32; 3],
    active_rate: Option<f32>,
    manual_rate: Option<f32>,
    p: Palette,
    actions: &mut Vec<Action>,
) {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click_and_drag());
    let cursor = if response.dragged() {
        CursorIcon::Grabbing
    } else {
        CursorIcon::PointingHand
    };
    let response = response.on_hover_cursor(cursor);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Slider,
            true,
            text("5h 消耗速率模拟", "5h burn rate simulation"),
        )
    });
    let unit_label = text("%/分", "pp/min");
    let unit_g = ui
        .painter()
        .layout_no_wrap(unit_label.into(), font(11.0), p.secondary);
    let unit_w = unit_g.size().x + 12.0;
    let track = at(r, 10.0, 10.0, (r.width() - 10.0 - unit_w).max(40.0), 5.0);
    ui.painter().galley(
        pos2(r.right() - unit_g.size().x, track.center().y - unit_g.size().y * 0.5),
        unit_g,
        p.secondary,
    );
    let range = ((8.0_f32.max(threshold[2] * 1.25)) * 10.0).ceil() / 10.0;
    let is_active = active_rate.is_some();
    let clamped_base = active_rate.or(manual_rate).unwrap_or(0.0).clamp(0.0, range);
    let pointer_active = response.dragged()
        || response.drag_stopped()
        || response.clicked()
        || (response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down()));
    if response.drag_started() || response.clicked() {
        response.request_focus();
    }
    let pointer_rate = pointer_active.then(|| {
        response
            .interact_pointer_pos()
            .map(|pos| {
                let t = ((pos.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0);
                quantize_rate(t * range, range)
            })
            .unwrap_or_else(|| quantize_rate(clamped_base, range))
    });
    let has_focus = response.has_focus();
    let key_rate = if !pointer_active && has_focus {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                },
            );
        });
        ui.input(|i| {
            let step = if i.modifiers.shift { 0.5 } else { 0.1 };
            if i.key_pressed(egui::Key::ArrowLeft) {
                Some(quantize_rate(clamped_base - step, range))
            } else if i.key_pressed(egui::Key::ArrowRight) {
                Some(quantize_rate(clamped_base + step, range))
            } else if i.key_pressed(egui::Key::Home) {
                Some(0.0)
            } else if i.key_pressed(egui::Key::End) {
                Some(quantize_rate(range, range))
            } else {
                None
            }
        })
    } else {
        None
    };
    let scrub_rate = pointer_rate.or(key_rate);
    if let Some(next_rate) = scrub_rate {
        actions.push(Action::ScrubBurn(next_rate));
    }
    let thumb_rate = scrub_rate.unwrap_or(clamped_base);
    let x_at = |value: f32| track.left() + (value / range).clamp(0.0, 1.0) * track.width();
    let thumb_x = x_at(thumb_rate);
    let engaged = is_active || scrub_rate.is_some();
    let fill_color = if !engaged {
        p.secondary
    } else if thumb_rate >= threshold[2] {
        p.critical
    } else if thumb_rate >= threshold[1] {
        p.warning
    } else if thumb_rate >= threshold[0] {
        p.live
    } else {
        p.accent
    };
    ui.painter().rect_filled(track, 2.5, p.track);
    if thumb_x > track.left() {
        ui.painter().rect_filled(
            Rect::from_min_max(track.min, pos2(thumb_x, track.bottom())),
            2.5,
            fill_color,
        );
    }
    let mut last_label_right = f32::NEG_INFINITY;
    for (i, value) in threshold.into_iter().enumerate() {
        let x = x_at(value);
        let color = [p.live, p.warning, p.critical][i];
        ui.painter().line_segment(
            [pos2(x, track.top() - 2.0), pos2(x, track.bottom() + 3.0)],
            Stroke::new(1.5_f32, color),
        );
        let g = ui
            .painter()
            .layout_no_wrap(format!("{value:.2}"), number(11.0), p.secondary);
        let w = g.size().x;
        let desired_left = if i == 0 {
            x - 2.0
        } else if i == 2 {
            x - w + 2.0
        } else {
            x - w * 0.5
        };
        let left = desired_left.clamp(track.left(), (track.right() - w).max(track.left()));
        if left >= last_label_right + 4.0 {
            ui.painter()
                .galley(pos2(left, r.bottom() - g.size().y), g, p.secondary);
            last_label_right = left + w;
        }
    }
    let thumb_center = pos2(thumb_x, track.center().y);
    let hovered_or_dragged = response.hovered() || response.dragged();
    let thumb_radius = if response.dragged() {
        6.5
    } else if hovered_or_dragged {
        6.0
    } else {
        5.5
    };
    if has_focus {
        ui.painter().circle_stroke(
            thumb_center,
            thumb_radius + 3.0,
            Stroke::new(1.2_f32, p.accent),
        );
    }
    let thumb_stroke = if engaged || hovered_or_dragged {
        fill_color
    } else {
        p.strong
    };
    ui.painter()
        .circle_filled(thumb_center, thumb_radius, p.surface);
    ui.painter().circle_stroke(
        thumb_center,
        thumb_radius,
        Stroke::new(2.0_f32, thumb_stroke),
    );
}

fn appearance_scroll(
    ui: &mut Ui,
    model: &mut Model,
    appearance: &mut Appearance,
    actions: &mut Vec<Action>,
) {
    let p = Palette::new(&model.theme);
    ScrollArea::vertical()
        .id_salt("appearance-controls")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(760.0));
            ui.spacing_mut().interact_size.y = ui.spacing().interact_size.y.max(26.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            section_card(ui, p, text("主题与配色", "Theme & colors"), |ui| {
                appearance_controls(ui, model, appearance, actions);
            });
            section_card(ui, p, text("动效", "Effects"), |ui| {
                effect_controls(ui, model, appearance, actions);
            });
            section_card(ui, p, text("轮换", "Rotation"), |ui| {
                rotation_controls(ui, model, actions);
            });
            ui.add_space(12.0);
        });
}

fn settings_scroll(
    ui: &mut Ui,
    model: &mut Model,
    appearance: &mut Appearance,
    actions: &mut Vec<Action>,
) {
    let p = Palette::new(&model.theme);
    ScrollArea::vertical()
        .id_salt("settings-controls")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(760.0));
            ui.spacing_mut().interact_size.y = ui.spacing().interact_size.y.max(26.0);
            ui.spacing_mut().item_spacing.y = 10.0;
            section_card(ui, p, text("通用", "General"), |ui| {
                general_controls(ui, model, appearance, p, actions);
            });
            section_card(ui, p, text("悬浮窗行为", "Floating widget"), |ui| {
                ui.checkbox(&mut model.theme_draft.pinned_default, tr("默认置顶"));
                ui.checkbox(&mut model.theme_draft.snap_enabled, tr("拖拽边缘吸附"));
                widget_view::settings_behavior(ui, model, &mut appearance.widget, actions);
            });
            widget_view::settings_display(ui, model, actions);
            ui.add_space(12.0);
        });
}

fn section_card(ui: &mut Ui, p: Palette, heading: &str, body: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(px(ui), p.line))
        .corner_radius(6)
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width((ui.available_width() - 4.0).max(1.0));
            ui.label(RichText::new(heading).font(semibold(15.0)).color(p.ink));
            ui.add_space(6.0);
            body(ui);
        });
}

fn appearance_controls(ui: &mut Ui, model: &mut Model, appearance: &mut Appearance, actions: &mut Vec<Action>) {
    let rotation = &model.prefs.theme_rotation;
    let p = Palette::new(&model.theme);
    let mut presets: Vec<_> = tokens::PRESETS.iter().map(|(preset, _)| *preset).collect();
    if rotation.colors.contains_key(&StudioPreset::Personal) {
        presets.push(StudioPreset::Personal);
    }
    let avail = ui.available_width();
    let cols = if avail >= 500.0 { 3 } else { 2 };
    let gap = 8.0;
    let card_w = ((avail - gap * (cols - 1) as f32) / cols as f32).floor().max(1.0);
    let mut hovered_any = None;
    let mut clicked_any = false;
    for row in presets.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for &preset in row {
                let theme = tokens::preset_theme(preset, &model.theme, rotation);
                let colors = Palette::new(&theme);
                let selected = Some(preset) == rotation.active;
                ui.push_id(preset, |ui| {
                    let (card_rect, resp) = ui
                        .allocate_exact_size(vec2(card_w, 60.0), Sense::click());
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    let label = tokens::preset_name(preset);
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label)
                    });
                    if resp.hovered() {
                        hovered_any = Some(preset);
                    }
                    let ring = if selected {
                        Stroke::new(2.0_f32, p.accent)
                    } else if resp.hovered() || resp.has_focus() {
                        Stroke::new(1.5_f32, p.strong)
                    } else {
                        Stroke::new(px(ui), p.line)
                    };
                    ui.painter().rect_filled(card_rect, 6.0, colors.canvas);
                    let mini_card = at(card_rect, 6.0, 6.0, (card_w - 12.0).max(20.0), 28.0);
                    ui.painter().rect_filled(mini_card, 4.0, colors.surface);
                    ui.painter().rect_stroke(
                        mini_card,
                        4.0,
                        Stroke::new(1.0_f32, colors.line),
                        StrokeKind::Inside,
                    );
                    let bar1 = at(mini_card, 6.0, 8.0, (mini_card.width() - 28.0).max(12.0), 4.0);
                    ui.painter().rect_filled(bar1, 2.0, colors.track);
                    ui.painter().rect_filled(
                        at(bar1, 0.0, 0.0, bar1.width() * 0.72, 4.0),
                        2.0,
                        colors.live,
                    );
                    let bar2 = at(mini_card, 6.0, 16.0, (mini_card.width() - 28.0).max(12.0), 4.0);
                    ui.painter().rect_filled(bar2, 2.0, colors.track);
                    ui.painter().rect_filled(
                        at(bar2, 0.0, 0.0, bar2.width() * 0.35, 4.0),
                        2.0,
                        colors.warning,
                    );
                    ui.painter().rect_filled(
                        at(mini_card, mini_card.width() - 16.0, 8.0, 10.0, 12.0),
                        2.5,
                        colors.accent,
                    );
                    let title_rect = at(card_rect, 8.0, 36.0, (card_w - 16.0).max(12.0), 20.0);
                    super::chrome::text(
                        ui,
                        title_rect,
                        Align2::LEFT_CENTER,
                        label,
                        if selected { semibold(12.0) } else { font(12.0) },
                        colors.ink,
                    );
                    ui.painter()
                        .rect_stroke(card_rect, 6.0, ring, StrokeKind::Inside);
                    if resp.clicked() {
                        clicked_any = true;
                        actions.push(Action::ApplyThemePreset(preset));
                    }
                });
            }
        });
    }
    if !clicked_any {
        let target_preview = hovered_any.filter(|preset| Some(*preset) != rotation.active);
        match (target_preview, model.studio_theme_preview) {
            (Some(preset), current) if current != Some(preset) => {
                actions.push(Action::PreviewTheme(preset));
            }
            (None, Some(current)) => {
                actions.push(Action::PreviewTheme(current));
            }
            _ => {}
        }
    }
    ui.add_space(4.0);
    egui::CollapsingHeader::new(text("配色", "Theme colors")).show(ui, |ui| {
        let theme = model.theme_draft.to_theme();
        let p = Palette::new(&theme);
        let default = rotation.active
            .map(|preset| tokens::preset_theme(preset, &theme, &ThemeRotation::default()))
            .unwrap_or_else(tokens::default_theme);
        let draft = &mut model.theme_draft;
        let set = if p.light { LIGHT_SURFACES } else { DARK_SURFACES };
        let accent_ratio = contrast(&theme);
        let base_ratio = wcag_contrast_ratio(&draft.accent_hex, &draft.background_hex).unwrap_or(0.0);
        let panel_ratio = wcag_contrast_ratio(&draft.accent_hex, &draft.surface_hex).unwrap_or(0.0);
        tone(ui, "theme-accent", text("强调色", "Accent"), &mut draft.accent_hex, &default.accent,
            if p.light { DARK_ACCENTS } else { LIGHT_ACCENTS }, Some(accent_ratio), p);
        tone(ui, "theme-base", text("窗口底色", "Window"), &mut draft.background_hex, &default.background, set, Some(base_ratio), p);
        tone(ui, "theme-panel", text("面板底色", "Panel"), &mut draft.surface_hex, &default.surface, set, Some(panel_ratio), p);
        if let Err(err) = studio_theme(draft) {
            ui.label(RichText::new(if tokens::try_color(&draft.accent_hex).is_none()
                || tokens::try_color(&draft.background_hex).is_none() || tokens::try_color(&draft.surface_hex).is_none() {
                text("使用 #RRGGBB 格式，非法颜色不会保存。", "Use #RRGGBB. Invalid colors will not be saved.").to_owned()
            } else if accent_ratio < 4.5 {
                text("对比度低于 4.5:1，未保存。", "Contrast below 4.5:1; not saved.").to_owned()
            } else if crate::i18n::english() {
                "Choose two light or two dark surfaces.".to_owned()
            } else { err }).color(p.critical));
        }
    });
    egui::CollapsingHeader::new(text("布局、背景与主题文件", "Layout, background & theme files")).show(ui, |ui| {
        let d = &mut model.theme_draft;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut d.density, Density::Comfortable, tr("标准"));
            ui.selectable_value(&mut d.density, Density::Compact, tr("紧凑"));
            ui.selectable_value(&mut d.value_mode, ValueMode::Percent, tr("百分比优先"));
            ui.selectable_value(&mut d.value_mode, ValueMode::Absolute, tr("绝对值优先"));
        });
        ui.checkbox(&mut d.show_countdown, tr("显示重置倒计时"));
        ui.horizontal_wrapped(|ui| {
            for (label, action) in [
                (tr("导入主题"), Action::ImportThemeDialog),
                (tr("导出主题"), Action::ExportThemeDialog),
                (tr("导入布局"), Action::ImportLayoutDialog),
                (tr("选择 PNG"), Action::ChooseBackground),
            ] {
                if ui.button(label).clicked() { actions.push(action); }
            }
        });
        if let Some(bg) = &mut appearance.background {
            slider(ui, tr("图像浓度"), &mut bg.opacity, 0..=35, "%", "");
            if ui.button(tr("移除背景图")).clicked() {
                appearance.background = None;
            }
        }
    });
}

const LIGHT_SURFACES: [&str; 8] = ["#F6F4EF", "#FFFFFF", "#F4F8F8", "#E8F0EC", "#F2ECE5", "#F3EEF8", "#E8EEF8", "#FBFAF6"];
const DARK_SURFACES: [&str; 8] = ["#13171F", "#1D232F", "#191526", "#241D36", "#0B1A16", "#122922", "#102438", "#000000"];
const DARK_ACCENTS: [&str; 8] = ["#0F7B6C", "#105C9E", "#6240A0", "#302730", "#AD4F0E", "#A32736", "#34652F", "#323B46"];
const LIGHT_ACCENTS: [&str; 8] = ["#7FA8D9", "#34D89A", "#CCAEFF", "#3DE0CC", "#F5B544", "#FF9C94", "#9AD096", "#FFF1D0"];

pub(super) fn recommended_accents(p: Palette) -> [&'static str; 8] {
    if p.light {
        DARK_ACCENTS
    } else {
        LIGHT_ACCENTS
    }
}

pub(super) fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

pub(super) fn hex_picker(
    ui: &mut Ui,
    value: &mut String,
    recommendations: [&str; 8],
    p: Palette,
    fallback: Color32,
    allow_empty: bool,
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
    let parsed = tokens::try_color(value);
    ui.painter().rect_filled(rect, 4.0, parsed.unwrap_or(fallback));
    if parsed.is_none() && (!allow_empty || !value.trim().is_empty()) {
        ui.painter().rect_stroke(
            rect,
            4.0,
            Stroke::new(1.0_f32, p.critical),
            egui::StrokeKind::Inside,
        );
    }
    let edit = ui.add(
        egui::TextEdit::singleline(value)
            .desired_width(72.0)
            .hint_text("#RRGGBB")
            .font(egui::TextStyle::Monospace),
    );
    ui.spacing_mut().item_spacing.x = 2.0;
    for recommended in recommendations {
        let (rect, hit) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
        hit.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, recommended)
        });
        ui.painter().rect_filled(rect.shrink(0.5), 3.0, tokens::color(recommended));
        if hit.has_focus() || hit.hovered() || value.eq_ignore_ascii_case(recommended) {
            let stroke = if hit.has_focus() {
                p.accent
            } else {
                ui.visuals().text_color()
            };
            ui.painter().rect_stroke(
                rect,
                3.0,
                Stroke::new(1.2_f32, stroke),
                egui::StrokeKind::Inside,
            );
        }
        if hit.on_hover_text(recommended).clicked() {
            *value = recommended.into();
        }
    }
    ui.spacing_mut().item_spacing.x = 6.0;
    edit
}

fn tone(
    ui: &mut Ui,
    id: &str,
    name: &str,
    value: &mut String,
    default: &str,
    recommendations: [&str; 8],
    contrast: Option<f64>,
    p: Palette,
) -> (egui::Response, bool) {
    ui.push_id(id, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(name);
            let edit = hex_picker(ui, value, recommendations, p, p.sunken, false);
            let reset_clicked = ui.small_button(text("重置", "Reset")).clicked();
            if reset_clicked {
                *value = default.into();
            }
            if let Some(ratio) = contrast {
                let low = ratio < 4.5;
                ui.label(
                    RichText::new(crate::i18n::format!("对比 {ratio:.1}", "CR {ratio:.1}"))
                        .font(font(11.0))
                        .color(if low { p.critical } else { p.secondary }),
                );
            }
            (edit, reset_clicked)
        })
        .inner
    })
    .inner
}

#[derive(Clone, Copy)]
enum PlaybackIcon {
    Play,
    Pause,
}

fn playback_button_width(ui: &Ui, label: &str, min_width: f32) -> f32 {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font(12.0), ui.visuals().text_color());
    let icon_w = 10.0;
    let gap = 5.0;
    let pad_x = 8.0;
    (pad_x * 2.0 + icon_w + gap + galley.size().x).max(min_width)
}

fn playback_button(ui: &mut Ui, icon: PlaybackIcon, label: &str, min_width: f32) -> bool {
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font(12.0), ui.visuals().text_color());
    let icon_w = 10.0;
    let gap = 5.0;
    let pad_x = 8.0;
    let max_w = ui.available_width().max(1.0);
    let width = (pad_x * 2.0 + icon_w + gap + galley.size().x).max(min_width).min(max_w);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let visuals = ui.style().interact(&response);
    ui.painter().rect_filled(rect, visuals.corner_radius, visuals.weak_bg_fill);
    ui.painter().rect_stroke(rect, visuals.corner_radius, visuals.bg_stroke, egui::StrokeKind::Inside);
    let fg = visuals.fg_stroke.color;
    let content_w = (icon_w + gap + galley.size().x).min((rect.width() - pad_x).max(1.0));
    let start_x = rect.center().x - content_w * 0.5;
    let cx = start_x + icon_w * 0.5;
    let cy = rect.center().y;
    match icon {
        PlaybackIcon::Play => {
            ui.painter().add(egui::Shape::convex_polygon(
                vec![pos2(cx - 3.0, cy - 4.0), pos2(cx - 3.0, cy + 4.0), pos2(cx + 4.0, cy)],
                fg,
                Stroke::NONE,
            ));
        }
        PlaybackIcon::Pause => {
            ui.painter().rect_filled(Rect::from_min_size(pos2(cx - 3.5, cy - 4.0), vec2(2.5, 8.0)), 0.5, fg);
            ui.painter().rect_filled(Rect::from_min_size(pos2(cx + 1.0, cy - 4.0), vec2(2.5, 8.0)), 0.5, fg);
        }
    }
    let text_x = start_x + icon_w + gap;
    let text_y = cy - galley.size().y * 0.5;
    ui.painter().galley(pos2(text_x, text_y), galley, fg);
    response.clicked()
}

fn tier_button_min_width(ui: &Ui, label: &str) -> f32 {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), semibold(12.0), ui.visuals().text_color());
    14.0 + 7.0 + 5.0 + 9.0 + 4.0 + galley.size().x
}

fn preview_controls(
    ui: &mut Ui,
    p: Palette,
    playing: bool,
    auditioning: Option<Level>,
    tier_colors: [[u8; 3]; 3],
    actions: &mut Vec<Action>,
) {
    let play_label = if playing {
        text("暂停预演", "Pause preview")
    } else {
        text("播放预演", "Play preview")
    };
    let play_icon = if playing {
        PlaybackIcon::Pause
    } else {
        PlaybackIcon::Play
    };
    let play_w = playback_button_width(ui, play_label, 0.0).ceil();
    let max_tier_min = Level::ALL
        .into_iter()
        .map(|level| tier_button_min_width(ui, level.name()))
        .fold(76.0_f32, f32::max);
    let gap = 6.0;
    let avail = ui.available_width();
    if avail - play_w - gap * 3.0 >= max_tier_min * 3.0 {
        let tier_w = ((avail - play_w - gap * 3.0) / 3.0)
            .floor()
            .max(max_tier_min);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if playback_button(ui, play_icon, play_label, 0.0) {
                actions.push(if playing { Action::StopPreview } else { Action::PreviewBurn });
            }
            for level in Level::ALL {
                if tier_audition_button(
                    ui,
                    p,
                    level,
                    tier_colors[level.index()],
                    auditioning == Some(level),
                    tier_w,
                ) {
                    actions.push(Action::AuditionBurn(level));
                }
            }
        });
    } else {
        if playback_button(ui, play_icon, play_label, 0.0) {
            actions.push(if playing { Action::StopPreview } else { Action::PreviewBurn });
        }
        ui.add_space(6.0);
        let tier_w = ((avail - gap * 2.0) / 3.0).floor().max(1.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for level in Level::ALL {
                if tier_audition_button(
                    ui,
                    p,
                    level,
                    tier_colors[level.index()],
                    auditioning == Some(level),
                    tier_w,
                ) {
                    actions.push(Action::AuditionBurn(level));
                }
            }
        });
    }
}

fn tier_audition_button(
    ui: &mut Ui,
    p: Palette,
    level: Level,
    rgb: [u8; 3],
    playing: bool,
    width: f32,
) -> bool {
    let w = width.min(ui.available_width().max(1.0));
    let (rect, response) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let a11y = format!(
        "{} {}",
        if playing { text("停止", "Stop") } else { text("试听", "Preview") },
        level.name()
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, a11y.clone()));
    let response = response.on_hover_text(a11y);
    let visuals = ui.style().interact(&response);
    let (fill, stroke, fg) = if playing {
        (p.surface, Stroke::new(1.5_f32, p.accent), p.accent)
    } else {
        (visuals.weak_bg_fill, visuals.bg_stroke, visuals.fg_stroke.color)
    };
    ui.painter().rect_filled(rect, visuals.corner_radius, fill);
    ui.painter()
        .rect_stroke(rect, visuals.corner_radius, stroke, StrokeKind::Inside);
    let galley = ui
        .painter()
        .layout_no_wrap(level.name().to_owned(), semibold(12.0), fg);
    let dot_d = 7.0;
    let gap1 = 5.0;
    let icon_w = 9.0;
    let gap2 = 4.0;
    let content_w =
        (dot_d + gap1 + icon_w + gap2 + galley.size().x).min((rect.width() - 8.0).max(1.0));
    let start_x = rect.center().x - content_w * 0.5;
    let cy = rect.center().y;
    ui.painter().circle_filled(
        pos2(start_x + dot_d * 0.5, cy),
        dot_d * 0.5,
        Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
    );
    let ix = start_x + dot_d + gap1 + icon_w * 0.5;
    if playing {
        ui.painter().rect_filled(
            Rect::from_min_size(pos2(ix - 3.0, cy - 3.0), vec2(6.0, 6.0)),
            1.0,
            fg,
        );
    } else {
        ui.painter().add(egui::Shape::convex_polygon(
            vec![
                pos2(ix - 2.5, cy - 3.5),
                pos2(ix - 2.5, cy + 3.5),
                pos2(ix + 3.5, cy),
            ],
            fg,
            Stroke::NONE,
        ));
    }
    let text_x = start_x + dot_d + gap1 + icon_w + gap2;
    ui.painter()
        .galley(pos2(text_x, cy - galley.size().y * 0.5), galley, fg);
    response.clicked()
}

fn effect_controls(ui: &mut Ui, model: &mut Model, appearance: &mut Appearance, actions: &mut Vec<Action>) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        ui.checkbox(&mut appearance.burn_effect, text("悬浮窗消耗特效", "Widget burn effects"));
        ui.checkbox(&mut appearance.recent_usage, tr("标记近期消耗"));
    });
    let preset = &mut appearance.effects;
    let p = Palette::new(&model.theme);
    let mut intensity = preset.intensity;
    let max = crate::effects::EffectPreset::MAX_INTENSITY;
    let intensity_hint = text(
        "拉满时喷流会溅出悬浮窗。",
        "At maximum, the jet spills beyond the widget.",
    );
    let mut sensitivity = preset.sensitivity.max(50);
    let mut intensity_changed = false;
    let mut sensitivity_changed = false;
    let avail = ui.available_width();
    if avail >= 520.0 {
        let col_w = ((avail - 14.0) * 0.5).floor().max(1.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            ui.allocate_ui_with_layout(vec2(col_w, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(col_w);
                intensity_changed = slider(
                    ui,
                    text("强度", "Intensity"),
                    &mut intensity,
                    0..=max,
                    "%",
                    intensity_hint,
                );
            });
            ui.allocate_ui_with_layout(vec2(col_w, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(col_w);
                sensitivity_changed = slider(
                    ui,
                    text("灵敏度", "Sensitivity"),
                    &mut sensitivity,
                    50..=300,
                    "%",
                    text("越高，越少消耗就能点燃", "Higher ignites at a lower rate"),
                );
            });
        });
    } else {
        intensity_changed = slider(
            ui,
            text("强度", "Intensity"),
            &mut intensity,
            0..=max,
            "%",
            intensity_hint,
        );
        sensitivity_changed = slider(
            ui,
            text("灵敏度", "Sensitivity"),
            &mut sensitivity,
            50..=300,
            "%",
            text("越高，越少消耗就能点燃", "Higher ignites at a lower rate"),
        );
    }
    if intensity_changed {
        preset.intensity = intensity;
        if intensity == max && appearance.burn_effect && !model.reduce_motion() {
            model.studio_preview = Some(burn::Preview {
                start: Instant::now(),
                playback: Playback::Once(Level::Blaze),
            });
            ui.ctx().request_repaint();
        }
    }
    if sensitivity_changed {
        preset.sensitivity = sensitivity;
    }
    // The three gears, so the preview buttons and the sliders share one vocabulary.
    for level in Level::ALL {
        let [r, g, b] = preset.colors[level.index()];
        ui.horizontal(|ui| {
            let (dot, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
            ui.painter()
                .circle_filled(dot.center(), 3.5, Color32::from_rgb(r, g, b));
            ui.label(RichText::new(level.name()).font(semibold(11.5)).color(p.ink));
            ui.label(RichText::new(level.looks_like()).font(font(11.0)).color(p.secondary));
        });
    }
    egui::CollapsingHeader::new(text("自定义特效与预设", "Customize effects & presets")).show(ui, |ui| {
        preset_controls(ui, preset, actions, p, &model.theme.background);
    });
    egui::CollapsingHeader::new(text("额度颜色与阈值", "Quota colors & thresholds")).show(ui, |ui| {
        let urgent = &mut model.theme_draft.low_threshold;
        slider(ui, text("紧迫 ≤", "Urgent ≤"), urgent, 5..=50, "%", "");
        let watch = &mut appearance.quota_colors.watch_at;
        *watch = (*watch).max(urgent.saturating_add(1)).min(99);
        slider(ui, text("留意 ≤", "Watch ≤"), watch, urgent.saturating_add(1)..=99, "%", "");
        let recommend = if p.light { DARK_ACCENTS } else { LIGHT_ACCENTS };
        let original = crate::effects::QuotaColors::default();
        let mut blocked_low_contrast = false;
        for (id, name, color, default) in [
            ("healthy", text("充足", "Healthy"), &mut appearance.quota_colors.healthy, original.healthy),
            ("watch", text("留意", "Watch"), &mut appearance.quota_colors.watch, original.watch),
            ("urgent", text("紧迫", "Urgent"), &mut appearance.quota_colors.urgent, original.urgent),
        ] {
            blocked_low_contrast |= rgb_tone(ui, id, name, color, default, recommend, &model.theme.background, true, p);
        }
        if blocked_low_contrast {
            ui.label(
                RichText::new(text("数字色与底色的对比度低于 4.5，未保存。", "Digit contrast below 4.5; not saved."))
                    .font(font(11.0))
                    .color(p.critical),
            );
        }
    });
}

fn slider<N: egui::emath::Numeric>(
    ui: &mut Ui, label: &str, value: &mut N, range: std::ops::RangeInclusive<N>, suffix: &str, hint: &str,
) -> bool {
    let avail = ui.available_width();
    let label_w = ui
        .painter()
        .layout_no_wrap(label.to_owned(), semibold(12.0), ui.visuals().text_color())
        .size()
        .x;
    let changed = ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().interact_size.y = ui.spacing().interact_size.y.max(26.0);
        ui.spacing_mut().slider_width = (avail - label_w - 84.0).clamp(96.0, 220.0);
        ui.label(RichText::new(label).font(semibold(12.0)));
        ui.add(egui::Slider::new(value, range).suffix(suffix)).changed()
    }).inner;
    if !hint.is_empty() {
        ui.label(RichText::new(hint).font(font(11.0)).color(ui.visuals().weak_text_color()));
    }
    changed
}

fn rgb_tone(
    ui: &mut Ui,
    id: &str,
    label: &str,
    color: &mut [u8; 3],
    default: [u8; 3],
    recommendations: [&str; 8],
    background: &str,
    enforce_contrast: bool,
    p: Palette,
) -> bool {
    let key = ui.make_persistent_id(("hex-draft", id));
    let mut value = ui.data(|data| data.get_temp::<String>(key)).unwrap_or_else(|| hex(*color));
    let contrast = wcag_contrast_ratio(&value, background).unwrap_or(0.0);
    let (entry, reset_clicked) = tone(ui, id, label, &mut value, &hex(default), recommendations, Some(contrast), p);
    let updated_contrast = wcag_contrast_ratio(&value, background).unwrap_or(0.0);
    let low_contrast = enforce_contrast && !reset_clicked && updated_contrast < 4.5;
    if let Some(parsed) = tokens::try_color(&value) {
        if !low_contrast {
            *color = [parsed.r(), parsed.g(), parsed.b()];
        }
    }
    let has_focus = entry.has_focus();
    ui.data_mut(|data| {
        if has_focus {
            data.insert_temp(key, value);
        } else {
            data.remove::<String>(key);
        }
    });
    low_contrast && has_focus
}

fn preset_controls(ui: &mut Ui, preset: &mut EffectPreset, actions: &mut Vec<Action>, p: Palette, background: &str) {
    ui.horizontal_wrapped(|ui| {
        for (style, name) in [
            (ParticleStyle::Trail, text("扣血残影", "Afterglow")),
            (ParticleStyle::Sparks, text("火花", "Sparks")),
            (ParticleStyle::Embers, text("余烬", "Embers")),
            (ParticleStyle::Pixels, text("像素", "Pixels")),
        ] {
            ui.selectable_value(&mut preset.style, style, name);
        }
    });
    slider(ui, text("粒子上限", "Particle cap"), &mut preset.particles, 0..=24, "", "");
    slider(ui, text("残影", "Recoil"), &mut preset.trail_millis, 150..=1200, " ms", "");
    slider(ui, text("喷射距离", "Spread"), &mut preset.spread, 30..=160, "%", "");
    slider(ui, text("浮力", "Buoyancy"), &mut preset.gravity, 0..=180, "%", "");
    for (id, level) in ["warm", "hot", "blaze"].into_iter().zip(Level::ALL) {
        rgb_tone(ui, id, level.name(), &mut preset.colors[level.index()], EffectPreset::WARM_COLORS[level.index()],
            if p.light { DARK_ACCENTS } else { LIGHT_ACCENTS }, background, false, p);
    }
    ui.horizontal_wrapped(|ui| {
        if ui.button(text("导入 JSON", "Import JSON")).clicked() { actions.push(Action::ImportEffectsDialog); }
        if ui.button(text("导出 JSON", "Export JSON")).clicked() { actions.push(Action::ExportEffectsDialog); }
        if ui.button(text("恢复默认特效", "Reset effects")).clicked() { *preset = EffectPreset::default(); }
    });
}

fn rotation_controls(ui: &mut Ui, model: &Model, actions: &mut Vec<Action>) {
    let before = &model.prefs.theme_rotation;
    let mut rotation = before.clone();
    ui.checkbox(&mut rotation.enabled, text("自动轮换", "Automatic rotation"));
    ui.horizontal_wrapped(|ui| {
        ui.label(text("间隔", "Every"));
        for days in ThemeRotation::INTERVALS {
            ui.selectable_value(&mut rotation.days, days, crate::i18n::format!("{days} 天", "{days} d"));
        }
    });
    ui.horizontal_wrapped(|ui| {
        for preset in tokens::PRESETS.iter().map(|(preset, _)| *preset)
            .chain(rotation.colors.contains_key(&StudioPreset::Personal).then_some(StudioPreset::Personal)) {
            let mut included = rotation.included.contains(&preset);
            if ui.checkbox(&mut included, tokens::preset_name(preset)).changed() {
                if included { rotation.included.push(preset); }
                else { rotation.included.retain(|entry| *entry != preset); }
            }
        }
    });
    let can_rotate = !rotation.candidates().is_empty();
    ui.horizontal_wrapped(|ui| {
        if ui.add_enabled(can_rotate, egui::Button::new(text("立即换一套", "Rotate now"))).clicked() {
            actions.push(Action::RotateTheme);
        }
        if !can_rotate {
            ui.label(text("请选择另一套配色。", "Select another theme."));
        } else if let Some(next) = rotation.next_at.filter(|_| rotation.enabled) {
            let local = next.with_timezone(&Local);
            let date = if crate::i18n::english() {
                local.format("%b %d, %H:%M").to_string()
            } else {
                format!(
                    "{}月{}日 {:02}:{:02}",
                    local.month(),
                    local.day(),
                    local.hour(),
                    local.minute()
                )
            };
            ui.label(crate::i18n::format!("下次：{date}", "Next: {date}"));
        }
    });
    if rotation != *before { actions.push(Action::SetThemeRotation(rotation)); }
}

const SAMPLE_INTERVAL_OPTIONS: [u64; 6] = [10, 15, 20, 30, 45, 60];

fn general_controls(
    ui: &mut Ui,
    model: &Model,
    appearance: &mut Appearance,
    p: Palette,
    actions: &mut Vec<Action>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(text("额度采样周期", "Quota sampling interval"));
        egui::ComboBox::from_id_salt("appearance-sample-interval")
            .selected_text(crate::i18n::format!(
                "{} 秒",
                "{} s",
                appearance.sample_interval_seconds
            ))
            .show_ui(ui, |ui| {
                for secs in SAMPLE_INTERVAL_OPTIONS {
                    ui.selectable_value(
                        &mut appearance.sample_interval_seconds,
                        secs,
                        crate::i18n::format!("{secs} 秒", "{secs} s"),
                    );
                }
            });
    });
    ui.label(
        RichText::new(text(
            "消耗特效会持续到下一次采样；上游限流时可能暂停轮询。",
            "Burn effects run until the next sample; rate limiting can pause polling.",
        ))
        .font(font(11.5))
        .color(p.secondary),
    );
    let mut rotation = model.prefs.theme_rotation.clone();
    ui.horizontal_wrapped(|ui| {
        ui.label(text("动效偏好", "Motion"));
        egui::ComboBox::from_id_salt("appearance-motion").selected_text(match rotation.reduce_motion {
            None => text("跟随系统", "System"),
            Some(true) => text("减少动效", "Reduced"),
            Some(false) => text("完整动效", "Full"),
        }).show_ui(ui, |ui| {
            ui.selectable_value(&mut rotation.reduce_motion, None, text("跟随系统", "System"));
            ui.selectable_value(&mut rotation.reduce_motion, Some(true), text("减少动效", "Reduced motion"));
            ui.selectable_value(&mut rotation.reduce_motion, Some(false), text("完整动效", "Full motion"));
        });
    });
    if rotation != model.prefs.theme_rotation { actions.push(Action::SetThemeRotation(rotation)); }
    ui.horizontal_wrapped(|ui| {
        ui.label(text("语言", "Language"));
        let mut language = model.prefs.language;
        egui::ComboBox::from_id_salt("appearance-language")
            .selected_text(if language == Language::English { "English" } else { "简体中文" })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut language, Language::Chinese, "简体中文");
                ui.selectable_value(&mut language, Language::English, "English");
            });
        if language != model.prefs.language { actions.push(Action::SetLanguage(language)); }
    });
    let mut demo = model.is_demo();
    if ui.checkbox(&mut demo, text("演示模式", "Demo mode")).changed() {
        actions.push(Action::SetDemo(demo));
    }
}
