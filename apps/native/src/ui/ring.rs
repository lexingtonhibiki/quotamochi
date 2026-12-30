//! Shared window legend tint, percentage shortening, and shortest-side helper.
//!
//! The floating orb's visual ring now renders analytically via `ui::orb::paint_orb`
//! (premultiplied BGRA SDF) instead of low-segment polygons.

use egui::{Color32, Rect};
use quota_core::display::WindowKey;

use super::tokens::Palette;

/// The shortest side of `rect`.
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

#[cfg(test)]
mod tests {
    use egui::Pos2;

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
