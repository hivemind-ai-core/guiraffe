//! What the text views read of the draw in progress: the innermost text view and table cell.

use std::cell::RefCell;

use gpui::{App, Bounds, Entity, Global, Pixels, Point};

use crate::{GlobalState, text::TextViewState};

/// The text views and table cells being drawn, kept apart from [`GlobalState`] so core does
/// not know text.
#[derive(Default)]
pub(crate) struct TextDrawState {
    /// The text views being prepainted or painted, innermost last. Kept
    /// apart from what views read of this global: pushing and popping as
    /// they draw is not a change of it.
    text_view_state_stack: RefCell<Vec<Entity<TextViewState>>>,
    /// The table cells being prepainted or painted, innermost last.
    table_cell_stack: RefCell<Vec<Bounds<Pixels>>>,
}

impl Global for TextDrawState {}

/// Ensures the globals text drawing and selection read exist.
pub(crate) fn init(cx: &mut App) {
    GlobalState::init(cx);
    if !cx.has_global::<TextDrawState>() {
        cx.set_global(TextDrawState::default());
    }
}

impl TextDrawState {
    pub(crate) fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    pub(crate) fn text_view_state(&self) -> Option<Entity<TextViewState>> {
        self.text_view_state_stack.borrow().last().cloned()
    }

    pub(crate) fn push_text_view_state(&self, state: Entity<TextViewState>) {
        self.text_view_state_stack.borrow_mut().push(state);
    }

    pub(crate) fn pop_text_view_state(&self) {
        self.text_view_state_stack.borrow_mut().pop();
    }

    /// Enters the table cell being prepainted or painted.
    pub(crate) fn push_table_cell(&self, bounds: Bounds<Pixels>) {
        self.table_cell_stack.borrow_mut().push(bounds);
    }

    pub(crate) fn pop_table_cell(&self) {
        self.table_cell_stack.borrow_mut().pop();
    }

    /// The table cell being prepainted or painted, if any.
    pub(crate) fn table_cell(&self) -> Option<Bounds<Pixels>> {
        self.table_cell_stack.borrow().last().copied()
    }
}

/// Confines a selection to its anchor cell and excludes text in other cells.
pub(crate) fn confine_to_cell(
    anchor_cell: Option<(Point<Pixels>, Bounds<Pixels>)>,
    painting: Option<Bounds<Pixels>>,
    anchor: Point<Pixels>,
    cursor: Point<Pixels>,
) -> Option<(Point<Pixels>, Point<Pixels>)> {
    let Some((_, cell)) = anchor_cell.filter(|(cell_anchor, _)| *cell_anchor == anchor) else {
        return Some((anchor, cursor));
    };
    if painting != Some(cell) {
        return None;
    }
    let cursor = gpui::point(
        cursor.x.clamp(cell.left(), cell.right()),
        cursor.y.clamp(cell.top(), cell.bottom()),
    );
    Some((anchor, cursor))
}

#[cfg(test)]
mod tests {
    mod table_cell {
        use gpui::{Bounds, point, px, size};

        use super::super::confine_to_cell;

        fn cell(x: f32) -> Bounds<gpui::Pixels> {
            Bounds::new(point(px(x), px(0.)), size(px(100.), px(30.)))
        }

        #[test]
        fn a_drag_outside_a_cell_is_unchanged() {
            let (anchor, cursor) = (point(px(5.), px(5.)), point(px(250.), px(80.)));
            assert_eq!(
                confine_to_cell(None, Some(cell(0.)), anchor, cursor),
                Some((anchor, cursor))
            );
            // A cell from an older drag does not hold this anchor.
            let old = Some((point(px(50.), px(10.)), cell(0.)));
            assert_eq!(
                confine_to_cell(old, None, anchor, cursor),
                Some((anchor, cursor))
            );
        }

        #[test]
        fn a_drag_from_a_cell_selects_nothing_outside_it() {
            let anchor = point(px(10.), px(10.));
            let anchor_cell = Some((anchor, cell(0.)));
            let cursor = point(px(150.), px(20.));
            assert_eq!(
                confine_to_cell(anchor_cell, Some(cell(100.)), anchor, cursor),
                None
            );
            assert_eq!(confine_to_cell(anchor_cell, None, anchor, cursor), None);
        }

        #[test]
        fn a_drag_from_a_cell_is_clamped_to_it() {
            let anchor = point(px(10.), px(10.));
            let anchor_cell = Some((anchor, cell(0.)));
            assert_eq!(
                confine_to_cell(
                    anchor_cell,
                    Some(cell(0.)),
                    anchor,
                    point(px(250.), px(80.))
                ),
                Some((anchor, point(px(100.), px(30.))))
            );
            assert_eq!(
                confine_to_cell(
                    anchor_cell,
                    Some(cell(0.)),
                    anchor,
                    point(px(-20.), px(-5.))
                ),
                Some((anchor, point(px(0.), px(0.))))
            );
            let inside = point(px(60.), px(12.));
            assert_eq!(
                confine_to_cell(anchor_cell, Some(cell(0.)), anchor, inside),
                Some((anchor, inside))
            );
        }
    }
}
