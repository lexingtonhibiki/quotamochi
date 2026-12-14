//! A moving light on the rail and a short, directed spray. Each slot has a
//! stable phase so changing frame rate never changes the path of a spark.
use super::{core_color, jitter, lerp_color, unit, Motion};
use crate::effects::{EffectPreset, ParticleStyle};
use egui::{vec2, Pos2, Rect, Shape, Stroke};

pub(super) fn emit(
    shapes: &mut Vec<Shape>,
    origin: Pos2,
    motion: Motion,
    preset: &EffectPreset,
    light: bool,
    away: f32,
    boost: f32,
) {
    let tier = motion.color(preset, light);
    let core = lerp_color(tier, core_color(light), 0.72);
    let power = (preset.intensity as f32 / 100.0).sqrt() * boost;
    let gear = motion.level.index() as f32;
    let phase = (motion.clock * (0.68 + gear * 0.25)).fract();
    let pulse = (phase * std::f32::consts::PI).sin().powi(2);
    let alpha = (motion.alpha * power).min(1.0);
    for (radius, opacity) in [(4.0, 0.12), (2.4, 0.36), (1.25, 0.98)] {
        shapes.push(Shape::circle_filled(
            origin,
            radius + pulse * 0.45,
            if radius < 2.0 { core } else { tier }.gamma_multiply(alpha * opacity),
        ));
    }
    // A travelling reflection keeps even sub-pixel spends visible.
    let pos = origin - vec2((1.0 - phase) * (12.0 + 5.0 * gear), 0.0);
    shapes.push(Shape::line_segment(
        [pos - vec2(4.0, 0.0), pos],
        Stroke::new(1.3_f32, core.gamma_multiply(alpha * pulse)),
    ));
    if preset.style == ParticleStyle::Trail {
        return;
    }
    let max = preset.intensity == EffectPreset::MAX_INTENSITY;
    let n = ((preset.particles as f32 * (0.18 + 0.12 * gear) * power).ceil() as usize).min(18);
    for i in 0..n {
        let life = preset.trail_millis as f32 * 0.001 * (0.8 + 0.4 * jitter(i, 1));
        let t = (motion.clock / life + i as f32 / n as f32).fract();
        let range =
            (8.0 + 6.0 * gear) * power * (0.5 + jitter(i, 2)) * preset.spread as f32 / 100.0;
        let vx = range * away;
        let vy = if max && i % 2 == 0 {
            -94.0 - 24.0 * jitter(i, 3)
        } else {
            -6.0 + 8.0 * jitter(i, 3)
        };
        let gravity = preset.gravity as f32 * if max && i % 2 == 0 { 0.32 } else { 0.04 };
        let p = origin + vec2(vx * t, vy * t + gravity * t * t);
        let color = lerp_color(core, tier, t.sqrt()).gamma_multiply(alpha * (1.0 - t * t));
        shapes.push(match preset.style {
            ParticleStyle::Sparks => Shape::line_segment(
                [
                    p - unit(vec2(vx, vy + 2.0 * gravity * t)) * (1.0 + 3.2 * (1.0 - t)),
                    p,
                ],
                Stroke::new(1.15_f32, color),
            ),
            ParticleStyle::Embers => Shape::circle_filled(p, 1.35 - t, color),
            ParticleStyle::Pixels => {
                Shape::rect_filled(Rect::from_center_size(p, vec2(2.0, 2.0)), 0.0, color)
            }
            ParticleStyle::Trail => unreachable!(),
        });
    }
}
