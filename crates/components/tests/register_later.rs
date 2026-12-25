//! Controls built without a window (`build_later`): the path is reserved at build, the
//! control registers in the window it first renders in and follows it to another, and
//! until then the bus answers `NotMounted`.

use guiraffe_components::controls::*;
use guiraffe_components::input::InputState;
use guiraffe_core::protocol::{ActionBus, ActionError, ControlId, names};
use guiraffe_gpui::{
    AnyView, App, AppContext, Context, Entity, IntoElement, ParentElement, Render, TestAppContext,
    VisualTestContext, Window, div,
};
use guiraffe_test::alloc::count_allocations;
use guiraffe_test::drive::Driver;
use guiraffe_test::inspect::EventSink;
use guiraffe_test::transport::{Call, Server, mcp};

const PATH: &str = "settings/dark";

/// A window that renders `control` once `shown`.
struct Host {
    control: AnyView,
    shown: bool,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let host = div();
        if self.shown {
            host.child(self.control.clone())
        } else {
            host
        }
    }
}

fn host(
    cx: &mut TestAppContext,
    control: impl Into<AnyView>,
    shown: bool,
) -> (Entity<Host>, &mut VisualTestContext) {
    let control = control.into();
    let (host, vcx) = cx.add_window_view(move |_, _| Host { control, shown });
    vcx.run_until_parked();
    (host, vcx)
}

fn show(host: &Entity<Host>, shown: bool, vcx: &mut VisualTestContext) {
    vcx.update(|_, cx| {
        host.update(cx, |host, cx| {
            host.shown = shown;
            cx.notify();
        })
    });
    vcx.run_until_parked();
}

fn id(cx: &App) -> ControlId {
    ControlId::lookup(PATH, cx).expect("the path is interned when reserved")
}

#[guiraffe_gpui::test]
fn a_control_built_without_a_window_registers_at_its_first_render(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let control = cx.update(|cx| {
        ToggleControl::new(ToggleStyle::CHECKBOX)
            .label("Dark mode")
            .path(PATH)
            .build_later(cx)
    });
    let (host, vcx) = host(cx, control.clone(), false);

    // Reserved but not rendered yet: a clear answer, not an unknown path.
    vcx.update(|window, cx| {
        assert_eq!(
            ActionBus::query(id(cx), window, cx),
            Err(ActionError::NotMounted)
        );
    });

    show(&host, true, vcx);
    vcx.update(|window, cx| {
        let snapshot = ActionBus::query(id(cx), window, cx).expect("registered once rendered");
        assert_eq!(snapshot.label.as_deref(), Some("Dark mode"));
    });

    // Driven over MCP like any registered control.
    let events = EventSink::new();
    let mut server = Server::new(Driver::new(vcx, events));
    let request = serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "apply", "arguments": {
            "control": PATH, "action": { "name": names::TOGGLE, "payload": null } } }
    });
    let answer = mcp(&request.to_string(), &mut server).expect("an answer");
    assert!(!answer.contains("\"isError\":true"), "{answer}");
    let query = server.call(Call::Query {
        control: PATH.into(),
    });
    assert!(query.ok, "{query:?}");
    drop(server);
    assert!(vcx.update(|_, cx| control.read(cx).checked()));
}

#[guiraffe_gpui::test]
fn a_deferred_control_follows_its_view_to_another_window(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let control = cx.update(|cx| {
        ToggleControl::new(ToggleStyle::CHECKBOX)
            .path(PATH)
            .build_later(cx)
    });
    let (first, first_cx) = host(cx, control.clone(), true);
    let first_window = first_cx.update(|window, _| window.window_handle());
    first_cx.update(|window, cx| assert!(ActionBus::query(id(cx), window, cx).is_ok()));
    show(&first, false, first_cx);

    let (_second, second_cx) = host(cx, control.clone(), true);
    second_cx.update(|window, cx| assert!(ActionBus::query(id(cx), window, cx).is_ok()));
    cx.update_window(first_window, |_, window, cx| {
        assert_eq!(
            ActionBus::query(id(cx), window, cx),
            Err(ActionError::NotMounted),
            "the registration moved: the path is reserved, but not rendered here"
        );
    })
    .expect("live window");
}

#[guiraffe_gpui::test]
fn a_mounted_deferred_control_redraws_as_a_window_built_one(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    // Once registered, a frame costs what it costs a control built with a window.
    let redraw = |vcx: &mut VisualTestContext, control: &Entity<ToggleControl>| {
        let mut counts: Vec<u64> = (0..12)
            .map(|_| {
                count_allocations(|| {
                    vcx.update(|_, cx| control.update(cx, |_, cx| cx.notify()));
                    vcx.run_until_parked();
                })
                .1
                .allocations
            })
            .collect();
        counts.sort_unstable();
        counts[counts.len() / 2]
    };
    let later = cx.update(|cx| {
        ToggleControl::new(ToggleStyle::CHECKBOX)
            .path(PATH)
            .build_later(cx)
    });
    let (_host, vcx) = host(cx, later.clone(), true);
    let deferred = redraw(vcx, &later);
    let (built_host, built_cx) = cx.add_window_view(|window, cx| Host {
        control: ToggleControl::new(ToggleStyle::CHECKBOX)
            .path("settings/built")
            .build(window, cx)
            .into(),
        shown: true,
    });
    built_cx.run_until_parked();
    let built = built_cx.update(|_, cx| {
        built_host
            .read(cx)
            .control
            .clone()
            .downcast::<ToggleControl>()
            .expect("a checkbox")
    });
    let other_cx = built_cx;
    let direct = redraw(other_cx, &built);
    assert!(
        deferred <= direct,
        "a mounted deferred control allocates {deferred} per frame, a window-built one {direct}"
    );
}

#[cfg(debug_assertions)]
#[guiraffe_gpui::test]
#[should_panic(expected = "duplicate control")]
fn a_path_reserved_twice_is_rejected_in_debug_builds(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    // Both stay alive past the update; a control dropped by then was rebuilt, not doubled.
    let _kept = cx.update(|cx| {
        let first = ToggleControl::new(ToggleStyle::CHECKBOX)
            .path(PATH)
            .build_later(cx);
        let second = ToggleControl::new(ToggleStyle::SWITCH)
            .path(PATH)
            .build_later(cx);
        (first, second)
    });
}

#[guiraffe_gpui::test]
fn every_control_builds_without_a_window(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let views: Vec<(&str, AnyView)> = cx.update(|cx| {
        vec![
            (
                "c/checkbox",
                ToggleControl::new(ToggleStyle::CHECKBOX)
                    .path("c/checkbox")
                    .build_later(cx)
                    .into(),
            ),
            (
                "c/switch",
                ToggleControl::new(ToggleStyle::SWITCH)
                    .path("c/switch")
                    .build_later(cx)
                    .into(),
            ),
            (
                "c/chip",
                ToggleControl::new(ToggleStyle::CHIP)
                    .label("M")
                    .path("c/chip")
                    .build_later(cx)
                    .into(),
            ),
            (
                "c/slider",
                ValueControl::new()
                    .style(ValueStyle::SLIDER)
                    .path("c/slider")
                    .build_later(cx)
                    .into(),
            ),
            (
                "c/text",
                InputState::builder()
                    .value("Ada")
                    .path("c/text")
                    .build_later(cx)
                    .into(),
            ),
            (
                "c/select",
                SelectControl::new()
                    .options(["One", "Two"])
                    .path("c/select")
                    .build_later(cx)
                    .into(),
            ),
            ("c/tabs", {
                let tabs = guiraffe_components::SegmentedControl::new(["A", "B"], cx);
                guiraffe_components::SegmentedControl::register_later(&tabs, "c/tabs", cx);
                tabs.into()
            }),
            (
                "c/menu",
                MenuControl::new()
                    .item("Open")
                    .path("c/menu")
                    .build_later(cx)
                    .into(),
            ),
            (
                "c/knob",
                ValueControl::new().path("c/knob").build_later(cx).into(),
            ),
            (
                "c/number",
                ValueControl::new()
                    .style(ValueStyle::NUMBER_FIELD)
                    .path("c/number")
                    .build_later(cx)
                    .into(),
            ),
        ]
    });
    let (_host, vcx) =
        cx.add_window_view(move |_, _| Panel(views.iter().map(|(_, v)| v.clone()).collect()));
    vcx.run_until_parked();
    for path in [
        "c/checkbox",
        "c/switch",
        "c/chip",
        "c/slider",
        "c/text",
        "c/select",
        "c/tabs",
        "c/menu",
        "c/knob",
        "c/number",
    ] {
        vcx.update(|window, cx| {
            let id = ControlId::lookup(path, cx).expect("reserved");
            assert!(ActionBus::query(id, window, cx).is_ok(), "{path}");
        });
    }
}

struct Panel(Vec<AnyView>);

impl Render for Panel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().children(self.0.iter().cloned())
    }
}

use guiraffe_gpui::test::TestWindowExt;
struct ButtonHost;
impl Render for ButtonHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        guiraffe_components::button::Button::new("go")
            .label("Go")
            .path(PATH)
    }
}

#[guiraffe_gpui::test]
fn button_path_tracks_draws_in_each_window(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let button = cx.update(|cx| cx.new(|_| ButtonHost));
    let (first, vcx) = host(cx, button.clone(), false);
    vcx.update(|_, cx| assert!(ControlId::lookup(PATH, cx).is_none()));
    show(&first, true, vcx);
    vcx.update(|w, cx| {
        assert_eq!(
            ActionBus::query(id(cx), w, cx)
                .expect("mounted button")
                .label
                .as_deref(),
            Some("Go")
        )
    });
    show(&first, false, vcx);
    vcx.update(|w, cx| {
        use guiraffe_core::protocol::{Action, Source};
        let id = id(cx);
        assert!(w.try_find("go").is_none());
        assert!(ActionBus::describe(id, w, cx).is_none());
        assert!(!ActionBus::controls(w, cx).any(|entry| entry.0 == id));
        assert_eq!(ActionBus::query(id, w, cx), Err(ActionError::UnknownTarget));
        let action = Action {
            name: names::ACTIVATE.into(),
            payload: guiraffe_core::widget_value::Value::Null,
        };
        assert_eq!(
            ActionBus::dispatch(id, &action, Source::Script, w, cx),
            Err(ActionError::UnknownTarget)
        );
    });
    let (_, second) = host(cx, button, true);
    second.update(|w, cx| {
        assert_eq!(
            ActionBus::query(id(cx), w, cx)
                .expect("mounted button")
                .label
                .as_deref(),
            Some("Go")
        )
    });
}

#[guiraffe_gpui::test]
fn an_unrelated_update_does_not_render_the_button_host(cx: &mut TestAppContext) {
    use guiraffe_test::render::RenderCounter;
    struct Page(RenderCounter);
    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.0.hit();
            guiraffe_components::Button::new("go")
                .label("Go")
                .path(PATH)
        }
    }
    cx.update(guiraffe_components::init);
    let renders = RenderCounter::new();
    let unrelated = cx.update(|cx| cx.new(|_| 0usize));
    let (page, vcx) = cx.add_window_view(|_, _| Page(renders.clone()));
    vcx.run_until_parked();
    let before = renders.get();
    assert!(before > 0);
    vcx.update(|_, cx| {
        unrelated.update(cx, |v, cx| {
            *v += 1;
            cx.notify();
        })
    });
    vcx.run_until_parked();
    assert_eq!(renders.get(), before);
    vcx.update(|_, cx| page.update(cx, |_, cx| cx.notify()));
    vcx.run_until_parked();
    assert!(renders.get() > before);
}

#[guiraffe_gpui::test]
fn button_handler_can_query_its_own_path(cx: &mut TestAppContext) {
    use guiraffe_core::protocol::{Action, Source};
    use std::{cell::RefCell, rc::Rc};

    struct Inspector(Rc<RefCell<Vec<Source>>>);
    impl Render for Inspector {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let seen = self.0.clone();
            guiraffe_components::Button::new("inspect")
                .label("Inspect")
                .path(PATH)
                .on_activate(move |source, w, cx| {
                    let snapshot = ActionBus::query(id(cx), w, cx).expect("live button");
                    assert_eq!(snapshot.label.as_deref(), Some("Inspect"));
                    seen.borrow_mut().push(source);
                })
        }
    }

    cx.update(guiraffe_components::init);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let inspector = cx.update(|cx| cx.new(|_| Inspector(seen.clone())));
    let (_, vcx) = host(cx, inspector, true);
    vcx.update(|w, cx| w.click("inspect", cx));
    assert_eq!(*seen.borrow(), [Source::Pointer]);
    vcx.update(|w, cx| {
        let action = Action {
            name: names::ACTIVATE.into(),
            payload: guiraffe_core::widget_value::Value::Null,
        };
        ActionBus::dispatch(id(cx), &action, Source::Mcp, w, cx).expect("activate");
    });
    vcx.run_until_parked();
    assert_eq!(*seen.borrow(), [Source::Pointer, Source::Mcp]);
}

#[guiraffe_gpui::test]
fn deferred_input_rebinds_focus_and_editing_to_the_new_window(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let input = cx.update(|cx| InputState::builder().path(PATH).build_later(cx));
    let (first, vcx) = host(cx, input.clone(), true);
    let old = vcx.update(|window, cx| {
        assert!(ActionBus::query(id(cx), window, cx).is_ok());
        window.window_handle()
    });
    show(&first, false, vcx);
    let (_, second) = host(cx, input.clone(), true);
    second.update(|window, cx| {
        assert!(ActionBus::query(id(cx), window, cx).is_ok());
        input.update(cx, |state, cx| state.focus(window, cx));
        window.input("new window", cx);
    });
    second.run_until_parked();
    assert_eq!(second.update(|_, cx| input.read(cx).value()), "new window");
    cx.update_window(old, |_, window, cx| {
        assert_eq!(
            ActionBus::query(id(cx), window, cx),
            Err(ActionError::NotMounted)
        );
    })
    .expect("first window remains open");
}
