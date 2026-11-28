//! Overflow rows: a row (or column) of tabs, segments or toolbar buttons that moves what
//! doesn't fit into a trailing "…" menu instead of drawing half-visible items.
//!
//! The rule ([`overflow_split`]) is pure: the first item that does not fully fit, and
//! every item after it, go to the menu. Pinned items (the selected one, the one with
//! keyboard focus) are swapped into the row when they would be hidden. Nothing is ever
//! drawn outside the row's bounds.
//!
//! [`OverflowRow`] is the element. It lays out every item at its natural size, so the
//! measurement is the layout engine's own (it caches unchanged nodes), then prepaints and
//! paints only the items that fit, moving a swapped-in item next to the last visible one
//! and the "…" button after it. The split is kept in an [`OverflowState`] the owner holds;
//! a resize changes only what is painted, so it re-renders nothing. The owner's menu reads
//! the hidden items from the state when it opens.
//!
//! Hidden items stay what they were: a tab, a segment or a host control registered on the
//! [`ActionBus`] keeps its control id, so `select`, commands and shortcuts still reach it.
//!
//! [`Tabs`](crate::tabs::Tabs), [`SegmentedControl`](crate::SegmentedControl) in
//! [`SegmentedOverflow::Menu`](crate::segmented::SegmentedOverflow::Menu) mode and
//! [`OverflowToolbar`] use it.

use std::{cell::RefCell, rc::Rc};

use gpui_kit::{
    AnyElement, App, Axis, Bounds, ContentMask, Context, Element, ElementId, GlobalElementId,
    InspectorElementId, InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels, Point,
    Refineable, RenderOnce, SharedString, Style, StyleRefinement, Styled, Window,
    component::{
        IconName, Selectable, Sizable, Size as KitSize,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use guiraffe_core::{
    Size,
    protocol::{Action, ActionBus, ControlId, Source, names},
    widget_value::Value,
};

/// How many items can be pinned into the row at once.
pub const MAX_PINS: usize = 2;

/// Layout rounding tolerance: an item that overshoots by less than half a pixel still fits
/// (laid-out widths are snapped, so a content-sized row can sum a hair over its width).
const EPSILON: f32 = 0.5;

/// Which items of a row are shown: a leading run (`0..prefix`) plus up to [`MAX_PINS`]
/// pinned items after it, in index order. Everything else is in the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OverflowSplit {
    len: usize,
    prefix: usize,
    pinned: [usize; MAX_PINS],
    pinned_len: usize,
}

impl OverflowSplit {
    /// Every one of `len` items visible.
    pub fn all(len: usize) -> Self {
        Self {
            len,
            prefix: len,
            ..Self::default()
        }
    }

    /// The number of items.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The leading items shown in place: `0..prefix`.
    pub fn prefix(&self) -> usize {
        self.prefix
    }

    /// Items swapped in after the prefix, ascending.
    pub fn pinned(&self) -> &[usize] {
        self.pinned.get(..self.pinned_len).unwrap_or_default()
    }

    /// Whether any item is in the menu (the "…" button is shown).
    pub fn overflows(&self) -> bool {
        self.visible_count() < self.len
    }

    pub fn visible_count(&self) -> usize {
        self.prefix + self.pinned_len
    }

    pub fn hidden_count(&self) -> usize {
        self.len - self.visible_count()
    }

    pub fn is_visible(&self, index: usize) -> bool {
        index < self.prefix || (index < self.len && self.pinned().contains(&index))
    }

    /// Visible items in row order.
    pub fn visible(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.prefix).chain(self.pinned().iter().copied())
    }

    /// Hidden items in order (the menu's contents).
    pub fn hidden(&self) -> impl Iterator<Item = usize> + '_ {
        (self.prefix..self.len).filter(|i| !self.pinned().contains(i))
    }
}

fn sane(v: f32) -> f32 {
    if v.is_finite() { v.max(0.) } else { 0. }
}

/// Split a row of items with main-axis `widths` separated by `gap` into what fits in
/// `available` and what goes to the "…" menu (`more` wide, also `gap` from the last item).
///
/// When every item fits, everything is shown and there is no button. Otherwise the first
/// item that does not fully fit before the button, and every item after it, are hidden.
/// `pins` (in priority order; at most [`MAX_PINS`] count) are swapped in when hidden,
/// dropping items off the end of the leading run until they fit. A pin that cannot fit
/// even alone is dropped, lowest priority first. Bad values (NaN, negative) count as 0.
pub fn overflow_split(
    widths: &[f32],
    gap: f32,
    available: f32,
    more: f32,
    pins: &[usize],
) -> OverflowSplit {
    let len = widths.len();
    let gap = sane(gap);
    let available = if available == f32::INFINITY {
        f32::MAX
    } else {
        sane(available)
    };
    let width = |i: usize| widths.get(i).copied().map_or(0., sane);
    let total: f32 =
        widths.iter().copied().map(sane).sum::<f32>() + gap * len.saturating_sub(1) as f32;
    if len == 0 || total <= available + EPSILON {
        return OverflowSplit::all(len);
    }
    let budget = available - sane(more) - gap;
    let mut pinned = [0; MAX_PINS];
    let mut count = 0;
    for &i in pins {
        if count < MAX_PINS && i < len && !pinned[..count].contains(&i) {
            pinned[count] = i;
            count += 1;
        }
    }
    // The leading run that fits before the button.
    let (mut lead, mut lead_width) = (0, 0.);
    for i in 0..len {
        let add = width(i) + if i > 0 { gap } else { 0. };
        if lead_width + add > budget + EPSILON {
            break;
        }
        lead_width += add;
        lead = i + 1;
    }
    let lead_sum: f32 = (0..lead).map(width).sum();
    for active in (0..=count).rev() {
        let pins = &pinned[..active];
        let mut sum = lead_sum;
        for k in (0..=lead).rev() {
            if k < lead {
                sum -= width(k);
            }
            let mut shown = k;
            let mut need = sum;
            for &i in pins {
                if i >= k {
                    shown += 1;
                    need += width(i);
                }
            }
            need += gap * shown.saturating_sub(1) as f32;
            if shown == 0 || need <= budget + EPSILON {
                let mut split = OverflowSplit {
                    len,
                    prefix: k,
                    ..OverflowSplit::default()
                };
                for &i in pins {
                    if i >= k {
                        split.pinned[split.pinned_len] = i;
                        split.pinned_len += 1;
                    }
                }
                split.pinned[..split.pinned_len].sort_unstable();
                return split;
            }
        }
    }
    OverflowSplit {
        len,
        ..OverflowSplit::default()
    }
}

#[derive(Default)]
struct Shared {
    split: OverflowSplit,
    /// Reused per frame: no allocation on an unchanged repaint.
    widths: Vec<f32>,
    /// Each item's laid-out start along the axis, relative to the row.
    starts: Vec<f32>,
    ids: Vec<LayoutId>,
    /// Bumped whenever the split changes.
    version: u64,
}

/// The split an [`OverflowRow`] last painted, kept by the row's owner across frames.
/// Cloning shares it.
#[derive(Clone, Default)]
pub struct OverflowState(Rc<RefCell<Shared>>);

impl std::fmt::Debug for OverflowState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("OverflowState").field(&self.split()).finish()
    }
}

impl OverflowState {
    pub fn new() -> Self {
        Self::default()
    }

    /// The split of the last painted frame (everything visible before the first).
    pub fn split(&self) -> OverflowSplit {
        self.0.borrow().split
    }

    /// Changes whenever the split does.
    pub fn version(&self) -> u64 {
        self.0.borrow().version
    }
}

/// A row (or, on [`Axis::Vertical`], a column) that shows the items that fit and a
/// trailing "…" element for the rest. See the [module docs](self).
///
/// Items are laid out at their natural size (they never shrink); a row filling its parent
/// can let them grow with [`OverflowRow::fill`]. The row clips to its bounds and has no
/// padding of its own: pad a wrapper.
pub struct OverflowRow {
    state: OverflowState,
    axis: Axis,
    gap: f32,
    fill: bool,
    pins: [Option<usize>; MAX_PINS],
    style: StyleRefinement,
    items: Vec<AnyElement>,
    more: Option<AnyElement>,
}

impl OverflowRow {
    pub fn new(state: &OverflowState) -> Self {
        let mut row = Self {
            state: state.clone(),
            axis: Axis::Horizontal,
            gap: 0.,
            fill: false,
            pins: [None; MAX_PINS],
            style: StyleRefinement::default(),
            items: Vec::new(),
            more: None,
        };
        row.style
            .refine(&StyleRefinement::default().flex().overflow_hidden());
        row
    }

    /// Stack the items top to bottom (a vertical tab strip).
    pub fn axis(mut self, axis: Axis) -> Self {
        self.axis = axis;
        self
    }

    /// The gap between items, in pixels.
    pub fn spacing(mut self, gap: f32) -> Self {
        self.gap = sane(gap);
        self
    }

    /// Let items grow to fill the row when everything fits.
    pub fn fill(mut self, fill: bool) -> Self {
        self.fill = fill;
        self
    }

    /// Keep these items visible (in priority order), swapping them in when they would be
    /// hidden: typically the selected item, then the one with keyboard focus.
    pub fn pins(mut self, pins: [Option<usize>; MAX_PINS]) -> Self {
        self.pins = pins;
        self
    }

    pub fn item(mut self, item: impl IntoElement) -> Self {
        self.items.push(item.into_any_element());
        self
    }

    pub fn items<E: IntoElement>(mut self, items: impl IntoIterator<Item = E>) -> Self {
        self.items
            .extend(items.into_iter().map(IntoElement::into_any_element));
        self
    }

    /// The element shown after the visible items when some are hidden; typically
    /// [`more_button`].
    pub fn more(mut self, more: impl IntoElement) -> Self {
        self.more = Some(more.into_any_element());
        self
    }

    fn main(&self, size: gpui_kit::Size<Pixels>) -> f32 {
        f32::from(match self.axis {
            Axis::Horizontal => size.width,
            Axis::Vertical => size.height,
        })
    }

    fn start(&self, b: Bounds<Pixels>) -> f32 {
        f32::from(match self.axis {
            Axis::Horizontal => b.origin.x,
            Axis::Vertical => b.origin.y,
        })
    }
}

impl Styled for OverflowRow {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl IntoElement for OverflowRow {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

/// Item and button layout ids for one frame live in the shared buffers; the prepaint
/// state is the split painted this frame.
impl Element for OverflowRow {
    type RequestLayoutState = ();
    type PrepaintState = OverflowSplit;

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
        // Items never shrink, so their laid-out size is their natural size; the button is
        // absolute, so it adds nothing to the row's own size.
        let fill = self.fill;
        let vertical = self.axis == Axis::Vertical;
        for item in &mut self.items {
            let slot = std::mem::replace(item, gpui_kit::Empty.into_any_element());
            *item = div()
                .flex_shrink_0()
                .when(fill, |d| d.flex_grow(1.))
                .child(slot)
                .into_any_element();
        }
        if let Some(more) = self.more.take() {
            self.more = Some(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .flex()
                    .map(|d| {
                        if vertical {
                            d.right_0().justify_center()
                        } else {
                            d.bottom_0().items_center()
                        }
                    })
                    .child(more)
                    .into_any_element(),
            );
        }
        let mut ids = std::mem::take(&mut self.state.0.borrow_mut().ids);
        ids.clear();
        for item in &mut self.items {
            ids.push(item.request_layout(window, cx));
        }
        if let Some(more) = &mut self.more {
            ids.push(more.request_layout(window, cx));
        }
        let mut style = Style::default();
        style.refine(&self.style);
        style.flex_direction = if vertical {
            gpui_kit::FlexDirection::Column
        } else {
            gpui_kit::FlexDirection::Row
        };
        style.gap = gpui_kit::Size {
            width: px(self.gap).into(),
            height: px(self.gap).into(),
        };
        let layout = window.request_layout(style, ids.iter().copied(), cx);
        self.state.0.borrow_mut().ids = ids;
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> OverflowSplit {
        let count = self.items.len();
        let origin = self.start(bounds);
        let split = {
            let mut shared = self.state.0.borrow_mut();
            let Shared {
                widths,
                starts,
                ids,
                ..
            } = &mut *shared;
            widths.clear();
            starts.clear();
            let mut more = 0.;
            for (i, id) in ids.iter().enumerate() {
                let b = window.layout_bounds(*id);
                if i < count {
                    widths.push(self.main(b.size));
                    starts.push(self.start(b) - origin);
                } else {
                    more = self.main(b.size);
                }
            }
            let mut pins = [0; MAX_PINS];
            let mut n = 0;
            for pin in self.pins.iter().flatten() {
                pins[n] = *pin;
                n += 1;
            }
            let available = self.main(bounds.size);
            // The laid-out end decides "everything fits": snapped widths plus gaps can sum
            // a pixel over a row that the layout fit exactly.
            let end = starts.last().zip(widths.last()).map_or(0., |(s, w)| s + w);
            let split = if end <= available + EPSILON {
                OverflowSplit::all(widths.len())
            } else {
                overflow_split(widths, self.gap, available, more, &pins[..n])
            };
            if split != shared.split {
                shared.split = split;
                shared.version = shared.version.wrapping_add(1);
            }
            split
        };
        let gap = self.gap;
        let axis = self.axis;
        let along = move |v: f32| match axis {
            Axis::Horizontal => Point::new(px(v), px(0.)),
            Axis::Vertical => Point::new(px(0.), px(v)),
        };
        let state = self.state.clone();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            // Where the next shown item starts, relative to the row.
            let mut cursor = 0.;
            let mut shown = 0;
            for (i, item) in self.items.iter_mut().enumerate() {
                if !split.is_visible(i) {
                    continue;
                }
                let (natural, width) = {
                    let shared = state.0.borrow();
                    (
                        shared.starts.get(i).copied().unwrap_or(cursor),
                        shared.widths.get(i).copied().unwrap_or(0.),
                    )
                };
                if shown > 0 {
                    cursor += gap;
                }
                if (natural - cursor).abs() < EPSILON {
                    item.prepaint(window, cx);
                } else {
                    // A pinned item moves next to the last shown one.
                    window.with_element_offset(along(cursor - natural), |window| {
                        item.prepaint(window, cx)
                    });
                }
                cursor += width;
                shown += 1;
            }
            if split.overflows()
                && let Some(more) = &mut self.more
            {
                if shown > 0 {
                    cursor += gap;
                }
                window.with_element_offset(along(cursor), |window| more.prepaint(window, cx));
            }
        });
        split
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        split: &mut OverflowSplit,
        window: &mut Window,
        cx: &mut App,
    ) {
        let split = *split;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (i, item) in self.items.iter_mut().enumerate() {
                if split.is_visible(i) {
                    item.paint(window, cx);
                }
            }
            if split.overflows()
                && let Some(more) = &mut self.more
            {
                more.paint(window, cx);
            }
        });
    }
}

/// The kit button size closest to a GUIraffe size.
fn kit_size(size: Size) -> KitSize {
    match size {
        Size::Xs => KitSize::XSmall,
        Size::Sm => KitSize::Small,
        _ => KitSize::Medium,
    }
}

/// Element id of the "…" button `base` (for tests: `more_button_id("tabs")`).
pub fn more_button_id(base: impl Into<SharedString>) -> ElementId {
    ElementId::Name(SharedString::from(format!("{}-more", base.into())))
}

/// A ghost "…" button opening a menu, which `menu` builds each time it opens (so it lists
/// what is hidden then). `label` is its accessible name and tooltip. The button is not a
/// Tab stop when `tab_stop` is false (a row whose items are reached with arrow keys), and a
/// `extent` × `extent` square when given (so a measured minimum width can include it).
/// A pointer press never takes keyboard focus.
pub fn more_button(
    id: ElementId,
    label: impl Into<SharedString>,
    size: Size,
    tab_stop: bool,
    extent: Option<f32>,
    menu: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> impl IntoElement {
    let label = label.into();
    Button::new(id)
        .ghost()
        .icon(IconName::Ellipsis)
        .with_size(kit_size(size))
        .tab_stop(tab_stop)
        .accessibility_label(label.clone())
        .tooltip(label)
        .selected(false)
        .when_some(extent, |b, e| b.w(px(e)).h(px(e)))
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| {
            window.prevent_default()
        })
        .dropdown_menu_with_anchor(gpui_kit::Anchor::TopRight, menu)
}

/// One toolbar entry: the element shown in the row, and how the menu shows and activates it
/// when it is hidden.
pub struct ToolbarItem {
    label: SharedString,
    icon: Option<IconName>,
    disabled: bool,
    element: AnyElement,
    activate: ToolbarActivate,
}

/// A menu activation callback, given the input source.
type Activate = Rc<dyn Fn(Source, &mut Window, &mut App)>;

enum ToolbarActivate {
    None,
    /// A control on the bus: the menu dispatches `activate` to it.
    Control(ControlId),
    Callback(Activate),
}

impl ToolbarItem {
    /// `element` is shown in the row; `label` names it in the menu.
    pub fn new(label: impl Into<SharedString>, element: impl IntoElement) -> Self {
        Self {
            label: label.into(),
            icon: None,
            disabled: false,
            element: element.into_any_element(),
            activate: ToolbarActivate::None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The menu activates the bus control `id` (an `activate` action, `Source::Pointer`),
    /// exactly as a script or shortcut would.
    pub fn control(mut self, id: ControlId) -> Self {
        self.activate = ToolbarActivate::Control(id);
        self
    }

    /// The menu calls `f` with the activation's source.
    pub fn on_activate(mut self, f: impl Fn(Source, &mut Window, &mut App) + 'static) -> Self {
        self.activate = ToolbarActivate::Callback(Rc::new(f));
        self
    }
}

#[derive(Clone)]
struct MenuEntry {
    label: SharedString,
    icon: Option<IconName>,
    disabled: bool,
    activate: Option<Activate>,
}

/// A toolbar row with overflow: buttons that don't fit move into a trailing "…" menu.
/// Its split lives in the window's element state under `id`, so it needs no owner.
#[derive(IntoElement)]
pub struct OverflowToolbar {
    id: ElementId,
    size: Size,
    gap: Option<f32>,
    items: Vec<ToolbarItem>,
    style: StyleRefinement,
}

impl OverflowToolbar {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            size: Size::Sm,
            gap: None,
            items: Vec::new(),
            style: StyleRefinement::default(),
        }
    }

    /// The "…" button's size (the items size themselves).
    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    /// The gap between items; the size's small gap by default.
    pub fn spacing(mut self, gap: f32) -> Self {
        self.gap = Some(gap);
        self
    }

    pub fn item(mut self, item: ToolbarItem) -> Self {
        self.items.push(item);
        self
    }

    pub fn items(mut self, items: impl IntoIterator<Item = ToolbarItem>) -> Self {
        self.items.extend(items);
        self
    }
}

impl Styled for OverflowToolbar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for OverflowToolbar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window
            .use_keyed_state(self.id.clone(), cx, |_, _| OverflowState::new())
            .read(cx)
            .clone();
        let gap = self
            .gap
            .unwrap_or_else(|| crate::style::metrics::gap(self.size));
        let mut elements = Vec::with_capacity(self.items.len());
        let mut entries = Vec::with_capacity(self.items.len());
        for item in self.items {
            let activate = match item.activate {
                ToolbarActivate::None => None,
                ToolbarActivate::Callback(f) => Some(f),
                ToolbarActivate::Control(id) => {
                    let f: Activate = Rc::new(move |source, window, cx| {
                        let action = Action {
                            name: names::ACTIVATE.into(),
                            payload: Value::Null,
                        };
                        ActionBus::dispatch(id, &action, source, window, cx).ok();
                    });
                    Some(f)
                }
            };
            entries.push(MenuEntry {
                label: item.label,
                icon: item.icon,
                disabled: item.disabled,
                activate,
            });
            elements.push(item.element);
        }
        let entries: Rc<[MenuEntry]> = entries.into();
        let menu_state = state.clone();
        let base = match &self.id {
            ElementId::Name(name) => name.clone(),
            other => SharedString::from(format!("{other:?}")),
        };
        let more = more_button(
            more_button_id(base),
            "More tools",
            self.size,
            true,
            None,
            move |mut menu, _, _| {
                for i in menu_state.split().hidden() {
                    let Some(entry) = entries.get(i) else {
                        continue;
                    };
                    let mut item = PopupMenuItem::new(entry.label.clone()).disabled(entry.disabled);
                    if let Some(icon) = entry.icon.clone() {
                        item = item.icon(icon);
                    }
                    if let Some(f) = entry.activate.clone() {
                        item = item.on_click(move |_, window, cx| f(Source::Pointer, window, cx));
                    }
                    menu = menu.item(item);
                }
                menu
            },
        );
        let mut row = OverflowRow::new(&state)
            .spacing(gap)
            .items(elements)
            .more(more)
            .items_center()
            .min_w_0();
        row.style.refine(&self.style);
        div().id(self.id).flex().min_w_0().child(row.flex_1())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vis(s: &OverflowSplit) -> Vec<usize> {
        s.visible().collect()
    }
    fn hid(s: &OverflowSplit) -> Vec<usize> {
        s.hidden().collect()
    }

    #[test]
    fn everything_fits() {
        let s = overflow_split(&[40., 50., 60.], 4., 158., 24., &[]);
        assert_eq!(s, OverflowSplit::all(3));
        assert!(!s.overflows());
        assert_eq!(hid(&s), Vec::<usize>::new());
        // Exactly the total (150 + 2 gaps) fits.
        assert!(!overflow_split(&[40., 50., 60.], 4., 158., 24., &[]).overflows());
    }

    #[test]
    fn the_first_item_that_does_not_fit_and_all_after_it_are_hidden() {
        // Budget 140 - 24 - 4 = 112: 40 + 4 + 50 = 94 fits, + 4 + 60 doesn't.
        let s = overflow_split(&[40., 50., 60., 10.], 4., 140., 24., &[]);
        assert_eq!(vis(&s), [0, 1]);
        assert_eq!(
            hid(&s),
            [2, 3],
            "the small last item goes too: no gaps in the run"
        );
        assert!(s.overflows());
        assert_eq!((s.visible_count(), s.hidden_count()), (2, 2));
    }

    #[test]
    fn a_hidden_selected_item_is_swapped_in() {
        let s = overflow_split(&[40., 50., 60., 30.], 4., 140., 24., &[3]);
        // 40 + 4 + 50 + 4 + 30 = 128 > 112, so 1 drops: 40 + 4 + 30 = 74.
        assert_eq!(vis(&s), [0, 3]);
        assert_eq!(hid(&s), [1, 2]);
        assert_eq!(s.pinned(), [3]);
        // A visible pin changes nothing.
        let s = overflow_split(&[40., 50., 60., 30.], 4., 140., 24., &[1]);
        assert_eq!(vis(&s), [0, 1]);
    }

    #[test]
    fn two_pins_keep_index_order_and_the_lower_priority_drops_first() {
        let w = [30., 30., 30., 30., 30., 30.];
        // Budget 100 - 20 - 0 = 80: two items lead; pins 5 and 4 replace them.
        let s = overflow_split(&w, 0., 100., 20., &[5, 4]);
        assert_eq!(vis(&s), [4, 5]);
        // Room for only one: the first pin wins.
        let s = overflow_split(&w, 0., 70., 20., &[5, 4]);
        assert_eq!(vis(&s), [5]);
        // Duplicates and out-of-range pins are ignored.
        let s = overflow_split(&w, 0., 70., 20., &[9, 5, 5]);
        assert_eq!(vis(&s), [5]);
    }

    #[test]
    fn zero_width_hides_everything() {
        let s = overflow_split(&[40., 50.], 4., 0., 24., &[1]);
        assert_eq!(vis(&s), Vec::<usize>::new());
        assert_eq!(hid(&s), [0, 1]);
        assert!(s.overflows());
    }

    #[test]
    fn one_item() {
        assert_eq!(
            overflow_split(&[40.], 4., 40., 24., &[0]),
            OverflowSplit::all(1)
        );
        let s = overflow_split(&[40.], 4., 39., 24., &[0]);
        assert_eq!(hid(&s), [0], "nothing half-visible, even the selected item");
        assert_eq!(overflow_split(&[], 4., 0., 24., &[]), OverflowSplit::all(0));
    }

    #[test]
    fn bad_values_are_clamped() {
        let s = overflow_split(&[f32::NAN, -5., 10.], f32::NAN, f32::INFINITY, 24., &[]);
        assert_eq!(s, OverflowSplit::all(3));
        let s = overflow_split(&[10., 10.], 0., f32::NAN, 24., &[]);
        assert_eq!(hid(&s), [0, 1]);
        assert!(!s.is_visible(7));
    }
}
