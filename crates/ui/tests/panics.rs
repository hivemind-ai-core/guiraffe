//! A panicking document handler or command leaves the document and the store as they were, and
//! the app running.

use std::{cell::RefCell, rc::Rc, sync::Arc};

use guiraffe_commands::{Command, CommandId, Commands, ContextStack, Error, InvocationSource};
use guiraffe_core::protocol::{ActionBus, ActionError, Interceptor, Outcome};
use guiraffe_gpui::{
    App, Entity, IntoElement, Modifiers, PanicPolicy, ParentElement, Render, Styled,
    TestAppContext, VisualTestContext, Window, div,
};
use guiraffe_state::{Store, store};
use guiraffe_ui::*;

struct Scene(Entity<DataUi>);
impl Render for Scene {
    fn render(&mut self, _: &mut Window, _: &mut guiraffe_gpui::Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

/// Counts clicks in a slot; panics on the first, after emitting patches.
struct Exploding {
    clicks: u32,
}
impl Logic for Exploding {
    fn bind(&mut self, _: &Names, _: &mut PatchBuf) {}
    fn on_payload(&mut self, _: EventId, _: &Payload, out: &mut PatchBuf) {
        self.clicks += 1;
        out.set(SlotId(0), format!("clicked {}", self.clicks));
        if self.clicks == 1 {
            out.veto();
            panic!("handler exploded");
        }
    }
}

type Log = Rc<RefCell<Vec<String>>>;

fn contain(cx: &mut TestAppContext) -> Log {
    let panics = Log::default();
    let seen = panics.clone();
    cx.update(|cx| {
        cx.set_panic_policy(PanicPolicy::Contain);
        cx.on_contained_panic(move |panic, _| {
            seen.borrow_mut()
                .push(format!("{}: {}", panic.boundary, panic.message));
        })
        .detach();
    });
    panics
}

fn mount(cx: &mut TestAppContext) -> (Entity<DataUi>, DataUiHandle, &mut VisualTestContext) {
    cx.update(guiraffe_components::init);
    let doc = Document::from_json(
        r#"{"version": 1, "root": {"kind": "stack", "children": [
            {"kind": "text", "id": "status", "props": {"text": "idle"}, "bind": {"text": "status"}},
            {"kind": "button", "id": "go", "props": {"label": "Go"}, "on": {"click": "go"}},
            {"kind": "checkbox", "id": "check", "props": {"label": "On", "value": false},
             "bind": {"value": "on"}, "on": {"change": "toggled"}}
        ]}}"#,
    )
    .expect("document");
    let mut mounted = None;
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let registry = Arc::new(Registry::with_builtins());
        let ui = DataUi::new(&doc, registry, Exploding { clicks: 0 }, cx).expect("host");
        mounted = Some(ui.clone());
        Scene(ui)
    });
    vcx.run_until_parked();
    let ui = mounted.expect("mounted");
    let handle = vcx.update(|_, cx| ui.read(cx).handle());
    (ui, handle, vcx)
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    let center = vcx.debug_bounds(id).expect("control").center();
    vcx.simulate_click(center, Modifiers::default());
    vcx.run_until_parked();
}

#[guiraffe_gpui::test]
fn a_panicking_click_handler_leaves_the_document(cx: &mut TestAppContext) {
    let panics = contain(cx);
    let (_ui, handle, vcx) = mount(cx);
    click(vcx, "go");
    assert_eq!(handle.slot_value("status"), Some("idle".into()));
    assert_eq!(panics.take(), ["document event: handler exploded"]);
    click(vcx, "go");
    assert_eq!(handle.slot_value("status"), Some("clicked 2".into()));
    assert!(panics.borrow().is_empty());
}

#[guiraffe_gpui::test]
fn an_optimistic_value_goes_back_when_the_handler_panics(cx: &mut TestAppContext) {
    let panics = contain(cx);
    let (_ui, handle, vcx) = mount(cx);
    click(vcx, "check");
    assert_eq!(handle.slot_value("on"), Some(Value::Bool(false)));
    assert_eq!(panics.take(), ["document event: handler exploded"]);
    click(vcx, "check");
    assert_eq!(handle.slot_value("on"), Some(Value::Bool(true)));
}

#[guiraffe_gpui::test]
fn a_registered_document_reports_the_failed_action(cx: &mut TestAppContext) {
    struct Watch(Log);
    impl Interceptor for Watch {
        fn before(
            &self,
            _: guiraffe_core::protocol::ControlId,
            _: &guiraffe_core::protocol::Action,
            _: guiraffe_core::protocol::Source,
            _: &Window,
            _: &App,
        ) -> Result<(), ActionError> {
            Ok(())
        }
        fn after(
            &self,
            _: guiraffe_core::protocol::ControlId,
            action: &guiraffe_core::protocol::Action,
            _: guiraffe_core::protocol::Source,
            result: &Result<Outcome, ActionError>,
            _: &Window,
            _: &App,
        ) {
            let failed = matches!(result, Err(ActionError::HandlerPanicked { .. }));
            self.0
                .borrow_mut()
                .push(format!("{} failed: {failed}", action.name));
        }
    }
    let panics = contain(cx);
    let (ui, handle, vcx) = mount(cx);
    let log = Log::default();
    vcx.update(|window, cx| {
        DataUi::register(&ui, "doc", window, cx);
        ActionBus::add_interceptor(Rc::new(Watch(log.clone())), window, cx);
    });
    click(vcx, "go");
    click(vcx, "go");
    assert_eq!(log.take(), ["go failed: true", "go failed: false"]);
    assert_eq!(panics.take(), ["action: handler exploded"]);
    assert_eq!(handle.slot_value("status"), Some("clicked 2".into()));
}

store! {
    pub Doc { n: u32 = 0 }
    events { SetN(n: u32) => |s| s.n = n }
}

#[guiraffe_gpui::test]
fn a_panicking_command_leaves_the_store_and_its_history(cx: &mut TestAppContext) {
    let panics = contain(cx);
    let (_, vcx) = cx.add_window_view(|_, _| guiraffe_gpui::Empty);
    vcx.update(|window, cx| {
        let store = Store::new(Doc::default(), cx);
        store.enable_undo(10, cx);
        store.dispatch_now(SetN(1), cx);
        let commands = Commands::new(cx);
        let id = CommandId::parse("explode").expect("id");
        let written = store.clone();
        let command = Command::new(
            id.clone(),
            "Explode",
            move |_: &guiraffe_commands::Payload, _: &mut Window, cx: &mut App| {
                written.dispatch_now(SetN(2), cx);
                written.dispatch(SetN(3), cx);
                panic!("command exploded");
            },
        );
        commands.register(command, cx).expect("register");
        let source = InvocationSource::Programmatic;
        assert_eq!(
            commands.execute(&id, &ContextStack::default(), source, window, cx),
            Err(Error::HandlerPanicked("explode".into()))
        );
        store.flush(cx);
        assert_eq!(store.state(cx).n, 1);
        store.dispatch_now(guiraffe_state::UndoEvent, cx);
        assert_eq!(store.state(cx).n, 0);
        assert!(!store.can_undo(cx));
    });
    assert_eq!(panics.take(), ["command: command exploded"]);
}
