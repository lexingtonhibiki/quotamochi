use egui::{vec2, Align2, Color32, Direction, Frame, Layout, Margin, Sense, Stroke, Ui, UiBuilder};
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
                "显示额度",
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
                    let name = item.label(false);
                    let id = item.snapshot.account.id.as_str();
                    let field = at(row, 0.0, 2.0, column_width - 72.0, 26.0);
                    let toggle = hit(
                        ui,
                        field,
                        ("pick-display", &item.item.id),
                        if selected {
                            "隐藏额度"
                        } else {
                            "显示额度"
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
                        pill(ui, state, "显示", p.accent, p.accent_tint);
                    } else {
                        text(
                            ui,
                            state,
                            Align2::CENTER_CENTER,
                            "隐藏",
                            font(10.0),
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
                    let mut color = custom.unwrap_or_else(|| rgb(p.ink));
                    let swatch = at(row, column_width - 68.0, 7.0, 24.0, 16.0);
                    let changed = ui
                        .push_id(("account-color", &item.item.id), |ui| {
                            ui.scope_builder(
                                UiBuilder::new()
                                    .max_rect(swatch)
                                    .layout(Layout::centered_and_justified(Direction::LeftToRight)),
                                |ui| {
                                    ui.spacing_mut().interact_size = swatch.size();
                                    ui.color_edit_button_srgb(&mut color).changed()
                                },
                            )
                            .inner
                        })
                        .inner;
                    if changed {
                        actions.push(Action::SetAccountColor {
                            account_id: id.into(),
                            color: Some(color),
                        });
                    }
                    if custom.is_some()
                        && label_button(
                            ui,
                            at(row, column_width - 41.0, 3.0, 41.0, 24.0),
                            ("reset-account-color", &item.item.id),
                            "还原",
                            p,
                            false,
                        )
                        .clicked()
                    {
                        actions.push(Action::SetAccountColor {
                            account_id: id.into(),
                            color: None,
                        });
                    }
                    rule(ui, row, p.row);
                }
            }
        });
}

fn rgb(color: Color32) -> [u8; 3] {
    [color.r(), color.g(), color.b()]
}
