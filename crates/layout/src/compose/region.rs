//! Decoupled regions (#241): a view whose notifies stay inside it. See
//! `docs/design/compositing.md`.

use gpui_kit::{AnyElement, AnyView, Entity, IntoElement, Render, StyleRefinement, Styled};

/// A view placed as a decoupled region ([`region`]): sized by its host like
/// any element (it is `Styled`), drawn by the view itself.
///
/// Notifying the view renders it alone: its host and its siblings are not
/// rendered, and are copied from last frame around it. This holds wherever
/// the region sits: in a stack, a [`Layers`](crate::Layers) slot, a scroll
/// area or a list row. Its size is its host's to decide; the view's own
/// content is laid out inside it and never asks the host to lay out again.
pub struct Region {
    view: AnyView,
    style: StyleRefinement,
}

/// Places `view` as a decoupled region. Give it a size
/// (`region(&clock).w(px(80.)).h(px(20.))`, or `.size_full()`); without one
/// it takes no room.
pub fn region<V: Render>(view: &Entity<V>) -> Region {
    Region {
        view: AnyView::from(view.clone()),
        style: StyleRefinement::default(),
    }
}

impl Styled for Region {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl IntoElement for Region {
    type Element = AnyElement;

    fn into_element(self) -> AnyElement {
        self.view.cached(self.style).into_any_element()
    }
}
