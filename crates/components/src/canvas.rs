//! Canvas: a custom-drawn area with local coordinates, hover per hit item, drag gestures,
//! a cursor per item or gesture, and accessible virtual items on the action bus.
//!
//! A Control: [`CanvasState`] (an entity emitting [`CanvasEvent`]) holds the pointer state
//! and the virtual items; [`Canvas::new`] renders it with the host's paint closure, hit
//! test and cursor. Every position the host sees is local to the canvas.
//!
//! - **Hover**: [`CanvasEvent::Hover`] when the item under the pointer changes. A move
//!   within the same item emits nothing and re-renders nothing (opt into
//!   [`CanvasEvent::HoverMove`] with [`CanvasState::set_hover_moves`]).
//! - **Gestures** ([`crate::gesture`], the shared [`Gestures`] block): a press released within the threshold is a
//!   [`CanvasEvent::Click`]; past it, [`CanvasEvent::DragBegin`], `DragUpdate` (pointer
//!   or modifier changes, with the modifiers held at the start and now), then `DragEnd`,
//!   or `DragCancel` on Escape or [`CanvasState::cancel`]. The canvas has pointer capture
//!   while a button is down. A host wraps one drag in one undo step: open a group on
//!   begin (`Store::begin_undo_group`), write on update, close it on end, and close and
//!   undo it on cancel.
//! - **Cursor**: [`Canvas::cursor`] picks it from the hovered item, or the drag's
//!   subject while dragging (it then holds over the whole window).
//! - **Virtual items** ([`VirtualItem`], [`CanvasState::set_items`]): a stable key,
//!   local bounds, role, label, value and state. Items are diffed by key. Once the canvas
//!   has a path ([`CanvasState::register`]), each item registers on the [`ActionBus`] at
//!   `<path>/<key>` (kind `canvas-item`) with its snapshot and the host's actions
//!   ([`CanvasState::on_item_action`]); removed items unregister. The canvas itself
//!   registers at `<path>` (kind `canvas`): `focus` (a key), `next` and `previous`, and a
//!   snapshot whose value is the item count; [`CanvasState::snapshot_page`] pages item
//!   snapshots. Each item is an accessibility node with its role and label.
//! - **Keyboard** (#250): the canvas is a tab stop. With an item focused, the host hears each
//!   key first ([`CanvasState::on_item_key`], repeats included) and answers
//!   [`ItemKeyOutcome::Handled`] (an edit: a nudge, Delete) or `Unhandled`. Unhandled keys
//!   navigate by the [`ItemNavigation`] mode: `Arrows` (the default: arrows move focus in
//!   host order, Tab leaves), `Tab` (Tab and Shift-Tab move between items and leave at the
//!   ends; arrows are the host's), or `Along(orientation)` (arrows along the axis move focus,
//!   arrows across it are the host's). Home/End jump in every mode, Enter/Space activate.
//!   [`CanvasState::set_arrow_target`] replaces host order for arrows with the host's own
//!   choice (a spatial index). Leaving and re-entering the canvas keeps the focused item.
//!
//! Keyboard-first: a press focuses the canvas, so Escape and the arrows reach it.

use guiraffe_core::PaintContext;
use std::{cell::RefCell, collections::HashMap, rc::Rc};

use guiraffe_core::{
    FocusIndicator, GuiraffeTheme, ModifiersExt, StateKind, Variant,
    protocol::{
        Action, ActionBus, ActionError, Capabilities, ControlId, ControlSnapshot, Drive, Observe,
        Outcome, Source, names,
    },
    widget_value::Value,
};
use guiraffe_gpui::{
    AnyElement, App, AppContext, BorderStyle, Bounds, ContentMask, Context, CursorStyle,
    DispatchPhase, Element, ElementId, Entity, EntityId, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, InteractiveElement, IntoElement,
    KeyDownEvent, LayoutId, ModifiersChangedEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    Pixels, Point, Refineable, Role, SharedString, Style, StyleRefinement, Styled, TestSupportExt,
    WeakEntity, Window, div, outline, prelude::*,
};

use crate::Orientation;
use crate::gesture::{Click, Drag, GestureHit, GestureStep, Gestures, Hover, HoverChange, Press};
use guiraffe_geometry::{WorldPoint, spatial::RectIndex};

/// A virtual item's stable key, chosen by the host. At most [`MAX_BUS_ID`](guiraffe_core::protocol::MAX_BUS_ID) (2^53 - 1): the
/// action bus carries it as an `f64` and rejects larger keys.
pub type ItemKey = u64;

/// One accessible, addressable item drawn by the host (a note, a drum cell).
#[derive(Debug, Clone, PartialEq)]
pub struct VirtualItem {
    pub key: ItemKey,
    /// Local to the canvas.
    pub bounds: Bounds<Pixels>,
    pub role: Role,
    pub label: SharedString,
    pub value: Option<SharedString>,
    pub selected: Option<bool>,
    pub checked: Option<bool>,
    pub disabled: bool,
    /// The shared actions the host answers for it ([`CanvasState::on_item_action`]).
    /// `focus` is always offered.
    pub capabilities: Capabilities,
}

impl VirtualItem {
    pub fn new(
        key: ItemKey,
        bounds: Bounds<Pixels>,
        role: Role,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            key,
            bounds,
            role,
            label: label.into(),
            value: None,
            selected: None,
            checked: None,
            disabled: false,
            capabilities: Capabilities::empty(),
        }
    }
    pub fn value(mut self, value: impl Into<SharedString>) -> Self {
        self.value = Some(value.into());
        self
    }
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn capabilities(mut self, capabilities: Capabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    fn snapshot(&self, focused: bool) -> ControlSnapshot {
        ControlSnapshot {
            value: self.value.as_ref().map(|v| Value::Str(v.clone())),
            checked: self.checked,
            selected: self.selected.map(|s| {
                if s {
                    Rc::from([0].as_slice())
                } else {
                    Rc::from([].as_slice())
                }
            }),
            disabled: Some(self.disabled),
            focused: Some(focused),
            label: Some(Rc::from(self.label.as_ref())),
            ..Default::default()
        }
    }
}

/// What the canvas reports. Positions are local.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum CanvasEvent<H> {
    /// The item under the pointer changed (also to or from none).
    Hover(HoverChange<H>),
    /// The pointer moved within the hovered item (opt-in).
    HoverMove {
        item: Option<H>,
        position: Point<Pixels>,
    },
    /// A button went down (on the press frame, before any click or drag it starts). Every
    /// press ends in exactly one `Click`, `DragBegin`…`DragEnd`/`DragCancel`, or
    /// `PressCancel`.
    Press(Press<H>),
    /// Escape or a lost capture ended a press before it became a click or a drag.
    PressCancel(Press<H>),
    Click(Click<H>),
    DragBegin(Drag<H>),
    DragUpdate(Drag<H>),
    DragEnd(Drag<H>),
    DragCancel(Drag<H>),
    /// Keyboard focus moved to another virtual item.
    FocusItem {
        key: Option<ItemKey>,
        source: Source,
    },
}

/// How keys move focus between a canvas's virtual items (#250).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ItemNavigation {
    /// Arrows move focus in host order; Tab leaves the canvas.
    #[default]
    Arrows,
    /// Tab and Shift-Tab move between items and leave at the ends; arrows are the host's.
    Tab,
    /// Arrows along the axis move focus; arrows across it are the host's. Tab leaves.
    Along(Orientation),
}

/// An arrow key's direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// A key pressed while an item has focus.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ItemKeyEvent<'a> {
    /// GPUI's key name (`"left"`, `"delete"`, `"a"`).
    pub key: &'a str,
    pub modifiers: crate::gesture::Modifiers,
    /// An OS key repeat (the key is held).
    pub is_repeat: bool,
}

/// Whether the host consumed an item key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKeyOutcome {
    Handled,
    Unhandled,
}

type ItemKeyFn = Rc<dyn Fn(ItemKey, &ItemKeyEvent, &mut Window, &mut App) -> ItemKeyOutcome>;
type ArrowTargetFn = Rc<dyn Fn(Option<ItemKey>, Direction, &App) -> Option<ItemKey>>;

/// The item an arrow moves to in `index` from `from` (see
/// [`CanvasState::set_arrow_target_index`]).
pub fn arrow_target(
    index: &RectIndex<ItemKey>,
    from: Option<ItemKey>,
    dir: Direction,
) -> Option<ItemKey> {
    let Some(rect) = from.and_then(|k| index.get(k)) else {
        // Nothing focused: the first item in reading order (top row, then leftmost).
        return index
            .iter()
            .min_by(|a, b| {
                (a.1.origin.y, a.1.origin.x)
                    .partial_cmp(&(b.1.origin.y, b.1.origin.x))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(k, _)| k);
    };
    let centre = WorldPoint::new(
        rect.origin.x + rect.size.0 / 2.0,
        rect.origin.y + rect.size.1 / 2.0,
    );
    let v = match dir {
        Direction::Up => (0.0, -1.0),
        Direction::Down => (0.0, 1.0),
        Direction::Left => (-1.0, 0.0),
        Direction::Right => (1.0, 0.0),
    };
    index.nearest_toward(centre, v, from)
}

/// What an unhandled key does under a navigation mode. `K` is an item key (or an index).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavStep<K = ItemKey> {
    /// Focus this item (`None`: no items).
    Focus(Option<K>),
    /// Ask the arrow target (when set) for the item in this direction; else `Focus`.
    Arrow(Direction, Option<K>),
    /// Let the key go: Tab past an end leaves the canvas.
    Leave,
    /// Not a navigation key in this mode.
    Ignore,
}

impl<K> NavStep<K> {
    fn map<J>(self, f: impl Fn(K) -> J) -> NavStep<J> {
        match self {
            Self::Focus(k) => NavStep::Focus(k.map(&f)),
            Self::Arrow(d, k) => NavStep::Arrow(d, k.map(&f)),
            Self::Leave => NavStep::Leave,
            Self::Ignore => NavStep::Ignore,
        }
    }
}

/// The navigation step for `key` over `order` from `focused` (see [`nav_index`]).
pub fn nav_step(
    mode: ItemNavigation,
    key: &str,
    shift: bool,
    order: &[ItemKey],
    focused: Option<ItemKey>,
) -> NavStep {
    let at = focused.and_then(|k| order.iter().position(|o| *o == k));
    nav_index(mode, key, shift, order.len(), at).map(|i| order[i])
}

/// The navigation step for `key` (Shift held: `shift`) over `len` items in order, from the
/// item at index `at`. Pure and allocation-free, for any item list (a canvas's virtual
/// items, a row of bars).
pub fn nav_index(
    mode: ItemNavigation,
    key: &str,
    shift: bool,
    len: usize,
    at: Option<usize>,
) -> NavStep<usize> {
    let last = len.checked_sub(1);
    let direction = match key {
        "up" => Some(Direction::Up),
        "down" => Some(Direction::Down),
        "left" => Some(Direction::Left),
        "right" => Some(Direction::Right),
        _ => None,
    };
    match (key, direction) {
        ("home", _) => NavStep::Focus(last.map(|_| 0)),
        ("end", _) => NavStep::Focus(last),
        ("tab", _) => {
            if mode != ItemNavigation::Tab {
                return NavStep::Leave;
            }
            let next = match (at, shift) {
                (None, false) => last.map(|_| 0),
                (None, true) => last,
                (Some(i), false) => (i + 1 < len).then_some(i + 1),
                (Some(i), true) => i.checked_sub(1),
            };
            match next {
                Some(i) => NavStep::Focus(Some(i)),
                None => NavStep::Leave,
            }
        }
        (_, Some(d)) => {
            let forward = matches!(d, Direction::Down | Direction::Right);
            let along = match mode {
                ItemNavigation::Arrows => true,
                ItemNavigation::Tab => false,
                ItemNavigation::Along(Orientation::Horizontal) => {
                    matches!(d, Direction::Left | Direction::Right)
                }
                ItemNavigation::Along(Orientation::Vertical) => {
                    matches!(d, Direction::Up | Direction::Down)
                }
            };
            if !along {
                return NavStep::Ignore;
            }
            let next = match (at, forward) {
                (None, true) => last.map(|_| 0),
                (None, false) => last,
                (Some(i), true) => Some((i + 1).min(last.unwrap_or(0))),
                (Some(i), false) => Some(i.saturating_sub(1)),
            };
            NavStep::Arrow(d, next)
        }
        _ => NavStep::Ignore,
    }
}

/// Answers a bus action on a virtual item.
pub type ItemHandler =
    Rc<dyn Fn(ItemKey, &Action, Source, &mut Window, &mut App) -> Result<Outcome, ActionError>>;

struct Entry<H: 'static> {
    item: VirtualItem,
    /// The bus endpoint, once registered.
    endpoint: Option<(Entity<CanvasItem<H>>, ControlId)>,
}

/// Pointer and item state, shared with the element without an entity write, so a pointer
/// move that changes nothing invalidates nothing.
struct Core<H: 'static> {
    hover: Hover<H>,
    /// The cursor closure the last render passed, for cursor rechecks from a gesture step.
    cursor_fn: Option<CursorFn<H>>,
    hover_moves: bool,
    bounds: Bounds<Pixels>,
    /// The cursor the last paint set, and the view that painted it.
    cursor: CursorStyle,
    view: Option<EntityId>,
    order: Vec<ItemKey>,
    items: HashMap<ItemKey, Entry<H>>,
    /// Items without a bus endpoint yet.
    pending: bool,
    focused: Option<ItemKey>,
    path: Option<SharedString>,
    id: Option<(ControlId, guiraffe_gpui::WindowId)>,
    handler: Option<ItemHandler>,
    navigation: ItemNavigation,
    item_key: Option<ItemKeyFn>,
    arrow_target: Option<ArrowTargetFn>,
    indicator: FocusIndicator,
    jump_keys: bool,
}

/// The canvas's state entity. See the [module docs](self).
pub struct CanvasState<H: 'static> {
    core: Rc<RefCell<Core<H>>>,
    gestures: Gestures<H>,
    focus: FocusHandle,
}

impl<H: 'static> EventEmitter<CanvasEvent<H>> for CanvasState<H> {}

impl<H: 'static> Focusable for CanvasState<H> {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The next key in host order from `current` (`None`: the first or last).
pub fn step_focus(order: &[ItemKey], current: Option<ItemKey>, forward: bool) -> Option<ItemKey> {
    let at = current.and_then(|k| order.iter().position(|o| *o == k));
    match (at, forward) {
        (None, true) => order.first().copied(),
        (None, false) => order.last().copied(),
        (Some(i), true) => order.get(i + 1).or(order.get(i)).copied(),
        (Some(i), false) => order.get(i.saturating_sub(1)).copied(),
    }
}

impl<H: Clone + PartialEq + 'static> CanvasState<H> {
    pub fn new(cx: &mut App) -> Entity<Self> {
        cx.new(|cx: &mut Context<Self>| {
            let core = Rc::new(RefCell::new(Core {
                hover: Hover::default(),
                cursor_fn: None,
                hover_moves: false,
                bounds: Bounds::default(),
                cursor: CursorStyle::Arrow,
                view: None,
                order: Vec::new(),
                items: HashMap::new(),
                pending: false,
                focused: None,
                path: None,
                id: None,
                handler: None,
                navigation: ItemNavigation::Arrows,
                item_key: None,
                arrow_target: None,
                indicator: FocusIndicator::Inherit,
                jump_keys: true,
            }));
            let focus = cx.focus_handle().tab_stop(true);
            let (state, weak_core) = (cx.weak_entity(), Rc::downgrade(&core));
            // Keyboard-first: the press focuses the canvas (Escape, arrows).
            let gestures =
                Gestures::themed()
                    .focus_on_press(focus.clone())
                    .on_step(move |step, _, cx| {
                        let Some(core) = weak_core.upgrade() else {
                            return;
                        };
                        let Some(state) = state.upgrade() else { return };
                        let gestures = state.read(cx).gestures.clone();
                        emit(&state, step_event(step), None, cx);
                        recheck_cursor(&core, &gestures, cx);
                    });
            Self {
                core,
                gestures,
                focus,
            }
        })
    }

    /// The drag threshold in pixels (default: the theme's drag slop); takes effect at the next
    /// press.
    pub fn set_threshold(&mut self, threshold: f32) {
        self.gestures.set_threshold(Some(threshold));
    }

    /// Emit [`CanvasEvent::HoverMove`] for moves within an item.
    pub fn set_hover_moves(&mut self, enabled: bool) {
        self.core.borrow_mut().hover_moves = enabled;
    }

    /// How keys move focus between virtual items ([`ItemNavigation::Arrows`] by default).
    pub fn set_item_navigation(&mut self, navigation: ItemNavigation) {
        self.core.borrow_mut().navigation = navigation;
    }

    pub fn item_navigation(&self) -> ItemNavigation {
        self.core.borrow().navigation
    }

    /// When the canvas draws the focused item's ring: [`FocusIndicator::Focused`] (also
    /// `Inherit`, the default) whenever the canvas has focus, `Keyboard` only after
    /// keyboard input (focus-visible), `Never` when the host draws its own (a round
    /// handle's ring).
    pub fn set_focus_indicator(&mut self, indicator: FocusIndicator) {
        self.core.borrow_mut().indicator = indicator;
    }

    /// Whether Home and End jump to the first and last item (the default). Off, the canvas
    /// leaves them to the host (a plot maps them to a value's minimum and maximum): the item
    /// key handler still hears them first, and unhandled they propagate.
    pub fn set_jump_keys(&mut self, enabled: bool) {
        self.core.borrow_mut().jump_keys = enabled;
    }

    /// Whether the canvas draws the focused item's ring now (see
    /// [`Self::set_focus_indicator`]).
    pub fn focus_ring_visible(&self, window: &Window) -> bool {
        ring_visible(&self.core.borrow(), &self.focus, window)
    }

    /// Hear keys for the focused item before navigation (every press and every repeat).
    /// Answer [`ItemKeyOutcome::Handled`] to consume the key.
    pub fn on_item_key(
        &mut self,
        f: impl Fn(ItemKey, &ItemKeyEvent, &mut Window, &mut App) -> ItemKeyOutcome + 'static,
    ) {
        self.core.borrow_mut().item_key = Some(Rc::new(f));
    }

    /// Pick the item an arrow moves focus to (from the focused item, if any), instead of
    /// host order: a spatial index answers the nearest item in that direction. `None`
    /// keeps focus where it is.
    pub fn set_arrow_target(
        &mut self,
        f: impl Fn(Option<ItemKey>, Direction, &App) -> Option<ItemKey> + 'static,
    ) {
        self.core.borrow_mut().arrow_target = Some(Rc::new(f));
    }

    /// Spatial arrow navigation from a [`RectIndex`] of item rects (world units, y down):
    /// an arrow moves focus to the nearest item ahead of the focused one, favouring items in
    /// line ([`RectIndex::nearest_toward`]). With nothing focused, the first arrow focuses
    /// the item nearest the index's top-left. The host keeps the index up to date as items
    /// move; queries allocate nothing.
    pub fn set_arrow_target_index(&mut self, index: Rc<RefCell<RectIndex<ItemKey>>>) {
        self.set_arrow_target(move |from, dir, _| arrow_target(&index.borrow(), from, dir));
    }

    /// The hovered item.
    pub fn hovered(&self) -> Option<H> {
        self.core.borrow().hover.item().cloned()
    }

    /// The drag in progress.
    pub fn drag(&self) -> Option<Drag<H>> {
        self.gestures.drag()
    }

    /// The cursor the last paint set (from [`Canvas::cursor`]).
    pub fn cursor(&self) -> CursorStyle {
        self.core.borrow().cursor
    }

    /// The canvas's bounds as last painted (window space).
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.core.borrow().bounds
    }

    /// Cancel a drag in progress (emits [`CanvasEvent::DragCancel`]) or a pending press
    /// ([`CanvasEvent::PressCancel`]).
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        match self.gestures.cancel() {
            GestureStep::Cancel(drag) => cx.emit(CanvasEvent::DragCancel(drag)),
            GestureStep::PressCancel(press) => cx.emit(CanvasEvent::PressCancel(press)),
            _ => {}
        }
    }

    /// Give the canvas a bus path (window-free): it registers there, and its items at
    /// `<path>/<key>`, in the window it paints in.
    pub fn register(&mut self, path: impl Into<SharedString>) {
        let mut core = self.core.borrow_mut();
        core.path = Some(path.into());
        core.pending = true;
    }

    /// The canvas's bus handle once registered.
    pub fn control_id(&self) -> Option<ControlId> {
        self.core.borrow().id.map(|(id, _)| id)
    }

    /// The bus handle of item `key` once registered.
    pub fn item_id(&self, key: ItemKey) -> Option<ControlId> {
        let core = self.core.borrow();
        core.items.get(&key)?.endpoint.as_ref().map(|(_, id)| *id)
    }

    /// Answer bus actions on items (other than `focus`, which the canvas handles).
    pub fn on_item_action(
        &mut self,
        handler: impl Fn(
            ItemKey,
            &Action,
            Source,
            &mut Window,
            &mut App,
        ) -> Result<Outcome, ActionError>
        + 'static,
    ) {
        self.core.borrow_mut().handler = Some(Rc::new(handler));
    }

    /// Replace the virtual items (window-free host write), diffed by key: unchanged items
    /// keep their registration, removed ones unregister, new ones register at the next
    /// paint. Later duplicates of a key are dropped. Notifies only on a change.
    pub fn set_items(
        &mut self,
        items: impl IntoIterator<Item = VirtualItem>,
        cx: &mut Context<Self>,
    ) {
        let mut changed = false;
        {
            let mut core = self.core.borrow_mut();
            let mut old = std::mem::take(&mut core.items);
            let mut order = Vec::new();
            for item in items {
                if core.items.contains_key(&item.key) {
                    continue;
                }
                let key = item.key;
                order.push(key);
                let entry = match old.remove(&key) {
                    Some(mut entry) => {
                        if entry.item != item {
                            changed = true;
                            entry.item = item;
                        }
                        entry
                    }
                    None => {
                        changed = true;
                        core.pending = true;
                        Entry {
                            item,
                            endpoint: None,
                        }
                    }
                };
                core.items.insert(key, entry);
            }
            // Dropping an entry releases its endpoint, which unregisters it.
            changed |= !old.is_empty() || order != core.order;
            core.order = order;
            if core.focused.is_some_and(|k| !core.items.contains_key(&k)) {
                core.focused = None;
            }
        }
        if changed {
            cx.notify();
        }
    }

    /// The items in host order.
    pub fn items(&self) -> Vec<VirtualItem> {
        let core = self.core.borrow();
        core.order
            .iter()
            .filter_map(|k| core.items.get(k).map(|e| e.item.clone()))
            .collect()
    }

    pub fn item_count(&self) -> usize {
        self.core.borrow().order.len()
    }

    /// The item with keyboard focus.
    pub fn focused_item(&self) -> Option<ItemKey> {
        self.core.borrow().focused
    }

    /// Move keyboard focus to `key` (or none); emits [`CanvasEvent::FocusItem`] on a change.
    pub fn focus_item(
        &mut self,
        key: Option<ItemKey>,
        source: Source,
        cx: &mut Context<Self>,
    ) -> bool {
        let changed = {
            let mut core = self.core.borrow_mut();
            let key = key.filter(|k| core.items.contains_key(k));
            let changed = core.focused != key;
            core.focused = key;
            changed
        };
        if changed {
            let key = self.core.borrow().focused;
            cx.emit(CanvasEvent::FocusItem { key, source });
            cx.notify();
        }
        changed
    }

    /// Snapshots of up to `limit` items from `offset` in host order (for large canvases).
    pub fn snapshot_page(&self, offset: usize, limit: usize) -> Vec<(ItemKey, ControlSnapshot)> {
        let core = self.core.borrow();
        core.order
            .iter()
            .skip(offset)
            .take(limit)
            .filter_map(|k| {
                core.items
                    .get(k)
                    .map(|e| (*k, e.item.snapshot(core.focused == Some(*k))))
            })
            .collect()
    }

    fn item_snapshot(&self, key: ItemKey) -> Option<ControlSnapshot> {
        let core = self.core.borrow();
        core.items
            .get(&key)
            .map(|e| e.item.snapshot(core.focused == Some(key)))
    }
}

fn ring_visible<H>(core: &Core<H>, focus: &FocusHandle, window: &Window) -> bool {
    core.focused.is_some()
        && core
            .indicator
            .visible(focus.is_focused(window), window.last_input_was_keyboard())
}

/// The canvas's own bus actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CanvasAction {
    Focus(ItemKey),
    Next,
    Previous,
}

impl<H: Clone + PartialEq + 'static> Observe for CanvasState<H> {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        let core = self.core.borrow();
        ControlSnapshot {
            value: Some(Value::Num(core.order.len() as f64)),
            selected: core
                .focused
                .and_then(|k| core.order.iter().position(|o| *o == k))
                .map(|i| Rc::from([i].as_slice())),
            ..Default::default()
        }
    }
}

fn key_payload(action: &Action) -> Result<ItemKey, ActionError> {
    let v = match &action.payload {
        Value::Num(n) => *n,
        p => p
            .field(&[SharedString::new_static("key")])
            .as_f64()
            .ok_or(ActionError::Invalid("item key"))?,
    };
    guiraffe_core::protocol::bus_id(v).ok_or(ActionError::Invalid("item key"))
}

impl<H: Clone + PartialEq + 'static> Drive for CanvasState<H> {
    type Action = CanvasAction;
    type Output = ();
    fn decode(action: &Action) -> Result<CanvasAction, ActionError> {
        match action.name.as_ref() {
            names::FOCUS => Ok(CanvasAction::Focus(key_payload(action)?)),
            names::NEXT => Ok(CanvasAction::Next),
            names::PREVIOUS => Ok(CanvasAction::Previous),
            _ => Err(ActionError::Unsupported),
        }
    }
    fn apply(
        &mut self,
        action: CanvasAction,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), ActionError> {
        let source = ActionBus::current_source(cx).unwrap_or(Source::Host);
        let key = match action {
            CanvasAction::Focus(key) => {
                if !self.core.borrow().items.contains_key(&key) {
                    return Err(ActionError::Invalid("no item with that key"));
                }
                Some(key)
            }
            CanvasAction::Next | CanvasAction::Previous => {
                let core = self.core.borrow();
                step_focus(&core.order, core.focused, action == CanvasAction::Next)
            }
        };
        self.focus_item(key, source, cx);
        Ok(())
    }
}

/// A virtual item's bus endpoint.
pub struct CanvasItem<H: 'static> {
    canvas: WeakEntity<CanvasState<H>>,
    key: ItemKey,
}

impl<H: Clone + PartialEq + 'static> Observe for CanvasItem<H> {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, cx: &App) -> ControlSnapshot {
        self.canvas
            .upgrade()
            .and_then(|c| c.read(cx).item_snapshot(self.key))
            .unwrap_or_default()
    }
}

impl<H: Clone + PartialEq + 'static> Drive for CanvasItem<H> {
    type Action = Action;
    type Output = Outcome;
    fn decode(action: &Action) -> Result<Action, ActionError> {
        Ok(action.clone())
    }
    fn apply(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Outcome, ActionError> {
        let canvas = self.canvas.upgrade().ok_or(ActionError::UnknownTarget)?;
        let key = self.key;
        let source = ActionBus::current_source(cx).unwrap_or(Source::Host);
        let (exists, disabled, handler) = {
            let core = canvas.read(cx).core.borrow();
            let item = core.items.get(&key);
            (
                item.is_some(),
                item.is_some_and(|e| e.item.disabled),
                core.handler.clone(),
            )
        };
        if !exists {
            return Err(ActionError::UnknownTarget);
        }
        if action.name.as_ref() == names::FOCUS {
            canvas.update(cx, |c, cx| c.focus_item(Some(key), source, cx));
            return Ok(Outcome::EMPTY);
        }
        if disabled {
            return Err(ActionError::Disabled);
        }
        let handler = handler.ok_or(ActionError::Unsupported)?;
        // Outside any canvas update, so the handler may write the canvas.
        handler(key, &action, source, window, cx)
    }
}

/// The key context that keeps Tab and Shift-Tab from the window root's focus traversal (a
/// canvas in [`ItemNavigation::Tab`] carries it; so do timeline views that keep Tab).
pub const KEEPS_TAB: &str = "GrKeepsTab";

/// Unbind the root's Tab and Shift-Tab inside [`KEEPS_TAB`].
pub(crate) fn init(cx: &mut App) {
    let os = cx.platform_info().os;
    cx.bind_default_keys([
        guiraffe_gpui::KeyBinding::new(
            "tab",
            guiraffe_gpui::Unbind("root::Tab".into()),
            Some(KEEPS_TAB),
            os,
        ),
        guiraffe_gpui::KeyBinding::new(
            "shift-tab",
            guiraffe_gpui::Unbind("root::TabPrev".into()),
            Some(KEEPS_TAB),
            os,
        ),
    ]);
}

/// Element id of item `key`'s accessibility node.
pub fn canvas_item_id(key: ItemKey) -> ElementId {
    ElementId::NamedInteger("canvas-item".into(), key)
}

type HitTest<H> = Rc<dyn Fn(Point<Pixels>) -> Option<H>>;
type Painter = Rc<dyn Fn(&mut PaintContext<'_>)>;
type CursorFn<H> = Rc<dyn Fn(Option<&H>, bool) -> CursorStyle>;

/// Renders a [`CanvasState`]. Size it with the `Styled` methods.
pub struct Canvas<H: 'static> {
    id: ElementId,
    state: Entity<CanvasState<H>>,
    core: Rc<RefCell<Core<H>>>,
    gestures: Gestures<H>,
    focus: FocusHandle,
    hit: Option<HitTest<H>>,
    paint: Option<Painter>,
    cursor: Option<CursorFn<H>>,
    style: StyleRefinement,
}

impl<H: Clone + PartialEq + 'static> Canvas<H> {
    pub fn new(id: impl Into<ElementId>, state: &Entity<CanvasState<H>>, cx: &App) -> Self {
        let s = state.read(cx);
        Self {
            id: id.into(),
            state: state.clone(),
            core: s.core.clone(),
            gestures: s.gestures.clone(),
            focus: s.focus.clone(),
            hit: None,
            paint: None,
            cursor: None,
            style: StyleRefinement::default(),
        }
    }

    /// The item at a local position.
    pub fn hit_test(mut self, f: impl Fn(Point<Pixels>) -> Option<H> + 'static) -> Self {
        self.hit = Some(Rc::new(f));
        self
    }

    /// Paint the canvas into [`PaintContext::bounds`] (the canvas's local origin is their
    /// origin), clipped to them.
    pub fn paint(mut self, f: impl Fn(&mut PaintContext<'_>) + 'static) -> Self {
        self.paint = Some(Rc::new(f));
        self
    }

    /// The cursor for the hovered item (or, while dragging, the drag's subject; the flag
    /// says which).
    pub fn cursor(mut self, f: impl Fn(Option<&H>, bool) -> CursorStyle + 'static) -> Self {
        self.cursor = Some(Rc::new(f));
        self
    }
}

impl<H: 'static> Styled for Canvas<H> {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// Emit up to two events from one input, in one entity update (none: no update).
fn emit<H: Clone + PartialEq + 'static>(
    state: &Entity<CanvasState<H>>,
    first: Option<CanvasEvent<H>>,
    second: Option<CanvasEvent<H>>,
    cx: &mut App,
) {
    if first.is_none() && second.is_none() {
        return;
    }
    state.update(cx, |_, cx| {
        for e in [first, second].into_iter().flatten() {
            cx.emit(e);
        }
    });
}

fn step_event<H>(step: GestureStep<H>) -> Option<CanvasEvent<H>> {
    match step {
        GestureStep::None => None,
        GestureStep::Press(p) => Some(CanvasEvent::Press(p)),
        GestureStep::PressCancel(p) => Some(CanvasEvent::PressCancel(p)),
        GestureStep::Begin(d) => Some(CanvasEvent::DragBegin(d)),
        GestureStep::Update(d) => Some(CanvasEvent::DragUpdate(d)),
        GestureStep::End(d) => Some(CanvasEvent::DragEnd(d)),
        GestureStep::Cancel(d) => Some(CanvasEvent::DragCancel(d)),
        GestureStep::Click(c) => Some(CanvasEvent::Click(c)),
    }
}

/// The cursor the core's state asks for.
fn resolve<H: Clone + PartialEq + 'static>(
    core: &Core<H>,
    gestures: &Gestures<H>,
    cursor: Option<&CursorFn<H>>,
) -> CursorStyle {
    let Some(f) = cursor else {
        return CursorStyle::Arrow;
    };
    if gestures.is_active() {
        f(gestures.subject().as_ref(), gestures.is_dragging())
    } else {
        f(core.hover.item(), false)
    }
}

/// Repaint the view that drew the canvas when its cursor must change.
fn recheck_cursor<H: Clone + PartialEq + 'static>(
    core: &RefCell<Core<H>>,
    gestures: &Gestures<H>,
    cx: &mut App,
) {
    let (want, have, view) = {
        let core = core.borrow();
        (
            resolve(&core, gestures, core.cursor_fn.as_ref()),
            core.cursor,
            core.view,
        )
    };
    if want != have
        && let Some(view) = view
    {
        cx.notify(view);
    }
}

fn activate_focused<H: Clone + PartialEq + 'static>(
    state: &Entity<CanvasState<H>>,
    window: &mut Window,
    cx: &mut App,
) {
    let id = {
        let s = state.read(cx);
        let core = s.core.borrow();
        core.focused
            .and_then(|k| core.items.get(&k))
            .and_then(|e| e.endpoint.as_ref().map(|(_, id)| *id))
    };
    if let Some(id) = id {
        let action = Action {
            name: SharedString::new_static(names::ACTIVATE),
            payload: Value::Null,
        };
        ActionBus::dispatch(id, &action, Source::Keyboard, window, cx).ok();
    }
}

impl<H: Clone + PartialEq + 'static> IntoElement for Canvas<H> {
    type Element = AnyElement;

    fn into_element(self) -> AnyElement {
        let state = self.state.clone();
        let core = self.core.clone();
        let keys = {
            let state = state.clone();
            let core = core.clone();
            let gestures = self.gestures.clone();
            move |e: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                let key = e.keystroke.key.as_str();
                if key == "escape" {
                    // A drag or a pending press ends in its cancel event.
                    if gestures.escape(window, cx) {
                        cx.stop_propagation();
                    }
                    return;
                }
                // The host hears the focused item's keys first.
                let (focused, handler) = {
                    let c = core.borrow();
                    (c.focused, c.item_key.clone())
                };
                if let (Some(item), Some(handler)) = (focused, handler) {
                    let event = ItemKeyEvent {
                        key,
                        modifiers: e.keystroke.modifiers.to_modifiers(),
                        is_repeat: e.is_held,
                    };
                    if handler(item, &event, window, cx) == ItemKeyOutcome::Handled {
                        cx.stop_propagation();
                        return;
                    }
                }
                let (step, target) = {
                    let c = core.borrow();
                    if c.order.is_empty() || (!c.jump_keys && matches!(key, "home" | "end")) {
                        return;
                    }
                    let shift = e.keystroke.modifiers.shift;
                    let step = nav_step(c.navigation, key, shift, &c.order, c.focused);
                    (step, c.arrow_target.clone())
                };
                let next = match step {
                    NavStep::Focus(k) => Some(k),
                    NavStep::Arrow(d, fallback) => match target {
                        Some(f) => Some(f(focused, d, cx).or(focused)),
                        None => Some(fallback),
                    },
                    NavStep::Leave => {
                        if key == "tab" && core.borrow().navigation == ItemNavigation::Tab {
                            cx.stop_propagation();
                            if e.keystroke.modifiers.shift {
                                window.focus_prev(cx);
                            } else {
                                window.focus_next(cx);
                            }
                        }
                        return;
                    }
                    NavStep::Ignore => None,
                };
                match next {
                    Some(next) => {
                        cx.stop_propagation();
                        state.update(cx, |s, cx| s.focus_item(next, Source::Keyboard, cx));
                        if let Some(view) = core.borrow().view {
                            cx.notify(view);
                        }
                    }
                    None if key == "enter" || key == "space" => {
                        cx.stop_propagation();
                        activate_focused(&state, window, cx);
                    }
                    None => {}
                }
            }
        };
        let modifiers = {
            let gestures = self.gestures.clone();
            move |e: &ModifiersChangedEvent, window: &mut Window, cx: &mut App| {
                gestures.modifiers_changed(e.modifiers.to_modifiers(), window, cx);
            }
        };
        // One accessibility node per item, at its bounds.
        let nodes: Vec<AnyElement> = {
            let c = core.borrow();
            c.order
                .iter()
                .filter_map(|k| c.items.get(k))
                .map(|e| {
                    let item = &e.item;
                    let b = item.bounds;
                    div()
                        .id(canvas_item_id(item.key))
                        .test_support()
                        .role(item.role)
                        .aria_label(item.label.clone())
                        .when_some(item.selected, |d, s| d.aria_selected(s))
                        .when_some(item.checked, |d, c| {
                            d.aria_toggled(if c {
                                guiraffe_gpui::Toggled::True
                            } else {
                                guiraffe_gpui::Toggled::False
                            })
                        })
                        .absolute()
                        .left(b.origin.x)
                        .top(b.origin.y)
                        .w(b.size.width)
                        .h(b.size.height)
                        .into_any_element()
                })
                .collect()
        };
        let element = CanvasElement {
            state: self.state.clone(),
            core: self.core.clone(),
            gestures: self.gestures.clone(),
            focus: self.focus.clone(),
            hit: self.hit,
            paint: self.paint,
            cursor: self.cursor,
            hitbox: None,
        };
        let mut root = div()
            .id(self.id)
            .track_focus(&self.focus)
            .key_context(if self.core.borrow().navigation == ItemNavigation::Tab {
                "GrCanvas GrKeepsTab"
            } else {
                "GrCanvas"
            })
            .on_key_down(keys)
            .on_modifiers_changed(modifiers)
            .relative()
            .overflow_hidden()
            .child(element)
            .children(nodes);
        root.style().refine(&self.style);
        root.into_any_element()
    }
}

/// Paints the host's drawing, owns the hitbox, routes pointer input and sets the cursor.
struct CanvasElement<H: 'static> {
    state: Entity<CanvasState<H>>,
    core: Rc<RefCell<Core<H>>>,
    gestures: Gestures<H>,
    focus: FocusHandle,
    hit: Option<HitTest<H>>,
    paint: Option<Painter>,
    cursor: Option<CursorFn<H>>,
    hitbox: Option<Hitbox>,
}

impl<H: Clone + PartialEq + 'static> IntoElement for CanvasElement<H> {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl<H: Clone + PartialEq + 'static> CanvasElement<H> {
    /// Register the canvas and any new items on the bus of the window it paints in.
    fn register(&self, window: &Window, cx: &mut App) {
        let wid = window.window_handle().window_id();
        let (path, needs_self, pending) = {
            let core = self.core.borrow();
            (
                core.path.clone(),
                core.id.is_none_or(|(_, w)| w != wid),
                core.pending,
            )
        };
        let Some(path) = path else { return };
        if !pending && !needs_self {
            return;
        }
        if needs_self {
            if let Some((old, _)) = self.core.borrow().id {
                ActionBus::unregister(old, &self.state, window, cx);
            }
            let id = ActionBus::register(
                &path,
                &self.state,
                "canvas",
                Capabilities::FOCUS | Capabilities::NEXT | Capabilities::PREVIOUS,
                window,
                cx,
            );
            self.core.borrow_mut().id = Some((id, wid));
        }
        let todo: Vec<(ItemKey, Capabilities)> = {
            let core = self.core.borrow();
            core.order
                .iter()
                .filter_map(|k| core.items.get(k).map(|e| (*k, e)))
                .filter(|(_, e)| e.endpoint.is_none())
                .map(|(k, e)| (k, e.item.capabilities | Capabilities::FOCUS))
                .collect()
        };
        let weak = self.state.downgrade();
        for (key, capabilities) in todo {
            let endpoint = cx.new(|_| CanvasItem {
                canvas: weak.clone(),
                key,
            });
            let id = ActionBus::register(
                &format!("{path}/{key}"),
                &endpoint,
                "canvas-item",
                capabilities,
                window,
                cx,
            );
            if let Some(entry) = self.core.borrow_mut().items.get_mut(&key) {
                entry.endpoint = Some((endpoint, id));
            }
        }
        self.core.borrow_mut().pending = false;
    }
}

impl<H: Clone + PartialEq + 'static> Element for CanvasElement<H> {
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
        let mut style = Style::default();
        style.refine(&StyleRefinement::default().absolute().inset_0());
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        self.core.borrow_mut().bounds = bounds;
        self.hitbox = Some(window.insert_hitbox(bounds, HitboxBehavior::Normal));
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
        self.register(window, cx);
        let Some(hitbox) = self.hitbox.clone() else {
            return;
        };
        if let Some(paint) = &self.paint {
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                paint(&mut PaintContext::new(bounds, window, cx))
            });
        }
        // The focused item's ring, as the focus indicator setting asks.
        let focused = {
            let core = self.core.borrow();
            core.focused
                .and_then(|k| core.items.get(&k))
                .map(|e| e.item.bounds)
                .filter(|_| ring_visible(&core, &self.focus, window))
        };
        if let Some(b) = focused {
            let ring = GuiraffeTheme::global(cx)
                .state(StateKind::FocusRing, Variant::Default, None)
                .border
                .to_hsla();
            let b = Bounds::new(b.origin + bounds.origin, b.size);
            window.paint_quad(outline(b, ring, BorderStyle::Solid));
        }
        // The cursor: over the hitbox, or the whole window while a button is down.
        let style = {
            let mut core = self.core.borrow_mut();
            core.view = Some(window.current_view());
            core.cursor_fn = self.cursor.clone();
            let style = resolve(&core, &self.gestures, self.cursor.as_ref());
            core.cursor = style;
            (style, self.gestures.is_active())
        };
        match style {
            (style, true) => window.set_window_cursor_style(style),
            (style, false) => window.set_cursor_style(style, &hitbox),
        }

        let origin = bounds.origin;
        let (state, core, hit, gestures) = (
            self.state.clone(),
            self.core.clone(),
            self.hit.clone(),
            self.gestures.clone(),
        );
        let hit_at =
            move |hit: &Option<HitTest<H>>, p: Point<Pixels>| hit.as_ref().and_then(|f| f(p));
        // Bubble listeners run last-registered first: register the hover listeners before
        // the gesture's, so they see the gesture's state after the press, move or release.
        {
            let (state, core, hit, gestures, hitbox) = (
                state.clone(),
                core.clone(),
                hit.clone(),
                gestures.clone(),
                hitbox.clone(),
            );
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || gestures.is_active() {
                    // Captured moves drive the gesture, not the hover.
                    return;
                }
                let p = e.position - origin;
                let item = if hitbox.is_hovered(window) {
                    hit_at(&hit, p)
                } else {
                    None
                };
                let (change, moves) = {
                    let mut c = core.borrow_mut();
                    let change = c.hover.update(item.clone());
                    (change, c.hover_moves)
                };
                let moved = (moves && hitbox.is_hovered(window))
                    .then(|| CanvasEvent::HoverMove { item, position: p });
                let hovered = change.is_some();
                emit(&state, change.map(CanvasEvent::Hover), moved, cx);
                if hovered {
                    recheck_cursor(&core, &gestures, cx);
                }
            });
        }
        // After a release, the item under the pointer is hovered again.
        let (up_hitbox, up_gestures) = (hitbox.clone(), gestures.clone());
        let hitbox_for_gesture = hitbox;
        let hitbox = up_hitbox;
        let gestures = up_gestures;
        window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || gestures.is_active() {
                return;
            }
            let p = e.position - origin;
            let item = if hitbox.is_hovered(window) {
                hit_at(&hit, p)
            } else {
                None
            };
            let change = core.borrow_mut().hover.update(item);
            emit(&state, change.map(CanvasEvent::Hover), None, cx);
            recheck_cursor(&core, &gestures, cx);
        });
        // Press, capture, release, Escape and modifiers: the shared gesture block.
        let gesture_hit: Option<GestureHit<H>> = self.hit.clone().map(|f| {
            let hit: GestureHit<H> = Rc::new(move |p: Point<Pixels>, _: &App| f(p));
            hit
        });
        self.gestures
            .paint(bounds, &hitbox_for_gesture, gesture_hit, window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_steps_in_host_order_and_stops_at_the_ends() {
        let order = [5, 3, 9];
        assert_eq!(step_focus(&order, None, true), Some(5));
        assert_eq!(step_focus(&order, None, false), Some(9));
        assert_eq!(step_focus(&order, Some(5), true), Some(3));
        assert_eq!(step_focus(&order, Some(9), true), Some(9));
        assert_eq!(step_focus(&order, Some(5), false), Some(5));
        assert_eq!(
            step_focus(&order, Some(42), true),
            Some(5),
            "a stale key restarts"
        );
        assert_eq!(step_focus(&[], None, true), None);
    }

    #[test]
    fn nav_steps_follow_the_mode() {
        use super::Orientation::{Horizontal, Vertical};
        let order = [7, 8, 9];
        let tab = ItemNavigation::Tab;
        assert_eq!(
            nav_step(tab, "tab", false, &order, None),
            NavStep::Focus(Some(7))
        );
        assert_eq!(
            nav_step(tab, "tab", true, &order, None),
            NavStep::Focus(Some(9))
        );
        assert_eq!(
            nav_step(tab, "tab", false, &order, Some(8)),
            NavStep::Focus(Some(9))
        );
        assert_eq!(nav_step(tab, "tab", false, &order, Some(9)), NavStep::Leave);
        assert_eq!(nav_step(tab, "tab", true, &order, Some(7)), NavStep::Leave);
        assert_eq!(
            nav_step(tab, "left", false, &order, Some(8)),
            NavStep::Ignore
        );
        let arrows = ItemNavigation::Arrows;
        assert_eq!(
            nav_step(arrows, "tab", false, &order, Some(8)),
            NavStep::Leave
        );
        assert_eq!(
            nav_step(arrows, "up", false, &order, Some(8)),
            NavStep::Arrow(Direction::Up, Some(7))
        );
        let h = ItemNavigation::Along(Horizontal);
        assert_eq!(
            nav_step(h, "right", false, &order, Some(8)),
            NavStep::Arrow(Direction::Right, Some(9))
        );
        assert_eq!(nav_step(h, "down", false, &order, Some(8)), NavStep::Ignore);
        let v = ItemNavigation::Along(Vertical);
        assert_eq!(nav_step(v, "left", false, &order, Some(8)), NavStep::Ignore);
        assert_eq!(
            nav_step(v, "home", false, &order, Some(8)),
            NavStep::Focus(Some(7))
        );
        assert_eq!(nav_step(v, "end", false, &[], None), NavStep::Focus(None));
        assert_eq!(nav_step(v, "x", false, &order, None), NavStep::Ignore);
    }

    #[test]
    fn item_snapshots_carry_label_value_and_state() {
        let item = VirtualItem::new(1, Bounds::default(), Role::Button, "C4")
            .value("velocity 100")
            .selected(true)
            .checked(false);
        let s = item.snapshot(true);
        assert_eq!(s.label.as_deref(), Some("C4"));
        assert_eq!(s.value, Some(Value::Str("velocity 100".into())));
        assert_eq!(s.selected.as_deref(), Some([0].as_slice()));
        assert_eq!(
            (s.checked, s.focused, s.disabled),
            (Some(false), Some(true), Some(false))
        );
    }
}
