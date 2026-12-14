use std::{
    cell::Cell,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use quota_core::Theme;
use quota_win::{fonts, ipc::View, overlay::LayeredOverlay, snap, window as win32};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::{
    dpi::{LogicalSize, PhysicalPosition},
    event_loop::ActiveEventLoop,
    platform::windows::WindowAttributesExtWindows,
    window::{Icon, Window, WindowLevel},
};

use crate::{
    appearance::{WidgetOptions, WIDGET_MAX, WIDGET_MIN},
    software::SoftwarePainter,
    ui,
};

pub struct Renderer {
    painter: SoftwarePainter,
    spark_spill: Option<SparkSpill>,
    pub window: Window,
    pub input: egui_winit::State,
    egui: egui::Context,
    styled_theme: Option<Theme>,
    last_frame_size: [u32; 2],
    theme_wipe: Option<ThemeWipe>,
    main_origin: Option<PhysicalPosition<i32>>,
    main_maximized: bool,
    main_entrance: Option<Instant>,
    dock: Option<snap::WidgetDock>,
    dock_motion: Option<DockMotion>,
    cursor_passthrough: Cell<bool>,
    applied_widget_effects: Cell<Option<(bool, u8)>>,
    is_widget: bool,
    compact_ball: bool,
    ball_region_size: Option<(i32, i32)>,
    widget_min_size: (u32, u32),
    widget_keep_right: bool,
}

pub(crate) const DOCK_FRAME_INTERVAL: Duration = Duration::from_millis(16);
const DOCK_DURATION: Duration = Duration::from_millis(240);
const THEME_WIPE_DURATION: Duration = Duration::from_millis(200);
const THEME_PREVIEW_DURATION: Duration = Duration::from_millis(180);
const MAIN_ENTRANCE_DURATION: Duration = Duration::from_millis(160);
const TEXT_SHIMMER: &str = "theme-wipe-numerals";

struct ThemeWipe {
    started: Instant,
    old: Vec<u32>,
    size: [u32; 2],
    rect: Option<egui::Rect>,
}

struct SparkSpill {
    window: LayeredOverlay,
    pixels: Vec<u32>,
}

pub(crate) fn theme_text_shimmer(ctx: &egui::Context) -> f32 {
    ctx.data(|data| data.get_temp::<f32>(egui::Id::new(TEXT_SHIMMER))).unwrap_or(0.0)
}

impl ThemeWipe {
    fn duration(&self) -> Duration {
        if self.rect.is_some() {
            THEME_PREVIEW_DURATION
        } else {
            THEME_WIPE_DURATION
        }
    }

    fn compose(&self, pixels: &mut [u32], ppp: f32, now: Instant) {
        let [w, h] = self.size;
        let [w, h] = [w as usize, h as usize];
        let area = self.rect.unwrap_or_else(|| {
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32 / ppp, h as f32 / ppp))
        });
        let (x0, x1) = ((area.left() * ppp) as usize, ((area.right() * ppp) as usize).min(w));
        let (y0, y1) = ((area.top() * ppp) as usize, ((area.bottom() * ppp) as usize).min(h));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let progress = now.saturating_duration_since(self.started).as_secs_f32()
            / self.duration().as_secs_f32();
        if progress >= 1.0 {
            return;
        }
        for y in y0..y1 {
            let row = y * w;
            for (dest, old) in pixels[row + x0..row + x1]
                .iter_mut()
                .zip(&self.old[row + x0..row + x1])
            {
                *dest = blend_rgb(*old, *dest, progress);
            }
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
    start: Instant,
    next_frame: Instant,
    from: snap::RectPx,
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

impl DockMotion {
    fn new(from: snap::RectPx, to: snap::RectPx, opening: bool) -> Self {
        let now = Instant::now();
        Self {
            start: now,
            next_frame: now,
            from,
            to,
            opening,
        }
    }

    fn geometry(&self, progress: f32) -> snap::RectPx {
        let timing = if self.opening {
            1.0 - (1.0 - progress).powi(3)
        } else {
            progress * progress * (3.0 - 2.0 * progress)
        };
        let blend = |from: i32, to: i32| from + ((to - from) as f32 * timing).round() as i32;
        snap::RectPx {
            left: blend(self.from.left, self.to.left),
            top: blend(self.from.top, self.to.top),
            right: blend(self.from.right, self.to.right),
            bottom: blend(self.from.bottom, self.to.bottom),
        }
    }
}

impl Renderer {
    pub fn new(
        event_loop: &ActiveEventLoop,
        view: View,
        pinned: bool,
        widget_pos: Option<(i32, i32)>,
        dashboard_size: (u32, u32),
        widget_options: &WidgetOptions,
        initial_passthrough: bool,
    ) -> Result<Self, String> {
        let icon = win32::application_icon_rgba()
            .and_then(|(rgba, width, height)| Icon::from_rgba(rgba, width, height).ok());
        let attrs = Window::default_attributes()
            .with_visible(false)
            .with_decorations(false)
            .with_resizable(true)
            .with_inner_size(view_size(view, dashboard_size, widget_options))
            .with_title("QuotaMochi")
            .with_window_icon(icon.clone())
            .with_taskbar_icon(icon);
        let window = event_loop
            .create_window(attrs)
            .map_err(|error| error.to_string())?;
        let mut renderer = Self::with_window(window)?;
        renderer.configure(
            view,
            pinned,
            widget_pos,
            dashboard_size,
            widget_options,
            false,
            initial_passthrough,
        );
        Ok(renderer)
    }

    fn with_window(window: Window) -> Result<Self, String> {
        let egui = egui::Context::default();
        egui.set_fonts(font_definitions()?);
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
            spark_spill: None,
            window,
            input,
            egui,
            styled_theme: None,
            last_frame_size: [0, 0],
            theme_wipe: None,
            main_origin: None,
            main_maximized: false,
            main_entrance: None,
            dock: None,
            dock_motion: None,
            cursor_passthrough: Cell::new(false),
            applied_widget_effects: Cell::new(None),
            is_widget: false,
            compact_ball: false,
            ball_region_size: None,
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
        match &self.dock {
            Some(dock) => Some((dock.expanded.left, dock.expanded.top)),
            None => win32::get_window_origin(self.hwnd()),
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
        let applied = win32::set_widget_input(hwnd, click_through, alpha);
        win32::set_skip_taskbar(hwnd, self.is_widget);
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
        const THRESHOLD_DP: f32 = 12.0;
        let dock = (collapse && !self.compact_ball)
            .then(|| snap::widget_dock(self.hwnd(), THRESHOLD_DP))
            .flatten();
        if let Some((dock, from)) = dock.zip(snap::widget_rect(self.hwnd())) {
            self.end_spark_spill();
            self.window.set_min_inner_size(None::<LogicalSize<u32>>);
            self.window.set_resizable(false);
            self.invalidate_widget_effects();
            self.dock_motion = Some(DockMotion::new(from, dock.tab, false));
            self.dock = Some(dock);
            self.window.request_redraw();
            return;
        }
        snap::snap_window_to_work_area(self.hwnd(), THRESHOLD_DP);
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
        if animate {
            if !self
                .dock_motion
                .as_ref()
                .is_some_and(|motion| motion.opening)
            {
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

    pub fn sync_window_region(&mut self) {
        let desired = if self.compact_ball && self.dock.is_none() {
            let size = self.window.inner_size();
            Some((size.width as i32, size.height as i32))
        } else {
            None
        };
        if desired != self.ball_region_size
            && win32::set_elliptical_window_region(self.hwnd(), desired)
        {
            self.ball_region_size = desired;
        }
    }

    pub fn dock_animating(&self) -> bool {
        self.dock_motion.is_some()
    }

    pub fn advance_dock_motion(&mut self, now: Instant) -> Option<DockFrame> {
        let hwnd = self.hwnd();
        let dock = self.dock.as_ref()?;
        let motion = self.dock_motion.as_mut()?;
        let progress = (now.saturating_duration_since(motion.start).as_secs_f32()
            / DOCK_DURATION.as_secs_f32())
        .min(1.0);
        let rect = motion.geometry(progress);
        if now >= motion.next_frame || progress == 1.0 {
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
        if progress == 1.0 {
            if motion.opening {
                self.finish_expansion();
            } else {
                self.dock_motion = None;
            }
            return None;
        }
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
        view: View,
        pinned: bool,
        widget_pos: Option<(i32, i32)>,
        dashboard_size: (u32, u32),
        widget_options: &WidgetOptions,
        change_shape: bool,
        initial_passthrough: bool,
    ) {
        let widget = view == View::Widget;
        if change_shape && widget {
            self.main_origin = self.window.outer_position().ok();
            self.main_maximized = self.window.is_maximized();
        }
        self.is_widget = widget;
        self.compact_ball = widget && widget_options.compact_ball;
        if change_shape {
            self.end_spark_spill();
            self.theme_wipe = None;
            self.main_entrance = None;
            self.window.set_visible(false);
            self.dock_motion = None;
            if self.dock.take().is_some() {
                self.window.set_resizable(true);
            }
            self.window.set_maximized(false);
        }
        let (min, max) = if self.compact_ball {
            let dimensions = (widget_options.width, widget_options.height);
            (dimensions, Some(dimensions))
        } else if widget {
            let scaled = |(w, h)| (widget_options.scaled(w), widget_options.scaled(h));
            (scaled(WIDGET_MIN), Some(scaled(WIDGET_MAX)))
        } else {
            ((760, 560), None)
        };
        self.egui.set_zoom_factor(if widget {
            f32::from(widget_options.scale) / 100.0
        } else {
            1.0
        });
        self.window.set_resizable(!self.compact_ball);
        self.window.set_max_inner_size(None::<LogicalSize<u32>>);
        self.window
            .set_min_inner_size(Some(LogicalSize::new(min.0, min.1)));
        self.window
            .set_max_inner_size(max.map(|(w, h)| LogicalSize::new(w, h)));
        if change_shape {
            let _ = self
                .window
                .request_inner_size(view_size(view, dashboard_size, widget_options));
        }
        self.set_title(view);
        let hwnd = self.hwnd();
        self.set_pin(widget && pinned);
        win32::set_rounded_corners(hwnd);
        self.sync_window_region();
        let click_through = widget && initial_passthrough;
        let opacity = if widget { widget_options.opacity } else { 100 };
        self.set_widget_effects(click_through, opacity);
        if widget {
            if let Some((x, y)) = widget_pos {
                win32::position_widget_at(hwnd, x, y);
            } else {
                win32::position_widget_top_right(hwnd);
            }
        } else if let Some(origin) = self.main_origin {
            win32::position_widget_at(hwnd, origin.x, origin.y);
        } else {
            win32::position_centered(hwnd);
        }
        self.window.set_visible(true);
        self.set_widget_effects(click_through, opacity);
        if !widget {
            if self.main_maximized {
                self.window.set_maximized(true);
            }
            self.window.focus_window();
        }
    }

    pub fn start_main_entrance(&mut self) {
        self.main_entrance = Some(Instant::now());
    }

    pub fn finish_main_entrance(&mut self) {
        if self.main_entrance.take().is_some() {
            self.set_widget_effects(false, 100);
        }
    }

    pub fn set_title(&self, view: View) {
        use crate::i18n::text;
        self.window.set_title(match view {
            View::Widget => text("QuotaMochi · 悬浮窗", "QuotaMochi · Floating widget"),
            View::WidgetSettings => text("QuotaMochi · 外观与设置", "QuotaMochi · Appearance & settings"),
            View::Dashboard => "QuotaMochi",
            View::Theme => text("QuotaMochi · 主题设置", "QuotaMochi · Theme studio"),
            View::Accounts => text(
                "QuotaMochi · 账号与数据源",
                "QuotaMochi · Accounts & connections",
            ),
        });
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
        self.painter.paint(
            [w, h],
            output.pixels_per_point,
            ui::color(&theme.background),
            &primitives,
            &output.textures_delta,
        )?;
        self.last_frame_size = [w, h];
        if let Some(wipe) = &self.theme_wipe {
            wipe.compose(self.painter.pixels_mut(), output.pixels_per_point, now);
        }
        if let Some(start) = self.main_entrance {
            let progress = (now.saturating_duration_since(start).as_secs_f32()
                / MAIN_ENTRANCE_DURATION.as_secs_f32())
                .min(1.0);
            let alpha = (100.0 * (1.0 - (1.0 - progress).powi(3))).round() as u8;
            if progress >= 1.0 || !self.update_widget_effects(false, alpha) {
                self.finish_main_entrance();
            }
        }
        win32::present_bgra(self.hwnd(), w, h, self.painter.pixels())
            .map_err(|error| format!("GDI presentation: {error}"))?;
        let discharge = ui::burn::take_discharge(&self.egui);
        self.update_spark_spill(discharge, [w, h], output.pixels_per_point);
        let captured = capture.map_or(Ok(()), |path| {
            win32::write_bgra_top_down_png(path, w, h, self.painter.pixels())
                .map_err(|error| format!("Could not write {}: {error}", path.display()))
        });
        let mut delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        if self.theme_wipe.is_some() || self.main_entrance.is_some() {
            delay = delay.min(Duration::from_millis(16));
        }
        Ok((delay, captured))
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
            || !self.is_widget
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

    pub fn start_theme_wipe(&mut self, rect: Option<egui::Rect>) {
        if !self.painter.pixels().is_empty() && self.dock.is_none() && self.dock_motion.is_none() {
            self.theme_wipe = Some(ThemeWipe {
                started: Instant::now(),
                old: self.painter.pixels().to_vec(),
                size: self.last_frame_size,
                rect,
            });
        }
    }

    pub fn stop_theme_wipe(&mut self) {
        self.theme_wipe = None;
    }
}

fn view_size(
    view: View,
    dashboard_size: (u32, u32),
    widget_options: &WidgetOptions,
) -> LogicalSize<u32> {
    if view == View::Widget {
        LogicalSize::new(widget_options.width, widget_options.height)
    } else {
        LogicalSize::new(
            dashboard_size.0.clamp(760, 2560),
            dashboard_size.1.clamp(560, 1600),
        )
    }
}

fn font_definitions() -> Result<egui::FontDefinitions, String> {
    let fonts =
        fonts::load().map_err(|error| format!("Could not map the Windows CJK font: {error}"))?;
    let mut definitions = egui::FontDefinitions::empty();
    for (name, bytes, index) in [
        ("Segoe UI", fonts.segoe, 0),
        (
            "Microsoft YaHei UI / SimHei",
            Some(fonts.cjk),
            fonts.cjk_index,
        ),
        ("System Mono", fonts.consolas, 0),
        ("Segoe UI Semibold", fonts.segoe_semibold, 0),
        ("Microsoft YaHei UI Bold", fonts.cjk_bold, 1),
        ("Bahnschrift", fonts.bahnschrift, 0),
    ] {
        if let Some(bytes) = bytes {
            definitions.font_data.insert(
                name.into(),
                Arc::new(egui::FontData {
                    index,
                    ..egui::FontData::from_static(bytes)
                }),
            );
        }
    }
    let proportional = definitions
        .families
        .get_mut(&egui::FontFamily::Proportional)
        .unwrap();
    if fonts.segoe.is_some() {
        proportional.push("Segoe UI".into());
    }
    proportional.push("Microsoft YaHei UI / SimHei".into());
    let mut monospace = proportional.clone();
    let mut semibold = proportional.clone();
    let mut numbers = proportional.clone();
    if fonts.consolas.is_some() {
        monospace.insert(0, "System Mono".into());
    }
    if fonts.cjk_bold.is_some() {
        semibold.insert(0, "Microsoft YaHei UI Bold".into());
    }
    if fonts.segoe_semibold.is_some() {
        semibold.insert(0, "Segoe UI Semibold".into());
    }
    if fonts.bahnschrift.is_some() {
        numbers.insert(0, "Bahnschrift".into());
    }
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
mod tests {
    #[test]
    fn theme_transition_interpolates_only_the_preview_and_settles() {
        use super::*;

        let start = Instant::now();
        let old = 0xff496177;
        let incoming = 0xffeee9db;
        let region = egui::Rect::from_min_max(egui::pos2(10.0, 4.0), egui::pos2(140.0, 20.0));
        let wipe = ThemeWipe {
            started: start,
            old: vec![old; 150 * 24],
            size: [150, 24],
            rect: Some(region),
        };
        let mut pixels = vec![incoming; 150 * 24];
        wipe.compose(&mut pixels, 1.0, start + wipe.duration() / 2);
        assert_eq!(pixels[8 * 150 + 100], blend_rgb(old, incoming, 0.5));
        assert_eq!(pixels[8 * 150 + 4], incoming);
        pixels.fill(incoming);
        wipe.compose(&mut pixels, 1.0, start + wipe.duration());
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
        let mut renderer = Renderer::with_window(window).unwrap();
        renderer.is_widget = true;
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
                ui::default_theme(), Default::default(), vec![config.clone()],
                vec![current.clone()], Vec::new(),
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
            let collapse = DockMotion::new(open, handle, false);
            let expand = DockMotion::new(handle, open, true);
            assert_eq!(bounds(collapse.geometry(0.0)), bounds(open));
            assert_eq!(bounds(collapse.geometry(1.0)), bounds(handle));
            assert_eq!(bounds(expand.geometry(0.0)), bounds(handle));
            assert_eq!(bounds(expand.geometry(1.0)), bounds(open));
            let between = collapse.geometry(0.5);
            assert!((52..428).contains(&(between.right - between.left)));
            assert!((52..195).contains(&(between.bottom - between.top)));
        }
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
        assert_eq!(
            hover.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::ZERO
        );
        for _ in 0..12 {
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
    fn widget_more_and_main_return_toggle_directly_and_keep_the_settings_subtab() {
        let mut model = Model::for_test();
        let ctx = egui::Context::default();
        ctx.set_fonts(font_definitions().unwrap());
        ctx.set_style(ui::style(&model.theme));
        let evidence = std::env::var_os("AI_QUOTA_DISPLAY_EVIDENCE");
        let painter = evidence
            .as_ref()
            .map(|_| std::cell::RefCell::new(SoftwarePainter::default()));
        let frame = |model: &mut Model, view, events| {
            let size = if view == View::Widget { [340, 184] } else { [940, 660] };
            let mut actions = Vec::new();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(size[0] as f32, size[1] as f32),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| ui::draw(ctx, view, model, &mut actions),
            );
            if let Some(painter) = &painter {
                let primitives = ctx.tessellate(output.shapes.clone(), output.pixels_per_point);
                painter.borrow_mut().paint(
                    size,
                    output.pixels_per_point,
                    ui::color(&model.theme.background),
                    &primitives,
                    &output.textures_delta,
                ).unwrap();
            }
            (output, actions)
        };
        let label = |output: &egui::FullOutput, wanted: &str| {
            output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == wanted => {
                    Some(text.pos + text.galley.size() / 2.0)
                }
                _ => None,
            })
        };
        let click = |model: &mut Model, view, pos| {
            frame(model, view, vec![egui::Event::PointerMoved(pos)]);
            let event = |pressed| egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            };
            frame(model, view, vec![event(true)]);
            frame(model, view, vec![event(false)]).1
        };

        let more = egui::pos2(328.0, 9.0);
        model.click_through = true;
        assert!(click(&mut model, View::Widget, more).is_empty());
        model.click_through = false;
        for round_trip in 0..5 {
            frame(&mut model, View::Widget, vec![egui::Event::PointerGone]);
            assert!(matches!(click(&mut model, View::Widget, more).as_slice(),
                             [ui::Action::ToggleWidgetAppearance]));
            let (mut main, _) = frame(&mut model, View::WidgetSettings, vec![egui::Event::PointerGone]);
            if round_trip == 0 {
                let settings = label(&main, crate::i18n::text("设置", "Settings")).unwrap();
                assert!(click(&mut model, View::WidgetSettings, settings).is_empty());
                main = frame(&mut model, View::WidgetSettings, Vec::new()).0;
                if let (Some(directory), Some(painter)) = (&evidence, &painter) {
                    let path = Path::new(directory).join("appearance-settings-subtab.png");
                    win32::write_bgra_top_down_png(&path, 940, 660, painter.borrow().pixels()).unwrap();
                }
                assert!(label(&main, crate::i18n::text("额度采样周期", "Quota sampling interval")).is_some());
                let interval = label(&main, crate::i18n::text("60 秒", "60 s")).unwrap();
                assert!(click(&mut model, View::WidgetSettings, interval).is_empty());
                let (options, _) = frame(&mut model, View::WidgetSettings, Vec::new());
                assert!(label(&options, crate::i18n::text("10 秒", "10 s")).is_some());
                let thirty = label(&options, crate::i18n::text("30 秒", "30 s")).unwrap();
                let update = click(&mut model, View::WidgetSettings, thirty);
                let [ui::Action::UpdateAppearance(changed)] = update.as_slice() else {
                    panic!("Selecting 30 seconds did not dispatch an appearance update");
                };
                assert_eq!(changed.sample_interval_seconds, 30);
                model.appearance = changed.clone();
                main = frame(&mut model, View::WidgetSettings, Vec::new()).0;
            }
            assert!(label(&main, crate::i18n::text("语言", "Language")).is_some());
            let back = label(&main, crate::i18n::text("回到悬浮窗", "Back to widget")).unwrap();
            assert!(matches!(click(&mut model, View::WidgetSettings, back).as_slice(),
                             [ui::Action::ToggleWidgetAppearance]));
        }

        use quota_core::config::WidgetInputMode;
        model.widget_toolbar = true;
        model.prefs.widget_input_suspended = true;
        let toolbar = ui::widget_drag_area(340.0);
        let control = |index: u8| {
            egui::pos2(toolbar.right() + 9.0 + f32::from(index) * 19.0, toolbar.center().y)
        };
        let apply_mode = control(1);
        assert!(matches!(
            click(&mut model, View::Widget, control(4)).as_slice(),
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
                click(&mut model, View::Widget, apply_mode).as_slice(),
                [ui::Action::ApplyWidgetInput]
            ));
            model.prefs.widget_input_suspended = false;
            model.widget_awake = true;
            assert!(matches!(
                click(&mut model, View::Widget, apply_mode).as_slice(),
                [ui::Action::ApplyWidgetInput]
            ));
        }
        model.prefs.widget_input_mode = WidgetInputMode::Interactive;
        assert!(click(&mut model, View::Widget, apply_mode).is_empty());
    }

    #[test]
    fn studio_effect_sections_can_reopen_and_the_rate_scrubs_while_dragging() {
        let (done, finished) = std::sync::mpsc::channel();
        let render = std::thread::spawn(move || {
            let mut model = Model::for_test();
            let ctx = egui::Context::default();
            ctx.set_fonts(font_definitions().unwrap());
            ctx.set_style(ui::style(&model.theme));
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1180.0, 920.0));
            let mut time = 0.0;
            let mut frame = |events| {
                time += 1.0 / 60.0;
                let mut actions = Vec::new();
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |ctx| ui::draw(ctx, View::WidgetSettings, &mut model, &mut actions),
                );
                (output, actions)
            };
            let label = |output: &egui::FullOutput, wanted: &str| {
                output.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == wanted => {
                        Some(text.pos + text.galley.size() / 2.0)
                    }
                    _ => None,
                })
            };
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            let mut main = frame(Vec::new()).0;
            for (heading, field) in [
                (crate::i18n::text("自定义特效与预设", "Customize effects & presets"),
                 crate::i18n::text("粒子上限", "Particle cap")),
                (crate::i18n::text("额度颜色与阈值", "Quota colors & thresholds"),
                 crate::i18n::text("紧迫 ≤", "Urgent ≤")),
            ] {
                for expanded in [true, false, true, false] {
                    let point = label(&main, heading).unwrap();
                    frame(vec![egui::Event::PointerMoved(point)]);
                    frame(vec![button(point, true)]);
                    frame(vec![button(point, false)]);
                    main = frame(Vec::new()).0;
                    assert_eq!(label(&main, field).is_some(), expanded, "{heading}");
                }
            }

            let unit = label(&main, crate::i18n::text("%/分", "pp/min")).unwrap();
            let start = egui::pos2(36.0, unit.y);
            let end = egui::pos2(unit.x - 32.0, unit.y);
            frame(vec![egui::Event::PointerMoved(start)]);
            frame(vec![button(start, true)]);
            let (_, actions) = frame(vec![egui::Event::PointerMoved(end)]);
            assert!(actions.iter().any(|action| matches!(action, ui::Action::ScrubBurn(rate) if *rate >= 4.0)));
            frame(vec![button(end, false)]);
            done.send(()).unwrap();
        });
        match finished.recv_timeout(Duration::from_secs(8)) {
            Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => render.join().unwrap(),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => panic!("The studio stopped responding during an input frame"),
        }
    }

    #[test]
    fn about_offers_the_release_page_as_a_user_action() {
        let mut model = Model::for_test();
        model.updates.status = crate::updates::Status::Checked(quota_adapters::releases::Release {
            tag: "v1.2.3".into(),
            url: "https://github.com/owner/repo/releases/tag/v1.2.3".into(),
            update_available: true,
        });
        let ctx = egui::Context::default();
        ctx.set_fonts(font_definitions().unwrap());
        ctx.set_style(ui::style(&model.theme));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(940.0, 660.0));
        let mut draw = |events| {
            let mut actions = Vec::new();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| ui::draw(ctx, View::Dashboard, &mut model, &mut actions),
            );
            (output, actions)
        };
        let click = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let visible_label = |output: &egui::FullOutput, label: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .expect("visible button label")
        };
        let (titlebar, _) = draw(Vec::new());
        let about = visible_label(&titlebar, "关于");
        let _ = draw(vec![egui::Event::PointerMoved(about)]);
        let _ = draw(Vec::new());
        let _ = draw(vec![click(about, true)]);
        let _ = draw(vec![click(about, false)]);
        assert!(ctx
            .data(|data| data.get_temp::<bool>(egui::Id::new("about-app")))
            .is_some_and(|open| open));
        let _ = draw(Vec::new());
        let (dialog, actions) = draw(Vec::new());
        assert!(actions.is_empty());
        let release = visible_label(&dialog, "打开发布页");
        let _ = draw(vec![egui::Event::PointerMoved(release)]);
        let _ = draw(vec![click(release, true)]);
        let (_, actions) = draw(vec![click(release, false)]);
        assert!(matches!(actions.as_slice(), [ui::Action::OpenReleasePage]));
    }

    #[test]
    fn native_views_settle_without_continuous_repaints() {
        let mut model = Model::for_test();
        for ppp in [1.0_f32, 1.25, 1.5, 2.0] {
            for view in [View::Widget, View::Dashboard, View::Theme, View::Accounts] {
                let ctx = egui::Context::default();
                ctx.set_fonts(font_definitions().unwrap());
                ctx.set_style(ui::style(&model.theme));
                ctx.set_pixels_per_point(ppp);
                let size = view_size(view, (1180, 820), &model.appearance.widget);
                let phys_w = ((size.width as f32) * ppp).round() as u32;
                let phys_h = ((size.height as f32) * ppp).round() as u32;
                let background = ui::color(&model.theme.background);
                let mut painter = SoftwarePainter::default();
                let mut settled = false;
                for frame in 0..40 {
                    // A stationary pointer over the first ledger row must let the view settle.
                    let events = if frame == 0 && view == View::Dashboard {
                        vec![egui::Event::PointerMoved(egui::pos2(350.0, 282.0))]
                    } else {
                        Vec::new()
                    };
                    let output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(size.width as f32, size.height as f32),
                            )),
                            events,
                            time: Some(f64::from(frame) / 60.0),
                            ..Default::default()
                        },
                        |ctx| ui::draw(ctx, view, &mut model, &mut Vec::new()),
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
                    if (view != View::Dashboard || frame >= 30) && delay >= Duration::from_secs(30)
                    {
                        settled = true;
                        break;
                    }
                }
                assert!(
                    settled,
                    "{view:?} at ppp={ppp} requested continuous/short-timer repaints: {:?}",
                    ctx.repaint_causes()
                );
                assert!(painter
                    .pixels()
                    .iter()
                    .any(|&pixel| pixel != painter.pixels()[0]));
            }
        }
    }
}
