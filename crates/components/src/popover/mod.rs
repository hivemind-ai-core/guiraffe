//! [`Popover`]: a surface anchored to a trigger, or to a point.
use crate::styled::{ThemeStyled as _, popover_ring};
use gpui::{
    Anchor, AnyElement, App, Context, ElementId, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement, Pixels, Point, RenderOnce,
    Role, StatefulInteractiveElement as _, StyleRefinement, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use guiraffe_core::ActiveTheme as _;
use guiraffe_core::props::Selectable;
use guiraffe_core::root::Popup;
use guiraffe_gpui::{StyledExt as _, v_flex};
use guiraffe_text::actions::Confirm;
use guiraffe_text::overlay_stack::TriggerNode;
use std::{cell::Cell, rc::Rc};

mod arrow;
mod dropdown;
mod state;
#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test assertions")]
mod tests;

pub(crate) use dropdown::dropdown_popup;
pub use state::PopoverState;
pub(crate) use state::init;
use state::{CONTENT_CONTEXT, CONTEXT, OpenChangeHandler};

type TriggerBuilder = Box<dyn FnOnce(bool) -> AnyElement>;
type ContentBuilder =
    Box<dyn FnOnce(&mut PopoverState, &mut Window, &mut Context<PopoverState>) -> AnyElement>;

/// How a [`Popover`] is placed, opened and drawn.
#[derive(Clone, Debug)]
pub struct PopoverProps {
    /// The popover's own corner that meets the trigger: `TopLeft` opens below it with left
    /// edges aligned, `BottomRight` above it with right edges aligned. It never flips.
    pub anchor: Anchor,
    /// Gap from the trigger to the surface, or to the arrow's tip; 0.25rem without one.
    pub offset: Option<Pixels>,
    /// Draw an arrow from the surface toward the trigger.
    pub arrow: bool,
    /// The button that opens it from the trigger.
    pub mouse_button: MouseButton,
    /// Draw the surface: background, border, shadow and padding.
    pub appearance: bool,
    /// Close on a press outside it and the overlays opened from it.
    pub overlay_closable: bool,
    /// Open when first drawn. Ignored while [`Self::open`] is set.
    pub default_open: bool,
    /// Control the open state. The host updates it from [`Popover::on_open_change`].
    pub open: Option<bool>,
}

impl Default for PopoverProps {
    fn default() -> Self {
        Self {
            anchor: Anchor::TopLeft,
            offset: None,
            arrow: false,
            mouse_button: MouseButton::Left,
            appearance: true,
            overlay_closable: true,
            default_open: false,
            open: None,
        }
    }
}

/// A surface opened from a trigger.
///
/// Enter and Space on the trigger toggle it. Inside its content those keys belong to the
/// focused control; Escape closes it and gives focus back to what had it at open.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    props: PopoverProps,
    style: StyleRefinement,
    trigger_style: StyleRefinement,
    anchor_point: Option<Point<Pixels>>,
    focus: Option<FocusHandle>,
    trigger: Option<TriggerBuilder>,
    content: Option<ContentBuilder>,
    children: Vec<AnyElement>,
    on_open_change: Option<OpenChangeHandler>,
}

impl Popover {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            props: PopoverProps::default(),
            style: StyleRefinement::default(),
            trigger_style: StyleRefinement::default(),
            anchor_point: None,
            focus: None,
            trigger: None,
            content: None,
            children: Vec::new(),
            on_open_change: None,
        }
    }

    /// Replace every prop at once.
    pub fn props(mut self, props: PopoverProps) -> Self {
        self.props = props;
        self
    }

    /// See [`PopoverProps::anchor`].
    pub fn anchor(mut self, anchor: impl Into<Anchor>) -> Self {
        self.props.anchor = anchor.into();
        self
    }

    /// Anchor to a point instead of a trigger: a handle on a plot, a spot on a canvas.
    /// `point` is relative to the nearest positioned (`relative()`) ancestor. Control it
    /// with [`Self::open`] and [`Self::on_open_change`], as there is nothing to press.
    pub fn anchor_point(mut self, point: Point<Pixels>) -> Self {
        self.anchor_point = Some(point);
        self
    }

    /// See [`PopoverProps::offset`].
    pub fn offset(mut self, offset: impl Into<Pixels>) -> Self {
        self.props.offset = Some(offset.into());
        self
    }

    /// See [`PopoverProps::arrow`]. The arrow takes the surface's background.
    pub fn arrow(mut self, arrow: bool) -> Self {
        self.props.arrow = arrow;
        self
    }

    /// See [`PopoverProps::mouse_button`].
    pub fn mouse_button(mut self, mouse_button: MouseButton) -> Self {
        self.props.mouse_button = mouse_button;
        self
    }

    /// The element that opens it, drawn as open while it is.
    pub fn trigger<T>(mut self, trigger: T) -> Self
    where
        T: Selectable + IntoElement + 'static,
    {
        self.trigger = Some(Box::new(|open| {
            let open = trigger.is_open() || open;
            trigger.open(open).into_any_element()
        }));
        self
    }

    /// See [`PopoverProps::default_open`].
    pub fn default_open(mut self, open: bool) -> Self {
        self.props.default_open = open;
        self
    }

    /// See [`PopoverProps::open`].
    pub fn open(mut self, open: bool) -> Self {
        self.props.open = Some(open);
        self
    }

    /// Called with the new open state when the user opens or closes it.
    pub fn on_open_change(
        mut self,
        callback: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(callback));
        self
    }

    /// Style the trigger's container: the element its parent lays out and the surface is
    /// anchored to. `w_full` or `flex_1` go here for the trigger to fill its slot.
    pub fn trigger_style(mut self, style: StyleRefinement) -> Self {
        self.trigger_style = style;
        self
    }

    /// See [`PopoverProps::overlay_closable`].
    pub fn overlay_closable(mut self, closable: bool) -> Self {
        self.props.overlay_closable = closable;
        self
    }

    /// Build the content while open, before any children. It runs on every draw, so create
    /// entities outside it.
    pub fn content<E: IntoElement>(
        mut self,
        content: impl FnOnce(&mut PopoverState, &mut Window, &mut Context<PopoverState>) -> E + 'static,
    ) -> Self {
        self.content = Some(Box::new(move |state, window, cx| {
            content(state, window, cx).into_any_element()
        }));
        self
    }

    /// See [`PopoverProps::appearance`].
    pub fn appearance(mut self, appearance: bool) -> Self {
        self.props.appearance = appearance;
        self
    }

    /// Focus this handle on opening, instead of the surface.
    pub fn track_focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }
}

impl ParentElement for Popover {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

/// Styles the surface.
impl Styled for Popover {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let props = self.props;
        let mut mounted = false;
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| {
            mounted = true;
            PopoverState::new(false, cx)
        });
        state.update(cx, |state, cx| {
            state.track_focus(self.focus);
            state.set_on_open_change(self.on_open_change);
            if mounted && props.open.unwrap_or(props.default_open) {
                // The trigger has no dispatch node until this frame completes. Open
                // against that frame so focus and overlay ancestry are both known.
                let weak = cx.weak_entity();
                window.defer(cx, move |window, cx| {
                    let _ = weak.update(cx, |state, cx| state.sync_open(true, window, cx));
                });
            } else if let Some(open) = props.open {
                state.sync_open(open, window, cx);
            }
        });

        let open = state.read(cx).is_open();
        let trigger = match (self.trigger, self.anchor_point) {
            (Some(trigger), _) => trigger(open),
            (None, Some(_)) => div().into_any_element(),
            (None, None) => return div().id("empty").into_any_element(),
        };
        let view = window.current_view();
        let arrow_size = if props.arrow {
            window.rem_size() * 0.375
        } else {
            px(0.)
        };
        let placed = Rc::new(Cell::new(None));
        let popup = Popup::new(
            self.id,
            TriggerNode::new(state.read(cx).trigger_node.clone(), trigger),
        )
        .when_some(self.anchor_point, |this, p| {
            this.absolute().left(p.x).top(p.y).size_0()
        })
        .refine_style(&self.trigger_style)
        .anchor(props.anchor)
        .offset(props.offset.unwrap_or(window.rem_size() * 0.25) + arrow_size)
        .when(props.arrow, |this| {
            let placed = placed.clone();
            this.on_position(move |_, trigger| placed.set(Some(trigger)))
        })
        .key_context(CONTEXT)
        .on_action({
            let state = state.clone();
            move |_: &Confirm, window, cx| {
                state.update(cx, |state, cx| state.toggle_open(window, cx));
                cx.notify(view);
            }
        })
        .on_mouse_down(props.mouse_button, {
            let state = state.clone();
            move |_, window, cx| {
                cx.stop_propagation();
                state.update(cx, |state, cx| {
                    if state.is_open() == open {
                        state.toggle_open(window, cx);
                    }
                });
                cx.notify(view);
            }
        });
        if !open {
            return popup.into_any_element();
        }

        let (focus_handle, overlay) = {
            let state = state.read(cx);
            // Against the last drawn frame: whether focus is in the popover, for a release
            // while open.
            let inside = state
                .focus_handle(cx)
                .contains_focused(window, cx)
                .then(|| window.focused(cx))
                .flatten();
            *state.focus_inside.borrow_mut() = inside;
            (state.focus_handle(cx), state.overlay.clone())
        };
        let background = self
            .style
            .background
            .as_ref()
            .and_then(gpui::Fill::color)
            .unwrap_or_else(|| cx.theme().popover.into());
        let surface = v_flex()
            .id("content")
            // A popover surface is a non-modal dialog: it takes focus and is
            // dismissed with Escape, which is what this role tells assistive
            // technology to expect.
            .role(Role::Dialog)
            .occlude()
            .tab_group()
            .track_focus(&focus_handle)
            .key_context(CONTENT_CONTEXT)
            .on_action(window.listener_for(&state, PopoverState::on_action_cancel))
            .when(props.appearance, |this| this.popover_style(cx).p_3())
            .when_some(self.content, |this, content| {
                this.child(state.update(cx, |state, cx| content(state, window, cx)))
            })
            .children(self.children)
            .refine_style(&self.style)
            .when(props.arrow, |this| {
                this.child(arrow::arrow(
                    props.anchor,
                    placed,
                    arrow_size,
                    cx.theme().radius,
                    background,
                    props.appearance.then(|| popover_ring(cx)),
                ))
            })
            .when(props.overlay_closable, |this| {
                this.on_mouse_down_out({
                    let state = state.clone();
                    move |event, window, cx| {
                        // A press on an overlay opened from this popover (its dropdown list,
                        // submenu, Select list or nested popover) is inside it.
                        let inside = state.read(cx).overlay.as_ref().is_some_and(|overlay| {
                            overlay.descendant_contains(event.position, window, cx)
                        });
                        if inside {
                            return;
                        }
                        state.update(cx, |state, cx| state.dismiss(window, cx));
                        cx.notify(view);
                    }
                })
            });
        match overlay {
            Some(overlay) => popup.content(overlay.surface(surface)).into_any_element(),
            None => popup.content(surface).into_any_element(),
        }
    }
}
