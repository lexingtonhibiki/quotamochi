//! Pure analytical Signed-Distance-Field (SDF) renderer for QuotaMochi's
//! floating compact Orb.
//!
//! Renders directly into a premultiplied 32-bit little-endian BGRA pixel
//! buffer (`[b, g, r, a]`) suitable for Win32 `UpdateLayeredWindow` with
//! `AC_SRC_ALPHA`, eliminating both GDI 1-bit `CreateEllipticRgn` jagged edges
//! and DWM's square rounded-corner frame halo.
//!
//! Visual invariants (per `quotamochi-ui-physics`):
//! - `72×72` logical canvas = `60px` ceramic/obsidian medallion (`R = 30.0`)
//!   centered inside a `6px` transparent perimeter reserved for soft radial
//!   drop shadow, hover micro-lift, and critical/exhausted ruby aura.
//! - Smooth analytical C1 `smoothstep(-0.5, +0.5, d_px)` anti-aliasing on
//!   every curve across all DPI scales (`100%..=200%`).
//! - 100% visual-semantic unity: the unified round-capped single-gauge ring
//!   strictly reflects the displayed `ratio`. `0%` / `Exhausted` paints ZERO
//!   filled arc pixels and displays a calm recessed ruby track + finite
//!   3-cycle breathing ruby aura that settles to a static ruby halo (`0%`
//!   idle CPU).
//! - Multi-account peripheral awareness: when `pearls.len() > 1`, renders up
//!   to 6 crisp bottom interior orbit micro-pearls along `R = 19.2`, clear of
//!   both the inner subtitle and the outer progress ring.

use std::f32::consts::{PI, TAU};

use egui::{Color32, Context, Id, Shape};

/// Logical canvas diameter (both width and height) of the floating orb.
pub const ORB_CANVAS_LOGICAL: u32 = 72;

/// Radius of the solid ceramic/obsidian medallion inside the `72×72` canvas.
/// Leaves a `6.0px` transparent perimeter on all four sides.
pub const ORB_CORE_RADIUS: f32 = 30.0;

/// Centerline radius of the unified single-gauge progress ring.
pub const ORB_RING_RADIUS: f32 = 25.2;

/// Stroke thickness of the progress ring in logical pixels.
pub const ORB_RING_THICKNESS: f32 = 3.5;

/// Orbit arc radius for bottom interior multi-account micro-pearls.
pub const ORB_PEARL_RADIUS_ARC: f32 = 19.2;

/// Angular spacing between adjacent orbit pearls (`11.5°` in radians).
pub const ORB_PEARL_PITCH_RAD: f32 = 11.5 * PI / 180.0;

/// Maximum number of multi-account status micro-pearls displayed on the orbit.
pub const MAX_ORB_PEARLS: usize = 6;

/// Duration of one breathing cycle for a newly critical/exhausted orb.
pub const CRITICAL_AURA_CYCLE_SECS: f32 = 1.6;

/// Finite cycle count before the critical aura settles to a calm static halo.
pub const CRITICAL_AURA_CYCLES: u32 = 3;

/// Total active breathing duration (`4.8s`), after which zero repaints occur.
pub const CRITICAL_AURA_DURATION_SECS: f32 =
    CRITICAL_AURA_CYCLE_SECS * CRITICAL_AURA_CYCLES as f32;

/// Semantic visual state of the floating orb's unified gauge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrbTone {
    Healthy,
    Low,
    Critical,
    Exhausted,
    Stale,
    Missing,
}

/// One account status micro-pearl on the orb's lower interior orbit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrbPearl {
    pub color: Color32,
    pub active: bool,
    pub stale: bool,
    pub exhausted: bool,
}

impl OrbPearl {
    pub const EMPTY: Self = Self {
        color: Color32::TRANSPARENT,
        active: false,
        stale: false,
        exhausted: false,
    };
}

/// Immutable per-frame visual parameters for [`paint_orb`].
///
/// Stack-allocated and `Copy` (zero per-frame heap allocations).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbParams {
    /// Clamped remaining quota ratio `0.0..=1.0`, matching center `%` 1:1.
    pub ratio: f32,
    /// Semantic gauge state.
    pub tone: OrbTone,
    /// `true` for ceramic Light themes, `false` for obsidian Dark themes.
    pub light: bool,
    /// Theme card/surface fill color.
    pub surface: Color32,
    /// Theme deeper background color for subtle medallion curvature gradient.
    pub background: Color32,
    /// Active gauge arc fill color (healthy / watch / urgent).
    pub accent: Color32,
    /// Semantic critical/ruby color used for exhausted track and alert aura.
    pub critical: Color32,
    /// Theme foreground ink color (used for subtle recessed tracks and hairlines).
    pub ink: Color32,
    /// User-selected surface opacity (`0.0..=1.0`, clamped cleanly).
    pub opacity: f32,
    /// Spring-smoothed hover progress (`0.0..=1.0`, `SpringSpec::ORB_HOVER`).
    pub hover: f32,
    /// Spring-smoothed press/depletion recoil (`-1.0..=1.0`, `SpringSpec::ORB_RECOIL`).
    pub recoil: f32,
    /// Active critical aura breathing factor (`0.0..=1.0` from [`critical_aura_pulse`]).
    /// Must be `0.0` once settled or under `reduce_motion`.
    pub aura_pulse: f32,
    /// Up to [`MAX_ORB_PEARLS`] multi-account status pearls (drawn only if `pearl_count > 1`).
    pub pearls: [OrbPearl; MAX_ORB_PEARLS],
    /// Number of valid entries in `pearls` (`0..=MAX_ORB_PEARLS`).
    pub pearl_count: usize,
}

impl OrbParams {
    /// Populates `pearls` from a slice, clamping to [`MAX_ORB_PEARLS`].
    pub fn with_pearls(mut self, list: &[OrbPearl]) -> Self {
        let count = list.len().min(MAX_ORB_PEARLS);
        self.pearls = [OrbPearl::EMPTY; MAX_ORB_PEARLS];
        self.pearls[..count].copy_from_slice(&list[..count]);
        self.pearl_count = count;
        self
    }

    /// Returns the active slice of orbit pearls.
    pub fn active_pearls(&self) -> &[OrbPearl] {
        let count = self.pearl_count.min(MAX_ORB_PEARLS);
        &self.pearls[..count]
    }
}

/// Pre-laid-out shapes for the Floating Orb's unclipped external hover tooltip
/// overlay, rendered via `quota_win::overlay::LayeredOverlay` using the shared
/// `egui` font atlas (zero duplicate font memory).
#[derive(Clone)]
pub struct OrbTooltip {
    pub size: [f32; 2],
    pub shapes: Vec<Shape>,
}

fn frame_params_id() -> Id {
    Id::new("quotamochi-orb-frame-params")
}

fn tooltip_id() -> Id {
    Id::new("quotamochi-orb-tooltip")
}

/// Records the SDF orb parameters to be rasterized beneath the transparent
/// `egui` typography pass on this frame.
pub fn set_frame_params(ctx: &Context, params: OrbParams) {
    ctx.data_mut(|data| data.insert_temp(frame_params_id(), params));
}

/// Consumes this frame's SDF orb parameters (returns `None` for rectangular HUD
/// and edge-dock frames).
pub fn take_frame_params(ctx: &Context) -> Option<OrbParams> {
    ctx.data_mut(|data| {
        let params = data.get_temp::<OrbParams>(frame_params_id());
        if params.is_some() {
            data.remove::<OrbParams>(frame_params_id());
        }
        params
    })
}

/// Records (or clears) the external hover tooltip shapes for the Floating Orb.
pub fn set_tooltip(ctx: &Context, tooltip: Option<OrbTooltip>) {
    ctx.data_mut(|data| match tooltip {
        Some(tip) => data.insert_temp(tooltip_id(), tip),
        None => data.remove::<OrbTooltip>(tooltip_id()),
    });
}

/// Consumes this frame's Floating Orb hover tooltip overlay shapes.
pub fn take_tooltip(ctx: &Context) -> Option<OrbTooltip> {
    ctx.data_mut(|data| {
        let tip = data.get_temp::<OrbTooltip>(tooltip_id());
        if tip.is_some() {
            data.remove::<OrbTooltip>(tooltip_id());
        }
        tip
    })
}

/// Finite 3-cycle (`4.8s`) breathing envelope for a newly `Critical` or
/// `Exhausted` orb.
///
/// Returns `Some(0.0..=1.0)` while breathing is active, and `None` once
/// `elapsed_secs >= CRITICAL_AURA_DURATION_SECS` so the caller immediately
/// stops requesting repaints and returns to `0.000%` idle CPU with a calm
/// static ruby halo.
pub fn critical_aura_pulse(elapsed_secs: f32) -> Option<f32> {
    if !elapsed_secs.is_finite() || elapsed_secs < 0.0 {
        return Some(0.0);
    }
    if elapsed_secs >= CRITICAL_AURA_DURATION_SECS {
        return None;
    }
    let phase = (elapsed_secs / CRITICAL_AURA_CYCLE_SECS) * TAU;
    Some((0.5 - 0.5 * phase.cos()).clamp(0.0, 1.0))
}

/// Computes the logical `(x, y)` offset relative to the orb center for pearl
/// `index` out of `count` (`1..=MAX_ORB_PEARLS`) along the bottom interior
/// orbit centered at 6 o'clock.
pub fn pearl_position_logical(index: usize, count: usize) -> [f32; 2] {
    let clamped = count.clamp(1, MAX_ORB_PEARLS);
    let idx = index.min(clamped - 1);
    let offset_steps = idx as f32 - (clamped as f32 - 1.0) * 0.5;
    let angle_from_bottom = offset_steps * ORB_PEARL_PITCH_RAD;
    [
        ORB_PEARL_RADIUS_ARC * angle_from_bottom.sin(),
        ORB_PEARL_RADIUS_ARC * angle_from_bottom.cos(),
    ]
}

/// Renders the full floating orb analytically into `pixels` as premultiplied
/// 32-bit little-endian BGRA (`[b, g, r, a]`, `0x0000_0000` outside bounds).
///
/// Reuses `pixels`' existing capacity whenever possible (zero per-frame heap
/// allocation after initial sizing).
pub fn paint_orb(pixels: &mut Vec<u32>, [width, height]: [u32; 2], params: &OrbParams) {
    let len = (width as usize).saturating_mul(height as usize);
    pixels.resize(len, 0);
    if width == 0 || height == 0 {
        return;
    }

    let side = width.min(height) as f32;
    let base_scale = side / ORB_CANVAS_LOGICAL as f32;
    let hover = params.hover.clamp(0.0, 1.0);
    let recoil = params.recoil.clamp(-1.0, 1.0);
    let recoil_scale = (1.0 + recoil * 0.045).clamp(0.92, 1.06);
    let scale = base_scale * recoil_scale;
    if scale <= 1e-4 {
        pixels.fill(0);
        return;
    }
    let inv_scale = 1.0 / scale;

    let cx = width as f32 * 0.5;
    // Hover micro-lift shifts the medallion gently upward inside the 6px margin.
    let cy = height as f32 * 0.5 - hover * 0.85 * base_scale;

    let half_t = ORB_RING_THICKNESS * 0.5;
    let ratio = params.ratio.clamp(0.0, 1.0);
    let has_arc = !matches!(params.tone, OrbTone::Exhausted | OrbTone::Missing) && ratio > 0.0005;
    let full_arc = has_arc && ratio >= 0.9995;
    let sweep = ratio * TAU;
    let (end_x, end_y) = if has_arc && !full_arc {
        (ORB_RING_RADIUS * sweep.sin(), -ORB_RING_RADIUS * sweep.cos())
    } else {
        (0.0, -ORB_RING_RADIUS)
    };
    let show_tip_bead = has_arc
        && !full_arc
        && matches!(params.tone, OrbTone::Healthy)
        && ratio > 0.03
        && ratio < 0.995;

    // Precompute material & semantic RGB triples in 0..1 float range.
    let surface = rgb_f32(params.surface);
    let bg = rgb_f32(params.background);
    let ink = rgb_f32(params.ink);
    let critical = rgb_f32(params.critical);
    let accent_raw = rgb_f32(params.accent);
    let white = [1.0_f32, 1.0, 1.0];
    let black = [0.0_f32, 0.0, 0.0];

    let disc_opacity = params.opacity.clamp(0.25, 1.0);
    let (top_fill, bot_fill) = if params.light {
        (mix3(surface, white, 0.28), mix3(surface, bg, 0.55))
    } else {
        (mix3(surface, white, 0.075), mix3(surface, bg, 0.62))
    };

    // Subtle hairline & inner specular rim keep figure-ground crisp on any wallpaper.
    let is_alert = matches!(params.tone, OrbTone::Critical | OrbTone::Exhausted);
    let hairline_rgb = if is_alert {
        mix3(if params.light { ink } else { white }, critical, 0.42)
    } else if params.light {
        ink
    } else {
        white
    };
    let hairline_alpha = if is_alert {
        if params.light { 0.28 } else { 0.34 }
    } else if params.light {
        0.13 + hover * 0.05
    } else {
        0.14 + hover * 0.06
    };

    // Shadow geometry stays strictly within the 6px perimeter (`<= 35.1px` from center).
    let shadow_dy = 1.45 + hover * 0.45;
    let shadow_inner_r = 28.6;
    let shadow_spread = 4.0 + hover * 0.35;
    let shadow_alpha = if params.light {
        0.16 + hover * 0.04
    } else {
        0.36 + hover * 0.06
    };
    let shadow_rgb = if params.light {
        [0.06, 0.08, 0.12]
    } else {
        black
    };

    // Critical / Exhausted outer ruby aura (calm static halo + finite breathing boost).
    let aura_pulse = if is_alert {
        params.aura_pulse.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let aura_strength = match params.tone {
        OrbTone::Exhausted => {
            let base = if params.light { 0.22 } else { 0.28 };
            base + aura_pulse * 0.26
        }
        OrbTone::Critical => {
            let base = if params.light { 0.14 } else { 0.19 };
            base + aura_pulse * 0.22
        }
        _ => 0.0,
    };
    let aura_spread = 2.8 + aura_pulse * 1.2;

    // Ring track and arc colors.
    let (track_rgb, track_alpha) = match params.tone {
        OrbTone::Exhausted => (
            mix3(if params.light { ink } else { white }, critical, 0.58),
            if params.light { 0.22 } else { 0.24 },
        ),
        OrbTone::Stale => (
            if params.light { ink } else { white },
            if params.light { 0.12 } else { 0.14 },
        ),
        OrbTone::Missing => (
            if params.light { ink } else { white },
            if params.light { 0.18 } else { 0.20 },
        ),
        _ => (
            if params.light { ink } else { white },
            if params.light { 0.085 } else { 0.095 },
        ),
    };

    let arc_base = if matches!(params.tone, OrbTone::Stale) {
        mix3(accent_raw, if params.light { ink } else { white }, 0.35)
    } else {
        accent_raw
    };
    let arc_tail = mix3(arc_base, black, if params.light { 0.12 } else { 0.18 });
    let arc_head = mix3(arc_base, white, 0.10 + hover * 0.07);
    let arc_alpha = if matches!(params.tone, OrbTone::Stale) {
        0.62
    } else {
        1.0
    };

    // Precompute bottom interior orbit pearls on the stack.
    let pearl_slice = params.active_pearls();
    let show_pearls = pearl_slice.len() > 1;
    let mut pearl_cache = [(0.0_f32, 0.0_f32, 0.0_f32, [0.0_f32; 3], false, false); MAX_ORB_PEARLS];
    let pearl_count = if show_pearls { pearl_slice.len() } else { 0 };
    for (idx, pearl) in pearl_slice.iter().take(pearl_count).enumerate() {
        let [px, py] = pearl_position_logical(idx, pearl_count);
        let radius = if pearl.active {
            1.35
        } else if pearl.stale {
            1.15
        } else {
            1.0
        };
        let color = if pearl.exhausted {
            critical
        } else {
            rgb_f32(pearl.color)
        };
        pearl_cache[idx] = (px, py, radius, color, pearl.active, pearl.stale);
    }

    let aa_margin = 1.2 * inv_scale;
    let outer_bound = (ORB_CORE_RADIUS + aura_spread.max(shadow_spread) + shadow_dy + aa_margin)
        .min(ORB_CANVAS_LOGICAL as f32 * 0.5 + 1.0);
    let outer_bound_sq = outer_bound * outer_bound;
    let ring_band_min = ORB_RING_RADIUS - half_t - aa_margin;
    let ring_band_max = ORB_RING_RADIUS + half_t + aa_margin;

    for y in 0..height {
        let ly = (y as f32 + 0.5 - cy) * inv_scale;
        let ly_sq = ly * ly;
        let row_offset = (y as usize) * (width as usize);

        for x in 0..width {
            let lx = (x as f32 + 0.5 - cx) * inv_scale;
            let r_sq = lx * lx + ly_sq;
            if r_sq > outer_bound_sq {
                pixels[row_offset + x as usize] = 0;
                continue;
            }

            let r = r_sq.sqrt();
            let d_core = r - ORB_CORE_RADIUS;
            let mut dst = [0.0_f32; 4];

            // 1. Soft radial drop shadow (outside and smoothly beneath the medallion).
            if d_core > -1.5 * inv_scale {
                let sy = ly - shadow_dy;
                let sr = (lx * lx + sy * sy).sqrt();
                let d_shadow = sr - shadow_inner_r;
                if d_shadow < shadow_spread {
                    let t = (1.0 - (d_shadow.max(0.0) / shadow_spread)).clamp(0.0, 1.0);
                    let falloff = t * t * (3.0 - 2.0 * t);
                    let a = shadow_alpha * falloff * falloff;
                    over(&mut dst, shadow_rgb, a);
                }
            }

            // 2. Critical / Exhausted outer ruby aura (strictly inside 6px perimeter).
            if aura_strength > 0.001 && d_core > -inv_scale && d_core < aura_spread {
                let t = (1.0 - (d_core.max(0.0) / aura_spread)).clamp(0.0, 1.0);
                let falloff = t * t * (3.0 - 2.0 * t);
                over(&mut dst, critical, aura_strength * falloff * falloff);
            }

            // 3. Medallion body, top-down sheen, inner specular rim, and outer hairline.
            let core_cov = aa_coverage(d_core, scale);
            if core_cov > 0.0 {
                // Vertical ceramic/obsidian curvature + gentle upper dome light.
                let v_t = ((ly + ORB_CORE_RADIUS) / (2.0 * ORB_CORE_RADIUS)).clamp(0.0, 1.0);
                let mut body = mix3(top_fill, bot_fill, v_t);

                // Subtle upper dome highlight centered slightly above midpoint.
                let dome_dy = ly + 11.0;
                let dome_r = (lx * lx + dome_dy * dome_dy).sqrt();
                let dome_t = (1.0 - dome_r / 28.0).clamp(0.0, 1.0);
                let dome_boost = dome_t * dome_t
                    * if params.light {
                        0.12 + hover * 0.04
                    } else {
                        0.055 + hover * 0.035
                    };
                body = mix3(body, white, dome_boost);

                over(&mut dst, body, core_cov * disc_opacity);

                // Inner specular rim (`0.75px` inside core radius, top-weighted).
                let d_spec = (r - (ORB_CORE_RADIUS - 0.85)).abs() - 0.42;
                let spec_cov = aa_coverage(d_spec, scale) * core_cov;
                if spec_cov > 0.0 {
                    let top_weight = ((-ly / ORB_CORE_RADIUS) * 0.5 + 0.5).clamp(0.0, 1.0);
                    let top_curve = top_weight * top_weight;
                    let spec_a = if params.light {
                        (0.10 + 0.62 * top_curve) * (1.0 + hover * 0.12)
                    } else {
                        (0.03 + 0.18 * top_curve) * (1.0 + hover * 0.35)
                    };
                    over(&mut dst, white, (spec_cov * spec_a).min(1.0));
                }

                // 4. Unified single-gauge ring (recessed track + round-capped progress arc).
                if r >= ring_band_min && r <= ring_band_max {
                    let d_ring = (r - ORB_RING_RADIUS).abs() - half_t;
                    let track_cov = aa_coverage(d_ring, scale);
                    if track_cov > 0.0 {
                        let mut effective_track_a = track_alpha;
                        match params.tone {
                            OrbTone::Missing => {
                                // 12 crisp angular dashes around the 360° channel.
                                let theta = lx.atan2(-ly).rem_euclid(TAU);
                                let dash_phase = (theta * (12.0 / TAU)).fract();
                                let dash_aa = (1.5 * inv_scale / (ORB_RING_RADIUS * TAU / 12.0))
                                    .clamp(0.01, 0.15);
                                let dash_mask = smoothstep(0.0, dash_aa, dash_phase)
                                    * (1.0 - smoothstep(0.56 - dash_aa, 0.56, dash_phase));
                                effective_track_a *= dash_mask;
                            }
                            OrbTone::Stale => {
                                // Subtle 45° diagonal hatch inside the recessed channel.
                                let stripe = ((lx + ly) * 0.85).rem_euclid(3.2);
                                if stripe < 1.35 {
                                    effective_track_a *= 1.55;
                                }
                            }
                            OrbTone::Exhausted => {
                                // Subtle groove depth on exhausted ruby channel.
                                let outer_bevel = ((r - ORB_RING_RADIUS) / half_t).clamp(-1.0, 1.0);
                                effective_track_a *= 1.0 + outer_bevel * 0.14;
                            }
                            _ => {
                                // Soft instrument groove bevel (top outer rim slightly shaded).
                                let groove = ((r - ORB_RING_RADIUS) / half_t).clamp(-1.0, 1.0);
                                effective_track_a *= 1.0 + groove * 0.12;
                            }
                        }
                        over(&mut dst, track_rgb, track_cov * effective_track_a);
                    }

                    // Active round-capped sweep arc (strictly skipped for 0%/Exhausted/Missing).
                    if has_arc {
                        let (d_arc, t_along) = if full_arc {
                            let theta = lx.atan2(-ly).rem_euclid(TAU);
                            // Seamless top-weighted sheen so 100% full rings have zero 12-o'clock seam.
                            ((r - ORB_RING_RADIUS).abs() - half_t, 0.5 + 0.5 * theta.cos())
                        } else {
                            let theta = lx.atan2(-ly).rem_euclid(TAU);
                            if theta <= sweep {
                                ((r - ORB_RING_RADIUS).abs() - half_t, (theta / sweep).clamp(0.0, 1.0))
                            } else {
                                let d0 = lx.hypot(ly + ORB_RING_RADIUS);
                                let d1 = (lx - end_x).hypot(ly - end_y);
                                let d_end = d0.min(d1) - half_t;
                                let along = if d1 < d0 { 1.0 } else { 0.0 };
                                (d_end, along)
                            }
                        };

                        let arc_cov = aa_coverage(d_arc, scale);
                        if arc_cov > 0.0 {
                            let mut arc_col = mix3(arc_tail, arc_head, t_along);
                            // Crown tubular highlight along ring centerline.
                            let crown = (1.0 - ((r - ORB_RING_RADIUS).abs() / half_t).clamp(0.0, 1.0)).powi(2);
                            arc_col = mix3(arc_col, white, crown * if params.light { 0.14 } else { 0.18 });
                            over(&mut dst, arc_col, arc_cov * arc_alpha);
                        }

                        // Leading-edge specular watch-crown glint when healthy.
                        if show_tip_bead {
                            let d_tip = (lx - end_x).hypot(ly - end_y) - 0.95;
                            let tip_cov = aa_coverage(d_tip, scale);
                            if tip_cov > 0.0 {
                                let tip_a = if params.light { 0.48 } else { 0.62 };
                                over(&mut dst, white, tip_cov * tip_a);
                            }
                        }
                    }
                }

                // 5. Bottom interior orbit micro-pearls (multi-account peripheral dots).
                if show_pearls && ly > 12.0 {
                    for &(px, py, pr, pcol, active, stale) in &pearl_cache[..pearl_count] {
                        let dist = (lx - px).hypot(ly - py);
                        if dist > pr + 1.5 + aa_margin {
                            continue;
                        }
                        if active {
                            // Subtle surrounding ring distinguishes the currently displayed account.
                            let halo_cov = aa_coverage((dist - (pr + 0.65)).abs() - 0.25, scale);
                            if halo_cov > 0.0 {
                                let halo_col = if params.light { ink } else { white };
                                over(&mut dst, halo_col, halo_cov * 0.26);
                            }
                        }
                        if stale {
                            // Hollow ring for stale account status.
                            let ring_d = (dist - (pr - 0.25)).abs() - 0.30;
                            let cov = aa_coverage(ring_d, scale);
                            if cov > 0.0 {
                                over(&mut dst, pcol, cov * 0.78);
                            }
                        } else {
                            let cov = aa_coverage(dist - pr, scale);
                            if cov > 0.0 {
                                let alpha = if active { 0.96 } else { 0.76 };
                                over(&mut dst, pcol, cov * alpha);
                            }
                        }
                    }
                }
            }

            // 6. Outer `1.0px` defining hairline along `ORB_CORE_RADIUS`.
            let d_hairline = (r - (ORB_CORE_RADIUS - 0.25)).abs() - 0.48;
            let hairline_cov = aa_coverage(d_hairline, scale);
            if hairline_cov > 0.0 {
                over(&mut dst, hairline_rgb, hairline_cov * hairline_alpha);
            }

            pixels[row_offset + x as usize] = pack_premultiplied_bgra(dst);
        }
    }
}

/// Composites a premultiplied BGRA source overlay (e.g. `SoftwarePainter::paint_transparent`
/// typography pass) onto a premultiplied BGRA destination buffer using exact
/// Porter-Duff `source-over`.
pub fn composite_over(dst: &mut [u32], src: &[u32]) {
    for (d, &s) in dst.iter_mut().zip(src.iter()) {
        if s == 0 {
            continue;
        }
        let [sb, sg, sr, sa] = s.to_le_bytes();
        if sa == 255 || *d == 0 {
            *d = s;
            continue;
        }
        let [db, dg, dr, da] = d.to_le_bytes();
        let inv_a = 255 - u32::from(sa);
        let out_a = (u32::from(sa) + (u32::from(da) * inv_a + 127) / 255).min(255) as u8;
        let out_r = (u32::from(sr) + (u32::from(dr) * inv_a + 127) / 255).min(u32::from(out_a)) as u8;
        let out_g = (u32::from(sg) + (u32::from(dg) * inv_a + 127) / 255).min(u32::from(out_a)) as u8;
        let out_b = (u32::from(sb) + (u32::from(db) * inv_a + 127) / 255).min(u32::from(out_a)) as u8;
        *d = u32::from_le_bytes([out_b, out_g, out_r, out_a]);
    }
}

#[inline(always)]
fn aa_coverage(dist_logical: f32, scale: f32) -> f32 {
    let t = (0.5 - dist_logical * scale).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline(always)]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let denom = (edge1 - edge0).max(1e-6);
    let t = ((x - edge0) / denom).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline(always)]
fn rgb_f32(color: Color32) -> [f32; 3] {
    [
        f32::from(color.r()) * (1.0 / 255.0),
        f32::from(color.g()) * (1.0 / 255.0),
        f32::from(color.b()) * (1.0 / 255.0),
    ]
}

#[inline(always)]
fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline(always)]
fn over(dst: &mut [f32; 4], rgb: [f32; 3], alpha: f32) {
    if alpha <= 0.0001 {
        return;
    }
    let a = alpha.min(1.0);
    let inv = 1.0 - a;
    dst[0] = rgb[0] * a + dst[0] * inv;
    dst[1] = rgb[1] * a + dst[1] * inv;
    dst[2] = rgb[2] * a + dst[2] * inv;
    dst[3] = a + dst[3] * inv;
}

#[inline(always)]
fn pack_premultiplied_bgra(dst: [f32; 4]) -> u32 {
    let a = (dst[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    if a == 0 {
        return 0;
    }
    let r = ((dst[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8).min(a);
    let g = ((dst[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8).min(a);
    let b = ((dst[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8).min(a);
    u32::from_le_bytes([b, g, r, a])
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn sample_params(light: bool, ratio: f32, tone: OrbTone) -> OrbParams {
        OrbParams {
            ratio,
            tone,
            light,
            surface: if light {
                Color32::from_rgb(0xFF, 0xFF, 0xFF)
            } else {
                Color32::from_rgb(0x1D, 0x23, 0x2F)
            },
            background: if light {
                Color32::from_rgb(0xF6, 0xF4, 0xEF)
            } else {
                Color32::from_rgb(0x13, 0x17, 0x1F)
            },
            accent: Color32::from_rgb(0x12, 0xB8, 0x86),
            critical: Color32::from_rgb(0xE0, 0x3E, 0x45),
            ink: if light {
                Color32::from_rgb(0x1C, 0x1E, 0x24)
            } else {
                Color32::from_rgb(0xEC, 0xEE, 0xF2)
            },
            opacity: 1.0,
            hover: 0.0,
            recoil: 0.0,
            aura_pulse: 0.0,
            pearls: [OrbPearl::EMPTY; MAX_ORB_PEARLS],
            pearl_count: 0,
        }
    }

    fn pixel_at(pixels: &[u32], side: u32, lx: f32, ly: f32) -> [u8; 4] {
        let scale = side as f32 / ORB_CANVAS_LOGICAL as f32;
        let x = ((side as f32 * 0.5 + lx * scale).floor() as u32).min(side - 1);
        let y = ((side as f32 * 0.5 + ly * scale).floor() as u32).min(side - 1);
        pixels[(y * side + x) as usize].to_le_bytes()
    }

    #[test]
    fn transparent_corners_smooth_aa_edge_and_strict_premultiplied_bgra() {
        let mut pixels = Vec::new();
        for light in [true, false] {
            for side in [72_u32, 108] {
                let params = sample_params(light, 0.75, OrbTone::Healthy);
                paint_orb(&mut pixels, [side, side], &params);
                assert_eq!(pixels.len(), (side * side) as usize);

                // All 4 corners strictly transparent (zero square halo).
                let w = side as usize;
                let h = side as usize;
                assert_eq!(pixels[0], 0);
                assert_eq!(pixels[w - 1], 0);
                assert_eq!(pixels[(h - 1) * w], 0);
                assert_eq!(pixels[h * w - 1], 0);

                // All 4 perimeter border edges stay fully transparent (no hard clip).
                for x in 0..w {
                    assert_eq!(pixels[x].to_le_bytes()[3], 0, "top edge clipped at x={x}");
                    assert_eq!(
                        pixels[(h - 1) * w + x].to_le_bytes()[3],
                        0,
                        "bottom edge clipped at x={x}"
                    );
                }
                for y in 0..h {
                    assert_eq!(pixels[y * w].to_le_bytes()[3], 0, "left edge clipped at y={y}");
                    assert_eq!(
                        pixels[y * w + (w - 1)].to_le_bytes()[3],
                        0,
                        "right edge clipped at y={y}"
                    );
                }

                // Center is opaque.
                let center = pixel_at(&pixels, side, 0.0, 0.0);
                assert_eq!(center[3], 255);

                // Smooth AA transition exists (many intermediate alpha values) AND
                // every single pixel satisfies Win32 premultiplied BGRA invariant.
                let mut partial_alpha = 0usize;
                for &px in &pixels {
                    let [b, g, r, a] = px.to_le_bytes();
                    assert!(
                        r <= a && g <= a && b <= a,
                        "non-premultiplied pixel detected: bgra={:?}",
                        [b, g, r, a]
                    );
                    if a > 0 && a < 255 {
                        partial_alpha += 1;
                    }
                }
                assert!(
                    partial_alpha > (side as usize) * 2,
                    "expected smooth AA perimeter + shadow transition, got {partial_alpha} pixels"
                );
            }
        }

        // Simultaneous peak hover + peak breathing aura + positive recoil must never clip border.
        let mut stress = sample_params(false, 1.0, OrbTone::Critical);
        stress.hover = 1.0;
        stress.aura_pulse = 1.0;
        stress.recoil = 0.25;
        paint_orb(&mut pixels, [108, 108], &stress);
        for i in 0..108 {
            assert_eq!(pixels[i].to_le_bytes()[3], 0, "stress top edge clipped at x={i}");
            assert_eq!(pixels[107 * 108 + i].to_le_bytes()[3], 0, "stress bottom edge clipped at x={i}");
            assert_eq!(pixels[i * 108].to_le_bytes()[3], 0, "stress left edge clipped at y={i}");
            assert_eq!(pixels[i * 108 + 107].to_le_bytes()[3], 0, "stress right edge clipped at y={i}");
        }
    }

    #[test]
    fn exhausted_zero_percent_paints_zero_green_arc_pixels() {
        let mut pixels = Vec::new();
        // Deliberately supply a vivid green accent to prove 0%/Exhausted NEVER paints it.
        let mut params = sample_params(true, 0.0, OrbTone::Exhausted);
        params.accent = Color32::from_rgb(0x00, 0xE6, 0x64);
        paint_orb(&mut pixels, [108, 108], &params);

        // Sample 36 points around the progress ring: none may show dominant green.
        for step in 0..36 {
            let theta = (step as f32 / 36.0) * TAU;
            let lx = ORB_RING_RADIUS * theta.sin();
            let ly = -ORB_RING_RADIUS * theta.cos();
            let [b, g, r, a] = pixel_at(&pixels, 108, lx, ly);
            assert_eq!(a, 255);
            assert!(
                r >= g,
                "0% Exhausted ring leaked green arc at step {step}: r={r}, g={g}, b={b}"
            );
        }

        // Also check ruby outer aura is present just outside core radius (`r = 31.0`).
        let [b, g, r, a] = pixel_at(&pixels, 108, 31.0, 0.0);
        assert!(a > 0, "expected calm static ruby aura outside exhausted core");
        assert!(r > g && r > b, "expected ruby aura tint, got rgb=({r},{g},{b})");
    }

    #[test]
    fn sixty_four_percent_arc_sweeps_clockwise_from_twelve_oclock() {
        let mut pixels = Vec::new();
        let params = sample_params(false, 0.64, OrbTone::Healthy);
        paint_orb(&mut pixels, [108, 108], &params);

        // 3 o'clock (25%) and 6 o'clock (50%) are INSIDE the 64% sweep -> strong emerald green.
        for (label, lx, ly) in [
            ("3 o'clock", ORB_RING_RADIUS, 0.0),
            ("6 o'clock", 0.0, ORB_RING_RADIUS),
        ] {
            let [_b, g, r, _a] = pixel_at(&pixels, 108, lx, ly);
            assert!(
                g > r + 60,
                "{label} should carry emerald fill at 64%, got r={r}, g={g}"
            );
        }

        // 9 o'clock (75%) and 11 o'clock (92%) are OUTSIDE the 64% sweep -> neutral track only.
        for (label, lx, ly) in [
            ("9 o'clock", -ORB_RING_RADIUS, 0.0),
            ("11 o'clock", -ORB_RING_RADIUS * 0.5, -ORB_RING_RADIUS * 0.866),
        ] {
            let [_b, g, r, _a] = pixel_at(&pixels, 108, lx, ly);
            assert!(
                (g as i32 - r as i32).abs() < 25,
                "{label} should remain neutral track at 64%, got r={r}, g={g}"
            );
        }
    }

    #[test]
    fn missing_tone_renders_dashed_track_with_zero_solid_fill() {
        let mut pixels = Vec::new();
        let mut params = sample_params(false, 0.80, OrbTone::Missing);
        params.accent = Color32::from_rgb(0x00, 0xF0, 0x50);
        paint_orb(&mut pixels, [108, 108], &params);

        for step in 0..24 {
            let theta = (step as f32 / 24.0) * TAU;
            let [_b, g, r, _a] = pixel_at(
                &pixels,
                108,
                ORB_RING_RADIUS * theta.sin(),
                -ORB_RING_RADIUS * theta.cos(),
            );
            assert!(
                (g as i32 - r as i32).abs() < 25,
                "Missing tone must never paint colored arc fill at step {step}"
            );
        }
    }

    #[test]
    fn multi_account_pearls_sit_inside_inner_dial_and_clear_of_ring_and_subtitle() {
        let inner_ring_edge = ORB_RING_RADIUS - ORB_RING_THICKNESS * 0.5;
        for count in 2..=MAX_ORB_PEARLS {
            for idx in 0..count {
                let [px, py] = pearl_position_logical(idx, count);
                let dist = px.hypot(py);
                assert!((dist - ORB_PEARL_RADIUS_ARC).abs() < 0.01);
                assert!(
                    dist + 1.5 < inner_ring_edge,
                    "pearl ({idx}/{count}) collides with progress ring"
                );
                assert!(
                    py > 15.5,
                    "pearl ({idx}/{count}) at y={py} risks overlapping center subtitle"
                );
            }
        }

        // Verify rendering paints bright pearls when count > 1 and omits them when count <= 1.
        let mut single_px = Vec::new();
        let mut multi_px = Vec::new();
        let single_pearl = [OrbPearl {
            color: Color32::from_rgb(0xFF, 0x40, 0x40),
            active: true,
            stale: false,
            exhausted: false,
        }];
        let three_pearls = [
            OrbPearl {
                color: Color32::from_rgb(0x34, 0xC9, 0xAA),
                active: false,
                stale: false,
                exhausted: false,
            },
            OrbPearl {
                color: Color32::from_rgb(0xFF, 0x3B, 0x42),
                active: true,
                stale: false,
                exhausted: true,
            },
            OrbPearl {
                color: Color32::from_rgb(0xF2, 0xA3, 0x3A),
                active: false,
                stale: true,
                exhausted: false,
            },
        ];

        let p_base = sample_params(false, 0.5, OrbTone::Healthy);
        let p_single = p_base.with_pearls(&single_pearl);
        let p_multi = p_base.with_pearls(&three_pearls);

        let mut base_px = Vec::new();
        paint_orb(&mut base_px, [108, 108], &p_base);
        paint_orb(&mut single_px, [108, 108], &p_single);
        paint_orb(&mut multi_px, [108, 108], &p_multi);

        assert_eq!(base_px, single_px, "single account must not clutter orb with 1 pearl");
        assert_ne!(base_px, multi_px, "multi-account orb must render bottom orbit pearls");

        // Center pearl (index 1 of 3) is at (0, +19.2) and vividly red.
        let [_b, g, r, _a] = pixel_at(&multi_px, 108, 0.0, ORB_PEARL_RADIUS_ARC);
        assert!(r > g + 80, "center active exhausted pearl should be ruby red: r={r}, g={g}");
    }

    #[test]
    fn critical_aura_pulse_completes_three_cycles_and_terminates_cleanly() {
        assert_eq!(critical_aura_pulse(0.0), Some(0.0));
        // Peaks at half-cycles: 0.8s, 2.4s, 4.0s.
        for peak_t in [0.8_f32, 2.4, 4.0] {
            let v = critical_aura_pulse(peak_t).expect("should still be pulsing");
            assert!((v - 1.0).abs() < 1e-4, "expected peak 1.0 at t={peak_t}, got {v}");
        }
        // Troughs at whole cycles: 1.6s, 3.2s.
        for trough_t in [1.6_f32, 3.2] {
            let v = critical_aura_pulse(trough_t).expect("should still be pulsing");
            assert!(v < 1e-4, "expected trough 0.0 at t={trough_t}, got {v}");
        }
        // Terminates cleanly at 4.8s so event loop sleeps at 0% idle CPU.
        assert_eq!(critical_aura_pulse(CRITICAL_AURA_DURATION_SECS), None);
        assert_eq!(critical_aura_pulse(10.0), None);
    }

    #[test]
    fn composite_over_blends_premultiplied_typography_onto_orb() {
        let mut dst = vec![
            u32::from_le_bytes([40, 40, 40, 255]),
            0,
            u32::from_le_bytes([100, 100, 100, 200]),
        ];
        // Half-alpha pure white glyph pixel (premultiplied: r=g=b=a=128) + opaque glyph + transparent.
        let src = vec![
            u32::from_le_bytes([128, 128, 128, 128]),
            u32::from_le_bytes([255, 255, 255, 255]),
            0,
        ];
        composite_over(&mut dst, &src);
        assert_eq!(dst[0].to_le_bytes(), [148, 148, 148, 255]);
        assert_eq!(dst[1].to_le_bytes(), [255, 255, 255, 255]);
        assert_eq!(dst[2].to_le_bytes(), [100, 100, 100, 200]);
    }

    #[test]
    fn orb_renders_108x108_within_budget() {
        let mut pixels = Vec::with_capacity(108 * 108);
        let pearls = [
            OrbPearl {
                color: Color32::from_rgb(0x34, 0xC9, 0xAA),
                active: true,
                stale: false,
                exhausted: false,
            },
            OrbPearl {
                color: Color32::from_rgb(0xF2, 0xA3, 0x3A),
                active: false,
                stale: false,
                exhausted: false,
            },
            OrbPearl {
                color: Color32::from_rgb(0xE0, 0x3E, 0x45),
                active: false,
                stale: false,
                exhausted: true,
            },
        ];
        let params = sample_params(true, 0.64, OrbTone::Healthy).with_pearls(&pearls);

        // Warm up buffer once.
        paint_orb(&mut pixels, [108, 108], &params);
        let cap_before = pixels.capacity();

        let runs = 20u32;
        let start = Instant::now();
        for _ in 0..runs {
            paint_orb(&mut pixels, [108, 108], &params);
        }
        let avg_ms = start.elapsed().as_secs_f64() * 1000.0 / f64::from(runs);
        assert_eq!(
            pixels.capacity(),
            cap_before,
            "paint_orb must not reallocate once buffer is sized"
        );
        let budget_ms = if cfg!(debug_assertions) { 15.0 } else { 0.5 };
        assert!(
            avg_ms < budget_ms,
            "108x108 orb took {avg_ms:.3}ms (budget {budget_ms:.1}ms)"
        );
    }
}
