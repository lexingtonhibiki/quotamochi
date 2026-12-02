use egui::{CursorIcon, Id, Key, Rect, Sense, Ui};
use quota_core::display::{DisplayEdit, DisplayItemId, Placement, ResolvedDisplayItem};

use super::{chrome::at, tokens::Palette, Action};

#[derive(Clone)]
struct Drag {
    item: DisplayItemId,
    revision: u64,
}

pub fn handle(
    ui: &Ui,
    row: Rect,
    scope: &'static str,
    item: &DisplayItemId,
    revision: u64,
    p: Palette,
) {
    let handle = at(row, 2.0, 0.0, 16.0, row.height());
    let response = ui
        .interact(
            handle,
            ui.make_persistent_id(("ledger-handle", item)),
            Sense::drag(),
        )
        .on_hover_cursor(CursorIcon::Grab);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "拖动排序"));
    let color = if response.hovered() || response.dragged() {
        p.ink
    } else {
        p.tertiary
    };
    for y in [-3.0, 0.0, 3.0] {
        for x in [-1.5, 1.5] {
            ui.painter()
                .circle_filled(handle.center() + egui::vec2(x, y), 0.85, color);
        }
    }
    if response.drag_started() {
        ui.ctx().data_mut(|data| {
            data.insert_temp(
                Id::new(scope),
                Drag {
                    item: item.clone(),
                    revision,
                },
            )
        });
        ui.ctx().request_repaint();
    }
    if response.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    }
}

pub fn preview(
    ui: &Ui,
    scope: &'static str,
    rows: &mut Vec<&ResolvedDisplayItem<'_>>,
    rects: &[Rect],
    actions: &mut Vec<Action>,
) -> Option<DisplayItemId> {
    let drag_id = Id::new(scope);
    let drag = ui.ctx().data(|data| data.get_temp::<Drag>(drag_id))?;
    let (pointer, cancelled, released, held) = ui.input(|input| {
        (
            input.pointer.interact_pos(),
            input.key_pressed(Key::Escape),
            input.pointer.primary_released(),
            input.pointer.primary_down(),
        )
    });
    if cancelled || released || !held {
        ui.ctx().data_mut(|data| data.remove::<Drag>(drag_id));
    }
    if cancelled || !held && !released {
        return None;
    }
    let source = rows.iter().position(|row| row.item.id == drag.item)?;
    let pointer = pointer.filter(|pos| ui.clip_rect().contains(*pos))?;
    let target = rects.iter().position(|rect| rect.contains(pointer))?;
    let after = pointer.y >= rects[target].center().y;
    let insertion = target + usize::from(after);
    let destination = insertion - usize::from(source < insertion);
    if destination != source {
        if released {
            actions.push(Action::EditDisplay {
                revision: drag.revision,
                edit: DisplayEdit::Move {
                    item: drag.item.clone(),
                    anchor: rows[target].item.id.clone(),
                    placement: if after {
                        Placement::After
                    } else {
                        Placement::Before
                    },
                },
            });
        }
        let item = rows.remove(source);
        rows.insert(destination, item);
    }
    Some(drag.item)
}
