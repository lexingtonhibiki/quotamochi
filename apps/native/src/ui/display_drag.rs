//! Row reorder drag for the floating widget ledger.

use egui::{CursorIcon, Id, Key, Rect, Ui};
use quota_core::display::{DisplayEdit, DisplayItemId, Placement, ResolvedDisplayItem};

use super::Action;

#[derive(Clone)]
struct Drag {
    item: DisplayItemId,
    revision: u64,
}

/// The row currently being reordered.
pub struct Reorder {
    pub item: DisplayItemId,
}

pub fn grab(
    ui: &Ui,
    response: &egui::Response,
    scope: &'static str,
    item: &DisplayItemId,
    revision: u64,
) {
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

/// Moves the rows under the pointer while the handle is held and reports the
/// row being carried. The list itself is the preview: rows make room at once.
pub fn preview(
    ui: &Ui,
    scope: &'static str,
    rows: &mut Vec<&ResolvedDisplayItem<'_>>,
    rects: &[Rect],
    actions: &mut Vec<Action>,
) -> Option<Reorder> {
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
    let moved = destination != source;
    if moved {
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
    Some(Reorder {
        item: drag.item.clone(),
    })
}
