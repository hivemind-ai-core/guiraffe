//! Fused views: many small visual items painted by one view, each where its
//! host drew a placeholder cell (#241). The `MeterBank` cell lease, made
//! generic. See `docs/design/compositing.md`.

use crate::gpui;
use gpui_kit::{
    App, Bounds, ContentMask, Context, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, Refineable, Style, StyleRefinement, Styled, Task, Window,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Where a cell was last drawn: its bounds and its host's clip, in window
/// coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FusedPlace {
    /// The cell's bounds.
    pub bounds: Bounds<Pixels>,
    /// The content mask the host drew the cell under; paint the item inside it.
    pub mask: Bounds<Pixels>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Slot {
    place: Option<FusedPlace>,
    /// The lease of the cell element drawn last; 0 for none.
    lease: u64,
}

/// Which cell is drawn where. Pure: a cell records its place on every
/// prepaint under its lease (its element state) and releases it when the host
/// stops drawing it.
#[derive(Debug, Default)]
pub(crate) struct FusedSlots {
    slots: Vec<Slot>,
    leases: u64,
}

impl FusedSlots {
    pub(crate) fn new(count: usize) -> Self {
        Self {
            slots: vec![Slot::default(); count],
            leases: 0,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }

    /// Grows or shrinks to `count` items; true when a placed item went away.
    pub(crate) fn set_len(&mut self, count: usize) -> bool {
        let dropped = self.slots.iter().skip(count).any(|s| s.place.is_some());
        self.slots.resize(count, Slot::default());
        dropped
    }

    /// A new lease, for a cell drawn for the first time.
    pub(crate) fn lease(&mut self) -> u64 {
        self.leases += 1;
        self.leases
    }

    /// Cell `index` drawn at `place` under `lease`. True when what the fused
    /// view paints changed.
    pub(crate) fn record(&mut self, index: usize, lease: u64, place: FusedPlace) -> bool {
        let Some(slot) = self.slots.get_mut(index) else {
            return false;
        };
        let changed = slot.place != Some(place);
        *slot = Slot {
            place: Some(place),
            lease,
        };
        changed
    }

    /// The cell drawn under `lease` is gone: hide it, unless another drawing
    /// took it over. True when it was hidden.
    pub(crate) fn release(&mut self, index: usize, lease: u64) -> bool {
        match self.slots.get_mut(index) {
            Some(slot) if slot.lease == lease && slot.place.is_some() => {
                *slot = Slot::default();
                true
            }
            _ => false,
        }
    }

    pub(crate) fn place(&self, index: usize) -> Option<FusedPlace> {
        self.slots.get(index).and_then(|s| s.place)
    }
}

struct Shared {
    /// Unique per `Fused`: scopes the cells' element ids.
    id: u64,
    slots: RefCell<FusedSlots>,
    changed: Cell<bool>,
    waker: Cell<Option<std::task::Waker>>,
}

impl Shared {
    fn signal(&self) {
        self.changed.set(true);
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }
}

/// A cell's element state: held while the host keeps drawing the cell, and
/// dropped by GPUI with the element state once it stops, which hides the item.
struct Lease {
    shared: Rc<Shared>,
    index: usize,
    lease: u64,
}

impl Drop for Lease {
    fn drop(&mut self) {
        let hidden = self
            .shared
            .slots
            .try_borrow_mut()
            .is_ok_and(|mut slots| slots.release(self.index, self.lease));
        if hidden {
            self.shared.signal();
        }
    }
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// The places of a fused view's items: one view paints N items, each where a
/// host drew its [`FusedCell`], with no entity per item.
///
/// Hosts place cells ([`Fused::cell`], or a custom element calling
/// [`Fused::record`]) anywhere: rows of a list, strips of a mixer. A cell
/// takes room and paints nothing. The owning view paints every item at its
/// cell with [`Fused::paint_each`] (or the [`Fused::painter`] element), so
/// changing N items repaints one view and no host. When a host moves a cell
/// (scrolls, resizes) or stops drawing it, [`Fused::watch`] notifies the
/// owner, which paints the item at its new place, or not at all, next frame.
///
/// The owning view must paint after the hosts (a later sibling, or an
/// overlay, see [`Decorate`](crate::Decorate)) and where no ancestor clips
/// it; each item is clipped as its host clips the cell. Clones share the
/// places. Draw each cell in one place at a time.
#[derive(Clone)]
pub struct Fused {
    shared: Rc<Shared>,
}

impl Fused {
    /// Places for `count` items, none drawn yet.
    pub fn new(count: usize) -> Self {
        Self {
            shared: Rc::new(Shared {
                id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
                slots: RefCell::new(FusedSlots::new(count)),
                changed: Cell::new(false),
                waker: Cell::new(None),
            }),
        }
    }

    /// How many items there are.
    pub fn len(&self) -> usize {
        self.shared.slots.borrow().len()
    }

    /// Whether there are no items.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Grows or shrinks to `count` items. Items past `count` are hidden.
    pub fn set_len(&self, count: usize) {
        if self.shared.slots.borrow_mut().set_len(count) {
            self.shared.signal();
        }
    }

    /// Where item `index`'s cell was last drawn, if it is drawn.
    pub fn place(&self, index: usize) -> Option<FusedPlace> {
        self.shared.slots.borrow().place(index)
    }

    /// Cell `index`'s element id: unique to these places, packed without
    /// allocating.
    pub fn cell_id(&self, index: usize) -> ElementId {
        let mut id = [0; 20];
        id[..4].copy_from_slice(b"fcel");
        id[4..12].copy_from_slice(&self.shared.id.to_le_bytes());
        id[12..].copy_from_slice(&(index as u64).to_le_bytes());
        ElementId::OpaqueId(id)
    }

    /// Records that cell `index` is drawn at `bounds`, under the current
    /// content mask. Call it from the prepaint of a custom cell element whose
    /// id is [`Fused::cell_id`], with that element's `global_id`. The cell's
    /// element state holds a lease that hides the item once the host stops
    /// drawing it. Wakes [`Fused::watch`] when the place changed.
    pub fn record(
        &self,
        index: usize,
        global_id: &GlobalElementId,
        bounds: Bounds<Pixels>,
        window: &mut Window,
    ) {
        if index >= self.len() {
            return;
        }
        let place = FusedPlace {
            bounds,
            mask: window.content_mask().bounds,
        };
        let shared = &self.shared;
        let changed = window.with_element_state(global_id, |lease: Option<Lease>, _| {
            let lease = match lease {
                Some(lease) if lease.index == index && Rc::ptr_eq(&lease.shared, shared) => lease,
                other => {
                    // Another item drawn at this element path last frame:
                    // release it before leasing this one.
                    drop(other);
                    let lease = shared.slots.borrow_mut().lease();
                    Lease {
                        shared: shared.clone(),
                        index,
                        lease,
                    }
                }
            };
            let changed = shared.slots.borrow_mut().record(index, lease.lease, place);
            (changed, lease)
        });
        if changed {
            shared.signal();
        }
    }

    /// A placeholder for item `index`: an element the host lays out like any
    /// other (style it), which paints nothing and takes no input.
    pub fn cell(&self, index: usize) -> FusedCell {
        FusedCell {
            fused: self.clone(),
            index,
            style: StyleRefinement::default(),
        }
    }

    /// Calls `paint` for every drawn item with its cell's bounds, inside the
    /// mask its host drew it under.
    pub fn paint_each(
        &self,
        window: &mut Window,
        mut paint: impl FnMut(usize, Bounds<Pixels>, &mut Window),
    ) {
        let slots = self.shared.slots.borrow();
        for index in 0..slots.len() {
            let Some(place) = slots.place(index) else {
                continue;
            };
            window.with_content_mask(Some(ContentMask { bounds: place.mask }), |window| {
                paint(index, place.bounds, window);
            });
        }
    }

    /// An element for the owning view's render: it takes no room and paints
    /// each drawn item with `paint` (see [`Fused::paint_each`]).
    pub fn painter<F>(&self, paint: F) -> FusedPainter<F>
    where
        F: FnMut(usize, Bounds<Pixels>, &mut Window, &mut App) + 'static,
    {
        FusedPainter {
            fused: self.clone(),
            paint,
        }
    }

    /// A task that notifies the owner `cx` whenever a cell moves, appears or
    /// goes away. Keep it in the owner.
    pub fn watch<T: 'static>(&self, cx: &mut Context<T>) -> Task<()> {
        let shared = self.shared.clone();
        cx.spawn(async move |this, cx| {
            loop {
                std::future::poll_fn(|task| {
                    if shared.changed.replace(false) {
                        std::task::Poll::Ready(())
                    } else {
                        shared.waker.set(Some(task.waker().clone()));
                        std::task::Poll::Pending
                    }
                })
                .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
    }
}

/// A fused item's placeholder ([`Fused::cell`]).
pub struct FusedCell {
    fused: Fused,
    index: usize,
    style: StyleRefinement,
}

impl Styled for FusedCell {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl IntoElement for FusedCell {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for FusedCell {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.fused.cell_id(self.index))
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
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.refine(&self.style);
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        if let Some(global_id) = global_id {
            self.fused.record(self.index, global_id, bounds, window);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

/// Paints a fused view's items ([`Fused::painter`]).
pub struct FusedPainter<F> {
    fused: Fused,
    paint: F,
}

impl<F> IntoElement for FusedPainter<F>
where
    F: FnMut(usize, Bounds<Pixels>, &mut Window, &mut App) + 'static,
{
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl<F> Element for FusedPainter<F>
where
    F: FnMut(usize, Bounds<Pixels>, &mut Window, &mut App) + 'static,
{
    type RequestLayoutState = ();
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
    ) -> (LayoutId, ()) {
        (window.request_layout(nothing(), [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let paint = &mut self.paint;
        self.fused
            .paint_each(window, |index, bounds, window| paint(index, bounds, window, cx));
    }
}

/// An absolute, empty box: takes no room in its parent.
pub(crate) fn nothing() -> Style {
    Style {
        position: gpui::Position::Absolute,
        size: gpui_kit::size(gpui_kit::px(0.).into(), gpui_kit::px(0.).into()),
        ..Style::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px, size};

    fn place(x: f32) -> FusedPlace {
        let bounds = Bounds::new(point(px(x), px(0.)), size(px(4.), px(10.)));
        FusedPlace { bounds, mask: bounds }
    }

    #[test]
    fn a_cell_moving_is_a_change_drawing_it_in_place_is_not() {
        let mut slots = FusedSlots::new(2);
        let lease = slots.lease();
        assert!(slots.record(0, lease, place(0.)));
        assert!(!slots.record(0, lease, place(0.)));
        assert!(slots.record(0, lease, place(5.)));
        assert!(!slots.record(9, lease, place(0.)), "out of range is ignored");
        assert_eq!(slots.place(0), Some(place(5.)));
        assert_eq!(slots.place(1), None);
    }

    #[test]
    fn a_stale_lease_never_hides_a_cell_another_drawing_took_over() {
        let mut slots = FusedSlots::new(1);
        let old = slots.lease();
        slots.record(0, old, place(0.));
        let new = slots.lease();
        slots.record(0, new, place(5.));
        assert!(!slots.release(0, old));
        assert_eq!(slots.place(0), Some(place(5.)));
        assert!(slots.release(0, new));
        assert_eq!(slots.place(0), None);
        assert!(!slots.release(0, new), "already hidden");
    }

    #[test]
    fn shrinking_hides_the_items_past_the_end() {
        let mut slots = FusedSlots::new(3);
        let lease = slots.lease();
        slots.record(2, lease, place(0.));
        assert!(!slots.set_len(4));
        assert!(slots.set_len(2));
        assert_eq!(slots.len(), 2);
        assert_eq!(slots.place(2), None);
    }
}
