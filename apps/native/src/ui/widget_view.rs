use std::collections::HashMap;
use std::time::{Duration, Instant};

use chrono::Utc;
use egui::{
    pos2, vec2, Align, Align2, CursorIcon, Frame, Id, Layout, Margin, Modal, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder,
};
use quota_core::config::WidgetInputMode;
use quota_core::display::{
    resolve_display_items, DisplayMetric, DisplayScope, ResolvedDisplayItem,
};
use quota_core::format::percentage;
use quota_win::{ipc::View, snap::Edge};
use winit::window::ResizeDirection;

use crate::{
    appearance::{WidgetColumns, WidgetOptions},
    model::Model,
    renderer::DockFrame,
};

use super::{
    chrome::{at, hit, icon_control, label_button, px, rule, text, Icon},
    display_drag, display_picker,
    ledger::{row_label, status_label, value, RowStyle},
    tokens::{font, number, semibold, Palette},
    Action,
};

const TITLE: f32 = 18.0;
/// The shortest row a ring still reads in, and the tallest a row may grow to
/// before the widget spends its height on fewer accounts instead.
const ROW_MIN: f32 = 20.0;
const ROW_MAX: f32 = 24.0;
/// The strip that says how many rows the widget cannot show at rest.
const CUE_H: f32 = 13.0;
const TOOLBAR_CONTROLS: f32 = 106.0;

/// The row height that fills `body` with whole rows, so a row is never cut in
/// half by the bottom edge of the window.
pub(super) fn row_height(body: f32) -> f32 {
    let rows = (body / ROW_MIN).floor().max(1.0);
    (body / rows).clamp(ROW_MIN, ROW_MAX)
}

/// The row height and the continuation strip for `rows` rows in `body`.
///
/// When everything fits the strip is absent and the rows own the whole body.
/// When it does not, the strip is reserved below the scroll viewport, so the
/// count of unseen rows is readable without ever covering a reading.
pub(super) fn row_layout(body: f32, rows: usize) -> (f32, f32) {
    let row_h = row_height(body);
    if rows as f32 * row_h <= body + 0.5 {
        return (row_h, 0.0);
    }
    let viewport = (body - CUE_H).max(ROW_MIN);
    let fits = (viewport / ROW_MIN).floor().max(1.0);
    ((viewport / fits).clamp(ROW_MIN, ROW_MAX), CUE_H)
}

pub(crate) fn drag_area(width: f32) -> Rect {
    Rect::from_min_max(pos2(0.0, 0.0), pos2(width - TOOLBAR_CONTROLS, TITLE))
}

pub(crate) fn draw_docked(
    ctx: &egui::Context,
    edge: Edge,
    theme: &quota_core::Theme,
    actions: &mut Vec<Action>,
) {
    let p = Palette::new(theme);
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.surface))
        .show(ctx, |ui| {
            let rect = ui.max_rect();
            let handle = hit(ui, rect, "widget-edge-tab", crate::i18n::tr("展开悬浮窗"))
                .on_hover_cursor(CursorIcon::PointingHand);
            let hover = if handle.hovered() { 1.0_f32 } else { 0.0 };
            let painter = ui.painter();
            painter.rect_filled(rect, 6.0, p.accent.gamma_multiply(0.08 + hover * 0.20));
            painter.rect_stroke(
                rect.shrink(0.5),
                6.0,
                Stroke::new(1.0_f32, if handle.has_focus() { p.ink } else { p.strong }),
                StrokeKind::Inside,
            );
            let direction = inward(edge);
            chevron(
                painter,
                rect.center() + direction * (hover * 2.5),
                direction,
                if hover > 0.0 { p.accent } else { p.ink },
            );
            if handle.clicked() {
                actions.push(Action::Show(View::Widget));
            }
        });
}

fn inward(edge: Edge) -> egui::Vec2 {
    match edge {
        Edge::Left => vec2(1.0, 0.0),
        Edge::Right => vec2(-1.0, 0.0),
        Edge::Top => vec2(0.0, 1.0),
        Edge::Bottom => vec2(0.0, -1.0),
    }
}

fn chevron(painter: &egui::Painter, center: egui::Pos2, inward: egui::Vec2, color: egui::Color32) {
    let across = vec2(-inward.y, inward.x);
    let tail = center - inward * 2.0;
    painter.add(egui::Shape::line(
        vec![
            tail + across * 4.0,
            center + inward * 2.0,
            tail - across * 4.0,
        ],
        Stroke::new(1.6_f32, color),
    ));
}

pub(crate) fn draw_widget_motion(ctx: &egui::Context, model: &Model, motion: DockFrame) {
    let p = Palette::new(&model.theme);
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.surface))
        .show(ctx, |ui| {
            let rect = ui.max_rect();
            let direction = inward(motion.edge);
            let across = vec2(-direction.y, direction.x);
            let side = direction.x != 0.0;
            let depth = if side { rect.width() } else { rect.height() };
            let span = if side { rect.height() } else { rect.width() };
            if motion.openness > 0.18 {
                let widget = model.widget_columns.sized(&model.appearance.widget);
                let full = vec2(widget.width as f32, widget.height as f32)
                    * (100.0 / f32::from(widget.scale));
                let extra = rect.size() - full;
                let shift = match motion.edge {
                    Edge::Left => vec2(extra.x, extra.y * 0.5),
                    Edge::Right => vec2(0.0, extra.y * 0.5),
                    Edge::Top => vec2(extra.x * 0.5, extra.y),
                    Edge::Bottom => vec2(extra.x * 0.5, 0.0),
                };
                let bounds = Rect::from_min_size(rect.min + shift, full);
                let mut ledger = ui.new_child(
                    UiBuilder::new()
                        .id_salt("traveling-ledger")
                        .max_rect(bounds)
                        .layout(Layout::top_down(Align::Min)),
                );
                ledger.set_clip_rect(rect);
                super::paint_background(&ledger, bounds, model);
                draw(&mut ledger, model, &mut Vec::new());
            }
            let painter = ui.painter().with_clip_rect(rect);
            let fade = (1.0 - motion.openness).powi(2);
            painter.rect_filled(rect, 5.0, p.surface.gamma_multiply(fade));
            if !model.reduce_motion() {
                let pulse = (std::f32::consts::PI * motion.progress).sin().max(0.0);
                let anchor = rect.center() - direction * (depth * 0.5);
                let sweep = depth * (0.22 + motion.openness * 0.48);
                let stripe = anchor + direction * sweep;
                painter.line_segment(
                    [stripe - across * span * 0.42, stripe + across * span * 0.42],
                    Stroke::new(
                        if side { 1.0 } else { 1.6_f32 },
                        p.accent.gamma_multiply(0.58 * pulse),
                    ),
                );
                for i in 0..if side { 15 } else { 22 } {
                    let lane = ((i * 47 + 11) % 97) as f32 / 96.0 - 0.5;
                    let step = ((i * 37 + 23) % 89) as f32 / 88.0;
                    let distance = sweep * (0.26 + step) + 2.0;
                    let spread = span * (0.44 + motion.openness * 0.44);
                    let head = anchor + direction * distance + across * (lane * spread);
                    let flight = if motion.opening {
                        direction
                    } else {
                        -direction
                    };
                    let tint = if i % 4 == 0 { p.on_accent } else { p.accent };
                    let alpha = pulse * (0.44 + step * 0.44);
                    painter.line_segment(
                        [
                            head - flight * (2.0 + step * if side { 6.0 } else { 9.0 }),
                            head,
                        ],
                        Stroke::new(0.8 + step, tint.gamma_multiply(alpha * 0.66)),
                    );
                    painter.circle_filled(head, 0.7 + step * 0.8, tint.gamma_multiply(alpha));
                }
            }
            if motion.openness < 0.30 {
                let alpha = 1.0 - motion.openness / 0.30;
                chevron(
                    &painter,
                    rect.center(),
                    direction,
                    p.ink.gamma_multiply(alpha),
                );
            }
        });
}

pub fn draw(ui: &mut Ui, model: &Model, actions: &mut Vec<Action>) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let p = Palette::new(&model.theme);
    let rect = ui.max_rect();
    let pad_x = if rect.width() >= 260.0 { 10.0 } else { 6.0 };
    let pad_top = if rect.height() >= 84.0 { 4.0 } else { 2.0 };
    let pad_bottom = if rect.height() >= 84.0 { 6.0 } else { 3.0 };
    let toolbar_visible = model.widget_toolbar;
    let columns = model.widget_columns;

    let top_rect = if toolbar_visible {
        ui.allocate_exact_size(vec2(rect.width(), TITLE), Sense::hover()).0
    } else {
        if pad_top > 0.0 {
            ui.add_space(pad_top);
        }
        ui.allocate_exact_size(vec2(rect.width(), TITLE), Sense::hover()).0
    };
    let right_pad = if toolbar_visible && columns.has_month {
        12.0_f32.max(pad_x)
    } else {
        pad_x
    };

    if toolbar_visible {
        toolbar(ui, top_rect, model, p, actions);
        window_legend(ui, top_rect, columns, p);
    } else {
        let body_width = rect.width() - pad_x - right_pad;
        let header = Rect::from_min_max(
            pos2(top_rect.left() + pad_x, top_rect.top()),
            pos2(top_rect.left() + pad_x + body_width, top_rect.bottom()),
        );
        draw_headers(ui, header, columns, body_width, p);
        if model.is_demo() {
            text(
                ui,
                at(top_rect, pad_x, 0.0, 44.0, TITLE),
                Align2::LEFT_CENTER,
                crate::i18n::tr("演示"),
                font(11.0),
                p.demo,
            );
        }
        corner_menu_button(ui, rect, p, model.click_through, actions);
    }

    let body = Rect::from_min_max(
        top_rect.left_bottom() + vec2(pad_x, 0.0),
        rect.right_bottom() - vec2(right_pad, pad_bottom),
    );
    let snapshots = model.visible_accounts();
    let catalog = model.display_catalog(&snapshots);
    let config = model.active_display_config();
    let rows: Vec<_> = resolve_display_items(&snapshots, &catalog, config)
        .into_iter()
        .filter(ResolvedDisplayItem::visible_in_widget)
        .collect();
    let (row_h, cue_h) = row_layout(body.height(), rows.len());
    let viewport = Rect::from_min_max(body.min, pos2(body.right(), body.bottom() - cue_h));
    ui.scope_builder(UiBuilder::new().max_rect(viewport), |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(viewport));
        ScrollArea::vertical()
            .id_salt("widget-ledger")
            .max_height(viewport.height())
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.set_width(viewport.width());
                let widget = &model.appearance.widget;
                let style = RowStyle {
                    p,
                    theme: &model.theme,
                    appearance: &model.appearance,
                    now: Utc::now(),
                    show_used: false,
                    compact: true,
                    show_reset: widget.show_reset,
                    recent: model.recent_snapshots(),
                    show_recent: model.appearance.recent_usage,
                    heat: model.visible_heat(),
                    reduce_motion: model.reduce_motion(),
                    balance_debits: model.visible_balance_debits(),
                    preview: if model.appearance.burn_effect {
                        model.effect_preview()
                    } else {
                        None
                    },
                };
                draw_ledger(
                    ui,
                    &rows,
                    &style,
                    columns,
                    row_h,
                    (!model.click_through).then_some(config.revision),
                    model.widget_refresh.as_ref(),
                    actions,
                );
                if let Some(notice) = model
                    .layout_notice
                    .as_ref()
                    .filter(|notice| notice.kind == crate::model::NoticeKind::Error)
                {
                    ui.label(egui::RichText::new(crate::i18n::tr(&notice.text)).color(p.warning));
                }
                if let Some(notice) = &model.display_notice {
                    ui.label(egui::RichText::new(crate::i18n::tr(notice)).color(p.warning));
                }
                if rows.is_empty() {
                    let row = ui
                        .allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover())
                        .0;
                    if !model.click_through {
                        let (label, view) = if model.configured_configs.is_empty() {
                            (crate::i18n::tr("连接账号"), View::Accounts)
                        } else {
                            (crate::i18n::tr("选择显示项"), View::WidgetSettings)
                        };
                        if label_button(ui, row, "widget-empty", label, p, false).clicked() {
                            actions.push(Action::Show(view));
                        }
                    } else {
                        text(
                            ui,
                            row,
                            Align2::CENTER_CENTER,
                            crate::i18n::tr("暂无额度"),
                            font(11.0),
                            p.secondary,
                        );
                    }
                }
            });
    });
    if cue_h > 0.0 {
        continuation_cue(
            ui,
            Rect::from_min_max(pos2(body.left(), body.bottom() - cue_h), body.right_bottom()),
            rows.len(),
            (viewport.height() / row_h).floor().max(1.0) as usize,
            p,
        );
    }

    if model.widget_awake {
        ui.painter().rect_stroke(
            rect.shrink(0.5),
            6.0,
            Stroke::new(px(ui), p.accent),
            StrokeKind::Inside,
        );
    } else if !model.reduce_motion() {
        let return_alpha = model.hud_return_at.and_then(|at| {
            let elapsed = at.elapsed().as_secs_f32();
            (elapsed < 0.24).then(|| 1.0 - elapsed / 0.24)
        });
        if let Some(alpha) = return_alpha {
            ui.painter().rect_stroke(
                rect.shrink(0.5),
                6.0,
                Stroke::new(px(ui), p.accent.gamma_multiply(alpha)),
                StrokeKind::Inside,
            );
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        } else {
            ui.painter().rect_stroke(
                rect.shrink(0.5),
                6.0,
                Stroke::new(px(ui), p.line),
                StrokeKind::Inside,
            );
        }
    } else {
        ui.painter().rect_stroke(
            rect.shrink(0.5),
            6.0,
            Stroke::new(px(ui), p.line),
            StrokeKind::Inside,
        );
    }

    if toolbar_visible {
        if columns.has_month {
            let rail = at(
                rect,
                rect.width() - 11.0,
                TITLE + 1.0,
                11.0,
                (rect.height() - TITLE - 13.0).max(1.0),
            );
            let label = if columns.month {
                crate::i18n::tr("收起月额度")
            } else {
                crate::i18n::tr("展开月额度")
            };
            let control =
                hit(ui, rail, "widget-month", label).on_hover_cursor(CursorIcon::PointingHand);
            if control.hovered() {
                ui.painter()
                    .rect_filled(rail.shrink(1.0), 4.0, p.accent_tint);
            }
            let direction = if columns.month { -1.0 } else { 1.0 };
            chevron(
                ui.painter(),
                rail.center(),
                vec2(direction * 0.8, 0.0),
                p.secondary,
            );
            if control.clicked() {
                actions.push(Action::ToggleMonthly);
            }
        }
        let grip = at(rect, rect.width() - 12.0, rect.height() - 12.0, 12.0, 12.0);
        let response = ui
            .interact(grip, ui.id().with("widget-size"), Sense::drag())
            .on_hover_cursor(CursorIcon::ResizeNwSe);
        let end = grip.right_bottom() - vec2(2.0, 2.0);
        for size in [4.0, 7.0] {
            ui.painter().line_segment(
                [end - vec2(size, 0.0), end - vec2(0.0, size)],
                Stroke::new(
                    1.0_f32,
                    if response.hovered() {
                        p.ink
                    } else {
                        p.tertiary
                    },
                ),
            );
        }
        if response.drag_started() {
            actions.push(Action::Resize(ResizeDirection::SouthEast));
        }
    }
}

fn corner_menu_button(
    ui: &Ui,
    rect: Rect,
    p: Palette,
    click_through: bool,
    actions: &mut Vec<Action>,
) {
    let button = at(rect, rect.width() - 24.0, 0.0, 24.0, 24.0);
    let label = crate::i18n::text("外观与设置", "Appearance & settings");
    let (hovered, clicked, focused) = if click_through {
        (false, false, false)
    } else {
        let response = ui
            .interact(button, ui.make_persistent_id("widget-more-corner"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
        (
            response.hovered() || response.is_pointer_button_down_on(),
            response.clicked(),
            response.has_focus(),
        )
    };
    let alpha = if hovered { 1.0 } else { 0.55 };
    if hovered {
        ui.painter()
            .rect_filled(button.shrink(2.0), 4.0, p.ink.gamma_multiply(0.06));
    }
    if focused {
        ui.painter().rect_stroke(
            button.shrink(2.0),
            4.0,
            Stroke::new(px(ui), p.ink),
            StrokeKind::Inside,
        );
    }
    let fg = p.ink.gamma_multiply(alpha);
    for dx in [-4.0, 0.0, 4.0] {
        ui.painter()
            .circle_filled(button.center() + vec2(dx, 0.0), 1.1, fg);
    }
    if clicked {
        actions.push(Action::ToggleWidgetAppearance);
    }
}

fn toolbar(ui: &Ui, rect: Rect, model: &Model, p: Palette, actions: &mut Vec<Action>) {
    ui.painter().rect_filled(rect, 0.0, p.surface);
    rule(ui, rect, p.line);
    let handle = at(rect, 4.0, 0.0, 16.0, TITLE);
    for dx in [-1.5, 1.5] {
        for dy in [-3.0, 0.0, 3.0] {
            ui.painter()
                .circle_filled(handle.center() + vec2(dx, dy), 0.8, p.secondary);
        }
    }
    let area = at(rect, 0.0, 0.0, rect.width() - TOOLBAR_CONTROLS, TITLE);
    if !model.click_through && ui.rect_contains_pointer(area) {
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
    }
    let refresh = (!model.reduce_motion())
        .then(|| {
            model.widget_refresh.as_ref().and_then(|(start, _, ready)| {
                let t = start.elapsed().as_secs_f32() / 0.42;
                (t < 1.0).then(|| {
                    if *ready {
                        t * std::f32::consts::TAU
                    } else {
                        (t * 25.0).sin() * 0.22 * (1.0 - t)
                    }
                })
            })
        })
        .flatten();
    if refresh.is_some() {
        ui.ctx().request_repaint_after(Duration::from_millis(24));
    }
    let mode = model.prefs.widget_input_mode;
    let pass_through_active =
        model.prefs.effective_widget_input_mode() != WidgetInputMode::Interactive;
    let mode_label = if pass_through_active {
        crate::i18n::text("恢复普通点击", "Restore normal clicks")
    } else {
        match mode {
            WidgetInputMode::AutoDodge => crate::i18n::text("应用自动闪避", "Apply auto-dodge"),
            WidgetInputMode::HoverReveal => crate::i18n::text("应用悬停显形", "Apply hover to reveal"),
            WidgetInputMode::PassThrough => crate::i18n::text("应用常驻穿透", "Apply click-through"),
            WidgetInputMode::Interactive => crate::i18n::text("当前为普通模式", "Normal mode selected"),
        }
    };
    let controls = [
        (
            crate::i18n::tr("刷新用量"),
            refresh.map_or(Icon::Refresh, Icon::RefreshSpin),
            false,
            Action::RefreshWidget(None),
        ),
        (
            mode_label,
            Icon::PassThrough,
            pass_through_active,
            Action::ApplyWidgetInput,
        ),
        (
            crate::i18n::tr("切换主题"),
            Icon::Theme,
            false,
            Action::CycleTheme,
        ),
        (
            crate::i18n::text("外观与设置", "Appearance & settings"),
            Icon::More,
            false,
            Action::ToggleWidgetAppearance,
        ),
        (
            crate::i18n::tr("隐藏到托盘"),
            Icon::Close,
            false,
            Action::Close,
        ),
    ];
    let start = rect.width() - TOOLBAR_CONTROLS;
    for (index, (label, icon, active, action)) in controls.into_iter().enumerate() {
        let x = start + index as f32 * 19.0 + if index == 4 { 8.0 } else { 0.0 };
        let cell = at(rect, x, 0.0, 18.0, TITLE);
        let response = icon_control(ui, cell, ("widget-toolbar", index), label, icon, p, active);
        let enabled = !model.click_through
            && (!matches!(action, Action::ApplyWidgetInput) || mode != WidgetInputMode::Interactive);
        if matches!(action, Action::ApplyWidgetInput) {
            response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::SelectableLabel,
                    enabled,
                    active,
                    label,
                )
            });
        }
        if enabled && response.clicked() {
            actions.push(action);
        }
    }
}

fn name_width(width: f32) -> f32 {
    (width * 0.16).clamp(44.0, 82.0)
}

fn window_cell(rect: Rect, row_width: f32, columns: WidgetColumns, index: usize) -> Rect {
    let count = columns.iter().count();
    let name = name_width(row_width);
    let name_gap = 6.0;
    let col_gap = if row_width >= 260.0 { 10.0 } else { 6.0 };
    let column = ((row_width - name - name_gap - (count.saturating_sub(1)) as f32 * col_gap)
        / count.max(1) as f32)
        .max(0.0);
    at(
        rect,
        name + name_gap + index as f32 * (column + col_gap),
        0.0,
        column,
        rect.height(),
    )
}

/// The column captions, drawn on the same geometry as the rows below them.
pub(super) fn draw_headers(
    ui: &Ui,
    header: Rect,
    columns: WidgetColumns,
    row_width: f32,
    p: Palette,
) {
    for (index, (_, key)) in columns.iter().enumerate() {
        text(
            ui,
            window_cell(header, row_width, columns, index),
            Align2::CENTER_CENTER,
            key.label(),
            semibold(11.0),
            p.secondary,
        );
    }
    rule(ui, header, p.line);
}

/// The same captions as a legend, for the toolbar row that has no room for a
/// header. A ring carries its window's tint, so the legend only has to name it.
fn window_legend(ui: &Ui, rect: Rect, columns: WidgetColumns, p: Palette) {
    let limit = rect.left() + rect.width() - TOOLBAR_CONTROLS - 6.0;
    let mut x = rect.left() + 24.0;
    for (_, key) in columns.iter() {
        let label = key.label();
        let width = ui
            .painter()
            .layout_no_wrap(label.to_owned(), semibold(11.0), p.secondary)
            .size()
            .x;
        if x + 8.0 + 3.0 + width > limit {
            break;
        }
        ui.painter().circle_filled(
            pos2(x + 4.0, rect.center().y),
            3.0,
            super::ring::window_tint(key, p),
        );
        text(
            ui,
            Rect::from_min_max(pos2(x + 10.0, rect.top()), pos2(x + 10.0 + width, rect.bottom())),
            Align2::LEFT_CENTER,
            label,
            semibold(11.0),
            p.secondary,
        );
        x += 10.0 + width + 8.0;
    }
}

/// The strip below the rows, naming how many of them the window cannot show.
fn continuation_cue(ui: &Ui, rect: Rect, rows: usize, fits: usize, p: Palette) {
    let hidden = rows.saturating_sub(fits);
    if hidden == 0 || !rect.is_positive() {
        return;
    }
    ui.painter().rect_filled(
        Rect::from_min_max(pos2(rect.left(), rect.top()), pos2(rect.right(), rect.top() + 1.0)),
        0.0,
        p.row,
    );
    let label = crate::i18n::format!("另有 {hidden} 项 · 滚动查看", "+{hidden} more · scroll");
    text(
        ui,
        rect.shrink2(vec2(2.0, 0.0)),
        Align2::LEFT_CENTER,
        label,
        font(10.5),
        p.tertiary,
    );
}

pub(super) fn draw_guide(ctx: &egui::Context, p: Palette, actions: &mut Vec<Action>) {
    use crate::i18n::text as locale;

    let frame = Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0_f32, p.line))
        .corner_radius(8.0)
        .inner_margin(Margin::same(18));
    let dialog = Modal::new(Id::new("widget-first-use")).frame(frame).show(ctx, |ui| {
        ui.set_width(360.0);
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.label(
            RichText::new(locale("首次使用悬浮窗", "First time using the floating widget"))
                .font(semibold(16.0))
                .color(p.ink),
        );
        ui.label(locale(
            "默认开启自动闪避。鼠标移入时，悬浮窗会淡出，点击传给下方应用。",
            "Auto-dodge is on by default. The widget dims under the pointer and passes clicks to the app below.",
        ));
        ui.add_space(2.0);
        Frame::new()
            .fill(p.raised)
            .corner_radius(6.0)
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(locale("临时操作悬浮窗", "Interact with the widget"))
                        .font(semibold(13.0))
                        .color(p.ink),
                );
                ui.label(locale(
                    "鼠标放在悬浮窗内，同时按下两个键。鼠标留在窗内期间都可操作。",
                    "With the pointer inside the widget, press both keys. It stays clickable until the pointer leaves.",
                ));
                ui.horizontal(|ui| {
                    for (index, key) in [
                        locale("左 Ctrl", "Left Ctrl"),
                        locale("左 Alt", "Left Alt"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if index == 1 {
                            ui.label("+");
                        }
                        Frame::new()
                            .fill(p.surface)
                            .stroke(Stroke::new(1.0_f32, p.line))
                            .corner_radius(4.0)
                            .inner_margin(Margin::symmetric(7, 3))
                            .show(ui, |ui| ui.label(RichText::new(key).font(semibold(12.0))));
                    }
                });
            });
        ui.label(
            RichText::new(locale(
                "也可从系统托盘恢复点击。快捷键可在外观与设置里关闭。",
                "You can also restore clicks from the system tray, or turn off the shortcut in Appearance & settings.",
            ))
            .font(font(12.0))
            .color(p.secondary),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button(locale("知道了", "Got it")).clicked() {
                return Some(false);
            }
            if ui.button(locale("不再显示", "Don't show again")).clicked() {
                return Some(true);
            }
            None
        })
        .inner
    });
    if let Some(never_again) = dialog.inner {
        actions.push(Action::FinishWidgetGuide { never_again });
    } else if dialog.should_close() {
        actions.push(Action::FinishWidgetGuide { never_again: false });
    }
}

pub(super) fn settings_behavior(
    ui: &mut Ui,
    model: &Model,
    widget: &mut WidgetOptions,
    actions: &mut Vec<Action>,
) {
    use crate::i18n::text as locale;

    let mut transparency = 100 - widget.opacity;
    ui.horizontal_wrapped(|ui| {
        ui.label(crate::i18n::tr("透明度"));
        if ui
            .add(egui::Slider::new(&mut transparency, 0..=65).suffix("%"))
            .changed()
        {
            widget.opacity = 100 - transparency;
        }
        ui.checkbox(&mut widget.show_reset, crate::i18n::tr("重置时间"));
        let mut auto_hide = !model.prefs.keep_expanded_at_edge;
        if ui
            .add_enabled(
                model.prefs.snap_enabled,
                egui::Checkbox::new(&mut auto_hide, crate::i18n::tr("贴边收起")),
            )
            .changed()
        {
            actions.push(Action::SetEdgeAutoHide(auto_hide));
        }
    });
    ui.horizontal(|ui| {
        ui.label(crate::i18n::tr("缩放"));
        for (label, scale) in [("90%", 90), ("100%", 100), ("115%", 115)] {
            ui.selectable_value(&mut widget.scale, scale, label);
        }
    });
    let old_mode = model.prefs.widget_input_mode;
    let old_wake = model.prefs.widget_key_wake;
    let mut mode = old_mode;
    let mut key_wake = old_wake;
    ui.label(RichText::new(locale("悬浮窗操作", "Widget interaction")).strong());
    let mut reapply = false;
    ui.horizontal_wrapped(|ui| {
        for (option, label) in [
            (WidgetInputMode::AutoDodge, locale("自动闪避", "Auto-dodge")),
            (WidgetInputMode::HoverReveal, locale("悬停显形", "Hover to reveal")),
            (WidgetInputMode::PassThrough, locale("常驻穿透", "Click-through")),
            (WidgetInputMode::Interactive, locale("普通", "Normal")),
        ] {
            if ui.selectable_value(&mut mode, option, label).clicked() {
                reapply = model.prefs.widget_input_suspended;
            }
        }
    });
    let description = match mode {
        WidgetInputMode::AutoDodge => locale(
            "鼠标移入时淡出，点击传给下方应用。",
            "Dims under the pointer and passes clicks to the app below.",
        ),
        WidgetInputMode::HoverReveal => locale(
            "鼠标移开时约 10% 不透明度，移入时完全显示。点击仍传给下方应用。",
            "About 10% opacity when the pointer is away, fully visible on hover. Clicks go to the app below.",
        ),
        WidgetInputMode::PassThrough => locale(
            "始终可见，点击传给下方应用。",
            "Stays visible and passes clicks to the app below.",
        ),
        WidgetInputMode::Interactive => locale(
            "直接点击操作悬浮窗。",
            "Click the widget to interact with it.",
        ),
    };
    let p = Palette::new(&model.theme);
    ui.label(RichText::new(description).font(font(12.0)).color(p.secondary));
    if model.prefs.widget_input_suspended {
        ui.label(RichText::new(locale(
            "当前暂时可操作。点击悬浮窗穿透图标或再次选中此模式即可恢复。",
            "Interaction is temporarily enabled. Use the widget control or select this mode again to restore it.",
        )).font(font(12.0)).color(p.secondary));
    }
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(
            &mut key_wake,
            crate::i18n::tr("允许左 Ctrl + 左 Alt 临时操作"),
        );
        if ui.link(locale("查看操作指引", "View widget guide")).clicked() {
            actions.push(Action::ShowWidgetGuide);
        }
    });
    if mode != WidgetInputMode::Interactive && !key_wake {
        ui.label(crate::i18n::tr("开启穿透后，从托盘解除。"));
    }
    if (mode, key_wake) != (old_mode, old_wake) || reapply {
        actions.push(Action::SetWidgetInput(mode, key_wake));
    }
}

pub(super) fn settings_display(ui: &mut Ui, model: &Model, actions: &mut Vec<Action>) {
    let snapshots = model.visible_accounts();
    let catalog = model.display_catalog(&snapshots);
    let config = model.active_display_config();
    let rows = resolve_display_items(&snapshots, &catalog, config);
    display_picker::draw(
        ui,
        &rows,
        DisplayScope::Widget,
        config.revision,
        &model.appearance,
        Palette::new(&model.theme),
        actions,
    );
}

fn critical_flash_alpha(
    ui: &Ui,
    rows: &[&ResolvedDisplayItem<'_>],
    style: &RowStyle<'_>,
) -> HashMap<String, f32> {
    type FlashMap = HashMap<String, (bool, Option<Instant>)>;
    let id = Id::new("hud-critical-flash");
    let mut flashes = HashMap::new();
    let mut needs_repaint = false;
    ui.ctx().data_mut(|data| {
        let mut map = data.get_temp::<FlashMap>(id).unwrap_or_default();
        for item in rows {
            let account = item.snapshot;
            let is_critical = account.status == quota_core::Status::Healthy
                && item.meters().any(|meter| {
                    percentage(&meter.limit)
                        .is_some_and(|r| r <= f64::from(style.theme.low_threshold))
                });
            let entry = map
                .entry(item.item.id.as_str().to_owned())
                .or_insert((is_critical, None));
            if style.reduce_motion {
                entry.0 = is_critical;
                entry.1 = None;
                continue;
            }
            if !entry.0 && is_critical {
                entry.1 = Some(Instant::now());
            } else if !is_critical {
                entry.1 = None;
            }
            entry.0 = is_critical;
            if let Some(start) = entry.1 {
                let elapsed = start.elapsed().as_secs_f32();
                if elapsed < 0.80 {
                    let phase = (elapsed % 0.40) / 0.40;
                    let tri = if phase < 0.5 {
                        phase * 2.0
                    } else {
                        (1.0 - phase) * 2.0
                    };
                    flashes.insert(item.item.id.as_str().to_owned(), tri * 0.14);
                    needs_repaint = true;
                } else {
                    entry.1 = None;
                }
            }
        }
        data.insert_temp(id, map);
    });
    if needs_repaint {
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }
    flashes
}

pub(super) fn draw_ledger(
    ui: &mut Ui,
    items: &[ResolvedDisplayItem<'_>],
    style: &RowStyle<'_>,
    columns: WidgetColumns,
    row_height: f32,
    revision: Option<u64>,
    refresh: Option<&(Instant, Option<String>, bool)>,
    actions: &mut Vec<Action>,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let p = style.p;
    let width = ui.available_width();
    let name_w = name_width(width);
    let mut rows: Vec<_> = items.iter().collect();
    let rects: Vec<_> = (0..rows.len())
        .map(|_| ui.allocate_exact_size(vec2(width, row_height), Sense::hover()).0)
        .collect();
    let dragging = revision
        .and_then(|_| display_drag::preview(ui, "widget-order", &mut rows, &rects, actions));
    let flashes = critical_flash_alpha(ui, &rows, style);
    let row_count = rows.len();

    for (index, (item, row)) in rows.into_iter().zip(rects).enumerate() {
        let account = item.snapshot;
        let label = crate::i18n::account_label(&account.account.id, row_label(item, width < 365.0));
        let is_critical = account.status == quota_core::Status::Healthy
            && item.meters().any(|meter| {
                percentage(&meter.limit).is_some_and(|r| r <= f64::from(style.theme.low_threshold))
            });

        if let Some(&alpha) = flashes.get(item.item.id.as_str()) {
            ui.painter()
                .rect_filled(row, 4.0, p.critical.gamma_multiply(alpha));
        }

        if let Some(revision) = revision {
            let response = ui
                .interact(
                    row,
                    ui.make_persistent_id(("widget-ledger-row", &item.item.id)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::Grab);
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
            display_drag::grab(ui, &response, "widget-order", &item.item.id, revision);
            if response.double_clicked() {
                actions.push(Action::RefreshWidget(Some(account.account.id.clone())));
            }
            if dragging.as_ref().is_some_and(|reorder| reorder.item == item.item.id)
                || response.hovered()
            {
                let color = if dragging.as_ref().is_some_and(|reorder| reorder.item == item.item.id) {
                    p.accent_tint
                } else {
                    p.ink.gamma_multiply(0.04)
                };
                ui.painter().rect_filled(row, 4.0, color);
            }
        }

        let account_color = style.account_color(account);
        let mut text_x = 4.0;
        if is_critical {
            ui.painter().rect_filled(
                at(row, 0.0, 4.0, 2.0, row_height - 8.0),
                1.0,
                p.critical,
            );
            text_x = 6.0;
            if let Some(color) = account_color {
                ui.painter()
                    .circle_filled(pos2(row.left() + 8.0, row.center().y), 2.0, color);
                text_x = 13.0;
            }
        } else if let Some(color) = account_color {
            ui.painter().rect_filled(
                at(row, 0.0, 4.0, 2.0, row_height - 8.0),
                1.0,
                color,
            );
            text_x = 6.0;
        }

        let name = at(row, text_x, 0.0, (name_w - text_x).max(8.0), row_height);
        let mut job =
            egui::text::LayoutJob::simple_singleline(label.to_owned(), semibold(12.0), p.ink);
        job.wrap.max_width = name.width();
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let job = ui.painter().layout_job(job);
        ui.painter()
            .with_clip_rect(name.intersect(ui.clip_rect()))
            .galley(
                pos2(name.left(), name.center().y - job.size().y * 0.5),
                job,
                p.ink,
            );

        if item.meters().next().is_none() && account.status != quota_core::Status::Healthy {
            text(
                ui,
                at(row, name_w + 6.0, 0.0, (width - name_w - 6.0).max(0.0), row_height),
                Align2::LEFT_CENTER,
                status_label(account),
                font(11.0),
                p.secondary,
            );
        } else if matches!(item.item.metric, DisplayMetric::Group { .. }) {
            for (col_idx, (slot, window)) in columns.iter().enumerate() {
                let cell = window_cell(row, width, columns, col_idx);
                style.hud_cell(ui, cell, account, window, item.windows[slot]);
                if !style.reduce_motion && item.windows[slot].is_some() {
                    if let Some((start, target, true)) = refresh {
                        let t = start.elapsed().as_secs_f32() / 0.42;
                        if t < 1.0 && target.as_ref().is_none_or(|id| id == &account.account.id) {
                            let x = cell.left() + t * cell.width();
                            let beam = Rect::from_center_size(
                                pos2(x, cell.center().y),
                                vec2(4.0, cell.height() - 6.0),
                            );
                            ui.painter()
                                .with_clip_rect(ui.clip_rect().intersect(cell.shrink(2.0)))
                                .rect_filled(beam, 2.0, p.accent.gamma_multiply(0.12 * (1.0 - t)));
                            ui.ctx().request_repaint_after(Duration::from_millis(24));
                        }
                    }
                }
            }
        } else if let Some(meter) = item.scalar {
            let scalar_area = at(row, name_w + 6.0, 0.0, (width - name_w - 6.0).max(0.0), row_height);
            if !style.monetary_balance(ui, scalar_area, account, meter) {
                let numerical = value(meter, style.theme, style.show_used);
                if scalar_area.width() >= 110.0 {
                    let tag = if matches!(item.item.metric, DisplayMetric::Balance { .. }) {
                        crate::i18n::tr("余额")
                    } else {
                        crate::i18n::tr("其他指标")
                    };
                    text(ui, scalar_area, Align2::LEFT_CENTER, tag, font(11.0), p.secondary);
                }
                let fg = if account.status != quota_core::Status::Healthy {
                    p.secondary
                } else {
                    p.ink
                };
                text(
                    ui,
                    scalar_area,
                    Align2::RIGHT_CENTER,
                    numerical,
                    number(12.5),
                    fg,
                );
            }
        } else {
            text(
                ui,
                at(row, name_w + 6.0, 0.0, (width - name_w - 6.0).max(0.0), row_height),
                Align2::LEFT_CENTER,
                "—",
                font(11.5),
                p.secondary,
            );
        }

        if index + 1 < row_count {
            rule(ui, row, p.row);
        }
    }
}
