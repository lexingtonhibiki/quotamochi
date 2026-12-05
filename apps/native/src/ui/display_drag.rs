//! Row gestures: the reorder handle and the horizontal swipe.
//!
//! The two never share a press. The handle owns a narrow strip on the left and
//! reorders rows; anywhere else on the row the content is pinned to the pointer
//! and slides sideways to reveal the action underneath. Reordering gives live
//! position feedback, the swipe commits only past [`COMMIT`].

use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Key, Pos2, Rect, Stroke, StrokeKind, Ui};
use quota_core::display::{DisplayEdit, DisplayItemId, Placement, ResolvedDisplayItem};

use super::{
    chrome::{at, px, text},
    tokens::{semibold, Palette},
    Action,
};

#[derive(Clone)]
struct Drag {
    item: DisplayItemId,
    revision: u64,
}

/// The row being reordered and where it would land.
pub struct Reorder {
    pub item: DisplayItemId,
    /// `true` when the row moved up and the drop line belongs on its top edge.
    pub above: bool,
}

/// The grip dots. Callers that translate the row paint it in the moved sheet.
pub fn paint_grip(ui: &Ui, handle: Rect, active: bool, visible: bool, p: Palette) {
    if !visible {
        return;
    }
    let color = if active { p.ink } else { p.tertiary };
    for y in [-3.0, 0.0, 3.0] {
        for x in [-1.5, 1.5] {
            ui.painter()
                .circle_filled(handle.center() + vec2(x, y), 0.85, color);
        }
    }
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
        above: destination < source,
    })
}

/// Paints the carried row as lifted and marks the edge it would drop on.
pub fn paint_lifted(ui: &Ui, row: Rect, reorder: Option<&Reorder>, item: &DisplayItemId, p: Palette) {
    let Some(reorder) = reorder.filter(|reorder| reorder.item == *item) else {
        return;
    };
    ui.painter().rect_filled(row, 4.0, p.accent_tint);
    ui.painter()
        .rect_stroke(row, 4.0, Stroke::new(px(ui), p.accent), StrokeKind::Inside);
    let y = if reorder.above { row.top() } else { row.bottom() };
    ui.painter().rect_filled(
        Rect::from_min_max(pos2(row.left() + 4.0, y - 1.0), pos2(row.right() - 4.0, y + 1.0)),
        1.0,
        p.accent,
    );
}

// ---------------------------------------------------------------------------
// Horizontal swipe
// ---------------------------------------------------------------------------

/// Pointer travel that decides which way the gesture belongs.
const SLOP: f32 = 7.0;
/// Travel that persists the action on release.
pub const COMMIT: f32 = 72.0;
/// The reveal never grows past this, however far the pointer goes.
const REVEAL: f32 = 136.0;
const SETTLE: Duration = Duration::from_millis(260);

#[derive(Clone)]
struct Press {
    frame: u64,
    origin: Pos2,
    /// The row that owns the gesture; `None` until a row claims the press.
    item: Option<String>,
    /// `None` until the pointer moves, then horizontal or handed to scrolling.
    axis: Option<bool>,
    offset: f32,
}

#[derive(Clone)]
struct Settle {
    item: String,
    from: f32,
    at: Instant,
}

#[derive(Clone, Copy, Default)]
pub struct Gesture {
    /// How far the row content is displaced right now, in points.
    pub offset: f32,
    /// The pointer currently owns this row and the gesture is horizontal.
    pub dragging: bool,
    /// The gesture moved, so a click on this row must be ignored.
    pub moved: bool,
    /// The button was released past the commit distance.
    pub commit: bool,
}

impl Gesture {
    /// How much of the way to a commit the row has travelled, 0..=1.
    pub fn progress(self) -> f32 {
        (self.offset.abs() / COMMIT).clamp(0.0, 1.0)
    }

    /// True while the row is displaced in the direction it acts on, so a row
    /// only ever reveals the action it can perform.
    pub fn travels(self, left: bool) -> bool {
        self.offset.abs() > 0.5 && (self.offset < 0.0) == left
    }
}

/// Tracks one row's horizontal gesture. `rect` is the area that may claim a
/// press, so callers keep the reorder handle out of it.
///
/// The row follows the pointer from the moment the button goes down rather than
/// from a drag threshold, and vertical travel hands the gesture to the scroll
/// area for good. A release short of [`COMMIT`], Escape, or a button the window
/// never saw released eases the row back to rest.
pub fn track(ui: &Ui, scope: &'static str, item: &str, rect: Rect) -> Gesture {
    let press_id = Id::new(scope);
    let settle_id = Id::new((scope, "settle"));
    let frame = ui.ctx().cumulative_pass_nr();
    let (pressed, down, released, origin, pos, cancelled) = ui.ctx().input(|input| {
        (
            input.pointer.primary_pressed(),
            input.pointer.primary_down(),
            input.pointer.primary_released(),
            input.pointer.press_origin(),
            input.pointer.interact_pos(),
            !input.focused || input.key_pressed(egui::Key::Escape),
        )
    });

    let mut gesture = Gesture::default();
    let mut press = ui.ctx().data(|data| data.get_temp::<Press>(press_id));
    if pressed && !cancelled && press.as_ref().is_none_or(|press| press.frame != frame) {
        press = origin.or(pos).map(|origin| Press {
            frame,
            origin,
            item: None,
            axis: None,
            offset: 0.0,
        });
    }
    if let Some(current) = press.as_mut() {
        if current.item.is_none() && rect.intersect(ui.clip_rect()).contains(current.origin) {
            current.item = Some(item.to_owned());
        }
        if current.item.as_deref() == Some(item) {
            if let Some(now) = pos.filter(|_| !cancelled && (down || released)) {
                let (dx, dy) = (now.x - current.origin.x, now.y - current.origin.y);
                if current.axis.is_none() && (dx.abs() > SLOP || dy.abs() > SLOP) {
                    current.axis = Some(dx.abs() > dy.abs() * 1.25);
                }
                if current.axis == Some(true) {
                    current.offset = resist(dx);
                }
            }
            let held = down && !released && !cancelled;
            gesture.moved = current.axis.is_some();
            if current.axis == Some(true) {
                gesture.offset = current.offset;
                gesture.dragging = held;
                gesture.commit = released && !cancelled && current.offset.abs() >= COMMIT;
                if held {
                    ui.ctx().request_repaint();
                } else if current.offset.abs() > 0.5 {
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(
                            settle_id,
                            Settle {
                                item: item.to_owned(),
                                from: current.offset,
                                at: Instant::now(),
                            },
                        )
                    });
                    ui.ctx().request_repaint();
                }
            }
            if !held {
                press = None;
            }
        } else if current.item.is_none() && (!down || cancelled) {
            press = None;
        }
    }
    ui.ctx().data_mut(|data| match press {
        Some(press) => data.insert_temp(press_id, press),
        None => data.remove::<Press>(press_id),
    });

    let settle = ui.ctx().data(|data| data.get_temp::<Settle>(settle_id));
    if let Some(settle) = settle.filter(|settle| settle.item == item && !gesture.dragging) {
        let t = settle.at.elapsed().as_secs_f32() / SETTLE.as_secs_f32();
        if t >= 1.0 {
            ui.ctx().data_mut(|data| data.remove::<Settle>(settle_id));
        } else if !gesture.commit {
            gesture.offset = settle.from * (1.0 - ease_out(t));
            ui.ctx().request_repaint();
        }
    }
    gesture
}

/// Paints the action the row is uncovering, on the side the content left open.
pub fn paint_reveal(ui: &Ui, row: Rect, gesture: Gesture, label: &str, tone: Color32, p: Palette) {
    let progress = gesture.progress();
    if progress <= 0.0 {
        return;
    }
    let armed = progress >= 1.0;
    let fill = if armed { tone.gamma_multiply(0.16) } else { p.sunken };
    ui.painter().rect_filled(row, 4.0, fill);
    let left = gesture.offset > 0.0;
    let slot = if left {
        at(row, 0.0, 0.0, (row.width() * 0.5).min(150.0), row.height())
    } else {
        at(
            row,
            row.width() - (row.width() * 0.5).min(150.0),
            0.0,
            (row.width() * 0.5).min(150.0),
            row.height(),
        )
    };
    let fg = if armed { tone } else { p.secondary };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), semibold(12.5), fg);
    let icon = 14.0;
    let gap = 7.0;
    let total = icon + gap + galley.size().x;
    let start = slot.center().x - total * 0.5;
    let center = pos2(start + icon * 0.5, row.center().y);
    let stroke = Stroke::new(1.5_f32, fg);
    let direction = if left { -1.0 } else { 1.0 };
    ui.painter()
        .circle_stroke(center, icon * 0.5, stroke);
    ui.painter().line_segment(
        [
            center + vec2(direction * 3.0, 0.0),
            center - vec2(direction * 3.0, 0.0),
        ],
        stroke,
    );
    ui.painter().add(egui::Shape::line(
        vec![
            center - vec2(direction * 0.4, -3.0),
            center - vec2(direction * 3.4, 0.0),
            center - vec2(direction * 0.4, 3.0),
        ],
        stroke,
    ));
    text(
        ui,
        Rect::from_min_max(
            pos2(start + icon + gap, row.top()),
            pos2(slot.right().max(start + icon + gap), row.bottom()),
        ),
        Align2::LEFT_CENTER,
        label,
        semibold(12.5),
        fg,
    );
}

/// The row surface that slides over the reveal, so the action reads as underneath.
pub fn paint_sheet(ui: &Ui, row: Rect, offset: f32, fill: Color32, p: Palette) {
    let sheet = row.translate(vec2(offset, 0.0));
    ui.painter().rect_filled(sheet, 4.0, fill);
    if offset.abs() > 0.5 {
        let edge = if offset > 0.0 { sheet.left() } else { sheet.right() };
        ui.painter().rect_filled(
            Rect::from_min_max(pos2(edge - 0.5, row.top() + 2.0), pos2(edge + 0.5, row.bottom() - 2.0)),
            0.0,
            p.line,
        );
    }
}

/// One-to-one with the pointer up to the commit distance, then it pushes back.
fn resist(dx: f32) -> f32 {
    let travel = dx.abs();
    let eased = if travel <= COMMIT {
        travel
    } else {
        COMMIT + (travel - COMMIT) * 0.4
    };
    eased.min(REVEAL) * dx.signum()
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// A quiet caption for the swipe hint, kept in one place so both languages match.
pub fn swipe_hint() -> &'static str {
    crate::i18n::text("左滑收纳 · 右滑恢复", "Swipe left to hide · right to restore")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swipe_preserves_its_press_and_commits_only_on_release() {
        let ctx = egui::Context::default();
        let row = Rect::from_min_size(Pos2::ZERO, vec2(180.0, 120.0));
        let frame = |focused, events| {
            let mut gesture = Gesture::default();
            let _ = ctx.run(
                egui::RawInput { focused, events, ..Default::default() },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        gesture = track(ui, "test-swipe", "item", row);
                    });
                },
            );
            gesture
        };
        let button = |x, pressed| egui::Event::PointerButton {
            pos: pos2(x, 40.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(true, vec![button(128.0, true)]);
        let moving = frame(true, vec![egui::Event::PointerMoved(pos2(88.0, 40.0))]);
        assert_eq!(moving.offset, -40.0);
        assert!(moving.dragging);
        assert!(!moving.commit);
        assert!(frame(true, vec![button(32.0, false)]).commit);
        frame(true, vec![button(128.0, true)]);
        frame(true, vec![egui::Event::PointerMoved(pos2(32.0, 40.0))]);
        assert!(!frame(false, vec![]).commit);
    }

    #[test]
    fn the_row_follows_the_pointer_one_to_one_until_it_pushes_back() {
        assert_eq!(resist(-40.0), -40.0);
        assert_eq!(resist(72.0), 72.0);
        assert!((resist(-100.0) + 83.2).abs() < 0.01);
        assert_eq!(resist(400.0), REVEAL);
        assert!(resist(-72.0).abs() >= COMMIT);
    }

    #[test]
    fn settling_returns_to_rest_without_overshooting() {
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert!(ease_out(0.5) > 0.5);
    }
}
