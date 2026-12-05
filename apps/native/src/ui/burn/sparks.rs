//! The burn head: an ember, a flame, or a directed jet.
//!
//! One envelope drives all three, so the gear a sample lands in is legible at a
//! glance and a light reading never looks like a heavy one. Everything is
//! stateless: the same slot draws the same particle on every frame, so the
//! animation costs a few dozen primitives and no stored state.

use std::f32::consts::TAU;

use egui::{vec2, Color32, Pos2, Rect, Shape, Stroke, Vec2};

use super::{core_color, jitter, lerp_color, unit, Level, Motion};
use crate::effects::{EffectPreset, ParticleStyle};

const MAX_REACH: f32 = 132.0;

/// Emits the whole burn for one row. `away` is the side that keeps clear of the
/// reading, `boost` scales the 5h window above the weekly one.
pub(super) fn emit(
    shapes: &mut Vec<Shape>,
    origin: Pos2,
    motion: Motion,
    preset: &EffectPreset,
    light: bool,
    away: f32,
    boost: f32,
) {
    let envelope = motion.alpha.clamp(0.0, 1.0);
    if envelope <= 0.01 {
        return;
    }
    let tier = motion.color(preset, light);
    let warm = Motion::warm_color(preset, light);
    let core = core_color(light);
    let raw = f32::from(preset.intensity) / 100.0;
    let gain = (0.82 + 0.26 * raw.clamp(0.0, 1.5)).clamp(0.70, 1.35);
    let spread = (f32::from(preset.spread) / 100.0).clamp(0.35, 1.7);
    let buoyancy = (f32::from(preset.gravity) / 100.0).clamp(0.0, 1.8);
    let life = (0.45 + f32::from(preset.trail_millis) / 1000.0 * 0.55).clamp(0.45, 1.20);
    let reach = [10.0_f32, 16.0, 26.0][motion.level.index()] * gain * spread * boost;
    let reach = if preset.intensity == EffectPreset::MAX_INTENSITY && motion.level == Level::Blaze {
        (reach * 2.25).min(MAX_REACH / 1.5)
    } else {
        reach
    };
    let count = usize::from(preset.particles).min(16);
    let flash = (1.0 - (motion.elapsed / 0.32).clamp(0.0, 1.0)).powi(2);

    // One expanding ring on ignition: the moment the burn visibly changes gear.
    if flash > 0.02 {
        let u = (motion.elapsed / 0.40).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - u).powi(3);
        let rx = (reach * 0.9 * ease + 3.0).min(MAX_REACH * 0.5);
        let ring: Vec<Pos2> = (0..=20)
            .map(|step| {
                let angle = step as f32 / 20.0 * TAU;
                origin + vec2(angle.cos() * rx, angle.sin() * rx * 0.55)
            })
            .collect();
        shapes.push(Shape::line(
            ring,
            Stroke::new(1.2_f32, tier.gamma_multiply(flash * 0.55 * envelope)),
        ));
    }

    match motion.level {
        Level::Warm => ember(shapes, origin, motion, preset, tier, core, envelope, reach, life, count, buoyancy),
        Level::Hot => flame(shapes, origin, motion, preset, tier, warm, core, envelope, reach, life, count, buoyancy, gain, spread, away),
        Level::Blaze => jet(shapes, origin, motion, preset, tier, warm, core, envelope, reach, life, count, buoyancy, gain, spread, away),
    }
}

/// Light feedback: the head breathes and a few motes drift up and fade.
#[allow(clippy::too_many_arguments)]
fn ember(
    shapes: &mut Vec<Shape>,
    origin: Pos2,
    motion: Motion,
    preset: &EffectPreset,
    tier: Color32,
    core: Color32,
    envelope: f32,
    reach: f32,
    life: f32,
    count: usize,
    buoyancy: f32,
) {
    let breathe = 0.5 + 0.5 * (motion.clock * 3.1).sin();
    shapes.push(Shape::circle_filled(
        origin,
        6.5 + 1.5 * breathe,
        tier.gamma_multiply(0.10 * envelope),
    ));
    shapes.push(Shape::circle_filled(
        origin,
        3.6,
        tier.gamma_multiply(0.24 * envelope),
    ));
    shapes.push(Shape::circle_filled(
        origin,
        1.7,
        core.gamma_multiply(0.78 * envelope),
    ));
    motes(shapes, origin, motion, preset, tier, core, envelope, reach, life, count.min(4), buoyancy, 0.0);
}

/// Medium feedback: a flame tongue that licks the head and throws embers.
#[allow(clippy::too_many_arguments)]
fn flame(
    shapes: &mut Vec<Shape>,
    origin: Pos2,
    motion: Motion,
    preset: &EffectPreset,
    tier: Color32,
    warm: Color32,
    core: Color32,
    envelope: f32,
    reach: f32,
    life: f32,
    count: usize,
    buoyancy: f32,
    gain: f32,
    spread: f32,
    away: f32,
) {
    let sway = (motion.clock * 8.3).sin();
    let lick = (motion.clock * 13.0).sin().abs();
    let height = (11.0 + 3.5 * lick) * gain * spread.sqrt();
    let width = 3.4 * gain;
    let lean = away * (1.0 + 1.4 * sway);
    let base = origin + vec2(0.0, -width * 0.2);
    let tip = origin + vec2(lean, -height);

    shapes.push(Shape::circle_filled(
        origin,
        8.0,
        tier.gamma_multiply(0.11 * envelope),
    ));
    let body = tier.gamma_multiply(0.58 * envelope);
    shapes.push(Shape::circle_filled(base, width, body));
    shapes.push(Shape::convex_polygon(
        vec![
            base + vec2(-width, 0.0),
            tip,
            base + vec2(width, 0.0),
        ],
        body,
        Stroke::NONE,
    ));
    let inner = lerp_color(tier, core, 0.55).gamma_multiply(0.85 * envelope);
    shapes.push(Shape::circle_filled(base, width * 0.55, inner));
    shapes.push(Shape::convex_polygon(
        vec![
            base + vec2(-width * 0.55, 0.0),
            base + (tip - base) * 0.62,
            base + vec2(width * 0.55, 0.0),
        ],
        inner,
        Stroke::NONE,
    ));
    motes(shapes, tip, motion, preset, warm, core, envelope, reach, life, count.min(8), buoyancy, away * 3.0);
}

/// Heavy feedback: a directed jet with shock diamonds and flying debris.
#[allow(clippy::too_many_arguments)]
fn jet(
    shapes: &mut Vec<Shape>,
    origin: Pos2,
    motion: Motion,
    preset: &EffectPreset,
    tier: Color32,
    warm: Color32,
    core: Color32,
    envelope: f32,
    reach: f32,
    life: f32,
    count: usize,
    buoyancy: f32,
    gain: f32,
    spread: f32,
    away: f32,
) {
    let direction = unit(vec2(away, -0.16));
    let across = vec2(-direction.y, direction.x);
    let length = (34.0 * gain * spread).min(MAX_REACH * 0.6);
    let flutter = 0.88 + 0.12 * (motion.clock * 31.0).sin();

    shapes.push(Shape::circle_filled(
        origin,
        10.0,
        tier.gamma_multiply(0.12 * envelope),
    ));
    for (width, span, color, opacity) in [
        (6.5_f32, 1.00_f32, tier, 0.26_f32),
        (4.0, 0.74, tier, 0.62),
        (2.0, 0.46, core, 0.90),
    ] {
        shapes.push(Shape::convex_polygon(
            vec![
                origin + across * width * 0.35,
                origin + direction * length * span + across * width,
                origin + direction * length * span - across * width,
                origin - across * width * 0.35,
            ],
            color.gamma_multiply(opacity * envelope * flutter),
            Stroke::NONE,
        ));
    }
    // Shock diamonds: the tell that separates a jet from a flame at a glance.
    for step in 0..2 {
        let center = origin + direction * length * (0.34 + 0.30 * step as f32);
        let size = (3.4 - step as f32) * gain;
        shapes.push(Shape::convex_polygon(
            vec![
                center + direction * size,
                center + across * size * 0.6,
                center - direction * size,
                center - across * size * 0.6,
            ],
            core.gamma_multiply(0.72 * envelope * flutter),
            Stroke::NONE,
        ));
    }
    motes(
        shapes,
        origin + direction * length * 0.7,
        motion,
        preset,
        warm,
        core,
        envelope,
        reach * 1.5,
        life * 0.8,
        count.min(12),
        buoyancy * 0.4,
        away * 6.0,
    );
}

/// The shared particle vocabulary, so the style setting means the same thing
/// at every level: streaks, round embers, or chips.
#[allow(clippy::too_many_arguments)]
fn motes(
    shapes: &mut Vec<Shape>,
    origin: Pos2,
    motion: Motion,
    preset: &EffectPreset,
    tint: Color32,
    core: Color32,
    envelope: f32,
    reach: f32,
    life: f32,
    count: usize,
    buoyancy: f32,
    drift: f32,
) {
    for index in 0..count {
        let seed = index * 53 + 17;
        let t = (motion.clock / life + jitter(index + 1, 31)).fract();
        let speed = 0.45 + 0.55 * jitter(seed, 3);
        let fan = (jitter(seed, 2) - 0.5) * 1.5;
        let rise = reach * (0.55 + 0.45 * buoyancy) * speed;
        let ease = 1.0 - (1.0 - t).powi(2);
        let point = origin
            + vec2((fan * reach * 0.55 + drift) * ease, -rise * ease + reach * 0.35 * (1.0 - buoyancy) * t * t);
        let fade = ((1.0 - t).powf(0.7) * envelope).clamp(0.0, 1.0);
        if fade <= 0.02 {
            continue;
        }
        let radius = (0.85 + jitter(seed, 5) * 0.6) * (1.0 - t * 0.35);
        let color = lerp_color(tint, core, 0.25).gamma_multiply(fade);
        let hot = core.gamma_multiply(fade * 0.9);
        match preset.style {
            ParticleStyle::Sparks => {
                let heading = unit(vec2(fan * 0.5 + drift.signum() * 0.4, -1.0));
                let length = (4.0 + 5.0 * jitter(seed, 7)) * (1.0 - t * 0.6);
                let tail = point - heading * length;
                shapes.push(Shape::line_segment(
                    [tail, point],
                    Stroke::new(radius * 2.8, color.gamma_multiply(0.28)),
                ));
                shapes.push(Shape::line_segment([tail, point], Stroke::new(radius * 1.4, color)));
                shapes.push(Shape::circle_filled(point, radius * 0.7, hot));
            }
            ParticleStyle::Embers => {
                shapes.push(Shape::circle_filled(point, radius * 2.4, color.gamma_multiply(0.30)));
                shapes.push(Shape::circle_filled(point, radius * 1.15, color));
                shapes.push(Shape::circle_filled(point, radius * 0.55, hot));
            }
            ParticleStyle::Pixels => {
                let chip = Rect::from_center_size(point, Vec2::splat(radius * 2.1));
                shapes.push(Shape::rect_filled(chip.expand(1.0), 0.0, color.gamma_multiply(0.30)));
                shapes.push(Shape::rect_filled(chip, 0.0, color));
                shapes.push(Shape::rect_filled(
                    Rect::from_center_size(point, Vec2::splat(radius * 1.0)),
                    0.0,
                    hot,
                ));
            }
        }
    }
}
