//! The selection block (docs/design/blocks/selection.md): one GPUI-free model of a selected
//! set over the caller's stable item ids, with an anchor for Shift-range, a focus for the
//! keyboard cursor, and a modifier policy that maps held keys to a [`SelectMode`].
//!
//! ```
//! use guiraffe_geometry::select::{ListOrder, SelectMode, SelectOp, Selection};
//!
//! let rows = [10u32, 11, 12, 13, 14];
//! let order = ListOrder(&rows);
//! let mut sel = Selection::new();
//! sel.apply(SelectOp::Click { key: 11, mode: SelectMode::Replace }, &order);
//! sel.apply(SelectOp::Click { key: 13, mode: SelectMode::Range }, &order);
//! assert_eq!(sel.iter().collect::<Vec<_>>(), [11, 12, 13]);
//! sel.apply(SelectOp::Click { key: 12, mode: SelectMode::Toggle }, &order);
//! assert!(!sel.contains(12) && sel.len() == 2);
//! ```
//!
//! Every operation reuses the selection's buffers: once they have grown to the largest
//! selection seen, applying operations (box selection on every pointer move included)
//! allocates nothing.

use std::collections::HashSet;
use std::hash::Hash;

use crate::{Modifier, Modifiers, WorldRect};

/// The selected set, the anchor (for Shift-range) and the focus (keyboard cursor).
/// `K` is the caller's stable id: a note id, a `(lane, key)` pair, a row id. Never an index
/// that an edit can shift, unless the caller remaps it.
#[derive(Debug)]
pub struct Selection<K> {
    set: HashSet<K>,
    order: Vec<K>,
    anchor: Option<K>,
    focus: Option<K>,
    version: u64,
    // The previous set while a replacing operation rebuilds it (reused, never cloned).
    scratch: HashSet<K>,
}

impl<K> Default for Selection<K> {
    fn default() -> Self {
        Self {
            set: HashSet::new(),
            order: Vec::new(),
            anchor: None,
            focus: None,
            version: 0,
            scratch: HashSet::new(),
        }
    }
}

impl<K: Copy + Eq + Hash> Clone for Selection<K> {
    fn clone(&self) -> Self {
        Self {
            set: self.set.clone(),
            order: self.order.clone(),
            anchor: self.anchor,
            focus: self.focus,
            version: self.version,
            scratch: HashSet::new(),
        }
    }

    /// Reuses `self`'s buffers: no allocation once they are large enough.
    fn clone_from(&mut self, source: &Self) {
        // Not `HashSet::clone_from`: it reallocates whenever the bucket counts differ.
        self.set.clear();
        self.set.extend(source.order.iter().copied());
        self.order.clone_from(&source.order);
        self.anchor = source.anchor;
        self.focus = source.focus;
        self.version = source.version;
    }
}

/// Equal when the selected sets, anchors and focuses are; order and version are ignored.
impl<K: Copy + Eq + Hash> PartialEq for Selection<K> {
    fn eq(&self, other: &Self) -> bool {
        self.anchor == other.anchor && self.focus == other.focus && self.set == other.set
    }
}

/// One user operation on a [`Selection`]. Borrowed slices keep it allocation-free.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectOp<'a, K> {
    /// A click on `key`: select only it (Replace), toggle it (Toggle), add it (Add),
    /// select the anchor..key range (Range), or add that range (RangeAdd).
    Click { key: K, mode: SelectMode },
    /// Box select: `hits` come from a rect query (see [`BoxSelect`]). Replace selects only
    /// the hits, Toggle flips each (XOR), Add (and Range, RangeAdd) adds them.
    Box { hits: &'a [K], mode: SelectMode },
    /// Every item of the ordering.
    All,
    /// Nothing. The focus stays for keyboard navigation; the anchor goes.
    None,
    /// Every item of the ordering not selected now.
    Invert,
    /// Keyboard: move the focus `delta` steps through the ordering; `extend` (Shift-arrows)
    /// selects the anchor..focus range, otherwise the new focus alone. With no focus the
    /// first item is the start.
    Step { delta: isize, extend: bool },
    /// Exactly these items (a host write). The anchor and focus stay if still selected.
    Set(&'a [K]),
}

/// How a click or box changes the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum SelectMode {
    /// Select only the clicked item (or the box's hits).
    #[default]
    Replace,
    /// Flip the clicked item (or each hit).
    Toggle,
    /// Select from the anchor to the clicked item, dropping the rest.
    Range,
    /// Add the anchor..clicked range to the selection.
    RangeAdd,
    /// Add the clicked item (or the hits).
    Add,
}

/// What "from the anchor to here" means: list order for rows, time order for keys. The
/// caller implements it over its own data; [`ListOrder`], [`IndexOrder`] and [`NoOrder`]
/// cover the common cases.
pub trait Ordering<K> {
    /// The ids from `a` to `b` inclusive, in order (either direction), into `out`.
    fn between(&self, a: K, b: K, out: &mut dyn FnMut(K));
    /// The id `delta` steps from `from`, clamped to the ends; `None` when `from` is unknown.
    fn step(&self, from: K, delta: isize) -> Option<K>;
    /// Every id, in order (for select-all and invert).
    fn all(&self, out: &mut dyn FnMut(K));
}

/// No ordering: a range is just its two ends, and there is nothing to select all of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoOrder;

impl<K: Eq> Ordering<K> for NoOrder {
    fn between(&self, a: K, b: K, out: &mut dyn FnMut(K)) {
        let same = a == b;
        out(a);
        if !same {
            out(b);
        }
    }
    fn step(&self, from: K, _delta: isize) -> Option<K> {
        Some(from)
    }
    fn all(&self, _out: &mut dyn FnMut(K)) {}
}

/// The order of a slice of ids (display order). Finding an id is a linear scan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListOrder<'a, K>(pub &'a [K]);

impl<K: Copy + Eq> ListOrder<'_, K> {
    fn position(&self, k: K) -> Option<usize> {
        self.0.iter().position(|&x| x == k)
    }
}

impl<K: Copy + Eq> Ordering<K> for ListOrder<'_, K> {
    fn between(&self, a: K, b: K, out: &mut dyn FnMut(K)) {
        let (Some(i), Some(j)) = (self.position(a), self.position(b)) else {
            return;
        };
        let (lo, hi) = (i.min(j), i.max(j));
        if i <= j {
            self.0[lo..=hi].iter().for_each(|&k| out(k));
        } else {
            self.0[lo..=hi].iter().rev().for_each(|&k| out(k));
        }
    }
    fn step(&self, from: K, delta: isize) -> Option<K> {
        let i = self.position(from)?;
        let to = i
            .saturating_add_signed(delta)
            .min(self.0.len().saturating_sub(1));
        self.0.get(to).copied()
    }
    fn all(&self, out: &mut dyn FnMut(K)) {
        self.0.iter().for_each(|&k| out(k));
    }
}

/// Dense indices `0..len` (rows of a list or grid), in index order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IndexOrder {
    pub len: usize,
}

impl Ordering<usize> for IndexOrder {
    fn between(&self, a: usize, b: usize, out: &mut dyn FnMut(usize)) {
        if self.len == 0 {
            return;
        }
        let last = self.len - 1;
        let (a, b) = (a.min(last), b.min(last));
        if a <= b {
            (a..=b).for_each(out);
        } else {
            (b..=a).rev().for_each(out);
        }
    }
    fn step(&self, from: usize, delta: isize) -> Option<usize> {
        (from < self.len).then(|| from.saturating_add_signed(delta).min(self.len - 1))
    }
    fn all(&self, out: &mut dyn FnMut(usize)) {
        (0..self.len).for_each(out);
    }
}

impl<K: Copy + Eq + Hash> Selection<K> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `k` is selected. O(1).
    pub fn contains(&self, k: K) -> bool {
        self.set.contains(&k)
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// The selected ids in the order they were selected.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = K> + '_ {
        self.order.iter().copied()
    }

    /// The selected ids in the order they were selected.
    pub fn as_slice(&self) -> &[K] {
        &self.order
    }

    /// Where the next Shift-range starts: the last plain, toggle or add click.
    pub fn anchor(&self) -> Option<K> {
        self.anchor
    }

    /// The keyboard cursor: the last clicked or stepped-to id.
    pub fn focus(&self) -> Option<K> {
        self.focus
    }

    /// Set the anchor and focus without changing the set (a host restoring a cursor).
    /// Returns whether either changed.
    pub fn set_anchor_focus(&mut self, anchor: Option<K>, focus: Option<K>) -> bool {
        let changed = self.anchor != anchor || self.focus != focus;
        self.anchor = anchor;
        self.focus = focus;
        self.bump(changed)
    }

    /// Bumped on every change, so painters re-sketch only when it moves.
    pub fn version(&self) -> u64 {
        self.version
    }

    fn bump(&mut self, changed: bool) -> bool {
        if changed {
            self.version = self.version.wrapping_add(1);
        }
        changed
    }

    /// Apply one user operation. Returns whether the set, the anchor or the focus changed.
    pub fn apply<O: Ordering<K> + ?Sized>(&mut self, op: SelectOp<'_, K>, order: &O) -> bool {
        let (anchor, focus) = (self.anchor, self.focus);
        let set_changed = match op {
            SelectOp::Click { key, mode } => self.click(key, mode, order),
            SelectOp::Box { hits, mode } => match mode {
                SelectMode::Replace => self.replace_with(|out| hits.iter().for_each(|&k| out(k))),
                SelectMode::Toggle => self.toggle_each(hits),
                SelectMode::Add | SelectMode::Range | SelectMode::RangeAdd => {
                    let mut changed = false;
                    for &k in hits {
                        changed |= self.insert(k);
                    }
                    changed
                }
            },
            SelectOp::All => self.replace_with(|out| order.all(out)),
            SelectOp::None => {
                self.anchor = None;
                let changed = !self.order.is_empty();
                self.set.clear();
                self.order.clear();
                changed
            }
            SelectOp::Invert => {
                std::mem::swap(&mut self.set, &mut self.scratch);
                self.set.clear();
                self.order.clear();
                let (set, order_buf, prev) = (&mut self.set, &mut self.order, &self.scratch);
                order.all(&mut |k| {
                    if !prev.contains(&k) && set.insert(k) {
                        order_buf.push(k);
                    }
                });
                // An inversion changes the set unless there was nothing to invert.
                !(self.set.is_empty() && self.scratch.is_empty())
            }
            SelectOp::Step { delta, extend } => {
                let from = match self.focus {
                    Some(f) => Some(f),
                    None => {
                        let mut first = None;
                        order.all(&mut |k| {
                            first.get_or_insert(k);
                        });
                        first
                    }
                };
                let Some(from) = from else {
                    return false;
                };
                let to = if self.focus.is_some() {
                    order.step(from, delta).unwrap_or(from)
                } else {
                    from
                };
                if extend {
                    let anchor = self.anchor.or(self.focus).unwrap_or(to);
                    self.anchor = Some(anchor);
                    self.focus = Some(to);
                    self.replace_with(|out| order.between(anchor, to, out))
                } else {
                    self.click(to, SelectMode::Replace, order)
                }
            }
            SelectOp::Set(keys) => {
                let changed = self.replace_with(|out| keys.iter().for_each(|&k| out(k)));
                if self.anchor.is_some_and(|a| !self.set.contains(&a)) {
                    self.anchor = None;
                }
                if self.focus.is_some_and(|f| !self.set.contains(&f)) {
                    self.focus = None;
                }
                changed
            }
        };
        let changed = set_changed || self.anchor != anchor || self.focus != focus;
        self.bump(changed)
    }

    fn click<O: Ordering<K> + ?Sized>(&mut self, key: K, mode: SelectMode, order: &O) -> bool {
        self.focus = Some(key);
        match mode {
            SelectMode::Replace => {
                self.anchor = Some(key);
                self.replace_with(|out| out(key))
            }
            SelectMode::Toggle => {
                self.anchor = Some(key);
                self.toggle_each(&[key])
            }
            SelectMode::Add => {
                self.anchor = Some(key);
                self.insert(key)
            }
            SelectMode::Range => {
                let anchor = *self.anchor.get_or_insert(key);
                self.replace_with(|out| order.between(anchor, key, out))
            }
            SelectMode::RangeAdd => {
                let anchor = *self.anchor.get_or_insert(key);
                let mut changed = false;
                let (set, order_buf) = (&mut self.set, &mut self.order);
                order.between(anchor, key, &mut |k| {
                    if set.insert(k) {
                        order_buf.push(k);
                        changed = true;
                    }
                });
                changed
            }
        }
    }

    fn insert(&mut self, k: K) -> bool {
        let new = self.set.insert(k);
        if new {
            self.order.push(k);
        }
        new
    }

    // XOR: one pass over the hits, then one compaction of the order for the removals.
    fn toggle_each(&mut self, keys: &[K]) -> bool {
        let mut removed = false;
        for &k in keys {
            if self.set.remove(&k) {
                removed = true;
            } else {
                self.set.insert(k);
                self.order.push(k);
            }
        }
        if removed {
            let set = &self.set;
            self.order.retain(|k| set.contains(k));
        }
        // A key toggled on, off and on again in one batch was pushed twice.
        if self.order.len() != self.set.len() {
            self.dedup_order();
        }
        !keys.is_empty()
    }

    // Rare (duplicate keys in one toggle batch): rebuild the order without repeats, reusing
    // the scratch set.
    fn dedup_order(&mut self) {
        self.scratch.clear();
        let scratch = &mut self.scratch;
        self.order.retain(|&k| scratch.insert(k));
    }

    // Replace the set with `fill`'s ids; exact change detection against the old set, kept in
    // the reused scratch set.
    fn replace_with(&mut self, fill: impl FnOnce(&mut dyn FnMut(K))) -> bool {
        std::mem::swap(&mut self.set, &mut self.scratch);
        self.set.clear();
        self.order.clear();
        let (set, order) = (&mut self.set, &mut self.order);
        fill(&mut |k| {
            if set.insert(k) {
                order.push(k);
            }
        });
        self.set != self.scratch
    }

    /// Drop ids for which `keep` is false (after an edit deleted items); the anchor and focus
    /// go with them. Returns whether anything changed.
    pub fn retain(&mut self, mut keep: impl FnMut(K) -> bool) -> bool {
        let before = self.order.len();
        let set = &mut self.set;
        self.order.retain(|&k| {
            let kept = keep(k);
            if !kept {
                set.remove(&k);
            }
            kept
        });
        let mut changed = self.order.len() != before;
        if self.anchor.is_some_and(|a| !keep(a)) {
            self.anchor = None;
            changed = true;
        }
        if self.focus.is_some_and(|f| !keep(f)) {
            self.focus = None;
            changed = true;
        }
        self.bump(changed)
    }
}

/// Which modifiers pick which mode. One policy per app, overridable per widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SelectModifiers {
    /// Click toggles, box toggles (default: [`Modifier::Command`], Cmd or Ctrl). `None`: off.
    pub toggle: Option<Modifier>,
    /// Click selects the anchor..clicked range (default: Shift). With `toggle` too, the range
    /// is added. `None`: off.
    pub range: Option<Modifier>,
    /// Box adds to the selection (default: Shift). `None`: off.
    pub add: Option<Modifier>,
}

impl Default for SelectModifiers {
    fn default() -> Self {
        Self {
            toggle: Some(Modifier::Command),
            range: Some(Modifier::Shift),
            add: Some(Modifier::Shift),
        }
    }
}

fn held(m: Option<Modifier>, mods: &Modifiers) -> bool {
    m.is_some_and(|m| m.held(mods))
}

impl SelectModifiers {
    /// The mode a click with `mods` held picks: range and toggle together add the range.
    pub fn click_mode(&self, mods: &Modifiers) -> SelectMode {
        match (held(self.range, mods), held(self.toggle, mods)) {
            (true, true) => SelectMode::RangeAdd,
            (true, false) => SelectMode::Range,
            (false, true) => SelectMode::Toggle,
            (false, false) => SelectMode::Replace,
        }
    }

    /// The mode a box with `mods` held picks: toggle wins over add.
    pub fn box_mode(&self, mods: &Modifiers) -> SelectMode {
        if held(self.toggle, mods) {
            SelectMode::Toggle
        } else if held(self.add, mods) {
            SelectMode::Add
        } else {
            SelectMode::Replace
        }
    }
}

/// What box selection asks: the ids intersecting a world rect, into `out`. The spatial index
/// (docs/design/blocks/spatial-index.md) implements it; any closure
/// `Fn(WorldRect, &mut dyn FnMut(K))` does too.
pub trait RectQuery<K> {
    fn query(&self, rect: WorldRect, out: &mut dyn FnMut(K));
}

impl<K, F: Fn(WorldRect, &mut dyn FnMut(K))> RectQuery<K> for F {
    fn query(&self, rect: WorldRect, out: &mut dyn FnMut(K)) {
        self(rect, out)
    }
}

/// A box-selection gesture: remembers the selection at press, and on every move re-applies
/// the box's hits to it. Buffers are reused, so moves allocate nothing once warm.
#[derive(Debug)]
pub struct BoxSelect<K> {
    base: Selection<K>,
    next: Selection<K>,
    hits: Vec<K>,
    active: bool,
}

impl<K> Default for BoxSelect<K> {
    fn default() -> Self {
        Self {
            base: Selection::default(),
            next: Selection::default(),
            hits: Vec::new(),
            active: false,
        }
    }
}

impl<K: Copy + Eq + Hash> BoxSelect<K> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Start a box over `sel` as it is now.
    pub fn begin(&mut self, sel: &Selection<K>) {
        self.base.clone_from(sel);
        self.hits.clear();
        self.active = true;
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// The last move's hits.
    pub fn hits(&self) -> &[K] {
        &self.hits
    }

    /// The box now covers `rect`: `sel` becomes the press-time selection with the hits
    /// applied in `mode`. Returns whether `sel` changed since the last move.
    pub fn update(
        &mut self,
        sel: &mut Selection<K>,
        rect: WorldRect,
        query: &(impl RectQuery<K> + ?Sized),
        mode: SelectMode,
    ) -> bool {
        if !self.active {
            return false;
        }
        self.hits.clear();
        let hits = &mut self.hits;
        query.query(rect, &mut |k| hits.push(k));
        self.update_hits(sel, mode)
    }

    /// As [`Self::update`] with hits the caller has already gathered into [`Self::hits_mut`].
    pub fn update_hits(&mut self, sel: &mut Selection<K>, mode: SelectMode) -> bool {
        if !self.active {
            return false;
        }
        self.next.clone_from(&self.base);
        self.next.apply(
            SelectOp::Box {
                hits: &self.hits,
                mode,
            },
            &NoOrder,
        );
        if self.next == *sel {
            return false;
        }
        let version = sel.version.wrapping_add(1);
        sel.clone_from(&self.next);
        sel.version = version;
        true
    }

    /// The hit buffer, for callers that gather hits themselves (cleared by them).
    pub fn hits_mut(&mut self) -> &mut Vec<K> {
        &mut self.hits
    }

    /// End the gesture (release or cancel); the selection keeps the last move's result.
    pub fn end(&mut self) {
        self.active = false;
    }

    /// Cancel: `sel` goes back to the press-time selection. Returns whether it changed.
    pub fn cancel(&mut self, sel: &mut Selection<K>) -> bool {
        if !self.active {
            return false;
        }
        self.active = false;
        if *sel == self.base {
            return false;
        }
        let version = sel.version.wrapping_add(1);
        sel.clone_from(&self.base);
        sel.version = version;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorldPoint;

    fn ids(s: &Selection<u32>) -> Vec<u32> {
        s.iter().collect()
    }

    const ROWS: [u32; 6] = [0, 1, 2, 3, 4, 5];

    fn click(s: &mut Selection<u32>, key: u32, mode: SelectMode) -> bool {
        s.apply(SelectOp::Click { key, mode }, &ListOrder(&ROWS))
    }

    #[test]
    fn click_toggle_range_and_range_add() {
        let mut s = Selection::new();
        assert!(click(&mut s, 2, SelectMode::Replace));
        assert!(
            !click(&mut s, 2, SelectMode::Replace),
            "same click: no change"
        );
        assert!(click(&mut s, 4, SelectMode::Range));
        assert_eq!(ids(&s), [2, 3, 4]);
        assert_eq!((s.anchor(), s.focus()), (Some(2), Some(4)));
        assert!(
            click(&mut s, 0, SelectMode::Range),
            "range pivots on the anchor"
        );
        assert_eq!(ids(&s), [2, 1, 0]);
        assert!(click(&mut s, 1, SelectMode::Toggle));
        assert_eq!(ids(&s), [2, 0]);
        assert_eq!(s.anchor(), Some(1));
        assert!(click(&mut s, 3, SelectMode::RangeAdd));
        assert_eq!(ids(&s), [2, 0, 1, 3]);
        assert!(click(&mut s, 5, SelectMode::Add));
        assert!(s.contains(5) && s.len() == 5);
    }

    #[test]
    fn all_none_invert_set_and_retain() {
        let order = ListOrder(&ROWS);
        let mut s = Selection::new();
        assert!(s.apply(SelectOp::All, &order));
        assert_eq!(s.len(), 6);
        assert!(!s.apply(SelectOp::All, &order));
        click(&mut s, 1, SelectMode::Replace);
        assert!(s.apply(SelectOp::Invert, &order));
        assert_eq!(ids(&s), [0, 2, 3, 4, 5]);
        assert!(s.apply(SelectOp::Set(&[3, 9]), &order));
        assert_eq!(ids(&s), [3, 9]);
        assert_eq!(s.anchor(), None, "the anchor left the set");
        assert!(s.retain(|k| k < 5));
        assert_eq!(ids(&s), [3]);
        assert!(!s.retain(|_| true));
        assert!(s.apply(SelectOp::None, &order));
        assert!(s.is_empty());
        assert!(!s.apply(SelectOp::None, &order));
    }

    #[test]
    fn box_modes_and_versions() {
        let mut s = Selection::new();
        let v0 = s.version();
        assert!(s.apply(
            SelectOp::Box {
                hits: &[1, 2],
                mode: SelectMode::Replace
            },
            &NoOrder
        ));
        assert!(s.version() > v0);
        assert!(s.apply(
            SelectOp::Box {
                hits: &[2, 3],
                mode: SelectMode::Toggle
            },
            &NoOrder
        ));
        assert_eq!(ids(&s), [1, 3]);
        assert!(s.apply(
            SelectOp::Box {
                hits: &[4, 4, 4],
                mode: SelectMode::Toggle
            },
            &NoOrder
        ));
        assert_eq!(ids(&s), [1, 3, 4], "odd count of a hit toggles it on once");
        assert!(s.apply(
            SelectOp::Box {
                hits: &[5],
                mode: SelectMode::Add
            },
            &NoOrder
        ));
        assert_eq!(ids(&s), [1, 3, 4, 5]);
        let v = s.version();
        assert!(!s.apply(
            SelectOp::Box {
                hits: &[5],
                mode: SelectMode::Add
            },
            &NoOrder
        ));
        assert_eq!(s.version(), v);
    }

    #[test]
    fn steps_move_the_focus_and_extend_from_the_anchor() {
        let order = IndexOrder { len: 10 };
        let mut s: Selection<usize> = Selection::new();
        assert!(s.apply(
            SelectOp::Step {
                delta: 1,
                extend: false
            },
            &order
        ));
        assert_eq!(
            (s.focus(), s.len()),
            (Some(0), 1),
            "no focus: start at the first"
        );
        s.apply(
            SelectOp::Step {
                delta: 3,
                extend: true,
            },
            &order,
        );
        assert_eq!(s.iter().collect::<Vec<_>>(), [0, 1, 2, 3]);
        s.apply(
            SelectOp::Step {
                delta: -20,
                extend: false,
            },
            &order,
        );
        assert_eq!(s.iter().collect::<Vec<_>>(), [0]);
        s.apply(
            SelectOp::Step {
                delta: 99,
                extend: false,
            },
            &order,
        );
        assert_eq!(s.focus(), Some(9), "clamped to the end");
    }

    #[test]
    fn modifier_policy() {
        let p = SelectModifiers::default();
        let m = |shift, control| Modifiers {
            shift,
            control,
            ..Modifiers::NONE
        };
        assert_eq!(p.click_mode(&m(false, false)), SelectMode::Replace);
        assert_eq!(p.click_mode(&m(true, false)), SelectMode::Range);
        assert_eq!(p.click_mode(&m(false, true)), SelectMode::Toggle);
        assert_eq!(p.click_mode(&m(true, true)), SelectMode::RangeAdd);
        assert_eq!(p.box_mode(&m(true, false)), SelectMode::Add);
        assert_eq!(p.box_mode(&m(true, true)), SelectMode::Toggle);
        let off = SelectModifiers {
            toggle: None,
            range: None,
            add: None,
        };
        assert_eq!(off.click_mode(&m(true, true)), SelectMode::Replace);
    }

    #[test]
    fn box_gesture_reapplies_to_the_press_time_selection() {
        let points: Vec<(u32, f64)> = (0..10).map(|i| (i, i as f64)).collect();
        let query = |r: WorldRect, out: &mut dyn FnMut(u32)| {
            for &(k, x) in &points {
                if x >= r.origin.x && x <= r.max().x {
                    out(k)
                }
            }
        };
        let rect = |a: f64, b: f64| {
            WorldRect::from_corners(WorldPoint::new(a, 0.0), WorldPoint::new(b, 1.0))
        };
        let mut s = Selection::new();
        click(&mut s, 9, SelectMode::Replace);
        let mut b = BoxSelect::new();
        b.begin(&s);
        assert!(b.update(&mut s, rect(0.0, 2.0), &query, SelectMode::Add));
        assert_eq!(ids(&s), [9, 0, 1, 2]);
        assert!(b.update(&mut s, rect(0.0, 1.0), &query, SelectMode::Add));
        assert_eq!(ids(&s), [9, 0, 1], "shrinking the box deselects");
        assert!(!b.update(&mut s, rect(0.0, 1.0), &query, SelectMode::Add));
        assert!(b.update(&mut s, rect(0.0, 1.0), &query, SelectMode::Replace));
        assert_eq!(ids(&s), [0, 1]);
        assert!(b.cancel(&mut s));
        assert_eq!(ids(&s), [9]);
        assert!(!b.is_active());
    }

    #[test]
    fn clones_compare_by_content() {
        let mut a = Selection::new();
        click(&mut a, 1, SelectMode::Replace);
        let mut b = a.clone();
        assert_eq!(a, b);
        click(&mut b, 2, SelectMode::Add);
        assert_ne!(a, b);
        b.clone_from(&a);
        assert_eq!(a, b);
    }
}
