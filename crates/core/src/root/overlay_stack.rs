//! The open overlays of a window and who opened whom, so a popover can tell a press inside its
//! own descendant overlays (a dropdown list, a submenu, a Select list, a nested popover or a
//! context menu opened from within it) from a press outside the whole stack.
//!
//! An overlay registers an [`OverlayNode`] when it opens and drops it when it closes. Its
//! parent is found once, at open: the deepest open overlay of the window that holds (or
//! contains) the focus the new overlay is opened from. Keyboard and pointer opens from inside
//! an overlay's content always have focus there. Each frame the overlay's surface records its
//! hitbox through [`OverlayNode::surface`] (one hitbox and one cell write, no allocation); a
//! press is inside a descendant when it hits one of their surfaces. Nothing else runs per frame.

use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use crate::gpui::{
    AnyElement, App, Bounds, Element, ElementId, FocusHandle, GlobalElementId, Hitbox,
    HitboxBehavior, InspectorElementId, IntoElement, LayoutId, Pixels, Point, Window, WindowId,
};

use super::GlobalState;

pub(crate) struct Entry {
    window: WindowId,
    focus: FocusHandle,
    parent: Option<Weak<Entry>>,
    /// The surface's hitbox as last painted. Hitbox ids only grow (a replayed frame keeps its
    /// own), so a surface not painted this frame never matches the current hit test.
    hitbox: RefCell<Option<Hitbox>>,
}

/// An open overlay's place in its window's overlay stack. Keep it while the overlay is open and
/// drop it when it closes; clones share the registration.
#[derive(Clone)]
pub struct OverlayNode(Rc<Entry>);

impl std::fmt::Debug for OverlayNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OverlayNode")
            .field("depth", &self.depth())
            .finish()
    }
}

impl OverlayNode {
    /// Registers an overlay that takes `focus` when shown, opened from `origin` (the focus where
    /// the user acted: the trigger or the content it lies in; `None` for the window's current
    /// focus). Call it before the overlay takes focus. Its parent is the deepest open overlay of
    /// the window whose focus is, or contains, `origin`; with none it is a root.
    pub fn open(
        focus: &FocusHandle,
        origin: Option<&FocusHandle>,
        window: &Window,
        cx: &App,
    ) -> Self {
        let window_id = window.window_handle().window_id();
        let origin = origin.cloned().or_else(|| window.focused(cx));
        let mut parent: Option<(usize, Rc<Entry>)> = None;
        let overlays = &GlobalState::global(cx).overlays;
        let mut overlays = overlays.borrow_mut();
        overlays.retain(|entry| entry.strong_count() > 0);
        if let Some(origin) = origin.as_ref() {
            for entry in overlays.iter().filter_map(Weak::upgrade) {
                if entry.window != window_id || entry.focus == *focus {
                    continue;
                }
                if entry.focus == *origin || entry.focus.contains(origin, window) {
                    let depth = OverlayNode(entry.clone()).depth();
                    if parent.as_ref().is_none_or(|(d, _)| depth >= *d) {
                        parent = Some((depth, entry));
                    }
                }
            }
        }
        let entry = Rc::new(Entry {
            window: window_id,
            focus: focus.clone(),
            parent: parent.map(|(_, entry)| Rc::downgrade(&entry)),
            hitbox: RefCell::new(None),
        });
        overlays.push(Rc::downgrade(&entry));
        Self(entry)
    }

    /// Registers an overlay opened by `parent` itself (a submenu of a menu).
    pub fn open_child(parent: &OverlayNode, focus: &FocusHandle, cx: &App) -> Self {
        let entry = Rc::new(Entry {
            window: parent.0.window,
            focus: focus.clone(),
            parent: Some(Rc::downgrade(&parent.0)),
            hitbox: RefCell::new(None),
        });
        let overlays = &GlobalState::global(cx).overlays;
        let mut overlays = overlays.borrow_mut();
        overlays.retain(|entry| entry.strong_count() > 0);
        overlays.push(Rc::downgrade(&entry));
        Self(entry)
    }

    /// The overlay that opened this one, while it is open.
    pub fn parent(&self) -> Option<OverlayNode> {
        self.0.parent.as_ref()?.upgrade().map(OverlayNode)
    }

    /// How many open overlays lie below this one (0 for a root).
    pub fn depth(&self) -> usize {
        let mut depth = 0;
        let mut at = self.parent();
        while let Some(node) = at {
            depth += 1;
            at = node.parent();
        }
        depth
    }

    /// Whether `ancestor` opened this overlay, directly or through others.
    pub fn descends_from(&self, ancestor: &OverlayNode) -> bool {
        let mut at = self.parent();
        while let Some(node) = at {
            if Rc::ptr_eq(&node.0, &ancestor.0) {
                return true;
            }
            at = node.parent();
        }
        false
    }

    /// Whether a press at `position` lands on the surface of an open overlay this one opened,
    /// at any depth. A popover's outside-press dismissal asks this first: such a press is inside.
    pub fn descendant_contains(&self, position: Point<Pixels>, window: &Window, cx: &App) -> bool {
        let window_id = window.window_handle().window_id();
        let overlays = GlobalState::global(cx).overlays.borrow();
        overlays.iter().filter_map(Weak::upgrade).any(|entry| {
            entry.window == window_id
                && OverlayNode(entry.clone()).descends_from(self)
                && entry
                    .hitbox
                    .borrow()
                    .as_ref()
                    .is_some_and(|hitbox| hitbox.is_hovered_at(position, window))
        })
    }

    /// Wraps the overlay's surface so each frame records its hitbox (inserted over the
    /// surface's own, without blocking it).
    pub fn surface(&self, child: impl IntoElement) -> OverlaySurface {
        OverlaySurface {
            node: self.clone(),
            child: Some(child.into_any_element()),
        }
    }

    /// The window's open overlay surfaces as last painted: (depth, bounds), in opening order
    /// (test support: where to press inside a nested overlay).
    #[doc(hidden)]
    pub fn surfaces(window: &Window, cx: &App) -> Vec<(usize, Bounds<Pixels>)> {
        let window_id = window.window_handle().window_id();
        GlobalState::global(cx)
            .overlays
            .borrow()
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|entry| entry.window == window_id)
            .filter_map(|entry| {
                let bounds = entry.hitbox.borrow().as_ref().map(|hitbox| hitbox.bounds)?;
                Some((OverlayNode(entry).depth(), bounds))
            })
            .collect()
    }

    /// How many overlays are registered app-wide, closed ones not yet pruned included (tests).
    #[doc(hidden)]
    pub fn registered(cx: &App) -> usize {
        GlobalState::global(cx)
            .overlays
            .borrow()
            .iter()
            .filter(|entry| entry.strong_count() > 0)
            .count()
    }
}

/// An overlay's surface: lays out and paints its child unchanged and records the child's hitbox
/// for its [`OverlayNode`].
pub struct OverlaySurface {
    node: OverlayNode,
    child: Option<AnyElement>,
}

impl IntoElement for OverlaySurface {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for OverlaySurface {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut child = self
            .child
            .take()
            .unwrap_or_else(|| crate::gpui::Empty.into_any_element());
        let layout_id = child.request_layout(window, cx);
        (layout_id, child)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        child.prepaint(window, cx);
        // After the child, so it lies above the child's own (occluding) hitbox in the hit test.
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        *self.node.0.hitbox.borrow_mut() = Some(hitbox);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        child.paint(window, cx);
    }
}

/// Wraps an overlay's trigger and registers `handle` on its dispatch node each frame without
/// focusing it, so [`OverlayNode::open`] can find the overlay the trigger lies in from it.
#[doc(hidden)]
pub struct TriggerNode {
    handle: FocusHandle,
    child: Option<AnyElement>,
}

impl TriggerNode {
    #[doc(hidden)]
    pub fn new(handle: FocusHandle, child: impl IntoElement) -> Self {
        Self {
            handle,
            child: Some(child.into_any_element()),
        }
    }
}

impl IntoElement for TriggerNode {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TriggerNode {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut child = self
            .child
            .take()
            .unwrap_or_else(|| crate::gpui::Empty.into_any_element());
        let layout_id = child.request_layout(window, cx);
        (layout_id, child)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.set_focus_handle(&self.handle, cx);
        child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        child.paint(window, cx);
    }
}
