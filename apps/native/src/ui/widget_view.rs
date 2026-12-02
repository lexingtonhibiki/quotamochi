use chrono::Utc;
use egui::{
    pos2, vec2, Align, Align2, CursorIcon, Layout, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder,
};
use quota_core::display::{
    resolve_display_items, DisplayMetric, DisplayScope, ResolvedDisplayItem, WindowKey,
};
use quota_win::{ipc::View, snap::Edge};
use winit::window::ResizeDirection;

use crate::{appearance::WidgetOptions, model::Model, renderer::DockFrame};

use super::{
    chrome::{at, brand, hit, icon_control, label_button, pill, rule, text, Icon},
    dashboard_view::scroll_to_account,
    display_drag, display_picker,
    ledger::{item_severity, status_label, RowStyle},
    tokens::{font, semibold, Palette},
    Action,
};

const TITLE: f32 = 26.0;
const ROW: f32 = 23.0;
const TOOLBAR_CONTROLS: f32 = 156.0;

pub(crate) fn drag_area(width: f32) -> Rect {
    Rect::from_min_max(
        pos2(0.0, 0.0),
        pos2(width - TOOLBAR_CONTROLS - 40.0, TITLE - 1.0),
    )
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
            let handle = hit(ui, rect, "widget-edge-tab", "展开悬浮窗")
                .on_hover_cursor(CursorIcon::PointingHand);
            let hover = ctx.animate_bool_with_time(handle.id, handle.hovered(), 0.14);
            let painter = ui.painter();
            painter.rect_filled(rect, 6.0, p.accent.gamma_multiply(0.08 + hover * 0.20));
            painter.rect_stroke(
                rect.shrink(0.5),
                6.0,
                Stroke::new(1.0_f32, if handle.has_focus() { p.ink } else { p.strong }),
                egui::StrokeKind::Inside,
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
                let full = vec2(
                    model.appearance.widget.width as f32,
                    model.appearance.widget.height as f32,
                );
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
    ui.spacing_mut().scroll.bar_width = 4.0;
    let p = Palette::new(&model.theme);
    let width = ui.available_width();
    let rect = ui.max_rect();
    let height = rect.height();
    let settings_id = egui::Id::new("widget-settings");
    let mut editing = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(settings_id))
        .unwrap_or(false);
    let titlebar = ui.allocate_exact_size(vec2(width, TITLE), Sense::hover()).0;
    if toolbar(ui, titlebar, model, p, editing, actions) {
        editing = !editing;
        ui.ctx()
            .data_mut(|data| data.insert_temp(settings_id, editing));
    }

    ScrollArea::vertical()
        .id_salt(("widget-body", editing))
        .max_height((height - TITLE - 5.0).max(0.0))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let body =
                Rect::from_min_max(titlebar.left_bottom(), rect.right_bottom() - vec2(0.0, 5.0));
            ui.set_clip_rect(ui.clip_rect().intersect(body));
            if editing && !model.click_through {
                ui.add_space(6.0);
                let mut layout = model.appearance.clone();
                ui.indent("widget-settings-inset", |ui| {
                    settings(ui, model, &mut layout.widget, actions)
                });
                if layout != model.appearance {
                    actions.push(Action::UpdateAppearance(layout));
                }
                return;
            }
            let widget = &model.appearance.widget;
            let snapshots = model.visible_accounts();
            let catalog = model.display_catalog(&snapshots);
            let config = model.active_display_config();
            let rows: Vec<_> = resolve_display_items(&snapshots, &catalog, config)
                .into_iter()
                .filter(ResolvedDisplayItem::visible_in_widget)
                .collect();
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
            };
            draw_ledger(
                ui,
                &rows,
                &style,
                (!model.click_through).then_some(config.revision),
                actions,
            );
            if let Some(notice) = &model.display_notice {
                ui.label(egui::RichText::new(notice).color(p.warning));
            }
            if let Some(notice) = model
                .layout_notice
                .as_ref()
                .filter(|notice| notice.kind == crate::model::NoticeKind::Error)
            {
                ui.label(egui::RichText::new(&notice.text).color(p.warning));
            }
            if rows.is_empty() {
                let row = ui
                    .allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover())
                    .0;
                if model.configured_configs.is_empty() {
                    if label_button(ui, row, "widget-connect", "打开账号与连接", p, false).clicked()
                    {
                        actions.push(Action::Show(View::Accounts));
                    }
                } else if label_button(ui, row, "widget-choose", "选择要显示的额度", p, false)
                    .clicked()
                {
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(settings_id, true));
                }
            }
        });

    if !model.click_through {
        let grip = at(rect, width - 15.0, height - 15.0, 15.0, 15.0);
        let response = ui
            .interact(grip, ui.id().with("widget-size"), Sense::drag())
            .on_hover_cursor(CursorIcon::ResizeNwSe);
        let color = if response.hovered() {
            p.ink
        } else {
            p.tertiary
        };
        for line in [5.0, 9.0] {
            let x = grip.right() - 3.0;
            let y = grip.bottom() - 3.0;
            ui.painter().line_segment(
                [pos2(x - line, y), pos2(x, y - line)],
                Stroke::new(1.0_f32, color),
            );
        }
        if response.drag_started() {
            actions.push(Action::Resize(ResizeDirection::SouthEast));
        }
    }
}

fn toolbar(
    ui: &Ui,
    rect: Rect,
    model: &Model,
    p: Palette,
    editing: bool,
    actions: &mut Vec<Action>,
) -> bool {
    ui.painter().rect_filled(rect, 0.0, p.surface);
    rule(ui, rect, p.line);
    brand(ui, at(rect, 9.0, 7.0, 14.0, 14.0), p);
    text(
        ui,
        at(rect, 28.0, 0.0, 72.0, TITLE),
        Align2::LEFT_CENTER,
        "QuotaMochi",
        semibold(12.0),
        p.ink,
    );
    if model.is_demo() || model.profile_isolated {
        let label = if model.is_demo() { "演示" } else { "独立" };
        pill(
            ui,
            at(rect, 100.0, 5.0, 38.0, 18.0),
            label,
            p.demo,
            p.demo_tint,
        );
    }
    if model.click_through {
        text(
            ui,
            rect.shrink2(vec2(9.0, 0.0)),
            Align2::RIGHT_CENTER,
            "穿透中 · 从托盘解除",
            font(11.0),
            p.accent,
        );
        return false;
    }

    let controls = [
        ("切换置顶", Icon::Pin, model.pinned, Action::TogglePin),
        ("刷新用量", Icon::Refresh, false, Action::RefreshAll),
        (
            "开启点击穿透",
            Icon::PassThrough,
            false,
            Action::ToggleClickThrough,
        ),
        ("打开总览", Icon::Open, false, Action::Show(View::Dashboard)),
        ("关闭悬浮窗", Icon::Close, false, Action::Close),
    ];
    let start = rect.width() - TOOLBAR_CONTROLS;
    let month = at(rect, start - 39.0, 2.0, 37.0, 22.0);
    if label_button(
        ui,
        month,
        "widget-month",
        if model.appearance.show_monthly {
            "1m −"
        } else {
            "1m +"
        },
        p,
        model.appearance.show_monthly,
    )
    .clicked()
    {
        actions.push(Action::ToggleMonthly);
    }
    let settings = icon_control(
        ui,
        at(rect, start, 1.0, 24.0, 24.0),
        "widget-choose-accounts",
        "悬浮窗设置",
        Icon::More,
        p,
        editing,
    )
    .clicked();
    for (index, (label, icon, active, action)) in controls.into_iter().enumerate() {
        let cell = at(rect, start + (index + 1) as f32 * 25.0, 1.0, 24.0, 24.0);
        if icon_control(ui, cell, ("widget-toolbar", index), label, icon, p, active).clicked() {
            actions.push(action);
        }
    }
    settings
}

pub(super) fn settings(
    ui: &mut Ui,
    model: &Model,
    widget: &mut WidgetOptions,
    actions: &mut Vec<Action>,
) {
    let mut transparency = 100 - widget.opacity;
    ui.horizontal_wrapped(|ui| {
        ui.label("透明度");
        if ui
            .add(egui::Slider::new(&mut transparency, 0..=65).suffix("%"))
            .changed()
        {
            widget.opacity = 100 - transparency;
        }
        ui.checkbox(&mut widget.show_reset, "重置时间");
        let mut auto_hide = !model.prefs.keep_expanded_at_edge;
        if ui
            .add_enabled(
                model.prefs.snap_enabled,
                egui::Checkbox::new(&mut auto_hide, "贴边收起"),
            )
            .changed()
        {
            actions.push(Action::SetEdgeAutoHide(auto_hide));
        }
    });
    let snapshots = model.visible_accounts();
    let catalog = model.display_catalog(&snapshots);
    let config = model.active_display_config();
    let rows = resolve_display_items(&snapshots, &catalog, config);
    ui.add_space(8.0);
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

pub(super) fn draw_ledger(
    ui: &mut Ui,
    items: &[ResolvedDisplayItem<'_>],
    style: &RowStyle<'_>,
    revision: Option<u64>,
    actions: &mut Vec<Action>,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let p = style.p;
    let width = ui.available_width();
    let name_w = (width * 0.241).clamp(78.0, 148.0);
    let windows = style.appearance.window_count();
    let col_w = ((width - name_w - 11.0 - (windows - 1) as f32 * 6.0) / windows as f32).max(0.0);
    let cell = |row, index| {
        at(
            row,
            name_w + index as f32 * (col_w + 6.0),
            0.0,
            col_w,
            row.height(),
        )
    };
    if !items.is_empty() {
        let head = ui.allocate_exact_size(vec2(width, 15.0), Sense::hover()).0;
        ui.painter().rect_filled(head, 0.0, p.surface);
        text(
            ui,
            at(head, 20.0, 0.0, name_w - 21.0, head.height()),
            Align2::CENTER_CENTER,
            "账号 / 组",
            font(10.0),
            p.secondary,
        );
        for (index, key) in WindowKey::ALL.into_iter().take(windows).enumerate() {
            text(
                ui,
                cell(head, index),
                Align2::CENTER_CENTER,
                key.label(),
                font(10.0),
                p.secondary,
            );
        }
        rule(ui, head, p.line);
    }
    let mut rows: Vec<_> = items.iter().collect();
    let rects: Vec<_> = (0..rows.len())
        .map(|_| ui.allocate_exact_size(vec2(width, ROW), Sense::hover()).0)
        .collect();
    let dragging = revision
        .and_then(|_| display_drag::preview(ui, "widget-order", &mut rows, &rects, actions));
    for (item, row) in rows.into_iter().zip(rects) {
        let account = item.snapshot;
        let label = item.label(width < 380.0);
        let response = revision.map(|_| {
            hit(
                ui,
                at(row, 20.0, 0.0, width - 20.0, ROW),
                ("widget-ledger-row", &item.item.id),
                label,
            )
        });
        let severity = item_severity(item, style.theme.low_threshold);
        if dragging.as_ref() == Some(&item.item.id) {
            ui.painter().rect_filled(row, 0.0, p.accent_tint);
        } else if response.as_ref().is_some_and(|r| r.hovered()) {
            ui.painter().rect_filled(row, 0.0, p.hover);
        }
        if let Some(mark) = style.row_marker(account, severity) {
            ui.painter()
                .rect_filled(at(row, 0.0, 3.0, 2.0, ROW - 6.0), 0.0, mark);
        }
        let name = at(row, 20.0, 0.0, name_w - 21.0, ROW);
        let mut label_job =
            egui::text::LayoutJob::simple_singleline(label.to_owned(), semibold(12.0), p.ink);
        label_job.wrap.max_width = name.width();
        label_job.wrap.max_rows = 1;
        label_job.wrap.break_anywhere = true;
        let label = ui.painter().layout_job(label_job);
        let pos = name.center() - label.size() * 0.5;
        ui.painter().with_clip_rect(name).galley(pos, label, p.ink);
        if item.meters().next().is_none() && account.status != quota_core::Status::Healthy {
            text(
                ui,
                at(row, name_w, 0.0, width - name_w - 14.0, ROW),
                Align2::LEFT_CENTER,
                status_label(account),
                font(11.0),
                p.secondary,
            );
        } else if matches!(item.item.metric, DisplayMetric::Group { .. }) {
            for (index, meter) in item.windows.into_iter().take(windows).enumerate() {
                style.cell(ui, cell(row, index), account, meter);
            }
        } else if let Some(meter) = item.scalar {
            let kind = if matches!(item.item.metric, DisplayMetric::Balance { .. }) {
                "余额"
            } else {
                meter.label.as_str()
            };
            text(
                ui,
                at(row, name_w, 0.0, 55.0, ROW),
                Align2::LEFT_CENTER,
                kind,
                font(10.5),
                p.secondary,
            );
            style.cell(
                ui,
                at(row, name_w + 57.0, 0.0, width - name_w - 71.0, ROW),
                account,
                Some(meter),
            );
        } else {
            text(
                ui,
                at(row, name_w, 0.0, width - name_w - 14.0, ROW),
                Align2::LEFT_CENTER,
                "—",
                font(11.0),
                p.secondary,
            );
        }
        if response.is_some_and(|response| response.clicked()) {
            scroll_to_account(ui.ctx(), &account.account.id);
            actions.push(Action::ShowAccountDetail(account.account.id.clone()));
        }
        if let Some(revision) = revision {
            display_drag::handle(ui, row, "widget-order", &item.item.id, revision, p);
        }
        rule(ui, row, p.row);
    }
}
