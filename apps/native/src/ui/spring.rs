//! Closed-form analytical damped harmonic oscillator springs for QuotaMochi's
//! native floating HUD.
//!
//! Design invariants (per `quotamochi-ui-physics`):
//! - Hard damping floor `zeta >= 0.72` (never cartoonish rubber wobble).
//! - Exact analytical integration for underdamped, critically damped, and
//!   overdamped regimes with `dt` clamped to `[0.0, 0.05]` so software
//!   rasterizer stalls can never destabilize a spring.
//! - Continuous velocity preservation on mid-flight target changes.
//! - Hard equilibrium sleep gate: once `|x - target| <= pos_eps` and
//!   `|v| <= vel_eps`, the spring snaps cleanly to `target`, zeros velocity,
//!   and returns `false` so the native event loop emits zero idle repaints
//!   (`0.000%` idle CPU).
//! - First-class `reduce_motion` parity: snaps immediately and ignores
//!   impulses whenever reduced motion is active.

/// Hard minimum damping ratio allowed anywhere in QuotaMochi's HUD motion.
pub const MIN_ZETA: f32 = 0.72;

/// Maximum per-step elapsed time in seconds (50 ms) to guard against frame
/// hitches or sleep/resume jumps.
pub const MAX_DT: f32 = 0.05;

const CRITICAL_BAND: f32 = 0.001;

/// Physical parameters and equilibrium rest thresholds for a 1D spring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringSpec {
    /// Undamped angular frequency `omega = sqrt(k)` in rad/s.
    pub omega: f32,
    /// Damping ratio `zeta = c / (2 * sqrt(k))`. Clamped to `>= MIN_ZETA` at runtime.
    pub zeta: f32,
    /// Position tolerance at which the equilibrium gate snaps to target.
    pub pos_eps: f32,
    /// Velocity tolerance (units/s) required alongside `pos_eps` to sleep.
    pub vel_eps: f32,
}

#[allow(dead_code)]
impl SpringSpec {
    /// Floating orb gauge sweep (`0..=100` percentage scale).
    /// Organic cushion with subtle settle (~0.35 s).
    pub const ORB_GAUGE: Self = Self::new(16.0, 0.86, 0.05, 0.10);

    /// Floating orb hover lift and specular sheen (`0..=1` normalized scale).
    /// Crisp, immediate tactile response (~0.24 s).
    pub const ORB_HOVER: Self = Self::new(24.0, 0.82, 0.002, 0.01);

    /// Floating orb press / depletion impulse recoil (`-1..=1` normalized scale).
    /// Subtle physical return (~0.26 s), still strictly above `MIN_ZETA`.
    pub const ORB_RECOIL: Self = Self::new(22.0, 0.78, 0.005, 0.02);

    /// Edge-dock morph and collapse/expand window motion (logical pixels).
    pub const DOCK_SPRING: Self = Self::new(20.0, 0.88, 0.40, 1.00);

    /// Magnetic edge/corner release snap (logical pixels).
    pub const MAGNETIC_SNAP: Self = Self::new(22.0, 0.90, 0.50, 1.00);

    /// Critically damped snappy HUD settle (`k = 500, c = 44.72`, zero overshoot).
    pub const CRITICAL_SNAPPY: Self = Self::new(22.360_68, 1.0, 0.05, 0.10);

    /// Critically damped calm panel settle (`k = 320, c = 35.78`, zero overshoot).
    pub const CALM_PANEL: Self = Self::new(17.888_544, 1.0, 0.20, 0.50);

    pub const fn new(omega: f32, zeta: f32, pos_eps: f32, vel_eps: f32) -> Self {
        Self {
            omega,
            zeta,
            pos_eps,
            vel_eps,
        }
    }

    /// Construct a spring specification from classical stiffness `k` and
    /// damping `c` (`m = 1`).
    pub fn from_stiffness_damping(k: f32, c: f32, pos_eps: f32, vel_eps: f32) -> Self {
        let omega = k.max(0.01).sqrt();
        let zeta = (c / (2.0 * omega)).max(MIN_ZETA);
        Self {
            omega,
            zeta,
            pos_eps: pos_eps.max(1e-6),
            vel_eps: vel_eps.max(1e-6),
        }
    }

    pub fn effective_omega(self) -> f32 {
        if self.omega.is_finite() && self.omega > 0.01 {
            self.omega
        } else {
            16.0
        }
    }

    pub fn effective_zeta(self) -> f32 {
        if self.zeta.is_finite() {
            self.zeta.max(MIN_ZETA)
        } else {
            1.0
        }
    }

    pub fn stiffness(self) -> f32 {
        let w = self.effective_omega();
        w * w
    }

    pub fn damping(self) -> f32 {
        2.0 * self.effective_zeta() * self.effective_omega()
    }
}

/// 1D closed-form damped harmonic oscillator with zero-idle-CPU sleep gating.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    value: f32,
    velocity: f32,
    target: f32,
    spec: SpringSpec,
    active: bool,
}

#[allow(dead_code)]
impl Spring {
    /// Creates a settled spring already at rest on `initial`.
    pub const fn new(initial: f32, spec: SpringSpec) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            spec,
            active: false,
        }
    }

    pub const fn value(&self) -> f32 {
        self.value
    }

    pub const fn velocity(&self) -> f32 {
        self.velocity
    }

    pub const fn target(&self) -> f32 {
        self.target
    }

    pub const fn spec(&self) -> SpringSpec {
        self.spec
    }

    pub const fn is_active(&self) -> bool {
        self.active
    }

    pub const fn is_settled(&self) -> bool {
        !self.active
    }

    /// Updates spring dynamics while preserving current position and velocity.
    pub fn set_spec(&mut self, spec: SpringSpec) {
        self.spec = spec;
    }

    /// Sets a new target without resetting current position or velocity.
    ///
    /// When `reduce_motion` is true, snaps immediately and stays asleep.
    /// Sub-epsilon target noise while already at rest is snapped silently
    /// without waking the animation loop.
    pub fn set_target(&mut self, target: f32, reduce_motion: bool) {
        if !target.is_finite() {
            return;
        }
        if reduce_motion {
            self.snap(target);
            return;
        }
        if (target - self.value).abs() <= self.spec.pos_eps
            && self.velocity.abs() <= self.spec.vel_eps
        {
            self.snap(target);
            return;
        }
        self.target = target;
        self.active = true;
    }

    /// Injects an instantaneous velocity impulse (e.g., press/depletion recoil).
    /// Ignored when `reduce_motion` is true or the impulse is negligible.
    pub fn impulse(&mut self, delta_velocity: f32, reduce_motion: bool) {
        if reduce_motion || !delta_velocity.is_finite() {
            return;
        }
        if delta_velocity.abs() <= self.spec.vel_eps * 0.25 && !self.active {
            return;
        }
        self.velocity += delta_velocity;
        self.active = true;
    }

    /// Immediately teleports the spring to `value` with zero velocity and
    /// enters the sleeping state.
    pub fn snap(&mut self, value: f32) {
        if !value.is_finite() {
            return;
        }
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
        self.active = false;
    }

    /// Advances the spring analytically by `dt_secs` (clamped to `[0, MAX_DT]`).
    ///
    /// Returns `true` ONLY while the spring is still in motion and requires
    /// another frame; returns `false` the instant equilibrium is reached.
    pub fn step(&mut self, dt_secs: f32, reduce_motion: bool) -> bool {
        if !self.active {
            return false;
        }
        if reduce_motion {
            self.snap(self.target);
            return false;
        }

        let u0 = self.value - self.target;
        let v0 = self.velocity;
        if !u0.is_finite() || !v0.is_finite() {
            self.snap(self.target);
            return false;
        }
        if u0.abs() <= self.spec.pos_eps && v0.abs() <= self.spec.vel_eps {
            self.snap(self.target);
            return false;
        }
        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            return true;
        }

        let dt = dt_secs.clamp(0.0, MAX_DT);
        let omega = self.spec.effective_omega();
        let zeta = self.spec.effective_zeta();
        let (u1, v1) = solve_analytical(u0, v0, omega, zeta, dt);

        if !u1.is_finite() || !v1.is_finite() {
            self.snap(self.target);
            return false;
        }
        if u1.abs() <= self.spec.pos_eps && v1.abs() <= self.spec.vel_eps {
            self.value = self.target;
            self.velocity = 0.0;
            self.active = false;
            return false;
        }

        self.value = self.target + u1;
        self.velocity = v1;
        true
    }
}

/// Exact closed-form step of `u'' + 2*zeta*omega*u' + omega^2*u = 0`.
#[inline]
fn solve_analytical(u0: f32, v0: f32, omega: f32, zeta: f32, dt: f32) -> (f32, f32) {
    if (zeta - 1.0).abs() <= CRITICAL_BAND {
        // Critically damped: u(t) = (u0 + (v0 + w*u0)*t) * e^(-w*t)
        let exp = (-omega * dt).exp();
        let b = v0 + omega * u0;
        let u1 = (u0 + b * dt) * exp;
        let v1 = (v0 - omega * b * dt) * exp;
        (u1, v1)
    } else if zeta < 1.0 {
        // Underdamped (with zeta >= MIN_ZETA = 0.72):
        // u(t) = e^(-a*t) * (u0*cos(wd*t) + ((v0 + a*u0)/wd)*sin(wd*t))
        let alpha = zeta * omega;
        let omega_d = omega * (1.0 - zeta * zeta).sqrt();
        let exp = (-alpha * dt).exp();
        let (sin, cos) = (omega_d * dt).sin_cos();
        let b = (v0 + alpha * u0) / omega_d;
        let u1 = exp * (u0 * cos + b * sin);
        let v_sin = (omega * omega * u0 + alpha * v0) / omega_d;
        let v1 = exp * (v0 * cos - v_sin * sin);
        (u1, v1)
    } else {
        // Overdamped: u(t) = c1*e^(r1*t) + c2*e^(r2*t)
        let gamma = omega * (zeta * zeta - 1.0).sqrt();
        let r1 = -zeta * omega + gamma;
        let r2 = -zeta * omega - gamma;
        let inv_2g = 0.5 / gamma;
        let c1 = (v0 - r2 * u0) * inv_2g;
        let c2 = (r1 * u0 - v0) * inv_2g;
        let e1 = (r1 * dt).exp();
        let e2 = (r2 * dt).exp();
        let u1 = c1 * e1 + c2 * e2;
        let v1 = c1 * r1 * e1 + c2 * r2 * e2;
        (u1, v1)
    }
}

/// 2D coordinate spring (`[x, y]`) sharing one `SpringSpec`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring2 {
    pub x: Spring,
    pub y: Spring,
}

#[allow(dead_code)]
impl Spring2 {
    pub const fn new(initial: [f32; 2], spec: SpringSpec) -> Self {
        Self {
            x: Spring::new(initial[0], spec),
            y: Spring::new(initial[1], spec),
        }
    }

    pub const fn value(&self) -> [f32; 2] {
        [self.x.value(), self.y.value()]
    }

    pub const fn velocity(&self) -> [f32; 2] {
        [self.x.velocity(), self.y.velocity()]
    }

    pub const fn target(&self) -> [f32; 2] {
        [self.x.target(), self.y.target()]
    }

    pub const fn is_active(&self) -> bool {
        self.x.is_active() || self.y.is_active()
    }

    pub const fn is_settled(&self) -> bool {
        !self.is_active()
    }

    pub fn set_target(&mut self, target: [f32; 2], reduce_motion: bool) {
        self.x.set_target(target[0], reduce_motion);
        self.y.set_target(target[1], reduce_motion);
    }

    pub fn impulse(&mut self, delta_velocity: [f32; 2], reduce_motion: bool) {
        self.x.impulse(delta_velocity[0], reduce_motion);
        self.y.impulse(delta_velocity[1], reduce_motion);
    }

    pub fn snap(&mut self, value: [f32; 2]) {
        self.x.snap(value[0]);
        self.y.snap(value[1]);
    }

    /// Advances both axes and returns `true` iff at least one axis is still moving.
    pub fn step(&mut self, dt_secs: f32, reduce_motion: bool) -> bool {
        let ax = self.x.step(dt_secs, reduce_motion);
        let ay = self.y.step(dt_secs, reduce_motion);
        ax || ay
    }
}

/// 4D window-bounds spring (`[x, y, width, height]`) for dock morphs and
/// magnetic edge snaps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectSpring {
    pub x: Spring,
    pub y: Spring,
    pub w: Spring,
    pub h: Spring,
}

#[allow(dead_code)]
impl RectSpring {
    pub const fn new(initial: [f32; 4], spec: SpringSpec) -> Self {
        Self {
            x: Spring::new(initial[0], spec),
            y: Spring::new(initial[1], spec),
            w: Spring::new(initial[2], spec),
            h: Spring::new(initial[3], spec),
        }
    }

    pub const fn value(&self) -> [f32; 4] {
        [self.x.value(), self.y.value(), self.w.value(), self.h.value()]
    }

    pub const fn target(&self) -> [f32; 4] {
        [
            self.x.target(),
            self.y.target(),
            self.w.target(),
            self.h.target(),
        ]
    }

    pub const fn is_active(&self) -> bool {
        self.x.is_active() || self.y.is_active() || self.w.is_active() || self.h.is_active()
    }

    pub const fn is_settled(&self) -> bool {
        !self.is_active()
    }

    pub fn set_target(&mut self, target: [f32; 4], reduce_motion: bool) {
        self.x.set_target(target[0], reduce_motion);
        self.y.set_target(target[1], reduce_motion);
        self.w.set_target(target[2], reduce_motion);
        self.h.set_target(target[3], reduce_motion);
    }

    pub fn snap(&mut self, value: [f32; 4]) {
        self.x.snap(value[0]);
        self.y.snap(value[1]);
        self.w.snap(value[2]);
        self.h.snap(value[3]);
    }

    /// Advances all four channels and returns `true` while any channel moves.
    pub fn step(&mut self, dt_secs: f32, reduce_motion: bool) -> bool {
        let ax = self.x.step(dt_secs, reduce_motion);
        let ay = self.y.step(dt_secs, reduce_motion);
        let aw = self.w.step(dt_secs, reduce_motion);
        let ah = self.h.step(dt_secs, reduce_motion);
        ax || ay || aw || ah
    }

    /// Rounds the current bounds to integer Win32 window coordinates,
    /// clamping width and height to at least `1` pixel.
    pub fn as_i32_bounds(&self) -> (i32, i32, u32, u32) {
        (
            self.x.value().round() as i32,
            self.y.value().round() as i32,
            self.w.value().round().max(1.0) as u32,
            self.h.value().round().max(1.0) as u32,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME_60HZ: f32 = 1.0 / 60.0;

    #[test]
    fn all_presets_obey_hard_damping_floor_and_settle_finitely() {
        let presets = [
            ("ORB_GAUGE", SpringSpec::ORB_GAUGE, 0.0_f32, 64.0_f32),
            ("ORB_HOVER", SpringSpec::ORB_HOVER, 0.0, 1.0),
            ("ORB_RECOIL", SpringSpec::ORB_RECOIL, 0.0, 1.0),
            ("DOCK_SPRING", SpringSpec::DOCK_SPRING, 0.0, 252.0),
            ("MAGNETIC_SNAP", SpringSpec::MAGNETIC_SNAP, 0.0, 120.0),
            ("CRITICAL_SNAPPY", SpringSpec::CRITICAL_SNAPPY, 0.0, 100.0),
            ("CALM_PANEL", SpringSpec::CALM_PANEL, 0.0, 200.0),
        ];

        for (name, spec, start, end) in presets {
            assert!(
                spec.zeta >= MIN_ZETA,
                "preset {name} violates hard damping floor: zeta={}",
                spec.zeta
            );
            let mut spring = Spring::new(start, spec);
            assert!(spring.is_settled());
            spring.set_target(end, false);
            assert!(spring.is_active());

            let mut steps = 0;
            while spring.step(FRAME_60HZ, false) {
                steps += 1;
                assert!(
                    steps < 180,
                    "preset {name} failed to settle within 3s (val={}, vel={})",
                    spring.value(),
                    spring.velocity()
                );
            }
            assert!(spring.is_settled(), "{name} should be settled");
            assert_eq!(spring.value(), end, "{name} should snap cleanly to target");
            assert_eq!(spring.velocity(), 0.0, "{name} should zero velocity");
            // Subsequent ticks emit zero work.
            assert!(!spring.step(FRAME_60HZ, false));
        }
    }

    #[test]
    fn critically_damped_presets_have_zero_overshoot() {
        for spec in [SpringSpec::CRITICAL_SNAPPY, SpringSpec::CALM_PANEL] {
            let mut spring = Spring::new(0.0, spec);
            spring.set_target(100.0, false);
            let mut prev = 0.0_f32;
            while spring.step(FRAME_60HZ, false) {
                let v = spring.value();
                assert!(
                    v >= prev - 1e-4 && v <= 100.0 + 1e-4,
                    "critically damped spring overshot or regressed: prev={prev}, curr={v}"
                );
                prev = v;
            }
            assert_eq!(spring.value(), 100.0);
        }
    }

    #[test]
    fn equilibrium_sleep_gate_snaps_and_stops_waking_loop() {
        let mut spring = Spring::new(50.0, SpringSpec::ORB_GAUGE);
        // Sub-epsilon target change does not wake the spring.
        spring.set_target(50.02, false);
        assert!(spring.is_settled());
        assert_eq!(spring.value(), 50.02);
        assert!(!spring.step(FRAME_60HZ, false));

        // Real change wakes, then settles cleanly back to sleeping.
        spring.set_target(80.0, false);
        assert!(spring.is_active());
        let mut frames = 0;
        while spring.step(FRAME_60HZ, false) {
            frames += 1;
            assert!(frames < 120);
        }
        assert!(frames > 5, "animated transition should take multiple frames");
        assert!(spring.is_settled());
        assert_eq!(spring.value(), 80.0);
        assert_eq!(spring.velocity(), 0.0);
        assert!(!spring.step(FRAME_60HZ, false));
    }

    #[test]
    fn mid_flight_target_reversal_preserves_continuous_velocity() {
        let mut spring = Spring::new(0.0, SpringSpec::ORB_HOVER);
        spring.set_target(1.0, false);
        for _ in 0..4 {
            assert!(spring.step(FRAME_60HZ, false));
        }
        let pos_before = spring.value();
        let vel_before = spring.velocity();
        assert!(pos_before > 0.1 && pos_before < 0.9);
        assert!(vel_before > 1.0, "expected positive forward velocity");

        // Reverse target mid-flight: position and velocity must remain continuous.
        spring.set_target(0.0, false);
        assert_eq!(spring.value(), pos_before);
        assert_eq!(spring.velocity(), vel_before);
        assert!(spring.is_active());

        // First step decelerates smoothly rather than teleporting backward.
        assert!(spring.step(FRAME_60HZ, false));
        assert!(spring.velocity() < vel_before);

        let mut steps = 0;
        while spring.step(FRAME_60HZ, false) {
            steps += 1;
            assert!(steps < 120);
        }
        assert_eq!(spring.value(), 0.0);
        assert_eq!(spring.velocity(), 0.0);
    }

    #[test]
    fn impulse_recoil_deflects_and_returns_to_rest() {
        let mut spring = Spring::new(0.0, SpringSpec::ORB_RECOIL);
        spring.impulse(-12.0, false);
        assert!(spring.is_active());

        let mut min_val = 0.0_f32;
        let mut steps = 0;
        while spring.step(FRAME_60HZ, false) {
            min_val = min_val.min(spring.value());
            steps += 1;
            assert!(steps < 120);
        }
        assert!(min_val < -0.15, "impulse should visibly deflect recoil spring");
        assert!(spring.is_settled());
        assert_eq!(spring.value(), 0.0);
        assert_eq!(spring.velocity(), 0.0);
    }

    #[test]
    fn reduce_motion_snaps_immediately_and_ignores_impulses() {
        let mut spring = Spring::new(10.0, SpringSpec::ORB_GAUGE);
        spring.set_target(90.0, true);
        assert!(spring.is_settled());
        assert_eq!(spring.value(), 90.0);
        assert_eq!(spring.velocity(), 0.0);

        spring.impulse(-20.0, true);
        assert!(spring.is_settled());
        assert_eq!(spring.velocity(), 0.0);

        // Switching reduce_motion on mid-flight immediately settles on next step.
        spring.set_target(25.0, false);
        assert!(spring.step(FRAME_60HZ, false));
        assert!(!spring.step(FRAME_60HZ, true));
        assert!(spring.is_settled());
        assert_eq!(spring.value(), 25.0);
        assert_eq!(spring.velocity(), 0.0);
    }

    #[test]
    fn hitch_dt_clamp_remains_stable_and_bounded() {
        let mut spring = Spring::new(0.0, SpringSpec::ORB_RECOIL);
        spring.set_target(1.0, false);
        // Simulate a massive 4-second CPU hitch: dt clamps to MAX_DT (50 ms).
        let active = spring.step(4.0, false);
        assert!(active || spring.is_settled());
        assert!(spring.value().is_finite());
        assert!(spring.velocity().is_finite());
        assert!(
            spring.value() >= -0.2 && spring.value() <= 1.2,
            "hitch frame exploded spring value: {}",
            spring.value()
        );
    }

    #[test]
    fn overdamped_and_underdamped_floor_clamping_converge_smoothly() {
        // Under-floor zeta gets clamped to MIN_ZETA (0.72), never oscillating wildly.
        let low = SpringSpec::new(20.0, 0.10, 0.01, 0.05);
        assert_eq!(low.effective_zeta(), MIN_ZETA);
        let mut under = Spring::new(0.0, low);
        under.set_target(1.0, false);
        let mut max_val = 0.0_f32;
        let mut steps = 0;
        while under.step(FRAME_60HZ, false) {
            max_val = max_val.max(under.value());
            steps += 1;
            assert!(steps < 120);
        }
        assert!(
            max_val < 1.06,
            "clamped zeta=0.72 should overshoot by <5%, got {max_val}"
        );
        assert_eq!(under.value(), 1.0);

        // Overdamped zeta=1.4 converges monotonically without overshoot.
        let high = SpringSpec::new(18.0, 1.4, 0.01, 0.05);
        let mut over = Spring::new(0.0, high);
        over.set_target(1.0, false);
        let mut prev = 0.0_f32;
        let mut steps = 0;
        while over.step(FRAME_60HZ, false) {
            let v = over.value();
            assert!(v >= prev - 1e-4 && v <= 1.0 + 1e-4);
            prev = v;
            steps += 1;
            assert!(steps < 180);
        }
        assert_eq!(over.value(), 1.0);
    }

    #[test]
    fn spring2_and_rect_spring_coordinate_axes_and_sleep_together() {
        let mut pos = Spring2::new([0.0, 0.0], SpringSpec::MAGNETIC_SNAP);
        pos.set_target([100.0, 40.0], false);
        assert!(pos.is_active());
        let mut steps = 0;
        while pos.step(FRAME_60HZ, false) {
            steps += 1;
            assert!(steps < 120);
        }
        assert!(pos.is_settled());
        assert_eq!(pos.value(), [100.0, 40.0]);

        let mut rect = RectSpring::new([10.0, 20.0, 72.0, 72.0], SpringSpec::DOCK_SPRING);
        rect.set_target([100.0, 40.0, 252.0, 140.0], false);
        let mut steps = 0;
        while rect.step(FRAME_60HZ, false) {
            steps += 1;
            assert!(steps < 120);
        }
        assert!(rect.is_settled());
        assert_eq!(rect.as_i32_bounds(), (100, 40, 252, 140));
    }
}
