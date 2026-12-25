//! API conventions §12.5 interaction tests for ActionIcon, close_button and Pill remove.
use std::{cell::Cell, rc::Rc};

use guiraffe_components::kit::input::{Input, InputState};
use guiraffe_components::{ActionIcon, Pill, close_button};
use guiraffe_core::focus_scope;
use guiraffe_gpui::{
    AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, Role, Styled, TestAppContext, VisualTestContext, Window, div, px,
    test::{TestQueryExt, TestWindowExt},
};
use guiraffe_icons::IconName;
use guiraffe_test::layout::{assert_same_bounds, capture};

struct Host {
    input: Entity<InputState>,
    hits: Rc<Cell<u32>>,
    disabled_hits: Rc<Cell<u32>>,
    removed: Rc<Cell<u32>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (h, d, r) = (
            self.hits.clone(),
            self.disabled_hits.clone(),
            self.removed.clone(),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().w(px(200.)).child(Input::new(&self.input)))
            .child(focus_scope(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        div().debug_selector(|| "fav-box".into()).child(
                            ActionIcon::new("fav", IconName::Heart)
                                .label("Favorite")
                                .on_click(move |_, _, _| h.set(h.get() + 1)),
                        ),
                    )
                    .child(
                        ActionIcon::new("off", IconName::Star)
                            .label("Starred")
                            .disabled(true)
                            .on_click(move |_, _, _| d.set(d.get() + 1)),
                    )
                    .child(
                        div()
                            .debug_selector(|| "close-box".into())
                            .child(close_button("close")),
                    )
                    .child(Pill::new("pill", "Rust").on_remove(move |_, _, _| r.set(r.get() + 1))),
            ))
    }
}

fn setup(cx: &mut TestAppContext) -> (&mut VisualTestContext, Entity<Host>, FocusHandle) {
    cx.update(guiraffe_components::init);
    let (host, vcx) = cx.add_window_view(|window, cx| Host {
        input: cx.new(|cx| InputState::new(window, cx)),
        hits: Rc::default(),
        disabled_hits: Rc::default(),
        removed: Rc::default(),
    });
    vcx.run_until_parked();
    let handle = vcx.update(|window, cx| {
        let h = host.read(cx).input.focus_handle(cx);
        window.focus(&h, cx);
        h
    });
    vcx.run_until_parked();
    (vcx, host, handle)
}

#[guiraffe_gpui::test]
fn click_fires_without_taking_focus(cx: &mut TestAppContext) {
    let (vcx, host, input) = setup(cx);
    vcx.update(|window, cx| {
        window.click("fav", cx);
        assert!(input.is_focused(window), "ActionIcon click stole focus");
    });
    assert_eq!(host.read_with(vcx, |h, _| h.hits.get()), 1);
}

#[guiraffe_gpui::test]
fn disabled_suppresses_click_and_is_exposed(cx: &mut TestAppContext) {
    let (vcx, host, input) = setup(cx);
    vcx.update(|window, cx| {
        window.click("off", cx);
        assert!(input.is_focused(window));
        let off = window.find("off");
        assert_eq!(off.disabled(), Some(true));
        assert_eq!(window.find("fav").disabled(), None);
    });
    assert_eq!(host.read_with(vcx, |h, _| h.disabled_hits.get()), 0);
}

#[guiraffe_gpui::test]
fn keyboard_activation_inside_focus_scope(cx: &mut TestAppContext) {
    let (vcx, host, input) = setup(cx);
    vcx.update(|window, cx| {
        window.focus_next(cx);
        window.render_frame(cx);
        assert!(!input.is_focused(window));
        assert_eq!(
            window.find("fav").focused(),
            Some(true),
            "Tab reaches ActionIcon"
        );
        window.press("enter", cx);
        window.press("space", cx);
        // The disabled icon is skipped: next stop is the close button.
        window.focus_next(cx);
        window.render_frame(cx);
        assert_ne!(window.find("off").focused(), Some(true));
        assert_eq!(window.find("close").focused(), Some(true));
    });
    assert_eq!(host.read_with(vcx, |h, _| h.hits.get()), 2);
}

#[guiraffe_gpui::test]
fn roles_and_names(cx: &mut TestAppContext) {
    let (vcx, host, _) = setup(cx);
    vcx.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find_by_label("Favorite").role(), Some(Role::Button));
        assert_eq!(window.find_by_label("Close").role(), Some(Role::Button));
        let remove = window.find_by_label("Remove Rust");
        assert_eq!(remove.role(), Some(Role::Button));
        window.click_at(
            (guiraffe_gpui::ElementId::from("pill"), "remove"),
            guiraffe_gpui::point(px(4.), px(4.)),
            cx,
        );
    });
    assert_eq!(host.read_with(vcx, |h, _| h.removed.get()), 1);
}

#[guiraffe_gpui::test]
fn focus_hover_and_press_never_move_layout(cx: &mut TestAppContext) {
    let (vcx, _, _) = setup(cx);
    let sels = ["fav-box", "close-box"];
    let base = capture(vcx, &sels);
    vcx.update(|window, cx| window.hover("fav", cx));
    assert_same_bounds(vcx, &sels, &base, "hovered");
    vcx.update(|window, cx| {
        window.focus_next(cx);
        // Any keystroke marks the modality as keyboard (as a real Tab would).
        window.press("f13", cx);
    });
    assert!(
        vcx.debug_bounds("focus-ring").is_some(),
        "focus-visible ring drawn"
    );
    assert_same_bounds(vcx, &sels, &base, "focused via Tab");
    vcx.update(|window, cx| window.click("fav", cx));
    assert_same_bounds(vcx, &sels, &base, "clicked");
}

/// The Indicator reserves its badge overhang: the mark lies inside the wrapper, so an
/// `overflow_hidden` ancestor (Paper) never clips it.
#[guiraffe_gpui::test]
fn indicator_mark_stays_inside_its_wrapper(cx: &mut TestAppContext) {
    use guiraffe_components::{Indicator, ThemeIcon};
    struct V;
    impl Render for V {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().p(px(20.)).child(
                div().debug_selector(|| "wrap".into()).flex().child(
                    Indicator::new(ThemeIcon::new(IconName::Mail))
                        .label("12")
                        .color(guiraffe_core::ColorName::Red),
                ),
            )
        }
    }
    cx.update(guiraffe_components::init);
    let (_, vcx) = cx.add_window_view(|_, _| V);
    vcx.run_until_parked();
    let wrap = vcx.debug_bounds("wrap").expect("wrapper");
    let child = vcx
        .debug_bounds("indicator-child")
        .expect("the child of the indicator");
    // The wrapper is larger than the child on the sides of the corner the
    // mark sits in, so the mark, which reaches over that corner, still lies
    // inside the wrapper.
    assert!(
        wrap.top() <= child.top() && wrap.right() >= child.right(),
        "badge overflows its wrapper: {wrap:?} {child:?}"
    );
}

#[guiraffe_gpui::test]
fn loading_ignores_presses_and_announces_progress(cx: &mut TestAppContext) {
    struct V(Rc<Cell<u32>>);
    impl Render for V {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let hits = self.0.clone();
            div().child(
                ActionIcon::new("save", IconName::Check)
                    .label("Save")
                    .loading(true)
                    .on_click(move |_, _, _| hits.set(hits.get() + 1)),
            )
        }
    }
    cx.update(guiraffe_components::init);
    let hits: Rc<Cell<u32>> = Rc::default();
    let h = hits.clone();
    let (_, vcx) = cx.add_window_view(|_, _| V(h));
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.render_frame(cx);
        window.click("save", cx);
        let node = window.find_by_label("Save (loading)");
        assert_eq!(node.role(), Some(Role::Button));
        // Loading is not disabled: it keeps its colours and stays reachable, it just ignores presses.
        assert_eq!(node.disabled(), None);
    });
    assert_eq!(hits.get(), 0, "a loading ActionIcon ignores clicks");
}

/// A toggle ActionIcon: clicking flips it without taking focus (§12.3), its state is exposed
/// as pressed/selected (§12.4), "on" adds a shape cue (not colour only) without moving
/// layout (§12.2), and the tooltip is the accessible description and shows on hover.
#[guiraffe_gpui::test]
fn toggled_action_icon_exposes_pressed_state_and_tooltip(cx: &mut TestAppContext) {
    struct V {
        on: Rc<Cell<bool>>,
        input: Entity<InputState>,
    }
    impl Render for V {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let on = self.on.clone();
            div()
                .flex()
                .gap(px(8.))
                .child(div().w(px(200.)).child(Input::new(&self.input)))
                .child(
                    div().debug_selector(|| "toggle-box".into()).child(
                        ActionIcon::new("left", IconName::PanelLeft)
                            .label("Left panel")
                            .tooltip("Show or hide the left panel")
                            .toggled(self.on.get())
                            .on_click(move |_, _, _| on.set(!on.get())),
                    ),
                )
                .child(
                    ActionIcon::new("named-by-tooltip", IconName::PanelRight)
                        .tooltip("Right panel"),
                )
        }
    }
    cx.update(guiraffe_components::init);
    let on = Rc::new(Cell::new(false));
    let o = on.clone();
    let (view, vcx) = cx.add_window_view(|window, cx| V {
        on: o,
        input: cx.new(|cx| InputState::new(window, cx)),
    });
    vcx.run_until_parked();
    let input = vcx.update(|window, cx| {
        let h = view.read(cx).input.focus_handle(cx);
        window.focus(&h, cx);
        window.render_frame(cx);
        h
    });
    let base = capture(vcx, &["toggle-box"]);
    vcx.update(|window, cx| {
        let left = window.find_by_label("Left panel");
        assert_eq!(left.role(), Some(Role::Button));
        assert_eq!(
            left.checked(),
            Some(false),
            "exposed as a toggle, not pressed"
        );
        assert_eq!(left.selected(), Some(false));
        assert_eq!(left.description(), Some("Show or hide the left panel"));
        // Without a label the tooltip names the button.
        let right = window.find_by_label("Right panel");
        assert_eq!(right.role(), Some(Role::Button));
        assert_eq!(right.description(), None);
        assert_eq!(right.checked(), None, "not a toggle unless asked");
        window.click("left", cx);
        assert!(input.is_focused(window), "toggle click stole focus");
    });
    assert!(on.get());
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.render_frame(cx);
        let left = window.find_by_label("Left panel");
        assert_eq!(left.checked(), Some(true), "pressed");
        assert_eq!(left.selected(), Some(true));
    });
    assert!(
        vcx.debug_bounds("action-icon-toggled").is_some(),
        "the on state has a shape cue, not colour alone"
    );
    assert_same_bounds(vcx, &["toggle-box"], &base, "toggled on");
    // Hover past the show delay: the Kit tooltip appears.
    vcx.update(|window, cx| window.hover("left", cx));
    vcx.executor()
        .advance_clock(std::time::Duration::from_millis(800));
    vcx.run_until_parked();
    vcx.update(|window, cx| window.render_frame(cx));
    assert!(
        vcx.debug_bounds("action-icon-tooltip").is_some(),
        "tooltip shows on hover"
    );
}
