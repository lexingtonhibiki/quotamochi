//! The floating ball's segmented ring (design §6.3), and the two readings the
//! rest of the UI shares with it.
//!
//! The per-cell rings were removed with the row layout they belonged to: a
//! window is read as a number, a countdown and a thin bar, never as a circle
//! around the percentage. What is left here is the one ring that still has a
//! use, the collapsed ball, plus the window tint its legend draws and the
//! percentage rule every reading is written with.
//!
//! Nothing here stores state or asks for a repaint: the ball is drawn from the
//! values it is handed, so an idle window costs one arc per account.

use std::f32::consts::{FRAC_PI_2, TAU};

use egui::{vec2, Color32, Pos2, Rect, Shape, Stroke, Ui};
use quota_core::display::WindowKey;

use super::tokens::Palette;

/// The outer side of the ring that fits inside `rect`.
pub fn side(rect: Rect) -> f32 {
    rect.width().min(rect.height())
}

/// The window's own tint, so the toolbar legend still says which window a
/// column is when the header has no room for captions.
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

/// The reading for a percentage, already shortened to what a cell holds.
pub fn percent_text(remaining: f64) -> String {
    if remaining > 0.0 && remaining < 1.0 {
        "<1".to_owned()
    } else {
        format!("{:.0}", remaining.clamp(0.0, 100.0))
    }
}

/// One segment of the floating ball's outer ring (design §6.3).
#[derive(Clone, Copy, Debug)]
pub struct Segment {
    /// The share still left in this account's tightest window, `0..=100`.
    pub ratio: f64,
    /// The account's own colour.
    pub fill: Color32,
    /// The window is used up: the segment takes a texture instead of a fill.
    pub exhausted: bool,
    /// The segment stands for the accounts that did not fit.
    pub overflow: bool,
}

/// The ball's outer ring: at most six segments with a 3° gap, one per account.
///
/// A segmented ring answers "which account is closest to running out" without a
/// list: each segment is that account's tightest window, the fill is what is
/// left, and a used-up segment keeps its place and takes a texture, so it reads
/// without spending a colour.
pub fn paint_segments(
    ui: &Ui,
    center: Pos2,
    radius: f32,
    thickness: f32,
    segments: &[Segment],
    track: Color32,
    hatch: Color32,
) {
    if segments.is_empty() || radius < 4.0 || thickness < 1.0 {
        return;
    }
    let count = segments.len() as f32;
    let gap = 3.0_f32.to_radians();
    let span = (TAU - gap * count) / count;
    let painter = ui.painter();
    for (index, segment) in segments.iter().enumerate() {
        let from = index as f32 * (span + gap);
        arc_between(
            &painter,
            center,
            radius,
            from,
            from + span,
            Stroke::new(thickness, track),
        );
        if segment.overflow {
            // Three dots on the arc: "and the ones that did not fit".
            for step in 0..3 {
                let angle = -FRAC_PI_2 + from + span * (0.25 + 0.25 * step as f32);
                painter.circle_filled(
                    center + vec2(angle.cos(), angle.sin()) * radius,
                    (thickness * 0.28).max(0.8),
                    hatch,
                );
            }
            continue;
        }
        if segment.exhausted {
            let rungs = ((span * radius / 4.0).floor() as usize).clamp(2, 12);
            for rung in 0..rungs {
                let angle = -FRAC_PI_2 + from + span * (rung as f32 + 0.5) / rungs as f32;
                let direction = vec2(angle.cos(), angle.sin());
                painter.line_segment(
                    [
                        center + direction * (radius - thickness * 0.5),
                        center + direction * (radius + thickness * 0.5),
                    ],
                    Stroke::new(1.0_f32, hatch),
                );
            }
            continue;
        }
        let ratio = segment.ratio.clamp(0.0, 100.0) / 100.0;
        if ratio > 0.0 {
            arc_between(
                &painter,
                center,
                radius,
                from,
                from + span * ratio as f32,
                Stroke::new(thickness, segment.fill),
            );
        }
    }
}

/// The arc between two angles, both measured clockwise from twelve o'clock.
fn arc_between(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    from: f32,
    to: f32,
    stroke: Stroke,
) {
    let span = to - from;
    if span <= 0.0 {
        return;
    }
    let steps = ((span / TAU * 32.0).ceil() as usize).max(2);
    let points: Vec<Pos2> = (0..=steps)
        .map(|step| {
            let angle = -FRAC_PI_2 + from + span * step as f32 / steps as f32;
            center + vec2(angle.cos(), angle.sin()) * radius
        })
        .collect();
    painter.add(Shape::line(points, stroke));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_never_reports_a_share_it_does_not_have() {
        assert_eq!(percent_text(0.0), "0");
        assert_eq!(percent_text(0.4), "<1");
        assert_eq!(percent_text(1.0), "1");
        assert_eq!(percent_text(72.4), "72");
        assert_eq!(percent_text(99.6), "100");
        assert_eq!(percent_text(140.0), "100");
        assert_eq!(percent_text(-3.0), "0");
    }

    #[test]
    fn the_ball_takes_the_shortest_side_of_the_rect_it_is_given() {
        let wide = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(72.0, 40.0));
        let tall = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(40.0, 72.0));
        assert_eq!(side(wide), 40.0);
        assert_eq!(side(tall), 40.0);
    }

    #[test]
    fn every_window_keeps_its_own_tint() {
        for theme in [
            quota_core::Theme::default(),
            quota_core::Theme {
                background: "#0F1114".into(),
                surface: "#15181C".into(),
                ..quota_core::Theme::default()
            },
        ] {
            let p = Palette::new(&theme);
            let tints = [
                window_tint(WindowKey::FiveHours, p),
                window_tint(WindowKey::Week, p),
                window_tint(WindowKey::Month, p),
            ];
            assert!(tints[0] != tints[1] && tints[1] != tints[2] && tints[0] != tints[2]);
        }
    }
}
