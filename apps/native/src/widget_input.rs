use std::time::{Duration, Instant};

use quota_core::config::WidgetInputMode;

const SHOW_TOOLBAR: Duration = Duration::from_millis(150);
const HIDE_TOOLBAR: Duration = Duration::from_millis(300);
const FADE: Duration = Duration::from_millis(150);

#[derive(Default)]
pub struct WidgetInput {
    awake: bool,
    left_at: Option<Instant>,
    toolbar: bool,
    hover_at: Option<Instant>,
    reveal_inside: bool,
    reveal_at: Option<Instant>,
    confirm_until: Option<Instant>,
    wait_for_wake_release: bool,
    opacity: Option<Fade>,
    pub next: Option<Instant>,
}

struct Fade {
    started: Instant,
    from: u8,
    to: u8,
}

impl Fade {
    fn opacity(&self, now: Instant) -> u8 {
        let t = (now.saturating_duration_since(self.started).as_secs_f32() / FADE.as_secs_f32())
            .min(1.0);
        (f32::from(self.from) + (f32::from(self.to) - f32::from(self.from)) * t).round() as u8
    }
}

pub struct Pointer {
    pub inside: bool,
    pub near: bool,
    pub chord: bool,
    pub busy: bool,
}

pub struct WidgetVisual {
    pub click_through: bool,
    pub toolbar: bool,
    pub awake: bool,
    pub opacity: u8,
}

impl WidgetInput {
    pub fn confirm_passthrough(&mut self, now: Instant, chord_down: bool) {
        self.confirm_until = Some(now + Duration::from_millis(650));
        self.wait_for_wake_release = chord_down;
    }

    pub fn needs_cursor(mode: WidgetInputMode, key_wake: bool) -> bool {
        matches!(
            mode,
            WidgetInputMode::AutoDodge | WidgetInputMode::HoverReveal
        ) || (mode == WidgetInputMode::PassThrough && key_wake)
    }

    pub fn update(
        &mut self,
        mode: WidgetInputMode,
        key_wake: bool,
        base: u8,
        pointer: Pointer,
        now: Instant,
    ) -> WidgetVisual {
        let interactive = mode == WidgetInputMode::Interactive;
        self.wait_for_wake_release &= pointer.chord;
        if interactive || !key_wake {
            self.awake = false;
            self.left_at = None;
        } else if self.awake {
            if pointer.inside || pointer.busy {
                self.left_at = None;
            } else if now.duration_since(*self.left_at.get_or_insert(now)) >= HIDE_TOOLBAR {
                self.awake = false;
                self.left_at = None;
            }
        } else if pointer.inside && pointer.chord && !self.wait_for_wake_release {
            self.awake = true;
        }

        let click_through = !interactive && !self.awake;
        let wanted = self.awake || interactive && (pointer.inside || pointer.busy);
        if click_through || self.awake {
            self.toolbar = self.awake;
            self.hover_at = None;
        } else if wanted == self.toolbar {
            self.hover_at = None;
        } else {
            let delay = if wanted { SHOW_TOOLBAR } else { HIDE_TOOLBAR };
            let due = *self.hover_at.get_or_insert(now + delay);
            if now >= due {
                self.toolbar = wanted;
                self.hover_at = None;
            }
        }

        if mode == WidgetInputMode::HoverReveal && self.reveal_inside != pointer.inside {
            let delay = if pointer.inside {
                SHOW_TOOLBAR
            } else {
                HIDE_TOOLBAR
            };
            if now >= *self.reveal_at.get_or_insert(now + delay) {
                self.reveal_inside = pointer.inside;
                self.reveal_at = None;
            }
        } else {
            self.reveal_at = None;
        }
        let target = match (mode, self.awake, pointer.inside) {
            (WidgetInputMode::AutoDodge, false, true) => (u16::from(base) * 15 / 100) as u8,
            (WidgetInputMode::HoverReveal, _, _) if self.awake || self.reveal_inside => 100,
            (WidgetInputMode::HoverReveal, _, _) => 10,
            _ => base,
        };
        let opacity = match &mut self.opacity {
            Some(fade) => {
                let current = fade.opacity(now);
                if target != fade.to {
                    *fade = Fade {
                        started: now,
                        from: current,
                        to: target,
                    };
                }
                current
            }
            None => {
                self.opacity = Some(Fade {
                    started: now,
                    from: target,
                    to: target,
                });
                target
            }
        };
        let cursor_at = Self::needs_cursor(mode, key_wake).then(|| {
            now + Duration::from_millis(if pointer.near || self.awake { 30 } else { 120 })
        });
        let fade_at = (opacity != target).then(|| now + Duration::from_millis(16));
        self.confirm_until = self.confirm_until.filter(|&until| now < until);
        self.next = [
            self.hover_at,
            self.reveal_at,
            self.confirm_until,
            cursor_at,
            fade_at,
        ]
        .into_iter()
        .flatten()
        .min();
        WidgetVisual {
            click_through,
            toolbar: self.toolbar || self.confirm_until.is_some(),
            awake: self.awake,
            opacity,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pointer(inside: bool, chord: bool, busy: bool) -> Pointer {
        Pointer {
            inside,
            near: inside,
            chord,
            busy,
        }
    }

    #[test]
    fn automatic_dodge_is_passive_until_a_deliberate_wake() {
        let t = Instant::now();
        let mut input = WidgetInput::default();
        let auto = WidgetInputMode::AutoDodge;
        let full = input.update(auto, true, 90, pointer(false, false, false), t);
        assert!(full.click_through);
        assert_eq!(full.opacity, 90);
        assert!(
            input
                .update(auto, true, 90, pointer(true, false, false), t)
                .click_through
        );
        let faded = input.update(auto, true, 90, pointer(true, false, false), t + FADE);
        assert_eq!(faded.opacity, 13);
        let wake = input.update(auto, true, 90, pointer(true, true, false), t + FADE);
        assert!(!wake.click_through && wake.toolbar);
        let drag = input.update(auto, true, 90, pointer(false, false, true), t + FADE * 4);
        assert!(!drag.click_through && drag.toolbar);
        let release = t + FADE * 5;
        assert!(
            !input
                .update(auto, true, 90, pointer(false, false, false), release)
                .click_through
        );
        assert!(
            input
                .update(
                    auto,
                    true,
                    90,
                    pointer(false, false, false),
                    release + HIDE_TOOLBAR
                )
                .click_through
        );
    }

    #[test]
    fn applying_the_mode_requires_releasing_the_held_wake_chord() {
        let t = Instant::now();
        let mut input = WidgetInput::default();
        input.confirm_passthrough(t, true);
        let update = |input: &mut WidgetInput, now, chord| {
            input.update(WidgetInputMode::HoverReveal, true, 80, pointer(true, chord, false), now)
        };
        assert!(update(&mut input, t, true).click_through);
        assert!(update(&mut input, t + FADE, false).click_through);
        let awake = update(&mut input, t + FADE * 2, true);
        assert!(awake.awake && !awake.click_through);
    }

    #[test]
    fn tray_only_mode_ignores_the_chord_and_has_no_polling_deadline() {
        let mut input = WidgetInput::default();
        let state = input.update(
            WidgetInputMode::PassThrough,
            false,
            100,
            pointer(true, true, false),
            Instant::now(),
        );
        assert!(state.click_through && !state.toolbar && !state.awake);
        assert_eq!(state.opacity, 100);
        assert_eq!(input.next, None);
    }

    #[test]
    fn hover_hysteresis_does_not_flash_on_a_quick_crossing() {
        let mut input = WidgetInput::default();
        let t = Instant::now();
        let mut frame = |ms, inside| {
            input
                .update(
                    WidgetInputMode::Interactive,
                    true,
                    100,
                    pointer(inside, false, false),
                    t + Duration::from_millis(ms),
                )
                .toolbar
        };
        assert!(!frame(0, true));
        assert!(!frame(100, false));
        assert!(!frame(200, false));
        assert!(!frame(500, true));
        assert!(frame(650, true));
        assert!(frame(700, false));
        assert!(frame(999, false));
        assert!(!frame(1000, false));
    }

    #[test]
    fn hover_reveal_is_debounced_and_keeps_clicking_through() {
        let t = Instant::now();
        let mut input = WidgetInput::default();
        let mut state = |ms, inside| {
            let state = input.update(
                WidgetInputMode::HoverReveal,
                false,
                80,
                pointer(inside, true, false),
                t + Duration::from_millis(ms),
            );
            assert!(state.click_through && !state.toolbar);
            state.opacity
        };
        assert_eq!(state(0, false), 10);
        assert_eq!(state(30, true), 10);
        assert_eq!(state(90, false), 10);
        assert_eq!(state(200, true), 10);
        assert_eq!(state(350, true), 10);
        assert_eq!(state(500, true), 100);
        assert_eq!(state(600, false), 100);
        assert_eq!(state(900, false), 100);
        assert_eq!(state(1050, false), 10);
    }
}
