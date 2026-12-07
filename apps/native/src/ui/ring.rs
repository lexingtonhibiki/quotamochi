//! The compact quota ring.
//!
//! A ring is the smallest honest reading of one window: the arc is the share of
//! quota still left, the centre carries the number, and the depleted remainder
//! keeps the window's own tint, so two rings never look alike even when no
//! header is on screen.
//!
//! Every state is told apart by shape as well as by colour, so a missing window
//! can never be mistaken for a used-up one:
//!
//! * [`RingKind::Quota`] draws an arc over a tinted ring.
//! * [`RingKind::Exhausted`] draws a full ring in the warning colour and no arc.
//! * [`RingKind::Missing`] draws a dashed ring and no arc.
//! * [`RingKind::Scalar`] draws a thin ring around a reading that has no
//!   percentage at all, such as a balance.
//!
//! The arc never takes the whole band: it keeps the inner part and leaves a rim
//! of the window's own tint outside it. A window at 100% therefore still says
//! which window it is, while the arc keeps carrying the severity colour the
//! user configured.
//!
//! Nothing here stores state or asks for a repaint: a ring is drawn from the
//! values it is handed, so an idle window costs one circle and one arc.

use std::f32::consts::{FRAC_PI_2, TAU};

use egui::{vec2, Align2, Color32, FontId, Pos2, Rect, Shape, Stroke, Ui};
use quota_core::display::WindowKey;

use super::chrome::text;
use super::tokens::{font, number, Palette};

/// How a ring reads when the window has something other than a live percentage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RingKind {
    /// A live window with a percentage: an arc over a tinted ring.
    Quota,
    /// A window that reported nothing: a dashed ring, no arc, no number.
    Missing,
    /// A window that is used up: a full ring in the warning colour, no arc.
    Exhausted,
    /// A reading with no percentage, such as a balance: a thin closed ring.
    Scalar,
}

/// One ring, already decided by the caller.
#[derive(Clone)]
pub struct Ring<'a> {
    pub kind: RingKind,
    /// Remaining share in percent, `0..=100`. `None` when the reading has none.
    pub ratio: Option<f64>,
    /// Colour of the arc: the quota severity, as the user configured it.
    pub arc: Color32,
    /// Colour of the depleted remainder: the window's own tint.
    pub base: Color32,
    /// The centre reading, already shortened to what fits.
    pub center: &'a str,
    pub center_font: FontId,
    pub center_color: Color32,
}

/// The outer side of the ring that fits inside `rect`.
pub fn side(rect: Rect) -> f32 {
    rect.width().min(rect.height())
}

/// The stroke width a ring of `side` points uses.
pub fn thickness(side: f32) -> f32 {
    (side * 0.15).clamp(1.6, 4.0)
}

/// The share of the band the arc keeps for itself; the rest stays as the rim
/// that carries the window's identity colour.
const ARC_SHARE: f32 = 0.56;
/// How far inside the band the arc sits, so its outer edge never reaches the rim.
const ARC_INSET: f32 = 0.22;

/// The radius the arc is drawn on, so a burn lands on the arc's own head.
pub fn arc_radius(side: f32) -> f32 {
    (side - thickness(side)) * 0.5 - thickness(side) * ARC_INSET
}

/// The free diameter inside a ring of `side` points.
pub fn inner(side: f32) -> f32 {
    side - thickness(side) * 2.0
}

/// The window's own tint, so a ring still says which window it is when the
/// arc has turned to a warning colour.
///
/// The three hues are fixed rather than derived from the theme accent, because
/// the accent is free to be any colour the user picks and an identity tint that
/// moves with it would stop being an identity.
pub fn window_tint(window: WindowKey, p: Palette) -> Color32 {
    let (dark, light) = match window {
        WindowKey::FiveHours => (0x4FB8A6, 0x12826F),
        WindowKey::Week => (0x7C8CF0, 0x4A56B8),
        WindowKey::Month => (0xC58BE0, 0x8640A8),
    };
    let chosen = if p.light { light } else { dark };
    super::tokens::rgb(chosen)
}

/// The centre reading for a percentage, already shortened to what a ring holds.
pub fn percent_text(remaining: f64) -> String {
    if remaining > 0.0 && remaining < 1.0 {
        "<1".to_owned()
    } else {
        format!("{:.0}", remaining.clamp(0.0, 100.0))
    }
}

/// The centre font for a ring of `side` points: digits in the number face, and
/// small enough that three of them still fit inside the ring.
pub fn center_font(side: f32, ascii: bool) -> FontId {
    let size = (inner(side) * 0.66).clamp(7.5, 12.5);
    if ascii {
        number(size)
    } else {
        font(size)
    }
}

/// Draws one ring inside `rect`, centred, and returns the square it used.
pub fn paint(ui: &Ui, rect: Rect, ring: &Ring<'_>) -> Rect {
    let side = side(rect);
    if side < 6.0 {
        return Rect::from_center_size(rect.center(), vec2(0.0, 0.0));
    }
    let width = thickness(side);
    let radius = (side - width) * 0.5;
    let center = rect.center();
    let painter = ui
        .painter()
        .with_clip_rect(ui.clip_rect().intersect(rect.expand(1.0)));
    match ring.kind {
        RingKind::Quota => {
            painter.circle_stroke(center, radius, Stroke::new(width, ring.base));
            let ratio = ring.ratio.unwrap_or(0.0).clamp(0.0, 100.0);
            // The arc keeps the inner part of the band, so the window's own tint
            // always shows as a rim outside it. A full ring therefore still says
            // which window it is, and the severity stays the arc's own colour.
            let arc_width = width * ARC_SHARE;
            let arc_radius = radius - width * ARC_INSET;
            if ratio >= 100.0 {
                painter.circle_stroke(center, arc_radius, Stroke::new(arc_width, ring.arc));
            } else if ratio > 0.0 {
                arc(
                    &painter,
                    center,
                    arc_radius,
                    ratio as f32 / 100.0,
                    Stroke::new(arc_width, ring.arc),
                );
            }
        }
        RingKind::Exhausted => {
            painter.circle_stroke(center, radius, Stroke::new(width, ring.base));
            painter.circle_stroke(
                center,
                radius,
                Stroke::new(width * 0.5, ring.arc.gamma_multiply(0.55)),
            );
        }
        RingKind::Missing => dashed_ring(&painter, center, radius, width, ring.base),
        RingKind::Scalar => {
            painter.circle_stroke(center, radius, Stroke::new((width * 0.55).max(1.0), ring.base));
        }
    }
    let square = Rect::from_center_size(center, vec2(side, side));
    if !ring.center.is_empty() {
        paint_center(ui, square, ring);
    }
    square
}

/// The centre reading, shrunk until it fits inside the ring.
fn paint_center(ui: &Ui, square: Rect, ring: &Ring<'_>) {
    let free = inner(side(square));
    if free < 4.0 {
        return;
    }
    let mut font_id = ring.center_font.clone();
    let measured = ui
        .painter()
        .layout_no_wrap(ring.center.to_owned(), font_id.clone(), ring.center_color)
        .size()
        .x;
    if measured > free {
        let scale = (free / measured).clamp(0.5, 1.0);
        font_id.size = (font_id.size * scale).max(6.5);
    }
    text(
        ui,
        Rect::from_center_size(square.center(), vec2(square.width(), free)),
        Align2::CENTER_CENTER,
        ring.center,
        font_id,
        ring.center_color,
    );
}

/// The arc from twelve o'clock clockwise to `share` of the circle.
fn arc(painter: &egui::Painter, center: Pos2, radius: f32, share: f32, stroke: Stroke) {
    let share = share.clamp(0.0, 1.0);
    if share <= 0.0 {
        return;
    }
    let steps = ((share * 28.0).ceil() as usize).max(2);
    let points: Vec<Pos2> = (0..=steps)
        .map(|step| {
            let angle = -FRAC_PI_2 + TAU * share * (step as f32 / steps as f32);
            center + vec2(angle.cos(), angle.sin()) * radius
        })
        .collect();
    painter.add(Shape::line(points, stroke));
}

/// A ring drawn as dashes, so an absent window never reads as an empty one.
fn dashed_ring(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    width: f32,
    color: Color32,
) {
    let dashes = 8;
    let stroke = Stroke::new((width * 0.6).max(1.0), color);
    for dash in 0..dashes {
        let from = dash as f32 / dashes as f32;
        let to = from + 0.55 / dashes as f32;
        let steps = 3;
        let points: Vec<Pos2> = (0..=steps)
            .map(|step| {
                let angle = -FRAC_PI_2 + TAU * (from + (to - from) * step as f32 / steps as f32);
                center + vec2(angle.cos(), angle.sin()) * radius
            })
            .collect();
        painter.add(Shape::line(points, stroke));
    }
}

/// Where the head of a ring sits for `remaining`, so a burn can land on it.
pub fn head_at(center: Pos2, radius: f32, remaining: f64) -> Pos2 {
    let angle = -FRAC_PI_2 + TAU * (remaining.clamp(0.0, 100.0) / 100.0) as f32;
    center + vec2(angle.cos(), angle.sin()) * radius
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_never_reports_a_share_it_does_not_have() {
        assert_eq!(percent_text(0.0), "0");
        assert_eq!(percent_text(0.4), "<1");
        assert_eq!(percent_text(1.0), "1");
        assert_eq!(percent_text(72.4), "72");
        assert_eq!(percent_text(99.6), "100");
        assert_eq!(percent_text(140.0), "100");
        assert_eq!(percent_text(-3.0), "0");
    }

    #[test]
    fn the_head_starts_at_twelve_and_turns_clockwise() {
        let center = Pos2::new(10.0, 10.0);
        let top = head_at(center, 5.0, 0.0);
        assert!((top.x - 10.0).abs() < 0.01 && (top.y - 5.0).abs() < 0.01);
        let quarter = head_at(center, 5.0, 25.0);
        assert!((quarter.x - 15.0).abs() < 0.01 && (quarter.y - 10.0).abs() < 0.01);
        let half = head_at(center, 5.0, 50.0);
        assert!((half.x - 10.0).abs() < 0.01 && (half.y - 15.0).abs() < 0.01);
    }

    #[test]
    fn the_ring_keeps_a_readable_core_at_every_size() {
        for side in [8.0_f32, 12.0, 18.0, 21.0, 40.0] {
            assert!(inner(side) > 0.0);
            assert!(thickness(side) >= 1.6 && thickness(side) <= 4.0);
            assert!(center_font(side, true).size >= 7.5);
        }
        assert!(inner(18.0) > 12.0);
    }

    #[test]
    fn a_full_arc_still_leaves_the_window_rim_visible() {
        for side in [12.0_f32, 18.0, 20.0, 26.0, 46.0] {
            let width = thickness(side);
            let base_outer = (side - width) * 0.5 + width * 0.5;
            let arc_outer = arc_radius(side) + width * ARC_SHARE * 0.5;
            let base_inner = (side - width) * 0.5 - width * 0.5;
            let arc_inner = arc_radius(side) - width * ARC_SHARE * 0.5;
            // The rim is what keeps 5h, 1w and 1m apart at 100%.
            assert!(base_outer - arc_outer >= 0.7, "rim too thin at {side}");
            // The arc never eats into the reading in the centre.
            assert!((arc_inner - base_inner).abs() < 0.01);
        }
    }
}
