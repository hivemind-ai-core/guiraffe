//! ProgressRail: completed, active and upcoming items on a rail (#230).
//!
//! One stateless component for step indicators (horizontal, numbered, clickable) and activity
//! timelines (vertical, dots). The caller owns the active index and receives clicks. Its look
//! and behaviour come from a [`ProgressRailStyle`] of public fields with `const` presets:
//!
//! ```
//! use guiraffe_components::{Orientation, ProgressRail, ProgressRailStyle, RailItem};
//!
//! let stepper = ProgressRail::new(
//!     ProgressRailStyle::STEPPER,
//!     [
//!         RailItem::new("Account").description("Your details"),
//!         RailItem::new("Verify").description("Confirm email"),
//!         RailItem::new("Done"),
//!     ],
//! )
//! .active(1);
//! let history = ProgressRail::new(ProgressRailStyle::TIMELINE, [RailItem::new("Created")]);
//! // Any field can be overridden: a vertical numbered rail.
//! let vertical = ProgressRailStyle { orientation: Orientation::Vertical, ..ProgressRailStyle::STEPPER };
//! ```

use guiraffe_core::{ColorName, GuiraffeTheme, Press, PressableExt, Size, Variant, keyed_focus};
use guiraffe_gpui::{
    AnyElement, App, ClickEvent, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StyleRefinement, Styled, TestSupportExt, Window, div, prelude::*, px,
};

use crate::Orientation;
use crate::color_swatch::check_color;
use crate::style::{hsla, metrics, surfaces, theme, variant};

/// Where an item sits relative to the rail's active index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RailState {
    /// Before the active index: done.
    Completed,
    /// At the active index.
    Active,
    /// After the active index.
    Upcoming,
}

/// The state of item `index` when item `active` is current.
pub fn rail_state(index: usize, active: usize) -> RailState {
    match index.cmp(&active) {
        std::cmp::Ordering::Less => RailState::Completed,
        std::cmp::Ordering::Equal => RailState::Active,
        std::cmp::Ordering::Greater => RailState::Upcoming,
    }
}

/// Whether the connector leaving item `index` (towards `index + 1`) is complete: always up to
/// the active item, and the one leaving the active item too when `includes_active`.
pub fn connector_complete(index: usize, active: usize, includes_active: bool) -> bool {
    index < active || (includes_active && index == active)
}

/// What a bullet shows when the item has no custom bullet ([`RailItem::bullet`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RailBullet {
    /// A bubble with the item's 1-based number; completed items show a check mark.
    Numbered,
    /// A plain dot.
    Dot,
}

/// How the active item's bullet is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveLook {
    /// An outlined ring in the accent colour: "you are here", distinct from completed items.
    Ring,
    /// Filled like the completed items: progress reaches it.
    Filled,
}

/// The look and behaviour of a [`ProgressRail`]: plain data, start from a preset and override
/// any field.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressRailStyle {
    /// `Horizontal`: bullets in a row, labels centred beneath. `Vertical`: bullets in a column,
    /// labels to the right.
    pub orientation: Orientation,
    /// Items are pressable (and focusable, see `focusable`) when a click handler is set.
    pub interactive: bool,
    pub bullet: RailBullet,
    pub active_look: ActiveLook,
    /// Whether the connector leaving the active item is complete too.
    pub connector_includes_active: bool,
    /// Interactive items in the Tab order: `None` only inside a focus scope (conventions §12.3).
    pub focusable: Option<bool>,
    /// Bullet diameter in px; `None` from the size scale.
    pub bullet_size: Option<f32>,
    /// Connector thickness in px; `None` from the size scale.
    pub line_width: Option<f32>,
}

impl ProgressRailStyle {
    /// Horizontal numbered steps, the active one ringed, clickable (the old `Stepper`).
    pub const STEPPER: ProgressRailStyle = ProgressRailStyle {
        orientation: Orientation::Horizontal,
        interactive: true,
        bullet: RailBullet::Numbered,
        active_look: ActiveLook::Ring,
        connector_includes_active: false,
        focusable: None,
        bullet_size: None,
        line_width: None,
    };

    /// A vertical history of dots, filled up to the active item (the old `Timeline`).
    pub const TIMELINE: ProgressRailStyle = ProgressRailStyle {
        orientation: Orientation::Vertical,
        interactive: false,
        bullet: RailBullet::Dot,
        active_look: ActiveLook::Filled,
        connector_includes_active: true,
        focusable: None,
        bullet_size: None,
        line_width: None,
    };

    /// The presets by name, as documents list them.
    pub const PRESETS: [(&'static str, ProgressRailStyle); 2] =
        [("stepper", Self::STEPPER), ("timeline", Self::TIMELINE)];

    /// The preset called `name` ([`Self::PRESETS`]).
    pub fn preset(name: &str) -> Option<ProgressRailStyle> {
        Self::PRESETS
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, s)| *s)
    }

    /// Bullet diameter at `size` (before the theme scale for horizontal rails).
    pub fn resolved_bullet(&self, size: Size) -> f32 {
        self.bullet_size.unwrap_or(match self.bullet {
            RailBullet::Numbered => bubble_size(size),
            RailBullet::Dot => metrics::bullet(size),
        })
    }

    /// Connector thickness at `size`.
    pub fn resolved_line(&self, size: Size) -> f32 {
        self.line_width.unwrap_or(match self.orientation {
            Orientation::Horizontal => rail_thickness(size),
            Orientation::Vertical => metrics::line_width(size),
        })
    }

    /// Whether item `index`'s bullet takes the filled accent.
    pub fn bullet_filled(&self, index: usize, active: usize) -> bool {
        match rail_state(index, active) {
            RailState::Completed => true,
            RailState::Active => self.active_look == ActiveLook::Filled,
            RailState::Upcoming => false,
        }
    }
}

impl Default for ProgressRailStyle {
    fn default() -> Self {
        Self::STEPPER
    }
}

/// Diameter of a numbered bubble at `size`.
pub fn bubble_size(size: Size) -> f32 {
    (size.control_height() * 0.78).round()
}

/// Thickness of a horizontal rail between bubbles.
pub fn rail_thickness(size: Size) -> f32 {
    (size.radius() / 2.0).max(1.0)
}

/// The active index clamped to `count` items (0 when empty).
pub fn clamp_active(active: usize, count: usize) -> usize {
    active.min(count.saturating_sub(1))
}

/// One item: a title, an optional description, accent and custom bullet.
pub struct RailItem {
    title: SharedString,
    description: Option<SharedString>,
    color: Option<ColorName>,
    bullet: Option<AnyElement>,
}

impl RailItem {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            description: None,
            color: None,
            bullet: None,
        }
    }

    /// Secondary line under the title.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Accent for this item's bullet and the connector into it (vertical rails).
    pub fn color(mut self, color: ColorName) -> Self {
        self.color = Some(color);
        self
    }

    /// Replace the bullet's number or dot with content (an icon, an avatar, a label).
    pub fn bullet(mut self, bullet: impl IntoElement) -> Self {
        self.bullet = Some(bullet.into_any_element());
        self
    }
}

type OnItemClick = Box<dyn Fn(usize, &ClickEvent, &mut Window, &mut App) + 'static>;

/// Completed, active and upcoming items on a rail, drawn by a [`ProgressRailStyle`].
#[derive(IntoElement)]
pub struct ProgressRail {
    items: Vec<RailItem>,
    active: usize,
    rail: ProgressRailStyle,
    /// `None`: inherit the context's control size.
    size: Option<Size>,
    color: Option<ColorName>,
    on_item_click: Option<OnItemClick>,
    style: StyleRefinement,
}

impl ProgressRail {
    pub fn new(rail: ProgressRailStyle, items: impl IntoIterator<Item = RailItem>) -> Self {
        Self {
            items: items.into_iter().collect(),
            active: 0,
            rail,
            size: None,
            color: None,
            on_item_click: None,
            style: StyleRefinement::default(),
        }
    }

    /// Index of the current item; earlier items are complete, later ones upcoming. Clamped.
    pub fn active(mut self, active: usize) -> Self {
        self.active = active;
        self
    }

    pub fn color(mut self, color: ColorName) -> Self {
        self.color = Some(color);
        self
    }

    /// Replace the rail style.
    pub fn rail_style(mut self, rail: ProgressRailStyle) -> Self {
        self.rail = rail;
        self
    }

    /// Change fields of the rail style.
    pub fn update_style(mut self, f: impl FnOnce(&mut ProgressRailStyle)) -> Self {
        f(&mut self.rail);
        self
    }

    /// Called with the clicked item's index when the style is `interactive` (the component
    /// stays stateless).
    pub fn on_item_click(
        mut self,
        f: impl Fn(usize, &ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_item_click = Some(Box::new(f));
        self
    }
}

crate::props!(ProgressRail { size: Size => size });
crate::styled!(ProgressRail);

/// Resolved colours shared by both orientations.
#[derive(Clone, Copy)]
struct Paint {
    body: guiraffe_gpui::Hsla,
    track: guiraffe_gpui::Hsla,
    border: guiraffe_gpui::Hsla,
    dimmed: guiraffe_gpui::Hsla,
    text: guiraffe_gpui::Hsla,
    ring: guiraffe_gpui::Hsla,
    /// Text size of a bullet's number.
    number: guiraffe_gpui::Pixels,
}

/// A bullet's box: the number or dot (or custom content) styled for `state`.
fn bullet_el(
    rail: &ProgressRailStyle,
    i: usize,
    state: RailState,
    diameter: guiraffe_gpui::Pixels,
    fill_rgb: guiraffe_core::Rgb,
    paint: Paint,
    custom: Option<AnyElement>,
) -> guiraffe_gpui::Div {
    let fill = hsla(fill_rgb);
    let filled = match state {
        RailState::Completed => true,
        RailState::Active => rail.active_look == ActiveLook::Filled,
        RailState::Upcoming => false,
    };
    let el = div()
        .debug_selector(move || format!("gr-rail-bullet:{i}"))
        .size(diameter)
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center();
    let Some(custom) = custom.or_else(|| match rail.bullet {
        RailBullet::Numbered => Some(
            match state {
                RailState::Completed => "✓".to_string(),
                _ => format!("{}", i + 1),
            }
            .into_any_element(),
        ),
        RailBullet::Dot => None,
    }) else {
        // A plain dot.
        return el
            .rounded_full()
            .border_2()
            .border_color(if filled { fill } else { paint.border })
            .bg(if filled { fill } else { paint.body });
    };
    if rail.bullet == RailBullet::Dot {
        // A custom bullet on a dot rail replaces the dot entirely.
        return el.child(custom);
    }
    let el = el.rounded_full().text_size(paint.number);
    let el = if filled {
        el.bg(fill).text_color(hsla(check_color(fill_rgb)))
    } else if state == RailState::Active {
        el.bg(paint.body)
            .border_2()
            .border_color(paint.ring)
            .text_color(paint.ring)
    } else {
        el.bg(paint.track)
            .border_1()
            .border_color(paint.border)
            .text_color(paint.dimmed)
    };
    el.child(custom)
}

impl RenderOnce for ProgressRail {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ctx = guiraffe_core::StyleContext::current();
        let size = self.size.unwrap_or(ctx.control_size);
        let rail = self.rail;
        let s = surfaces(cx);
        let scale = theme(cx).scale;
        let base_light = variant(cx, self.color, Variant::Light);
        let paint = Paint {
            body: hsla(s.body),
            track: hsla(s.track),
            border: hsla(s.border),
            dimmed: hsla(s.dimmed),
            text: hsla(s.text),
            ring: hsla(base_light.foreground),
            number: px(size.font_size() * scale * 0.85),
        };
        let accent = |c: Option<ColorName>, cx: &App| {
            variant(cx, c.or(self.color), Variant::Filled).background
        };
        let count = self.items.len();
        let active = clamp_active(self.active, count);
        let click: Option<std::rc::Rc<OnItemClick>> = if rail.interactive {
            self.on_item_click.map(std::rc::Rc::from)
        } else {
            None
        };
        let press_colors = GuiraffeTheme::global(cx).press_colors(Variant::Subtle, self.color);
        let r = crate::style::radius(None, cx);
        let horizontal = rail.orientation == Orientation::Horizontal;
        // Horizontal rails scale their bubble with the theme; vertical dots keep their px.
        let diameter_f = rail.resolved_bullet(size) * if horizontal { scale } else { 1.0 };
        let diameter = px(diameter_f);
        let line_f = rail.resolved_line(size);
        let line = px(line_f);
        let fs = size.font_size() * scale;
        let small = px(Size::Sm.font_size() * scale);
        let rows: Vec<AnyElement> = self
            .items
            .into_iter()
            .enumerate()
            .map(|(i, item)| {
                let state = rail_state(i, active);
                let color = accent(item.color, cx);
                let fill = hsla(color);
                let done = connector_complete(i, active, rail.connector_includes_active);
                let connector_color = if done { fill } else { paint.border };
                let is_last = i + 1 == count;
                let name = item.title.clone();
                let bullet = bullet_el(&rail, i, state, diameter, color, paint, item.bullet);
                let row = if horizontal {
                    let gap = px(size.spacing() * 0.75);
                    let label_el = div()
                        // Room between neighbouring labels (the rail runs behind, unaffected).
                        .px(gap / 2.0)
                        .items_center()
                        .flex()
                        .flex_col()
                        .gap(px(size.spacing() / 4.0))
                        .text_size(px(fs))
                        .text_color(match state {
                            RailState::Upcoming => paint.dimmed,
                            RailState::Completed => paint.text,
                            RailState::Active => paint.ring,
                        })
                        .child(item.title)
                        .when_some(item.description, |el, d| {
                            el.child(div().text_size(small).text_color(paint.dimmed).child(d))
                        });
                    // The rail runs from this bubble's centre to the next one's: columns are
                    // equal width, so that is exactly one column further on.
                    let rail_el = div()
                        .absolute()
                        .top(px(diameter_f / 2.0 - line_f / 2.0))
                        .left(guiraffe_gpui::relative(0.5))
                        .w(guiraffe_gpui::relative(1.0))
                        .h(line)
                        .bg(connector_color);
                    // The rail is a child *before* the bubble, so it paints underneath it.
                    let column = div()
                        .relative()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(size.spacing() / 2.0))
                        .when(!is_last, |el| el.child(rail_el))
                        .child(bullet)
                        .child(label_el);
                    div().flex_1().flex().items_start().child(column.flex_1())
                } else {
                    let content = div()
                        .flex()
                        .flex_col()
                        .gap(px(size.spacing() / 4.0))
                        .pb(px(size.spacing() / 2.0))
                        .text_size(px(fs))
                        .text_color(paint.text)
                        .child(
                            div()
                                .font_weight(guiraffe_gpui::FontWeight::SEMIBOLD)
                                .child(item.title),
                        )
                        .when_some(item.description, |el, d| {
                            el.child(div().text_size(small).text_color(paint.dimmed).child(d))
                        });
                    div()
                        .flex()
                        .items_stretch()
                        .gap(px(size.spacing() * 0.75))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .child(bullet)
                                .when(!is_last, |el| {
                                    el.child(div().w(line).flex_1().bg(connector_color))
                                }),
                        )
                        .child(content.flex_1())
                };
                match click.clone() {
                    Some(f) => {
                        let id = SharedString::from(format!("gr-rail-item:{i}"));
                        let focus = keyed_focus(id.clone(), window, cx);
                        let press = Press::new(press_colors)
                            .radius(r)
                            .paint(false)
                            .focusable(rail.focusable)
                            .selected(state == RailState::Active)
                            .label(name);
                        let hover = press_colors.hover.background.to_hsla();
                        row.id(id)
                            .test_support()
                            .debug_selector(move || format!("gr-rail-item:{i}"))
                            .rounded(r)
                            .hover(move |el| el.bg(hover))
                            .press(&press, &focus, window)
                            .on_click(move |event, window: &mut Window, cx: &mut App| {
                                f(i, event, window, cx)
                            })
                            .into_any_element()
                    }
                    None => row.into_any_element(),
                }
            })
            .collect();
        let root = if horizontal {
            div().flex().items_start()
        } else {
            div().flex().flex_col()
        };
        crate::style::refine(root, &self.style).children(rows)
    }
}

#[cfg(test)]
mod tests {
    use guiraffe_core::Size;

    use super::{
        ActiveLook, ProgressRailStyle as S, RailState, bubble_size, clamp_active,
        connector_complete, rail_state, rail_thickness,
    };

    #[test]
    fn three_states_meet_at_the_active_item() {
        assert_eq!(rail_state(0, 1), RailState::Completed);
        assert_eq!(rail_state(1, 1), RailState::Active);
        assert_eq!(rail_state(2, 1), RailState::Upcoming);
        assert_eq!(rail_state(0, 0), RailState::Active, "first item active");
        assert_eq!(rail_state(5, usize::MAX), RailState::Completed, "clamped");
    }

    #[test]
    fn the_stepper_rail_completes_up_to_the_active_step() {
        let inc = S::STEPPER.connector_includes_active;
        assert!(
            connector_complete(0, 1, inc),
            "rail into the active step is done"
        );
        assert!(
            !connector_complete(1, 1, inc),
            "rail out of the active step is not"
        );
        assert!(!connector_complete(2, 1, inc));
    }

    #[test]
    fn the_timeline_colours_through_the_active_item() {
        let inc = S::TIMELINE.connector_includes_active;
        assert!(connector_complete(0, 1, inc) && connector_complete(1, 1, inc));
        assert!(!connector_complete(2, 1, inc));
        assert!(S::TIMELINE.bullet_filled(1, 1));
        assert!(!S::TIMELINE.bullet_filled(2, 1));
        assert!(
            connector_complete(0, usize::MAX, inc),
            "out of range is safe"
        );
    }

    #[test]
    fn the_active_look_decides_the_active_fill() {
        assert!(!S::STEPPER.bullet_filled(1, 1), "a ring, not filled");
        let filled = S {
            active_look: ActiveLook::Filled,
            ..S::STEPPER
        };
        assert!(filled.bullet_filled(1, 1));
        assert!(S::STEPPER.bullet_filled(0, 1));
    }

    #[test]
    fn presets_are_found_by_name_and_fields_override() {
        assert_eq!(S::preset("stepper"), Some(S::STEPPER));
        assert_eq!(S::preset("timeline"), Some(S::TIMELINE));
        assert_eq!(S::preset("nope"), None);
        let thick = S {
            line_width: Some(4.0),
            ..S::TIMELINE
        };
        assert_eq!(thick.resolved_line(Size::Md), 4.0);
    }

    #[test]
    fn metrics_scale_with_the_size() {
        for w in Size::ALL.windows(2) {
            assert!(bubble_size(w[1]) > bubble_size(w[0]));
            assert!(rail_thickness(w[1]) >= rail_thickness(w[0]));
        }
        assert!(rail_thickness(Size::Xs) >= 1.0, "a rail is always visible");
        assert_eq!(clamp_active(9, 3), 2);
        assert_eq!(clamp_active(9, 0), 0);
    }
}
