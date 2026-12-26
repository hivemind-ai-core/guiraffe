//! The window's drawer: a modal panel on one edge. A window shows one at a time.
use crate::settings::DrawerSettings;
use crate::{
    OverlayError, OverlayHost,
    position::Side,
    stack::{OverlayId, Policy},
};
use guiraffe_components::button::{Button, Variant};
use guiraffe_components::icon::IconName;
use guiraffe_core::ActiveTheme as _;
use guiraffe_core::props::Sizable as _;
use guiraffe_core::root::FocusTrapElement as _;
use guiraffe_core::{GuiraffeTheme, Size};
use guiraffe_gpui::{
    Animation, AnimationExt as _, AnyElement, App, DefiniteLength, Edges, FocusHandle,
    InteractiveElement as _, IntoElement, KeyBinding, MouseButton, ParentElement, RenderOnce,
    StyleRefinement, Styled, Window, anchored, div, point, prelude::FluentBuilder as _, px,
};
use guiraffe_gpui::{StyledExt as _, TestSupportExt as _, h_flex, v_flex};
use guiraffe_layout::scroll::ScrollableElement as _;
use guiraffe_text::actions::Cancel;
use guiraffe_text::{TextSelectionScopeExt as _, TextSelectionScopeId};
use std::{rc::Rc, time::Duration};

const CONTEXT: &str = "Sheet";
type Build = Rc<dyn Fn(DrawerPanel, &mut Window, &mut App) -> DrawerPanel>;
type Dismiss = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) fn init(cx: &mut App) {
    let os = cx.platform_info().os;
    cx.bind_default_keys([KeyBinding::new("escape", Cancel, Some(CONTEXT), os)]);
}

/// Opens a drawer on one side of the window.
pub struct Drawer {
    pub side: Side,
    pub size: Size,
    pub policy: Policy,
}
impl Default for Drawer {
    fn default() -> Self {
        Self {
            side: Side::Right,
            size: Size::Md,
            policy: Policy::default(),
        }
    }
}
impl Drawer {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn position(mut self, side: Side) -> Self {
        self.side = side;
        self
    }
    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }
    pub fn close_on_escape(mut self, enabled: bool) -> Self {
        self.policy.escape = enabled;
        self
    }
    pub fn close_on_click_outside(mut self, enabled: bool) -> Self {
        self.policy.outside = enabled;
        self
    }

    /// `build` runs again whenever the drawer redraws, so create entities before opening it.
    pub fn open(
        self,
        window: &mut Window,
        cx: &mut App,
        build: impl Fn(DrawerPanel, &mut Window, &mut App) -> DrawerPanel + 'static,
    ) -> Result<OverlayId, OverlayError> {
        self.open_with_close(window, cx, build, |_, _| {})
    }

    /// `close` runs when the user dismisses the drawer, not when the app closes it.
    pub(crate) fn open_with_close(
        self,
        window: &mut Window,
        cx: &mut App,
        build: impl Fn(DrawerPanel, &mut Window, &mut App) -> DrawerPanel + 'static,
        close: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Result<OverlayId, OverlayError> {
        OverlayHost::open_drawer(window, cx, self.policy, |id, focus| ActiveDrawer {
            id,
            focus,
            side: self.side,
            size: self.size,
            outside: self.policy.outside,
            selection_scope: TextSelectionScopeId::new(),
            build: Rc::new(build),
            dismiss: Rc::new(move |window, cx| {
                OverlayHost::settled(window, cx, id, false);
                close(window, cx);
            }),
        })
    }
}

/// The open drawer, kept by the [`OverlayHost`].
#[derive(Clone)]
pub(crate) struct ActiveDrawer {
    pub id: OverlayId,
    pub focus: FocusHandle,
    pub side: Side,
    pub selection_scope: TextSelectionScopeId,
    size: Size,
    outside: bool,
    build: Build,
    dismiss: Dismiss,
}

impl ActiveDrawer {
    pub fn panel(&self, window: &mut Window, cx: &mut App) -> DrawerPanel {
        let surface = GuiraffeTheme::global(cx).surfaces();
        let panel = DrawerPanel {
            focus: self.focus.clone(),
            side: self.side,
            size: px(self.size.container_width() / 2.).into(),
            selection_scope: self.selection_scope,
            title: None,
            footer: None,
            style: StyleRefinement::default(),
            children: Vec::new(),
            overlay: true,
            closable: self.outside,
            dismiss: self.dismiss.clone(),
        }
        .p(px(self.size.spacing()))
        .bg(surface.surface.to_hsla())
        .text_color(surface.text.to_hsla());
        (self.build)(panel, window, cx)
    }
}

/// The content of an open [`Drawer`], filled in by its builder.
#[derive(IntoElement)]
pub struct DrawerPanel {
    focus: FocusHandle,
    side: Side,
    pub(crate) size: DefiniteLength,
    selection_scope: TextSelectionScopeId,
    title: Option<AnyElement>,
    footer: Option<AnyElement>,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    overlay: bool,
    closable: bool,
    dismiss: Dismiss,
}

impl DrawerPanel {
    pub fn title(mut self, title: impl IntoElement) -> Self {
        self.title = Some(title.into_any_element());
        self
    }
    /// Content that stays at the end while the body scrolls.
    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }
    /// Override the size that [`Drawer::size`] gives.
    pub fn size(mut self, size: impl Into<DefiniteLength>) -> Self {
        self.size = size.into();
        self
    }
    /// Dim the content behind the drawer and block it. On by default.
    pub fn overlay(mut self, overlay: bool) -> Self {
        self.overlay = overlay;
        self
    }
}

impl ParentElement for DrawerPanel {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}
impl Styled for DrawerPanel {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for DrawerPanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let side = self.side;
        let frame_insets = guiraffe_components::window_border::window_content_insets(window);
        let safe_insets = guiraffe_components::window_border::window_safe_insets(window);
        let frame_insets = Edges {
            top: frame_insets.top.max(safe_insets.top),
            right: frame_insets.right.max(safe_insets.right),
            bottom: frame_insets.bottom.max(safe_insets.bottom),
            left: frame_insets.left.max(safe_insets.left),
        };
        let size = window.viewport_size()
            - guiraffe_gpui::size(
                frame_insets.left + frame_insets.right,
                frame_insets.top + frame_insets.bottom,
            );
        let top = DrawerSettings::global(cx).margin_top;
        let base_size = window.text_style().font_size;
        let rem_size = window.rem_size();
        let mut paddings = Edges::all(px(16.));
        if let Some(pl) = self.style.padding.left {
            paddings.left = pl.to_pixels(base_size, rem_size);
        }
        if let Some(pr) = self.style.padding.right {
            paddings.right = pr.to_pixels(base_size, rem_size);
        }
        if let Some(pt) = self.style.padding.top {
            paddings.top = pt.to_pixels(base_size, rem_size);
        }
        if let Some(pb) = self.style.padding.bottom {
            paddings.bottom = pb.to_pixels(base_size, rem_size);
        }

        let overlay = div()
            .occlude()
            .w(size.width)
            .h(size.height)
            .when(self.overlay, |this| this.bg(cx.theme().overlay));

        let surface = v_flex()
            .id("sheet-content")
            .test_support()
            .absolute()
            .occlude()
            .bg(cx.theme().background)
            .border_color(cx.theme().border)
            .shadow_xl()
            .refine_style(&self.style)
            .map(|this| match side {
                Side::Left | Side::Right => this.w(self.size),
                Side::Top | Side::Bottom => this.h(self.size),
            })
            .map(|this| match side {
                Side::Top => this.top(top).left_0().right_0().border_b_1(),
                Side::Right => this.top(top).right_0().bottom_0().border_l_1(),
                Side::Bottom => this.bottom_0().left_0().right_0().border_t_1(),
                Side::Left => this.top(top).left_0().bottom_0().border_r_1(),
            })
            .child(
                h_flex()
                    .justify_between()
                    .pl_4()
                    .pr_3()
                    .py_2()
                    .w_full()
                    .font_semibold()
                    .child(self.title.unwrap_or(div().into_any_element()))
                    .child(
                        Button::new("close")
                            .small()
                            .variant(Variant::Subtle)
                            .icon(IconName::Close)
                            .accessibility_label("Close")
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(Cancel), cx);
                            }),
                    ),
            )
            .child(
                div().flex_1().overflow_hidden().child(
                    v_flex()
                        .size_full()
                        .overflow_y_scrollbar()
                        .pl(paddings.left)
                        .pr(paddings.right)
                        .children(self.children),
                ),
            )
            .when_some(self.footer, |this, footer| {
                this.child(
                    h_flex()
                        .justify_between()
                        .px_4()
                        .py_3()
                        .w_full()
                        .child(footer),
                )
            })
            .with_animation(
                "slide",
                Animation::new(Duration::from_secs_f64(0.15)),
                move |this, delta| {
                    let y = px(-100.) + delta * px(100.);
                    this.map(|this| match side {
                        Side::Top => this.top(top + y),
                        Side::Right => this.right(y),
                        Side::Bottom => this.bottom(y),
                        Side::Left => this.left(y),
                    })
                },
            );
        let surface = surface.text_selection_scope(self.selection_scope);

        let (escape, press) = (self.dismiss.clone(), self.dismiss);
        let closable = self.closable;
        anchored().position(point(px(0.), px(0.))).child(
            div()
                .id("sheet")
                .test_support()
                .absolute()
                .top(frame_insets.top)
                .left(frame_insets.left)
                .w(size.width)
                .h(size.height)
                .key_context(CONTEXT)
                .track_focus(&self.focus)
                .focus_trap("sheet", &self.focus)
                .on_action(move |_: &Cancel, window, cx| {
                    cx.propagate();
                    escape(window, cx);
                })
                .child(overlay)
                .when(self.overlay, |this| {
                    this.child(div().absolute().inset_0().on_any_mouse_down(
                        move |event, window, cx| {
                            cx.stop_propagation();
                            if closable && event.button == MouseButton::Left {
                                press(window, cx);
                            }
                        },
                    ))
                })
                .child(surface),
        )
    }
}
