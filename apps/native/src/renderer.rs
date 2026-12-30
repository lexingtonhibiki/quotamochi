use std::{
    cell::Cell,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use quota_core::Theme;
use quota_win::{
    fonts,
    overlay::{LayeredOverlay, LayeredSurface},
    snap, window as win32,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::{
    dpi::LogicalSize,
    event_loop::ActiveEventLoop,
    platform::windows::WindowAttributesExtWindows,
    window::{Icon, Window, WindowLevel},
};

use crate::{
    appearance::{WidgetOptions, WIDGET_MAX, WIDGET_MIN},
    software::SoftwarePainter,
    ui::{
        self,
        spring::{RectSpring, Spring2, SpringSpec, MAX_DT},
    },
};

pub struct Renderer {
    painter: SoftwarePainter,
    layered_surface: LayeredSurface,
    orb_pixels: Vec<u32>,
    orb_text_pixels: Vec<u32>,
    orb_tooltip: Option<OrbTooltipOverlay>,
    spark_spill: Option<SparkSpill>,
    pub window: Window,
    pub input: egui_winit::State,
    egui: egui::Context,
    loaded_fonts: Option<fonts::FontRequest>,
    styled_theme: Option<Theme>,
    last_frame_size: [u32; 2],
    theme_wipe: Option<ThemeWipe>,
    dock: Option<snap::WidgetDock>,
    dock_motion: Option<DockMotion>,
    magnetic_snap: Option<MagneticSnap>,
    cursor_passthrough: Cell<bool>,
    applied_widget_effects: Cell<Option<(bool, u8)>>,
    per_pixel_layered: Cell<bool>,
    layered_alpha: Cell<u8>,
    compact_ball: bool,
    widget_min_size: (u32, u32),
    widget_keep_right: bool,
}

pub(crate) const DOCK_FRAME_INTERVAL: Duration = Duration::from_millis(16);
const THEME_WIPE_DURATION: Duration = Duration::from_millis(200);

struct ThemeWipe {
    started: Instant,
    old: Vec<u32>,
    size: [u32; 2],
}

struct SparkSpill {
    window: LayeredOverlay,
    pixels: Vec<u32>,
}

struct OrbTooltipOverlay {
    window: LayeredOverlay,
    pixels: Vec<u32>,
}

impl ThemeWipe {
    fn duration(&self) -> Duration {
        THEME_WIPE_DURATION
    }

    fn compose(&self, pixels: &mut [u32], now: Instant) {
        let [w, h] = self.size;
        let [w, h] = [w as usize, h as usize];
        if w == 0 || h == 0 {
            return;
        }
        let progress = now.saturating_duration_since(self.started).as_secs_f32()
            / self.duration().as_secs_f32();
        if progress >= 1.0 {
            return;
        }
        for (dest, old) in pixels.iter_mut().zip(&self.old) {
            *dest = blend_rgb(*old, *dest, progress);
        }
    }
}

fn blend_rgb(from: u32, to: u32, amount: f32) -> u32 {
    let [_, r0, g0, b0] = from.to_be_bytes();
    let [_, r1, g1, b1] = to.to_be_bytes();
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount).round() as u8;
    u32::from_be_bytes([255, mix(r0, r1), mix(g0, g1), mix(b0, b1)])
}

struct DockMotion {
    spring: RectSpring,
    last_step: Instant,
    next_frame: Instant,
    elapsed: f32,
    to: snap::RectPx,
    opening: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct DockFrame {
    pub edge: snap::Edge,
    pub progress: f32,
    pub openness: f32,
    pub opening: bool,
}

fn rect_to_f32(r: snap::RectPx) -> [f32; 4] {
    [
        r.left as f32,
        r.top as f32,
        (r.right - r.left).max(1) as f32,
        (r.bottom - r.top).max(1) as f32,
    ]
}

fn rect_from_bounds((x, y, w, h): (i32, i32, u32, u32)) -> snap::RectPx {
    snap::RectPx {
        left: x,
        top: y,
        right: x.saturating_add(w as i32),
        bottom: y.saturating_add(h as i32),
    }
}

impl DockMotion {
    fn new(from: snap::RectPx, to: snap::RectPx, opening: bool) -> Self {
        let now = Instant::now();
        let mut spring = RectSpring::new(rect_to_f32(from), SpringSpec::DOCK_SPRING);
        spring.set_target(rect_to_f32(to), false);
        Self {
            spring,
            last_step: now,
            next_frame: now,
            elapsed: 0.0,
            to,
            opening,
        }
    }

    /// Reverses or redirects an active dock morph mid-flight while preserving
    /// continuous position and velocity on all four channels.
    fn retarget(&mut self, to: snap::RectPx, opening: bool, reduce_motion: bool) {
        self.to = to;
        self.opening = opening;
        self.elapsed = 0.0;
        self.spring.set_target(rect_to_f32(to), reduce_motion);
    }

    fn step(&mut self, dt_secs: f32, reduce_motion: bool) -> (snap::RectPx, bool) {
        self.elapsed += dt_secs.clamp(0.0, MAX_DT);
        let moving = self.spring.step(dt_secs, reduce_motion);
        let rect = if moving {
            rect_from_bounds(self.spring.as_i32_bounds())
        } else {
            self.to
        };
        (rect, moving)
    }
}

struct MagneticSnap {
    spring: Spring2,
    size: [i32; 2],
    target: snap::RectPx,
    last_step: Instant,
    next_frame: Instant,
    stepped: bool,
}

impl MagneticSnap {
    fn new(from: snap::RectPx, to: snap::RectPx) -> Self {
        let now = Instant::now();
        let mut spring = Spring2::new([from.left as f32, from.top as f32], SpringSpec::MAGNETIC_SNAP);
        spring.set_target([to.left as f32, to.top as f32], false);
        Self {
            spring,
            size: [
                (from.right - from.left).max(1),
                (from.bottom - from.top).max(1),
            ],
            target: to,
            last_step: now,
            next_frame: now,
            stepped: false,
        }
    }

    fn step(&mut self, dt_secs: f32, reduce_motion: bool) -> (snap::RectPx, bool) {
        self.stepped = true;
        let moving = self.spring.step(dt_secs, reduce_motion);
        let rect = if moving {
            let [x, y] = self.spring.value();
            let left = x.round() as i32;
            let top = y.round() as i32;
            snap::RectPx {
                left,
                top,
                right: left.saturating_add(self.size[0]),
                bottom: top.saturating_add(self.size[1]),
            }
        } else {
            self.target
        };
        (rect, moving)
    }
}

impl Renderer {
    pub fn new(
        event_loop: &ActiveEventLoop,
        pinned: bool,
        widget_pos: Option<(i32, i32)>,
        widget_options: &WidgetOptions,
        initial_passthrough: bool,
        font_request: fonts::FontRequest,
    ) -> Result<Self, String> {
        let icon = win32::application_icon_rgba()
            .and_then(|(rgba, width, height)| Icon::from_rgba(rgba, width, height).ok());
        let attrs = Window::default_attributes()
            .with_visible(false)
            .with_decorations(false)
            .with_resizable(true)
            .with_inner_size(LogicalSize::new(widget_options.width, widget_options.height))
            .with_title("QuotaMochi")
            .with_window_icon(icon.clone())
            .with_taskbar_icon(icon);
        let window = event_loop
            .create_window(attrs)
            .map_err(|error| error.to_string())?;
        let mut renderer = Self::with_window(window, font_request)?;
        renderer.configure(pinned, widget_pos, widget_options, initial_passthrough);
        Ok(renderer)
    }

    fn with_window(window: Window, font_request: fonts::FontRequest) -> Result<Self, String> {
        let egui = egui::Context::default();
        egui.set_fonts(font_definitions_for(font_request)?);
        let input = egui_winit::State::new(
            egui.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            window.theme(),
            None,
        );
        Ok(Self {
            painter: SoftwarePainter::default(),
            layered_surface: LayeredSurface::new(),
            orb_pixels: Vec::new(),
            orb_text_pixels: Vec::new(),
            orb_tooltip: None,
            spark_spill: None,
            window,
            input,
            egui,
            loaded_fonts: Some(font_request),
            styled_theme: None,
            last_frame_size: [0, 0],
            theme_wipe: None,
            dock: None,
            dock_motion: None,
            magnetic_snap: None,
            cursor_passthrough: Cell::new(false),
            applied_widget_effects: Cell::new(None),
            per_pixel_layered: Cell::new(false),
            layered_alpha: Cell::new(255),
            compact_ball: false,
            widget_min_size: WIDGET_MIN,
            widget_keep_right: false,
        })
    }

    fn hwnd(&self) -> *mut std::ffi::c_void {
        let RawWindowHandle::Win32(handle) = self.window.window_handle().unwrap().as_raw() else {
            unreachable!("Windows renderer requires an HWND");
        };
        handle.hwnd.get() as _
    }

    pub fn hwnd_raw(&self) -> *mut std::ffi::c_void {
        self.hwnd()
    }

    pub fn window_origin(&self) -> Option<(i32, i32)> {
        if let Some(dock) = &self.dock {
            Some((dock.expanded.left, dock.expanded.top))
        } else if let Some(snap) = self.magnetic_snap.as_ref().filter(|s| !s.stepped) {
            Some((snap.target.left, snap.target.top))
        } else {
            win32::get_window_origin(self.hwnd())
        }
    }

    pub fn set_pin(&self, pinned: bool) {
        let level = if pinned {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        };
        self.window.set_window_level(level);
        self.invalidate_widget_effects();
    }

    pub fn set_widget_effects(&self, click_through: bool, opacity: u8) -> bool {
        // Winit rebuilds the extended style when changing visibility or resizing behavior.
        if self.cursor_passthrough.get() != click_through {
            if self.window.set_cursor_hittest(!click_through).is_err() {
                return false;
            }
            self.cursor_passthrough.set(click_through);
        }
        let hwnd = self.hwnd();
        let alpha = (u16::from(opacity) * 255 / 100) as u8;
        let applied = if self.per_pixel_layered.get() {
            // Never call SetLayeredWindowAttributes on a ULW per-pixel orb window.
            let prev_alpha = self.layered_alpha.replace(alpha);
            let ok = win32::set_layered_click_through(hwnd, click_through);
            if ok && prev_alpha != alpha {
                self.window.request_redraw();
            }
            ok
        } else {
            self.layered_alpha.set(alpha);
            win32::set_widget_input(hwnd, click_through, alpha)
        };
        win32::set_skip_taskbar(hwnd, true);
        self.applied_widget_effects
            .set(applied.then_some((click_through, opacity)));
        applied
    }

    pub fn update_widget_effects(&self, click_through: bool, opacity: u8) -> bool {
        self.applied_widget_effects.get() == Some((click_through, opacity))
            || self.set_widget_effects(click_through, opacity)
    }

    pub fn invalidate_widget_effects(&self) {
        self.applied_widget_effects.set(None);
    }

    pub fn docked_edge(&self) -> Option<snap::Edge> {
        self.dock.as_ref().map(|dock| dock.edge)
    }

    pub fn settle_widget_drag(&mut self, collapse: bool) {
        self.widget_keep_right = false;
        self.magnetic_snap = None;
        const THRESHOLD_DP: f32 = 12.0;
        let hwnd = self.hwnd();
        let reduce_motion = win32::reduce_motion();
        let edge_dock = snap::widget_dock(hwnd, THRESHOLD_DP);

        if collapse && !self.compact_ball {
            if let Some((dock, from)) = edge_dock.zip(snap::widget_rect(hwnd)) {
                self.end_spark_spill();
                self.orb_tooltip = None;
                self.window.set_min_inner_size(None::<LogicalSize<u32>>);
                self.window.set_resizable(false);
                self.invalidate_widget_effects();
                if reduce_motion {
                    let _ = snap::set_widget_rect(hwnd, dock.tab);
                    self.dock_motion = None;
                } else {
                    self.dock_motion = Some(DockMotion::new(from, dock.tab, false));
                }
                self.dock = Some(dock);
                self.window.request_redraw();
                return;
            }
        } else if let Some((dock, from)) = edge_dock.zip(snap::widget_rect(hwnd)) {
            if (dock.expanded.left, dock.expanded.top) != (from.left, from.top) {
                if reduce_motion {
                    let _ = snap::set_widget_rect(hwnd, dock.expanded);
                } else {
                    self.magnetic_snap = Some(MagneticSnap::new(from, dock.expanded));
                    self.window.request_redraw();
                }
                return;
            }
        }
        snap::snap_window_to_work_area(hwnd, THRESHOLD_DP);
    }

    pub fn expand_widget(&mut self, widget: &WidgetOptions, animate: bool) -> bool {
        let Some(dock) = &self.dock else {
            return true;
        };
        let size = LogicalSize::new(widget.width, widget.height)
            .to_physical::<i32>(self.window.scale_factor());
        let Some(target) = snap::widget_expanded_rect(self.hwnd(), dock, size.width, size.height)
        else {
            return false;
        };
        let reduce_motion = !animate || win32::reduce_motion();
        if !reduce_motion {
            if let Some(motion) = self.dock_motion.as_mut() {
                if !motion.opening {
                    // Interruptible spring reversal: keep live position & velocity.
                    motion.retarget(target, true, false);
                }
            } else {
                let from = snap::widget_rect(self.hwnd()).unwrap_or(dock.tab);
                self.dock_motion = Some(DockMotion::new(from, target, true));
            }
        } else if snap::set_widget_rect(self.hwnd(), target) {
            self.finish_expansion();
        } else {
            return false;
        }
        self.window.request_redraw();
        true
    }

    fn finish_expansion(&mut self) {
        self.dock_motion = None;
        self.dock = None;
        self.window.set_resizable(!self.compact_ball);
        self.invalidate_widget_effects();
        self.window.set_min_inner_size(Some(LogicalSize::new(
            self.widget_min_size.0,
            self.widget_min_size.1,
        )));
        self.sync_window_region();
    }

    pub fn size_widget(&mut self, widget: &WidgetOptions, min_width: u32, resize: bool) {
        self.invalidate_widget_effects();
        let changed_ball = self.compact_ball != widget.compact_ball;
        self.compact_ball = widget.compact_ball;
        if changed_ball {
            self.magnetic_snap = None;
            if self.compact_ball {
                self.end_spark_spill();
                self.stop_theme_wipe();
            } else {
                self.orb_tooltip = None;
            }
        }
        let dimensions = (widget.width, widget.height);
        let maximum = if self.compact_ball {
            self.widget_min_size = dimensions;
            dimensions
        } else {
            self.widget_min_size = (widget.scaled(min_width), widget.scaled(WIDGET_MIN.1));
            (widget.scaled(WIDGET_MAX.0), widget.scaled(WIDGET_MAX.1))
        };
        self.egui.set_zoom_factor(f32::from(widget.scale) / 100.0);
        if changed_ball && self.dock.is_some() {
            self.expand_widget(widget, false);
        }
        if self.dock.is_none() {
            if changed_ball {
                self.window.set_resizable(!self.compact_ball);
                self.window.set_max_inner_size(None::<LogicalSize<u32>>);
            }
            self.window.set_min_inner_size(Some(LogicalSize::new(
                self.widget_min_size.0,
                self.widget_min_size.1,
            )));
            self.window
                .set_max_inner_size(Some(LogicalSize::new(maximum.0, maximum.1)));
            if resize
                && !snap::resize_widget_in_work_area(
                    self.hwnd(),
                    widget.width,
                    widget.height,
                    &mut self.widget_keep_right,
                )
            {
                let _ = self
                    .window
                    .request_inner_size(LogicalSize::new(widget.width, widget.height));
            }
            self.sync_window_region();
        }
    }

    fn sync_layered_mode(&mut self) {
        let want = self.compact_ball && self.dock.is_none();
        let hwnd = self.hwnd();
        if want == self.per_pixel_layered.get() {
            if want {
                win32::disable_rounded_corners(hwnd);
            }
            return;
        }
        if want {
            win32::disable_rounded_corners(hwnd);
            if win32::set_layered_per_pixel_mode(hwnd, true) {
                let _ = win32::set_layered_click_through(hwnd, self.cursor_passthrough.get());
                win32::set_skip_taskbar(hwnd, true);
                self.per_pixel_layered.set(true);
                self.invalidate_widget_effects();
            }
        } else {
            self.layered_surface.clear();
            self.orb_tooltip = None;
            let _ = win32::set_layered_per_pixel_mode(hwnd, false);
            win32::set_rounded_corners(hwnd);
            self.per_pixel_layered.set(false);
            self.invalidate_widget_effects();
        }
    }

    pub fn sync_window_region(&mut self) {
        self.sync_layered_mode();
    }

    pub fn dock_animating(&self) -> bool {
        self.dock_motion.is_some()
    }

    pub fn advance_dock_motion(&mut self, now: Instant) -> Option<DockFrame> {
        let hwnd = self.hwnd();
        let reduce_motion = win32::reduce_motion();

        // Advance magnetic edge snap spring (cancels immediately on user re-grab).
        if self.magnetic_snap.is_some() {
            if self.pointer_down() {
                self.magnetic_snap = None;
            } else if let Some(snap) = self.magnetic_snap.as_mut() {
                let dt = now.saturating_duration_since(snap.last_step).as_secs_f32();
                snap.last_step = now;
                let (rect, moving) = snap.step(dt, reduce_motion);
                if now >= snap.next_frame || !moving {
                    snap.next_frame = now + DOCK_FRAME_INTERVAL;
                    if !snap::set_widget_rect(hwnd, rect) {
                        self.magnetic_snap = None;
                    }
                }
                if !moving {
                    self.magnetic_snap = None;
                }
            }
        }

        let dock = self.dock.as_ref()?;
        let motion = self.dock_motion.as_mut()?;
        let dt = now.saturating_duration_since(motion.last_step).as_secs_f32();
        motion.last_step = now;
        let (rect, moving) = motion.step(dt, reduce_motion);
        if now >= motion.next_frame || !moving {
            motion.next_frame = now + DOCK_FRAME_INTERVAL;
            if !snap::set_widget_rect(hwnd, rect) {
                if motion.opening {
                    let _ = snap::set_widget_rect(hwnd, dock.tab);
                    self.dock_motion = None;
                } else {
                    let _ = snap::set_widget_rect(hwnd, dock.expanded);
                    self.finish_expansion();
                }
                return None;
            }
        }
        if !moving {
            if motion.opening {
                self.finish_expansion();
            } else {
                self.dock_motion = None;
            }
            return None;
        }
        let progress = (motion.elapsed / 0.24).clamp(0.0, 1.0);
        let (current, tab, full) = match dock.edge {
            snap::Edge::Left | snap::Edge::Right => (
                rect.right - rect.left,
                dock.tab.right - dock.tab.left,
                dock.expanded.right - dock.expanded.left,
            ),
            snap::Edge::Top | snap::Edge::Bottom => (
                rect.bottom - rect.top,
                dock.tab.bottom - dock.tab.top,
                dock.expanded.bottom - dock.expanded.top,
            ),
        };
        Some(DockFrame {
            edge: dock.edge,
            progress,
            openness: ((current - tab) as f32 / (full - tab).max(1) as f32).clamp(0.0, 1.0),
            opening: motion.opening,
        })
    }

    pub fn wants_keyboard_input(&self) -> bool {
        self.egui.wants_keyboard_input()
    }

    pub fn pointer_down(&self) -> bool {
        self.egui.input(|input| input.pointer.any_down())
    }

    pub fn configure(
        &mut self,
        pinned: bool,
        widget_pos: Option<(i32, i32)>,
        widget_options: &WidgetOptions,
        initial_passthrough: bool,
    ) {
        self.compact_ball = widget_options.compact_ball;
        let (min, max) = if self.compact_ball {
            let dimensions = (widget_options.width, widget_options.height);
            (dimensions, dimensions)
        } else {
            let scaled = |(w, h)| (widget_options.scaled(w), widget_options.scaled(h));
            (scaled(WIDGET_MIN), scaled(WIDGET_MAX))
        };
        self.egui
            .set_zoom_factor(f32::from(widget_options.scale) / 100.0);
        self.window.set_resizable(!self.compact_ball);
        self.window.set_max_inner_size(None::<LogicalSize<u32>>);
        self.window
            .set_min_inner_size(Some(LogicalSize::new(min.0, min.1)));
        self.window
            .set_max_inner_size(Some(LogicalSize::new(max.0, max.1)));
        self.set_title();
        let hwnd = self.hwnd();
        self.set_pin(pinned);
        if self.compact_ball {
            self.sync_layered_mode();
        } else {
            win32::set_rounded_corners(hwnd);
        }
        self.set_widget_effects(initial_passthrough, widget_options.opacity);
        if let Some((x, y)) = widget_pos {
            win32::position_widget_at(hwnd, x, y);
        } else {
            win32::position_widget_top_right(hwnd);
        }
        self.window.set_visible(true);
        self.set_widget_effects(initial_passthrough, widget_options.opacity);
    }

    pub fn set_title(&self) {
        self.window.set_title(crate::i18n::text(
            "QuotaMochi · 悬浮窗",
            "QuotaMochi · Floating widget",
        ));
    }

    pub fn render(
        &mut self,
        theme: &Theme,
        capture: Option<&Path>,
        mut draw: impl FnMut(&egui::Context),
    ) -> Result<(Duration, Result<(), String>), String> {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Err("Window has no drawable area".into());
        }
        let now = Instant::now();
        let [w, h] = [size.width, size.height];
        if self.theme_wipe.as_ref().is_some_and(|wipe| {
            wipe.size != [w, h] || now.saturating_duration_since(wipe.started) >= wipe.duration()
        }) {
            self.theme_wipe = None;
        }
        if self.styled_theme.as_ref() != Some(theme) {
            let style = ui::style(theme);
            win32::set_titlebar_theme(self.hwnd(), style.visuals.dark_mode);
            self.egui.all_styles_mut(|current| *current = style.clone());
            self.styled_theme = Some(theme.clone());
        }
        let output = self
            .egui
            .run(self.input.take_egui_input(&self.window), |ctx| draw(ctx));
        self.input
            .handle_platform_output(&self.window, output.platform_output);
        let primitives = self.egui.tessellate(output.shapes, output.pixels_per_point);
        let orb_frame = ui::orb::take_frame_params(&self.egui);
        let orb_tip = ui::orb::take_tooltip(&self.egui);

        let captured = if let Some(orb_params) = orb_frame {
            self.sync_layered_mode();
            // Apply font/texture uploads before painting transparent typography; free retired textures after.
            if !output.textures_delta.set.is_empty() {
                let uploads = egui::TexturesDelta {
                    set: output.textures_delta.set,
                    free: Vec::new(),
                };
                self.painter.paint(
                    [1, 1],
                    output.pixels_per_point,
                    egui::Color32::TRANSPARENT,
                    &[],
                    &uploads,
                )?;
            }
            ui::orb::paint_orb(&mut self.orb_pixels, [w, h], &orb_params);
            self.painter.paint_transparent(
                &mut self.orb_text_pixels,
                [w, h],
                output.pixels_per_point,
                &primitives,
            )?;
            ui::orb::composite_over(&mut self.orb_pixels, &self.orb_text_pixels);
            if !output.textures_delta.free.is_empty() {
                let frees = egui::TexturesDelta {
                    set: Vec::new(),
                    free: output.textures_delta.free,
                };
                self.painter.paint(
                    [1, 1],
                    output.pixels_per_point,
                    egui::Color32::TRANSPARENT,
                    &[],
                    &frees,
                )?;
            }
            self.last_frame_size = [w, h];
            self.layered_surface
                .present(
                    self.hwnd(),
                    None,
                    [w, h],
                    &self.orb_pixels,
                    self.layered_alpha.get(),
                )
                .map_err(|error| format!("Layered orb presentation: {error}"))?;
            let _ = ui::burn::take_discharge(&self.egui);
            self.end_spark_spill();
            self.update_orb_tooltip(orb_tip, [w, h], output.pixels_per_point);
            capture.map_or(Ok(()), |path| {
                win32::write_bgra_alpha_png(path, w, h, &self.orb_pixels)
                    .map_err(|error| format!("Could not write {}: {error}", path.display()))
            })
        } else {
            self.orb_tooltip = None;
            self.painter.paint(
                [w, h],
                output.pixels_per_point,
                ui::color(&theme.background),
                &primitives,
                &output.textures_delta,
            )?;
            self.last_frame_size = [w, h];
            if let Some(wipe) = &self.theme_wipe {
                wipe.compose(self.painter.pixels_mut(), now);
            }
            win32::present_bgra(self.hwnd(), w, h, self.painter.pixels())
                .map_err(|error| format!("GDI presentation: {error}"))?;
            let discharge = ui::burn::take_discharge(&self.egui);
            self.update_spark_spill(discharge, [w, h], output.pixels_per_point);
            capture.map_or(Ok(()), |path| {
                win32::write_bgra_top_down_png(path, w, h, self.painter.pixels())
                    .map_err(|error| format!("Could not write {}: {error}", path.display()))
            })
        };

        let mut delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        if self.theme_wipe.is_some() || self.magnetic_snap.is_some() {
            delay = delay.min(DOCK_FRAME_INTERVAL);
        }
        Ok((delay, captured))
    }

    fn update_orb_tooltip(
        &mut self,
        tooltip: Option<ui::orb::OrbTooltip>,
        [orb_w, orb_h]: [u32; 2],
        ppp: f32,
    ) {
        let previous = self.orb_tooltip.take();
        let Some(tooltip) = tooltip else {
            return;
        };
        if self.dock.is_some()
            || self.window.is_minimized() == Some(true)
            || self.layered_alpha.get() == 0
        {
            return;
        }
        let Ok(origin) = self.window.inner_position() else {
            return;
        };
        let phys_w = (tooltip.size[0] * ppp).ceil().max(1.0) as u32;
        let phys_h = (tooltip.size[1] * ppp).ceil().max(1.0) as u32;
        let clip_rect = egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(tooltip.size[0], tooltip.size[1]),
        );
        let shapes = tooltip
            .shapes
            .into_iter()
            .map(|shape| egui::epaint::ClippedShape { clip_rect, shape })
            .collect();
        let primitives = self.egui.tessellate(shapes, ppp);
        let Some(mut overlay) = previous.or_else(|| {
            LayeredOverlay::new(self.hwnd())
                .ok()
                .map(|window| OrbTooltipOverlay {
                    window,
                    pixels: Vec::new(),
                })
        }) else {
            return;
        };
        if self
            .painter
            .paint_transparent(&mut overlay.pixels, [phys_w, phys_h], ppp, &primitives)
            .is_err()
        {
            return;
        }
        let gap = (8.0 * ppp).round() as i32;
        let mut x = origin.x + orb_w as i32 + gap;
        let mut y = origin.y + (orb_h as i32 - phys_h as i32) / 2;
        if let Some(monitor) = self.window.current_monitor() {
            let mpos = monitor.position();
            let msize = monitor.size();
            let right_edge = mpos.x + msize.width as i32;
            let bottom_edge = mpos.y + msize.height as i32;
            if x + phys_w as i32 > right_edge - gap {
                x = (origin.x - phys_w as i32 - gap).max(mpos.x + gap);
            }
            y = y.clamp(mpos.y + gap, (bottom_edge - phys_h as i32 - gap).max(mpos.y));
        }
        if overlay
            .window
            .present([x, y], [phys_w, phys_h], &overlay.pixels, self.layered_alpha.get())
            .is_ok()
        {
            self.orb_tooltip = Some(overlay);
        }
    }

    pub fn spark_spill_active(&self) -> bool {
        self.spark_spill.is_some()
    }

    pub fn end_spark_spill(&mut self) {
        self.spark_spill = None;
    }

    fn update_spark_spill(&mut self, discharge: Vec<egui::Shape>, [w, h]: [u32; 2], ppp: f32) {
        let previous = self.spark_spill.take();
        if discharge.is_empty()
            || self.dock.is_some()
            || self.window.is_minimized() == Some(true)
        {
            return;
        }
        let Ok(origin) = self.window.inner_position() else {
            return;
        };
        let opacity = self.applied_widget_effects.get().map_or(255, |(_, percent)| {
            (u16::from(percent) * 255 / 100) as u8
        });
        if opacity == 0 {
            return;
        }

        // Leave room for the full trajectory at the current monitor DPI and widget scale.
        let pad = (190.0 * ppp).ceil() as u32;
        let size = [w + 2 * pad, h + 2 * pad];
        let offset = egui::Vec2::splat(pad as f32 / ppp);
        let clip_rect = egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(size[0] as f32 / ppp, size[1] as f32 / ppp),
        );
        let shapes = discharge.into_iter().map(|mut shape| {
            shape.translate(offset);
            egui::epaint::ClippedShape { clip_rect, shape }
        }).collect();
        let primitives = self.egui.tessellate(shapes, ppp);
        let Some(mut spill) = previous.or_else(|| {
            LayeredOverlay::new(self.hwnd()).ok().map(|window| SparkSpill {
                window,
                pixels: Vec::new(),
            })
        }) else {
            return;
        };
        if self.painter.paint_transparent(&mut spill.pixels, size, ppp, &primitives).is_err() {
            return;
        }
        let [stride, pad, w, h] = [size[0], pad, w, h].map(|n| n as usize);
        // Pixels inside the widget were already painted by egui.
        for row in spill.pixels.chunks_exact_mut(stride).skip(pad).take(h) {
            row[pad..pad + w].fill(0);
        }
        let outside = [origin.x - pad as i32, origin.y - pad as i32];
        if spill.pixels.iter().any(|&pixel| pixel >> 24 != 0)
            && spill.window.present(outside, size, &spill.pixels, opacity).is_ok()
        {
            self.spark_spill = Some(spill);
        }
    }

    pub fn start_theme_wipe(&mut self) {
        if !self.painter.pixels().is_empty() && self.dock.is_none() && self.dock_motion.is_none() {
            self.theme_wipe = Some(ThemeWipe {
                started: Instant::now(),
                old: self.painter.pixels().to_vec(),
                size: self.last_frame_size,
            });
        }
    }

    pub fn stop_theme_wipe(&mut self) {
        self.theme_wipe = None;
    }

    pub fn sync_fonts(&mut self, request: fonts::FontRequest) -> Result<(), String> {
        if self.loaded_fonts == Some(request) {
            return Ok(());
        }
        self.egui.set_fonts(font_definitions_for(request)?);
        self.loaded_fonts = Some(request);
        Ok(())
    }
}

pub(crate) fn font_definitions_for(
    request: fonts::FontRequest,
) -> Result<egui::FontDefinitions, String> {
    let set = fonts::load_for(request);
    let mut definitions = egui::FontDefinitions::empty();
    let mut register = |mapped: fonts::MappedFont| {
        definitions
            .font_data
            .entry(mapped.name.into())
            .or_insert_with(|| {
                Arc::new(egui::FontData {
                    index: mapped.index,
                    ..egui::FontData::from_static(mapped.bytes)
                })
            });
    };
    for mapped in [set.segoe, set.segoe_semibold, set.bahnschrift, set.mono, set.symbols]
        .into_iter()
        .flatten()
    {
        register(mapped);
    }
    for mapped in set.fallbacks.iter().chain(&set.bold_fallbacks).copied() {
        register(mapped);
    }

    let mut proportional = Vec::new();
    let push_name = |list: &mut Vec<String>, name: &str| {
        if !list.iter().any(|existing| existing == name) {
            list.push(name.into());
        }
    };
    if let Some(segoe) = set.segoe {
        push_name(&mut proportional, segoe.name);
    }
    for fallback in &set.fallbacks {
        push_name(&mut proportional, fallback.name);
    }
    if let Some(symbols) = set.symbols {
        push_name(&mut proportional, symbols.name);
    }
    if proportional.is_empty() {
        return Err("No Windows UI font could be mapped".into());
    }

    let mut monospace = Vec::new();
    if let Some(mono) = set.mono {
        push_name(&mut monospace, mono.name);
    }
    for name in &proportional {
        push_name(&mut monospace, name);
    }

    let mut semibold = Vec::new();
    if let Some(segoe_sb) = set.segoe_semibold {
        push_name(&mut semibold, segoe_sb.name);
    }
    for bold in &set.bold_fallbacks {
        push_name(&mut semibold, bold.name);
    }
    for name in &proportional {
        push_name(&mut semibold, name);
    }

    let mut numbers = Vec::new();
    if let Some(bahn) = set.bahnschrift {
        push_name(&mut numbers, bahn.name);
    }
    for name in &proportional {
        push_name(&mut numbers, name);
    }

    definitions
        .families
        .insert(egui::FontFamily::Proportional, proportional);
    definitions
        .families
        .insert(egui::FontFamily::Monospace, monospace);
    definitions
        .families
        .insert(egui::FontFamily::Name("Semibold".into()), semibold);
    definitions
        .families
        .insert(egui::FontFamily::Name("Numbers".into()), numbers);
    Ok(definitions)
}

#[cfg(test)]
fn font_definitions() -> Result<egui::FontDefinitions, String> {
    font_definitions_for(fonts::FontRequest::for_language(
        crate::i18n::current().to_u8(),
    ))
}

#[cfg(test)]
mod tests {
    use quota_win::ipc::View;

    #[test]
    fn theme_wipe_interpolates_and_settles() {
        use super::*;

        let start = Instant::now();
        let old = 0xff496177;
        let incoming = 0xffeee9db;
        let wipe = ThemeWipe {
            started: start,
            old: vec![old; 150 * 24],
            size: [150, 24],
        };
        let mut pixels = vec![incoming; 150 * 24];
        wipe.compose(&mut pixels, start + wipe.duration() / 2);
        assert_eq!(pixels[8 * 150 + 100], blend_rgb(old, incoming, 0.5));
        pixels.fill(incoming);
        wipe.compose(&mut pixels, start + wipe.duration());
        assert!(pixels.iter().all(|pixel| *pixel == incoming));
    }
    use super::*;

    #[test]
    fn restoring_dock_resizing_keeps_the_window_passive() {
        use winit::{event_loop::EventLoop, platform::windows::EventLoopBuilderExtWindows};

        let event_loop = EventLoop::builder().with_any_thread(true).build().unwrap();
        #[allow(deprecated)]
        let window = event_loop
            .create_window(Window::default_attributes().with_visible(false))
            .unwrap();
        let mut renderer = Renderer::with_window(
            window,
            fonts::FontRequest::for_language(fonts::LANG_ZH_CN),
        )
        .unwrap();
        renderer.window.set_resizable(false);
        assert!(renderer.set_widget_effects(true, 100));
        assert!(win32::widget_click_through(renderer.hwnd()));

        renderer.finish_expansion();
        assert!(win32::widget_click_through(renderer.hwnd()));

        assert!(renderer.set_widget_effects(false, 100));
        assert!(!win32::widget_click_through(renderer.hwnd()));
    }
    use crate::app::Model;
    use quota_core::display::{DisplayEdit, Placement};

    #[test]
    fn forecast_tick_preserves_the_reset_and_only_shows_the_estimate_on_hover() {
        use quota_core::{
            config::{AccountConfig, CredentialRef},
            Batch, Limit, Reset, Source,
        };

        let now = chrono::Utc::now();
        let mut current = Batch::demo_at(now).accounts.remove(0);
        current.source = Source::Live;
        current.meters.truncate(1);
        current.meters[0].id = "5h".into();
        current.meters[0].limit = Limit::Ratio { remaining_percent: 40.0 };
        current.meters[0].reset = Reset::At { at: now + chrono::TimeDelta::hours(2) };
        let mut previous = current.clone();
        previous.observed_at = Some(now - chrono::TimeDelta::seconds(10));
        previous.meters[0].limit = Limit::Ratio { remaining_percent: 44.0 };
        let config = AccountConfig {
            account: current.account.clone(),
            enabled: true,
            credential: CredentialRef::None,
            harness: None,
            base_url: None,
            cli_path: None,
            poll_seconds: 60,
            ttl_seconds: 600,
        };

        for width in [340.0, 428.0] {
            let mut model = Model::from_persisted(
                ui::default_theme(),
                Default::default(),
                vec![config.clone()],
                vec![current.clone()],
            );
            model.previous_snapshots.insert(current.account.id.clone(), previous.clone());
            let catalog = model.display_catalog(std::slice::from_ref(&current));
            model.display_config.reconcile(&catalog);
            model.widget_columns = model.next_widget_columns();
            let ctx = egui::Context::default();
            ctx.set_fonts(font_definitions().unwrap());
            ctx.set_style(ui::style(&model.theme));
            let mut time = 0.0;
            let mut frame = |events| {
                time += 0.25;
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 184.0))),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |ctx| ui::draw(ctx, View::Widget, &mut model, &mut Vec::new()),
                )
            };
            let has_text = |output: &egui::FullOutput, phrase: &str| output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text().contains(phrase))
            });
            let estimate = crate::i18n::text("按最近采样速度，约 2m 用完", "At the recent rate, estimated to run out in 2m");
            let _ = frame(Vec::new());
            let idle = frame(Vec::new());
            assert!(has_text(&idle, "2h"));
            assert!(!has_text(&idle, estimate));
            let tick = idle.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::LineSegment { points, stroke } if stroke.width == 1.5 && points[0].x == points[1].x => {
                    Some(points[0].lerp(points[1], 0.5))
                }
                _ => None,
            }).expect("forecast tick drawn in the quota track");
            let _ = frame(vec![egui::Event::PointerMoved(tick)]);
            let mut hover = frame(Vec::new());
            for _ in 0..6 {
                hover = frame(Vec::new());
            }
            assert!(has_text(&hover, "2h"));
            assert!(has_text(&hover, estimate));
        }
    }

    #[test]
    fn dock_motion_preserves_the_dropped_location_and_reopens_to_exact_bounds() {
        let open = snap::RectPx {
            left: 1000,
            top: 315,
            right: 1428,
            bottom: 510,
        };
        let right = snap::RectPx {
            left: 1410,
            top: 386,
            right: 1428,
            bottom: 438,
        };
        let top = snap::RectPx {
            left: 1188,
            top: 315,
            right: 1240,
            bottom: 333,
        };
        let bounds = |r: snap::RectPx| [r.left, r.top, r.right, r.bottom];
        for handle in [right, top] {
            let mut collapse = DockMotion::new(open, handle, false);
            let mut saw_mid = false;
            let mut settled_rect = open;
            for _ in 0..120 {
                let (r, moving) = collapse.step(1.0 / 60.0, false);
                settled_rect = r;
                if moving
                    && (52..428).contains(&(r.right - r.left))
                    && (52..195).contains(&(r.bottom - r.top))
                {
                    saw_mid = true;
                }
                if !moving {
                    break;
                }
            }
            assert!(saw_mid, "spring dock collapse must smoothly pass through intermediate bounds");
            assert_eq!(bounds(settled_rect), bounds(handle));

            // Mid-flight reversal preserves continuous velocity and lands on exact open bounds.
            let mut interrupted = DockMotion::new(open, handle, false);
            for _ in 0..5 {
                let (_, moving) = interrupted.step(1.0 / 60.0, false);
                assert!(moving);
            }
            let pos_before = interrupted.spring.value();
            interrupted.retarget(open, true, false);
            assert_eq!(interrupted.spring.value(), pos_before);
            let mut final_open = handle;
            let mut still_moving = true;
            for _ in 0..120 {
                let (r, moving) = interrupted.step(1.0 / 60.0, false);
                final_open = r;
                still_moving = moving;
                if !moving {
                    break;
                }
            }
            assert!(!still_moving, "reversed dock spring must settle cleanly");
            assert_eq!(bounds(final_open), bounds(open));

            // Reduced motion snaps in a single step with zero frames needed.
            let mut reduced = DockMotion::new(handle, open, true);
            let (r, moving) = reduced.step(1.0 / 60.0, true);
            assert!(!moving);
            assert_eq!(bounds(r), bounds(open));
        }
    }

    #[test]
    fn magnetic_snap_glides_with_spring_and_settles_to_exact_target() {
        let from = snap::RectPx {
            left: 1188,
            top: 40,
            right: 1260,
            bottom: 112,
        };
        let to = snap::RectPx {
            left: 1200,
            top: 40,
            right: 1272,
            bottom: 112,
        };
        let mut snap = MagneticSnap::new(from, to);
        assert!(!snap.stepped);
        let mut steps = 0;
        let final_rect = loop {
            let (r, moving) = snap.step(1.0 / 60.0, false);
            steps += 1;
            if !moving {
                break r;
            }
            assert!(steps < 120, "magnetic snap failed to settle");
        };
        assert!(steps > 3, "magnetic snap should animate smoothly, took {steps} steps");
        assert_eq!(
            (final_rect.left, final_rect.top, final_rect.right, final_rect.bottom),
            (to.left, to.top, to.right, to.bottom)
        );
    }

    #[test]
    fn docked_tab_moves_on_hover_settles_and_opens_on_click() {
        let ctx = egui::Context::default();
        let theme = ui::default_theme();
        ctx.set_fonts(font_definitions().unwrap());
        ctx.set_style(ui::style(&theme));
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(18.0, 52.0));
        let mut time = 0.0;
        let mut frame = |events| {
            time += 1.0 / 60.0;
            let mut actions = Vec::new();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(rect),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| ui::draw_docked(ctx, snap::Edge::Left, &theme, &mut actions),
            );
            (output, actions)
        };
        for _ in 0..3 {
            frame(Vec::new());
        }
        let (idle, _) = frame(Vec::new());
        assert_eq!(
            idle.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );

        let center = rect.center();
        let (_, actions) = frame(vec![egui::Event::PointerMoved(center)]);
        assert!(actions.is_empty());
        let (hover, actions) = frame(Vec::new());
        assert!(actions.is_empty());
        assert_ne!(idle.shapes, hover.shapes);
        assert!(
            hover.viewport_output[&egui::ViewportId::ROOT].repaint_delay
                <= Duration::from_millis(16)
        );
        for _ in 0..30 {
            let (_, actions) = frame(Vec::new());
            assert!(actions.is_empty());
        }
        let (settled, _) = frame(Vec::new());
        assert_eq!(
            settled.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );

        let button = |pressed| egui::Event::PointerButton {
            pos: center,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let (_, actions) = frame(vec![button(true)]);
        assert!(actions.is_empty());
        let (_, actions) = frame(vec![button(false)]);
        assert!(matches!(&actions[..], [ui::Action::Show(View::Widget)]));
    }

    #[test]
    fn compact_ball_renders_transparent_sdf_orb_and_settles_without_repaints() {
        let mut model = Model::for_test();
        model.appearance.widget.compact_ball = true;
        let side = crate::appearance::WIDGET_BALL_SIZE as f32;
        for ppp in [1.0_f32, 1.5, 2.0] {
            let ctx = egui::Context::default();
            ctx.set_fonts(font_definitions().unwrap());
            ctx.set_style(ui::style(&model.theme));
            ctx.set_pixels_per_point(ppp);
            let phys = (side * ppp).round() as u32;
            let mut painter = SoftwarePainter::default();
            let mut orb_pixels = Vec::new();
            let mut text_pixels = Vec::new();
            let mut settled = false;
            for frame in 0..10 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(side, side),
                        )),
                        events: Vec::new(),
                        time: Some(f64::from(frame) / 60.0),
                        ..Default::default()
                    },
                    |ctx| ui::draw(ctx, View::Widget, &mut model, &mut Vec::new()),
                );
                let params = ui::orb::take_frame_params(&ctx).expect("orb params");
                let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
                if !output.textures_delta.set.is_empty() {
                    let uploads = egui::TexturesDelta {
                        set: output.textures_delta.set,
                        free: Vec::new(),
                    };
                    painter
                        .paint([1, 1], output.pixels_per_point, egui::Color32::TRANSPARENT, &[], &uploads)
                        .unwrap();
                }
                ui::orb::paint_orb(&mut orb_pixels, [phys, phys], &params);
                painter
                    .paint_transparent(&mut text_pixels, [phys, phys], output.pixels_per_point, &primitives)
                    .unwrap();
                ui::orb::composite_over(&mut orb_pixels, &text_pixels);
                if output.viewport_output[&egui::ViewportId::ROOT].repaint_delay
                    >= Duration::from_secs(30)
                {
                    settled = true;
                    break;
                }
            }
            assert!(settled, "Floating Orb at ppp={ppp} must settle to Duration::MAX");
            // All 4 corners strictly transparent (zero square halo).
            let n = phys as usize;
            assert_eq!(orb_pixels[0], 0);
            assert_eq!(orb_pixels[n - 1], 0);
            assert_eq!(orb_pixels[(n - 1) * n], 0);
            assert_eq!(orb_pixels[n * n - 1], 0);
            // Center medallion opaque + typography composited.
            assert_eq!(orb_pixels[(n / 2) * n + (n / 2)].to_le_bytes()[3], 255);
            // Every pixel obeys strict Win32 premultiplied BGRA invariant.
            for &px in &orb_pixels {
                let [b, g, r, a] = px.to_le_bytes();
                assert!(r <= a && g <= a && b <= a);
            }
        }

        if let Some(folder) = std::env::var_os("AI_QUOTA_ORB_EVIDENCE") {
            let folder = Path::new(&folder);
            let _ = std::fs::create_dir_all(folder);
            let now = chrono::Utc::now();
            let base = quota_core::Batch::demo_at(now).accounts.remove(0);
            let make_acct = |id: &str, provider: &str, window: &str, pct: f64, reset_mins: i64| {
                let mut a = base.clone();
                a.account.id = id.into();
                a.account.provider = provider.into();
                a.status = quota_core::Status::Healthy;
                a.observed_at = Some(now);
                a.meters.truncate(1);
                a.meters[0].id = window.into();
                a.meters[0].limit = quota_core::Limit::Ratio {
                    remaining_percent: pct,
                };
                a.meters[0].reset = quota_core::Reset::At {
                    at: now + chrono::TimeDelta::minutes(reset_mins),
                };
                a
            };
            let presets = [
                ("light", ui::default_theme()),
                (
                    "dark",
                    quota_core::Theme {
                        background: "#13171F".into(),
                        surface: "#1D232F".into(),
                        accent: "#7FA8D9".into(),
                        ..ui::default_theme()
                    },
                ),
            ];
            let scenarios: [(&str, f64, &str, &str, bool); 6] = [
                ("healthy64", 64.0, "codex", "5h", false),
                ("full100", 100.0, "claude-code", "5h", false),
                ("low22", 22.0, "opencode-go", "5h", false),
                ("crit8", 8.0, "antigravity", "1w", false),
                ("empty0", 0.0, "antigravity", "1w", false),
                ("hover0", 0.0, "antigravity", "1w", true),
            ];
            let ppp = 2.0_f32;
            let phys = (side * ppp).round() as u32;
            for (mode, theme) in presets {
                for (name, pct, provider, win, hover) in scenarios {
                    let mut m = Model::for_test();
                    m.theme = theme.clone();
                    m.appearance.widget.compact_ball = true;
                    let companion_floor = pct.max(78.0);
                    m.mock_batch.accounts = vec![
                        make_acct("a-main", provider, win, pct, 130),
                        make_acct("a-two", "codex", "5h", companion_floor, 95),
                        make_acct("a-three", "claude-code", "5h", companion_floor.max(85.0), 180),
                        make_acct("a-four", "opendesign", "1w", companion_floor.max(92.0), 2400),
                    ];
                    let ctx = egui::Context::default();
                    ctx.set_fonts(font_definitions().unwrap());
                    ctx.set_style(ui::style(&m.theme));
                    ctx.set_pixels_per_point(ppp);
                    let mut painter = SoftwarePainter::default();
                    let mut orb_px = Vec::new();
                    let mut txt_px = Vec::new();
                    let events = if hover {
                        vec![egui::Event::PointerMoved(egui::pos2(side * 0.5, side * 0.5))]
                    } else {
                        Vec::new()
                    };
                    let mut output = None;
                    for frame in 0..30 {
                        let ev = if frame == 1 { events.clone() } else { Vec::new() };
                        let out = ctx.run(
                            egui::RawInput {
                                screen_rect: Some(egui::Rect::from_min_size(
                                    egui::Pos2::ZERO,
                                    egui::vec2(side, side),
                                )),
                                events: ev,
                                time: Some(f64::from(frame) / 60.0),
                                ..Default::default()
                            },
                            |ctx| ui::draw(ctx, View::Widget, &mut m, &mut Vec::new()),
                        );
                        if !out.textures_delta.set.is_empty() {
                            let uploads = egui::TexturesDelta {
                                set: out.textures_delta.set.clone(),
                                free: Vec::new(),
                            };
                            painter
                                .paint([1, 1], out.pixels_per_point, egui::Color32::TRANSPARENT, &[], &uploads)
                                .unwrap();
                        }
                        output = Some(out);
                    }
                    let out = output.unwrap();
                    let params = ui::orb::take_frame_params(&ctx).expect("orb params");
                    let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
                    ui::orb::paint_orb(&mut orb_px, [phys, phys], &params);
                    painter
                        .paint_transparent(&mut txt_px, [phys, phys], out.pixels_per_point, &prims)
                        .unwrap();
                    ui::orb::composite_over(&mut orb_px, &txt_px);
                    win32::write_bgra_alpha_png(
                        &folder.join(format!("orb-{mode}-{name}.png")),
                        phys,
                        phys,
                        &orb_px,
                    )
                    .unwrap();
                }
            }
        }
    }

    #[test]
    fn compact_ledger_fixture_supports_hidpi_and_anchor_drag() {
        let mut model = Model::for_test();
        let mut accounts: Vec<quota_core::QuotaSnapshot> = serde_json::from_str(include_str!(
            "../../../crates/quota-adapters/tests/fixtures/display/ledger-snapshots.v1.json"
        ))
        .unwrap();
        let now = chrono::Utc::now();
        for row in &mut accounts {
            let offset = now - row.observed_at.unwrap();
            row.observed_at = Some(now);
            for meter in &mut row.meters {
                if let quota_core::Reset::At { at } = &mut meter.reset {
                    *at += offset;
                }
            }
        }
        model.demo_display = Default::default();
        model
            .demo_display
            .reconcile(&model.display_catalog(&accounts));
        model.mock_batch.accounts = accounts;
        model.widget_columns = model.next_widget_columns();
        let evidence = std::env::var_os("AI_QUOTA_DISPLAY_EVIDENCE");
        for (width, height, dpi) in [(340_u32, 184_u32, 1.0_f32), (428, 208, 1.5)] {
            model.appearance.widget.width = width;
            model.appearance.widget.height = height;
            model.widget_toolbar = false;
            let ctx = egui::Context::default();
            ctx.set_fonts(font_definitions().unwrap());
            ctx.set_style(ui::style(&model.theme));
            ctx.set_pixels_per_point(dpi);
            let screen = egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width as f32, height as f32),
            );
            let run_ui = |model: &mut Model, screen_rect, events| {
                let mut actions = Vec::new();
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen_rect),
                        events,
                        ..Default::default()
                    },
                    |ctx| ui::draw(ctx, View::Widget, model, &mut actions),
                );
                (output, actions)
            };
            let mut run = |events| run_ui(&mut model, screen, events);
            let mut painter = SoftwarePainter::default();
            let pixels = [(width as f32 * dpi) as u32, (height as f32 * dpi) as u32];
            let paint = |painter: &mut SoftwarePainter, size, output: egui::FullOutput| {
                let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
                painter
                    .paint(
                        size,
                        output.pixels_per_point,
                        ui::color("#f2efe8"),
                        &primitives,
                        &output.textures_delta,
                    )
                    .unwrap();
            };
            let save = |name: &str, size: [u32; 2], painter: &SoftwarePainter| {
                if let Some(folder) = &evidence {
                    let path = Path::new(folder).join(name);
                    win32::write_bgra_top_down_png(&path, size[0], size[1], painter.pixels())
                        .unwrap();
                }
            };
            for _ in 0..3 {
                let (output, _) = run(Vec::new());
                paint(&mut painter, pixels, output);
            }
            save(&format!("ledger-{width}.png"), pixels, &painter);

            let (idle, _) = run(Vec::new());
            let row_y = |label| {
                idle.shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) if text.galley.text() == label => {
                            Some(text.pos.y + text.galley.size().y / 2.0)
                        }
                        _ => None,
                    })
                    .expect("visible quota row")
            };
            let origin = egui::pos2(width as f32 * 0.55, row_y("CX"));
            let after_od = egui::pos2(width as f32 * 0.55, row_y("OD") + 6.0);
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = run(vec![egui::Event::PointerMoved(origin)]);
            let _ = run(vec![button(origin, true)]);
            let _ = run(vec![egui::Event::PointerMoved(after_od)]);
            let (preview, before_drop) = run(Vec::new());
            let y = |label| {
                preview
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) if text.galley.text() == label => Some(text.pos.y),
                        _ => None,
                    })
                    .unwrap()
            };
            assert!(y("CX") > y("OD"), "moved row is visible before release");
            assert!(
                before_drop.is_empty(),
                "preview must not write configuration"
            );
            if evidence.is_some() && width == 340 {
                paint(&mut painter, pixels, preview);
                save("ledger-drag-preview.png", pixels, &painter);
            }
            let (_, actions) = run(vec![button(after_od, false)]);
            assert!(
                matches!(&actions[..],
                    [ui::Action::EditDisplay {
                        edit: DisplayEdit::Move { item, anchor, placement: Placement::After }, ..
                    }] if item.as_str() == "display:codex-local:main"
                        && anchor.as_str() == "display:opendesign-local:main"
                ),
                "ledger drag at {width}px / {dpi}x"
            );

            let _ = run(vec![egui::Event::PointerMoved(origin)]);
            let _ = run(vec![button(origin, true)]);
            let _ = run(vec![egui::Event::PointerMoved(after_od)]);
            let _ = run(vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]);
            let (_, cancelled) = run(vec![button(after_od, false)]);
            assert!(cancelled.is_empty(), "cancelled drag at {width}px / {dpi}x");

            model.widget_toolbar = true;
            let toggle = egui::pos2(width as f32 - 5.0, height as f32 / 2.0);
            let _ = run_ui(&mut model, screen, vec![egui::Event::PointerMoved(toggle)]);
            let _ = run_ui(&mut model, screen, vec![button(toggle, true)]);
            let (_, actions) = run_ui(&mut model, screen, vec![button(toggle, false)]);
            assert!(matches!(actions.as_slice(), [ui::Action::ToggleMonthly]));
            if evidence.is_some() && width == 340 {
                let (output, _) = run_ui(&mut model, screen, Vec::new());
                paint(&mut painter, pixels, output);
                save("ledger-hover.png", pixels, &painter);
            }

            if evidence.is_some() && width == 340 {
                // Use synthetic colors to show the two-column layout.
                let prior_appearance = model.appearance.clone();
                model.widget_toolbar = false;
                model.appearance.account_colors = [
                    ("opencode-go-app".to_owned(), [36, 100, 187]),
                    ("opencode-go-local".to_owned(), [124, 78, 173]),
                    ("opendesign-local".to_owned(), [26, 124, 88]),
                ]
                .into();
                let (output, _) = run_ui(&mut model, screen, vec![egui::Event::PointerGone]);
                paint(&mut painter, pixels, output);
                save("ledger-month-folded.png", pixels, &painter);
                model.appearance = prior_appearance;
            }
        }
    }

    #[test]
    fn widget_toolbar_and_ball_controls_dispatch_expected_actions() {
        let mut model = Model::for_test();
        let ctx = egui::Context::default();
        ctx.set_fonts(font_definitions().unwrap());
        ctx.set_style(ui::style(&model.theme));
        let frame = |model: &mut Model, events| {
            let mut actions = Vec::new();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(340.0, 184.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| ui::draw(ctx, View::Widget, model, &mut actions),
            );
            (output, actions)
        };
        let click = |model: &mut Model, pos| {
            frame(model, vec![egui::Event::PointerMoved(pos)]);
            let event = |pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            frame(model, vec![event(true)]);
            frame(model, vec![event(false)]).1
        };

        let more = egui::pos2(328.0, 9.0);
        model.click_through = true;
        assert!(click(&mut model, more).is_empty());
        model.click_through = false;
        frame(&mut model, vec![egui::Event::PointerGone]);
        assert!(matches!(
            click(&mut model, more).as_slice(),
            [ui::Action::ToggleWidgetAppearance]
        ));

        use quota_core::config::WidgetInputMode;
        model.widget_toolbar = true;
        model.prefs.widget_input_suspended = true;
        let toolbar = ui::widget_drag_area(340.0);
        let control = |index: u8| {
            egui::pos2(
                toolbar.right() + 9.0 + f32::from(index) * 19.0,
                toolbar.center().y,
            )
        };
        let apply_mode = control(1);
        assert!(matches!(
            click(&mut model, control(4)).as_slice(),
            [ui::Action::SetWidgetBall(true)]
        ));
        for mode in [
            WidgetInputMode::AutoDodge,
            WidgetInputMode::HoverReveal,
            WidgetInputMode::PassThrough,
        ] {
            model.prefs.widget_input_mode = mode;
            model.prefs.widget_input_suspended = true;
            assert!(matches!(
                click(&mut model, apply_mode).as_slice(),
                [ui::Action::ApplyWidgetInput]
            ));
            model.prefs.widget_input_suspended = false;
            model.widget_awake = true;
            assert!(matches!(
                click(&mut model, apply_mode).as_slice(),
                [ui::Action::ApplyWidgetInput]
            ));
        }
        model.prefs.widget_input_mode = WidgetInputMode::Interactive;
        assert!(click(&mut model, apply_mode).is_empty());
    }

    #[test]
    fn widget_view_settles_without_continuous_repaints() {
        let mut model = Model::for_test();
        let w = model.appearance.widget.width;
        let h = model.appearance.widget.height;
        for ppp in [1.0_f32, 1.25, 1.5, 2.0] {
            let ctx = egui::Context::default();
            ctx.set_fonts(font_definitions().unwrap());
            ctx.set_style(ui::style(&model.theme));
            ctx.set_pixels_per_point(ppp);
            let phys_w = ((w as f32) * ppp).round() as u32;
            let phys_h = ((h as f32) * ppp).round() as u32;
            let background = ui::color(&model.theme.background);
            let mut painter = SoftwarePainter::default();
            let mut settled = false;
            for frame in 0..40 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(w as f32, h as f32),
                        )),
                        events: Vec::new(),
                        time: Some(f64::from(frame) / 60.0),
                        ..Default::default()
                    },
                    |ctx| ui::draw(ctx, View::Widget, &mut model, &mut Vec::new()),
                );
                let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
                painter
                    .paint(
                        [phys_w, phys_h],
                        output.pixels_per_point,
                        background,
                        &primitives,
                        &output.textures_delta,
                    )
                    .unwrap();
                let delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
                if delay >= Duration::from_secs(30) {
                    settled = true;
                    break;
                }
            }
            assert!(
                settled,
                "View::Widget at ppp={ppp} requested continuous/short-timer repaints: {:?}",
                ctx.repaint_causes()
            );
            assert!(painter
                .pixels()
                .iter()
                .any(|&pixel| pixel != painter.pixels()[0]));
        }
    }
}
