//! SegmentedControl: one selection strip for tab rows, segmented controls and single-select
//! chips. Its look and behaviour come from a [`SegmentedStyle`], a plain struct with
//! `const` presets ([`SegmentedStyle::TABS`], [`SegmentedStyle::TABS_VERTICAL`],
//! [`SegmentedStyle::PILL_TABS`], [`SegmentedStyle::SEGMENTED`],
//! [`SegmentedStyle::CHIPS`]); a host overrides any field.
//!
//! ```ignore
//! let tabs = SegmentedControl::new(["Mixer", "Piano roll"], cx);
//! tabs.update(cx, |c, cx| c.set_style(SegmentedStyle::TABS, cx));
//! // Passage's mixer strip: a vertical radio group with icon-only segments.
//! let style = SegmentedStyle { orientation: Orientation::Vertical, ..SegmentedStyle::SEGMENTED };
//! ```
//!
//! **Model** ([`SegmentedDoc`]): items keyed by stable ids ([`SegmentId`]) in a
//! [`Store`] ([`segmented_store`], or the control's own from [`SegmentedControl::new`]),
//! with an optional selection. Items built without an id get their position, so
//! index-style hosts never see ids. Host writes ([`SetItems`], [`SetSelected`],
//! [`SegmentedControl::set_selected_index`], ...) never come back as events.
//!
//! **Items** ([`SegmentedItem`]): a label, an icon beside it or instead of it, a tooltip,
//! a badge, a close button and a disabled flag, in every style. The label (or the
//! accessibility label) is always the accessible name.
//!
//! **Interaction** (API conventions §12): a pointer press selects without taking keyboard
//! focus; the control is a tab stop inside [`guiraffe_core::focus_scope`] or as its
//! [`SegmentedStyle::focus`] says. Arrows follow the orientation (Left/Right in a row,
//! Up/Down in a column, the other axis is left to the host), Home/End jump. With
//! [`SegmentedActivation::FollowsFocus`] they select; with `Manual` they move a roving
//! focus and Enter or Space selects. Delete or Ctrl+W closes a closable item.
//! AccessKit: `TabList`/`Tab` or `RadioGroup`/`RadioButton` per [`SegmentedStyle::role`].
//!
//! **Indicator**: `Static` paints the selection on the item (free per frame), `Spring`
//! slides a separate layer and re-renders only this control while it moves (§6.5).
//!
//! **Overflow** ([`SegmentedOverflow`]): `Clip`, `Scroll`, `Wrap`, or `Menu` (a trailing
//! "…" menu, [`crate::overflow`]). The selection, and the item with keyboard focus, stay
//! visible.
//!
//! **Bus** ([`SegmentedControl::register`]): `select` (an id, `{index}`, `{id}` or a
//! label), `close`, `set_value` (an index), `next` and `previous`. Pointer and keyboard
//! input go through the bus when registered, so interceptors see it. Each applied user
//! action emits one [`SegmentedEvent`] tagged with its [`Source`].

use std::{cell::RefCell, collections::BTreeSet, rc::Rc};

use crate::menu::PopupMenuItem;
use guiraffe_core::{
    A11yDisabledExt, ColorName, GuiraffeTheme, Rgb, Size, Variant,
    focus_policy::ResolvedFocus,
    protocol::{
        Action, ActionBus, ActionContext, ActionError, Capabilities, ControlId, ControlSnapshot,
        Drive, Observe, Outcome, Source,
    },
    widget_value::Value,
};
use guiraffe_gpui::{
    AnyElement, App, AppContext, Bounds, Context, ElementId, Entity, EventEmitter, FocusHandle,
    Focusable, IntoElement, KeyBinding, ParentElement, Pixels, Render, Role, ScrollHandle,
    SharedString, Stateful, Styled, TestSupportExt, TextRun, WeakEntity, Window, actions, div,
    point, prelude::*, px,
};
use guiraffe_motion::{Animated, Spring, Timing};
use guiraffe_state::Store;

use crate::overflow::{OverflowState, more_button};
use crate::style::metrics;

mod chips;
pub(crate) mod document;
mod model;
mod row;
mod segments;
mod style;

pub use model::{
    SegmentId, SegmentTarget, SegmentedAction, SegmentedChange, SegmentedChangeRequest,
    SegmentedDoc, SegmentedItem, SetItemDisabled, SetItems, SetSelected, segmented_store,
    step_enabled,
};
pub use style::{
    Arrow, Engine, SegmentedActivation, SegmentedIndicator, SegmentedLook, SegmentedOverflow,
    SegmentedRole, SegmentedStyle, Step, arrow_step,
};

use model::ApplyChange;

actions!(
    guiraffe_segmented,
    [
        SelectPrev,
        SelectNext,
        SelectUp,
        SelectDown,
        SelectFirst,
        SelectLast,
        Activate,
        CloseItem
    ]
);

const CONTEXT: &str = "GrSegmentedControl";

/// Register keyboard bindings (called from [`crate::init`]).
pub fn init(cx: &mut App) {
    let os = cx.platform_info().os;
    cx.bind_default_keys([
        KeyBinding::new("left", SelectPrev, Some(CONTEXT), os),
        KeyBinding::new("right", SelectNext, Some(CONTEXT), os),
        KeyBinding::new("up", SelectUp, Some(CONTEXT), os),
        KeyBinding::new("down", SelectDown, Some(CONTEXT), os),
        KeyBinding::new("home", SelectFirst, Some(CONTEXT), os),
        KeyBinding::new("end", SelectLast, Some(CONTEXT), os),
        KeyBinding::new("enter", Activate, Some(CONTEXT), os),
        KeyBinding::new("space", Activate, Some(CONTEXT), os),
        KeyBinding::new("delete", CloseItem, Some(CONTEXT), os),
        KeyBinding::new("ctrl-w", CloseItem, Some(CONTEXT), os),
        KeyBinding::new("cmd-w", CloseItem, Some(CONTEXT), os),
    ]);
}

/// One per applied user action (pointer, keyboard, menu or bus) and per
/// [`SegmentedControl::select`]. Host writes never emit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SegmentedEvent {
    Selected {
        id: SegmentId,
        index: usize,
        source: Source,
    },
    /// `selected` is the selection after the close.
    Closed {
        id: SegmentId,
        selected: Option<SegmentId>,
        source: Source,
    },
    /// The selected item was activated again (click, Enter or Space). Opt in with
    /// [`SegmentedStyle::reselect_events`]; nothing in the model changes, so it is not a
    /// bus action.
    Reselected { id: SegmentId, source: Source },
}

/// Renders a slot after the items (beside the overflow menu).
pub type SegmentedTrailing = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

// ---------------------------------------------------------------- pure metrics

/// Pixel metrics of a row item at one size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabMetrics {
    pub height: f32,
    pub pad_x: f32,
    pub gap: f32,
    pub font: f32,
    pub icon: f32,
    pub badge_font: f32,
}

/// Row-engine metrics for `size`; sizes above Md are clamped to Md. Sm is a 32 px row
/// with 12 px padding and 13 px text.
pub fn tab_metrics(size: Size) -> TabMetrics {
    let size = size.min(Size::Md);
    let pad_x = size.spacing();
    TabMetrics {
        height: size.control_height() - 4.,
        pad_x,
        gap: pad_x / 2.,
        font: size.font_size() - 1.,
        icon: size.icon_size() + 2.,
        badge_font: size.font_size() - 4.,
    }
}

/// The width of a vertical row: the style's when finite and positive, else twice the
/// item height of `size`.
pub fn strip_width(style: &SegmentedStyle, size: Size) -> f32 {
    style
        .strip_width
        .filter(|w| w.is_finite() && *w > 0.)
        .unwrap_or(tab_metrics(size).height * 2.)
}

/// What a selected row item paints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabSelection {
    /// The underline of a row and the bar on a vertical strip's inner edge.
    pub indicator: Rgb,
    /// The track look's chip.
    pub chip: Rgb,
    /// The selected label on the chip.
    pub chip_label: Rgb,
}

/// The row engine's selection colours in `color` (`None`: the theme's token). With
/// neither set, the primary underline and the raised neutral chip; with either, the
/// contrast-checked [`GuiraffeTheme::selected_colors`].
pub fn tab_selection(theme: &GuiraffeTheme, color: Option<ColorName>) -> TabSelection {
    if color.is_none() && !theme.has_selected() {
        let s = theme.surfaces();
        return TabSelection {
            indicator: theme.variant(None, Variant::Filled).background,
            chip: s.raised,
            chip_label: s.text,
        };
    }
    let sel = theme.selected_colors(color);
    TabSelection {
        indicator: sel.fill,
        chip: sel.fill,
        chip_label: sel.foreground,
    }
}

/// The segment engine's indicator chip and its label in `color` (`None`: the theme's
/// [`selected`](GuiraffeTheme::selected) token, else the raised neutral chip).
pub fn segment_selection(theme: &GuiraffeTheme, color: Option<ColorName>) -> (Rgb, Rgb) {
    if color.is_none() && !theme.has_selected() {
        let s = theme.surfaces();
        return (s.raised, s.text);
    }
    let sel = theme.selected_colors(color);
    (sel.fill, sel.foreground)
}

/// The horizontal padding of a segment: the size's spacing, or for an icon-only segment
/// whatever makes it square (never more than the spacing).
pub fn segment_pad_x(icon_only: bool, size: Size) -> f32 {
    if icon_only {
        ((segment_height(size) - size.icon_size()) / 2.).clamp(0., size.spacing())
    } else {
        size.spacing()
    }
}

/// The gap between a segment's icon and its label.
pub fn segment_icon_gap(size: Size) -> f32 {
    size.spacing() / 2.
}

/// A segment's full width: its label (`None` when only the icon shows) of the given
/// shaped width, its icon if any, the gap between them and its padding.
pub fn segment_width_for(label: Option<f32>, icon: bool, size: Size) -> f32 {
    let icon_w = if icon { size.icon_size() } else { 0. };
    let content = match label {
        Some(w) if icon => icon_w + segment_icon_gap(size) + w.max(0.),
        Some(w) => w.max(0.),
        None => icon_w,
    };
    content + 2. * segment_pad_x(icon && label.is_none(), size)
}

/// The width of a segment whose label is `label` wide.
pub fn segment_width(label: f32, size: Size) -> f32 {
    label.max(0.) + 2. * size.spacing()
}

/// The smallest width that shows the control in `mode` without hiding the selection,
/// for text labels of the given shaped widths (see [`segmented_min_width_of`]).
pub fn segmented_min_width(mode: SegmentedOverflow, labels: &[f32], size: Size) -> f32 {
    let widths: Vec<f32> = labels.iter().map(|w| segment_width(*w, size)).collect();
    segmented_min_width_of(mode, &widths, size)
}

/// The smallest width for segments of the given full widths ([`segment_width_for`]):
/// every segment for `Clip`, the widest for `Wrap`, the widest plus the "…" button for
/// `Menu` and the widest plus both arrows for `Scroll`, never more than all side by side.
/// Includes the track's padding.
pub fn segmented_min_width_of(mode: SegmentedOverflow, segments: &[f32], size: Size) -> f32 {
    let pad = metrics::track_pad(size);
    let button = segment_height(size);
    let natural: f32 = segments.iter().sum();
    let widest = segments.iter().copied().fold(0., f32::max);
    let content = match mode {
        SegmentedOverflow::Clip => natural,
        SegmentedOverflow::Wrap => widest,
        SegmentedOverflow::Menu => (widest + button).min(natural),
        SegmentedOverflow::Scroll => (widest + 2. * button).min(natural),
    };
    content + 2. * pad
}

/// A segment's height (also the "…" button's and the scroll arrows' extent).
pub fn segment_height(size: Size) -> f32 {
    size.control_height() - 2. * metrics::track_pad(size)
}

/// A segment's box: window space while recording, relative to the indicator's container
/// once resolved.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SegmentBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// The indicator's box for segment `index` (a wrapped or stacked segment has its own y),
/// relative to a container at `origin`; `None` for a missing or unmeasured segment.
pub fn indicator_rect(
    segments: &[SegmentBox],
    origin: (f32, f32),
    index: usize,
) -> Option<SegmentBox> {
    segments
        .get(index)
        .map(|b| SegmentBox {
            x: b.x - origin.0,
            y: b.y - origin.1,
            ..*b
        })
        .filter(|b| b.w > 0.0 && b.h > 0.0)
}

/// The horizontal scroll offset (≤ 0) that brings a segment spanning `seg` (window x,
/// width; at scroll offset `offset`) fully into a viewport spanning `view`, moving as
/// little as possible. A segment wider than the viewport aligns its start.
pub fn reveal_offset(seg: (f32, f32), view: (f32, f32), offset: f32, max: f32) -> f32 {
    let (x, w) = seg;
    let (vx, vw) = view;
    let next = if x < vx || w > vw {
        offset + (vx - x)
    } else if x + w > vx + vw {
        offset - (x + w - vx - vw)
    } else {
        offset
    };
    next.clamp(-max.max(0.), 0.)
}

// ---------------------------------------------------------------- element ids

/// Element id of a row or chip item with id `id` (the row and chip engines).
pub fn tab_element_id(id: SegmentId) -> ElementId {
    ElementId::NamedInteger("tab".into(), id.0)
}

/// Element id of item `id`'s close button.
pub fn tab_close_id(id: SegmentId) -> ElementId {
    ElementId::NamedInteger("tab-close".into(), id.0)
}

/// Element id of the row engine's "…" overflow button.
pub fn tabs_more_id() -> ElementId {
    ElementId::Name("tabs-more".into())
}

/// Element id of the segment at `index` (the segment engine).
pub fn segment_element_id(index: usize) -> ElementId {
    ElementId::NamedInteger("segment".into(), index as u64)
}

/// Element id of the chip at `index` (the chip engine).
pub fn chip_element_id(index: usize) -> ElementId {
    ElementId::NamedInteger("chip".into(), index as u64)
}

// ---------------------------------------------------------------- the control

/// Per-frame layout measurements, written during prepaint (never notifies by itself).
#[derive(Default)]
struct Layout {
    /// Window-space box of each segment.
    segments: Vec<SegmentBox>,
}

type MeasureKey = (usize, usize, Size, SharedString, f32);

/// Shaped label widths, cached until the items, the size or the font change.
#[derive(Default)]
struct Measured {
    key: Option<MeasureKey>,
    /// Each segment's full width ([`segment_width_for`]).
    widths: Vec<f32>,
}

/// An entry of the "…" menu: id, label, icon path, disabled.
type MenuEntry = (SegmentId, SharedString, Option<SharedString>, bool);

pub struct SegmentedControl {
    store: Store<SegmentedDoc>,
    doc: guiraffe_state::Selected<SegmentedDoc>,
    style: SegmentedStyle,
    disabled: bool,
    hidden: BTreeSet<SegmentId>,
    trailing: Option<SegmentedTrailing>,
    /// The item with the roving keyboard focus (manual activation).
    focused: Option<SegmentId>,
    focus: FocusHandle,
    /// Test hook: draw the focus ring without keyboard focus (goldens).
    force_ring: bool,
    /// The size the last render resolved.
    resolved: Size,
    /// Segment engine: indicator ((left, top), (width, height)) relative to its container.
    indicator: Animated<((f32, f32), (f32, f32))>,
    laid_out: bool,
    /// Whether the last frame drew the indicator.
    shown: bool,
    /// The selection the indicator last followed.
    followed: Option<SegmentId>,
    layout: Rc<RefCell<Layout>>,
    measured: Measured,
    /// What the overflow row showed last frame (indices into the items).
    row: OverflowState,
    scroll: ScrollHandle,
    /// Scroll mode: whether there is more before and after, as last rendered.
    edges: (bool, bool),
    /// Scroll mode: bring the selected segment into view at the next prepaint.
    reveal: bool,
    id: Option<ControlId>,
    /// Built with [`SegmentedControl::register_later`]: registers where it renders.
    deferred: bool,
    mounted: Option<guiraffe_gpui::WindowId>,
    /// The source of a direct (unregistered) input while it applies.
    direct: Option<Source>,
}

impl EventEmitter<SegmentedEvent> for SegmentedControl {}

impl Focusable for SegmentedControl {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn route(
    view: &WeakEntity<SegmentedControl>,
    action: SegmentedAction,
    source: Source,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(entity) = view.upgrade() else { return };
    match entity.read(cx).id {
        Some(id) => {
            ActionBus::dispatch_in(id, &action.to_action(), source, window, cx).ok();
        }
        None => {
            entity.update(cx, |this, cx| {
                this.direct = Some(source);
                this.perform(action, cx).ok();
                this.direct = None;
            });
        }
    }
}

/// Pointer or keyboard activation of an item: a reselect event for the selected item when
/// the style opts in, otherwise a `select` action.
fn activate(
    view: &WeakEntity<SegmentedControl>,
    id: SegmentId,
    source: Source,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(entity) = view.upgrade() else { return };
    if !entity.update(cx, |this, cx| this.reselect(id, source, cx)) {
        route(view, SegmentedAction::select(id), source, window, cx);
    }
}

const CAPABILITIES: Capabilities = Capabilities::SELECT
    .union(Capabilities::CLOSE)
    .union(Capabilities::SET_VALUE)
    .union(Capabilities::NEXT)
    .union(Capabilities::PREVIOUS);

impl SegmentedControl {
    /// A control over its own store, styled [`SegmentedStyle::SEGMENTED`]; the first
    /// enabled item is selected.
    pub fn new(
        items: impl IntoIterator<Item = impl Into<SegmentedItem>>,
        cx: &mut App,
    ) -> Entity<Self> {
        let store = segmented_store(SegmentedDoc::new(items), cx);
        Self::with_store(store, SegmentedStyle::SEGMENTED, cx)
    }

    /// A control over a host's store.
    pub fn with_store(
        store: Store<SegmentedDoc>,
        style: SegmentedStyle,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| Self {
            doc: store.select(cx, |d: &SegmentedDoc| d.clone()),
            store,
            style,
            disabled: false,
            hidden: BTreeSet::new(),
            trailing: None,
            focused: None,
            focus: cx.focus_handle(),
            force_ring: false,
            resolved: style.size.unwrap_or(Size::Sm),
            indicator: Animated::new(((0.0, 0.0), (0.0, 0.0)), Timing::Spring(Spring::SNAPPY)),
            laid_out: false,
            shown: false,
            followed: None,
            layout: Rc::default(),
            measured: Measured::default(),
            row: OverflowState::new(),
            scroll: ScrollHandle::new(),
            edges: (false, false),
            reveal: false,
            id: None,
            deferred: false,
            mounted: None,
            direct: None,
        })
    }

    /// Register on the window's action bus at `path`, as `tabs` (a tab list) or
    /// `segmented`.
    pub fn register(view: &Entity<Self>, path: &str, window: &Window, cx: &mut App) -> ControlId {
        let kind = view.read(cx).style.bus_kind();
        let id = ActionBus::register_in(path, view, kind, CAPABILITIES, window, cx);
        view.update(cx, |this, _| this.id = Some(id));
        id
    }

    /// Reserve `path` now, without a window; the control registers in the window it first
    /// renders in (until then the bus answers `NotMounted`).
    pub fn register_later(view: &Entity<Self>, path: &str, cx: &mut App) -> ControlId {
        let id = ActionBus::reserve(path, view, cx);
        view.update(cx, |this, _| {
            this.id = Some(id);
            this.deferred = true;
        });
        id
    }

    /// The bus handle, once registered.
    pub fn control_id(&self) -> Option<ControlId> {
        self.id
    }

    fn mount(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.deferred {
            return;
        }
        let here = window.window_handle().window_id();
        if self.mounted == Some(here) {
            return;
        }
        self.mounted = Some(here);
        if let Some(id) = self.id {
            let kind = self.style.bus_kind();
            ActionBus::mount(id, &cx.entity(), kind, CAPABILITIES, window, cx);
        }
    }

    pub fn style(&self) -> &SegmentedStyle {
        &self.style
    }

    /// Restyle (window-free host write); notifies only on a change.
    pub fn set_style(&mut self, style: SegmentedStyle, cx: &mut Context<Self>) {
        if self.style == style {
            return;
        }
        if self.style.overflow != style.overflow
            || self.style.engine() != style.engine()
            || self.style.orientation != style.orientation
        {
            self.laid_out = false;
            self.reveal = true;
        }
        self.style = style;
        cx.notify();
    }

    /// Change some fields of the style: `update_style(|s| s.size = Some(Size::Xs), cx)`.
    pub fn update_style(&mut self, f: impl FnOnce(&mut SegmentedStyle), cx: &mut Context<Self>) {
        let mut style = self.style;
        f(&mut style);
        self.set_style(style, cx);
    }

    pub fn store(&self) -> &Store<SegmentedDoc> {
        &self.store
    }

    pub fn doc<'a>(&self, cx: &'a App) -> &'a SegmentedDoc {
        self.doc.get(cx)
    }

    pub fn items<'a>(&self, cx: &'a App) -> &'a [SegmentedItem] {
        self.doc(cx).items()
    }

    /// The selected item's id, `None` when nothing is selected.
    pub fn selected_id(&self, cx: &App) -> Option<SegmentId> {
        self.doc(cx).selected
    }

    /// The selected item's position, `None` when nothing is selected.
    pub fn selected_index(&self, cx: &App) -> Option<usize> {
        self.doc(cx).selected_index()
    }

    /// Host write: replace the items, keeping the selection by id (see
    /// [`SegmentedDoc::set_items`]).
    pub fn set_items(
        &mut self,
        items: impl IntoIterator<Item = impl Into<SegmentedItem>>,
        cx: &mut Context<Self>,
    ) {
        let items: Vec<SegmentedItem> = items.into_iter().map(Into::into).collect();
        self.laid_out = false;
        self.store.dispatch_now(SetItems(items), cx);
        cx.notify();
    }

    /// Host write: select the item at `index` (clamped to the last), or nothing.
    pub fn set_selected_index(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let doc = self.doc(cx);
        let last = doc.len().checked_sub(1);
        let id = index.and_then(|i| last.and_then(|last| doc.id_at(i.min(last))));
        if index.is_some() && id.is_none() {
            return;
        }
        self.set_selected_id(id, cx);
    }

    /// Host write: select item `id`, or nothing (ignored for a missing or disabled item).
    pub fn set_selected_id(&mut self, id: Option<SegmentId>, cx: &mut Context<Self>) {
        if self.doc(cx).selected != id {
            self.store.dispatch_now(SetSelected(id), cx);
        }
    }

    /// Select the item at `index` (clamped) as a host-sourced user selection: emits
    /// [`SegmentedEvent::Selected`] on a change.
    pub fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        let doc = self.doc(cx);
        let Some(last) = doc.len().checked_sub(1) else {
            return;
        };
        if let Some(id) = doc.id_at(index.min(last)) {
            self.direct = Some(Source::Host);
            self.perform(SegmentedAction::select(id), cx).ok();
            self.direct = None;
        }
    }

    /// Enable or disable item `id` (window-free host write). A selected item that is
    /// disabled stays selected.
    pub fn set_item_disabled(&mut self, id: SegmentId, disabled: bool, cx: &mut Context<Self>) {
        self.store.dispatch_now(SetItemDisabled(id, disabled), cx);
    }

    /// Whether the item at `index` can be chosen: it exists and neither it nor the control
    /// is disabled.
    pub fn is_enabled(&self, index: usize, cx: &App) -> bool {
        !self.disabled && self.items(cx).get(index).is_some_and(|i| !i.disabled)
    }

    /// Disabled: no pointer or keyboard selection, disabled tokens, `not-allowed` cursor.
    pub fn set_disabled(&mut self, v: bool, cx: &mut Context<Self>) {
        if self.disabled != v {
            self.disabled = v;
            cx.notify();
        }
    }

    pub fn disabled(&self) -> bool {
        self.disabled
    }

    /// Keep these items out of the strip and its menu. They stay selectable on the bus.
    pub fn set_hidden(
        &mut self,
        hidden: impl IntoIterator<Item = SegmentId>,
        cx: &mut Context<Self>,
    ) {
        let hidden: BTreeSet<SegmentId> = hidden.into_iter().collect();
        if hidden != self.hidden {
            self.hidden = hidden;
            self.laid_out = false;
            cx.notify();
        }
    }

    /// Render a slot after the items.
    pub fn set_trailing(&mut self, trailing: Option<SegmentedTrailing>, cx: &mut Context<Self>) {
        self.trailing = trailing;
        cx.notify();
    }

    /// The items in the "…" menu as of the last frame, in order.
    pub fn overflowed(&self, cx: &App) -> Vec<SegmentId> {
        let split = self.row.split();
        let shown: Vec<SegmentId> = self.shown_items(self.doc(cx)).map(|t| t.id).collect();
        split
            .hidden()
            .filter_map(|i| shown.get(i).copied())
            .collect()
    }

    /// The item with the roving keyboard focus (manual activation).
    pub fn focused_item(&self) -> Option<SegmentId> {
        self.focused
    }

    /// Test hook for goldens: give `id` the roving focus and draw its focus ring.
    #[doc(hidden)]
    pub fn focus_for_snapshot(
        &mut self,
        id: SegmentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focused = Some(id);
        self.force_ring = true;
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The segment engine's measured minimum width in the current overflow mode
    /// ([`segmented_min_width_of`]), from the segments as shaped at the last frame;
    /// `None` before the first frame and for the other engines.
    pub fn min_width(&self) -> Option<f32> {
        self.measured.key.as_ref().map(|_| {
            segmented_min_width_of(self.style.overflow, &self.measured.widths, self.resolved)
        })
    }

    /// The width with every segment side by side (the `Clip` minimum).
    pub fn natural_width(&self) -> Option<f32> {
        self.measured.key.as_ref().map(|_| {
            segmented_min_width_of(
                SegmentedOverflow::Clip,
                &self.measured.widths,
                self.resolved,
            )
        })
    }

    /// Emit [`SegmentedEvent::Reselected`] when the style opts in and `id` is the
    /// enabled, selected item. Returns whether it did.
    pub fn reselect(&mut self, id: SegmentId, source: Source, cx: &mut Context<Self>) -> bool {
        let doc = self.doc(cx);
        let hit = self.style.reselect_events
            && !self.disabled
            && doc.selected == Some(id)
            && doc.item(id).is_some_and(|t| !t.disabled);
        if hit {
            cx.emit(SegmentedEvent::Reselected { id, source });
        }
        hit
    }

    /// Apply a user action; emits one [`SegmentedEvent`] on a change. Selecting a
    /// disabled item is [`ActionError::Disabled`]; `next` and `previous` skip them.
    pub fn perform(
        &mut self,
        action: SegmentedAction,
        cx: &mut Context<Self>,
    ) -> Result<Option<SegmentedChange>, ActionError> {
        if self.disabled {
            return Err(ActionError::Disabled);
        }
        let doc = self.doc(cx).clone();
        let request = match &action {
            SegmentedAction::Select(t) => SegmentedChangeRequest::Select(doc.target(t)?),
            SegmentedAction::Close(t) => {
                let id = doc.target(t)?;
                if !self.style.closable {
                    return Ok(None);
                }
                SegmentedChangeRequest::Close(id)
            }
            SegmentedAction::Next | SegmentedAction::Previous => {
                let enabled: Vec<bool> = doc.enabled().collect();
                let forward = action == SegmentedAction::Next;
                match step_enabled(&enabled, doc.selected_index(), forward)
                    .and_then(|i| doc.id_at(i))
                {
                    Some(id) => SegmentedChangeRequest::Select(id),
                    None => return Ok(None),
                }
            }
        };
        let mut next = doc;
        let Some(change) = next.apply(request)? else {
            return Ok(None);
        };
        self.store.dispatch_now(ApplyChange(request), cx);
        let source = ActionBus::current_source(cx)
            .or(self.direct)
            .unwrap_or(Source::Host);
        match change {
            SegmentedChange::Selected { id } => {
                let index = next.index_of(id).unwrap_or_default();
                cx.emit(SegmentedEvent::Selected { id, index, source });
            }
            SegmentedChange::Closed { id, selected } => {
                if self.focused == Some(id) {
                    self.focused = selected;
                }
                cx.emit(SegmentedEvent::Closed {
                    id,
                    selected,
                    source,
                });
            }
        }
        cx.notify();
        Ok(Some(change))
    }

    /// The items the strip shows (not hidden), in order.
    fn shown_items<'a>(
        &'a self,
        doc: &'a SegmentedDoc,
    ) -> impl Iterator<Item = &'a SegmentedItem> + 'a {
        doc.items()
            .iter()
            .filter(move |t| !self.hidden.contains(&t.id))
    }

    /// The size this frame: the style's, else the context's control size.
    fn size(&self) -> Size {
        self.style
            .size
            .unwrap_or(guiraffe_core::StyleContext::current().control_size)
    }

    /// The resolved focus policy: a press never focuses, a tab stop inside a focus scope,
    /// the ring on keyboard focus.
    fn focus_policy(&self, cx: &App) -> ResolvedFocus {
        self.style.focus.resolve_in(
            ResolvedFocus {
                pointer: false,
                tab: guiraffe_core::tab_stop(None),
                indicator: guiraffe_core::focus_policy::FocusIndicator::Keyboard,
            },
            cx,
        )
    }

    /// Whether the focus ring shows now.
    fn ring_on(&self, window: &Window, cx: &App) -> bool {
        self.force_ring
            || self.focus_policy(cx).indicator_visible(
                self.focus.is_focused(window),
                window.last_input_was_keyboard(),
            )
    }

    // ------------------------------------------------------------ keyboard

    fn key_step(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        let doc = self.doc(cx).clone();
        let enabled: Vec<bool> = doc
            .items()
            .iter()
            .map(|t| !t.disabled && !self.hidden.contains(&t.id))
            .collect();
        let target = |from: Option<usize>| match step {
            Step::Previous => step_enabled(&enabled, from, false),
            Step::Next => step_enabled(&enabled, from, true),
            Step::First => step_enabled(&enabled, None, true),
            Step::Last => step_enabled(&enabled, None, false),
        };
        match self.style.activation {
            SegmentedActivation::Manual => {
                let from = self
                    .focused
                    .and_then(|id| doc.index_of(id))
                    .or(doc.selected_index());
                if let Some(id) = target(from).and_then(|i| doc.id_at(i))
                    && self.focused != Some(id)
                {
                    self.focused = Some(id);
                    cx.notify();
                }
            }
            SegmentedActivation::FollowsFocus => {
                let action = match step {
                    Step::Previous => SegmentedAction::Previous,
                    Step::Next => SegmentedAction::Next,
                    Step::First | Step::Last => match target(None).and_then(|i| doc.id_at(i)) {
                        Some(id) => SegmentedAction::select(id),
                        None => return,
                    },
                };
                let view = cx.weak_entity();
                window.defer(cx, move |window, cx| {
                    route(&view, action, Source::Keyboard, window, cx)
                });
            }
        }
    }

    fn arrow(&mut self, arrow: Arrow, window: &mut Window, cx: &mut Context<Self>) {
        match arrow_step(arrow, self.style.orientation) {
            Some(step) => self.key_step(step, window, cx),
            None => cx.propagate(),
        }
    }

    fn on_prev(&mut self, _: &SelectPrev, window: &mut Window, cx: &mut Context<Self>) {
        self.arrow(Arrow::Left, window, cx);
    }
    fn on_next(&mut self, _: &SelectNext, window: &mut Window, cx: &mut Context<Self>) {
        self.arrow(Arrow::Right, window, cx);
    }
    fn on_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        self.arrow(Arrow::Up, window, cx);
    }
    fn on_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        self.arrow(Arrow::Down, window, cx);
    }
    fn on_first(&mut self, _: &SelectFirst, window: &mut Window, cx: &mut Context<Self>) {
        self.key_step(Step::First, window, cx);
    }
    fn on_last(&mut self, _: &SelectLast, window: &mut Window, cx: &mut Context<Self>) {
        self.key_step(Step::Last, window, cx);
    }

    /// The item Enter, Space and Ctrl+W act on: the roving focus (manual), else the
    /// selection.
    fn key_target(&self, cx: &App) -> Option<SegmentId> {
        let doc = self.doc(cx);
        let focused = match self.style.activation {
            SegmentedActivation::Manual => self.focused,
            SegmentedActivation::FollowsFocus => None,
        };
        focused
            .or(doc.selected)
            .filter(|id| doc.item(*id).is_some_and(|t| !t.disabled))
    }

    fn on_activate(&mut self, _: &Activate, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.key_target(cx).filter(|_| !self.disabled);
        let manual = self.style.activation == SegmentedActivation::Manual;
        let Some(id) = target.filter(|id| manual || self.selected_id(cx) == Some(*id)) else {
            cx.propagate();
            return;
        };
        if !manual && !self.style.reselect_events {
            cx.propagate();
            return;
        }
        let view = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            activate(&view, id, Source::Keyboard, window, cx)
        });
    }

    fn on_close(&mut self, _: &CloseItem, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.key_target(cx).filter(|id| {
            !self.disabled
                && self.style.closable
                && self.doc(cx).item(*id).is_some_and(|t| t.closable)
        });
        let Some(id) = target else {
            cx.propagate();
            return;
        };
        let view = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            route(
                &view,
                SegmentedAction::close(id),
                Source::Keyboard,
                window,
                cx,
            )
        });
    }

    /// Role, focus, key context and the keyboard, shared by every engine's root.
    fn decorate(
        &self,
        root: Stateful<guiraffe_gpui::Div>,
        cx: &mut Context<Self>,
    ) -> impl guiraffe_gpui::StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<>
    {
        let tab = !self.disabled && self.focus_policy(cx).tab;
        root.a11y_disabled(self.disabled)
            .test_support()
            .role(match self.style.role {
                SegmentedRole::TabList => Role::TabList,
                SegmentedRole::RadioGroup => Role::RadioGroup,
            })
            .track_focus(&self.focus.clone().tab_stop(tab))
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::on_prev))
            .on_action(cx.listener(Self::on_next))
            .on_action(cx.listener(Self::on_up))
            .on_action(cx.listener(Self::on_down))
            .on_action(cx.listener(Self::on_first))
            .on_action(cx.listener(Self::on_last))
            .on_action(cx.listener(Self::on_activate))
            .on_action(cx.listener(Self::on_close))
    }

    /// The item's role and selected state.
    fn item_role(&self) -> Role {
        match self.style.role {
            SegmentedRole::TabList => Role::Tab,
            SegmentedRole::RadioGroup => Role::RadioButton,
        }
    }

    /// The "…" button and its menu, listing what the overflow row hid at open time.
    fn more(
        &self,
        id: ElementId,
        label: &'static str,
        size: Size,
        extent: Option<f32>,
        doc: &SegmentedDoc,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let entries = self.menu_entries(doc);
        let selected = doc.selected;
        let state = self.row.clone();
        let view = cx.weak_entity();
        let disabled = self.disabled;
        more_button(id, label, size, false, extent, move |mut menu, _, _| {
            for i in state.split().hidden() {
                let Some((id, label, icon, off)) = entries.get(i).cloned() else {
                    continue;
                };
                let view = view.clone();
                let mut item = PopupMenuItem::new(label)
                    .disabled(disabled || off)
                    .checked(selected == Some(id))
                    .on_click(move |_, window, cx| {
                        activate(&view, id, Source::Pointer, window, cx)
                    });
                if let Some(path) = icon {
                    item = item.icon(crate::icon::Icon::empty().path(path));
                }
                menu = menu.item(item);
            }
            menu
        })
    }

    fn menu_entries(&self, doc: &SegmentedDoc) -> Rc<[MenuEntry]> {
        self.shown_items(doc)
            .map(|t| (t.id, t.label.clone(), t.icon.clone(), t.disabled))
            .collect()
    }

    // ------------------------------------------------------------ segment engine

    fn measure_key(&self, window: &Window, cx: &App) -> MeasureKey {
        let doc = self.doc.get(cx);
        (
            doc.items().as_ptr() as usize,
            doc.len(),
            self.resolved,
            window.text_style().font_family.clone(),
            self.resolved.font_size(),
        )
    }

    fn indicator_box(&self, container: Bounds<Pixels>, cx: &App) -> Option<SegmentBox> {
        let selected = self.doc(cx).selected_index();
        selected.and_then(|selected| {
            let visible = self.style.overflow != SegmentedOverflow::Menu
                || self.row.split().is_visible(selected);
            visible
                .then(|| {
                    indicator_rect(
                        &self.layout.borrow().segments,
                        (f32::from(container.origin.x), f32::from(container.origin.y)),
                        selected,
                    )
                })
                .flatten()
        })
    }

    fn needs_sync(&self, container: Bounds<Pixels>, window: &Window, cx: &App) -> bool {
        if self.reveal || self.measured.key.as_ref() != Some(&self.measure_key(window, cx)) {
            return true;
        }
        match self.indicator_box(container, cx) {
            None => self.shown,
            Some(t) => {
                !self.shown
                    || !self.laid_out
                    || *self.indicator.target() != ((t.x, t.y), (t.w, t.h))
            }
        }
    }

    fn measure(&mut self, window: &mut Window, cx: &App) {
        let key = self.measure_key(window, cx);
        if self.measured.key.as_ref() == Some(&key) {
            return;
        }
        let doc = self.doc.get(cx).clone();
        let style = window.text_style();
        let font_size = key.4;
        let font = style.font();
        self.measured.widths.clear();
        let size = self.resolved;
        for item in doc.items() {
            if !item.shows_label() {
                self.measured
                    .widths
                    .push(segment_width_for(None, true, size));
                continue;
            }
            let label = &item.label;
            let run = TextRun {
                len: label.len(),
                font: font.clone(),
                color: style.color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window
                .text_system()
                .shape_line(label.clone(), px(font_size), &[run], None);
            // Layout rounds text widths up to whole pixels.
            let text = f32::from(line.width).ceil();
            self.measured
                .widths
                .push(segment_width_for(Some(text), item.icon.is_some(), size));
        }
        self.measured.key = Some(key);
    }

    /// Called once per prepaint, after all segments recorded their boxes, with the box of
    /// the indicator's container. Returns whether to re-render next frame.
    fn sync(
        &mut self,
        container: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.measure(window, cx);
        let selected = self.doc(cx).selected_index();
        let mut again = false;
        if self.style.overflow == SegmentedOverflow::Scroll && !self.style.is_vertical() {
            if self.reveal {
                self.reveal = false;
                let seg = selected.and_then(|i| self.layout.borrow().segments.get(i).copied());
                let view = self.scroll.bounds();
                if let Some(seg) = seg.filter(|s| s.w > 0.) {
                    let offset = self.scroll.offset();
                    let x = reveal_offset(
                        (seg.x, seg.w),
                        (f32::from(view.origin.x), f32::from(view.size.width)),
                        f32::from(offset.x),
                        f32::from(self.scroll.max_offset().x),
                    );
                    if (x - f32::from(offset.x)).abs() > 0.5 {
                        self.scroll.set_offset(point(px(x), offset.y));
                        again = true;
                    }
                }
            }
            if self.scroll_edges() != self.edges {
                again = true;
            }
        } else {
            self.reveal = false;
        }
        let target = self.indicator_box(container, cx);
        let Some(t) = target else {
            if self.shown {
                self.shown = false;
                again = true;
            }
            return again;
        };
        let target = ((t.x, t.y), (t.w, t.h));
        if !self.shown {
            self.shown = true;
            again = true;
        }
        if !self.laid_out || self.style.indicator != SegmentedIndicator::Spring {
            let moved = !self.laid_out || *self.indicator.target() != target;
            self.laid_out = true;
            if moved {
                self.indicator.jump(target);
            }
            moved || again
        } else {
            self.indicator.set(target, cx) || again
        }
    }

    /// Whether the scroll viewport has more content before and after.
    fn scroll_edges(&self) -> (bool, bool) {
        let offset = f32::from(self.scroll.offset().x);
        let max = f32::from(self.scroll.max_offset().x);
        (offset < -0.5, max > 0.5 && offset > -max + 0.5)
    }

    /// Scroll mode arrows: move by most of the viewport.
    fn scroll_by(&mut self, direction: f32, cx: &mut Context<Self>) {
        let offset = self.scroll.offset();
        let step = f32::from(self.scroll.bounds().size.width) * 0.8;
        let max = f32::from(self.scroll.max_offset().x);
        let x = (f32::from(offset.x) + direction * step).clamp(-max.max(0.), 0.);
        self.scroll.set_offset(point(px(x), offset.y));
        cx.notify();
    }
}

impl Observe for SegmentedControl {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, cx: &App) -> ControlSnapshot {
        let doc = self.doc(cx);
        let selected = doc.selected_index();
        ControlSnapshot {
            value: doc.selected.map(|id| Value::Num(id.0 as f64)),
            selected: (!doc.is_empty()).then(|| Rc::from(selected.as_slice())),
            disabled: Some(self.disabled),
            label: selected
                .and_then(|i| doc.items().get(i))
                .map(|item| Rc::from(item.label.as_ref())),
            ..Default::default()
        }
    }
}

/// The bus outcome of a [`SegmentedAction`]: the change as a record, or empty.
pub struct SegmentedOutcome(pub Option<SegmentedChange>);

impl From<SegmentedOutcome> for Outcome {
    fn from(o: SegmentedOutcome) -> Self {
        o.0.map_or(Outcome::EMPTY, |c| Outcome(c.into()))
    }
}

impl Drive for SegmentedControl {
    type Action = SegmentedAction;
    type Output = SegmentedOutcome;
    fn decode(action: &Action) -> Result<SegmentedAction, ActionError> {
        SegmentedAction::decode(action)
    }
    fn apply(
        &mut self,
        action: SegmentedAction,
        cx: &mut ActionContext<'_, Self>,
    ) -> Result<SegmentedOutcome, ActionError> {
        self.perform(action, cx).map(SegmentedOutcome)
    }
}

impl Render for SegmentedControl {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.mount(window, cx);
        let size = self.size();
        self.resolved = size;
        match self.style.engine() {
            Engine::Row => self.render_row(size, window, cx).into_any_element(),
            Engine::Segments => self.render_segments(size, window, cx).into_any_element(),
            Engine::Chips => self.render_chips(size, window, cx).into_any_element(),
        }
    }
}

/// Hosts the Kit tooltip under a stable debug selector, so tests can see it appear.
struct SegmentTooltip(guiraffe_gpui::AnyView);

impl Render for SegmentTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "segment-tooltip".into())
            .child(self.0.clone())
    }
}

/// A tooltip builder for `tip`, under the `segment-tooltip` debug selector.
fn tooltip(
    tip: SharedString,
) -> impl Fn(&mut Window, &mut App) -> guiraffe_gpui::AnyView + 'static {
    move |window, cx| {
        let inner = crate::tooltip::Tooltip::new(tip.clone()).build(window, cx);
        cx.new(|_| SegmentTooltip(inner)).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(x: f32, y: f32, w: f32) -> SegmentBox {
        SegmentBox { x, y, w, h: 24. }
    }

    #[test]
    fn indicator_rect_follows_the_segment_in_every_mode() {
        let row = [b(104., 4., 50.), b(154., 4., 70.)];
        assert_eq!(indicator_rect(&row, (100., 0.), 1), Some(b(54., 4., 70.)));
        let wrapped = [b(104., 4., 50.), b(104., 28., 70.)];
        assert_eq!(
            indicator_rect(&wrapped, (100., 0.), 1),
            Some(b(4., 28., 70.))
        );
        let scrolled = [b(-96., 4., 50.)];
        assert_eq!(
            indicator_rect(&scrolled, (-100., 0.), 0),
            Some(b(4., 4., 50.))
        );
        assert_eq!(indicator_rect(&[SegmentBox::default()], (0., 0.), 0), None);
        assert_eq!(indicator_rect(&row, (0., 0.), 9), None);
    }

    #[test]
    fn min_width_per_mode() {
        let size = Size::Sm;
        let (pad, sp, btn) = (
            metrics::track_pad(size),
            size.spacing(),
            segment_height(size),
        );
        let labels = [30., 50., 20.];
        let natural = 100. + 6. * sp + 2. * pad;
        let widest = 50. + 2. * sp;
        assert_eq!(
            segmented_min_width(SegmentedOverflow::Clip, &labels, size),
            natural
        );
        assert_eq!(
            segmented_min_width(SegmentedOverflow::Wrap, &labels, size),
            widest + 2. * pad
        );
        assert_eq!(
            segmented_min_width(SegmentedOverflow::Menu, &labels, size),
            widest + btn + 2. * pad
        );
        assert_eq!(
            segmented_min_width(SegmentedOverflow::Scroll, &labels, size),
            (widest + 2. * btn).min(natural - 2. * pad) + 2. * pad
        );
        assert_eq!(
            segmented_min_width(SegmentedOverflow::Menu, &[30.], size),
            30. + 2. * sp + 2. * pad
        );
        assert_eq!(
            segmented_min_width(SegmentedOverflow::Clip, &[], size),
            2. * pad
        );
    }

    #[test]
    fn reveal_moves_as_little_as_possible() {
        assert_eq!(reveal_offset((120., 30.), (100., 100.), 0., 300.), 0.);
        assert_eq!(reveal_offset((230., 30.), (100., 100.), 0., 300.), -60.);
        assert_eq!(reveal_offset((80., 30.), (100., 100.), -50., 300.), -30.);
        assert_eq!(reveal_offset((80., 150.), (100., 100.), -50., 300.), -30.);
        assert_eq!(reveal_offset((900., 30.), (100., 100.), 0., 300.), -300.);
    }

    #[test]
    fn segment_widths_with_icons() {
        let size = Size::Sm;
        let (sp, icon, h) = (size.spacing(), size.icon_size(), segment_height(size));
        assert_eq!(
            segment_width_for(Some(40.), false, size),
            segment_width(40., size)
        );
        assert_eq!(
            segment_width_for(Some(40.), true, size),
            icon + segment_icon_gap(size) + 40. + 2. * sp
        );
        assert_eq!(segment_width_for(None, true, size), h, "icon only: square");
        assert!(segment_pad_x(true, size) <= sp);
        assert_eq!(segment_pad_x(false, size), sp);
    }

    #[test]
    fn sm_metrics_reproduce_the_original_row_and_sizes_are_ordered() {
        let sm = tab_metrics(Size::Sm);
        assert_eq!((sm.height, sm.pad_x, sm.font), (32., 12., 13.));
        let (xs, md) = (tab_metrics(Size::Xs), tab_metrics(Size::Md));
        assert!(xs.height < sm.height && sm.height < md.height);
        assert!(xs.font < sm.font && sm.font < md.font);
        assert_eq!(tab_metrics(Size::Xl), md, "clamped to the Xs/Sm/Md scale");
        assert_eq!(SegmentedStyle::TABS.size, Some(Size::Sm));
    }

    #[test]
    fn strip_width_defaults_to_twice_the_item_height_and_rejects_bad_values() {
        let style = SegmentedStyle::TABS_VERTICAL;
        assert_eq!(strip_width(&style, Size::Sm), 64.);
        let with = |w| SegmentedStyle {
            strip_width: Some(w),
            ..style
        };
        assert_eq!(strip_width(&with(80.), Size::Sm), 80.);
        assert_eq!(strip_width(&with(-1.), Size::Sm), 64.);
        assert_eq!(strip_width(&with(f32::NAN), Size::Sm), 64.);
    }
}
