use std::{path::Path, sync::Arc, time::Duration};

use quota_core::Theme;
use quota_win::{fonts, ipc::View, snap, window as win32};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::{dpi::LogicalSize, event_loop::ActiveEventLoop, window::Window};

use crate::{
    appearance::{WidgetOptions, WIDGET_MAX, WIDGET_MIN},
    software::SoftwarePainter,
    ui,
};

pub struct Renderer {
    painter: SoftwarePainter,
    pub window: Window,
    pub input: egui_winit::State,
    egui: egui::Context,
    styled_theme: Option<Theme>,
}

impl Renderer {
    pub fn new(
        event_loop: &ActiveEventLoop,
        view: View,
        pinned: bool,
        widget_pos: Option<(i32, i32)>,
        dashboard_size: (u32, u32),
        widget_options: &WidgetOptions,
    ) -> Result<Self, String> {
        let widget = view == View::Widget;
        let attrs = Window::default_attributes()
            .with_visible(false)
            .with_decorations(false)
            .with_resizable(true)
            .with_inner_size(view_size(widget, dashboard_size, widget_options))
            .with_title("QuotaMochi");
        let window = event_loop
            .create_window(attrs)
            .map_err(|error| error.to_string())?;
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
        let renderer = Self {
            painter: SoftwarePainter::default(),
            window,
            input,
            egui,
            styled_theme: None,
        };
        renderer.configure(
            view,
            pinned,
            widget_pos,
            dashboard_size,
            widget_options,
            false,
        );
        Ok(renderer)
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
        win32::get_window_origin(self.hwnd())
    }

    pub fn set_pin(&self, pinned: bool) {
        win32::set_always_on_top(self.hwnd(), pinned);
    }

    pub fn set_widget_effects(&self, click_through: bool, opacity: u8) {
        let alpha = (u16::from(opacity) * 255 / 100) as u8;
        win32::set_click_through(self.hwnd(), click_through);
        win32::set_opacity(
            self.hwnd(),
            if click_through { alpha.min(225) } else { alpha },
        );
    }

    pub fn snap_to_work_area(&self, threshold_dp: f32) -> bool {
        snap::snap_window_to_work_area(self.hwnd(), threshold_dp)
    }

    pub fn wants_keyboard_input(&self) -> bool {
        self.egui.wants_keyboard_input()
    }

    pub fn configure(
        &self,
        view: View,
        pinned: bool,
        widget_pos: Option<(i32, i32)>,
        dashboard_size: (u32, u32),
        widget_options: &WidgetOptions,
        change_shape: bool,
    ) {
        let widget = view == View::Widget;
        if change_shape || !widget {
            self.set_widget_effects(false, 100);
        }
        if change_shape {
            self.window.set_visible(false);
            self.window.set_maximized(false);
        }
        let (min, max) = if widget {
            (WIDGET_MIN, Some(WIDGET_MAX))
        } else {
            ((760, 560), None)
        };
        self.window
            .set_min_inner_size(Some(LogicalSize::new(min.0, min.1)));
        self.window
            .set_max_inner_size(max.map(|(w, h)| LogicalSize::new(w, h)));
        if change_shape {
            let _ =
                self.window
                    .request_inner_size(view_size(widget, dashboard_size, widget_options));
        }
        self.set_title(view);
        let hwnd = self.hwnd();
        win32::set_skip_taskbar(hwnd, widget);
        self.set_pin(widget && pinned);
        win32::set_rounded_corners(hwnd);
        if widget {
            self.set_widget_effects(false, widget_options.opacity);
            if let Some((x, y)) = widget_pos {
                win32::position_widget_at(hwnd, x, y);
            } else {
                win32::position_widget_top_right(hwnd);
            }
        } else {
            win32::position_centered(hwnd);
        }
        self.window.set_visible(true);
        if !widget {
            self.window.focus_window();
        }
    }

    pub fn set_title(&self, view: View) {
        self.window.set_title(match view {
            View::Widget => "QuotaMochi · 悬浮窗",
            View::Dashboard => "QuotaMochi",
            View::Theme => "QuotaMochi · 主题设置",
            View::Accounts => "QuotaMochi · 账号与数据源",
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
        let [w, h] = [size.width, size.height];
        self.painter.paint(
            [w, h],
            output.pixels_per_point,
            ui::color(&theme.background),
            &primitives,
            &output.textures_delta,
        )?;
        win32::present_bgra(self.hwnd(), w, h, self.painter.pixels())
            .map_err(|error| format!("GDI presentation: {error}"))?;
        let captured = capture.map_or(Ok(()), |path| {
            win32::write_bgra_top_down_png(path, w, h, self.painter.pixels())
                .map_err(|error| format!("Could not write {}: {error}", path.display()))
        });
        Ok((
            output.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            captured,
        ))
    }
}

fn view_size(
    widget: bool,
    dashboard_size: (u32, u32),
    widget_options: &WidgetOptions,
) -> LogicalSize<u32> {
    if widget {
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
    use super::*;
    use crate::app::Model;
    use quota_core::display::{DisplayEdit, Placement};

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
        let evidence = std::env::var_os("AI_QUOTA_DISPLAY_EVIDENCE");
        for (width, height, dpi) in [(340_u32, 184_u32, 1.0_f32), (428, 208, 1.5)] {
            model.appearance.widget.width = width;
            model.appearance.widget.height = height;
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

            let origin = egui::pos2(10.0, 52.0);
            let after_od = egui::pos2(100.0, 129.0);
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = run(vec![
                egui::Event::PointerMoved(origin),
                button(origin, true),
            ]);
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

            let _ = run(vec![
                egui::Event::PointerMoved(origin),
                button(origin, true),
            ]);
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

            let toggle = egui::pos2(width as f32 - 176.0, 13.0);
            let _ = run(vec![
                egui::Event::PointerMoved(toggle),
                button(toggle, true),
            ]);
            let (_, actions) = run(vec![button(toggle, false)]);
            assert!(matches!(actions.as_slice(), [ui::Action::ToggleMonthly]));

            if evidence.is_some() && width == 340 {
                // Use synthetic colors to show the two-column layout and account picker.
                let prior_appearance = model.appearance.clone();
                model.appearance.show_monthly = false;
                model.appearance.account_colors = [
                    ("opencode-go-app".to_owned(), [36, 100, 187]),
                    ("opencode-go-local".to_owned(), [124, 78, 173]),
                    ("opendesign-local".to_owned(), [26, 124, 88]),
                ]
                .into();
                let (output, _) = run_ui(&mut model, screen, vec![egui::Event::PointerGone]);
                paint(&mut painter, pixels, output);
                save("ledger-month-folded.png", pixels, &painter);

                let picker_pixels = [width, 355];
                let picker_screen =
                    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width as f32, 355.0));
                let more = egui::pos2(width as f32 - 144.0, 13.0);
                for events in [
                    vec![egui::Event::PointerMoved(more), button(more, true)],
                    vec![button(more, false)],
                    vec![egui::Event::PointerGone],
                ] {
                    let (output, _) = run_ui(&mut model, picker_screen, events);
                    paint(&mut painter, picker_pixels, output);
                }
                save("ledger-picker.png", picker_pixels, &painter);
                model.appearance = prior_appearance;
            }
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
        let about = egui::pos2(425.0, 22.0);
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
        let release = dialog
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "打开发布页" => {
                    Some(text.pos + text.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .expect("visible release button");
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
                let size = view_size(view == View::Widget, (1180, 820), &model.appearance.widget);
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
