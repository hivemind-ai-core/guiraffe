# Selection (#246)

Status legend: **EXISTS** = on main; **IN PROGRESS** = on a named branch; **PLANNED** = not started.

| Item | Status |
|---|---|
| `Selection`, `SelectOp`, `SelectMode`, `Ordering`, `SelectModifiers`, `BoxSelect`, `RectQuery` | EXISTS (`guiraffe_geometry::select`) |
| `geometry::{Modifiers, Modifier}` (with `Modifier::Command`) | EXISTS |
| per-widget click policies (DataGrid, sortable board, DopeSheet, TracksView) | migrated (see §6) |

Status: **landed**. Part of [building blocks](../building-blocks.md).

As built, the API differs from the sketch below in these ways:

- `Ordering` has a third method, `all(&self, out)`, which `All` and `Invert` need. `ListOrder`,
  `IndexOrder` and `NoOrder` cover lists, dense rows and unordered sets.
- `SelectOp` carries a lifetime (`SelectOp<'a, K>`) for the borrowed `Box`/`Set` slices.
- `SelectModifiers` fields are `Option<Modifier>` (`None`: off). The default toggle is
  `Modifier::Command` (Control or Platform), which is Cmd on macOS and Ctrl elsewhere without
  per-OS settings.
- `BoxSelect<K>` is the box gesture: `begin(&sel)`, then `update(&mut sel, rect, &query, mode)`
  per move. It keeps the press-time selection and the hit buffer, so moves allocate nothing.
  `RectQuery<K>` is what it asks; any `Fn(WorldRect, &mut dyn FnMut(K))` implements it, and so
  will the spatial index (#239).
- `Selection::clone_from` copies into the existing buffers (std's `HashSet::clone_from`
  reallocates whenever bucket counts differ).

## 1. Problem

Click, Ctrl-toggle, Shift-range and box selection are implemented per widget:

- DataGrid: `Selection { mode, cursor, anchor, rows: RowSet }`
  (`crates/datagrid/src/model/selection.rs:178`).
- Sortable lists: `Selection { scope, list, revision, indices }` (`crates/dnd/src/sortable.rs:114`).
- DopeSheet: `SelectMode::{Replace, Toggle, Extend}` from `DopeModifiers`
  (`crates/timeline/src/dope_sheet_input.rs:68`, `:81`).
- TracksView: `TracksChange::SelectionChanged` (`crates/timeline/src/tracks_view.rs:119`).
- Passage: `piano_selection.rs` (box via `in_rectangle`, `:56`) and `note_dope/select.rs`
  (`SelKey` lists).

## 2. What it is

A pure model over the caller's item ids, in `guiraffe-geometry::select`, plus a modifier policy.

```rust
// guiraffe_geometry::select

/// The selected set, the anchor (for Shift-range) and the focus (keyboard cursor).
/// `K` is the caller's stable id: a NoteId, a (lane, key) pair, a row id. Never an index.
#[derive(Clone, Debug, PartialEq)]
pub struct Selection<K: Copy + Eq + Hash> { .. }

impl<K: Copy + Eq + Hash> Selection<K> {
    pub fn new() -> Self;
    pub fn contains(&self, k: K) -> bool;            // O(1)
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn iter(&self) -> impl Iterator<Item = K> + '_;   // insertion order
    pub fn anchor(&self) -> Option<K>;
    pub fn focus(&self) -> Option<K>;
    pub fn version(&self) -> u64;

    /// Apply one user operation. Returns whether anything changed.
    pub fn apply(&mut self, op: SelectOp<K>, order: &impl Ordering<K>) -> bool;
    /// Drop ids that no longer exist (after an edit deleted items).
    pub fn retain(&mut self, f: impl FnMut(K) -> bool) -> bool;
}

pub enum SelectOp<K> {
    /// Click: select only `k` (Replace), toggle it (Toggle), extend from the anchor (Range),
    /// or add the anchor..k range to the existing set (RangeAdd).
    Click { key: K, mode: SelectMode },
    /// Box select: `hits` come from a spatial query (spatial-index.md). `mode` Replace,
    /// Toggle (XOR) or Add.
    Box { hits: &'_ [K], mode: SelectMode },   // borrowed; no allocation
    All, None, Invert,
    /// Keyboard: move focus by the ordering; with `extend`, Shift-arrows.
    Step { delta: isize, extend: bool },
    Set(&'_ [K]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SelectMode { #[default] Replace, Toggle, Range, RangeAdd, Add }

/// What "from the anchor to here" means: list order for rows, time order for notes and keys.
pub trait Ordering<K> {
    /// Ids between `a` and `b` inclusive, in order, into `out`.
    fn between(&self, a: K, b: K, out: &mut dyn FnMut(K));
    fn step(&self, from: K, delta: isize) -> Option<K>;
}

/// Which modifiers pick which mode. One policy per app (set once), overridable per widget.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectModifiers {
    pub toggle: Modifier,     // default: Cmd on macOS, Ctrl elsewhere
    pub range: Modifier,      // default: Shift
    pub add: Modifier,        // box-add; default: Shift
}
impl SelectModifiers {
    pub fn click_mode(&self, m: &Modifiers) -> SelectMode;
    pub fn box_mode(&self, m: &Modifiers) -> SelectMode;
}
```

`Modifiers` (the held keys) and `Modifier` (one key choice, `held(&Modifiers) -> bool`) are the
one GPUI-free modifiers type in `guiraffe_geometry`, with `From<gpui::Modifiers>` at the element
edge (in components). Gestures report it (`Drag::modifiers`). `Modifier` is the same type the snap block uses
for its bypass ([snap](snap.md)), and it replaces `GestureModifier`
(`crates/timeline/src/dope_sheet_input.rs:8`) and `SnapBypass` (`curve_view.rs:133`).

The DataGrid's `RowSet` (range-compressed indices) stays as a *storage* optimisation inside
the grid for million-row "select all"; the grid's selection logic uses `Selection` semantics
through an `Ordering` over row ids.

### Store, undo and the bus

- Selection is **view state by default**: it lives in the widget or in an app's UI store
  field marked `#[no_undo]`.
- An app that wants selection in undo (DAWs usually do: undo restores the selection the edit
  had) stores `Selection<K>` in the document store and dispatches `SelectOp` as a store event.
  An edit and the selection change it causes go in **one undo group**
  (`Store::begin_undo_group` / `end_undo_group`, `crates/state/src/store.rs:337`), so undo
  restores both together.
- On the bus: every widget that hosts a selection takes the shared `Select(Selection)`
  action (control-protocol §5) with payload `SelectAction { ids: Vec<Value>, mode }`, and
  reports `selected` in its `ControlSnapshot`. Pointer input becomes the same action with
  `Source::Pointer`.
- Widgets emit `SelectionChanged { source: Source }` (the set itself is read from the state),
  so a host can ignore its own `Source::Host` echoes.

## 3. Composition

Piano roll: `IntervalIndex::overlapping` gives the box hits; `SelectModifiers::box_mode`
reads the live modifiers from the gesture's `Drag::modifiers`; `apply(SelectOp::Box{..})`;
changed notes are re-sketched in the cached canvas with a selected style (only those notes).

```rust
GestureStep::Update(drag) if self.boxing => {
    self.hits.clear();
    self.index.overlapping(pitches, span).for_each(|k| self.hits.push(k));   // reused Vec
    let mode = self.mods.box_mode(&drag.modifiers);
    self.sel = self.sel_at_press.clone();
    if self.sel.apply(SelectOp::Box { hits: &self.hits, mode }, &self.order) { self.resketch_selected(cx) }
}
```

## 4. Cost model

- `contains` O(1) (`HashSet` + insertion-order `Vec`, both reused).
- `Click` O(1); `Range` O(range); `Box` O(hits).
- No allocation per pointer move once capacity is reached (gate: box-selecting over 10k notes
  for 120 frames allocates nothing after the first frame).
- `version()` lets painters re-sketch only on change; widgets diff old and new selection to
  restyle only the changed items.

## 5. What it replaces

| Today | Becomes |
|---|---|
| DataGrid selection logic (`datagrid/src/model/selection.rs:178`) | `Selection` semantics, `RowSet` storage |
| `dnd::sortable::Selection` (`dnd/src/sortable.rs:114`) | `Selection<ItemId>` (scope stays in the drag payload) |
| DopeSheet `SelectMode`, `DopeModifiers` (`dope_sheet_input.rs:55-90`) | `SelectMode`, `SelectModifiers` |
| TracksView's selection | `Selection<ClipId>` |
| Passage `piano_selection.rs` box/click logic | `Selection<NoteId>` + `IntervalIndex` |
| Passage `note_dope/select.rs` selection set (`SelKey` vectors) | `Selection<SelKey>` (the edit ops `retime`, `scale`, `paste` stay in Passage) |

## 6. Migration

Done (#246) as follows. Each widget's click policy (which modifiers do what, and what Toggle,
Range and RangeAdd mean) is now the block's; the storage stays where a widget needs an index the
block doesn't have:

- DopeSheet: `SelectModifiers` and `SelectMode`; the derived per-channel set stays a sorted
  `BTreeSet<(channel, time)>` (paint asks per-channel ranges of it) and the document keeps its
  `BTreeSet<KeyRef>`. A range is a time range across rows, done by the model's box query.
- TracksView: a click resolves through a `Selection<ClipRef>` with a clip-range `Ordering`; the
  store keeps primary + additional (painting asks per-track ranges).
- DataGrid: `Selection::click(pos, SelectMode)`; `RowSet` storage.
- Sortable board: `Selection<CardId>` with a board-order `Ordering`; the drag payload is
  `SortDrag`.

The original plan was: land the model; migrate DopeSheet first (closest to the model), then
TracksView, sortable, DataGrid. `DopeModifiers::{toggle_select, extend_select}` move into `SelectModifiers`; its
drag modifiers (`duplicate_drag`, `value_drag`, `bend_drag`) stay in DopeSheet as
`Modifier`s. Passage switches when DopeSheet and the piano roll are on the blocks.
