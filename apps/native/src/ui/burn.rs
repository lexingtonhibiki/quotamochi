use std::time::{Duration, Instant};

use egui::{pos2, vec2, Color32, Context, Id, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, Vec2};
use quota_core::config::DESKTOP_POLL_RANGE;
use quota_core::display::WindowKey;

use crate::effects::EffectPreset;

mod balance;
mod sparks;

#[allow(unused_imports)]
pub use balance::paint_balance_debit;

pub const METERS: [&str; 7] = [
    "5h",
    "1w",
    "1m",
    "gemini-5h",
    "gemini-weekly",
    "3p-5h",
    "3p-weekly",
];
pub type AccountHeat = [Option<Heat>; METERS.len()];
/// How long one auditioned burn stays on screen.
pub const HOLD: Duration = Duration::from_millis(3600);
/// Each stage of the automatic pass, and the breath between two stages.
const STAGE: Duration = Duration::from_millis(2400);
const GAP: Duration = Duration::from_millis(700);
const VISIBLE_BURN: &str = "visible-quota-burn";
const VISIBLE_BURN_ROWS: &str = "visible-quota-burn-rows";
const DISCHARGE: &str = "widget-quota-discharge";
const FRAME_BUDGET: &str = "widget-quota-shape-budget";
const MAX_ANIMATED_ROWS: usize = 3;
/// Primitives a single row may add to a frame.
const ROW_PARTICLES: usize = 56;
const ROW_PARTICLES_DISCHARGE: usize = 118;
/// Ceiling for particle primitives across every animated row in one frame.
const FRAME_PARTICLES: usize = 280;
pub const DEMO_RATES: [f32; 3] = [0.15, 0.70, 2.4];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Warm,
    Hot,
    Blaze,
}

impl Level {
    pub const ALL: [Self; 3] = [Self::Warm, Self::Hot, Self::Blaze];

    pub fn index(self) -> usize {
        match self {
            Self::Warm => 0,
            Self::Hot => 1,
            Self::Blaze => 2,
        }
    }

    pub fn name(self) -> &'static str {
        use crate::i18n::text;
        match self {
            Self::Warm => text("余烬", "Ember"),
            Self::Hot => text("火苗", "Flame"),
            Self::Blaze => text("喷射", "Jet"),
        }
    }

    /// One line on what the level looks like, for the settings preview.
    pub fn looks_like(self) -> &'static str {
        use crate::i18n::text;
        match self {
            Self::Warm => text("头部呼吸微光，几粒余烬上浮", "A breathing glow with a few rising motes"),
            Self::Hot => text("火舌舔舐填充端，余烬飘散", "A flame tongue licking the fill with drifting embers"),
            Self::Blaze => text("定向喷流与激波菱，碎屑飞散", "A directed jet with shock diamonds and flying debris"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Heat {
    changed_at: Instant,
    ends_at: Instant,
    first_ignition: Instant,
    level: Level,
    from: f32,
    consumed: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Motion {
    consumed: f32,
    level: Level,
    alpha: f32,
    elapsed: f32,
    clock: f32,
    remaining: Duration,
}

#[derive(Clone, Copy, Debug)]
pub enum Playback {
    Automatic,
    Once(Level),
    Manual { rate: f32, updated_at: Instant },
}

#[derive(Clone, Copy)]
pub struct Preview {
    pub start: Instant,
    pub playback: Playback,
}

#[derive(Clone, Copy)]
pub struct PreviewSample {
    /// `None` between two stages, or while the rate is held at rest.
    pub stage: Option<Level>,
    pub elapsed: Duration,
    pub next_change: Option<Duration>,
    pub rate_5h: f32,
}

impl Preview {
    pub fn scrub(previous: Option<Self>, now: Instant, rate: f32) -> Self {
        let start = previous
            .filter(|old| {
                matches!(old.playback, Playback::Manual { updated_at, .. }
                    if now.saturating_duration_since(updated_at) < HOLD)
            })
            .map_or(now, |old| old.start);
        Self {
            start,
            playback: Playback::Manual { rate, updated_at: now },
        }
    }

    /// The automatic playback is one pass through the three levels and then it
    /// rests: nothing loops, so a preview can never look like ongoing use.
    pub fn sample(self, now: Instant) -> Option<PreviewSample> {
        let elapsed = now.saturating_duration_since(self.start);
        let (stage, elapsed, life) = match self.playback {
            Playback::Automatic => {
                let cycle = STAGE + GAP;
                let round = elapsed.as_millis() / cycle.as_millis();
                if round >= 3 {
                    return None;
                }
                let offset = Duration::from_millis((elapsed.as_millis() % cycle.as_millis()) as u64);
                let stage = Level::ALL[round as usize];
                if offset < STAGE {
                    (Some(stage), offset, STAGE)
                } else {
                    // The breath between two stages: nothing burns, but the pass
                    // still has to be woken up when the next stage begins.
                    (None, offset, cycle)
                }
            }
            Playback::Once(stage) if elapsed < HOLD => (Some(stage), elapsed, HOLD),
            Playback::Once(_) => return None,
            Playback::Manual { rate, updated_at } => {
                let idle = now.saturating_duration_since(updated_at);
                return (idle < HOLD).then(|| PreviewSample {
                    stage: None,
                    elapsed,
                    next_change: Some(HOLD - idle),
                    rate_5h: rate,
                });
            }
        };
        Some(PreviewSample {
            stage,
            elapsed,
            next_change: Some(life.saturating_sub(elapsed).max(Duration::from_millis(1))),
            rate_5h: stage.map_or(0.0, |stage| DEMO_RATES[stage.index()]),
        })
    }

    pub fn motion(self, window: WindowKey, now: Instant, sensitivity: u16) -> Option<Motion> {
        let sample = self.sample(now)?;
        let rate = sample.rate(window)?;
        let level = rate_level(window, rate, sensitivity)?;
        let start = now.checked_sub(sample.elapsed)?;
        let hold = match self.playback {
            Playback::Manual { .. } => sample.elapsed + sample.next_change?,
            Playback::Automatic => STAGE,
            Playback::Once(_) => HOLD,
        };
        Heat::new(None, start, level, hold, f64::from(rate)).motion(now)
    }
}

impl PreviewSample {
    pub fn rate(self, window: WindowKey) -> Option<f32> {
        match window {
            WindowKey::FiveHours => Some(self.rate_5h),
            WindowKey::Week => Some(self.rate_5h / 6.0),
            WindowKey::Month => None,
        }
    }
}

impl Heat {
    pub fn new(previous: Option<Self>, now: Instant, level: Level, hold: Duration, consumed: f64) -> Self {
        let live = previous.filter(|old| now < old.ends_at);
        Self {
            consumed: consumed.clamp(0.0, 100.0) as f32,
            changed_at: now,
            ends_at: now + hold,
            first_ignition: live.map_or(now, |old| old.first_ignition),
            level,
            from: live.and_then(|old| old.motion(now)).map_or(0.35, |motion| motion.alpha),
        }
    }

    /// The gear this heat settled in, so a header can name the fastest one
    /// without reaching into the envelope.
    pub fn level(self) -> Level {
        self.level
    }

    pub fn motion(self, now: Instant) -> Option<Motion> {
        let remaining = self.ends_at.checked_duration_since(now)?;
        if remaining.is_zero() {
            return None;
        }
        let elapsed = now.saturating_duration_since(self.changed_at).as_secs_f32();
        let ignition = self.from + (1.0 - self.from) * (elapsed / 0.18).min(1.0);
        let cool = (remaining.as_secs_f32() / 0.60).min(1.0);
        Some(Motion {
            consumed: self.consumed,
            level: self.level,
            alpha: ignition * cool,
            elapsed,
            clock: now.saturating_duration_since(self.first_ignition).as_secs_f32(),
            remaining,
        })
    }
}

/// The raw-rate gates of one window (design §7.1).
///
/// The shared tiers are weighted by the window first, so the same drop reads
/// higher on 5h than on 1w, and the sensitivity divides them: 200% ignites at
/// half the rate, 50% at twice it.
pub fn thresholds(window: WindowKey, sensitivity: u16) -> Option<[f32; 3]> {
    Some(super::rate::thresholds_for(window, sensitivity))
}

fn rate_level(window: WindowKey, rate: f32, sensitivity: u16) -> Option<Level> {
    let gates = thresholds(window, sensitivity)?;
    Level::ALL
        .into_iter()
        .zip(gates)
        .rev()
        .find_map(|(level, at)| (rate >= at).then_some(level))
}

/// The window a meter belongs to, so every caller treats 5h as the fast one.
pub fn window_for(meter_id: &str) -> Option<WindowKey> {
    match meter_id {
        "5h" | "gemini-5h" | "3p-5h" => Some(WindowKey::FiveHours),
        "1w" | "gemini-weekly" | "3p-weekly" => Some(WindowKey::Week),
        "1m" => Some(WindowKey::Month),
        _ => None,
    }
}

pub fn level_for_sample(meter_id: &str, percent: f64, seconds: i64, sensitivity: u16) -> Option<Level> {
    if seconds < *DESKTOP_POLL_RANGE.start() as i64 {
        return None;
    }
    rate_level(window_for(meter_id)?, (percent * 60.0 / seconds as f64) as f32, sensitivity)
}

pub fn begin_frame(ctx: &Context, collect_spill: bool) {
    ctx.data_mut(|data| {
        data.remove::<bool>(Id::new(VISIBLE_BURN));
        data.remove::<Vec<String>>(Id::new(VISIBLE_BURN_ROWS));
        data.insert_temp(Id::new(DISCHARGE), collect_spill);
        data.remove::<Vec<Shape>>(Id::new(DISCHARGE));
        data.insert_temp(
            Id::new(FRAME_BUDGET),
            FrameBudget { at: Instant::now(), left: FRAME_PARTICLES },
        );
    });
}

pub(crate) fn take_discharge(ctx: &Context) -> Vec<Shape> {
    ctx.data_mut(|data| data.remove_temp(Id::new(DISCHARGE)).unwrap_or_default())
}

pub fn was_visible(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(Id::new(VISIBLE_BURN))) == Some(true)
}

fn claim_row_slot(ctx: &Context, account_id: &str) -> bool {
    ctx.data_mut(|data| {
        let mut rows = data
            .get_temp::<Vec<String>>(Id::new(VISIBLE_BURN_ROWS))
            .unwrap_or_default();
        if rows.iter().any(|id| id == account_id) {
            return true;
        }
        if rows.len() >= MAX_ANIMATED_ROWS {
            return false;
        }
        rows.push(account_id.to_owned());
        data.insert_temp(Id::new(VISIBLE_BURN_ROWS), rows);
        true
    })
}

#[derive(Clone, Copy)]
struct FrameBudget {
    at: Instant,
    left: usize,
}

/// Hands out particle primitives for the current frame and never exceeds the ceiling.
fn claim_shapes(ctx: &Context, want: usize) -> usize {
    if want == 0 {
        return 0;
    }
    ctx.data_mut(|data| {
        let id = Id::new(FRAME_BUDGET);
        let mut budget = data
            .get_temp::<FrameBudget>(id)
            .unwrap_or(FrameBudget { at: Instant::now(), left: FRAME_PARTICLES });
        if budget.at.elapsed() > Duration::from_millis(120) {
            budget = FrameBudget { at: Instant::now(), left: FRAME_PARTICLES };
        }
        let grant = want.min(budget.left);
        budget.left -= grant;
        data.insert_temp(id, budget);
        grant
    })
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// White-hot core: reads as a highlight on dark and stays warm enough for paper.
fn core_color(light: bool) -> Color32 {
    if light {
        Color32::from_rgb(255, 250, 232)
    } else {
        Color32::from_rgb(255, 240, 186)
    }
}

pub(super) fn unit(v: Vec2) -> Vec2 {
    let len = v.length();
    if len > 1e-4 {
        v / len
    } else {
        vec2(0.0, -1.0)
    }
}

/// Cheap stateless hash so every frame draws the same particle for the same slot.
fn jitter(seed: usize, channel: u32) -> f32 {
    let mut value = (seed as u32)
        .wrapping_mul(0x9e37_79b9)
        .wrapping_add(channel.wrapping_mul(0x85eb_ca6b));
    value ^= value >> 16;
    value = value.wrapping_mul(0x7feb_352d);
    value ^= value >> 15;
    (value & 0xffff) as f32 / 65_536.0
}

impl Motion {
    /// The gear this motion is in, so a bar can colour its edge by rate.
    pub fn level(self) -> Level {
        self.level
    }

    fn palette(preset: &EffectPreset, light: bool) -> [[u8; 3]; 3] {
        if light && preset.colors == EffectPreset::WARM_COLORS {
            [[217, 130, 26], [224, 96, 36], [214, 63, 68]]
        } else {
            preset.colors
        }
    }

    fn color(self, preset: &EffectPreset, light: bool) -> Color32 {
        let [r, g, b] = Self::palette(preset, light)[self.level.index()];
        Color32::from_rgb(r, g, b)
    }

    fn warm_color(preset: &EffectPreset, light: bool) -> Color32 {
        let [r, g, b] = Self::palette(preset, light)[0];
        Color32::from_rgb(r, g, b)
    }
}

/// Where the reading that belongs to a track lives, so the burn can reach it.
#[derive(Clone, Copy, Debug)]
pub struct QuotaAnchor {
    /// Rect of the digits (percentage or amount) drawn for this track.
    pub number: Rect,
    /// True for the 5h window: it carries the stronger reading reaction.
    pub primary: bool,
}

/// The single brush behind the widget rows, the ledger rows and the studio preview.
///
/// The burn lives at the fill head and has three gears: a breathing ember, a
/// flame tongue, and a directed jet. Each one is drawn from the same envelope,
/// so a light sample never looks like a heavy one and the 5h window reacts first.
#[allow(clippy::too_many_arguments)]
pub fn paint_quota(
    ui: &Ui,
    track: Rect,
    ratio: f64,
    anchor: Option<QuotaAnchor>,
    account_id: &str,
    motion: Motion,
    preset: &EffectPreset,
    light: bool,
    reduced: bool,
) {
    let clip = track.expand2(vec2(0.0, 3.0)).intersect(ui.clip_rect());
    if !ratio.is_finite() || track.width() < 4.0 || !ui.is_rect_visible(clip) {
        return;
    }
    let head = (track.left() + track.width() * (ratio.clamp(0.0, 100.0) / 100.0) as f32)
        .clamp(track.left() + 1.0, track.right() - 1.0);
    paint_head(
        ui,
        clip,
        pos2(head, track.center().y),
        track,
        anchor,
        account_id,
        motion,
        preset,
        light,
        reduced,
    );
}

/// The one brush behind every reading: the head mark, the light the reading
/// takes from it, and the particles that leave it.
#[allow(clippy::too_many_arguments)]
fn paint_head(
    ui: &Ui,
    clip: Rect,
    origin: Pos2,
    track: Rect,
    anchor: Option<QuotaAnchor>,
    account_id: &str,
    motion: Motion,
    preset: &EffectPreset,
    light: bool,
    reduced: bool,
) {
    let tier = motion.color(preset, light);
    let hot = core_color(light);
    let painter = ui.painter().with_clip_rect(clip);
    let anchor = anchor.filter(|a| a.number.is_positive() && ui.is_rect_visible(a.number));
    let animated = !reduced && preset.intensity > 0 && claim_row_slot(ui.ctx(), account_id);

    if !animated {
        ui.ctx().request_repaint_after(motion.remaining);
        painter
            .with_clip_rect(track.intersect(clip))
            .rect_filled(
                Rect::from_center_size(origin, vec2(2.0, track.height())),
                1.0,
                tier,
            );
        return;
    }

    ui.ctx().data_mut(|data| data.insert_temp(Id::new(VISIBLE_BURN), true));

    // The gap is measured in percentage points, never amplified by intensity.
    let decay = ((motion.elapsed - 0.30) * 1000.0 / f32::from(preset.trail_millis.max(1))).clamp(0.0, 1.0);
    let end = (origin.x + track.width() * motion.consumed * 0.01 * (1.0-decay).powi(2)).min(track.right());
    if end > origin.x {
        painter.rect_filled(Rect::from_min_max(pos2(origin.x, track.top()),pos2(end, track.bottom())),0.0,lerp_color(tier,hot,0.34));
    }
    let raw = f32::from(preset.intensity) / 100.0;
    let gain = (0.82 + 0.26 * raw.clamp(0.0, 1.5)).clamp(0.70, 1.35);
    let envelope = (motion.alpha * (0.45 + 0.55 * raw.clamp(0.0, 1.0).sqrt())).clamp(0.0, 1.0);
    let spill = preset.intensity == EffectPreset::MAX_INTENSITY;
    // Transient light: full on ignition, spent inside a third of a second.
    let flash = (1.0 - (motion.elapsed / 0.32).clamp(0.0, 1.0)).powi(2) * envelope;
    let cooling = motion.remaining <= Duration::from_millis(600);
    let repaint = if spill || motion.elapsed < 0.5 || cooling { 33 } else { 50 };
    ui.ctx()
        .request_repaint_after(Duration::from_millis(repaint).min(motion.remaining));

    // Afterglow: the fill behind the head cools from the tier colour back to warm.
    let warm = Motion::warm_color(preset, light);
    let tail = ([9.0_f32, 14.0, 20.0][motion.level.index()] * gain)
        .min((origin.x - track.left()).max(0.0));
    if tail > 0.5 {
        let steps = 5usize;
        let seg = tail / steps as f32;
        let tail_painter = painter.with_clip_rect(track.intersect(clip));
        for step in 0..steps {
            let frac = (step as f32 + 0.5) / steps as f32;
            let right = origin.x - step as f32 * seg;
            tail_painter.rect_filled(
                Rect::from_min_max(
                    pos2(right - seg - 0.25, track.top()),
                    pos2(right, track.bottom()),
                ),
                0.0,
                lerp_color(tier, warm, frac)
                    .gamma_multiply(((1.0 - frac).powf(1.8) * 0.55 * envelope).clamp(0.0, 0.75)),
            );
        }
    }
    painter
        .with_clip_rect(track.intersect(clip))
        .rect_filled(Rect::from_center_size(origin, vec2(2.0, track.height())), 1.0, tier);

    // The burn only reaches a reading through a track.
    if let Some(anchor) = anchor {
        paint_reading(ui, anchor, origin, tier, hot, flash, envelope);
    }

    // Debris leans away from the reading so the digits stay easy to scan.
    let away = match anchor {
        Some(anchor) if anchor.number.center().x > origin.x => -1.0,
        _ => 1.0,
    };
    let boost = if anchor.is_some_and(|anchor| anchor.primary) { 1.0 } else { 0.82 };
    let mut shapes = Vec::new();
    sparks::emit(&mut shapes, origin, motion, preset, light, away, boost);
    let row_cap = if spill { ROW_PARTICLES_DISCHARGE } else { ROW_PARTICLES };
    let grant = claim_shapes(ui.ctx(), shapes.len().min(row_cap));
    shapes.truncate(grant);
    if shapes.is_empty() {
        return;
    }

    let free = ui.painter().with_clip_rect(track.expand2(vec2(0.0, 3.0)).intersect(clip));
    if !spill || !ui.clip_rect().contains(origin) {
        free.extend(shapes);
        return;
    }
    let viewport = ui.ctx().screen_rect();
    let id = Id::new(DISCHARGE);
    let allow_spill = ui.ctx().data_mut(|data| {
        if data.get_temp::<bool>(id) != Some(true) {
            return false;
        }
        data.get_temp_mut_or_default::<Vec<Shape>>(id).extend(
            shapes
                .iter()
                .filter(|shape| !viewport.contains_rect(shape.visual_bounding_rect().expand(1.0)))
                .cloned(),
        );
        true
    });
    if allow_spill {
        ui.ctx()
            .layer_painter(egui::LayerId::new(egui::Order::Foreground, id))
            .extend(shapes);
    } else {
        free.extend(shapes);
    }
}

/// The reading takes a moment of the same light: a wash, a rim, and a rule
/// underneath that erodes away from the head while the burn lasts.
#[allow(clippy::too_many_arguments)]
fn paint_reading(
    ui: &Ui,
    anchor: QuotaAnchor,
    origin: Pos2,
    tier: Color32,
    hot: Color32,
    flash: f32,
    alpha: f32,
) {
    let number = anchor.number;
    if !number.is_positive() || !ui.is_rect_visible(number) {
        return;
    }
    let focus = if anchor.primary { 1.0 } else { 0.55 };
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(number.expand(2.0)));
    let mid = number.center().y;
    let head_side = origin.x >= number.center().x;

    let wash = (0.12 * flash * focus).clamp(0.0, 0.14);
    if wash > 0.004 {
        painter.rect_filled(number.shrink2(vec2(1.0, 2.0)), 3.0, tier.gamma_multiply(wash));
    }
    let rim = (0.62 * flash * focus).clamp(0.0, 0.70);
    if rim > 0.03 {
        painter.rect_stroke(
            number.shrink2(vec2(0.5, 2.0)),
            3.0,
            Stroke::new(1.0_f32, tier.gamma_multiply(rim)),
            StrokeKind::Inside,
        );
    }

    let y = (mid + 7.5).min(number.bottom() - 1.0);
    let (x0, x1) = (number.left() + 2.0, number.right() - 2.0);
    if x1 - x0 > 4.0 {
        let keep = (0.30 + 0.70 * flash).clamp(0.0, 1.0);
        let (a, b) = if head_side {
            (x1 - (x1 - x0) * keep, x1)
        } else {
            (x0, x0 + (x1 - x0) * keep)
        };
        let glow = ((0.32 * alpha + 0.40 * flash) * focus).clamp(0.0, 0.85);
        painter.line_segment([pos2(a, y), pos2(b, y)], Stroke::new(3.0_f32, tier.gamma_multiply(glow * 0.40)));
        painter.line_segment(
            [pos2(a, y), pos2(b, y)],
            Stroke::new(1.1_f32, lerp_color(tier, hot, 0.5).gamma_multiply(glow)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensitivity_moves_the_gate_without_treating_a_short_sample_as_a_burn() {
        // The gates are the design's tiers divided by the window weight and by
        // the sensitivity: 5h at 1x is 0.05 / 0.33 / 1.0 percentage points a
        // minute, 1w is the same tiers over 0.4.
        assert_eq!(level_for_sample("5h", 0.12, 60, 100), Some(Level::Warm));
        assert_eq!(level_for_sample("5h", 0.12, 60, 250), Some(Level::Warm));
        assert_eq!(level_for_sample("5h", 0.35, 60, 250), Some(Level::Hot));
        assert_eq!(level_for_sample("5h", 0.196, 333, 100), None);
        assert_eq!(level_for_sample("1w", 0.065, 333, 100), None);
        assert_eq!(level_for_sample("5h", 0.04, 333, 100), None);
        assert_eq!(level_for_sample("5h", 4.5, 60, 100), Some(Level::Blaze));
        assert_eq!(level_for_sample("5h", 4.5, 10, 100), Some(Level::Blaze));
        assert_eq!(level_for_sample("5h", 4.5, 9, 100), None);
        assert_eq!(level_for_sample("gemini-5h", 0.028, 60, 100), None);
        assert_eq!(level_for_sample("gemini-weekly", 0.028, 60, 100), None);
        assert_eq!(level_for_sample("3p-5h", 0.90, 60, 100), Some(Level::Hot));
        assert_eq!(level_for_sample("3p-weekly", 0.90, 60, 100), Some(Level::Hot));
        assert_eq!(level_for_sample("credits", 40.0, 60, 250), None);
    }

    #[test]
    fn the_same_drop_reads_higher_on_a_short_window() {
        // 0.5 points a minute: a gear up on 5h, one gear down on 1w.
        assert_eq!(level_for_sample("5h", 0.5, 60, 100), Some(Level::Hot));
        assert_eq!(level_for_sample("1w", 0.5, 60, 100), Some(Level::Warm));
        // The monthly window is the slowest to react of all three.
        assert_eq!(level_for_sample("5h", 0.15, 60, 100), Some(Level::Warm));
        assert_eq!(level_for_sample("1m", 0.15, 60, 100), None);
    }

    #[test]
    fn the_gates_are_the_shared_tiers_over_the_window_weight() {
        let close = |a: [f32; 3], b: [f32; 3]| {
            a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < 1e-5)
        };
        assert!(close(
            thresholds(WindowKey::FiveHours, 100).unwrap(),
            [0.05, 0.33, 1.0]
        ));
        assert!(close(
            thresholds(WindowKey::Week, 100).unwrap(),
            [0.125, 0.825, 2.5]
        ));
        assert!(close(
            thresholds(WindowKey::Month, 100).unwrap(),
            [0.2, 1.32, 4.0]
        ));
        // Sensitivity divides the gates, so 2x ignites at half the rate.
        assert!(close(
            thresholds(WindowKey::FiveHours, 200).unwrap(),
            [0.025, 0.165, 0.5]
        ));
    }

    #[test]
    fn the_automatic_pass_runs_once_and_then_rests() {
        let start = Instant::now();
        let pass = Preview { start, playback: Playback::Automatic };
        let at = |ms| pass.sample(start + Duration::from_millis(ms));
        let cycle = (STAGE + GAP).as_millis() as u64;
        assert_eq!(at(100).unwrap().stage, Some(Level::Warm));
        assert_eq!(at(STAGE.as_millis() as u64 + 100).unwrap().stage, None);
        assert_eq!(at(cycle + 100).unwrap().stage, Some(Level::Hot));
        assert_eq!(at(2 * cycle + 100).unwrap().stage, Some(Level::Blaze));
        assert!(at(3 * cycle).is_none());
    }

    #[test]
    fn an_audition_ends_on_its_own_and_a_live_burn_renews_in_place() {
        let start = Instant::now();
        let once = Preview { start, playback: Playback::Once(Level::Warm) };
        assert!(once.motion(WindowKey::FiveHours, start, 100).is_some());
        assert!(once.sample(start + HOLD).is_none());
        let heat = Heat::new(None, start, Level::Hot, HOLD, 3.0);
        let next = start + Duration::from_secs(3);
        let renewed = Heat::new(Some(heat), next, Level::Hot, HOLD, 2.0);
        assert_eq!(heat.motion(next).unwrap().clock, renewed.motion(next).unwrap().clock);
        assert!(renewed.motion(next + Duration::from_secs(3)).is_some());
        assert!(renewed.motion(next + HOLD).is_none());
    }

    #[test]
    fn scrubbing_changes_the_rate_and_stops_after_the_hold() {
        let start = Instant::now();
        let still = Preview::scrub(None, start, 0.0);
        assert!(still.motion(WindowKey::FiveHours, start, 100).is_none());

        let warm = Preview::scrub(Some(still), start, 0.15);
        assert_eq!(warm.motion(WindowKey::FiveHours, start, 100).unwrap().level, Level::Warm);

        let moved = start + Duration::from_secs(3);
        let blaze = Preview::scrub(Some(warm), moved, 4.5);
        let sample = blaze.sample(moved).unwrap();
        assert_eq!(sample.stage, None);
        assert_eq!(sample.rate(WindowKey::FiveHours), Some(4.5));
        let motion = blaze.motion(WindowKey::Week, moved + Duration::from_secs(2), 100).unwrap();
        // 4.5 points a minute on 5h is 0.75 on the weekly window: one gear down.
        assert_eq!(motion.level, Level::Warm);
        assert!(blaze.motion(WindowKey::FiveHours, moved + HOLD, 100).is_none());
        let restarted = Preview::scrub(Some(blaze), moved + HOLD, 0.6);
        assert_eq!(restarted.start, moved + HOLD);
    }
}
