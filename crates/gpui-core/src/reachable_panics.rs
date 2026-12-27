// Added for GUIraffe.
//! Panics an app could reach without breaking a documented rule. Input that is drawn is tested
//! with real text and rendering in crates/test/tests/hostile_input.rs.

use crate::{
    self as gpui, AppContext, ClipboardString, Context, Empty, InteractiveElement, IntoElement,
    KeyContext, Modifiers, ParentElement, PathBuilder, PromptLevel, Render, TestAppContext, Window,
    div, point, px,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

#[test]
fn a_key_context_with_punctuation_is_an_error() {
    for source in ["app.editor", "a/b", "🦒 !", "=", "a = = b"] {
        assert!(KeyContext::parse(source).is_err(), "{source}");
    }
    assert!(KeyContext::parse("").is_ok());
    assert!(KeyContext::parse(" Editor mode = insert ").is_ok());
}

#[test]
fn a_path_through_no_place_is_an_error() {
    for bad in [f32::NAN, f32::INFINITY] {
        let mut path = PathBuilder::stroke(px(1.));
        path.move_to(point(px(0.), px(0.)));
        path.line_to(point(px(bad), px(1.)));
        path.line_to(point(px(1.), px(1.)));
        assert!(path.build().is_err());
        let mut path = PathBuilder::fill();
        path.move_to(point(px(0.), px(0.)));
        path.line_to(point(px(9.), px(9.)));
        path.scale(bad);
        assert!(path.build().is_err());
    }
}

#[test]
fn clipboard_metadata_json_cannot_hold_is_left_out() {
    let metadata = HashMap::from([((1, 2), 3)]);
    let string = ClipboardString::new("text".into()).with_json_metadata(metadata);
    assert_eq!(string.metadata, None);
}

#[gpui::test]
fn a_window_reads_itself_as_an_error(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Empty);
    let inside = window
        .update(cx, |_, _, cx| cx.read_window(&window, |_, _| ()).is_err())
        .expect("window");
    assert!(inside);
    assert!(cx.update(|cx| cx.read_window(&window, |_, _| ()).is_ok()));
}

#[gpui::test]
fn one_failed_quit_handler_does_not_stop_the_others(cx: &mut TestAppContext) {
    let saved = Rc::new(Cell::new(0));
    let reported = Rc::new(Cell::new(0));
    cx.update(|cx| {
        cx.set_panic_policy(crate::PanicPolicy::Contain);
        let seen = reported.clone();
        cx.on_contained_panic(move |panic, _| {
            assert_eq!(panic.boundary, "quit handler");
            seen.set(seen.get() + 1);
        })
        .detach();
        let app = cx.to_async();
        cx.on_app_quit(move |_| -> std::future::Ready<()> { panic!("quit handler exploded") })
            .detach();
        cx.on_app_quit(move |_| {
            let app = app.clone();
            // The app is borrowed until this finishes.
            async move { app.update(|_| ()) }
        })
        .detach();
        let saved = saved.clone();
        cx.on_app_quit(move |_| {
            let saved = saved.clone();
            async move { saved.set(saved.get() + 1) }
        })
        .detach();
        cx.shutdown();
    });
    assert_eq!((saved.get(), reported.get()), (1, 2));
}

#[gpui::test]
fn a_prompt_builder_can_open_a_prompt(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Empty);
    let calls = Rc::new(Cell::new(0));
    let seen = calls.clone();
    cx.update(|cx| {
        cx.set_prompt_builder(move |level, message, detail, answers, handle, window, cx| {
            seen.set(seen.get() + 1);
            drop(window.prompt(PromptLevel::Info, "inner", None, &["ok"], cx));
            crate::fallback_prompt_renderer(level, message, detail, answers, handle, window, cx)
        });
    });
    window
        .update(cx, |_, window, cx| {
            drop(window.prompt(PromptLevel::Info, "outer", None, &["ok"], cx));
            assert!(window.has_active_prompt());
            drop(window.prompt(PromptLevel::Info, "again", None, &["ok"], cx));
        })
        .expect("window");
    assert_eq!(calls.get(), 2, "the app's builder is back afterwards");
}

/// Everything that can still be on its way to a window when it closes.
#[gpui::test]
fn a_window_can_close_at_any_point(cx: &mut TestAppContext) {
    struct Closing {
        at: &'static str,
        log: Rc<RefCell<Vec<&'static str>>>,
    }
    impl Render for Closing {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            if self.at == "render" {
                self.log.borrow_mut().push("render");
                window.remove_window();
                window.request_animation_frame();
                window.on_next_frame(|window, _| window.refresh());
                cx.on_next_frame(window, |_, _, cx| cx.notify());
            }
            let act = cx.listener(|this, _, window, cx| {
                if this.at == "click" {
                    this.log.borrow_mut().push("click");
                    window.remove_window();
                    let focus = cx.focus_handle();
                    focus.focus(window, cx);
                    window.defer(cx, |window, cx| window.dispatch_action(Box::new(Go), cx));
                    cx.notify();
                    cx.spawn_in(window, async move |this, cx| {
                        let _ = this.update_in(cx, |_, window, _| window.refresh());
                    })
                    .detach();
                }
            });
            use crate::{StatefulInteractiveElement, Styled};
            div()
                .size_full()
                .id("root")
                .on_click(act)
                .child(div().id("child").on_hover(|_, window, _| window.refresh()))
        }
    }
    crate::actions!(reachable_panics, [Go]);
    let log = Rc::new(RefCell::new(Vec::new()));
    for at in ["render", "click"] {
        let (seen, handle) = (log.clone(), cx.windows().len());
        assert_eq!(handle, 0);
        let window = cx.add_window(|window, cx| {
            cx.observe_window_activation(window, |_, _, cx| cx.notify())
                .detach();
            Closing { at, log: seen }
        });
        cx.run_until_parked();
        if at == "click" {
            let mut vcx = crate::VisualTestContext::from_window(window.into(), cx);
            vcx.simulate_click(point(px(5.), px(5.)), Modifiers::default());
        }
        cx.run_until_parked();
        assert!(window.update(cx, |_, _, _| ()).is_err(), "{at}: closed");
    }
    assert_eq!(*log.borrow(), ["render", "click"]);
}
