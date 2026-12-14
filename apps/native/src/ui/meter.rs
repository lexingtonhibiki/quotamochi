//! The quota bar and its edge (design §0.1, §6.1, §6.6).
//!
//! The bar is the product's signature: the fill is what is left, the edge is
//! where consumption is felt, and everything that moves is drawn on top of a
//! geometry that never moves. Every coordinate here is snapped to the physical
//! pixel grid, so a hairline stays one physical pixel at 150% and the edge never
//! lands on a half pixel.
//!
//! The arithmetic is kept separate from the `Ui` so it can be tested without a
//! context; the `Ui` wrappers only supply `pixels_per_point`.

use egui::{pos2, vec2, Color32, Pos2, Rect, Shape, Stroke, Ui};

use super::tokens::Palette;

/// The hairline width in logical points for a given scale: one physical pixel at
/// 100% and at 150%, two at 200% (design §6.6).
pub fn hairline_at(scale: f32) -> f32 {
    if scale <= 0.0 {
        return 1.0;
    }
    scale.floor().max(1.0) / scale
}

/// The hairline width of this context.
pub fn hairline(ui: &Ui) -> f32 {
    hairline_at(ui.ctx().pixels_per_point())
}

/// Snaps one coordinate to the physical pixel grid.
pub fn snap_at(scale: f32, value: f32) -> f32 {
    if scale <= 0.0 {
        return value;
    }
    (value * scale).round() / scale
}

/// Snaps one coordinate of this context.
pub fn snap(ui: &Ui, value: f32) -> f32 {
    snap_at(ui.ctx().pixels_per_point(), value)
}

/// The bar's rect with every side on the physical pixel grid.
pub fn aligned(ui: &Ui, rect: Rect) -> Rect {
    Rect::from_min_max(
        pos2(snap(ui, rect.left()), snap(ui, rect.top())),
        pos2(snap(ui, rect.right()), snap(ui, rect.bottom())),
    )
}

/// The x of the edge for `pct`, inside the bar and never outside it.
///
/// The bar's own ends are snapped before the reading is placed between them, so
/// clamping can never pull the edge back onto a half physical pixel.
pub fn edge_at(scale: f32, bar: Rect, pct: f64) -> f32 {
    let ratio = if pct.is_finite() {
        pct.clamp(0.0, 100.0) / 100.0
    } else {
        0.0
    };
    let left = snap_at(scale, bar.left());
    let right = snap_at(scale, bar.right()).max(left);
    snap_at(scale, left + (right - left) * ratio as f32).clamp(left, right)
}

/// The edge of this context's bar.
pub fn edge_x(ui: &Ui, bar: Rect, pct: f64) -> f32 {
    edge_at(ui.ctx().pixels_per_point(), bar, pct)
}

/// The corner radius a bar of this height uses: a capsule for the soft
/// material, a flat telemetry bar otherwise.
pub fn rounding(bar: Rect, capsule: bool) -> f32 {
    if capsule {
        bar.height() * 0.5
    } else {
        (bar.height() * 0.5).min(3.0)
    }
}

/// The empty track.
pub fn paint_track(ui: &Ui, bar: Rect, p: Palette, capsule: bool) {
    ui.painter().rect_filled(bar, rounding(bar, capsule), p.track);
}

/// The fill, cut at the edge.
pub fn paint_fill(ui: &Ui, bar: Rect, pct: f64, color: Color32, capsule: bool) {
    let edge = edge_x(ui, bar, pct);
    if edge <= bar.left() {
        return;
    }
    let filled = Rect::from_min_max(bar.min, pos2(edge, bar.bottom()));
    ui.painter()
        .with_clip_rect(ui.clip_rect().intersect(filled))
        .rect_filled(bar, rounding(bar, capsule), color);
}

/// A 45° hatch with a 4 px period (design §3.2): the texture that says "used
/// up" or "stale" without spending a colour.
pub fn paint_hatch(ui: &Ui, rect: Rect, color: Color32, base: f32, lines: f32) {
    if !rect.is_positive() {
        return;
    }
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
    painter.rect_filled(rect, 0.0, color.gamma_multiply(base));
    let width = hairline(ui);
    let mut x = rect.left() - rect.height();
    while x < rect.right() {
        painter.line_segment(
            [pos2(x, rect.bottom()), pos2(x + rect.height(), rect.top())],
            Stroke::new(width, color.gamma_multiply(lines)),
        );
        x += 4.0;
    }
}

/// The edge itself: the one line that carries the consumption reading. It is
/// drawn over the bar, so it stays visible at 0% and at 100%.
pub fn paint_edge(ui: &Ui, bar: Rect, pct: f64, color: Color32, width: f32) {
    let x = edge_x(ui, bar, pct);
    let half = (width * 0.5).max(hairline(ui) * 0.5);
    ui.painter()
        .with_clip_rect(ui.clip_rect().intersect(bar.expand2(vec2(1.0, 0.0))))
        .rect_filled(
            Rect::from_min_max(pos2(x - half, bar.top()), pos2(x + half, bar.bottom())),
            0.0,
            color,
        );
}

/// A dashed outline: "there is a window here, but no number for it yet"
/// (design §4, pending and missing).
pub fn paint_pending(ui: &Ui, bar: Rect, color: Color32) {
    if !bar.is_positive() {
        return;
    }
    let width = hairline(ui);
    let painter = ui.painter();
    for y in [bar.top(), bar.bottom() - width] {
        let mut x = bar.left();
        while x < bar.right() {
            let end = (x + 3.0).min(bar.right());
            painter.line_segment([pos2(x, y), pos2(end, y)], Stroke::new(width, color));
            x += 6.0;
        }
    }
}

/// A window the account does not have at all: a short hairline on the cell's
/// centre line (design §4, "无此窗口").
pub fn paint_absent(ui: &Ui, rect: Rect, color: Color32) {
    let y = rect.center().y;
    let half = 6.0_f32.min(rect.width() * 0.5);
    ui.painter().line_segment(
        [pos2(rect.center().x - half, y), pos2(rect.center().x + half, y)],
        Stroke::new(hairline(ui), color),
    );
}

/// The `↻` mark, painted instead of typed: the loaded fonts are text faces, and
/// a missing glyph would be worse than a drawn one.
pub fn paint_reset_mark(ui: &Ui, center: Pos2, radius: f32, color: Color32) {
    if radius < 1.5 {
        return;
    }
    let stroke = Stroke::new(hairline(ui).max(1.0), color);
    let start = std::f32::consts::FRAC_PI_2 * 0.35;
    let sweep = std::f32::consts::TAU * 0.78;
    let points: Vec<Pos2> = (0..=10)
        .map(|step| {
            let angle = -std::f32::consts::FRAC_PI_2 + start + sweep * step as f32 / 10.0;
            center + vec2(angle.cos(), angle.sin()) * radius
        })
        .collect();
    let painter = ui.painter();
    painter.add(Shape::line(points.clone(), stroke));
    // The arrowhead closes the loop, so the mark reads as "comes round again".
    let tip = points[points.len() - 1];
    let previous = points[points.len() - 2];
    let heading = super::burn::unit(tip - previous);
    let across = vec2(-heading.y, heading.x);
    painter.add(Shape::convex_polygon(
        vec![
            tip + heading * radius * 0.55,
            tip - heading * radius * 0.25 + across * radius * 0.45,
            tip - heading * radius * 0.25 - across * radius * 0.45,
        ],
        color,
        Stroke::NONE,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edge_stays_inside_the_bar_at_both_ends() {
        let bar = Rect::from_min_max(pos2(10.0, 4.0), pos2(54.0, 18.0));
        assert_eq!(edge_at(1.0, bar, 0.0), bar.left());
        assert_eq!(edge_at(1.0, bar, 100.0), bar.right());
        assert!(edge_at(1.0, bar, 150.0) <= bar.right());
        assert!(edge_at(1.0, bar, -20.0) >= bar.left());
        // A reading that is not a number never moves the edge.
        assert_eq!(edge_at(1.0, bar, f64::NAN), bar.left());
    }

    #[test]
    fn the_edge_lands_on_a_whole_physical_pixel_at_every_scale() {
        let bar = Rect::from_min_max(pos2(10.0, 4.0), pos2(54.0, 18.0));
        for scale in [1.0_f32, 1.25, 1.5, 2.0] {
            for pct in [0.0_f64, 12.5, 33.3, 56.0, 99.9, 100.0] {
                let x = edge_at(scale, bar, pct);
                let physical = x * scale;
                assert!(
                    (physical - physical.round()).abs() < 1e-3,
                    "{x} at {scale} for {pct}"
                );
            }
        }
    }

    #[test]
    fn a_hairline_is_one_physical_pixel_at_150_percent() {
        for (scale, physical) in [(1.0_f32, 1.0_f32), (1.5, 1.0), (2.0, 2.0)] {
            let width = hairline_at(scale);
            assert!((width * scale - physical).abs() < 1e-4, "at {scale}");
        }
        // A context that reports no scale at all still draws a visible line.
        assert_eq!(hairline_at(0.0), 1.0);
    }

    #[test]
    fn a_capsule_is_round_and_a_telemetry_bar_is_not() {
        let bar = Rect::from_min_max(pos2(0.0, 0.0), pos2(40.0, 14.0));
        assert_eq!(rounding(bar, true), 7.0);
        assert_eq!(rounding(bar, false), 3.0);
    }
}
