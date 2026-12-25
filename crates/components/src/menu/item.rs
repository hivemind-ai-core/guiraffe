use super::PopupMenu;
use crate::icon::Icon;
use gpui::{
    Action, AnyElement, App, ClickEvent, Entity, IntoElement, SharedString, Window,
    prelude::FluentBuilder,
};
use guiraffe_gpui::Side;
use std::rc::Rc;

pub(super) type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// One row of a [`PopupMenu`].
pub struct PopupMenuItem {
    pub(super) kind: Kind,
    pub(crate) icon: Option<Icon>,
    pub(super) disabled: bool,
    /// Whether the row is checked; `None` for a command, which has no such state.
    pub(super) checked: Option<bool>,
    pub(super) action: Option<Box<dyn Action>>,
    pub(super) handler: Option<ClickHandler>,
}

type BuildElement = Box<dyn Fn(&mut Window, &mut App) -> AnyElement>;

pub(super) enum Kind {
    Separator,
    /// A heading over the rows after it.
    Label(SharedString),
    Text {
        label: SharedString,
        link: bool,
    },
    Element(BuildElement),
    Submenu {
        label: SharedString,
        menu: Entity<PopupMenu>,
    },
}

impl FluentBuilder for PopupMenuItem {}

impl PopupMenuItem {
    fn of(kind: Kind) -> Self {
        Self {
            kind,
            icon: None,
            disabled: false,
            checked: None,
            action: None,
            handler: None,
        }
    }

    pub fn new(label: impl Into<SharedString>) -> Self {
        Self::of(Kind::Text {
            label: label.into(),
            link: false,
        })
    }

    /// A row that draws its own content.
    pub fn element<E: IntoElement>(content: impl Fn(&mut Window, &mut App) -> E + 'static) -> Self {
        Self::of(Kind::Element(Box::new(move |window, cx| {
            content(window, cx).into_any_element()
        })))
    }

    /// A row that opens another menu. [`PopupMenu::submenu`] builds the menu in place.
    pub fn submenu(label: impl Into<SharedString>, menu: Entity<PopupMenu>) -> Self {
        Self::of(Kind::Submenu {
            label: label.into(),
            menu,
        })
    }

    pub fn separator() -> Self {
        Self::of(Kind::Separator)
    }

    /// A heading, which the keyboard skips.
    pub fn label(label: impl Into<SharedString>) -> Self {
        Self::of(Kind::Label(label.into()))
    }

    /// A row that opens a URL.
    pub fn link(label: impl Into<SharedString>, href: impl Into<String>) -> Self {
        let href = href.into();
        Self::of(Kind::Text {
            label: label.into(),
            link: true,
        })
        .on_click(move |_, _, cx| cx.open_url(&href))
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// The action a pick dispatches, whose shortcut the row shows.
    pub fn action(mut self, action: Box<dyn Action>) -> Self {
        self.action = Some(action);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Make the row an option that is on or off. On the menu's check side, the check mark
    /// takes the place of a missing icon.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    /// Run on a pick, in place of the action.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.handler = Some(Rc::new(handler));
        self
    }

    pub(super) fn is_clickable(&self) -> bool {
        !self.disabled && !matches!(self.kind, Kind::Separator | Kind::Label(_))
    }

    pub(super) fn is_separator(&self) -> bool {
        matches!(self.kind, Kind::Separator)
    }

    pub(super) fn is_checked(&self) -> bool {
        self.checked == Some(true)
    }

    pub(super) fn has_left_icon(&self, check_side: Side) -> bool {
        self.icon.is_some() || (check_side.is_left() && self.is_checked())
    }

    pub(super) fn opens(&self) -> Option<&Entity<PopupMenu>> {
        match &self.kind {
            Kind::Submenu { menu, .. } => Some(menu),
            _ => None,
        }
    }

    pub(super) fn accessible_label(&self) -> Option<SharedString> {
        match &self.kind {
            Kind::Text { label, .. } | Kind::Label(label) | Kind::Submenu { label, .. } => {
                Some(label.clone())
            }
            Kind::Separator | Kind::Element(_) => None,
        }
    }
}
