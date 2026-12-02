use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, Frame, Margin, Rect, ScrollArea, Sense, TextureHandle,
    TopBottomPanel, Ui,
};
use quota_core::{display::DisplayEdit, Theme};
use quota_win::ipc::View;
use winit::window::ResizeDirection;

use crate::{appearance::Appearance, model::Model};

mod about_view;
mod accounts_view;
pub(crate) mod burn;
mod chrome;
mod dashboard_view;
mod display_drag;
mod display_picker;
mod ledger;
mod theme_view;
mod tokens;
mod widget_view;
mod widgets;

pub(crate) use ledger::recent_usage;
pub use tokens::{color, default_theme, migrate_stock_threshold, style};
pub(crate) use widget_view::{drag_area as widget_drag_area, draw_docked, draw_widget_motion};

use chrome::{at, brand, hit, icon_button, pill, rule, tab, text, Icon};
use tokens::{semibold, Palette};

pub enum AccountFile {
    CodexLogin,
    ProviderCli,
    HarnessJson,
    HarnessCli,
}

pub enum Action {
    Show(View),
    ShowAccountDetail(String),
    ShowProviderAccounts(String),
    Close,
    Minimize,
    ToggleMaximize,
    Resize(ResizeDirection),
    TogglePin,
    ToggleClickThrough,
    SetEdgeAutoHide(bool),
    Drag,
    RefreshAll,
    RefreshAccount(String),
    Select(Option<String>),
    SaveAndApplyTheme {
        theme: Theme,
        snap_enabled: bool,
        pinned_default: bool,
    },
    ImportThemeDialog,
    ExportThemeDialog,
    ImportLayoutDialog,
    ChooseBackground,
    PreviewBurn,
    UpdateAppearance(Appearance),
    ToggleMonthly,
    SetAccountColor {
        account_id: String,
        color: Option<[u8; 3]>,
    },
    CheckRelease,
    SetUpdateOnStartup(bool),
    OpenProject,
    OpenReleasePage,
    EditDisplay {
        revision: u64,
        edit: DisplayEdit,
    },
    SetDemo(bool),
    ConnectLocal,
    ConnectAntigravity,
    OpenAntigravity,
    OpenCodexLogin,
    OpenHelp(&'static str),
    BrowseAccountFile(AccountFile),
    SaveAccountForm,
    ToggleAccountEnabled {
        id: String,
        enabled: bool,
    },
    DeleteAccount(String),
}

pub fn draw(ctx: &egui::Context, view: View, model: &mut Model, actions: &mut Vec<Action>) {
    let p = Palette::new(&model.theme);
    let frame = Frame::new().fill(p.canvas);
    if view == View::Widget {
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            paint_background(ui, ui.max_rect(), model);
            widget_view::draw(ui, model, actions);
        });
        return;
    }

    TopBottomPanel::top("main-title")
        .exact_height(44.0)
        .frame(frame)
        .show(ctx, |ui| titlebar(ui, model, view, p, actions));
    if view == View::Dashboard && model.appearance.dashboard_footer {
        TopBottomPanel::bottom("ledger-status")
            .exact_height(28.0)
            .frame(frame)
            .show(ctx, |ui| dashboard_view::footer(ui, model, p));
    }

    egui::CentralPanel::default()
        .frame(frame.inner_margin(Margin::symmetric(24, 0)))
        .show(ctx, |ui| {
            if view == View::Dashboard {
                paint_background(ui, ui.max_rect().expand2(vec2(24.0, 0.0)), model);
            }
            ui.spacing_mut().scroll.bar_width = 5.0;
            let mut draw = |ui: &mut Ui| match view {
                View::Dashboard => dashboard_view::draw(ui, model, actions),
                View::Theme => {
                    ui.add_space(16.0);
                    theme_view::draw(ui, model, actions)
                }
                View::Accounts => {
                    ui.add_space(16.0);
                    accounts_view::draw(ui, model, actions)
                }
                View::Widget => unreachable!(),
            };
            if view == View::Dashboard || ui.available_width() < 900.0 {
                ScrollArea::vertical()
                    .id_salt(("main-surface", view == View::Dashboard))
                    .auto_shrink([false, false])
                    .show(ui, draw);
            } else {
                draw(ui);
            }
        });
    resize_edges(ctx, actions);
    about_view::draw(ctx, &model.updates, p, actions);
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

fn titlebar(ui: &mut Ui, model: &Model, view: View, p: Palette, actions: &mut Vec<Action>) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
    rule(ui, r, p.line);
    brand(ui, at(r, 16.0, 12.0, 16.0, 16.0), p);
    text(
        ui,
        at(r, 40.0, 0.0, 78.0, 44.0),
        Align2::LEFT_CENTER,
        "QuotaMochi",
        semibold(13.0),
        p.ink,
    );
    let mut tab_x = 135.0;
    for (index, (label, next, width)) in [
        ("总览", View::Dashboard, 64.0),
        ("账号与连接", View::Accounts, 96.0),
        ("主题工作室", View::Theme, 96.0),
    ]
    .into_iter()
    .enumerate()
    {
        if tab(
            ui,
            at(r, tab_x, 0.0, width, 44.0),
            ("titlebar-tab", index),
            label,
            p,
            view == next,
        )
        .clicked()
            && view != next
        {
            actions.push(Action::Show(next));
        }
        tab_x += width + 4.0;
    }
    let about = at(r, tab_x, 0.0, 47.0, 44.0);
    if tab(
        ui,
        about,
        "title-about",
        "关于",
        p,
        about_view::is_open(ui.ctx()),
    )
    .clicked()
    {
        about_view::open(ui.ctx());
    }
    if matches!(&model.updates.status, crate::updates::Status::Checked(release) if release.update_available)
    {
        ui.painter()
            .circle_filled(pos2(about.right() - 3.0, about.top() + 12.0), 3.0, p.accent);
    }
    tab_x += 51.0;

    let buttons = [
        ("最小化", Icon::Minimize, Action::Minimize),
        ("最大化或还原", Icon::Maximize, Action::ToggleMaximize),
        ("关闭窗口", Icon::Close, Action::Close),
    ];
    let window_controls = r.width() - 126.0;
    for (index, (label, icon, action)) in buttons.into_iter().enumerate() {
        let cell = at(r, window_controls + index as f32 * 42.0, 1.0, 42.0, 42.0);
        if icon_button(ui, cell, ("title-window", index), label, icon, p, false).clicked() {
            actions.push(action);
        }
    }

    let show_text = r.width() >= 910.0;
    let mut right = window_controls - 8.0;
    let window_w = if show_text { 74.0 } else { 32.0 };
    right -= window_w;
    let open = if show_text {
        chrome::label_button(
            ui,
            at(r, right, 6.0, window_w, 32.0),
            "show-widget",
            "悬浮窗",
            p,
            false,
        )
    } else {
        icon_button(
            ui,
            at(r, right, 6.0, window_w, 32.0),
            "show-widget",
            "打开悬浮窗",
            Icon::Open,
            p,
            false,
        )
    };
    if open.clicked() {
        actions.push(Action::Show(View::Widget));
    }

    right -= 36.0;
    if icon_button(
        ui,
        at(r, right, 6.0, 32.0, 32.0),
        "title-refresh",
        "刷新用量",
        Icon::Refresh,
        p,
        false,
    )
    .clicked()
    {
        actions.push(Action::RefreshAll);
    }

    if model.is_demo() {
        right -= 102.0;
        let status = at(r, right + 2.0, 11.0, 94.0, 22.0);
        pill(ui, status, "演示 · 退出", p.demo, p.demo_tint);
        if hit(ui, status, "title-exit-demo", "退出演示").clicked() {
            actions.push(Action::SetDemo(false));
        }
    }

    for (index, rect) in [
        at(r, 4.0, 3.0, 116.0, 38.0),
        at(r, tab_x + 2.0, 3.0, right - tab_x - 5.0, 38.0),
    ]
    .into_iter()
    .enumerate()
    {
        let drag = ui.interact(
            rect,
            ui.make_persistent_id(("drag-title", index)),
            Sense::click_and_drag(),
        );
        if drag.double_clicked() {
            actions.push(Action::ToggleMaximize);
        } else if drag.drag_started() {
            actions.push(Action::Drag);
        }
    }
}

fn resize_edges(ctx: &egui::Context, actions: &mut Vec<Action>) {
    let r = ctx.screen_rect();
    let w = r.width();
    let h = r.height();
    let small = 4.0;
    let corner = 8.0;
    let edges = [
        (
            at(r, 0.0, 0.0, corner, corner),
            ResizeDirection::NorthWest,
            CursorIcon::ResizeNwSe,
        ),
        (
            at(r, w - corner, 0.0, corner, corner),
            ResizeDirection::NorthEast,
            CursorIcon::ResizeNeSw,
        ),
        (
            at(r, 0.0, h - corner, corner, corner),
            ResizeDirection::SouthWest,
            CursorIcon::ResizeNeSw,
        ),
        (
            at(r, w - corner, h - corner, corner, corner),
            ResizeDirection::SouthEast,
            CursorIcon::ResizeNwSe,
        ),
        (
            at(r, corner, 0.0, w - 2.0 * corner, small),
            ResizeDirection::North,
            CursorIcon::ResizeVertical,
        ),
        (
            at(r, corner, h - small, w - 2.0 * corner, small),
            ResizeDirection::South,
            CursorIcon::ResizeVertical,
        ),
        (
            at(r, 0.0, corner, small, h - 2.0 * corner),
            ResizeDirection::West,
            CursorIcon::ResizeHorizontal,
        ),
        (
            at(r, w - small, corner, small, h - 2.0 * corner),
            ResizeDirection::East,
            CursorIcon::ResizeHorizontal,
        ),
    ];
    for (index, (rect, direction, cursor)) in edges.into_iter().enumerate() {
        let area = egui::Area::new(egui::Id::new(("window-resize", index)))
            .fixed_pos(rect.min)
            .movable(false)
            .order(egui::Order::Foreground)
            .constrain(false);
        area.show(ctx, |ui| {
            let (_, handle) = ui.allocate_exact_size(rect.size(), Sense::drag());
            if handle.on_hover_cursor(cursor).drag_started() {
                actions.push(Action::Resize(direction));
            }
        });
    }
}
