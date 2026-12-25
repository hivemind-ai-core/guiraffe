use super::{Tab, base::Tabs};
use guiraffe_components::kit::{
    ActiveTheme, InteractiveElementExt as _, base::spring, h_flex, scroll::ScrollableMask,
};
use guiraffe_gpui::{
    AnyElement, App, ElementId, Entity, EntityId, InteractiveElement, IntoElement, ParentElement,
    Pixels, RenderOnce, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled,
    Window, div, point, prelude::FluentBuilder as _, px,
};
use std::rc::Rc;

#[derive(IntoElement)]
pub struct TabBar {
    id: ElementId,
    base: Tabs,
    scroll_handle: Option<ScrollHandle>,
    prefix: Option<AnyElement>,
    suffix: Option<AnyElement>,
    children: Vec<Tab>,
    last_empty_space: Option<AnyElement>,
}
impl TabBar {
    pub fn new(id: impl Into<ElementId>) -> Self {
        let id = id.into();
        Self {
            base: Tabs::new(id.clone()),
            id,
            scroll_handle: None,
            prefix: None,
            suffix: None,
            children: Vec::new(),
            last_empty_space: None,
        }
    }
    pub fn track_scroll(mut self, handle: &ScrollHandle) -> Self {
        self.scroll_handle = Some(handle.clone());
        self
    }
    pub fn prefix(mut self, el: impl IntoElement) -> Self {
        self.prefix = Some(el.into_any_element());
        self
    }
    pub fn suffix(mut self, el: impl IntoElement) -> Self {
        self.suffix = Some(el.into_any_element());
        self
    }
    pub fn last_empty_space(mut self, el: impl IntoElement) -> Self {
        self.last_empty_space = Some(el.into_any_element());
        self
    }
    pub fn children(mut self, tabs: impl IntoIterator<Item = Tab>) -> Self {
        self.children.extend(tabs);
        self
    }
}
impl Styled for TabBar {
    fn style(&mut self) -> &mut guiraffe_gpui::StyleRefinement {
        self.base.style()
    }
}
impl RenderOnce for TabBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let num_tabs = self.children.len();
        let scroll_handle = self.scroll_handle.clone().unwrap_or_else(|| {
            window
                .use_keyed_state(format!("{}-scroll", self.id), cx, |_, _| {
                    ScrollHandle::new()
                })
                .read(cx)
                .clone()
        });
        let reveal = TabReveal {
            spring_id: format!("{}-reveal", self.id).into(),
            target: window.use_keyed_state(format!("{}-reveal", self.id), cx, |_, _| None),
            scroll_handle: scroll_handle.clone(),
            view: window.current_view(),

            peek: px(32.),
            num_tabs,
        };
        reveal.advance(window, cx);
        let prefix = self.prefix.is_some();
        let tabs = self.children.into_iter().enumerate().map(|(ix, mut tab)| {
            if let Some(handler) = tab.on_click.take() {
                let reveal = reveal.clone();
                tab.on_click = Some(Rc::new(move |event, window, cx| {
                    reveal.reveal(ix, cx);
                    handler(event, window, cx);
                }));
            }
            tab.position(ix, num_tabs, prefix)
        });
        self.base
            .group("tab-bar")
            .relative()
            .flex()
            .items_center()
            .bg(cx.theme().tokens.tab_bar)
            .text_color(cx.theme().tab_foreground)
            .child(
                div()
                    .id("border-b")
                    .absolute()
                    .left_0()
                    .bottom_0()
                    .size_full()
                    .border_b_1()
                    .border_color(cx.theme().border),
            )
            .children(self.prefix)
            .child(
                h_flex()
                    .id("tabs")
                    .flex_1()
                    .min_w_0()
                    .overflow_x_hidden()
                    .child(
                        h_flex()
                            .id("tabs-inner")
                            .flex_1()
                            .relative()
                            .overflow_x_scroll()
                            .lock_scroll_axis()
                            .track_scroll(&scroll_handle)
                            .children(tabs)
                            .when(self.suffix.is_some(), |el| {
                                el.children(self.last_empty_space)
                            }),
                    )
                    .child(ScrollableMask::vertical_wheel(&scroll_handle)),
            )
            .children(self.suffix)
    }
}
/// Scrolls a clicked tab into view, the way an `NSScrollView` reveals a
/// clicked row, and leaves part of the tab beyond it showing so the strip
/// visibly continues. Only a click starts this; selection, tab and layout
/// changes leave the offset where the user put it.
#[derive(Clone)]
struct TabReveal {
    spring_id: SharedString,
    /// The offset a reveal is travelling to, while one is.
    target: Entity<Option<RevealTarget>>,
    scroll_handle: ScrollHandle,
    view: EntityId,
    /// How much of the neighbouring tab stays visible.
    peek: Pixels,
    num_tabs: usize,
}

#[derive(Clone, Copy)]
struct RevealTarget {
    to: Pixels,
    /// The offset the previous frame set, `None` before the first frame.
    last: Option<Pixels>,
}

impl TabReveal {
    fn reveal(&self, ix: usize, cx: &mut App) {
        let Some(to) = self.offset_revealing(ix) else {
            return;
        };
        let running = self.target.read(cx).is_some();
        if !running && to == self.scroll_handle.offset().x {
            return;
        }
        self.target.update(cx, |target, _| match target {
            // Retargeting keeps the spring's velocity.
            Some(target) => target.to = to,
            None => *target = Some(RevealTarget { to, last: None }),
        });
        cx.notify(self.view);
    }

    /// The horizontal offset that shows tab `ix` and `peek` of each neighbour,
    /// moving as little as possible. The tab itself wins on a narrow bar.
    fn offset_revealing(&self, ix: usize) -> Option<Pixels> {
        let handle = &self.scroll_handle;
        let viewport = handle.bounds();
        let tab = handle.bounds_for_item(ix)?;
        let max = handle.max_offset().x;
        // Child bounds are laid out unscrolled: content at x is on screen at
        // x + offset, so the visible content spans `viewport - offset`.
        let want_left = match ix.checked_sub(1).and_then(|ix| handle.bounds_for_item(ix)) {
            Some(prev) => (prev.right() - self.peek).max(prev.left()),
            None => viewport.left(),
        };
        let want_right = match (ix + 1 < self.num_tabs)
            .then(|| handle.bounds_for_item(ix + 1))
            .flatten()
        {
            Some(next) => (next.left() + self.peek).min(next.right()),
            None => viewport.right() + max,
        };

        let mut offset = handle.offset().x;
        let show_left = |offset: &mut Pixels, left: Pixels| {
            if left < viewport.left() - *offset {
                *offset = viewport.left() - left;
            }
        };
        let show_right = |offset: &mut Pixels, right: Pixels| {
            if right > viewport.right() - *offset {
                *offset = viewport.right() - right;
            }
        };
        // Whichever is applied last wins: the neighbour the click heads
        // toward over the one behind it, and the tab over both.
        if tab.center().x + offset > viewport.center().x {
            show_left(&mut offset, want_left);
            show_right(&mut offset, want_right);
        } else {
            show_right(&mut offset, want_right);
            show_left(&mut offset, want_left);
        }
        show_right(&mut offset, tab.right());
        show_left(&mut offset, tab.left());
        Some(offset.min(px(0.)).max(-max))
    }

    /// Steps a running reveal by one frame.
    fn advance(&self, window: &mut Window, cx: &mut App) {
        let Some(target) = *self.target.read(cx) else {
            return;
        };
        let offset = self.scroll_handle.offset();
        // A wheel or trackpad scroll since the last frame hands the strip back.
        if target.last.is_some_and(|last| last != offset.x) {
            self.target.update(cx, |target, _| *target = None);
            return;
        }

        let policy = cx.theme().motion_tokens().spring_move;
        if target.last.is_none() {
            // Start from where the strip is, not where a previous reveal ended.
            spring(
                self.spring_id.clone(),
                offset.x,
                policy.with_travel(false),
                window,
                cx,
            );
        }
        let x = spring(self.spring_id.clone(), target.to, policy, window, cx);
        self.scroll_handle.set_offset(point(x, offset.y));
        self.target.update(cx, |state, _| {
            *state = (x != target.to).then_some(RevealTarget {
                last: Some(x),
                ..target
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guiraffe_components::kit::scroll::ScrollableElement as _;
    use guiraffe_gpui::{Context, Modifiers, Render, TestAppContext};
    fn draw(cx: &mut guiraffe_gpui::VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    use guiraffe_components::kit::Selectable as _;
    struct ScrollHarness {
        scroll_handle: ScrollHandle,
    }

    struct DynamicScrollHarness {
        scroll_handle: ScrollHandle,
        tabs: usize,
        selected_index: usize,
    }

    struct ManualScrollHarness {
        scroll_handle: ScrollHandle,
        tabs: usize,
        selected_index: usize,
        label: &'static str,
        top: Pixels,
    }

    impl ScrollHarness {
        fn tabs() -> impl Iterator<Item = Tab> {
            (0..5).map(|ix| {
                Tab::new()
                    .w(px(60.))
                    .child(format!("Tab {ix}"))
                    .debug_selector(move || format!("tab-{ix}"))
            })
        }
    }

    impl Render for ScrollHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(100.)).child(
                TabBar::new("scrolling-tabs")
                    .w_full()
                    .suffix(div().w_3())
                    .last_empty_space(div().w_3())
                    .track_scroll(&self.scroll_handle)
                    .children(
                        Self::tabs()
                            .enumerate()
                            .map(|(ix, tab)| tab.selected(4 == ix)),
                    ),
            )
        }
    }

    impl DynamicScrollHarness {
        fn tabs(&self) -> impl Iterator<Item = Tab> {
            (0..self.tabs).map(|ix| {
                Tab::new()
                    .w(px(60.))
                    .child(format!("Tab {ix}"))
                    .debug_selector(move || format!("dynamic-tab-{ix}"))
            })
        }
    }

    impl Render for DynamicScrollHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(100.))
                .debug_selector(|| "dynamic-bar".into())
                .child(
                    TabBar::new("dynamic-scrolling-tabs")
                        .w_full()
                        .suffix(div().w_3())
                        .last_empty_space(div().w_3())
                        .track_scroll(&self.scroll_handle)
                        .children(
                            self.tabs()
                                .enumerate()
                                .map(|(ix, tab)| tab.selected(self.selected_index == ix)),
                        ),
                )
        }
    }

    impl ManualScrollHarness {
        fn tabs(&self) -> impl Iterator<Item = Tab> {
            let width = if self.label == "old" {
                px(60.)
            } else {
                px(120.)
            };
            let label = self.label;
            (0..self.tabs).map(move |ix| {
                Tab::new()
                    .w(width)
                    .child(format!("Tab {ix} {label}"))
                    .debug_selector(move || format!("manual-tab-{ix}"))
            })
        }
    }

    impl Render for ManualScrollHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(160.)).h(px(40.)).child(
                div().relative().top(self.top).w_full().child(
                    TabBar::new("manual-scrolling-tabs")
                        .w_full()
                        .suffix(div().w_3())
                        .last_empty_space(div().w_3())
                        .track_scroll(&self.scroll_handle)
                        .children(
                            self.tabs()
                                .enumerate()
                                .map(|(ix, tab)| tab.selected(self.selected_index == ix)),
                        ),
                ),
            )
        }
    }

    #[guiraffe_gpui::test]
    fn scrolling_to_a_tab_uses_logical_tab_indices(cx: &mut TestAppContext) {
        cx.update(guiraffe_components::kit::theme::init);
        let scroll_handle = ScrollHandle::new();
        let (_, cx) = cx.add_window_view({
            let scroll_handle = scroll_handle.clone();
            move |_, _| ScrollHarness { scroll_handle }
        });

        draw(cx);
        draw(cx);
        assert_eq!(scroll_handle.offset().x, px(0.));
        scroll_handle.scroll_to_item(4);
        draw(cx);
        draw(cx);

        let viewport = scroll_handle.bounds();
        let last_tab = cx.debug_bounds("tab-4").expect("tab bounds");
        assert!(
            last_tab.left() >= viewport.left(),
            "last tab {last_tab:?} is left of viewport {viewport:?}, offset {:?}",
            scroll_handle.offset()
        );
        assert!(
            last_tab.right() <= viewport.right(),
            "last tab {last_tab:?} is right of viewport {viewport:?}, offset {:?}",
            scroll_handle.offset()
        );
        assert_eq!(scroll_handle.children_count(), 6);
    }

    #[guiraffe_gpui::test]
    fn scrolling_to_a_new_tab_preserves_the_explicit_target(cx: &mut TestAppContext) {
        cx.update(guiraffe_components::kit::theme::init);
        let scroll_handle = ScrollHandle::new();
        let (view, cx) = cx.add_window_view({
            let scroll_handle = scroll_handle.clone();
            move |_, _| DynamicScrollHarness {
                scroll_handle,
                tabs: 4,
                selected_index: 3,
            }
        });

        draw(cx);
        draw(cx);

        view.update(cx, |view, cx| {
            view.tabs = 5;
            view.selected_index = 4;
            view.scroll_handle.scroll_to_item(4);
            cx.notify();
        });
        draw(cx);

        let viewport = scroll_handle.bounds();
        let last_tab = cx.debug_bounds("dynamic-tab-4").expect("tab bounds");
        assert!(last_tab.left() >= viewport.left());
        assert!(last_tab.right() <= viewport.right());
        assert_eq!(scroll_handle.children_count(), 6);
    }

    #[guiraffe_gpui::test]
    fn closing_an_unselected_trailing_tab_preserves_manual_scrolling(cx: &mut TestAppContext) {
        cx.update(guiraffe_components::kit::theme::init);
        let scroll_handle = ScrollHandle::new();
        let (view, cx) = cx.add_window_view({
            let scroll_handle = scroll_handle.clone();
            move |_, _| ManualScrollHarness {
                scroll_handle,
                tabs: 6,
                selected_index: 0,
                label: "old",
                top: px(0.),
            }
        });

        draw(cx);
        scroll_handle.set_offset(guiraffe_gpui::point(px(-100.), px(0.)));
        draw(cx);
        assert_eq!(scroll_handle.offset().x, px(-100.));

        view.update(cx, |view, cx| {
            view.tabs = 5;
            cx.notify();
        });
        draw(cx);

        assert_eq!(scroll_handle.offset().x, px(-100.));
    }

    #[guiraffe_gpui::test]
    fn changing_selection_does_not_move_manual_scrolling(cx: &mut TestAppContext) {
        cx.update(guiraffe_components::kit::theme::init);
        let scroll_handle = ScrollHandle::new();
        let (view, cx) = cx.add_window_view({
            let scroll_handle = scroll_handle.clone();
            move |_, _| ManualScrollHarness {
                scroll_handle,
                tabs: 6,
                selected_index: 0,
                label: "old",
                top: px(0.),
            }
        });

        draw(cx);
        scroll_handle.set_offset(guiraffe_gpui::point(px(-100.), px(0.)));
        draw(cx);

        view.update(cx, |view, cx| {
            view.selected_index = 5;
            cx.notify();
        });
        draw(cx);

        assert_eq!(scroll_handle.offset().x, px(-100.));
    }

    #[guiraffe_gpui::test]
    fn changing_tab_labels_does_not_move_manual_scrolling(cx: &mut TestAppContext) {
        cx.update(guiraffe_components::kit::theme::init);
        let scroll_handle = ScrollHandle::new();
        let (view, cx) = cx.add_window_view({
            let scroll_handle = scroll_handle.clone();
            move |_, _| ManualScrollHarness {
                scroll_handle,
                tabs: 6,
                selected_index: 0,
                label: "old",
                top: px(0.),
            }
        });

        draw(cx);
        scroll_handle.set_offset(guiraffe_gpui::point(px(-100.), px(0.)));
        draw(cx);

        view.update(cx, |view, cx| {
            view.label = "new";
            cx.notify();
        });
        draw(cx);

        assert_eq!(scroll_handle.offset().x, px(-100.));
    }

    #[guiraffe_gpui::test]
    fn moving_the_tab_bar_preserves_manual_scrolling(cx: &mut TestAppContext) {
        cx.update(guiraffe_components::kit::theme::init);
        let scroll_handle = ScrollHandle::new();
        let (view, cx) = cx.add_window_view({
            let scroll_handle = scroll_handle.clone();
            move |_, _| ManualScrollHarness {
                scroll_handle,
                tabs: 6,
                selected_index: 0,
                label: "old",
                top: px(0.),
            }
        });

        draw(cx);
        scroll_handle.set_offset(guiraffe_gpui::point(px(-100.), px(0.)));
        draw(cx);
        assert_eq!(scroll_handle.offset().x, px(-100.));
        let viewport_size = scroll_handle.bounds().size;

        view.update(cx, |view, cx| {
            view.top = px(20.);
            cx.notify();
        });
        draw(cx);

        assert_eq!(scroll_handle.bounds().size, viewport_size);
        assert_eq!(scroll_handle.offset().x, px(-100.));
    }

    struct ClickRevealHarness {
        scroll_handle: Option<ScrollHandle>,
    }

    impl Render for ClickRevealHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            // Neither callback notifies.
            div()
                .w(px(100.))
                .debug_selector(|| "click-bar".into())
                .child(
                    TabBar::new("click-reveal-tabs")
                        .w_full()
                        .when_some(self.scroll_handle.as_ref(), |tabs, handle| {
                            tabs.track_scroll(handle)
                        })
                        .children((0..5).map(|ix| {
                            Tab::new()
                                .w(px(60.))
                                .child(format!("Tab {ix}"))
                                .debug_selector(move || format!("click-tab-{ix}"))
                                .on_click(|_, _, _| {})
                        })),
                )
        }
    }

    fn click_reveal_harness(
        cx: &mut TestAppContext,

        scroll_handle: Option<ScrollHandle>,
        reduce_motion: bool,
    ) -> &mut guiraffe_gpui::VisualTestContext {
        cx.update(|cx| {
            guiraffe_components::kit::theme::init(cx);
            cx.set_reduce_motion(reduce_motion);
        });
        let (_, cx) = cx.add_window_view(move |_, _| ClickRevealHarness { scroll_handle });
        draw(cx);
        cx
    }

    fn next_frame(cx: &mut guiraffe_gpui::VisualTestContext) {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        draw(cx);
    }

    #[guiraffe_gpui::test]
    fn clicking_a_clipped_tab_reveals_it_and_part_of_the_next(cx: &mut TestAppContext) {
        {
            let cx = click_reveal_harness(cx, None, true);
            let bar = cx.debug_bounds("click-bar").expect("test fixture");
            let tab = cx.debug_bounds("click-tab-1").expect("test fixture");
            assert!(tab.right() > bar.right(), "tab 1 starts clipped");

            cx.simulate_click(tab.center(), Modifiers::default());
            draw(cx);

            let tab = cx.debug_bounds("click-tab-1").expect("test fixture");
            let next = cx.debug_bounds("click-tab-2").expect("test fixture");
            assert!(tab.left() >= bar.left() && tab.right() <= bar.right());
            assert_eq!(bar.right() - next.left(), px(32.));
        }
    }

    #[guiraffe_gpui::test]
    fn clicking_the_last_tab_reveals_the_end_of_the_bar(cx: &mut TestAppContext) {
        let scroll_handle = ScrollHandle::new();
        let cx = click_reveal_harness(cx, Some(scroll_handle.clone()), true);
        scroll_handle.set_offset(guiraffe_gpui::point(px(-160.), px(0.)));
        draw(cx);

        let tab = cx.debug_bounds("click-tab-4").expect("test fixture");
        cx.simulate_click(
            tab.origin + guiraffe_gpui::point(px(10.), px(10.)),
            Modifiers::default(),
        );
        draw(cx);

        assert_eq!(scroll_handle.offset().x, -scroll_handle.max_offset().x);
    }

    #[guiraffe_gpui::test]
    fn reveal_animates_and_yields_to_manual_scrolling(cx: &mut TestAppContext) {
        let scroll_handle = ScrollHandle::new();
        let cx = click_reveal_harness(cx, Some(scroll_handle.clone()), false);

        let tab = cx.debug_bounds("click-tab-1").expect("test fixture");
        cx.simulate_click(tab.center(), Modifiers::default());
        draw(cx);
        next_frame(cx);
        let moving = scroll_handle.offset().x;
        assert!(
            moving < px(0.) && moving > px(-52.),
            "mid-flight at {moving:?}"
        );

        // The user scrolls while the reveal is still travelling.
        wheel(
            cx,
            scroll_handle.bounds().center(),
            guiraffe_gpui::ScrollDelta::Lines(point(0., 1.)),
            guiraffe_gpui::TouchPhase::Moved,
        );
        let manual = scroll_handle.offset().x;
        assert!(manual > moving);
        let after_wheel = cx.debug_bounds("click-tab-1").expect("test fixture");
        for _ in 0..30 {
            next_frame(cx);
        }
        assert_eq!(scroll_handle.offset().x, manual);
        assert_eq!(
            cx.debug_bounds("click-tab-1").expect("test fixture"),
            after_wheel
        );

        // A new click travels all the way.
        cx.simulate_click(
            tab.center() - guiraffe_gpui::point(px(10.), px(0.)),
            Modifiers::default(),
        );
        for _ in 0..60 {
            next_frame(cx);
        }
        assert_eq!(scroll_handle.offset().x, px(-52.));
    }

    struct WheelHarness {
        scroll_handle: Option<ScrollHandle>,
    }

    fn wheel_tabs(handle: Option<&ScrollHandle>, tabs: usize) -> TabBar {
        TabBar::new("wheel-tabs")
            .w_full()
            .when_some(handle, |tabs, handle| tabs.track_scroll(handle))
            .children((0..tabs).map(|ix| {
                Tab::new()
                    .w(px(60.))
                    .child(format!("Tab {ix}"))
                    .debug_selector(move || format!("wheel-tab-{ix}"))
            }))
    }

    impl Render for WheelHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(160.))
                .debug_selector(|| "wheel-bar".into())
                .child(wheel_tabs(self.scroll_handle.as_ref(), 6))
        }
    }

    fn wheel(
        cx: &mut guiraffe_gpui::VisualTestContext,
        position: guiraffe_gpui::Point<Pixels>,
        delta: guiraffe_gpui::ScrollDelta,
        touch_phase: guiraffe_gpui::TouchPhase,
    ) {
        cx.simulate_event(guiraffe_gpui::ScrollEvent {
            position,
            delta,
            touch_phase,
            ..Default::default()
        });
        draw(cx);
    }

    #[guiraffe_gpui::test]
    fn vertical_mouse_wheel_scrolls_with_and_without_a_tracked_handle(cx: &mut TestAppContext) {
        cx.update(guiraffe_components::kit::theme::init);
        {
            for tracked in [false, true] {
                let scroll_handle = tracked.then(ScrollHandle::new);
                let (_, cx) = cx.add_window_view({
                    let scroll_handle = scroll_handle.clone();
                    move |_, _| WheelHarness { scroll_handle }
                });
                draw(cx);
                draw(cx);
                let bar = cx.debug_bounds("wheel-bar").expect("test fixture");
                let first_before = cx.debug_bounds("wheel-tab-0").expect("test fixture");
                let last_before = cx.debug_bounds("wheel-tab-5").expect("test fixture");
                assert!(last_before.left() > bar.right(), "tracked: {tracked}");

                wheel(
                    cx,
                    first_before.center(),
                    guiraffe_gpui::ScrollDelta::Lines(point(0., -100.)),
                    guiraffe_gpui::TouchPhase::Moved,
                );
                let first_after = cx.debug_bounds("wheel-tab-0").expect("test fixture");
                let last_after = cx.debug_bounds("wheel-tab-5").expect("test fixture");
                assert!(
                    first_after.left() < first_before.left(),
                    "tracked: {tracked}, bar {bar:?}, first {first_before:?}, after {first_after:?}"
                );
                assert!(last_after.left() >= bar.left() && last_after.right() <= bar.right());
                if let Some(handle) = &scroll_handle {
                    assert_eq!(handle.offset().x, -handle.max_offset().x);
                    assert_eq!(handle.offset().y, px(0.));
                }

                wheel(
                    cx,
                    first_before.center(),
                    guiraffe_gpui::ScrollDelta::Lines(point(0., 100.)),
                    guiraffe_gpui::TouchPhase::Moved,
                );
                assert_eq!(
                    cx.debug_bounds("wheel-tab-0").expect("test fixture"),
                    first_before
                );
                if let Some(handle) = &scroll_handle {
                    assert_eq!(handle.offset(), point(px(0.), px(0.)));
                }
            }
        }
    }

    #[derive(Clone)]
    enum WheelParent {
        Div(ScrollHandle),
        List(guiraffe_gpui::ListState),
        Scrollable,
    }

    impl WheelParent {
        fn offset(&self) -> Option<(usize, Pixels)> {
            match self {
                Self::Div(handle) => Some((0, -handle.offset().y)),
                Self::List(state) => {
                    let offset = state.logical_scroll_top();
                    Some((offset.item_ix, offset.offset_in_item))
                }
                // Component Scrollable keeps its viewport handle private. Its
                // actual movement is checked through the tab's rendered Y bound.
                Self::Scrollable => None,
            }
        }
    }

    struct NestedWheelHarness {
        parent: WheelParent,
        scroll_handle: ScrollHandle,
        tabs: usize,
    }

    impl Render for NestedWheelHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            match &self.parent {
                WheelParent::Div(parent) => guiraffe_components::kit::v_flex()
                    .id("wheel-parent")
                    .w(px(160.))
                    .h(px(100.))
                    .overflow_y_scroll()
                    .lock_scroll_axis()
                    .track_scroll(parent)
                    .child(
                        div()
                            .w_full()
                            .h(px(60.))
                            .flex_shrink_0()
                            .child(wheel_tabs(Some(&self.scroll_handle), self.tabs)),
                    )
                    .child(div().h(px(400.)).flex_shrink_0())
                    .into_any_element(),
                WheelParent::Scrollable => guiraffe_components::kit::v_flex()
                    .w(px(160.))
                    .h(px(100.))
                    .child(
                        div()
                            .w_full()
                            .h(px(60.))
                            .flex_shrink_0()
                            .child(wheel_tabs(Some(&self.scroll_handle), self.tabs)),
                    )
                    .child(div().h(px(400.)).flex_shrink_0())
                    .overflow_y_scrollbar()
                    .into_any_element(),
                WheelParent::List(parent) => {
                    let handle = self.scroll_handle.clone();
                    let tabs = self.tabs;
                    div()
                        .w(px(160.))
                        .h(px(100.))
                        .child(
                            guiraffe_gpui::list(parent.clone(), move |ix, _, _| {
                                if ix == 0 {
                                    div()
                                        .w_full()
                                        .h(px(60.))
                                        .child(wheel_tabs(Some(&handle), tabs))
                                        .into_any_element()
                                } else {
                                    div().w_full().h(px(40.)).into_any_element()
                                }
                            })
                            .w_full()
                            .h_full(),
                        )
                        .into_any_element()
                }
            }
        }
    }

    #[guiraffe_gpui::test]
    fn vertical_mouse_wheel_uses_tabs_before_scrolling_ancestors(cx: &mut TestAppContext) {
        cx.update(guiraffe_components::kit::theme::init);
        for parent_kind in 0..3 {
            for (tabs, at_end) in [(6, false), (6, true), (1, false)] {
                let scroll_handle = ScrollHandle::new();
                let parent = match parent_kind {
                    0 => WheelParent::Div(ScrollHandle::new()),
                    1 => WheelParent::List(
                        guiraffe_gpui::ListState::new(
                            10,
                            guiraffe_gpui::ListAlignment::Top,
                            px(0.),
                        )
                        .measure_all(),
                    ),
                    _ => WheelParent::Scrollable,
                };
                let (_, cx) = cx.add_window_view({
                    let scroll_handle = scroll_handle.clone();
                    let parent = parent.clone();
                    move |_, _| NestedWheelHarness {
                        parent,
                        scroll_handle,
                        tabs,
                    }
                });
                draw(cx);
                draw(cx);
                if let WheelParent::List(state) = &parent {
                    assert!(state.max_offset_for_scrollbar().y > px(0.));
                }
                if at_end {
                    scroll_handle.set_offset(point(-scroll_handle.max_offset().x, px(0.)));
                    draw(cx);
                }
                let before_x = scroll_handle.offset().x;
                let first_before = cx.debug_bounds("wheel-tab-0").expect("test fixture");
                let position = scroll_handle.bounds().center();
                assert_eq!(parent.offset().unwrap_or_default(), (0, px(0.)));
                wheel(
                    cx,
                    position,
                    guiraffe_gpui::ScrollDelta::Lines(point(0., -1.)),
                    guiraffe_gpui::TouchPhase::Moved,
                );
                let first_after = cx.debug_bounds("wheel-tab-0").expect("test fixture");
                if tabs > 1 && !at_end {
                    assert!(scroll_handle.offset().x < before_x);
                    assert!(first_after.left() < first_before.left());
                    assert_eq!(parent.offset().unwrap_or_default(), (0, px(0.)));
                    assert_eq!(first_after.top(), first_before.top());
                } else {
                    assert_eq!(scroll_handle.offset().x, before_x);
                    if let Some(offset) = parent.offset() {
                        assert_ne!(
                            offset,
                            (0, px(0.)),
                            "parent {parent_kind}, tabs {tabs}, at_end {at_end}, before_x {before_x:?}, first_before {first_before:?}, after {first_after:?}"
                        );
                    }
                    assert!(first_after.top() < first_before.top());
                }
            }
        }
    }

    struct WheelLineHeightHarness {
        scroll_handle: ScrollHandle,
        font_size: Pixels,
        line_height: Pixels,
    }

    impl Render for WheelLineHeightHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            // The scroll viewport inherits these values. Tab's own label styling
            // is below that viewport and must not determine its wheel distance.
            div()
                .w(px(160.))
                .h(px(64.))
                .text_size(self.font_size)
                .line_height(self.line_height)
                .child(wheel_tabs(Some(&self.scroll_handle), 6))
        }
    }

    #[guiraffe_gpui::test]
    fn vertical_mouse_wheel_uses_the_scroll_viewports_inherited_line_height(
        cx: &mut TestAppContext,
    ) {
        cx.update(guiraffe_components::kit::theme::init);
        for (font_size, line_height) in [(px(12.), px(18.)), (px(24.), px(48.))] {
            let scroll_handle = ScrollHandle::new();
            let (_, cx) = cx.add_window_view({
                let scroll_handle = scroll_handle.clone();
                move |_, _| WheelLineHeightHarness {
                    scroll_handle,
                    font_size,
                    line_height,
                }
            });
            draw(cx);
            draw(cx);
            let first_before = cx.debug_bounds("wheel-tab-0").expect("test fixture");
            assert!(scroll_handle.max_offset().x > line_height);
            assert_eq!(scroll_handle.offset(), point(px(0.), px(0.)));

            // Use actual tab geometry: a wrapping div can have zero auto height
            // while its overflowing children still paint and accept input.
            let position = first_before.center();
            wheel(
                cx,
                position,
                guiraffe_gpui::ScrollDelta::Lines(point(0., -1.)),
                guiraffe_gpui::TouchPhase::Moved,
            );
            assert_eq!(
                scroll_handle.offset(),
                point(-line_height, px(0.)),
                "font {font_size:?}, line height {line_height:?}"
            );
            let first_after = cx.debug_bounds("wheel-tab-0").expect("test fixture");
            assert_eq!(first_after.left() - first_before.left(), -line_height);
            assert_eq!(first_after.top(), first_before.top());

            wheel(
                cx,
                position,
                guiraffe_gpui::ScrollDelta::Lines(point(0., 1.)),
                guiraffe_gpui::TouchPhase::Moved,
            );
            assert_eq!(scroll_handle.offset(), point(px(0.), px(0.)));
            assert_eq!(
                cx.debug_bounds("wheel-tab-0").expect("test fixture"),
                first_before
            );
        }
    }

    struct WheelHitboxHarness {
        scroll_handle: ScrollHandle,
        occluded: bool,
    }

    impl Render for WheelHitboxHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .relative()
                .w(px(240.))
                .h(px(64.))
                .child(
                    wheel_tabs(Some(&self.scroll_handle), 6)
                        .prefix(
                            div()
                                .w(px(40.))
                                .h(px(32.))
                                .debug_selector(|| "wheel-prefix".into())
                                .child("P"),
                        )
                        .suffix(
                            div()
                                .w(px(40.))
                                .h(px(32.))
                                .debug_selector(|| "wheel-suffix".into())
                                .child("S"),
                        ),
                )
                .when(self.occluded, |this| {
                    this.child(
                        div()
                            .absolute()
                            .inset_0()
                            .occlude()
                            .debug_selector(|| "wheel-occluder".into()),
                    )
                })
        }
    }

    #[guiraffe_gpui::test]
    fn vertical_mouse_wheel_respects_the_viewport_and_occluding_surfaces(cx: &mut TestAppContext) {
        cx.update(guiraffe_components::kit::theme::init);
        let scroll_handle = ScrollHandle::new();
        let (view, cx) = cx.add_window_view({
            let scroll_handle = scroll_handle.clone();
            move |_, _| WheelHitboxHarness {
                scroll_handle,
                occluded: false,
            }
        });
        draw(cx);
        draw(cx);
        let first_before = cx.debug_bounds("wheel-tab-0").expect("test fixture");
        assert!(scroll_handle.max_offset().x > px(0.));
        assert_eq!(scroll_handle.offset(), point(px(0.), px(0.)));

        for selector in ["wheel-prefix", "wheel-suffix"] {
            let position = cx.debug_bounds(selector).expect("test fixture").center();
            assert!(!scroll_handle.bounds().contains(&position));
            wheel(
                cx,
                position,
                guiraffe_gpui::ScrollDelta::Lines(point(0., -1.)),
                guiraffe_gpui::TouchPhase::Moved,
            );
            assert_eq!(scroll_handle.offset(), point(px(0.), px(0.)));
            assert_eq!(
                cx.debug_bounds("wheel-tab-0").expect("test fixture"),
                first_before
            );
        }

        view.update(cx, |view, cx| {
            view.occluded = true;
            cx.notify();
        });
        draw(cx);
        let position = scroll_handle.bounds().center();
        let occluder = cx.debug_bounds("wheel-occluder").expect("test fixture");
        assert!(occluder.size.width > px(0.) && occluder.size.height > px(0.));
        assert!(occluder.contains(&position));
        wheel(
            cx,
            position,
            guiraffe_gpui::ScrollDelta::Lines(point(0., -1.)),
            guiraffe_gpui::TouchPhase::Moved,
        );
        assert_eq!(scroll_handle.offset(), point(px(0.), px(0.)));
        assert_eq!(
            cx.debug_bounds("wheel-tab-0").expect("test fixture"),
            first_before
        );

        view.update(cx, |view, cx| {
            view.occluded = false;
            cx.notify();
        });
        draw(cx);
        wheel(
            cx,
            position,
            guiraffe_gpui::ScrollDelta::Lines(point(0., -1.)),
            guiraffe_gpui::TouchPhase::Moved,
        );
        assert!(scroll_handle.offset().x < px(0.));
        let first_after = cx.debug_bounds("wheel-tab-0").expect("test fixture");
        assert!(first_after.left() < first_before.left());
        assert_eq!(first_after.top(), first_before.top());
    }

    #[guiraffe_gpui::test]
    fn tabs_report_controlled_state(cx: &mut TestAppContext) {
        use guiraffe_gpui::test::TestWindowExt as _;
        struct Form(usize);
        impl Render for Form {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                TabBar::new("settings-tabs").children(
                    ["General", "Advanced"]
                        .into_iter()
                        .enumerate()
                        .map(|(index, name)| {
                            Tab::new()
                                .child(name)
                                .selected(self.0 == index)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.0 = index;
                                    cx.notify();
                                }))
                        }),
                )
            }
        }
        cx.update(guiraffe_components::init);
        let (_, cx) = cx.add_window_view(|_, _| Form(0));
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.within("settings-tabs").find(0usize).selected(),
                Some(true)
            );
            window.within("settings-tabs").click(1usize, cx);
            assert_eq!(
                window.within("settings-tabs").find(0usize).selected(),
                Some(false)
            );
            assert_eq!(
                window.within("settings-tabs").find(1usize).selected(),
                Some(true)
            );
        });
    }
}
