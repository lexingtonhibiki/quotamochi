use std::collections::HashMap;
use std::time::{Duration, Instant};

use chrono::Utc;
use egui::{
    pos2, vec2, Align, Align2, CursorIcon, Frame, Id, Layout, Margin, Modal, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder,
};
use quota_core::config::WidgetInputMode;
use quota_core::display::{
    resolve_display_items, DisplayMetric, DisplayScope, ResolvedDisplayItem, WindowKey,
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
    burn,
    chrome::{at, hit, icon_control, label_button, px, rule, text, Icon},
    display_drag, display_picker,
    format,
    ledger::{row_label, status_label, value, CellForm, RowStyle},
    meter,
    ring,
    tokens::{font, number, semibold, Palette},
    Action,
};

const TITLE: f32 = 18.0;
/// The strip that says how many rows the widget cannot show at rest.
const CUE_H: f32 = 13.0;
const TOOLBAR_CONTROLS: f32 = 125.0;
/// A widget narrower than this is the floating ball, and the whole of it drags.
const BALL_WIDTH: f32 = 120.0;

/// The row height of a form (design §6.1, §6.2): fixed, never negotiated.
fn row_height_of(form: CellForm) -> f32 {
    match form {
        CellForm::Narrow => 22.0,
        CellForm::Expanded => 46.0,
    }
}

/// The header height of a form.
fn header_height_of(form: CellForm) -> f32 {
    match form {
        CellForm::Narrow => 18.0,
        CellForm::Expanded => 28.0,
    }
}

/// The form a window of this width takes.
///
/// The design fixes the two forms at 252 and 330 logical points, but the window
/// geometry lives in `appearance.rs`, outside this directory, so the form is read
/// from the width the window actually has: the expanded form needs a cell wide
/// enough for a value and a reset on one line.
fn form_of(width: f32, columns: usize) -> CellForm {
    let columns = columns.max(1) as f32;
    let cell = (width - 24.0 - 72.0 - (columns - 1.0) * 8.0) / columns;
    if cell >= 104.0 {
        CellForm::Expanded
    } else {
        CellForm::Narrow
    }
}

/// The form implied by a row height, so a caller that only passes heights still
/// draws the same grid.
fn form_of_row(row_height: f32) -> CellForm {
    if row_height >= 36.0 {
        CellForm::Expanded
    } else {
        CellForm::Narrow
    }
}

/// The narrow form's floor: below this a row cannot hold a reading and a bar.
const NARROW_FLOOR: f32 = 18.0;

/// The row height and the continuation strip for `rows` rows in `body`.
///
/// The form is the widest one whose rows all fit: an expanded cell that pushes
/// rows below the fold is worse than a narrow cell that shows every one of them,
/// because a row that cannot be seen cannot be read and cannot be dragged to.
/// A narrow row may shrink to [`NARROW_FLOOR`] before the window starts to
/// scroll; when it does, the strip is reserved below the viewport so the count
/// of unseen rows is readable without ever covering a reading.
fn row_layout(form: CellForm, body: f32, rows: usize) -> (f32, f32) {
    let row_h = row_height_of(form);
    if rows == 0 || rows as f32 * row_h <= body + 0.5 {
        return (row_h, 0.0);
    }
    let squeezed = (body / rows as f32).floor();
    if squeezed >= NARROW_FLOOR {
        return (squeezed, 0.0);
    }
    (NARROW_FLOOR, CUE_H)
}

/// The vertical geometry of a widget of this size: which form it takes, where
/// its rows start, how tall a row is, and how much of the body shows whole rows.
///
/// `draw` paints from this and from nothing else, so a check can ask for the same
/// numbers without rendering anything and the two can never drift apart.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WidgetGrid {
    pub form: CellForm,
    pub pad_x: f32,
    pub pad_bottom: f32,
    pub header_h: f32,
    /// Where the first row starts, measured from the top of the window.
    pub body_top: f32,
    pub row_h: f32,
    /// The height of the part of the body that shows whole rows.
    pub viewport_h: f32,
    pub cue_h: f32,
}

pub(crate) fn widget_grid(
    width: f32,
    height: f32,
    toolbar: bool,
    columns: usize,
    rows: usize,
) -> WidgetGrid {
    let pad_top = if toolbar {
        0.0
    } else if height >= 84.0 {
        4.0
    } else {
        2.0
    };
    let pad_bottom = if height >= 84.0 { 6.0 } else { 3.0 };
    let header_of = |form: CellForm| {
        if toolbar {
            TITLE
        } else {
            header_height_of(form)
        }
    };
    let body_of = |form: CellForm| height - pad_top - header_of(form) - pad_bottom;
    // The form is the widest one whose rows all fit the window it was given: an
    // expanded cell that pushes rows below the fold is worse than a narrow cell
    // that shows every one of them, because a row that cannot be seen cannot be
    // read and cannot be dragged to.
    let mut form = form_of(width, columns);
    if form == CellForm::Expanded
        && rows as f32 * row_height_of(CellForm::Expanded) > body_of(CellForm::Expanded) + 0.5
    {
        form = CellForm::Narrow;
    }
    let body = body_of(form);
    let (row_h, mut cue_h) = row_layout(form, body, rows);
    // The window never shows half a row: when there is a strip, the viewport is
    // cut at a whole row and the strip sits directly under the last whole row. A
    // row cut by the bottom edge would show a reading nobody can read.
    let mut viewport_h = body;
    if cue_h > 0.0 {
        let visible = ((body - cue_h) / row_h).floor();
        if visible >= 1.0 {
            viewport_h = visible * row_h;
        } else {
            // Too short for one whole row and the strip: the strip goes, and the
            // rows scroll inside what is left.
            cue_h = 0.0;
        }
    }
    WidgetGrid {
        form,
        pad_x: match form {
            CellForm::Narrow => 8.0,
            CellForm::Expanded => 12.0,
        },
        pad_bottom,
        header_h: header_of(form),
        body_top: pad_top + header_of(form),
        row_h,
        viewport_h,
        cue_h,
    }
}

pub(crate) fn drag_area(width: f32) -> Rect {
    if width <= BALL_WIDTH {
        // The floating ball is all handle: a ball that can only be dragged by a
        // strip of itself would be a ball nobody can move.
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(width, width));
    }
    Rect::from_min_max(pos2(0.0, 0.0), pos2(width - TOOLBAR_CONTROLS, TITLE))
}

/// The docked handle, drawn from the theme alone.
///
/// Its signature carries no model, so it cannot show account state. The six
/// dots of design §6.4 live in [`draw_docked_model`], which `app.rs` has to call
/// instead; until it does, the handle stays the plain affordance it has always
/// been.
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
            paint_handle(ui, rect, edge, &[], hover, handle.has_focus(), p);
            if handle.clicked() {
                actions.push(Action::Show(View::Widget));
            }
        });
}

/// The docked handle with its six dots (design §6.4).
///
/// Each dot is one account's tightest window: solid in the account's colour when
/// it is normal, a warning ring when it is low, solid critical when it is
/// critical, hollow with a slash when it is used up, and half transparent when
/// the sample is stale. The dots never move and never animate at rest.
#[allow(dead_code)]
pub(crate) fn draw_docked_model(
    ctx: &egui::Context,
    edge: Edge,
    model: &Model,
    actions: &mut Vec<Action>,
) {
    let p = Palette::new(&model.theme);
    let dots = handle_dots(model, &p);
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.surface))
        .show(ctx, |ui| {
            let rect = ui.max_rect();
            let handle = hit(ui, rect, "widget-edge-tab", crate::i18n::tr("展开悬浮窗"))
                .on_hover_cursor(CursorIcon::PointingHand);
            let hover = if handle.hovered() { 1.0_f32 } else { 0.0 };
            paint_handle(ui, rect, edge, &dots, hover, handle.has_focus(), p);
            if handle.clicked() {
                actions.push(Action::Show(View::Widget));
            }
        });
}

/// One dot of the handle.
#[derive(Clone, Copy)]
struct HandleDot {
    color: egui::Color32,
    low: bool,
    exhausted: bool,
    stale: bool,
}

/// Six dots, one per account, or fewer when there are fewer accounts.
fn handle_dots(model: &Model, p: &Palette) -> Vec<HandleDot> {
    let snapshots = model.visible_accounts();
    let mut dots: Vec<HandleDot> = snapshots
        .iter()
        .filter_map(|account| {
            let left = account
                .meters
                .iter()
                .filter_map(|meter| percentage(&meter.limit))
                .fold(f64::INFINITY, f64::min);
            if !left.is_finite() {
                return None;
            }
            let stale = account.status != quota_core::Status::Healthy;
            let exhausted = !stale && left <= 0.0;
            let critical = !stale && left <= f64::from(model.theme.low_threshold);
            let low = !stale && !critical && left <= f64::from(model.appearance.quota_colors.watch_at);
            Some(HandleDot {
                color: if critical || exhausted {
                    p.critical
                } else if low {
                    p.warning
                } else {
                    account_color(model, account).unwrap_or(p.bar)
                },
                low,
                exhausted,
                stale,
            })
        })
        .collect();
    dots.truncate(6);
    dots
}

fn paint_handle(
    ui: &Ui,
    rect: Rect,
    edge: Edge,
    dots: &[HandleDot],
    hover: f32,
    focused: bool,
    p: Palette,
) {
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, p.accent.gamma_multiply(0.08 + hover * 0.20));
    painter.rect_stroke(
        rect.shrink(0.5),
        6.0,
        Stroke::new(1.0_f32, if focused { p.ink } else { p.strong }),
        StrokeKind::Inside,
    );
    if dots.is_empty() {
        let direction = inward(edge);
        chevron(
            painter,
            rect.center() + direction * (hover * 2.5),
            direction,
            if hover > 0.0 { p.accent } else { p.ink },
        );
        return;
    }
    // Six dots, 4 across and 6 apart, vertically centred; scaled down only when
    // the handle the window gives us is shorter than the design's 72 points.
    let count = dots.len() as f32;
    let span = (rect.height() - 6.0).max(4.0);
    let pitch = (span / count).min(10.0);
    let diameter = (pitch - 2.0).clamp(2.0, 4.0);
    let total = pitch * (count - 1.0);
    let top = rect.center().y - total * 0.5;
    for (index, dot) in dots.iter().enumerate() {
        let center = pos2(rect.center().x, top + pitch * index as f32);
        let radius = diameter * 0.5;
        let color = if dot.stale {
            dot.color.gamma_multiply(0.5)
        } else {
            dot.color
        };
        if dot.exhausted {
            painter.circle_stroke(center, radius, Stroke::new(1.0_f32, color));
            painter.line_segment(
                [center + vec2(-radius, radius), center + vec2(radius, -radius)],
                Stroke::new(1.0_f32, color),
            );
        } else if dot.low {
            painter.circle_stroke(center, radius, Stroke::new(1.2_f32, color));
        } else {
            painter.circle_filled(center, radius, color);
        }
    }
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
    if model.appearance.widget.compact_ball {
        draw_ball(ui, model, actions);
        return;
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let p = Palette::new(&model.theme);
    let rect = ui.max_rect();
    let columns = model.widget_columns;
    let snapshots = model.visible_accounts();
    let catalog = model.display_catalog(&snapshots);
    let config = model.active_display_config();
    let rows: Vec<_> = resolve_display_items(&snapshots, &catalog, config)
        .into_iter()
        .filter(ResolvedDisplayItem::visible_in_widget)
        .collect();
    let toolbar_visible = model.widget_toolbar;
    let grid = widget_grid(
        rect.width(),
        rect.height(),
        toolbar_visible,
        columns.iter().count(),
        rows.len(),
    );
    let form = grid.form;
    let pad_x = grid.pad_x;
    let header_h = grid.header_h;
    let pad_top = grid.body_top - grid.header_h;
    let pad_bottom = grid.pad_bottom;
    let row_h = grid.row_h;
    let cue_h = grid.cue_h;
    let viewport_h = grid.viewport_h;

    let top_rect = if toolbar_visible {
        ui.allocate_exact_size(vec2(rect.width(), TITLE), Sense::hover()).0
    } else {
        if pad_top > 0.0 {
            ui.add_space(pad_top);
        }
        ui.allocate_exact_size(vec2(rect.width(), header_h), Sense::hover()).0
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
        // The name column of the header holds one thing only: the demo mark when
        // the data is demo, otherwise the freshness line in the expanded form.
        // Painting both would put two labels on the same point.
        if model.is_demo() {
            text(
                ui,
                at(header, 0.0, 0.0, name_width(body_width, form), header.height()),
                Align2::LEFT_CENTER,
                crate::i18n::tr("演示"),
                font(11.0),
                p.demo,
            );
        } else if form == CellForm::Expanded {
            status_line(
                ui,
                at(header, 0.0, 0.0, name_width(body_width, form), header.height()),
                model,
                p,
            );
        }
        corner_menu_button(ui, rect, p, model.click_through, actions);
    }

    let body = Rect::from_min_max(
        top_rect.left_bottom() + vec2(pad_x, 0.0),
        rect.right_bottom() - vec2(right_pad, pad_bottom),
    );
    let viewport = Rect::from_min_max(body.min, pos2(body.right(), body.min.y + viewport_h));
    let fits = (viewport_h / row_h).floor().max(1.0) as usize;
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
            Rect::from_min_max(
                pos2(body.left(), viewport.bottom()),
                pos2(body.right(), viewport.bottom() + cue_h),
            ),
            rows.len(),
            fits,
            p,
            model.click_through,
            actions,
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

/// The expanded header's own line: the brand dot, how fresh the sample is, and
/// the fastest gear currently burning (design §6.2).
fn status_line(ui: &Ui, rect: Rect, model: &Model, p: Palette) {
    if !rect.is_positive() {
        return;
    }
    let snapshots = model.visible_accounts();
    let newest = snapshots.iter().filter_map(|account| account.observed_at).max();
    ui.painter().circle_filled(
        pos2(rect.left() + 3.0, rect.center().y),
        3.0,
        if newest.is_some() { p.live } else { p.tertiary },
    );
    let interval = model.appearance.sample_interval_seconds;
    let label = match newest {
        Some(at) => {
            let ago = format::ago((Utc::now() - at).num_seconds());
            crate::i18n::format!("{interval}s · {ago} 前", "{interval}s · {ago} ago")
        }
        None => crate::i18n::text("尚未采样", "No sample yet").to_owned(),
    };
    let text_rect = Rect::from_min_max(
        pos2(rect.left() + 10.0, rect.top()),
        pos2(rect.right(), rect.bottom()),
    );
    text(ui, text_rect, Align2::LEFT_CENTER, label.clone(), font(11.0), p.secondary);

    // The gear word only appears when something is actually burning fast, so a
    // quiet widget says nothing.
    let fastest = model
        .visible_heat()
        .and_then(|heat| {
            snapshots
                .iter()
                .filter_map(|account| heat.get(&account.account.id))
                .flat_map(|windows| windows.iter())
                .filter_map(|slot| slot.as_ref().map(|heat| heat.level()))
                .max()
        })
        .filter(|level| *level >= burn::Level::Hot);
    if let Some(level) = fastest {
        let used = ui
            .painter()
            .layout_no_wrap(label, font(11.0), p.secondary)
            .size()
            .x;
        let tier_rect = Rect::from_min_max(
            pos2(text_rect.left() + used + 6.0, rect.top()),
            pos2(rect.right(), rect.bottom()),
        );
        if tier_rect.width() >= 20.0 {
            text(
                ui,
                tier_rect,
                Align2::LEFT_CENTER,
                level.name(),
                semibold(11.0),
                if level == burn::Level::Blaze { p.critical } else { p.warning },
            );
        }
    }
}

fn account_color(model: &Model, account: &quota_core::QuotaSnapshot) -> Option<egui::Color32> {
    model
        .appearance
        .account_colors
        .get(&account.account.id)
        .map(|&[r, g, b]| egui::Color32::from_rgb(r, g, b))
}

/// The floating ball: one segment per account around a reading that never moves
/// (design §6.3).
///
/// The ring answers "which account is closest to running out" without a list.
/// The centre carries the tightest reading and a short latin label; the reading
/// changes only when a candidate has been at least a fifth tighter for two
/// samples in a row, so a jittering sample cannot make it flicker.
fn draw_ball(ui: &mut Ui, model: &Model, actions: &mut Vec<Action>) {
    let p = Palette::new(&model.theme);
    let rect = ui.max_rect();
    let side = ring::side(rect);
    if side < 16.0 {
        return;
    }
    let center = rect.center();
    let hairline = meter::hairline(ui);
    let thickness = (side * 0.07).max(2.0);
    let outer = side * 0.5 - thickness * 0.5;
    let inner = outer - thickness * 0.5;

    let painter = ui.painter();
    painter.circle_filled(center, inner, p.surface);
    painter.circle_stroke(
        center,
        side * 0.5 - hairline * 0.5,
        Stroke::new(hairline, p.line),
    );

    let snapshots = model.visible_accounts();
    let tightest: Vec<(f64, &quota_core::QuotaSnapshot, &quota_core::Meter)> = snapshots
        .iter()
        .filter_map(|account| {
            account
                .meters
                .iter()
                .filter_map(|meter| percentage(&meter.limit).map(|left| (left, meter)))
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(left, meter)| (left, account, meter))
        })
        .collect();

    let mut segments: Vec<ring::Segment> = tightest
        .iter()
        .map(|(left, account, _)| ring::Segment {
            ratio: *left,
            fill: account_color(model, account).unwrap_or(p.bar),
            exhausted: *left <= 0.0,
            overflow: false,
        })
        .collect();
    if segments.len() > 6 {
        segments.truncate(5);
        segments.push(ring::Segment {
            ratio: 0.0,
            fill: p.tertiary,
            exhausted: false,
            overflow: true,
        });
    }
    ring::paint_segments(ui, center, outer, thickness, &segments, p.sunken, p.tertiary);

    // Which account the centre speaks for, with the focus card's hysteresis.
    let focus_id = Id::new("widget-ball-focus");
    let focus = ui.ctx().data_mut(|data| {
        let mut focus = data.get_temp::<BallFocus>(focus_id).unwrap_or_default();
        if let Some((left, account, _)) = tightest.first() {
            let id = account.account.id.clone();
            let observed = account.observed_at.map(|at| at.timestamp());
            if focus.id.is_empty() || focus.id == id {
                focus.id = id;
                focus.ratio = *left;
                focus.candidate.clear();
                focus.streak = 0;
            } else if *left < focus.ratio * 0.8 {
                if focus.candidate != id {
                    focus.candidate = id.clone();
                    focus.candidate_at = observed;
                    focus.streak = 1;
                } else if focus.candidate_at != observed {
                    focus.candidate_at = observed;
                    focus.streak = focus.streak.saturating_add(1);
                }
                if focus.streak >= 2 {
                    focus.id = id;
                    focus.ratio = *left;
                    focus.candidate.clear();
                    focus.streak = 0;
                }
            } else {
                focus.candidate.clear();
                focus.streak = 0;
            }
        }
        data.insert_temp(focus_id, focus.clone());
        focus
    });
    let shown = tightest
        .iter()
        .find(|(_, account, _)| account.account.id == focus.id)
        .or_else(|| tightest.first())
        .copied();

    if let Some((left, account, meter)) = shown {
        let value_rect =
            Rect::from_center_size(center - vec2(0.0, inner * 0.16), vec2(inner * 1.9, inner * 0.7));
        let label_rect =
            Rect::from_center_size(center + vec2(0.0, inner * 0.46), vec2(inner * 1.9, inner * 0.4));
        let color = if left <= 0.0 {
            p.critical
        } else if left <= f64::from(model.theme.low_threshold) {
            p.critical
        } else if left <= f64::from(model.appearance.quota_colors.watch_at) {
            p.warning
        } else {
            p.ink
        };
        text(
            ui,
            value_rect,
            Align2::CENTER_CENTER,
            format!("{}%", format::percent_text(left)),
            number((20.0 * side / 72.0).clamp(11.0, 22.0)),
            color,
        );
        let window = burn::window_for(&meter.id).unwrap_or(WindowKey::FiveHours);
        let name = crate::i18n::account_name(account);
        let short: String = name.chars().filter(|c| c.is_ascii()).take(4).collect();
        let label = if short.is_empty() {
            window.label().to_owned()
        } else {
            format!("{}\u{00B7}{short}", window.label())
        };
        text(
            ui,
            label_rect,
            Align2::CENTER_CENTER,
            label,
            semibold((10.0 * side / 72.0).clamp(8.0, 12.0)),
            p.secondary,
        );
    }

    // Click-through must never bind: a ball that passes clicks cannot answer them.
    let label = crate::i18n::text("展开悬浮窗", "Expand widget");
    let (hovered, clicked, dragged) = if model.click_through {
        (false, false, false)
    } else {
        let response = ui
            .interact(rect, ui.make_persistent_id("widget-ball"), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
        (response.hovered(), response.clicked(), response.drag_started())
    };
    if clicked {
        actions.push(Action::SetWidgetBall(false));
    }
    if dragged {
        actions.push(Action::Drag);
    }

    // The tooltip waits 400 ms, so passing over the ball does not pop a card.
    let hover_id = Id::new("widget-ball-hover");
    let since = ui.ctx().data_mut(|data| {
        let previous = data.get_temp::<Option<Instant>>(hover_id).unwrap_or(None);
        let next = if hovered {
            previous.or_else(|| Some(Instant::now()))
        } else {
            None
        };
        data.insert_temp(hover_id, next);
        next
    });
    if let Some(since) = since {
        let elapsed = since.elapsed();
        if elapsed < Duration::from_millis(400) {
            ui.ctx()
                .request_repaint_after(Duration::from_millis(400) - elapsed);
        } else if !tightest.is_empty() {
            egui::Area::new(Id::new("widget-ball-tip"))
                .order(egui::Order::Tooltip)
                .fixed_pos(rect.right_bottom() + vec2(6.0, 0.0))
                .show(ui.ctx(), |ui| {
                    Frame::new()
                        .fill(p.raised)
                        .stroke(Stroke::new(1.0_f32, p.line))
                        .corner_radius(6.0)
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for (left, account, meter) in &tightest {
                                let name = crate::i18n::account_name(account);
                                let reset = format::reset_text(meter, Utc::now())
                                    .unwrap_or_else(|| format::DASH.to_owned());
                                ui.label(
                                    RichText::new(format!(
                                        "{name} · {}% · {reset}",
                                        format::percent_text(*left)
                                    ))
                                    .font(font(11.0))
                                    .color(p.ink),
                                );
                            }
                        });
                });
        }
    }
}

/// Which account the ball's centre speaks for, and how long the challenger has
/// been better.
#[derive(Clone, Default)]
struct BallFocus {
    id: String,
    ratio: f64,
    candidate: String,
    candidate_at: Option<i64>,
    streak: u8,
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
            crate::i18n::text("收成悬浮球", "Switch to floating ball"),
            Icon::Ball,
            false,
            Action::SetWidgetBall(true),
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
        let x = start + index as f32 * 19.0 + if index == 5 { 8.0 } else { 0.0 };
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

fn name_width(width: f32, form: CellForm) -> f32 {
    let wanted: f32 = match form {
        CellForm::Narrow => 48.0,
        CellForm::Expanded => 72.0,
    };
    wanted.min((width * 0.32).max(24.0))
}

fn window_cell(
    rect: Rect,
    row_width: f32,
    columns: WidgetColumns,
    index: usize,
    form: CellForm,
) -> Rect {
    let count = columns.iter().count();
    let name = name_width(row_width, form);
    let gap = match form {
        CellForm::Narrow => 4.0,
        CellForm::Expanded => 8.0,
    };
    let column = ((row_width - name - gap - (count.saturating_sub(1)) as f32 * gap)
        / count.max(1) as f32)
        .max(0.0);
    at(
        rect,
        name + gap + index as f32 * (column + gap),
        0.0,
        column,
        rect.height(),
    )
}

/// The column captions, drawn on the same geometry as the rows below them.
///
/// The design fixes the captions at `5h / 1w / 1m` in both languages, so nothing
/// here depends on the locale.
pub(super) fn draw_headers(
    ui: &Ui,
    header: Rect,
    columns: WidgetColumns,
    row_width: f32,
    p: Palette,
) {
    let form = if header.height() >= 24.0 {
        CellForm::Expanded
    } else {
        CellForm::Narrow
    };
    for (index, (_, key)) in columns.iter().enumerate() {
        text(
            ui,
            window_cell(header, row_width, columns, index, form),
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

/// The strip below the rows: how many of them the window cannot show, and a way
/// to see them (design §6.1).
fn continuation_cue(
    ui: &Ui,
    rect: Rect,
    rows: usize,
    fits: usize,
    p: Palette,
    click_through: bool,
    actions: &mut Vec<Action>,
) {
    let hidden = rows.saturating_sub(fits);
    if hidden == 0 || !rect.is_positive() {
        return;
    }
    ui.painter().rect_filled(
        Rect::from_min_max(pos2(rect.left(), rect.top()), pos2(rect.right(), rect.top() + 1.0)),
        0.0,
        p.row,
    );
    let label = crate::i18n::format!("+{hidden}", "+{hidden}");
    let clicked = if click_through {
        false
    } else {
        hit(ui, rect, "widget-overflow", crate::i18n::tr("打开主窗口"))
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
    };
    text(
        ui,
        rect.shrink2(vec2(2.0, 0.0)),
        Align2::LEFT_CENTER,
        label,
        semibold(11.0),
        p.tertiary,
    );
    if clicked {
        actions.push(Action::Show(View::Dashboard));
    }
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
    ui.horizontal_wrapped(|ui| {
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
    // A narrow settings window must reflow the four modes into a button group
    // instead of squeezing a label until it breaks one character per line.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (option, label) in [
            (WidgetInputMode::AutoDodge, locale("自动闪避", "Auto-dodge")),
            (WidgetInputMode::HoverReveal, locale("悬停显形", "Hover to reveal")),
            (WidgetInputMode::PassThrough, locale("常驻穿透", "Click-through")),
            (WidgetInputMode::Interactive, locale("普通", "Normal")),
        ] {
            let selected = mode == option;
            let button = egui::Button::new(label)
                .selected(selected)
                .wrap_mode(egui::TextWrapMode::Extend);
            if ui.add(button).clicked() {
                mode = option;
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
    let form = form_of_row(row_height);
    let name_w = name_width(width, form);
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
                let cell = window_cell(row, width, columns, col_idx, form);
                style.edge_cell(ui, cell, account, window, item.windows[slot], form);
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
            if index > 0 && matches!(item.item.metric, DisplayMetric::Balance { .. }) {
                // A balance row is its own block: it carries no bar and no
                // percentage, so it gets a rule of its own above it.
                rule(
                    ui,
                    Rect::from_min_max(
                        pos2(row.left(), row.top()),
                        pos2(row.right(), row.top() + 1.0),
                    ),
                    p.row,
                );
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The fonts the app installs, wired the way the renderer wires them. An
    /// overlap measured on fallback glyphs would prove nothing about the real
    /// widget, so the check loads the same faces the user sees.
    fn fonts() -> egui::FontDefinitions {
        let loaded = quota_win::fonts::load().expect("the Windows fonts");
        let mut definitions = egui::FontDefinitions::empty();
        for (name, bytes, index) in [
            ("Segoe UI", loaded.segoe, 0),
            (
                "Microsoft YaHei UI / SimHei",
                Some(loaded.cjk),
                loaded.cjk_index,
            ),
            ("System Mono", loaded.consolas, 0),
            ("Segoe UI Semibold", loaded.segoe_semibold, 0),
            ("Microsoft YaHei UI Bold", loaded.cjk_bold, 1),
            ("Bahnschrift", loaded.bahnschrift, 0),
        ] {
            if let Some(bytes) = bytes {
                definitions.font_data.insert(
                    name.into(),
                    std::sync::Arc::new(egui::FontData {
                        index,
                        ..egui::FontData::from_static(bytes)
                    }),
                );
            }
        }
        let proportional = definitions
            .families
            .get_mut(&egui::FontFamily::Proportional)
            .expect("the proportional family");
        if loaded.segoe.is_some() {
            proportional.push("Segoe UI".into());
        }
        proportional.push("Microsoft YaHei UI / SimHei".into());
        let mut monospace = proportional.clone();
        let mut semibold = proportional.clone();
        let mut numbers = proportional.clone();
        if loaded.consolas.is_some() {
            monospace.insert(0, "System Mono".into());
        }
        if loaded.cjk_bold.is_some() {
            semibold.insert(0, "Microsoft YaHei UI Bold".into());
        }
        if loaded.segoe_semibold.is_some() {
            semibold.insert(0, "Segoe UI Semibold".into());
        }
        if loaded.bahnschrift.is_some() {
            numbers.insert(0, "Bahnschrift".into());
        }
        definitions
            .families
            .insert(egui::FontFamily::Monospace, monospace);
        definitions
            .families
            .insert(egui::FontFamily::Name("Semibold".into()), semibold);
        definitions
            .families
            .insert(egui::FontFamily::Name("Numbers".into()), numbers);
        definitions
    }

    /// Every glyph the widget painted, with the space it actually occupies.
    fn inks(output: &egui::FullOutput) -> Vec<(String, Rect, Rect)> {
        output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if !text.galley.text().trim().is_empty() => Some((
                    text.galley.text().to_owned(),
                    Rect::from_min_size(text.pos, text.galley.size()),
                    shape.clip_rect,
                )),
                _ => None,
            })
            .collect()
    }

    fn overlap(a: Rect, b: Rect) -> bool {
        let both = a.intersect(b);
        // A hairline of contact is not an overlap; a readable area is.
        both.width() > 0.5 && both.height() > 0.5
    }

    fn demo_model() -> Model {
        let mut model = Model::for_test();
        let mut accounts: Vec<quota_core::QuotaSnapshot> = serde_json::from_str(include_str!(
            "../../../../crates/quota-adapters/tests/fixtures/display/ledger-snapshots.v1.json"
        ))
        .unwrap();
        let now = Utc::now();
        for row in &mut accounts {
            if let Some(observed) = row.observed_at {
                let offset = now - observed;
                row.observed_at = Some(now);
                for meter in &mut row.meters {
                    if let quota_core::Reset::At { at } = &mut meter.reset {
                        *at += offset;
                    }
                }
            }
        }
        model.demo_display = Default::default();
        model
            .demo_display
            .reconcile(&model.display_catalog(&accounts));
        model.mock_batch.accounts = accounts;
        model
    }

    fn visible_rows(model: &Model) -> usize {
        let snapshots = model.visible_accounts();
        let catalog = model.display_catalog(&snapshots);
        let config = model.active_display_config();
        resolve_display_items(&snapshots, &catalog, config)
            .into_iter()
            .filter(ResolvedDisplayItem::visible_in_widget)
            .count()
    }

    /// The user's ruling on the HUD, measured rather than asserted in prose: at
    /// the three logical widths the design names, at 150%, no two labels share
    /// space, nothing leaves the window, and nothing is painted into the row
    /// above or below the one it belongs to.
    #[test]
    fn the_widget_paints_no_label_over_another_and_no_row_over_its_neighbour() {
        let mut model = demo_model();
        for (width, height) in [(252_u32, 158_u32), (330, 184), (428, 208)] {
            for toolbar in [false, true] {
                model.appearance.widget.width = width;
                model.appearance.widget.height = height;
                model.widget_toolbar = toolbar;
                model.widget_columns = model.next_widget_columns();
                let where_ = format!("{width}x{height} toolbar={toolbar}");

                let ctx = egui::Context::default();
                ctx.set_fonts(fonts());
                ctx.set_style(crate::ui::style(&model.theme));
                ctx.set_pixels_per_point(1.5);
                let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(width as f32, height as f32));
                let mut run = || {
                    let mut actions = Vec::new();
                    ctx.run(
                        egui::RawInput {
                            screen_rect: Some(screen),
                            ..Default::default()
                        },
                        |ctx| crate::ui::draw(ctx, View::Widget, &mut model, &mut actions),
                    )
                };
                // Three passes, so the layout has settled before it is measured.
                run();
                run();
                let output = run();

                let grid = widget_grid(
                    width as f32,
                    height as f32,
                    toolbar,
                    model.widget_columns.iter().count(),
                    visible_rows(&model),
                );
                let viewport_bottom = grid.body_top + grid.viewport_h;
                let whole_rows = (grid.viewport_h / grid.row_h).floor() as usize;

                let all = inks(&output);
                assert!(!all.is_empty(), "{where_}: the widget painted no text");
                for (index, (text, rect, clip)) in all.iter().enumerate() {
                    assert!(
                        screen.expand(0.5).contains_rect(*rect),
                        "{where_}: {text:?} leaves the window at {rect:?}"
                    );
                    // A row that is not on screen is not a row that overlaps.
                    if rect.top() >= viewport_bottom - 0.5 {
                        continue;
                    }
                    assert!(
                        clip.expand(2.0).contains_rect(*rect),
                        "{where_}: {text:?} is cut by its clip rect {clip:?} at {rect:?}"
                    );
                    let row = ((rect.center().y - grid.body_top) / grid.row_h).floor();
                    if rect.bottom() > grid.body_top {
                        assert!(
                            row >= 0.0
                                && row < whole_rows as f32
                                && rect.top() >= grid.body_top + row * grid.row_h - 2.0
                                && rect.bottom()
                                    <= grid.body_top + (row + 1.0) * grid.row_h + 2.0,
                            "{where_}: {text:?} at {rect:?} is outside its row (row {row} of {whole_rows}, row height {})",
                            grid.row_h
                        );
                    }
                    for (other, other_rect, _) in all.iter().skip(index + 1) {
                        if other_rect.top() >= viewport_bottom - 0.5 {
                            continue;
                        }
                        assert!(
                            !overlap(*rect, *other_rect),
                            "{where_}: {text:?} and {other:?} overlap ({rect:?} vs {other_rect:?})"
                        );
                    }
                }
            }
        }
    }

    /// The window shows whole rows or none: a row cut by the bottom edge is a
    /// reading nobody can read.
    #[test]
    fn a_row_is_whole_or_absent_at_every_size() {
        for height in [66.0_f32, 84.0, 158.0, 184.0, 208.0, 420.0] {
            for width in [252.0_f32, 330.0, 428.0] {
                for rows in 0..9_usize {
                    for toolbar in [false, true] {
                        let grid = widget_grid(width, height, toolbar, 2, rows);
                        let body = height - grid.body_top - grid.pad_bottom;
                        assert!(
                            grid.viewport_h <= body + 0.01,
                            "{width}x{height} rows={rows}: viewport {} exceeds the body {body}",
                            grid.viewport_h
                        );
                        if grid.cue_h > 0.0 {
                            let whole = (grid.viewport_h / grid.row_h).floor();
                            assert!(
                                (grid.viewport_h - whole * grid.row_h).abs() < 0.01,
                                "{width}x{height} rows={rows}: viewport {} is not a whole number of {} rows",
                                grid.viewport_h,
                                grid.row_h
                            );
                            assert!(
                                grid.viewport_h + grid.cue_h <= body + 0.01,
                                "{width}x{height} rows={rows}: the strip falls outside the body"
                            );
                        }
                    }
                }
            }
        }
    }

    /// One rate-limited account, with or without an observation on record: 5h at
    /// 0% and 1w at 32%, the row the recovered 252px build drew as two dashes.
    fn rate_limited_model(observed: bool) -> Model {
        let mut model = Model::for_test();
        let mut accounts: Vec<quota_core::QuotaSnapshot> = serde_json::from_str(include_str!(
            "../../../../crates/quota-adapters/tests/fixtures/display/ledger-snapshots.v1.json"
        ))
        .unwrap();
        let now = Utc::now();
        for row in &mut accounts {
            if let Some(at) = row.observed_at {
                let offset = now - at;
                row.observed_at = Some(now);
                for meter in &mut row.meters {
                    if let quota_core::Reset::At { at } = &mut meter.reset {
                        *at += offset;
                    }
                }
            }
        }
        let mut account = accounts
            .into_iter()
            .find(|row| row.account.id == "opencode-go-app")
            .expect("the account with a 5h and a 1w window");
        account.status = quota_core::Status::RateLimited;
        account.observed_at = observed.then_some(now);
        for meter in &mut account.meters {
            match meter.id.as_str() {
                "5h" => meter.limit = quota_core::Limit::Ratio { remaining_percent: 0.0 },
                "1w" => meter.limit = quota_core::Limit::Ratio { remaining_percent: 32.0 },
                _ => {}
            }
        }
        let accounts = vec![account];
        model.demo_display = Default::default();
        model.demo_display.reconcile(&model.display_catalog(&accounts));
        model.mock_batch.accounts = accounts;
        model
    }

    /// A throttled account with an observation on record keeps that observation
    /// on screen; one with nothing on record keeps the placeholder. The original
    /// failure drew both as dashes, so the two readings were indistinguishable
    /// from a window the account does not have.
    #[test]
    fn a_rate_limited_account_keeps_the_last_observation_it_has_evidence_for() {
        for observed in [true, false] {
            let mut model = rate_limited_model(observed);
            model.appearance.widget.width = 252;
            model.appearance.widget.height = 158;
            model.widget_toolbar = false;
            model.widget_columns = model.next_widget_columns();
            let ctx = egui::Context::default();
            ctx.set_fonts(fonts());
            ctx.set_style(crate::ui::style(&model.theme));
            ctx.set_pixels_per_point(1.5);
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(252.0, 158.0));
            let mut run = || {
                let mut actions = Vec::new();
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| crate::ui::draw(ctx, View::Widget, &mut model, &mut actions),
                )
            };
            run();
            run();
            let output = run();
            let texts: Vec<String> = inks(&output)
                .into_iter()
                .map(|(text, _, _)| text)
                .collect();
            if observed {
                assert!(texts.iter().any(|text| text == "0%"), "{texts:?}");
                assert!(texts.iter().any(|text| text == "32%"), "{texts:?}");
                assert!(!texts.iter().any(|text| text == format::DASH), "{texts:?}");
            } else {
                assert!(texts.iter().any(|text| text == format::DASH), "{texts:?}");
            }
        }
    }
}
