//! Decoupled regions (#241): a view whose notifies stay inside it. See
//! `docs/design/compositing.md`.

use guiraffe_gpui::{AnyElement, AnyView, Entity, IntoElement, Render, StyleRefinement, Styled};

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
    movable: bool,
}

impl Region {
    /// Lets the region be drawn from last frame where it moved (a row of a
    /// scrolled list), moved by whole device pixels, instead of rendering the
    /// view again. For views whose input reads their hitboxes (the listeners
    /// `div` installs); see `ViewElement::movable` for what cannot move.
    pub fn movable(mut self) -> Self {
        self.movable = true;
        self
    }
}

/// Places `view` as a decoupled region. Give it a size
/// (`region(&clock).w(px(80.)).h(px(20.))`, or `.size_full()`); without one
/// it takes no room.
pub fn region<V: Render>(view: &Entity<V>) -> Region {
    Region {
        view: AnyView::from(view.clone()),
        style: StyleRefinement::default(),
        movable: false,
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
        let element = self.view.cached(self.style);
        if self.movable {
            element.movable().into_any_element()
        } else {
            element.into_any_element()
        }
    }
}
