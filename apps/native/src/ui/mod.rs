use egui::{pos2, Color32, Frame, Rect, TextureHandle, Ui};
use quota_core::{config::StudioPreset, display::DisplayEdit};
use quota_win::ipc::View;
use winit::window::ResizeDirection;

use crate::{appearance::Appearance, model::Model};

pub(crate) mod burn;
mod chrome;
mod display_drag;
mod format;
mod ledger;
mod meter;
pub mod orb;
mod rate;
mod ring;
pub mod spring;
mod tokens;
mod widget_view;
mod widgets;

pub(crate) use ledger::recent_usage;
pub(crate) use widgets::problem_hint;
pub use tokens::{
    color, default_theme, migrate_stock_threshold, preset_name, preset_theme, style, PRESETS,
};
pub(crate) use widget_view::{
    drag_area_for_model as widget_drag_area_for_model, draw_docked_model, draw_widget_motion,
};
#[allow(unused_imports)]
pub(crate) use widget_view::{drag_area as widget_drag_area, drag_area_for as widget_drag_area_for};
#[cfg(test)]
pub(crate) use widget_view::draw_docked;

use tokens::Palette;

pub enum AccountFile {
    CodexLogin,
    ProviderCli,
    HarnessJson,
    HarnessCli,
    AgentSource,
}

pub enum Action {
    Show(View),
    Close,
    Resize(ResizeDirection),
    TogglePin,
    ApplyWidgetInput,
    SetWidgetInput(quota_core::config::WidgetInputMode, bool),
    // Pruned by @widget-ui alongside `widget_view::{draw_guide, settings_behavior}` in Wave 2B.
    #[allow(dead_code)]
    ShowWidgetGuide,
    #[allow(dead_code)]
    FinishWidgetGuide {
        never_again: bool,
    },
    #[allow(dead_code)]
    SetEdgeAutoHide(bool),
    SetWidgetBall(bool),
    Drag,
    RefreshWidget(Option<String>),
    CycleTheme,
    ApplyThemePreset(StudioPreset),
    RotateTheme,
    ToggleBurnSnooze,
    ToggleWidgetAppearance,
    UpdateAppearance(Appearance),
    ToggleMonthly,
    EditDisplay {
        revision: u64,
        edit: DisplayEdit,
    },
}

pub fn draw(ctx: &egui::Context, _view: View, model: &mut Model, actions: &mut Vec<Action>) {
    let p = Palette::new(&model.theme);
    let ball = model.appearance.widget.compact_ball;
    let frame = if ball {
        Frame::new().fill(Color32::TRANSPARENT)
    } else {
        Frame::new().fill(p.surface)
    };
    egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
        if !ball {
            paint_background(ui, ui.max_rect(), model);
        }
        widget_view::draw(ui, model, actions);
    });
}

fn paint_background(ui: &Ui, rect: Rect, model: &Model) {
    let id = egui::Id::new("appearance-background-image");
    let Some((settings, image)) = model
        .appearance
        .background
        .as_ref()
        .zip(model.background.as_ref())
    else {
        ui.ctx()
            .data_mut(|data| data.remove::<(u64, TextureHandle)>(id));
        return;
    };
    if settings.opacity == 0 || !rect.is_positive() {
        return;
    }
    let texture = ui
        .ctx()
        .data(|data| data.get_temp::<(u64, TextureHandle)>(id));
    let handle = match texture {
        Some((revision, handle)) if revision == model.background_revision => handle,
        _ => {
            let handle = ui.ctx().load_texture(
                "appearance-background",
                image.clone(),
                egui::TextureOptions::LINEAR,
            );
            ui.ctx()
                .data_mut(|data| data.insert_temp(id, (model.background_revision, handle.clone())));
            handle
        }
    };
    let texture_size = handle.size_vec2();
    let scale = (rect.width() / texture_size.x).max(rect.height() / texture_size.y);
    let half = rect.size() / (texture_size * scale) * 0.5;
    let uv = Rect::from_center_size(pos2(0.5, 0.5), half * 2.0);
    ui.painter().image(
        handle.id(),
        rect,
        uv,
        Color32::from_white_alpha((u16::from(settings.opacity) * 255 / 100) as u8),
    );
}
