//! Text selection stays inside the topmost dialog or sheet.
use crate::kit::window_layers::WindowLayers;
use guiraffe_components::kit::{
    Placement, Root,
    base::TextSelection,
    text::{TextView, TextViewState},
};
use guiraffe_gpui::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement, Modifiers,
    MouseButton, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext,
    Window, div, point, px,
};
use std::time::Duration;

fn drag(
    cx: &mut VisualTestContext,
    from: guiraffe_gpui::Point<guiraffe_gpui::Pixels>,
    to: guiraffe_gpui::Point<guiraffe_gpui::Pixels>,
) {
    drag_through(cx, &[from, to]);
}

fn drag_through(
    cx: &mut VisualTestContext,
    points: &[guiraffe_gpui::Point<guiraffe_gpui::Pixels>],
) {
    assert!(points.len() >= 2);
    let from = points[0];
    let to = *points.last().unwrap();

    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });

    for point in &points[1..] {
        cx.simulate_mouse_move(*point, Some(MouseButton::Left), Modifiers::default());
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
    }

    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
}

fn window_selected_text(cx: &mut VisualTestContext) -> String {
    cx.update(|window, cx| TextSelection::selected_text(window, cx))
}

/// A view with a selectable TextView used as Root content. Root mounts the
/// Dialog/Sheet layers automatically, so a real modal can be opened above it.
struct ModalScopeTestView {
    focus_handle: FocusHandle,
    base: Entity<TextViewState>,
}

impl ModalScopeTestView {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            base: cx.new(|cx| TextViewState::markdown("Hello world", cx)),
        }
    }
}

impl Render for ModalScopeTestView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().track_focus(&self.focus_handle).size_full().child(
            div()
                .h(px(40.))
                .child(TextView::new(&self.base).selectable(true)),
        )
    }
}

fn setup_modal(cx: &mut TestAppContext) -> (Entity<ModalScopeTestView>, &mut VisualTestContext) {
    cx.update(crate::init);
    let (root, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(ModalScopeTestView::new);
        Root::new(view, window, cx)
    });
    let view = root.read_with(cx, |root, _| {
        root.view()
            .clone()
            .downcast::<ModalScopeTestView>()
            .unwrap()
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    (view, cx)
}

/// Advance past the modal open animation so it reaches its resting position,
/// then redraw so its TextViews register and their bounds are stable for the
/// subsequent drag.
fn settle(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
}

fn open_dialog_with_text(cx: &mut VisualTestContext, text: &'static str) -> Entity<TextViewState> {
    let state = cx.update(|_, cx| cx.new(|cx| TextViewState::markdown(text, cx)));
    let state_for_builder = state.clone();
    cx.update(|window, cx| {
        WindowLayers::update(window, cx, |root, window, cx| {
            root.open_dialog(
                move |dialog, _, _| {
                    dialog.child(TextView::new(&state_for_builder).selectable(true))
                },
                window,
                cx,
            );
        });
    });
    settle(cx);
    state
}

fn open_sheet_with_text(cx: &mut VisualTestContext, text: &'static str) -> Entity<TextViewState> {
    let state = cx.update(|_, cx| cx.new(|cx| TextViewState::markdown(text, cx)));
    let state_for_builder = state.clone();
    cx.update(|window, cx| {
        WindowLayers::update(window, cx, |root, window, cx| {
            root.open_sheet_at(
                Placement::Right,
                move |sheet, _, _| sheet.child(TextView::new(&state_for_builder).selectable(true)),
                window,
                cx,
            );
        });
    });
    settle(cx);
    state
}

#[guiraffe_gpui::test]
fn drag_inside_dialog_still_selects_its_text(cx: &mut TestAppContext) {
    let (_, cx) = setup_modal(cx);
    let dialog_state = open_dialog_with_text(cx, "Dialog text");

    // A drag entirely within the dialog's TextView must still select (the
    // scope filter must not break in-dialog selection — see #2501).
    let b = dialog_state.read_with(cx, |s, _| s.bounds());
    drag(
        cx,
        point(b.origin.x + px(1.), b.center().y),
        point(b.origin.x + b.size.width + px(80.), b.center().y),
    );

    let text = window_selected_text(cx);
    assert!(
        text.contains("Dialog text"),
        "dialog text was not selectable: {text:?}"
    );
}

#[guiraffe_gpui::test]
fn drag_inside_sheet_still_selects_its_text(cx: &mut TestAppContext) {
    let (_, cx) = setup_modal(cx);
    let sheet_state = open_sheet_with_text(cx, "Sheet text");

    let bounds = sheet_state.read_with(cx, |state, _| state.bounds());
    drag(
        cx,
        point(bounds.origin.x + px(1.), bounds.center().y),
        point(bounds.right() + px(80.), bounds.center().y),
    );

    let text = window_selected_text(cx);
    assert!(
        text.contains("Sheet text"),
        "sheet text was not selectable: {text:?}"
    );
}

#[guiraffe_gpui::test]
fn opening_dialog_clears_base_selection(cx: &mut TestAppContext) {
    let (view, cx) = setup_modal(cx);

    let b = view.read_with(cx, |v, cx| v.base.read(cx).bounds());
    drag(
        cx,
        point(b.origin.x + px(1.), b.center().y),
        point(b.origin.x + b.size.width + px(80.), b.center().y),
    );
    assert!(window_selected_text(cx).contains("Hello world"));

    let _dialog = open_dialog_with_text(cx, "Dialog text");

    let text = window_selected_text(cx);
    assert!(
        !text.contains("Hello world"),
        "base selection was not cleared when the dialog opened: {text:?}"
    );
}

/// Regression guard: with a dialog open, a drag that starts in the
/// dialog's text and leaves it over the overlay must not select the
/// TextView behind the overlay (#2501 de-guarded both Dialog and Sheet).
#[guiraffe_gpui::test]
fn selection_behind_active_dialog_is_excluded(cx: &mut TestAppContext) {
    let (view, cx) = setup_modal(cx);
    let dialog_state = open_dialog_with_text(cx, "Dialog text");

    // Anchor inside the dialog's text, then drag up onto the base view's
    // glyphs (left side; the base view spans the full window width, so its
    // center is far from its text).
    let from = dialog_state.read_with(cx, |s, _| s.bounds().center());
    let to = view.read_with(cx, |v, cx| {
        let b = v.base.read(cx).bounds();
        point(b.origin.x + px(4.), b.center().y)
    });
    drag(cx, from, to);

    let behind = view.read_with(cx, |v, cx| v.base.read(cx).selected_text());
    assert!(
        behind.trim().is_empty(),
        "view behind the dialog overlay was selected: {behind:?}"
    );
}

/// The same guard for a Sheet.
#[guiraffe_gpui::test]
fn selection_behind_active_sheet_is_excluded(cx: &mut TestAppContext) {
    let (view, cx) = setup_modal(cx);
    let sheet_state = open_sheet_with_text(cx, "Sheet text");

    let from = sheet_state.read_with(cx, |s, _| s.bounds().center());
    let to = view.read_with(cx, |v, cx| {
        let b = v.base.read(cx).bounds();
        point(b.origin.x + px(4.), b.center().y)
    });
    drag(cx, from, to);

    let behind = view.read_with(cx, |v, cx| v.base.read(cx).selected_text());
    assert!(
        behind.trim().is_empty(),
        "view behind the sheet overlay was selected: {behind:?}"
    );
}
