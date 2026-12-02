use std::time::Instant;

use chrono::Utc;
use egui::{
    vec2, Align, Align2, Color32, Frame, Layout, Margin, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Ui,
};
use quota_core::{
    format::{percentage, wcag_contrast_ratio, ThemePreset},
    Batch, Density, Status, Theme, ValueMode,
};

use super::{
    burn,
    chrome::{at, brand, hit, pill, px, rule, text},
    ledger::{self, RowStyle},
    tokens::{self, font, number, semibold, Palette},
    widget_view::{draw_ledger, settings as widget_settings},
    widgets::{draw_notice, muted_text, section_title},
    Action,
};
use crate::model::{Model, ThemeDraft};

pub fn draw(ui: &mut Ui, model: &mut Model, actions: &mut Vec<Action>) {
    let applied = model.theme.clone();
    let before = model.theme_draft.clone();
    let wide = ui.available_width() >= 900.0;

    ui.horizontal(|ui| {
        section_title(ui, "主题工作室", 18.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button(RichText::new("导出主题").size(13.0)).clicked() {
                actions.push(Action::ExportThemeDialog);
            }
            if ui.button(RichText::new("导入主题").size(13.0)).clicked() {
                actions.push(Action::ImportThemeDialog);
            }
            if ui.button("恢复默认主题").clicked() {
                model.theme_draft = ThemeDraft::from_state(&tokens::default_theme(), &model.prefs);
                model.theme_notice = None;
            }
        });
    });
    if model.theme_notice.is_some() {
        draw_notice(ui, model.theme_notice.as_ref());
    }
    ui.add_space(15.0);

    if wide {
        let total = ui.available_width();
        let left_w = ((total - 20.0) * 0.327).floor();
        let right_w = total - 20.0 - left_w;
        let height = (ui.available_height() - 16.0).max(240.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 20.0;
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, height),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_width(left_w);
                    ScrollArea::vertical()
                        .id_salt("theme_studio_controls")
                        .max_height(height)
                        .show(ui, |ui| controls(ui, model, actions));
                },
            );
            ui.allocate_ui_with_layout(
                egui::vec2(right_w, height),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_width(right_w);
                    ScrollArea::vertical()
                        .id_salt("theme_studio_preview")
                        .max_height(height)
                        .show(ui, |ui| preview(ui, &applied, model, actions));
                },
            );
        });
    } else {
        controls(ui, model, actions);
        ui.add_space(24.0);
        preview(ui, &applied, model, actions);
        ui.add_space(16.0);
    }
    if model.theme_draft != before
        && model.theme_draft != ThemeDraft::from_state(&applied, &model.prefs)
    {
        if let Ok(theme) = model.theme_draft.validated_theme() {
            actions.push(Action::SaveAndApplyTheme {
                theme,
                snap_enabled: model.theme_draft.snap_enabled,
                pinned_default: model.theme_draft.pinned_default,
            });
        }
    }
}

fn label(ui: &mut Ui, text: &str) {
    muted_text(ui, text, 12.0);
}

fn controls(ui: &mut Ui, model: &mut Model, actions: &mut Vec<Action>) {
    label(ui, "预设");
    ui.add_space(8.0);
    let preset_width = ((ui.available_width() - 16.0) / 3.0).min(111.0);
    ui.horizontal(|ui| {
        for ThemePreset {
            name,
            background,
            surface,
            accent,
        } in tokens::PRESETS
        {
            let d = &mut model.theme_draft;
            let selected = d.background_hex.eq_ignore_ascii_case(background)
                && d.surface_hex.eq_ignore_ascii_case(surface)
                && d.accent_hex.eq_ignore_ascii_case(accent);
            let palette = Palette::new(&Theme {
                background: background.into(),
                surface: surface.into(),
                accent: accent.into(),
                ..model.theme.clone()
            });
            let (card, _) = ui.allocate_exact_size(vec2(preset_width, 60.0), Sense::hover());
            let response = hit(ui, card, ("theme-preset", name), name);
            ui.painter().rect_filled(card, 4.0, palette.canvas);
            let outline = if selected || response.hovered() {
                palette.accent
            } else {
                Palette::new(&model.theme).strong
            };
            ui.painter().rect_stroke(
                card,
                4.0,
                Stroke::new(if selected { 2.0_f32 } else { 1.0_f32 }, outline),
                StrokeKind::Inside,
            );
            ui.painter()
                .rect_filled(at(card, 10.0, 17.0, 26.0, 3.0), 0.0, palette.bar);
            ui.painter().circle_filled(
                at(card, card.width() - 20.0, 11.0, 8.0, 8.0).center(),
                3.0,
                palette.accent,
            );
            text(
                ui,
                at(card, 10.0, 32.0, card.width() - 20.0, 20.0),
                Align2::LEFT_CENTER,
                name,
                semibold(12.0),
                palette.ink,
            );
            if response.clicked() {
                d.background_hex = background.into();
                d.surface_hex = surface.into();
                d.accent_hex = accent.into();
                model.theme_notice = None;
                ui.ctx().request_repaint();
            }
        }
    });

    ui.add_space(16.0);
    label(ui, "颜色");
    color_token_row(ui, "强调色", &mut model.theme_draft.accent_hex);
    color_token_row(ui, "窗口底色", &mut model.theme_draft.background_hex);
    color_token_row(ui, "面板底色", &mut model.theme_draft.surface_hex);

    ui.add_space(16.0);
    label(ui, "密度");
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.selectable_value(&mut model.theme_draft.density, Density::Comfortable, "标准");
        ui.selectable_value(&mut model.theme_draft.density, Density::Compact, "紧凑");
    });

    ui.add_space(16.0);
    label(ui, "数值");
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(
            &mut model.theme_draft.value_mode,
            ValueMode::Percent,
            "百分比优先",
        );
        ui.selectable_value(
            &mut model.theme_draft.value_mode,
            ValueMode::Absolute,
            "绝对值优先",
        );
    });
    ui.checkbox(
        &mut model.theme_draft.show_countdown,
        RichText::new("显示重置倒计时").size(13.0),
    );
    ui.horizontal(|ui| {
        ui.label(RichText::new("紧迫阈值").size(13.0));
        ui.add(egui::Slider::new(&mut model.theme_draft.low_threshold, 5..=50).suffix("%"));
    });

    ui.add_space(16.0);
    label(ui, "悬浮窗");
    ui.add_space(4.0);
    ui.checkbox(
        &mut model.theme_draft.pinned_default,
        RichText::new("默认置顶").size(13.0),
    );
    ui.checkbox(
        &mut model.theme_draft.snap_enabled,
        RichText::new("拖拽边缘吸附").size(13.0),
    );
    let mut appearance = model.appearance.clone();
    widget_settings(ui, model, &mut appearance.widget, actions);

    ui.add_space(16.0);
    label(ui, "布局与背景");
    ui.horizontal_wrapped(|ui| {
        if ui.button("导入布局").clicked() {
            actions.push(Action::ImportLayoutDialog);
        }
        if ui.button("选择 PNG").clicked() {
            actions.push(Action::ChooseBackground);
        }
    });
    ui.checkbox(&mut appearance.recent_usage, "标记近期消耗");
    ui.checkbox(&mut appearance.burn_effect, "高消耗燃烧动效");
    if let Some(bg) = &mut appearance.background {
        ui.horizontal_wrapped(|ui| {
            ui.label("图像浓度");
            ui.add(egui::Slider::new(&mut bg.opacity, 0..=35).suffix("%"));
        });
        if ui.button("移除背景图").clicked() {
            appearance.background = None;
        }
    }
    draw_notice(ui, model.layout_notice.as_ref());
    if appearance != model.appearance {
        actions.push(Action::UpdateAppearance(appearance));
    }
}

fn color_token_row(ui: &mut Ui, name: &str, hex: &mut String) {
    ui.horizontal(|ui| {
        ui.set_min_height(36.0);
        ui.label(RichText::new(name).size(13.0));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut color = tokens::color(hex);
            if ui.color_edit_button_srgba(&mut color).changed() {
                *hex = format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b());
            }
            ui.add(
                egui::TextEdit::singleline(hex)
                    .desired_width(88.0)
                    .font(egui::TextStyle::Monospace),
            );
        });
    });
}

fn preview(ui: &mut Ui, applied: &Theme, model: &Model, actions: &mut Vec<Action>) {
    let validation = model.theme_draft.validated_theme();
    if let Err(error) = &validation {
        ui.label(
            RichText::new(error)
                .font(font(12.0))
                .color(ui.visuals().error_fg_color),
        );
    }
    let theme = validation.as_ref().unwrap_or(applied);
    let p = Palette::new(theme);
    let now = Utc::now();
    let accounts: Vec<_> = Batch::demo_at(now)
        .accounts
        .into_iter()
        .filter(|account| matches!(account.account.alias.as_str(), "oc-2" | "cx-2" | "od-2"))
        .collect();
    let style = RowStyle {
        p,
        theme,
        appearance: &model.appearance,
        now,
        show_used: false,
        compact: false,
        show_reset: true,
        recent: None,
        show_recent: false,
        heat: None,
    };
    Frame::new()
        .fill(p.sunken)
        .stroke(Stroke::new(px(ui), p.line))
        .corner_radius(6)
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_style(tokens::style(theme));
            let (heading, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
            text(
                ui,
                heading,
                Align2::LEFT_CENTER,
                "效果预览",
                semibold(14.0),
                p.ink,
            );
            pill(
                ui,
                at(heading, heading.width() - 68.0, 2.0, 68.0, 20.0),
                "演示用量",
                p.demo,
                p.demo_tint,
            );
            ui.add_space(6.0);

            if let Some(focus) = ledger::next_focus(&accounts, theme, now) {
                let tone = focus.severity.color(p);
                let (band, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::hover());
                ui.painter().rect_filled(band, 6.0, p.surface);
                ui.painter().rect_stroke(
                    band,
                    6.0,
                    Stroke::new(px(ui), p.line),
                    StrokeKind::Inside,
                );
                ui.painter()
                    .rect_filled(at(band, 1.0, 8.0, 3.0, 80.0), 0.0, tone);
                text(
                    ui,
                    at(band, 15.0, 10.0, 112.0, 20.0),
                    Align2::LEFT_CENTER,
                    "下一个瓶颈",
                    font(12.0),
                    p.secondary,
                );
                text(
                    ui,
                    at(band, 15.0, 30.0, 80.0, 38.0),
                    Align2::LEFT_CENTER,
                    ledger::value(focus.meter, theme, false),
                    number(34.0),
                    tone,
                );
                text(
                    ui,
                    at(band, 105.0, 26.0, band.width() - 115.0, 24.0),
                    Align2::LEFT_CENTER,
                    format!("{} · {}", focus.account.account.alias, focus.meter.label),
                    semibold(14.0),
                    p.ink,
                );
                text(
                    ui,
                    at(band, 105.0, 49.0, band.width() - 115.0, 22.0),
                    Align2::LEFT_CENTER,
                    ledger::status_label(focus.account),
                    font(12.0),
                    p.secondary,
                );
                let track = at(band, 15.0, 76.0, band.width() - 30.0, 5.0);
                if let Some(ratio) = percentage(&focus.meter.limit) {
                    ledger::track(
                        ui,
                        track,
                        ratio,
                        tone,
                        p,
                        focus.account.status != Status::Healthy,
                    );
                }
            }

            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(9.0);
            for account in &accounts {
                let Some(meter) = account.meters.first() else {
                    continue;
                };
                let (row, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                let col = (row.width() * 0.36).min(182.0);
                text(
                    ui,
                    at(row, 0.0, 4.0, 90.0, 24.0),
                    Align2::LEFT_CENTER,
                    &account.account.alias,
                    semibold(13.0),
                    p.ink,
                );
                text(
                    ui,
                    at(row, 68.0, 4.0, col - 68.0, 24.0),
                    Align2::LEFT_CENTER,
                    &meter.label,
                    font(12.0),
                    p.tertiary,
                );
                style.cell(
                    ui,
                    at(row, col, 0.0, row.width() - col - 102.0, 40.0),
                    account,
                    Some(meter),
                );
                text(
                    ui,
                    at(row, row.width() - 90.0, 0.0, 90.0, 40.0),
                    Align2::RIGHT_CENTER,
                    ledger::status_label(account),
                    font(12.0),
                    p.secondary,
                );
                rule(ui, row, p.row);
            }
            ui.add_space(17.0);

            let show_states = ui.available_width() >= 600.0;
            let widget_w = ui.available_width().min(428.0);
            if show_states {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    ui.allocate_ui_with_layout(
                        vec2(widget_w, 214.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(widget_w);
                            preview_widget(ui, &accounts, &style, model);
                        },
                    );
                    let remaining = ui.available_width();
                    ui.allocate_ui_with_layout(
                        vec2(remaining, 214.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            preview_states(ui, p, model, actions);
                        },
                    );
                });
            } else {
                preview_widget(ui, &accounts, &style, model);
                ui.add_space(12.0);
                preview_states(ui, p, model, actions);
            }

            ui.add_space(10.0);
            contrast(ui, p, theme);
        });
}

fn preview_widget(
    ui: &mut Ui,
    accounts: &[quota_core::QuotaSnapshot],
    style: &RowStyle<'_>,
    model: &Model,
) {
    let p = style.p;
    Frame::new()
        .fill(p.canvas)
        .stroke(Stroke::new(px(ui), p.line))
        .corner_radius(6)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 29.0), Sense::hover());
            let bg = egui::Rect::from_min_size(
                bar.min,
                vec2(bar.width(), 46.0 + accounts.len() as f32 * 25.0),
            );
            super::paint_background(ui, bg, model);
            brand(ui, at(bar, 10.0, 7.0, 14.0, 14.0), p);
            text(
                ui,
                at(bar, 33.0, 0.0, 124.0, 31.0),
                Align2::LEFT_CENTER,
                "悬浮窗",
                semibold(12.0),
                p.ink,
            );
            rule(ui, bar, p.line);
            let style = RowStyle {
                compact: true,
                show_reset: model.appearance.widget.show_reset,
                ..*style
            };
            let mut selection = quota_core::display::DisplayConfig::default();
            let catalog = quota_adapters::display::catalog(accounts, &selection);
            selection.reconcile(&catalog);
            let rows: Vec<_> =
                quota_core::display::resolve_display_items(accounts, &catalog, &selection)
                    .into_iter()
                    .filter(|item| item.visible_in_widget())
                    .collect();
            draw_ledger(ui, &rows, &style, None, &mut Vec::new());
        });
}

fn preview_states(ui: &mut Ui, p: Palette, model: &Model, actions: &mut Vec<Action>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new("进度标记")
                .font(semibold(12.0))
                .color(p.secondary),
        );
        if ui.small_button("试播燃烧").clicked() {
            actions.push(Action::PreviewBurn);
        }
    });
    ui.add_space(3.0);
    for (label, color, ratio, delta, level) in [
        ("5h 快速", p.accent, Some(44.0), 24.0, 0.93),
        ("1w 加速", p.accent, Some(68.0), 12.0, 0.39),
        ("上次采样", p.tertiary, Some(45.0), 0.0, 0.0),
        ("尚无采样", p.tertiary, None, 0.0, 0.0),
    ] {
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 25.0), Sense::hover());
        text(
            ui,
            at(row, 0.0, 0.0, 56.0, 24.0),
            Align2::LEFT_CENTER,
            label,
            font(12.0),
            color,
        );
        let track = at(row, 62.0, 11.0, row.width() - 67.0, 4.0);
        if let Some(ratio) = ratio {
            ledger::track(ui, track, ratio, p.bar, p, label == "上次采样");
            if delta > 0.0 {
                ledger::recent_track(ui, track, ratio, delta, false, p);
                let preview = model.preview_burn.and_then(|start| {
                    burn::Heat::warm(None, start, level, burn::PREVIEW_HOLD).motion(Instant::now())
                });
                if let Some(motion) = preview {
                    burn::paint(ui, track, ratio, false, p, motion);
                }
            }
        } else {
            ledger::dash(ui, track, p.strong);
        }
        rule(ui, row, p.row);
    }
}

fn contrast(ui: &mut Ui, p: Palette, theme: &Theme) {
    let hex = |color: Color32| format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b());
    ui.horizontal_wrapped(|ui| {
        for (name, swatch) in [
            ("正文", p.ink),
            ("次要文字", p.secondary),
            ("额度条", p.bar),
        ] {
            let ratio = wcag_contrast_ratio(&hex(swatch), &theme.background).unwrap_or_default();
            ui.label(
                RichText::new(format!("{name} {ratio:.1}:1"))
                    .font(font(12.0))
                    .color(if ratio >= 4.5 {
                        p.secondary
                    } else {
                        p.critical
                    }),
            );
        }
    });
}
