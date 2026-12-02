use std::time::{Duration, Instant};

use egui::{epaint::Mesh, pos2, vec2, Color32, Context, Id, Rect, Stroke, Ui};

use super::tokens::{rgb, Palette};

pub const METERS: [&str; 6] = [
    "5h",
    "1w",
    "gemini-5h",
    "gemini-weekly",
    "3p-5h",
    "3p-weekly",
];
pub type AccountHeat = [Option<Heat>; METERS.len()];
pub const PREVIEW_HOLD: Duration = Duration::from_secs(6);
const EASE: f32 = 0.38;
const COOL: Duration = Duration::from_millis(1400);
const VISIBLE_BURN: &str = "visible-quota-burn";

#[derive(Clone, Copy, Debug)]
pub struct Heat {
    changed_at: Instant,
    hold_until: Instant,
    from: f32,
    target: f32,
    turns: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Motion {
    level: f32,
    turns: f32,
}

impl Heat {
    pub fn warm(previous: Option<Self>, now: Instant, strength: f32, hold: Duration) -> Self {
        let flow = previous.and_then(|old| old.motion(now));
        Self {
            changed_at: now,
            hold_until: now + hold,
            from: flow.map_or(0.0, |motion| motion.level),
            target: strength,
            turns: flow.map_or(0.0, |motion| motion.turns),
        }
    }

    pub fn cool(&mut self, now: Instant) {
        self.hold_until = self.hold_until.min(now);
    }

    pub fn motion(self, now: Instant) -> Option<Motion> {
        let cooling = now.saturating_duration_since(self.hold_until);
        if cooling >= COOL {
            return None;
        }
        let elapsed = now.saturating_duration_since(self.changed_at).as_secs_f32();
        let easing = elapsed.min(EASE);
        let level = self.from + (self.target - self.from) * (easing / EASE);
        let pace = (self.from + level) * 0.5 * easing + self.target * (elapsed - easing);
        let remaining = 1.0 - cooling.as_secs_f32() / COOL.as_secs_f32();
        Some(Motion {
            level: level * remaining * remaining,
            turns: (self.turns + elapsed * 0.42 + pace * 1.35).fract(),
        })
    }
}

pub fn hold(observed_seconds: i64, poll_seconds: u64) -> Duration {
    let observed = observed_seconds.clamp(1, 1800) as u64;
    let poll_seconds = poll_seconds.clamp(1, 1800);
    let regular = observed >= poll_seconds.saturating_sub(poll_seconds / 5);
    let basis = if regular { poll_seconds } else { observed };
    // The scheduler allows 10% jitter around the configured interval.
    Duration::from_secs((basis + basis / 10 + 3).clamp(18, 900))
}

pub fn begin_frame(ctx: &Context) {
    ctx.data_mut(|data| data.remove::<bool>(Id::new(VISIBLE_BURN)));
}

pub fn was_visible(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(Id::new(VISIBLE_BURN))) == Some(true)
}

pub fn strength(meter_id: &str, percent: f64, seconds: i64) -> Option<f32> {
    let start = match meter_id {
        "5h" | "gemini-5h" | "3p-5h" => 0.15,
        "1w" | "gemini-weekly" | "3p-weekly" => 0.075,
        _ => return None,
    };
    let per_minute = percent * 60.0 / seconds.max(1) as f64;
    (per_minute >= start).then(|| {
        (0.20
            + 0.8
                * ((per_minute - start) / (start * 9.0))
                    .clamp(0.0, 1.0)
                    .sqrt()) as f32
    })
}

pub fn paint(ui: &Ui, bar: Rect, ratio: f64, used: bool, p: Palette, motion: Motion) {
    let clip = bar.expand2(vec2(1.0, 5.0));
    if !ui.is_rect_visible(clip) {
        return;
    }
    ui.ctx()
        .data_mut(|data| data.insert_temp(Id::new(VISIBLE_BURN), true));
    let strength = motion.level;
    let head = bar.left() + bar.width() * (ratio.clamp(0.0, 100.0) as f32 / 100.0);
    let sign = if used { -1.0 } else { 1.0 };
    let reach = (14.0 + strength * 37.0).min(bar.width() * 0.65).max(4.0);
    let painter = ui.painter().with_clip_rect(clip);
    let warm = rgb(0xF69245);
    let lavender = rgb(0xA692FF);
    let violet = rgb(0x6C54F9);
    let glow = Color32::from_white_alpha((225.0 * strength) as u8);
    let mut gradient = Mesh::default();
    for (x, color) in [
        (head - sign * reach, Color32::TRANSPARENT),
        (
            head - sign * reach * 0.55,
            violet.gamma_multiply(0.86 * strength),
        ),
        (head - sign * 3.0, lavender.gamma_multiply(strength)),
        (head, warm.gamma_multiply(strength)),
        (head + sign * 3.0, warm.gamma_multiply(0.60 * strength)),
        (head + sign * reach * 0.4, Color32::TRANSPARENT),
    ] {
        gradient.colored_vertex(pos2(x, bar.top()), color);
        gradient.colored_vertex(pos2(x, bar.bottom()), color);
    }
    for i in [0u32, 2, 4, 6, 8] {
        gradient.add_triangle(i, i + 1, i + 2);
        gradient.add_triangle(i + 1, i + 3, i + 2);
    }
    painter.add(egui::Shape::mesh(gradient));
    let pulse = (motion.turns * std::f32::consts::TAU).sin() * 0.14 + 0.86;
    painter.line_segment(
        [pos2(head, bar.top() - 1.0), pos2(head, bar.bottom() + 1.0)],
        Stroke::new(1.0 + strength * 0.7, glow.gamma_multiply(pulse)),
    );

    let count = 3.0 + strength * 18.0;
    for i in 0..count.ceil() as u32 {
        let offset = ((i * 83 + 19) % 127) as f32 / 127.0;
        let phase = (offset + motion.turns).fract();
        let pulse = (phase * std::f32::consts::PI).sin();
        let x = head + sign * (phase - 0.6) * reach * 1.65;
        let rise = ((i * 31 % 43) as f32 / 43.0 - 0.50) * (3.0 + strength * 8.0);
        let y = bar.center().y + rise * (0.38 + phase) + (phase * 6.0).sin() * 0.8;
        let spark = match i % 4 {
            0 => Color32::WHITE,
            1 => warm,
            2 => lavender,
            _ => p.accent,
        };
        let intensity = strength * pulse * (count - i as f32).min(1.0);
        let spark = spark.gamma_multiply(intensity);
        let radius = 0.47 + strength * (0.48 + offset * 0.65);
        if strength >= 0.55 && i % 3 == 0 {
            painter.line_segment(
                [
                    pos2(x - sign * (1.0 + phase * 3.8), y + rise * 0.14),
                    pos2(x, y),
                ],
                Stroke::new(0.8_f32, spark.gamma_multiply(0.55)),
            );
        }
        painter.circle_filled(pos2(x, y), radius, spark);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faster_subscription_consumption_strengthens_a_bounded_effect() {
        let use_rate = |percent| super::strength("5h", percent, 600);
        assert!(use_rate(0.0).is_none());
        assert!(use_rate(0.5).is_none());
        assert!(use_rate(12.0).unwrap() > use_rate(2.0).unwrap());
        assert_eq!(use_rate(95.0), Some(1.0));
        assert!(super::strength("1w", 3.0, 600).is_some());
        assert!(super::strength("1m", 40.0, 600).is_none());
        assert!(super::strength("credits", 40.0, 600).is_none());
    }

    #[test]
    fn heat_stays_active_through_the_next_poll_and_renews_without_a_phase_jump() {
        let start = Instant::now();
        let window = hold(292, 300);
        let old = Heat::warm(None, start, 0.55, window);
        let next_poll = start + Duration::from_secs(327);
        let before = old.motion(next_poll).unwrap();
        let mut renewed = Heat::warm(Some(old), next_poll, 1.0, window);
        let after = renewed.motion(next_poll).unwrap();
        assert!((before.level - after.level).abs() < f32::EPSILON);
        assert!((before.turns - after.turns).abs() < f32::EPSILON);
        let calm = next_poll + Duration::from_secs(5);
        assert_eq!(renewed.motion(calm).unwrap().level, 1.0);
        renewed.cool(calm);
        assert!(renewed.motion(calm + COOL / 2).unwrap().level < 0.4);
        assert!(renewed.motion(calm + COOL).is_none());
        assert_eq!(hold(4, 300), Duration::from_secs(18));
    }
}
