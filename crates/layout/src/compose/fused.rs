//! Fused views: many small visual items painted by one view, each where its
//! host drew a placeholder cell (#241). The `MeterBank` cell lease, made
//! generic. See `docs/design/compositing.md`.

use crate::gpui;
use guiraffe_core::paint::PaintContext;
use guiraffe_gpui::{
    App, Bounds, ContentMask, Context, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, Refineable, Style, StyleRefinement, Styled, Task, Window,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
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

/// A fused item's stable key: a track id, say. Survives reordering and
/// resizing ([`Fused::set_keys`]).
pub type FusedKey = u64;

#[derive(Debug, Clone, Copy)]
struct Slot {
    key: FusedKey,
    place: Option<FusedPlace>,
    /// The lease of the cell element drawn last; 0 for none.
    lease: u64,
}

impl Slot {
    fn new(key: FusedKey) -> Self {
        Self {
            key,
            place: None,
            lease: 0,
        }
    }
}

/// Which cell is drawn where, by key, in item order. Pure: a cell records
/// its place on every prepaint under its lease (its element state) and
/// releases it when the host stops drawing it.
#[derive(Debug, Default)]
pub(crate) struct FusedSlots {
    slots: Vec<Slot>,
    /// Key to position in `slots`.
    positions: HashMap<FusedKey, usize>,
    leases: u64,
}

impl FusedSlots {
    pub(crate) fn new(keys: impl IntoIterator<Item = FusedKey>) -> Self {
        let mut slots = Self::default();
        slots.set_keys(keys);
        slots
    }

    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }

    pub(crate) fn index_of(&self, key: FusedKey) -> Option<usize> {
        self.positions.get(&key).copied()
    }

    pub(crate) fn key(&self, index: usize) -> Option<FusedKey> {
        self.slots.get(index).map(|s| s.key)
    }

    /// The items are now `keys`, in that order (a repeated key counts once).
    /// Survivors keep their places and leases. True when a placed item went
    /// away or the order of placed items changed.
    pub(crate) fn set_keys(&mut self, keys: impl IntoIterator<Item = FusedKey>) -> bool {
        let mut slots = Vec::with_capacity(self.slots.len());
        let mut positions = HashMap::with_capacity(self.positions.len());
        for key in keys {
            if positions.contains_key(&key) {
                continue;
            }
            let slot = self
                .positions
                .get(&key)
                .and_then(|&i| self.slots.get(i))
                .copied()
                .unwrap_or(Slot::new(key));
            positions.insert(key, slots.len());
            slots.push(slot);
        }
        let changed = self
            .slots
            .iter()
            .enumerate()
            .any(|(i, old)| old.place.is_some() && positions.get(&old.key) != Some(&i));
        self.slots = slots;
        self.positions = positions;
        changed
    }

    /// A new lease, for a cell drawn for the first time.
    pub(crate) fn lease(&mut self) -> u64 {
        self.leases += 1;
        self.leases
    }

    /// Cell `key` drawn at `place` under `lease`. True when what the fused
    /// view paints changed.
    pub(crate) fn record(&mut self, key: FusedKey, lease: u64, place: FusedPlace) -> bool {
        let Some(slot) = self.index_of(key).and_then(|i| self.slots.get_mut(i)) else {
            return false;
        };
        let changed = slot.place != Some(place);
        slot.place = Some(place);
        slot.lease = lease;
        changed
    }

    /// The cell drawn under `lease` is gone: hide it, unless another drawing
    /// took it over. True when it was hidden.
    pub(crate) fn release(&mut self, key: FusedKey, lease: u64) -> bool {
        match self.index_of(key).and_then(|i| self.slots.get_mut(i)) {
            Some(slot) if slot.lease == lease && slot.place.is_some() => {
                *slot = Slot::new(key);
                true
            }
            _ => false,
        }
    }

    pub(crate) fn place(&self, key: FusedKey) -> Option<FusedPlace> {
        self.index_of(key)
            .and_then(|i| self.slots.get(i))
            .and_then(|s| s.place)
    }

    fn place_at(&self, index: usize) -> Option<FusedPlace> {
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
    key: FusedKey,
    lease: u64,
}

impl Drop for Lease {
    fn drop(&mut self) {
        let hidden = self
            .shared
            .slots
            .try_borrow_mut()
            .is_ok_and(|mut slots| slots.release(self.key, self.lease));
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
    /// Places for `count` items keyed `0..count`, none drawn yet.
    pub fn new(count: usize) -> Self {
        Self::keyed(0..count as FusedKey)
    }

    /// Places for items with these keys, in this order, none drawn yet.
    pub fn keyed(keys: impl IntoIterator<Item = FusedKey>) -> Self {
        Self {
            shared: Rc::new(Shared {
                id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
                slots: RefCell::new(FusedSlots::new(keys)),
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

    /// The items are now `keys`, in that order, resized in place: new keys
    /// are added, missing ones hidden, and survivors keep their cells and
    /// places whatever their position. Wakes [`Fused::watch`] when a drawn
    /// item went away or moved in the order.
    pub fn set_keys(&self, keys: impl IntoIterator<Item = FusedKey>) {
        if self.shared.slots.borrow_mut().set_keys(keys) {
            self.shared.signal();
        }
    }

    /// The position of item `key`, if it is one.
    pub fn index_of(&self, key: FusedKey) -> Option<usize> {
        self.shared.slots.borrow().index_of(key)
    }

    /// The key of the item at `index`.
    pub fn key(&self, index: usize) -> Option<FusedKey> {
        self.shared.slots.borrow().key(index)
    }

    /// Where item `key`'s cell was last drawn, if it is drawn.
    pub fn place(&self, key: FusedKey) -> Option<FusedPlace> {
        self.shared.slots.borrow().place(key)
    }

    /// Cell `key`'s element id: unique to these places, packed without
    /// allocating.
    pub fn cell_id(&self, key: FusedKey) -> ElementId {
        let mut id = [0; 20];
        id[..4].copy_from_slice(b"fcel");
        id[4..12].copy_from_slice(&self.shared.id.to_le_bytes());
        id[12..].copy_from_slice(&key.to_le_bytes());
        ElementId::OpaqueId(id)
    }

    /// Records that cell `key` is drawn at `bounds`, under the current
    /// content mask. Call it from the prepaint of a custom cell element whose
    /// id is [`Fused::cell_id`], with that element's `global_id`. The cell's
    /// element state holds a lease that hides the item once the host stops
    /// drawing it. Wakes [`Fused::watch`] when the place changed. A key that
    /// is not an item is ignored.
    pub fn record(
        &self,
        key: FusedKey,
        global_id: &GlobalElementId,
        bounds: Bounds<Pixels>,
        window: &mut Window,
    ) {
        if self.index_of(key).is_none() {
            return;
        }
        let place = FusedPlace {
            bounds,
            mask: window.content_mask().bounds,
        };
        let shared = &self.shared;
        let changed = window.with_element_state(global_id, |lease: Option<Lease>, _| {
            let lease = match lease {
                Some(lease) if lease.key == key && Rc::ptr_eq(&lease.shared, shared) => lease,
                other => {
                    // Another item drawn at this element path last frame:
                    // release it before leasing this one.
                    drop(other);
                    let lease = shared.slots.borrow_mut().lease();
                    Lease {
                        shared: shared.clone(),
                        key,
                        lease,
                    }
                }
            };
            let changed = shared.slots.borrow_mut().record(key, lease.lease, place);
            (changed, lease)
        });
        if changed {
            shared.signal();
        }
    }

    /// A placeholder for item `key`: an element the host lays out like any
    /// other (style it), which paints nothing and takes no input.
    pub fn cell(&self, key: FusedKey) -> FusedCell {
        FusedCell {
            fused: self.clone(),
            key,
            style: StyleRefinement::default(),
        }
    }

    /// Calls `paint` for every drawn item, in item order, with its position
    /// (see [`Fused::key`]). The context's bounds are its cell's, and it is
    /// clipped as its host was.
    pub fn paint_each(
        &self,
        p: &mut PaintContext<'_>,
        mut paint: impl FnMut(usize, &mut PaintContext<'_>),
    ) {
        let slots = self.shared.slots.borrow();
        for index in 0..slots.len() {
            let Some(place) = slots.place_at(index) else {
                continue;
            };
            p.with_content_mask(Some(ContentMask { bounds: place.mask }), |p| {
                paint(index, &mut p.at(place.bounds));
            });
        }
    }

    /// An element for the owning view's render: it takes no room and paints
    /// each drawn item with `paint` (see [`Fused::paint_each`]).
    pub fn painter<F>(&self, paint: F) -> FusedPainter<F>
    where
        F: FnMut(usize, &mut PaintContext<'_>) + 'static,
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
    key: FusedKey,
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
        Some(self.fused.cell_id(self.key))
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
            self.fused.record(self.key, global_id, bounds, window);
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
    F: FnMut(usize, &mut PaintContext<'_>) + 'static,
{
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl<F> Element for FusedPainter<F>
where
    F: FnMut(usize, &mut PaintContext<'_>) + 'static,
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
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let paint = &mut self.paint;
        self.fused
            .paint_each(&mut PaintContext::new(bounds, window, cx), |index, p| {
                paint(index, p)
            });
    }
}

/// An absolute, empty box: takes no room in its parent.
pub(crate) fn nothing() -> Style {
    Style {
        position: gpui::Position::Absolute,
        size: guiraffe_gpui::size(guiraffe_gpui::px(0.).into(), guiraffe_gpui::px(0.).into()),
        ..Style::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guiraffe_gpui::{point, px, size};

    fn place(x: f32) -> FusedPlace {
        let bounds = Bounds::new(point(px(x), px(0.)), size(px(4.), px(10.)));
        FusedPlace {
            bounds,
            mask: bounds,
        }
    }

    #[test]
    fn a_cell_moving_is_a_change_drawing_it_in_place_is_not() {
        let mut slots = FusedSlots::new(0..2);
        let lease = slots.lease();
        assert!(slots.record(0, lease, place(0.)));
        assert!(!slots.record(0, lease, place(0.)));
        assert!(slots.record(0, lease, place(5.)));
        assert!(
            !slots.record(9, lease, place(0.)),
            "out of range is ignored"
        );
        assert_eq!(slots.place(0), Some(place(5.)));
        assert_eq!(slots.place(1), None);
    }

    #[test]
    fn a_stale_lease_never_hides_a_cell_another_drawing_took_over() {
        let mut slots = FusedSlots::new(0..1);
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
    fn cell_ids_are_scoped_per_fused_view() {
        let (a, b) = (Fused::new(4), Fused::new(4));
        assert_ne!(a.cell_id(0), b.cell_id(0));
        assert_ne!(a.cell_id(0), a.cell_id(1));
        assert_eq!(a.cell_id(3), a.clone().cell_id(3));
    }

    #[test]
    fn set_keys_resizes_in_place_and_survivors_keep_their_places() {
        let mut slots = FusedSlots::new(0..3);
        let lease = slots.lease();
        slots.record(0, lease, place(0.));
        slots.record(2, lease, place(8.));
        assert!(!slots.set_keys([0, 1, 2, 3]), "growing moves nothing drawn");
        assert_eq!(slots.len(), 4);
        assert_eq!(slots.place(2), Some(place(8.)));
        assert!(slots.set_keys([2, 3, 0]), "item 2 moved to the front");
        assert_eq!((slots.index_of(2), slots.key(0)), (Some(0), Some(2)));
        assert_eq!(slots.place(0), Some(place(0.)), "survivor keeps its place");
        assert_eq!(slots.index_of(1), None);
        assert!(
            !slots.record(1, lease, place(0.)),
            "a removed key is ignored"
        );
        assert!(slots.release(2, lease), "its lease still releases it");
        assert!(slots.set_keys([3]), "a drawn item went away");
        assert!(!slots.set_keys([3, 3]), "a repeated key counts once");
        assert_eq!(slots.len(), 1);
    }
}
