use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui};

use super::tokens::{font, rgb, semibold, Palette};

pub fn at(rect: Rect, x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_min_size(rect.min + vec2(x, y), vec2(width.max(0.0), height.max(0.0)))
}

pub fn text(ui: &Ui, rect: Rect, align: Align2, value: impl ToString, font: FontId, fg: Color32) {
    let point = align.align_size_within_rect(vec2(0.0, 0.0), rect).min;
    ui.painter()
        .with_clip_rect(rect)
        .text(point, align, value, font, fg);
}

pub fn px(ui: &Ui) -> f32 {
    let scale = ui.ctx().pixels_per_point();
    scale.round().max(1.0) / scale
}

pub fn rule(ui: &Ui, rect: Rect, color: Color32) {
    let scale = ui.ctx().pixels_per_point();
    let y = (rect.bottom() * scale).round() / scale;
    ui.painter().rect_filled(
        Rect::from_min_max(pos2(rect.left(), y - px(ui)), pos2(rect.right(), y)),
        0.0,
        color,
    );
}

pub fn hit(ui: &Ui, rect: Rect, id: impl std::hash::Hash, label: &str) -> Response {
    let response = ui.interact(rect, ui.make_persistent_id(id), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    response
}

fn focus(ui: &Ui, p: Palette, response: &Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.shrink(1.0),
            4.0,
            Stroke::new(px(ui), p.ink),
            StrokeKind::Inside,
        );
    }
}

pub fn label_button(
    ui: &Ui,
    rect: Rect,
    id: impl std::hash::Hash,
    label: &str,
    p: Palette,
    primary: bool,
) -> Response {
    let response = hit(ui, rect, id, label);
    let fill = if primary {
        if response.is_pointer_button_down_on() {
            p.accent.gamma_multiply(0.80)
        } else {
            p.accent
        }
    } else if response.hovered() || response.is_pointer_button_down_on() {
        p.raised
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 4.0, fill);
    text(
        ui,
        rect,
        Align2::CENTER_CENTER,
        label,
        semibold(13.0),
        if primary { p.on_accent } else { p.secondary },
    );
    focus(ui, p, &response);
    response
}

pub fn icon_label_button(
    ui: &Ui,
    rect: Rect,
    id: impl std::hash::Hash,
    label: &str,
    icon: Icon,
    p: Palette,
    primary: bool,
) -> Response {
    let response = hit(ui, rect, id, label);
    let fill = if primary {
        if response.is_pointer_button_down_on() {
            p.accent.gamma_multiply(0.80)
        } else {
            p.accent
        }
    } else if response.hovered() || response.is_pointer_button_down_on() {
        p.raised
    } else {
        Color32::TRANSPARENT
    };
    let fg = if primary {
        p.on_accent
    } else if response.hovered() {
        p.ink
    } else {
        p.secondary
    };
    ui.painter().rect_filled(rect, 4.0, fill);
    let galley = ui
        .painter()
        .layout_no_wrap(label.into(), semibold(12.5), fg);
    let icon_w = 13.0;
    let gap = 5.0;
    let total_w = (icon_w + gap + galley.size().x).min((rect.width() - 10.0).max(1.0));
    let start_x = rect.center().x - total_w * 0.5;
    let icon_rect = Rect::from_center_size(pos2(start_x + icon_w * 0.5, rect.center().y), vec2(icon_w, icon_w));
    icon_at(ui, icon_rect, icon, fg);
    let text_rect = Rect::from_min_max(
        pos2(start_x + icon_w + gap, rect.top()),
        pos2(rect.right() - 4.0, rect.bottom()),
    );
    ui.painter().with_clip_rect(text_rect).galley(
        pos2(text_rect.left(), rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    focus(ui, p, &response);
    response
}

pub fn pill(ui: &Ui, rect: Rect, label: &str, fg: Color32, bg: Color32) {
    ui.painter().rect_filled(rect, 9.0, bg);
    text(ui, rect, Align2::CENTER_CENTER, label, font(11.5), fg);
}

pub fn tab(
    ui: &Ui,
    rect: Rect,
    id: impl std::hash::Hash,
    label: &str,
    p: Palette,
    selected: bool,
) -> Response {
    let response = hit(ui, rect, id, label);
    // The active tab owns a pill as well as the underline, so the current page
    // is obvious at a glance and not only from the accent line under it.
    let pill = rect.shrink2(vec2(0.0, (rect.height() - 28.0) * 0.5));
    if selected {
        ui.painter().rect_filled(pill, 5.0, p.raised);
    } else if response.hovered() {
        ui.painter().rect_filled(pill, 5.0, p.hover);
    }
    text(
        ui,
        rect,
        Align2::CENTER_CENTER,
        label,
        if selected { semibold(13.0) } else { font(13.0) },
        if selected || response.hovered() {
            p.ink
        } else {
            p.secondary
        },
    );
    if selected {
        let width = ui
            .painter()
            .layout_no_wrap(label.into(), semibold(13.0), p.ink)
            .size()
            .x;
        ui.painter().rect_filled(
            at(
                rect,
                (rect.width() - width) / 2.0,
                rect.height() - 2.0,
                width,
                2.0,
            ),
            0.0,
            p.accent,
        );
    }
    focus(ui, p, &response);
    response
}

pub fn brand(ui: &Ui, rect: Rect, p: Palette) {
    let height = [6.0, 10.0, 14.0];
    for (i, h) in height.into_iter().enumerate() {
        ui.painter().rect_filled(
            at(rect, i as f32 * 5.0, rect.height() - h, 3.0, h),
            0.0,
            p.bar,
        );
    }
}

#[derive(Clone, Copy)]
pub enum Icon {
    Refresh,
    RefreshSpin(f32),
    PassThrough,
    Close,
    Minimize,
    Maximize,
    More,
    Theme,
    ReturnWidget,
    Ball,
}

pub fn icon_button(
    ui: &Ui,
    rect: Rect,
    id: impl std::hash::Hash,
    label: &str,
    icon: Icon,
    p: Palette,
    active: bool,
) -> Response {
    icon_control(ui, rect, id, label, icon, p, active).on_hover_text(label)
}

pub fn icon_control(
    ui: &Ui,
    rect: Rect,
    id: impl std::hash::Hash,
    label: &str,
    icon: Icon,
    p: Palette,
    active: bool,
) -> Response {
    let response = hit(ui, rect, id, label);
    let hovered = response.hovered() || response.is_pointer_button_down_on();
    let (fg, fill) = match icon {
        Icon::Close if hovered => (Color32::WHITE, rgb(0xC4382B)),
        _ if active => (p.accent, p.accent_tint),
        _ if hovered => (p.ink, p.raised),
        _ => (p.secondary, Color32::TRANSPARENT),
    };
    ui.painter().rect_filled(rect, 4.0, fill);
    icon_at(ui, rect, icon, fg);
    focus(ui, p, &response);
    response
}

fn icon_at(ui: &Ui, rect: Rect, icon: Icon, fg: Color32) {
    let painter = ui.painter();
    let center = rect.center();
    let point = |x, y| {
        let offset = if let Icon::RefreshSpin(angle) = icon {
            let (sin, cos) = angle.sin_cos();
            vec2(x * cos - y * sin, x * sin + y * cos)
        } else {
            vec2(x, y)
        };
        center + offset
    };
    let stroke = Stroke::new(
        (1.5 * ui.ctx().pixels_per_point()).floor().max(1.0) / ui.ctx().pixels_per_point(),
        fg,
    );
    let line = |a: (f32, f32), b: (f32, f32)| {
        painter.line_segment([point(a.0, a.1), point(b.0, b.1)], stroke);
    };
    let path = |points: &[(f32, f32)]| {
        painter.add(egui::Shape::line(
            points.iter().map(|&(x, y)| point(x, y)).collect(),
            stroke,
        ));
    };
    match icon {
        Icon::Refresh | Icon::RefreshSpin(_) => {
            path(&[
                (-5.5, -0.5),
                (-4.5, -3.5),
                (-1.5, -5.5),
                (2.0, -5.0),
                (4.5, -2.5),
                (5.5, 0.0),
            ]);
            path(&[(5.5, -4.5), (5.5, 0.0), (1.0, 0.0)]);
            path(&[
                (5.5, 2.0),
                (3.0, 5.0),
                (-0.5, 5.8),
                (-4.4, 3.5),
                (-5.5, 1.0),
            ]);
        }
        Icon::PassThrough => {
            path(&[
                (-5.5, -5.4),
                (-1.8, 5.5),
                (0.0, 1.0),
                (4.4, -0.8),
                (-5.5, -5.4),
            ]);
            line((-6.5, 6.0), (6.2, -6.0));
        }
        Icon::Close => {
            line((-4.5, -4.5), (4.5, 4.5));
            line((4.5, -4.5), (-4.5, 4.5));
        }
        Icon::Minimize => line((-5.3, 1.5), (5.3, 1.5)),
        Icon::Maximize => {
            painter.rect_stroke(
                Rect::from_center_size(center, vec2(10.0, 10.0)),
                0.0,
                stroke,
                StrokeKind::Inside,
            );
        }
        Icon::More => {
            for x in [-4.0, 0.0, 4.0] {
                painter.circle_filled(point(x, 0.0), 1.0, fg);
            }
        }
        Icon::Theme => {
            painter.circle_stroke(center, 5.4, stroke);
            for radius in [1.0, 2.5, 4.1] {
                painter.line_segment([point(radius, -2.8), point(radius, 2.8)], stroke);
            }
        }
        Icon::ReturnWidget => {
            painter.rect_stroke(
                Rect::from_center_size(point(1.0, 0.0), vec2(8.5, 7.0)),
                1.5,
                stroke,
                StrokeKind::Inside,
            );
            path(&[(-5.0, -2.5), (-2.2, 0.0), (-5.0, 2.5)]);
        }
        Icon::Ball => {
            painter.circle_stroke(center, 5.4, stroke);
            painter.circle_filled(center, 2.0, fg);
        }
    }
}
