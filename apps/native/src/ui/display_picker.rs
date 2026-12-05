use egui::{vec2, Align2, Color32, CursorIcon, Frame, Margin, Sense, Stroke, StrokeKind, Ui};
use quota_core::display::{DisplayEdit, DisplayScope, ResolvedDisplayItem};

use crate::appearance::Appearance;

use super::{
    chrome::{at, hit, label_button, pill, rule, text},
    tokens::{font, semibold, Palette},
    Action,
};

pub(super) fn draw(
    ui: &mut Ui,
    items: &[ResolvedDisplayItem<'_>],
    scope: DisplayScope,
    revision: u64,
    appearance: &Appearance,
    p: Palette,
    actions: &mut Vec<Action>,
) {
    if items.is_empty() {
        return;
    }
    let enabled = |row: &ResolvedDisplayItem<'_>| match scope {
        DisplayScope::Global => row.selection.enabled,
        DisplayScope::Widget => row.visible_in_widget(),
    };
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0_f32, p.line))
        .corner_radius(5.0)
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = ui.available_width();
            let head = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover()).0;
            text(
                ui,
                head,
                Align2::LEFT_CENTER,
                crate::i18n::tr("显示额度"),
                semibold(12.0),
                p.ink,
            );
            let count = items.iter().filter(|row| enabled(row)).count();
            text(
                ui,
                head,
                Align2::RIGHT_CENTER,
                format!("{count}/{}", items.len()),
                font(11.0),
                p.secondary,
            );
            rule(ui, head, p.line);
            let scope_id = match scope {
                DisplayScope::Global => 0u8,
                DisplayScope::Widget => 1u8,
            };
            let picker_key = ui.make_persistent_id(("display-picker-color-open", scope_id));
            let draft_key = ui.make_persistent_id(("display-picker-color-draft", scope_id));
            let mut open_item_id: Option<String> = ui.data(|d| d.get_temp(picker_key));
            let mut draft: String = ui.data(|d| d.get_temp(draft_key)).unwrap_or_default();
            let columns = if width >= 620.0 { 2 } else { 1 };
            let column_width = (width - (columns - 1) as f32 * 14.0) / columns as f32;
            for chunk in items.chunks(columns) {
                let stripe = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover()).0;
                for (index, item) in chunk.iter().enumerate() {
                    let row = at(
                        stripe,
                        index as f32 * (column_width + 14.0),
                        0.0,
                        column_width,
                        30.0,
                    );
                    let selected = enabled(item);
                    let id = item.snapshot.account.id.as_str();
                    let name = crate::i18n::account_label(id, item.label(false));
                    let field = at(row, 0.0, 2.0, column_width - 72.0, 26.0);
                    let toggle = hit(
                        ui,
                        field,
                        ("pick-display", &item.item.id),
                        if selected {
                            crate::i18n::tr("隐藏额度")
                        } else {
                            crate::i18n::tr("显示额度")
                        },
                    );
                    if toggle.hovered() || toggle.has_focus() {
                        ui.painter().rect_filled(field, 4.0, p.hover);
                    }
                    text(
                        ui,
                        at(row, 5.0, 0.0, column_width - 123.0, 30.0),
                        Align2::LEFT_CENTER,
                        name,
                        font(12.0),
                        p.ink,
                    );
                    let state = at(row, column_width - 119.0, 6.0, 43.0, 18.0);
                    if selected {
                        pill(ui, state, crate::i18n::tr("显示"), p.accent, p.accent_tint);
                    } else {
                        text(
                            ui,
                            state,
                            Align2::CENTER_CENTER,
                            crate::i18n::tr("隐藏"),
                            font(11.0),
                            p.tertiary,
                        );
                    }
                    if toggle.clicked() {
                        actions.push(Action::EditDisplay {
                            revision,
                            edit: DisplayEdit::SetEnabled {
                                item: item.item.id.clone(),
                                scope,
                                enabled: !selected,
                            },
                        });
                    }
                    let custom = appearance.account_colors.get(id).copied();
                    let current_rgb = custom.unwrap_or_else(|| rgb(p.ink));
                    let is_open = open_item_id.as_deref() == Some(item.item.id.as_str());
                    let swatch = at(row, column_width - 68.0, 7.0, 24.0, 16.0);
                    let swatch_btn = hit(
                        ui,
                        swatch,
                        ("account-color", &item.item.id),
                        crate::i18n::text("设置账号颜色", "Set account color"),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                    ui.painter().rect_filled(
                        swatch.shrink(1.0),
                        3.0,
                        Color32::from_rgb(current_rgb[0], current_rgb[1], current_rgb[2]),
                    );
                    let border = if swatch_btn.has_focus() {
                        Stroke::new(1.5_f32, p.accent)
                    } else if is_open || swatch_btn.hovered() {
                        Stroke::new(1.2_f32, p.ink)
                    } else {
                        Stroke::new(1.0_f32, p.strong)
                    };
                    ui.painter()
                        .rect_stroke(swatch, 3.0, border, StrokeKind::Inside);
                    if swatch_btn.clicked() {
                        if is_open {
                            open_item_id = None;
                            draft.clear();
                        } else {
                            open_item_id = Some(item.item.id.as_str().to_owned());
                            draft = custom.map(super::theme_view::hex).unwrap_or_default();
                        }
                    }
                    if custom.is_some()
                        && label_button(
                            ui,
                            at(row, column_width - 41.0, 3.0, 41.0, 24.0),
                            ("reset-account-color", &item.item.id),
                            crate::i18n::tr("还原"),
                            p,
                            false,
                        )
                        .clicked()
                    {
                        actions.push(Action::SetAccountColor {
                            account_id: id.into(),
                            color: None,
                        });
                        if is_open {
                            draft.clear();
                        }
                    }
                    rule(ui, row, p.row);
                }
                if let Some(active) = chunk
                    .iter()
                    .find(|item| open_item_id.as_deref() == Some(item.item.id.as_str()))
                {
                    let id = active.snapshot.account.id.as_str();
                    let custom = appearance.account_colors.get(id).copied();
                    let fallback =
                        custom.map_or(p.ink, |[r, g, b]| Color32::from_rgb(r, g, b));
                    ui.add_space(4.0);
                    Frame::new()
                        .fill(p.raised)
                        .stroke(Stroke::new(1.0_f32, p.line))
                        .corner_radius(4.0)
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_width((width - 18.0).max(1.0));
                            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                            ui.push_id(("account-color-editor", &active.item.id), |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        egui::RichText::new(crate::i18n::account_label(
                                            id,
                                            active.label(false),
                                        ))
                                        .font(semibold(11.5))
                                        .color(p.ink),
                                    );
                                    super::theme_view::hex_picker(
                                        ui,
                                        &mut draft,
                                        super::theme_view::recommended_accents(p),
                                        p,
                                        fallback,
                                        true,
                                    );
                                    if let Some(parsed) = super::tokens::try_color(&draft) {
                                        let next = rgb(parsed);
                                        if custom != Some(next) {
                                            actions.push(Action::SetAccountColor {
                                                account_id: id.into(),
                                                color: Some(next),
                                            });
                                        }
                                    } else if !draft.trim().is_empty() {
                                        ui.label(
                                            egui::RichText::new(crate::i18n::text(
                                                "使用 #RRGGBB",
                                                "Use #RRGGBB",
                                            ))
                                            .font(font(11.0))
                                            .color(p.critical),
                                        );
                                    }
                                    let clear_enabled = custom.is_some() || !draft.is_empty();
                                    if ui
                                        .add_enabled_ui(clear_enabled, |ui| {
                                            ui.small_button(crate::i18n::text("清除", "Clear"))
                                        })
                                        .inner
                                        .clicked()
                                    {
                                        draft.clear();
                                        if custom.is_some() {
                                            actions.push(Action::SetAccountColor {
                                                account_id: id.into(),
                                                color: None,
                                            });
                                        }
                                    }
                                    if ui
                                        .small_button(crate::i18n::text("收起", "Done"))
                                        .clicked()
                                        || ui.input(|i| i.key_pressed(egui::Key::Escape))
                                    {
                                        open_item_id = None;
                                        draft.clear();
                                    }
                                });
                            });
                        });
                    ui.add_space(4.0);
                }
            }
            ui.data_mut(|d| {
                if let Some(open) =
                    open_item_id.filter(|open| items.iter().any(|item| item.item.id.as_str() == open.as_str()))
                {
                    d.insert_temp(picker_key, open);
                    d.insert_temp(draft_key, draft);
                } else {
                    d.remove::<String>(picker_key);
                    d.remove::<String>(draft_key);
                }
            });
        });
}

fn rgb(color: Color32) -> [u8; 3] {
    [color.r(), color.g(), color.b()]
}
