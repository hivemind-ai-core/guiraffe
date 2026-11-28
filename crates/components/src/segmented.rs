//! SegmentedControl: a Control (state entity + element) whose active indicator slides with
//! a spring. Only the control's own entity re-renders while it animates (conventions §6.5).
//!
//! Interaction (API conventions §12): a pointer press selects without taking keyboard focus; the
//! control is a tab stop only inside [`guiraffe_core::focus_scope`] or when opted in with
//! [`SegmentedControl::set_focusable`], and then ←/→/Home/End move the selection and a
//! focus-visible ring is drawn. AccessKit: `RadioGroup` of `RadioButton`s with selected state.
//!
//! Items ([`SegmentedItem`]): a label, optionally an icon beside it or instead of it, a
//! tooltip and a disabled flag. The label is always the accessible name. The selection is
//! optional ([`SegmentedControl::set_selection`] with `None`, for a mixed selection): then no
//! indicator is drawn, and ←/→ start at the last/first enabled segment. Disabled segments
//! can't be selected and the keyboard skips them.
//!
//! Overflow ([`SegmentedControl::set_overflow`]): when the segments are wider than the space
//! given, [`SegmentedOverflow::Clip`] (the default, 0.2's look) clips them at the control's
//! bounds, `Scroll` scrolls them with edge fades and arrows, `Wrap` wraps them onto more
//! rows and `Menu` moves those that don't fit into a trailing "…" menu
//! ([`crate::overflow`]). Nothing ever paints outside the bounds, the indicator follows the
//! selected segment in every mode, and the keyboard keeps the selection visible.
//! [`SegmentedControl::min_width`] is the measured width below which the mode kicks in.
//!
//! Bus ([`SegmentedControl::register`]): `select` (payload: an index, or a label),
//! `next` and `previous`. Pointer and keyboard input go through the bus when registered, so
//! interceptors see it. Each user selection emits [`SegmentedEvent::Changed`] and a
//! [`SegmentedSelected`] tagged with its [`Source`]; the host write
//! [`SegmentedControl::set_selected`] emits neither.

use std::{cell::RefCell, rc::Rc};

use gpui_kit::{
    App, AppContext, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    KeyBinding, MouseButton, ParentElement, Pixels, Render, Role, ScrollHandle, SharedString,
    TestSupportExt, TextRun, WeakEntity, Window, actions, canvas,
    component::{
        Icon, IconName, IconNamed, Sizable,
        button::{Button, ButtonVariants},
        menu::PopupMenuItem,
        tooltip::Tooltip,
    },
    div, linear_color_stop, linear_gradient, point,
    prelude::*,
    px,
};
use guiraffe_core::{
    A11yDisabledExt, ColorName, GuiraffeTheme, Rgb, Size, StateKind, Variant,
    protocol::{
        Action, ActionBus, ActionError, Capabilities, ControlId, ControlSnapshot, Drive, Observe,
        Source, names,
    },
    widget_value::Value,
};
use guiraffe_motion::{Animated, Spring, Timing};

use crate::overflow::{OverflowRow, OverflowState, more_button, more_button_id};
use crate::style::{hsla, metrics, radius, shadows, surfaces};

actions!(
    guiraffe_segmented,
    [SelectPrev, SelectNext, SelectFirst, SelectLast]
);

const CONTEXT: &str = "GrSegmentedControl";

/// Register keyboard bindings (called from [`crate::init`]).
pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("left", SelectPrev, Some(CONTEXT)),
        KeyBinding::new("right", SelectNext, Some(CONTEXT)),
        KeyBinding::new("home", SelectFirst, Some(CONTEXT)),
        KeyBinding::new("end", SelectLast, Some(CONTEXT)),
    ]);
}

/// Emitted for every user selection, and by [`SegmentedControl::select`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SegmentedEvent {
    Changed(usize),
}

/// A user selection (pointer, keyboard, menu or bus) and where it came from. Host writes
/// ([`SegmentedControl::set_selected`]) never emit it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SegmentedSelected {
    pub index: usize,
    pub source: Source,
}

/// What happens when the segments don't fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SegmentedOverflow {
    /// Clip at the control's bounds (0.2's look).
    #[default]
    Clip,
    /// Scroll horizontally, with edge fades and arrows on the sides that have more.
    Scroll,
    /// Wrap onto more rows.
    Wrap,
    /// Move the segments that don't fit into a trailing "…" menu.
    Menu,
}

/// A user action, on the bus as `select` (index), `next` and `previous`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentedAction {
    Select(usize),
    Next,
    Previous,
}

impl SegmentedAction {
    /// The erased form.
    pub fn to_action(self) -> Action {
        let (name, payload) = match self {
            Self::Select(i) => (names::SELECT, Value::Num(i as f64)),
            Self::Next => (names::NEXT, Value::Null),
            Self::Previous => (names::PREVIOUS, Value::Null),
        };
        Action {
            name: SharedString::new_static(name),
            payload,
        }
    }
}

/// The selected segment's chip and its label: the theme's
/// [`selected`](GuiraffeTheme::selected) token when an app sets one, else the raised
/// neutral chip with body text as before.
pub fn segment_selection(theme: &GuiraffeTheme) -> (Rgb, Rgb) {
    if !theme.has_selected() {
        let s = theme.surfaces();
        return (s.raised, s.text);
    }
    let sel = theme.selected_colors(None);
    (sel.fill, sel.foreground)
}

/// One segment: a label, optionally an icon beside it (or instead of it), a tooltip and a
/// disabled flag. The label is always the segment's accessible name and the bus `select`
/// label, also when only the icon shows. `&str`, `String` and `SharedString` convert into a
/// text segment.
///
/// ```
/// # use guiraffe_components::SegmentedItem;
/// # use gpui_kit::assets::IconName;
/// let draw = SegmentedItem::new("Draw").icon(IconName::Plus).icon_only().tooltip("Draw (P)");
/// assert!(!draw.shows_label());
/// assert_eq!(draw.tooltip_text().as_deref(), Some("Draw (P)"));
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct SegmentedItem {
    pub label: SharedString,
    /// The icon's SVG asset path (from any [`IconNamed`]).
    pub icon: Option<SharedString>,
    /// Show only the icon (when there is one); the label stays the accessible name and
    /// becomes the tooltip unless one is set.
    pub icon_only: bool,
    /// Hover text.
    pub tooltip: Option<SharedString>,
    /// A disabled segment can't be selected by pointer, keyboard, menu or bus; the
    /// keyboard skips it.
    pub disabled: bool,
}

impl SegmentedItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            icon_only: false,
            tooltip: None,
            disabled: false,
        }
    }

    /// An icon before the label: any [`IconNamed`] (the kit's `IconName`s or an app's own).
    pub fn icon(mut self, icon: impl IconNamed) -> Self {
        self.icon = Some(icon.path());
        self
    }

    /// Show only the icon; the label is still announced and shown as the tooltip.
    pub fn icon_only(mut self) -> Self {
        self.icon_only = true;
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Whether the label is drawn (not an icon-only segment).
    pub fn shows_label(&self) -> bool {
        !(self.icon_only && self.icon.is_some())
    }

    /// The hover text: the tooltip, else the label of an icon-only segment.
    pub fn tooltip_text(&self) -> Option<SharedString> {
        self.tooltip
            .clone()
            .or_else(|| (!self.shows_label()).then(|| self.label.clone()))
    }
}

impl From<&str> for SegmentedItem {
    fn from(label: &str) -> Self {
        Self::new(SharedString::from(label.to_owned()))
    }
}

impl From<String> for SegmentedItem {
    fn from(label: String) -> Self {
        Self::new(label)
    }
}

impl From<SharedString> for SegmentedItem {
    fn from(label: SharedString) -> Self {
        Self::new(label)
    }
}

impl From<&SharedString> for SegmentedItem {
    fn from(label: &SharedString) -> Self {
        Self::new(label.clone())
    }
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

/// A segment's full width: its label (`None` when only the icon shows) of the given shaped
/// width, its icon if any, the gap between them and its padding.
pub fn segment_width_for(label: Option<f32>, icon: bool, size: Size) -> f32 {
    let icon_w = if icon { size.icon_size() } else { 0. };
    let content = match label {
        Some(w) if icon => icon_w + segment_icon_gap(size) + w.max(0.),
        Some(w) => w.max(0.),
        None => icon_w,
    };
    content + 2. * segment_pad_x(icon && label.is_none(), size)
}

/// The segment a keyboard step moves to: the next (`forward`) or previous enabled segment
/// after `from`, or from no selection the first (last) enabled one. `None` when there is
/// nowhere to go; it never wraps.
pub fn step_enabled(enabled: &[bool], from: Option<usize>, forward: bool) -> Option<usize> {
    let n = enabled.len();
    let is_on = |i: &usize| enabled.get(*i).copied().unwrap_or(false);
    match (from, forward) {
        (None, true) => (0..n).find(is_on),
        (None, false) => (0..n).rev().find(is_on),
        (Some(i), true) => (i.saturating_add(1)..n).find(is_on),
        (Some(i), false) => (0..i.min(n)).rev().find(is_on),
    }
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

/// Per-frame layout measurements, written during prepaint (never notifies by itself).
#[derive(Default)]
struct Layout {
    /// Window-space box of each segment.
    segments: Vec<SegmentBox>,
}

/// Shaped label widths, cached until the items, the size or the font change.
#[derive(Default)]
struct Measured {
    key: Option<(u64, Size, SharedString, f32)>,
    /// Each segment's full width ([`segment_width_for`]).
    widths: Vec<f32>,
}

pub struct SegmentedControl {
    items: Vec<SegmentedItem>,
    /// Bumped by [`SegmentedControl::set_items`], so the shaped widths are re-measured.
    items_version: u64,
    /// `None`: no segment selected (a mixed selection).
    selected: Option<usize>,
    /// `None`: inherit the context's control size.
    size: Option<Size>,
    /// The size the last render resolved.
    resolved: Size,
    full_width: bool,
    disabled: bool,
    overflow: SegmentedOverflow,
    /// `None`: a tab stop only inside a focus scope.
    focusable: Option<bool>,
    focus: FocusHandle,
    /// Indicator ((left, top), (width, height)) relative to its container.
    indicator: Animated<((f32, f32), (f32, f32))>,
    laid_out: bool,
    /// Whether the last frame drew the indicator (Menu mode hides it with its segment).
    shown: bool,
    layout: Rc<RefCell<Layout>>,
    measured: Measured,
    row: OverflowState,
    scroll: ScrollHandle,
    /// Scroll mode: whether there is more to the left and right, as last rendered.
    edges: (bool, bool),
    /// Scroll mode: bring the selected segment into view at the next prepaint.
    reveal: bool,
    id: Option<ControlId>,
    /// Built with [`SegmentedControl::register_later`]: registers where it renders.
    deferred: bool,
    mounted: Option<gpui_kit::WindowId>,
    /// The source of a direct (unregistered) input while it applies.
    direct: Option<Source>,
}

impl EventEmitter<SegmentedEvent> for SegmentedControl {}
impl EventEmitter<SegmentedSelected> for SegmentedControl {}

impl Focusable for SegmentedControl {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Indicator `(left, width)` for segment `index`, relative to a container at `origin_x`.
pub fn indicator_box(segments: &[(f32, f32)], origin_x: f32, index: usize) -> Option<(f32, f32)> {
    segments
        .get(index)
        .map(|(x, w)| (x - origin_x, *w))
        .filter(|(_, w)| *w > 0.0)
}

/// The indicator's box for segment `index` in every mode (a wrapped segment has its own
/// row), relative to a container at `origin`; `None` for a missing or unmeasured segment.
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

/// The width of a segment whose label is `label` wide.
pub fn segment_width(label: f32, size: Size) -> f32 {
    label.max(0.) + 2. * size.spacing()
}

/// The smallest width that shows the control in `mode` without hiding the selection, for
/// text labels of the given shaped widths: every segment for `Clip`, the widest segment for
/// `Wrap`, the widest plus the "…" button for `Menu` and the widest plus both arrows for
/// `Scroll`, never more than all segments side by side. Includes the track's padding.
pub fn segmented_min_width(mode: SegmentedOverflow, labels: &[f32], size: Size) -> f32 {
    let widths: Vec<f32> = labels.iter().map(|w| segment_width(*w, size)).collect();
    segmented_min_width_of(mode, &widths, size)
}

/// [`segmented_min_width`] for segments of the given full widths ([`segment_width_for`]),
/// as icon segments need.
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
            ActionBus::dispatch(id, &action.to_action(), source, window, cx).ok();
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

impl SegmentedControl {
    pub fn new(
        items: impl IntoIterator<Item = impl Into<SegmentedItem>>,
        cx: &mut App,
    ) -> Entity<Self> {
        let items: Vec<SegmentedItem> = items.into_iter().map(Into::into).collect();
        cx.new(|cx| Self {
            selected: (!items.is_empty()).then_some(0),
            items,
            items_version: 0,
            size: None,
            resolved: Size::Sm,
            full_width: false,
            disabled: false,
            overflow: SegmentedOverflow::Clip,
            focusable: None,
            focus: cx.focus_handle(),
            indicator: Animated::new(((0.0, 0.0), (0.0, 0.0)), Timing::Spring(Spring::SNAPPY)),
            laid_out: false,
            shown: false,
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

    /// Register on the window's action bus at `path` (`select`, `next`, `previous`).
    pub fn register(view: &Entity<Self>, path: &str, window: &Window, cx: &mut App) -> ControlId {
        let id = ActionBus::register(path, view, "segmented", Self::CAPABILITIES, window, cx);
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

    const CAPABILITIES: Capabilities = Capabilities::SELECT
        .union(Capabilities::NEXT)
        .union(Capabilities::PREVIOUS);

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
            ActionBus::mount(
                id,
                &cx.entity(),
                "segmented",
                Self::CAPABILITIES,
                window,
                cx,
            );
        }
    }

    /// The selected index; 0 when nothing is selected (see [`SegmentedControl::selection`]).
    pub fn selected(&self) -> usize {
        self.selected.unwrap_or(0)
    }

    /// The selected index, `None` when no segment is selected (a mixed selection, or no
    /// items).
    pub fn selection(&self) -> Option<usize> {
        self.selected
    }

    pub fn items(&self) -> &[SegmentedItem] {
        &self.items
    }

    pub fn overflow(&self) -> SegmentedOverflow {
        self.overflow
    }

    /// Replace the items, keeping the selection in range (no selection stays none).
    pub fn set_items(
        &mut self,
        items: impl IntoIterator<Item = impl Into<SegmentedItem>>,
        cx: &mut Context<Self>,
    ) {
        self.items = items.into_iter().map(Into::into).collect();
        self.items_version = self.items_version.wrapping_add(1);
        let last = self.items.len().checked_sub(1);
        self.selected = self.selected.and_then(|i| last.map(|last| i.min(last)));
        self.laid_out = false;
        cx.notify();
    }

    /// Enable or disable one segment (window-free host write); notifies only on a change.
    /// A disabled segment that is selected stays selected.
    pub fn set_item_disabled(&mut self, index: usize, disabled: bool, cx: &mut Context<Self>) {
        if let Some(item) = self.items.get_mut(index)
            && item.disabled != disabled
        {
            item.disabled = disabled;
            cx.notify();
        }
    }

    /// Whether segment `index` can be chosen: it exists and neither it nor the control is
    /// disabled.
    pub fn is_enabled(&self, index: usize) -> bool {
        !self.disabled && self.items.get(index).is_some_and(|i| !i.disabled)
    }

    fn enabled(&self) -> Vec<bool> {
        self.items.iter().map(|i| !i.disabled).collect()
    }

    pub fn set_size(&mut self, size: Option<Size>, cx: &mut Context<Self>) {
        if self.size != size {
            self.size = size;
            cx.notify();
        }
    }

    pub fn set_full_width(&mut self, v: bool, cx: &mut Context<Self>) {
        if self.full_width != v {
            self.full_width = v;
            cx.notify();
        }
    }

    /// What happens when the segments don't fit (window-free host write); notifies only
    /// on a change.
    pub fn set_overflow(&mut self, mode: SegmentedOverflow, cx: &mut Context<Self>) {
        if self.overflow != mode {
            self.overflow = mode;
            self.laid_out = false;
            self.reveal = true;
            cx.notify();
        }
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

    /// Opt into (or out of) Tab navigation regardless of the enclosing focus scope.
    pub fn set_focusable(&mut self, v: Option<bool>, cx: &mut Context<Self>) {
        if self.focusable != v {
            self.focusable = v;
            cx.notify();
        }
    }

    /// The measured minimum width in the current mode ([`segmented_min_width_of`]), from
    /// the segments as shaped at the last frame; `None` before the first frame. Cached: it
    /// is re-measured only when the items, the size or the font change.
    pub fn min_width(&self) -> Option<f32> {
        self.measured
            .key
            .as_ref()
            .map(|_| segmented_min_width_of(self.overflow, &self.measured.widths, self.resolved))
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

    /// Select segment `index` (clamped). Emits [`SegmentedEvent::Changed`] only on change,
    /// as in 0.2; prefer [`SegmentedControl::set_selected`] for host writes.
    pub fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.set_index(Some(index), cx)
            && let Some(i) = self.selected
        {
            cx.emit(SegmentedEvent::Changed(i));
        }
    }

    /// Host write: select segment `index` (clamped) without emitting anything.
    pub fn set_selected(&mut self, index: usize, cx: &mut Context<Self>) {
        self.set_index(Some(index), cx);
    }

    /// Host write: select segment `index` (clamped), or none (`None`: a mixed selection,
    /// shown with no indicator), without emitting anything.
    pub fn set_selection(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        self.set_index(index, cx);
    }

    fn set_index(&mut self, index: Option<usize>, cx: &mut Context<Self>) -> bool {
        let last = self.items.len().checked_sub(1);
        let index = index.and_then(|i| last.map(|last| i.min(last)));
        if index == self.selected {
            return false;
        }
        if self.selected.is_none() {
            // Nothing to slide from: the indicator appears at its segment.
            self.laid_out = false;
        }
        self.selected = index;
        self.reveal = true;
        cx.notify(); // the indicator target is resolved from layout on the next prepaint
        true
    }

    /// Apply a user action: emits [`SegmentedEvent::Changed`] and [`SegmentedSelected`] on
    /// a change. Returns the new index, or `None` when nothing changed. Selecting a
    /// disabled segment is [`ActionError::Disabled`]; `next` and `previous` skip them.
    pub fn perform(
        &mut self,
        action: SegmentedAction,
        cx: &mut Context<Self>,
    ) -> Result<Option<usize>, ActionError> {
        if self.disabled {
            return Err(ActionError::Disabled);
        }
        let step = |forward| step_enabled(&self.enabled(), self.selected, forward);
        let index = match action {
            SegmentedAction::Select(i) if i < self.items.len() => {
                if !self.is_enabled(i) {
                    return Err(ActionError::Disabled);
                }
                i
            }
            SegmentedAction::Select(_) => return Err(ActionError::Invalid("segment index")),
            SegmentedAction::Next => match step(true) {
                Some(i) => i,
                None => return Ok(None),
            },
            SegmentedAction::Previous => match step(false) {
                Some(i) => i,
                None => return Ok(None),
            },
        };
        if !self.set_index(Some(index), cx) {
            return Ok(None);
        }
        let source = ActionBus::current_source(cx)
            .or(self.direct)
            .unwrap_or(Source::Host);
        cx.emit(SegmentedEvent::Changed(index));
        cx.emit(SegmentedSelected { index, source });
        Ok(Some(index))
    }

    fn key(&mut self, action: SegmentedAction, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        let view = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            route(&view, action, Source::Keyboard, window, cx)
        });
    }

    fn on_prev(&mut self, _: &SelectPrev, window: &mut Window, cx: &mut Context<Self>) {
        self.key(SegmentedAction::Previous, window, cx);
    }
    fn on_next(&mut self, _: &SelectNext, window: &mut Window, cx: &mut Context<Self>) {
        self.key(SegmentedAction::Next, window, cx);
    }
    fn on_first(&mut self, _: &SelectFirst, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(first) = step_enabled(&self.enabled(), None, true) {
            self.key(SegmentedAction::Select(first), window, cx);
        }
    }
    fn on_last(&mut self, _: &SelectLast, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(last) = step_enabled(&self.enabled(), None, false) {
            self.key(SegmentedAction::Select(last), window, cx);
        }
    }

    /// Shape the labels with the font they render in (prepaint, inside the control's text
    /// style), once per change of items, size or font.
    fn measure(&mut self, window: &mut Window) {
        let style = window.text_style();
        let font_size = self.resolved.font_size();
        let key = (
            self.items_version,
            self.resolved,
            style.font_family.clone(),
            font_size,
        );
        if self.measured.key.as_ref() == Some(&key) {
            return;
        }
        let font = style.font();
        self.measured.widths.clear();
        let size = self.resolved;
        for item in &self.items {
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
        self.measure(window);
        let mut again = false;
        if self.overflow == SegmentedOverflow::Scroll {
            if self.reveal {
                self.reveal = false;
                let seg = self
                    .selected
                    .and_then(|i| self.layout.borrow().segments.get(i).copied());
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
        let target = self.selected.and_then(|selected| {
            let visible =
                self.overflow != SegmentedOverflow::Menu || self.row.split().is_visible(selected);
            visible
                .then(|| {
                    indicator_rect(
                        &self.layout.borrow().segments,
                        (f32::from(container.origin.x), f32::from(container.origin.y)),
                        selected,
                    )
                })
                .flatten()
        });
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
        if !self.laid_out {
            self.laid_out = true;
            self.indicator.jump(target);
            true
        } else {
            self.indicator.set(target, cx) || again
        }
    }

    /// Whether the scroll viewport has more content to the left and right.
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
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        let selected = self.selected.filter(|i| *i < self.items.len());
        ControlSnapshot {
            value: selected.map(|i| Value::Num(i as f64)),
            selected: (!self.items.is_empty()).then(|| Rc::from(selected.as_slice())),
            disabled: Some(self.disabled),
            label: selected
                .and_then(|i| self.items.get(i))
                .map(|item| Rc::from(item.label.as_ref())),
            ..Default::default()
        }
    }
}

impl Drive for SegmentedControl {
    type Action = SegmentedAction;
    type Output = ();
    fn decode(action: &Action) -> Result<SegmentedAction, ActionError> {
        match action.name.as_ref() {
            names::NEXT => Ok(SegmentedAction::Next),
            names::PREVIOUS => Ok(SegmentedAction::Previous),
            names::SELECT => match &action.payload {
                Value::Num(n) if *n >= 0. && n.fract() == 0. && n.is_finite() => {
                    Ok(SegmentedAction::Select(*n as usize))
                }
                _ => Err(ActionError::Invalid("select expects an index or a label")),
            },
            _ => Err(ActionError::Unsupported),
        }
    }
    fn decode_for(&self, action: &Action) -> Result<SegmentedAction, ActionError> {
        if action.name.as_ref() == names::SELECT
            && let Some(label) = action.payload.as_str()
        {
            return self
                .items
                .iter()
                .position(|item| item.label.as_ref() == label)
                .map(SegmentedAction::Select)
                .ok_or(ActionError::Invalid("no segment with that label"));
        }
        Self::decode(action)
    }
    fn apply(
        &mut self,
        action: SegmentedAction,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), ActionError> {
        self.perform(action, cx).map(|_| ())
    }
}

impl Render for SegmentedControl {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.mount(window, cx);
        let s = surfaces(cx);
        let size = self
            .size
            .unwrap_or(guiraffe_core::StyleContext::current().control_size);
        self.resolved = size;
        let mode = self.overflow;
        let pad = metrics::track_pad(size);
        let seg_h = segment_height(size);
        let r = radius(None, cx);
        let ((left, top), (width, height)) = self.indicator.sample(window, cx);
        {
            let mut l = self.layout.borrow_mut();
            l.segments.resize(self.items.len(), SegmentBox::default());
        }
        let selected = self.selected;
        let disabled = self.disabled;
        let theme = GuiraffeTheme::global(cx);
        let ring = theme
            .state(StateKind::FocusRing, Variant::Default, None)
            .border;
        let off = theme.state(StateKind::Disabled, Variant::Default, None);
        let quiet = theme.press_colors(Variant::Subtle, Some(ColorName::Gray));
        let (chip, chip_text) = segment_selection(theme);
        let tab = !disabled && guiraffe_core::tab_stop(self.focusable);
        let ring_on = guiraffe_core::ring_visible(&self.focus, window);
        let count = self.items.len();
        let entity = cx.entity();
        let view = cx.weak_entity();
        let track = if disabled { off.background } else { s.track };
        self.edges = if mode == SegmentedOverflow::Scroll {
            self.scroll_edges()
        } else {
            (false, false)
        };
        let indicator = (self.laid_out && self.shown && !self.items.is_empty()).then(|| {
            div()
                .debug_selector(|| "segment-indicator".into())
                .absolute()
                .top(px(top))
                .left(px(left))
                .w(px(width))
                .h(px(height))
                .rounded(r)
                .bg(hsla(chip))
                .shadow(shadows(Size::Xs, cx))
        });
        let segments = self.items.iter().enumerate().map(|(i, item)| {
            let layout = self.layout.clone();
            let on = selected == Some(i);
            let view = view.clone();
            let label = &item.label;
            let off_seg = disabled || item.disabled;
            let shows_label = item.shows_label();
            div()
                .id(("segment", i))
                .a11y_disabled(off_seg)
                .test_support()
                .role(Role::RadioButton)
                .aria_label(label.clone())
                .aria_selected(on)
                .aria_toggled(if on {
                    gpui_kit::Toggled::True
                } else {
                    gpui_kit::Toggled::False
                })
                .aria_position_in_set(i + 1)
                .aria_size_of_set(count)
                .relative()
                .map(|el| match mode {
                    SegmentedOverflow::Clip => el.flex_1(),
                    SegmentedOverflow::Wrap => el.flex_grow(1.).flex_shrink_0(),
                    SegmentedOverflow::Scroll | SegmentedOverflow::Menu => el.flex_shrink_0(),
                })
                .whitespace_nowrap()
                .px(px(segment_pad_x(!shows_label, size)))
                .when(item.icon.is_some() && shows_label, |el| {
                    el.gap(px(segment_icon_gap(size)))
                })
                .h(px(seg_h))
                .flex()
                .items_center()
                .justify_center()
                .rounded(r)
                .text_size(px(size.font_size()))
                .map(|el| {
                    if off_seg {
                        el.cursor_not_allowed().text_color(hsla(off.foreground))
                    } else {
                        let (hover, pressed) = (quiet.hover.background, quiet.pressed);
                        el.cursor_pointer()
                            .text_color(hsla(if on { chip_text } else { s.dimmed }))
                            // The selected segment sits on the raised indicator: no tint.
                            .when(!on, |el| {
                                el.hover(move |st| st.text_color(hsla(s.text)).bg(hsla(hover)))
                                    .active(move |st| st.bg(hsla(pressed.background)))
                            })
                    }
                })
                .when_some(item.icon.clone(), |el, path| {
                    el.child(Icon::empty().path(path).size(px(size.icon_size())))
                })
                .when(shows_label, |el| el.child(label.clone()))
                .when_some(item.tooltip_text(), |el, tip| {
                    el.aria_description(tip.clone()).tooltip(move |window, cx| {
                        let inner = Tooltip::new(tip.clone()).build(window, cx);
                        cx.new(|_| SegmentTooltip(inner)).into()
                    })
                })
                .child(
                    canvas(
                        move |bounds, _, _| {
                            if let Some(slot) = layout.borrow_mut().segments.get_mut(i) {
                                *slot = SegmentBox {
                                    x: f32::from(bounds.origin.x),
                                    y: f32::from(bounds.origin.y),
                                    w: f32::from(bounds.size.width),
                                    h: f32::from(bounds.size.height),
                                };
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
                // A pointer press selects but never takes keyboard focus (§12.3).
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .when(!off_seg, |el| {
                    el.on_click(move |_, window, cx| {
                        route(
                            &view,
                            SegmentedAction::Select(i),
                            Source::Pointer,
                            window,
                            cx,
                        )
                    })
                })
        });
        // Prepaints after every segment, so the target is computed once per frame. Its
        // origin is the indicator's container (the scrolled content in Scroll mode).
        let sync = canvas(
            move |bounds, window, cx| {
                if entity.update(cx, |this, cx| this.sync(bounds, window, cx)) {
                    // Retargeting happens after render sampled the old spring. Notify
                    // on the next frame so paint-time invalidation cannot be consumed
                    // by this frame, and sample() can start driving the animation.
                    let id = entity.entity_id();
                    window.on_next_frame(move |_, cx| cx.notify(id));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let root = div()
            .id("segmented")
            .a11y_disabled(disabled)
            .test_support()
            .role(Role::RadioGroup)
            .track_focus(&self.focus.clone().tab_stop(tab))
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::on_prev))
            .on_action(cx.listener(Self::on_next))
            .on_action(cx.listener(Self::on_first))
            .on_action(cx.listener(Self::on_last))
            .relative()
            .flex()
            .min_w_0()
            .p(px(pad))
            .rounded(r)
            .bg(hsla(track))
            .when(self.full_width, |el| el.w_full());
        let root = match mode {
            SegmentedOverflow::Clip => root
                .overflow_hidden()
                .children(indicator)
                .children(segments)
                .child(sync),
            SegmentedOverflow::Wrap => root
                .flex_wrap()
                .children(indicator)
                .children(segments)
                .child(sync),
            SegmentedOverflow::Menu => {
                let state = self.row.clone();
                let items: Rc<[SegmentedItem]> = self.items.iter().cloned().collect();
                let menu_view = view.clone();
                let more = more_button(
                    more_button_id("segmented"),
                    "More options",
                    size,
                    false,
                    Some(seg_h),
                    move |mut menu, _, _| {
                        for i in state.split().hidden() {
                            let Some(item) = items.get(i) else {
                                continue;
                            };
                            let view = menu_view.clone();
                            let mut entry = PopupMenuItem::new(item.label.clone())
                                .checked(selected == Some(i))
                                .disabled(disabled || item.disabled);
                            if let Some(path) = item.icon.clone() {
                                entry = entry.icon(Icon::empty().path(path));
                            }
                            menu = menu.item(entry.on_click(move |_, window, cx| {
                                route(
                                    &view,
                                    SegmentedAction::Select(i),
                                    Source::Pointer,
                                    window,
                                    cx,
                                )
                            }));
                        }
                        menu
                    },
                );
                root.children(indicator)
                    .child(
                        OverflowRow::new(&self.row)
                            .fill(self.full_width)
                            .pins([selected, None])
                            .items(segments)
                            .more(more)
                            .flex_1()
                            .min_w_0()
                            .items_center(),
                    )
                    .child(sync)
            }
            SegmentedOverflow::Scroll => {
                let (more_left, more_right) = self.edges;
                let fade = seg_h;
                let clear = hsla(track).opacity(0.);
                let arrow = |side: &'static str, icon: IconName, direction: f32| {
                    let view = view.clone();
                    Button::new(SharedString::new_static(side))
                        .ghost()
                        .icon(icon)
                        .xsmall()
                        .tab_stop(false)
                        .accessibility_label(if direction > 0. {
                            "Scroll left"
                        } else {
                            "Scroll right"
                        })
                        .w(px(seg_h))
                        .h(px(seg_h))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(move |_, _, cx| {
                            if let Some(this) = view.upgrade() {
                                this.update(cx, |this, cx| this.scroll_by(direction, cx));
                            }
                        })
                };
                root.child(
                    div()
                        .id("segmented-scroll")
                        .test_support()
                        .relative()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .overflow_x_scroll()
                        .track_scroll(&self.scroll)
                        .children(indicator)
                        .children(segments)
                        .child(sync),
                )
                .when(more_left, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(pad))
                            .left(px(pad))
                            .h(px(seg_h))
                            .w(px(fade * 1.5))
                            // The arrows sit over the edge segments: presses stop here.
                            .occlude()
                            .flex()
                            .items_center()
                            .bg(linear_gradient(
                                90.,
                                linear_color_stop(hsla(track), 0.6),
                                linear_color_stop(clear, 1.),
                            ))
                            .child(arrow("segmented-scroll-left", IconName::ChevronLeft, 1.)),
                    )
                })
                .when(more_right, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(pad))
                            .right(px(pad))
                            .h(px(seg_h))
                            .w(px(fade * 1.5))
                            // The arrows sit over the edge segments: presses stop here.
                            .occlude()
                            .flex()
                            .items_center()
                            .justify_end()
                            .bg(linear_gradient(
                                270.,
                                linear_color_stop(hsla(track), 0.6),
                                linear_color_stop(clear, 1.),
                            ))
                            .child(arrow("segmented-scroll-right", IconName::ChevronRight, -1.)),
                    )
                })
            }
        };
        // Last: the ring paints over the segments, outside the box (§12.2).
        guiraffe_core::focus_ring(root, ring_on, r, ring)
    }
}

/// Hosts the Kit tooltip under a stable debug selector, so tests can see it appear.
struct SegmentTooltip(gpui_kit::AnyView);

impl Render for SegmentTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "segment-tooltip".into())
            .child(self.0.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indicator_box_is_relative_to_the_container() {
        let segs = [(104.0, 50.0), (154.0, 70.0), (224.0, 40.0)];
        assert_eq!(indicator_box(&segs, 100.0, 0), Some((4.0, 50.0)));
        assert_eq!(indicator_box(&segs, 100.0, 2), Some((124.0, 40.0)));
        assert_eq!(indicator_box(&segs, 100.0, 3), None);
        assert_eq!(
            indicator_box(&[(0.0, 0.0)], 0.0, 0),
            None,
            "unmeasured segment"
        );
        assert_eq!(indicator_box(&[], 0.0, 0), None);
    }

    fn b(x: f32, y: f32, w: f32) -> SegmentBox {
        SegmentBox { x, y, w, h: 24. }
    }

    #[test]
    fn indicator_rect_follows_the_segment_in_every_mode() {
        // One row (Clip, Menu): only x moves.
        let row = [b(104., 4., 50.), b(154., 4., 70.)];
        assert_eq!(indicator_rect(&row, (100., 0.), 1), Some(b(54., 4., 70.)));
        // Wrapped: the second row's segment has its own y.
        let wrapped = [b(104., 4., 50.), b(104., 28., 70.)];
        assert_eq!(
            indicator_rect(&wrapped, (100., 0.), 1),
            Some(b(4., 28., 70.))
        );
        // Scrolled: the container's origin is the scrolled content's, left of the view.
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
        // One segment: never more than the segment itself.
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
        // View 100..200 at offset 0; max scroll 300.
        assert_eq!(
            reveal_offset((120., 30.), (100., 100.), 0., 300.),
            0.,
            "visible"
        );
        assert_eq!(
            reveal_offset((230., 30.), (100., 100.), 0., 300.),
            -60.,
            "right edge"
        );
        assert_eq!(
            reveal_offset((80., 30.), (100., 100.), -50., 300.),
            -30.,
            "left edge"
        );
        assert_eq!(
            reveal_offset((80., 150.), (100., 100.), -50., 300.),
            -30.,
            "too wide"
        );
        assert_eq!(
            reveal_offset((900., 30.), (100., 100.), 0., 300.),
            -300.,
            "clamped"
        );
    }

    #[test]
    fn steps_skip_disabled_segments_and_start_from_no_selection() {
        let on = [true, false, true, true, false];
        assert_eq!(step_enabled(&on, Some(0), true), Some(2), "skips 1");
        assert_eq!(step_enabled(&on, Some(2), false), Some(0), "skips 1 back");
        assert_eq!(
            step_enabled(&on, Some(3), true),
            None,
            "4 is disabled, no wrap"
        );
        assert_eq!(step_enabled(&on, Some(0), false), None);
        assert_eq!(step_enabled(&on, None, true), Some(0), "first enabled");
        assert_eq!(step_enabled(&on, None, false), Some(3), "last enabled");
        assert_eq!(step_enabled(&[false, true], None, true), Some(1));
        assert_eq!(step_enabled(&[], None, true), None);
        assert_eq!(step_enabled(&[false], None, false), None);
        // A stale index past the end steps back into range.
        assert_eq!(step_enabled(&on, Some(9), false), Some(3));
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
        // Icon only: square.
        assert_eq!(segment_width_for(None, true, size), h);
        assert!(segment_pad_x(true, size) <= sp);
        assert_eq!(segment_pad_x(false, size), sp);
        // Full widths feed the min width directly.
        let widths = [
            segment_width(30., size),
            segment_width_for(None, true, size),
        ];
        assert_eq!(
            segmented_min_width_of(SegmentedOverflow::Clip, &widths, size),
            widths[0] + widths[1] + 2. * metrics::track_pad(size)
        );
        assert_eq!(
            segmented_min_width(SegmentedOverflow::Wrap, &[30., 50.], size),
            segmented_min_width_of(
                SegmentedOverflow::Wrap,
                &[segment_width(30., size), segment_width(50., size)],
                size
            )
        );
    }

    #[test]
    fn items_tooltips_and_labels() {
        let text = SegmentedItem::from("Linear");
        assert!(text.shows_label());
        assert_eq!(text.tooltip_text(), None);
        let icon = SegmentedItem::new("Draw").icon(gpui_kit::assets::IconName::Plus);
        assert!(icon.shows_label(), "icon plus label");
        assert_eq!(
            SegmentedItem::new("Draw").icon(IconName::Plus).icon,
            icon.icon,
            "either kit IconName gives the same asset"
        );
        let only = icon.clone().icon_only();
        assert!(!only.shows_label());
        assert_eq!(
            only.tooltip_text().as_deref(),
            Some("Draw"),
            "label as tooltip"
        );
        let tip = only.tooltip("Draw (P)");
        assert_eq!(tip.tooltip_text().as_deref(), Some("Draw (P)"));
        // icon_only without an icon still shows the label.
        assert!(SegmentedItem::new("X").icon_only().shows_label());
        assert!(SegmentedItem::new("E").disabled(true).disabled);
    }

    #[test]
    fn erased_actions_decode() {
        for a in [
            SegmentedAction::Select(3),
            SegmentedAction::Next,
            SegmentedAction::Previous,
        ] {
            assert_eq!(SegmentedControl::decode(&a.to_action()), Ok(a));
        }
        let bad = Action {
            name: names::SELECT.into(),
            payload: Value::Num(-1.),
        };
        assert!(SegmentedControl::decode(&bad).is_err());
    }
}

pub(crate) mod document;
