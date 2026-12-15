//! [`Strip`]: a row, column or ring of arbitrary controls. The general building block behind
//! toolbars, button groups, icon strips and radial menus, in any orientation.
//!
//! A strip takes [`StripItem`]s (any element, plus the label, icon and activation the
//! overflow menu uses for it, and optionally the focus handle arrow keys move to), a
//! [`StripLayout`], spacing and cross-axis [`StripAlign`]ment.
//!
//! - **Overflow** ([`Strip::overflow`], rows and columns): items that don't fit move into a
//!   trailing "…" menu, using the [`OverflowRow`] machinery. A hidden item that is a bus
//!   control stays on the bus.
//! - **Keyboard**: with focus inside an item that has a [`StripItem::focus`] handle, the
//!   arrows along the strip move focus to the previous/next focusable item (Left/Right in a
//!   row, Up/Down in a column, either pair around a ring); Home and End go to the first and
//!   last. Disabled and hidden items are skipped. The cross-axis arrows are left to the item
//!   (a slider in a toolbar keeps Up/Down). See [`strip_step`].
//! - **Ring** ([`StripLayout::Ring`]): items sit centred on a circle or arc in cells of a
//!   fixed size ([`Ring::cell`]), so placement needs no measuring. See [`ring_offsets`].
//!
//! ```
//! # use guiraffe_components::{Orientation, Ring, StripLayout};
//! let column = StripLayout::Line(Orientation::Vertical);
//! let pie = StripLayout::Ring(Ring { radius: 48., ..Ring::FULL });
//! # let _ = (column, pie);
//! ```

use std::rc::Rc;

use guiraffe_core::{
    Orientation, Size,
    protocol::{Action, ActionBus, ControlId, Source, names},
    widget_value::Value,
};
use guiraffe_gpui::{
    AnyElement, App, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Refineable, RenderOnce, SharedString, StyleRefinement, Styled, Window,
    component::{IconName, menu::PopupMenuItem},
    div,
    prelude::FluentBuilder as _,
    px,
};

use crate::{
    overflow::{OverflowRow, OverflowState, more_button, more_button_id},
    segmented::{Arrow, Step, arrow_step, step_enabled},
};

/// A circle or arc of items. Angles are in degrees, 0 pointing right; positive Y is down,
/// so with `clockwise` the items run clockwise on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ring {
    /// Distance from the centre to each item's centre, in pixels.
    pub radius: f32,
    /// The side of each item's square cell, in pixels.
    pub cell: f32,
    /// Where the first item sits.
    pub start_degrees: f32,
    /// The arc the items span: 360 for a full ring (items evenly spaced, the last one a step
    /// before the first), less for an arc (the first and last items on its ends).
    pub sweep_degrees: f32,
    pub clockwise: bool,
}

impl Ring {
    /// A full ring starting at the top, clockwise.
    pub const FULL: Ring = Ring {
        radius: 56.,
        cell: 32.,
        start_degrees: -90.,
        sweep_degrees: 360.,
        clockwise: true,
    };

    /// Whether the items go all the way round (arrow keys wrap).
    pub fn is_full(&self) -> bool {
        self.sweep_degrees.abs() >= 360. - f32::EPSILON
    }

    /// The side of the square the ring occupies.
    pub fn extent(&self) -> f32 {
        2. * sane(self.radius) + sane(self.cell)
    }
}

/// How a [`Strip`] arranges its items.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StripLayout {
    /// A row ([`Orientation::Horizontal`]) or column ([`Orientation::Vertical`]).
    Line(Orientation),
    /// A circle or arc.
    Ring(Ring),
}

impl Default for StripLayout {
    fn default() -> Self {
        Self::Line(Orientation::Horizontal)
    }
}

/// Where items sit across the strip (vertically in a row, horizontally in a column).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StripAlign {
    Start,
    #[default]
    Center,
    End,
    /// Items fill the strip's cross size.
    Stretch,
}

/// A key a strip handles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StripKey {
    Arrow(Arrow),
    Home,
    End,
}

impl StripKey {
    /// Parse a GPUI keystroke key name ("left", "home", ...).
    pub fn parse(key: &str) -> Option<Self> {
        Some(match key {
            "left" => Self::Arrow(Arrow::Left),
            "right" => Self::Arrow(Arrow::Right),
            "up" => Self::Arrow(Arrow::Up),
            "down" => Self::Arrow(Arrow::Down),
            "home" => Self::Home,
            "end" => Self::End,
            _ => return None,
        })
    }
}

/// The item `key` moves focus to from `current`, among the items where `enabled` is true.
///
/// In a line the arrows along it step (Left/Right in a row, Up/Down in a column) without
/// wrapping, and the cross-axis arrows return `None` so the item keeps them. On a ring,
/// Right and Down step to the next item, Left and Up to the previous one, wrapping on a full
/// ring. Home and End go to the first and last enabled item.
pub fn strip_step(
    layout: StripLayout,
    key: StripKey,
    current: Option<usize>,
    enabled: &[bool],
) -> Option<usize> {
    let step = match key {
        StripKey::Home => Step::First,
        StripKey::End => Step::Last,
        StripKey::Arrow(arrow) => match layout {
            StripLayout::Line(orientation) => arrow_step(arrow, orientation)?,
            StripLayout::Ring(_) => match arrow {
                Arrow::Right | Arrow::Down => Step::Next,
                Arrow::Left | Arrow::Up => Step::Previous,
            },
        },
    };
    let wraps = matches!(layout, StripLayout::Ring(ring) if ring.is_full());
    match step {
        Step::First => step_enabled(enabled, None, true),
        Step::Last => step_enabled(enabled, None, false),
        Step::Next | Step::Previous => {
            let forward = step == Step::Next;
            step_enabled(enabled, current, forward).or_else(|| {
                wraps
                    .then(|| step_enabled(enabled, None, forward))
                    .flatten()
            })
        }
    }
}

/// Each of `count` items' centre on `ring`, relative to the ring's centre (positive Y down).
pub fn ring_offsets(ring: Ring, count: usize) -> impl Iterator<Item = (f32, f32)> {
    let sweep = if ring.sweep_degrees.is_finite() {
        ring.sweep_degrees.to_radians()
    } else {
        0.
    };
    let steps = if ring.is_full() {
        count
    } else {
        count.saturating_sub(1)
    }
    .max(1) as f32;
    let direction = if ring.clockwise { 1. } else { -1. };
    let start = if ring.start_degrees.is_finite() {
        ring.start_degrees.to_radians()
    } else {
        0.
    };
    let radius = sane(ring.radius);
    (0..count).map(move |i| {
        let angle = start + direction * sweep * i as f32 / steps;
        (radius * angle.cos(), radius * angle.sin())
    })
}

fn sane(v: f32) -> f32 {
    if v.is_finite() { v.max(0.) } else { 0. }
}

/// A menu activation callback, given the input source.
type Activate = Rc<dyn Fn(Source, &mut Window, &mut App)>;

enum StripActivate {
    None,
    /// A control on the bus: the menu dispatches `activate` to it.
    Control(ControlId),
    Callback(Activate),
}

/// One strip entry: the element shown, how the overflow menu shows and activates it when it
/// is hidden, and the focus handle arrow keys move to.
pub struct StripItem {
    label: SharedString,
    icon: Option<IconName>,
    disabled: bool,
    focus: Option<FocusHandle>,
    element: AnyElement,
    activate: StripActivate,
}

impl StripItem {
    /// `element` is shown in the strip; `label` names it in the overflow menu.
    pub fn new(label: impl Into<SharedString>, element: impl IntoElement) -> Self {
        Self {
            label: label.into(),
            icon: None,
            disabled: false,
            focus: None,
            element: element.into_any_element(),
            activate: StripActivate::None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Disabled items are greyed in the menu and skipped by the arrow keys.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The handle arrow keys focus (the item's own control). Without one the item is
    /// skipped by the keys.
    pub fn focus(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    /// The menu activates the bus control `id` (an `activate` action, `Source::Pointer`),
    /// exactly as a script or shortcut would.
    pub fn control(mut self, id: ControlId) -> Self {
        self.activate = StripActivate::Control(id);
        self
    }

    /// The menu calls `f` with the activation's source.
    pub fn on_activate(mut self, f: impl Fn(Source, &mut Window, &mut App) + 'static) -> Self {
        self.activate = StripActivate::Callback(Rc::new(f));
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

/// A row, column or ring of controls. See the [module docs](self).
///
/// Its overflow split lives in the window's element state under `id`, so it needs no owner.
#[derive(IntoElement)]
pub struct Strip {
    id: ElementId,
    layout: StripLayout,
    align: StripAlign,
    size: Size,
    gap: Option<f32>,
    overflow: bool,
    items: Vec<StripItem>,
    style: StyleRefinement,
}

impl Strip {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            layout: StripLayout::default(),
            align: StripAlign::default(),
            size: Size::Sm,
            gap: None,
            overflow: false,
            items: Vec::new(),
            style: StyleRefinement::default(),
        }
    }

    /// A row or column: `.layout(StripLayout::Line(orientation))`.
    pub fn orientation(self, orientation: Orientation) -> Self {
        self.layout(StripLayout::Line(orientation))
    }

    pub fn layout(mut self, layout: StripLayout) -> Self {
        self.layout = layout;
        self
    }

    /// Cross-axis alignment of the items (rows and columns).
    pub fn align(mut self, align: StripAlign) -> Self {
        self.align = align;
        self
    }

    /// The "…" button's size and the default gap (items size themselves).
    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    /// The gap between items in a row or column; the size's small gap by default.
    pub fn spacing(mut self, gap: f32) -> Self {
        self.gap = Some(gap);
        self
    }

    /// Move items that don't fit into a trailing "…" menu (rows and columns; a ring always
    /// shows every item).
    pub fn overflow(mut self, overflow: bool) -> Self {
        self.overflow = overflow;
        self
    }

    pub fn item(mut self, item: StripItem) -> Self {
        self.items.push(item);
        self
    }

    pub fn items(mut self, items: impl IntoIterator<Item = StripItem>) -> Self {
        self.items.extend(items);
        self
    }
}

impl Styled for Strip {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

fn align_items<E: Styled>(e: E, align: StripAlign) -> E {
    match align {
        StripAlign::Start => e.items_start(),
        StripAlign::Center => e.items_center(),
        StripAlign::End => e.items_end(),
        StripAlign::Stretch => e.items_stretch(),
    }
}

impl RenderOnce for Strip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window
            .use_keyed_state(self.id.clone(), cx, |_, _| OverflowState::new())
            .read(cx)
            .clone();
        let gap = self
            .gap
            .unwrap_or_else(|| crate::style::metrics::gap(self.size));
        let len = self.items.len();
        let mut elements = Vec::with_capacity(len);
        let mut entries = Vec::with_capacity(len);
        let mut focus = Vec::with_capacity(len);
        for item in self.items {
            let activate = match item.activate {
                StripActivate::None => None,
                StripActivate::Callback(f) => Some(f),
                StripActivate::Control(id) => {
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
            focus.push((!item.disabled).then_some(item.focus).flatten());
            entries.push(MenuEntry {
                label: item.label,
                icon: item.icon,
                disabled: item.disabled,
                activate,
            });
            elements.push(item.element);
        }
        let layout = self.layout;
        let overflowing = self.overflow && matches!(layout, StripLayout::Line(_));
        let key_state = state.clone();
        let focus: Rc<[Option<FocusHandle>]> = focus.into();
        let on_key = move |ev: &guiraffe_gpui::KeyDownEvent, window: &mut Window, cx: &mut App| {
            let m = &ev.keystroke.modifiers;
            if m.control || m.alt || m.shift || m.platform || m.function {
                return;
            }
            let Some(key) = StripKey::parse(&ev.keystroke.key) else {
                return;
            };
            let Some(current) = focus
                .iter()
                .position(|f| f.as_ref().is_some_and(|f| f.contains_focused(window, cx)))
            else {
                return;
            };
            let split = key_state.split();
            let enabled: Vec<bool> = focus
                .iter()
                .enumerate()
                .map(|(i, f)| f.is_some() && (!overflowing || split.is_visible(i)))
                .collect();
            if let Some(next) = strip_step(layout, key, Some(current), &enabled)
                && let Some(Some(handle)) = focus.get(next)
            {
                cx.stop_propagation();
                if next != current {
                    window.focus(handle, cx);
                }
            }
        };
        let root = div()
            .id(self.id.clone())
            .flex()
            .min_w_0()
            .on_key_down(on_key);
        match layout {
            StripLayout::Ring(ring) => {
                let extent = ring.extent();
                let (centre, cell) = (extent / 2., sane(ring.cell));
                let mut ring_el = div().relative().w(px(extent)).h(px(extent)).flex_none();
                ring_el.style().refine(&self.style);
                root.child(ring_el.children(ring_offsets(ring, len).zip(elements).map(
                    |((x, y), e)| {
                        div()
                            .absolute()
                            .left(px(centre + x - cell / 2.))
                            .top(px(centre + y - cell / 2.))
                            .w(px(cell))
                            .h(px(cell))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(e)
                    },
                )))
            }
            StripLayout::Line(orientation) if overflowing => {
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
                            let mut item =
                                PopupMenuItem::new(entry.label.clone()).disabled(entry.disabled);
                            if let Some(icon) = entry.icon.clone() {
                                item = item.icon(icon);
                            }
                            if let Some(f) = entry.activate.clone() {
                                item = item
                                    .on_click(move |_, window, cx| f(Source::Pointer, window, cx));
                            }
                            menu = menu.item(item);
                        }
                        menu
                    },
                );
                let mut row = align_items(
                    OverflowRow::new(&state)
                        .axis(orientation.axis())
                        .spacing(gap)
                        .items(elements)
                        .more(more),
                    self.align,
                );
                row = if orientation.is_vertical() {
                    row.min_h_0()
                } else {
                    row.min_w_0()
                };
                row.style().refine(&self.style);
                root.when(orientation.is_vertical(), |r| r.flex_col().min_h_0())
                    .child(row.flex_1())
            }
            StripLayout::Line(orientation) => {
                let mut line = align_items(
                    div()
                        .flex()
                        .when(orientation.is_vertical(), |d| d.flex_col())
                        .gap(px(gap)),
                    self.align,
                );
                line.style().refine(&self.style);
                root.child(line.children(elements))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: StripLayout = StripLayout::Line(Orientation::Horizontal);
    const COL: StripLayout = StripLayout::Line(Orientation::Vertical);

    fn key(a: Arrow) -> StripKey {
        StripKey::Arrow(a)
    }

    #[test]
    fn line_arrows_follow_the_orientation() {
        let on = [true; 4];
        assert_eq!(strip_step(ROW, key(Arrow::Right), Some(1), &on), Some(2));
        assert_eq!(strip_step(ROW, key(Arrow::Left), Some(1), &on), Some(0));
        assert_eq!(strip_step(ROW, key(Arrow::Down), Some(1), &on), None);
        assert_eq!(strip_step(COL, key(Arrow::Down), Some(1), &on), Some(2));
        assert_eq!(strip_step(COL, key(Arrow::Up), Some(1), &on), Some(0));
        assert_eq!(strip_step(COL, key(Arrow::Right), Some(1), &on), None);
        // A line doesn't wrap.
        assert_eq!(strip_step(ROW, key(Arrow::Right), Some(3), &on), None);
        assert_eq!(strip_step(COL, StripKey::End, Some(0), &on), Some(3));
        assert_eq!(strip_step(COL, StripKey::Home, Some(3), &on), Some(0));
    }

    #[test]
    fn disabled_items_are_skipped() {
        let on = [true, false, false, true];
        assert_eq!(strip_step(ROW, key(Arrow::Right), Some(0), &on), Some(3));
        assert_eq!(strip_step(ROW, key(Arrow::Left), Some(3), &on), Some(0));
        let on = [false, true, true, false];
        assert_eq!(strip_step(ROW, StripKey::Home, None, &on), Some(1));
        assert_eq!(strip_step(ROW, StripKey::End, None, &on), Some(2));
    }

    #[test]
    fn a_full_ring_wraps_and_an_arc_does_not() {
        let on = [true; 4];
        let full = StripLayout::Ring(Ring::FULL);
        assert_eq!(strip_step(full, key(Arrow::Right), Some(3), &on), Some(0));
        assert_eq!(strip_step(full, key(Arrow::Down), Some(3), &on), Some(0));
        assert_eq!(strip_step(full, key(Arrow::Up), Some(0), &on), Some(3));
        assert_eq!(strip_step(full, key(Arrow::Left), Some(2), &on), Some(1));
        let arc = StripLayout::Ring(Ring {
            sweep_degrees: 180.,
            ..Ring::FULL
        });
        assert_eq!(strip_step(arc, key(Arrow::Right), Some(3), &on), None);
        assert_eq!(strip_step(arc, key(Arrow::Left), Some(0), &on), None);
    }

    fn close(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
    }

    #[test]
    fn ring_offsets_space_items_evenly() {
        let ring = Ring {
            radius: 10.,
            ..Ring::FULL
        };
        let p: Vec<_> = ring_offsets(ring, 4).collect();
        // Top, right, bottom, left: clockwise on screen (Y down).
        for (got, want) in p.iter().zip([(0., -10.), (10., 0.), (0., 10.), (-10., 0.)]) {
            assert!(close(*got, want), "{got:?} != {want:?}");
        }
        let ccw: Vec<_> = ring_offsets(
            Ring {
                clockwise: false,
                ..ring
            },
            4,
        )
        .collect();
        assert!(close(ccw[1], (-10., 0.)));
        // An arc puts the first and last item on its ends.
        let arc: Vec<_> = ring_offsets(
            Ring {
                start_degrees: 0.,
                sweep_degrees: 180.,
                ..ring
            },
            3,
        )
        .collect();
        assert!(close(arc[0], (10., 0.)) && close(arc[1], (0., 10.)) && close(arc[2], (-10., 0.)));
        assert_eq!(ring_offsets(ring, 0).count(), 0);
        assert!(close(
            ring_offsets(ring, 1).next().unwrap_or_default(),
            (0., -10.)
        ));
        assert_eq!(ring.extent(), 20. + 32.);
    }

    #[test]
    fn bad_ring_values_are_clamped() {
        let ring = Ring {
            radius: f32::NAN,
            start_degrees: f32::INFINITY,
            ..Ring::FULL
        };
        assert!(ring_offsets(ring, 3).all(|p| close(p, (0., 0.))));
    }

    #[test]
    fn keys_parse() {
        assert_eq!(StripKey::parse("up"), Some(StripKey::Arrow(Arrow::Up)));
        assert_eq!(StripKey::parse("end"), Some(StripKey::End));
        assert_eq!(StripKey::parse("a"), None);
    }
}
