//! SegmentedControl: a Control (state entity + element) whose active indicator slides with
//! a spring. Only the control's own entity re-renders while it animates (conventions §6.5).
//!
//! Interaction (API conventions §12): a pointer press selects without taking keyboard focus; the
//! control is a tab stop only inside [`guiraffe_core::focus_scope`] or when opted in with
//! [`SegmentedControl::set_focusable`], and then ←/→/Home/End move the selection and a
//! focus-visible ring is drawn. AccessKit: `RadioGroup` of `RadioButton`s with selected state.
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
        IconName, Sizable,
        button::{Button, ButtonVariants},
        menu::PopupMenuItem,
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
    if theme.selected.is_none() {
        let s = theme.surfaces();
        return (s.raised, s.text);
    }
    let sel = theme.selected_colors(None);
    (sel.fill, sel.foreground)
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
    labels: Vec<f32>,
}

pub struct SegmentedControl {
    items: Vec<SharedString>,
    /// Bumped by [`SegmentedControl::set_items`], so the shaped widths are re-measured.
    items_version: u64,
    selected: usize,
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
/// labels of the given shaped widths: every segment for `Clip`, the widest segment for
/// `Wrap`, the widest plus the "…" button for `Menu` and the widest plus both arrows for
/// `Scroll`, never more than all segments side by side. Includes the track's padding.
pub fn segmented_min_width(mode: SegmentedOverflow, labels: &[f32], size: Size) -> f32 {
    let pad = metrics::track_pad(size);
    let button = segment_height(size);
    let natural: f32 = labels.iter().map(|w| segment_width(*w, size)).sum();
    let widest = labels
        .iter()
        .map(|w| segment_width(*w, size))
        .fold(0., f32::max);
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
        items: impl IntoIterator<Item = impl Into<SharedString>>,
        cx: &mut App,
    ) -> Entity<Self> {
        let items: Vec<SharedString> = items.into_iter().map(Into::into).collect();
        cx.new(|cx| Self {
            items,
            items_version: 0,
            selected: 0,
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

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn items(&self) -> &[SharedString] {
        &self.items
    }

    pub fn overflow(&self) -> SegmentedOverflow {
        self.overflow
    }

    /// Replace the items, keeping the selection in range.
    pub fn set_items(
        &mut self,
        items: impl IntoIterator<Item = impl Into<SharedString>>,
        cx: &mut Context<Self>,
    ) {
        self.items = items.into_iter().map(Into::into).collect();
        self.items_version = self.items_version.wrapping_add(1);
        self.selected = self.selected.min(self.items.len().saturating_sub(1));
        self.laid_out = false;
        cx.notify();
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

    /// The measured minimum width in the current mode ([`segmented_min_width`]), from the
    /// labels as shaped at the last frame; `None` before the first frame. Cached: it is
    /// re-measured only when the items, the size or the font change.
    pub fn min_width(&self) -> Option<f32> {
        self.measured
            .key
            .as_ref()
            .map(|_| segmented_min_width(self.overflow, &self.measured.labels, self.resolved))
    }

    /// The width with every segment side by side (the `Clip` minimum).
    pub fn natural_width(&self) -> Option<f32> {
        self.measured.key.as_ref().map(|_| {
            segmented_min_width(
                SegmentedOverflow::Clip,
                &self.measured.labels,
                self.resolved,
            )
        })
    }

    /// Select segment `index` (clamped). Emits [`SegmentedEvent::Changed`] only on change,
    /// as in 0.2; prefer [`SegmentedControl::set_selected`] for host writes.
    pub fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.set_index(index, cx) {
            cx.emit(SegmentedEvent::Changed(self.selected));
        }
    }

    /// Host write: select segment `index` (clamped) without emitting anything.
    pub fn set_selected(&mut self, index: usize, cx: &mut Context<Self>) {
        self.set_index(index, cx);
    }

    fn set_index(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        if self.items.is_empty() {
            return false;
        }
        let index = index.min(self.items.len() - 1);
        if index == self.selected {
            return false;
        }
        self.selected = index;
        self.reveal = true;
        cx.notify(); // the indicator target is resolved from layout on the next prepaint
        true
    }

    /// Apply a user action: emits [`SegmentedEvent::Changed`] and [`SegmentedSelected`] on
    /// a change. Returns the new index, or `None` when nothing changed.
    pub fn perform(
        &mut self,
        action: SegmentedAction,
        cx: &mut Context<Self>,
    ) -> Result<Option<usize>, ActionError> {
        if self.disabled {
            return Err(ActionError::Disabled);
        }
        let last = self.items.len().saturating_sub(1);
        let index = match action {
            SegmentedAction::Select(i) if i <= last && !self.items.is_empty() => i,
            SegmentedAction::Select(_) => return Err(ActionError::Invalid("segment index")),
            SegmentedAction::Next => (self.selected + 1).min(last),
            SegmentedAction::Previous => self.selected.saturating_sub(1),
        };
        if !self.set_index(index, cx) {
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
        self.key(SegmentedAction::Select(0), window, cx);
    }
    fn on_last(&mut self, _: &SelectLast, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.items.len().saturating_sub(1);
        self.key(SegmentedAction::Select(last), window, cx);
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
        self.measured.labels.clear();
        for label in &self.items {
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
            self.measured.labels.push(f32::from(line.width).ceil());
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
                let seg = self.layout.borrow().segments.get(self.selected).copied();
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
        let visible =
            self.overflow != SegmentedOverflow::Menu || self.row.split().is_visible(self.selected);
        let target = if visible {
            indicator_rect(
                &self.layout.borrow().segments,
                (f32::from(container.origin.x), f32::from(container.origin.y)),
                self.selected,
            )
        } else {
            None
        };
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
        let has = !self.items.is_empty();
        ControlSnapshot {
            value: has.then(|| Value::Num(self.selected as f64)),
            selected: has.then(|| Rc::from([self.selected].as_slice())),
            disabled: Some(self.disabled),
            label: self.items.get(self.selected).map(|l| Rc::from(l.as_ref())),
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
                .position(|l| l.as_ref() == label)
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
        let segments = self.items.iter().enumerate().map(|(i, label)| {
            let layout = self.layout.clone();
            let on = i == selected;
            let view = view.clone();
            div()
                .id(("segment", i))
                .a11y_disabled(disabled)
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
                .px(px(size.spacing()))
                .h(px(seg_h))
                .flex()
                .items_center()
                .justify_center()
                .rounded(r)
                .text_size(px(size.font_size()))
                .map(|el| {
                    if disabled {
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
                .child(label.clone())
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
                .when(!disabled, |el| {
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
                let items: Rc<[SharedString]> = self.items.iter().cloned().collect();
                let menu_view = view.clone();
                let more = more_button(
                    more_button_id("segmented"),
                    "More options",
                    size,
                    false,
                    Some(seg_h),
                    move |mut menu, _, _| {
                        for i in state.split().hidden() {
                            let Some(label) = items.get(i).cloned() else {
                                continue;
                            };
                            let view = menu_view.clone();
                            menu = menu.item(
                                PopupMenuItem::new(label)
                                    .checked(i == selected)
                                    .disabled(disabled)
                                    .on_click(move |_, window, cx| {
                                        route(
                                            &view,
                                            SegmentedAction::Select(i),
                                            Source::Pointer,
                                            window,
                                            cx,
                                        )
                                    }),
                            );
                        }
                        menu
                    },
                );
                root.children(indicator)
                    .child(
                        OverflowRow::new(&self.row)
                            .fill(self.full_width)
                            .pins([Some(selected), None])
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
