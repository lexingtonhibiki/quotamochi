//! Balance debit feedback.
//!
//! This is deliberately the opposite gesture to the quota burn: the quota throws
//! sparks *up* out of a bar and cuts sideways, a debit lets gold *fall* off the
//! amount and eats a ledger rule underneath it. Nothing here computes a debit —
//! `balance_motion` owns the numbers and only hands over the fragments.

use egui::{pos2, vec2, Color32, Rect, Stroke, Ui};

use super::jitter;
use crate::balance_motion::{Debit, EFFECT_DURATION};
use crate::effects::{EffectPreset, ParticleStyle};
use crate::ui::tokens::number;

/// Draws the fragments of one debit. Returns `true` while the effect still runs.
#[allow(clippy::too_many_arguments)]
pub fn paint_balance_debit(
    ui: &Ui,
    row: Rect,
    value: Rect,
    left: f32,
    debit: &Debit,
    compact: bool,
    light: bool,
    preset: &EffectPreset,
) -> bool {
    let count = debit.fragments.len();
    let duration = EFFECT_DURATION
        .as_secs_f32()
        .min(1.30 * count as f32 + 0.42);
    let span = duration - 0.42;
    let age = debit.started.elapsed().as_secs_f32();
    if count == 0 || span <= 0.0 || age >= span {
        return false;
    }

    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(row));
    let raw = f32::from(preset.intensity) / 100.0;
    let gain =
        (0.55 + 0.45 * raw.clamp(0.0, 1.0) + 0.25 * (raw - 1.0).clamp(0.0, 0.5)).clamp(0.4, 1.3);
    let gold = if light {
        Color32::from_rgb(148, 82, 29)
    } else {
        Color32::from_rgb(255, 196, 111)
    };
    let leaf = if light {
        Color32::from_rgb(196, 124, 48)
    } else {
        Color32::from_rgb(255, 246, 220)
    };
    let settle = (age / span).clamp(0.0, 1.0);

    // The amount plate takes one breath of gold; the caller paints the digits
    // over this, so the reading itself stays crisp.
    let glint = (1.0 - age / 0.82).max(0.0);
    if glint > 0.0 {
        painter.rect_filled(
            value.shrink2(vec2(1.0, 1.0)),
            3.0,
            gold.gamma_multiply((0.12 * glint * gain).clamp(0.0, 0.18)),
        );
    }

    // The ledger rule under the amount is eaten from both ends toward the centre.
    let rule_y = (value.bottom() - 0.5).min(row.bottom() - 2.0);
    let (x0, x1) = (value.left() + 1.0, value.right() - 1.0);
    if x1 - x0 > 6.0 {
        let half = ((x1 - x0) * 0.5 - 1.0) * (1.0 - 0.72 * settle).clamp(0.0, 1.0);
        let mid = value.center().x;
        let alpha = (0.60 * gain).clamp(0.0, 0.80);
        painter.line_segment(
            [pos2(mid - 1.0 - half, rule_y), pos2(mid - 1.0, rule_y)],
            Stroke::new(1.0_f32, gold.gamma_multiply(alpha)),
        );
        painter.line_segment(
            [pos2(mid + 1.0, rule_y), pos2(mid + 1.0 + half, rule_y)],
            Stroke::new(1.0_f32, gold.gamma_multiply(alpha)),
        );
    }

    let left_lane = (left.max(row.left() + 3.0), value.left() - 6.0);
    let right_lane = (value.right() + 6.0, row.right() - 4.0);
    let lane_width = |(start, stop): (f32, f32)| stop - start;
    let interval = span / count as f32;
    let life = interval.min(1.30);
    let coins = (usize::from(preset.particles) / 8).min(3);

    for (index, fragment) in debit.fragments.iter().enumerate() {
        let t = (age - interval * index as f32) / life;
        if !(0.0..1.0).contains(&t) {
            continue;
        }
        let fade = (t * 9.0).min(1.0) * ((1.0 - t) * 3.8).min(1.0);
        let fg = gold.gamma_multiply(fade);
        let label = if compact {
            fragment.replacen(['¥', '$'], "", 1)
        } else {
            fragment.clone()
        };
        let galley = painter.layout_no_wrap(label, number(10.5), fg);
        let width = galley.size().x;
        let left_ok = lane_width(left_lane) >= width;
        let right_ok = lane_width(right_lane) >= width;
        let right = right_ok && (!left_ok || index % 2 == 0);
        let lane = if right { right_lane } else { left_lane };
        if left_ok || right_ok {
            let drift = (lane_width(lane) - width).clamp(0.0, 24.0) * (1.0 - (1.0 - t).powi(2));
            let x = if right {
                lane.0 + drift
            } else {
                lane.1 - width - drift
            };
            let height = galley.size().y;
            let y = (row.center().y - height * 0.5 - 11.0 * t + 9.0 * t * t).clamp(
                row.top() + 1.0,
                (row.bottom() - height - 1.0).max(row.top() + 1.0),
            );
            painter.galley(pos2(x, y), galley, fg);
        }

        // The edge the fragment tore off, then the coins that fall away from it.
        let sign = if right { 1.0 } else { -1.0 };
        let edge = if right {
            value.right() + 2.0
        } else {
            value.left() - 2.0
        };
        if fade > 0.02 {
            painter.line_segment(
                [pos2(edge, rule_y - 3.0), pos2(edge, rule_y + 1.0)],
                Stroke::new(
                    1.0_f32,
                    leaf.gamma_multiply((fade * 0.55 * gain).clamp(0.0, 0.85)),
                ),
            );
        }

        for mote in 0..coins {
            let q = (t * 1.7 - mote as f32 * 0.12).clamp(0.0, 1.0);
            if q <= 0.0 || q >= 1.0 {
                continue;
            }
            let h = jitter(index * 31 + mote, 41);
            let out = (4.0 + mote as f32 * 6.0 + 6.0 * h) * (1.0 - (1.0 - q).powi(2));
            let x = edge + sign * out;
            if x < row.left() + 2.0 || x > row.right() - 2.0 {
                continue;
            }
            let y = row.center().y + 3.0 - (6.0 + 3.0 * h) * q + (13.0 + 5.0 * h) * q * q;
            let coin_alpha = ((1.0 - q).powf(0.8) * fade * gain).clamp(0.0, 1.0);
            let coin = gold.gamma_multiply(coin_alpha);
            let shine = leaf.gamma_multiply(coin_alpha);
            let center = pos2(x, y);
            match preset.style {
                ParticleStyle::Embers => {
                    painter.circle_stroke(center, 2.5, Stroke::new(1.0_f32, coin));
                    painter.line_segment(
                        [center + vec2(0.0, -1.4), center + vec2(0.0, 1.4)],
                        Stroke::new(0.9_f32, coin.gamma_multiply(0.8)),
                    );
                }
                ParticleStyle::Trail | ParticleStyle::Sparks => {
                    let tilt = vec2(sign * 2.6, -2.2);
                    painter
                        .line_segment([center - tilt, center + tilt], Stroke::new(1.1_f32, coin));
                    painter.circle_filled(center, 0.9, shine);
                }
                ParticleStyle::Pixels => {
                    painter.rect_filled(Rect::from_center_size(center, vec2(3.0, 3.0)), 0.0, coin);
                    painter.rect_filled(Rect::from_center_size(center, vec2(1.2, 1.2)), 0.0, shine);
                }
            }
        }
    }
    true
}
