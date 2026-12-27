use super::{SelectState, SelectValue, list::Empty};
use crate::drawn_size::DrawnSize;
use crate::icon::Icon;
use guiraffe_core::props::{Disableable, FocusableExt, Sizable, Size};
use guiraffe_gpui::{
    AnyElement, App, ElementId, Entity, IntoElement, Length, RenderOnce, SharedString,
    StyleRefinement, Styled, Window, rems,
};
use std::rc::Rc;

/// How a select looks and what its trigger and menu say.
#[derive(Clone)]
pub struct SelectProps {
    /// A step of the theme's scale; `None` inherits it from the `StyleContext`.
    pub size: Option<guiraffe_core::Size>,
    /// Shown while nothing is selected.
    pub placeholder: Option<SharedString>,
    /// The name a screen reader announces. The state's own label is used without it. The
    /// placeholder and the selected value never are: they describe the value, not the
    /// control.
    pub accessibility_label: Option<SharedString>,
    /// Text before the selected label: `"Country: "` shows "Country: Peru".
    pub title_prefix: Option<SharedString>,
    pub search_placeholder: Option<SharedString>,
    /// The trailing icon, in place of the chevron.
    pub icon: Option<Icon>,
    /// Offer a clear button while something is selected.
    pub cleanable: bool,
    /// Disable this use of the control. It is also disabled while its state is.
    pub disabled: bool,
    /// Draw the trigger's border and background.
    pub appearance: bool,
    pub focus_ring: bool,
    /// Menu width; `Auto` takes the trigger's.
    pub menu_width: Length,
    pub menu_max_h: Length,
    /// Bounce the menu at its ends. `None` follows the platform.
    pub scroll_bounce: Option<bool>,
}

impl SelectProps {
    fn same_appearance(&self, other: &Self) -> bool {
        self.size == other.size
            && self.placeholder == other.placeholder
            && self.accessibility_label == other.accessibility_label
            && self.title_prefix == other.title_prefix
            && self.search_placeholder == other.search_placeholder
            && self.cleanable == other.cleanable
            && self.disabled == other.disabled
            && self.appearance == other.appearance
            && self.focus_ring == other.focus_ring
            && self.menu_width == other.menu_width
            && self.menu_max_h == other.menu_max_h
            && self.scroll_bounce == other.scroll_bounce
            && match (&self.icon, &other.icon) {
                (Some(a), Some(b)) => a.same_appearance(b),
                (None, None) => true,
                _ => false,
            }
    }
}

impl Default for SelectProps {
    fn default() -> Self {
        Self {
            size: None,
            placeholder: None,
            accessibility_label: None,
            title_prefix: None,
            search_placeholder: None,
            icon: None,
            cleanable: false,
            disabled: false,
            appearance: true,
            focus_ring: true,
            menu_width: Length::Auto,
            menu_max_h: rems(20.).into(),
            scroll_bounce: None,
        }
    }
}

/// Draws a [`SelectState`].
#[derive(IntoElement)]
pub struct Select<T: SelectValue = SharedString> {
    state: Entity<SelectState<T>>,
    id: Option<ElementId>,
    size: Option<DrawnSize>,
    props: SelectProps,
    style: StyleRefinement,
    empty: Option<Empty>,
}

impl<T: SelectValue> Select<T> {
    pub fn new(state: &Entity<SelectState<T>>) -> Self {
        Self {
            state: state.clone(),
            id: None,
            size: None,
            props: SelectProps::default(),
            style: StyleRefinement::default(),
            empty: None,
        }
    }

    /// Replace every prop at once.
    pub fn props(mut self, props: SelectProps) -> Self {
        self.size = props.size.map(DrawnSize::Theme);
        self.props = props;
        self
    }

    /// The root element's id, instead of the state's.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Sets the height, padding and text size from the theme's scale, the same as a
    /// [`Button`](crate::button::Button) of that size. Unset, it inherits
    /// [`StyleContext::control_size`](guiraffe_core::StyleContext).
    pub fn size(mut self, size: guiraffe_core::Size) -> Self {
        self.size = Some(DrawnSize::Theme(size));
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.props.placeholder = Some(placeholder.into());
        self
    }

    /// See [`SelectProps::accessibility_label`].
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.props.accessibility_label = Some(label.into());
        self
    }

    /// See [`SelectProps::title_prefix`].
    pub fn title_prefix(mut self, prefix: impl Into<SharedString>) -> Self {
        self.props.title_prefix = Some(prefix.into());
        self
    }

    pub fn search_placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.props.search_placeholder = Some(placeholder.into());
        self
    }

    /// See [`SelectProps::icon`].
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.props.icon = Some(icon.into());
        self
    }

    /// See [`SelectProps::cleanable`].
    pub fn cleanable(mut self, cleanable: bool) -> Self {
        self.props.cleanable = cleanable;
        self
    }

    /// See [`SelectProps::appearance`].
    pub fn appearance(mut self, appearance: bool) -> Self {
        self.props.appearance = appearance;
        self
    }

    /// See [`SelectProps::menu_width`].
    pub fn menu_width(mut self, width: impl Into<Length>) -> Self {
        self.props.menu_width = width.into();
        self
    }

    /// The menu's greatest height; 20rem by default.
    pub fn menu_max_h(mut self, max_h: impl Into<Length>) -> Self {
        self.props.menu_max_h = max_h.into();
        self
    }

    /// See [`SelectProps::scroll_bounce`].
    pub fn scroll_bounce(mut self, enabled: bool) -> Self {
        self.props.scroll_bounce = Some(enabled);
        self
    }

    /// What the menu shows when no option matches.
    pub fn empty<E: IntoElement>(
        mut self,
        content: impl Fn(&mut Window, &App) -> E + 'static,
    ) -> Self {
        self.empty = Some(Rc::new(move |window, cx| -> AnyElement {
            content(window, cx).into_any_element()
        }));
        self
    }
}

impl<T: SelectValue> Disableable for Select<T> {
    fn disabled(mut self, disabled: bool) -> Self {
        self.props.disabled = disabled;
        self
    }
}

impl<T: SelectValue> Sizable for Select<T> {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(DrawnSize::Compact(size.into()));
        self
    }
}

impl<T: SelectValue> FocusableExt for Select<T> {
    fn focus_ring(mut self, enabled: bool) -> Self {
        self.props.focus_ring = enabled;
        self
    }

    fn is_focus_ring_enabled(&self) -> bool {
        self.props.focus_ring
    }
}

impl<T: SelectValue> Styled for Select<T> {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl<T: SelectValue> RenderOnce for Select<T> {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let current = self.state.read(cx);
        if current.fill
            && current.id == self.id
            && current.size == self.size
            && current.style == self.style
            && current.props.same_appearance(&self.props)
            && match (&current.empty, &self.empty) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        {
            return self.state;
        }
        self.state.update(cx, |state, _| {
            state.id = self.id;
            state.size = self.size;
            state.props = self.props;
            state.style = self.style;
            state.empty = self.empty;
            state.fill = true;
        });
        self.state
    }
}
