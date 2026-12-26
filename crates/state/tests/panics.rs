//! A panic in host code a store calls, or in a bus action writing to a store, changes nothing:
//! the state, the history and the queue are as they were, and observers hear about it.

use std::{cell::RefCell, rc::Rc, sync::Arc};

use guiraffe_core::{protocol::*, widget_value::Value};
use guiraffe_gpui::{
    App, AppContext, Context, Empty, Entity, PanicPolicy, Render, TestAppContext,
    VisualTestContext, Window,
};
use guiraffe_state::{
    EngineError, Event, EventRecord, Fx, Interceptor as StoreInterceptor, KeyedList, RedoEvent,
    Selected, Store, UndoEvent, store,
};

store! {
    pub Doc {
        n: u32 = 0,
        scroll: u32 = 0 #[no_undo],
        rows: KeyedList<u64, u32> = KeyedList::new(),
    }
    events {
        SetN(n: u32) => |s| s.n = n,
        Explode => |s| { s.n = 999; panic!("event exploded") },
    }
}

/// One in-place write of each kind, then perhaps a panic.
#[derive(Debug, Clone)]
enum Edit {
    Set(u32),
    Scroll(u32),
    Field(u32),
    Insert(usize, u64, u32),
    Remove(u64),
    Move(u64, usize),
    /// Outside the history, which is what writes in place.
    Quiet(Box<Edit>),
    ThenPanic(Box<Edit>),
}

impl Event<Doc> for Edit {
    fn handle(self, fx: &mut Fx<'_, Doc>) {
        match self {
            Edit::Set(n) => {
                fx.set_at(Doc::n, n);
            }
            Edit::Scroll(n) => {
                fx.set_at(Doc::scroll, n);
            }
            Edit::Field(n) => fx.set_keyed_field(1, n, |s| &s.scroll, |s| &mut s.scroll),
            Edit::Insert(at, key, value) => fx.list_insert(Doc::rows, at, key, value),
            Edit::Remove(key) => {
                fx.list_remove(Doc::rows, key);
            }
            Edit::Move(key, to) => {
                fx.list_move(Doc::rows, key, to);
            }
            Edit::Quiet(edit) => edit.handle(fx),
            Edit::ThenPanic(edit) => {
                edit.handle(fx);
                fx.effect(());
                fx.dispatch(SetN(555));
                panic!("edit exploded");
            }
        }
    }
    fn undoable(&self) -> bool {
        !matches!(self, Edit::Scroll(_) | Edit::Field(_) | Edit::Quiet(_))
    }
}

type Script = Rc<dyn Fn(&Action, &mut Window, &mut App)>;

/// A control that runs a closure for each action.
struct Scripted(Script);
impl Observe for Scripted {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        panic!("snapshot exploded")
    }
}
impl Drive for Scripted {
    type Action = Action;
    type Output = ();
    fn decode(action: &Action) -> Result<Action, ActionError> {
        Ok(action.clone())
    }
    fn apply(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), ActionError> {
        (self.0.clone())(&action, window, cx);
        Ok(())
    }
}

struct Labels {
    n: Selected<u32>,
}
impl Render for Labels {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl guiraffe_gpui::IntoElement {
        Empty
    }
}

type Log = Rc<RefCell<Vec<String>>>;

struct Fixture<'a> {
    store: Store<Doc>,
    errors: Log,
    panics: Log,
    labels: Entity<Labels>,
    cx: &'a mut VisualTestContext,
}

fn fixture(cx: &mut TestAppContext) -> Fixture<'_> {
    let (errors, panics) = (Log::default(), Log::default());
    let store = cx.update(|cx| {
        cx.set_panic_policy(PanicPolicy::Contain);
        let seen = panics.clone();
        cx.on_contained_panic(move |panic, _| {
            seen.borrow_mut()
                .push(format!("{}: {}", panic.boundary, panic.message));
        })
        .detach();
        let store = Store::new(Doc::default(), cx);
        store.enable_undo(50, cx);
        let seen = errors.clone();
        store.on_error(cx, move |error, _| {
            seen.borrow_mut().push(error.to_string())
        });
        store
    });
    let selected = store.clone();
    let (labels, cx) = cx.add_window_view(|_, cx| Labels {
        n: selected.select(cx, |s| s.n),
    });
    Fixture {
        store,
        errors,
        panics,
        labels,
        cx,
    }
}

impl Fixture<'_> {
    fn control(
        &mut self,
        path: &str,
        f: impl Fn(&Action, &mut Window, &mut App) + 'static,
    ) -> ControlId {
        self.cx.update(|window, cx| {
            let entity = cx.new(|_| Scripted(Rc::new(f)));
            let id =
                ActionBus::register(path, &entity, "scripted", Capabilities::all(), window, cx);
            // The registration ends with the entity, so keep it for the test.
            std::mem::forget(entity);
            id
        })
    }
    fn dispatch(&mut self, id: ControlId, name: &'static str) -> Result<Outcome, ActionError> {
        let result = self
            .cx
            .update(|window, cx| ActionBus::dispatch(id, &action(name), Source::Test, window, cx));
        self.cx.run_until_parked();
        result
    }
    fn now(&mut self, event: impl Event<Doc>) {
        self.cx.update(|_, cx| self.store.dispatch_now(event, cx));
    }
    fn state(&mut self) -> Arc<Doc> {
        self.cx.update(|_, cx| {
            let state = self.store.state(cx);
            assert_eq!(self.store.state_untracked(cx), state, "stale snapshot");
            assert_eq!(*self.labels.read(cx).n.get(cx), state.n, "stale selection");
            state
        })
    }
    fn history(&mut self) -> Vec<Doc> {
        let store = self.store.clone();
        self.cx.update(|_, cx| history(&store, cx))
    }
}

/// Every state the history leads to: undone to the start, then redone to the end, leaving the
/// store where it was.
fn history(store: &Store<Doc>, cx: &mut App) -> Vec<Doc> {
    let mut states = Vec::new();
    let (mut undone, mut redone) = (0, 0);
    while store.can_undo(cx) {
        store.dispatch_now(UndoEvent, cx);
        states.push((*store.state(cx)).clone());
        undone += 1;
    }
    while store.can_redo(cx) {
        store.dispatch_now(RedoEvent, cx);
        states.push((*store.state(cx)).clone());
        redone += 1;
    }
    for _ in undone..redone {
        store.dispatch_now(UndoEvent, cx);
    }
    states
}

fn action(name: &'static str) -> Action {
    Action {
        name: name.into(),
        payload: Value::Null,
    }
}

fn panicked(control: ControlId, name: &'static str) -> ActionError {
    ActionError::HandlerPanicked {
        control,
        action: name.into(),
    }
}

#[guiraffe_gpui::test]
fn a_panicking_action_leaves_the_store_and_history_alone(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    f.now(SetN(1));
    f.now(SetN(2));
    f.now(UndoEvent);
    let store = f.store.clone();
    let id = f.control("doc/save", move |action, _, cx| {
        store.dispatch_now(SetN(7), cx);
        store.dispatch_now(Edit::Insert(0, 1, 1), cx);
        store.dispatch(SetN(8), cx);
        if action.name == "fail" {
            panic!("save exploded");
        }
    });
    assert_eq!(f.dispatch(id, "fail"), Err(panicked(id, "fail")));
    assert_eq!(f.state().n, 1);
    assert!(f.state().rows.is_empty());
    assert_eq!(f.panics.take(), ["action: save exploded"]);
    let states: Vec<u32> = f.history().iter().map(|s| s.n).collect();
    assert_eq!(states, [0, 1, 2], "undo and redo steps survive");

    // The same action succeeds next time.
    assert_eq!(f.dispatch(id, "work"), Ok(Outcome::EMPTY));
    assert_eq!(f.state().n, 8);
    assert!(f.errors.borrow().is_empty());
}

#[guiraffe_gpui::test]
fn a_batch_that_panics_part_way_rolls_back_as_one(cx: &mut TestAppContext) {
    struct Hook(Log);
    impl Interceptor for Hook {
        fn before(
            &self,
            _: ControlId,
            _: &Action,
            _: Source,
            _: &Window,
            _: &App,
        ) -> Result<(), ActionError> {
            Ok(())
        }
        fn after(
            &self,
            _: ControlId,
            action: &Action,
            _: Source,
            result: &Result<Outcome, ActionError>,
            _: &Window,
            _: &App,
        ) {
            let ok = result.is_ok();
            self.0.borrow_mut().push(format!("{} {ok}", action.name));
        }
        fn end_group(&self, _: Group, result: &Result<(), ActionError>, _: &Window, _: &App) {
            let ok = result.is_ok();
            self.0.borrow_mut().push(format!("end {ok}"));
        }
    }
    let mut f = fixture(cx);
    f.now(SetN(1));
    let store = f.store.clone();
    let id = f.control("doc/steps", move |action, _, cx| {
        match action.name.as_ref() {
            "fail" => panic!("step exploded"),
            "queue" => store.dispatch(SetN(20), cx),
            _ => store.dispatch_now(SetN(store.state(cx).n + 1), cx),
        }
    });
    let log = Log::default();
    let hook = Rc::new(Hook(log.clone()));
    f.cx.update(|window, cx| ActionBus::add_interceptor(hook, window, cx));
    let batch = |f: &mut Fixture<'_>, names: &[&'static str]| {
        let actions: Vec<_> = names.iter().map(|name| action(name)).collect();
        let batch = f
            .cx
            .update(|window, cx| ActionBus::dispatch_batch(id, &actions, Source::Test, window, cx));
        f.cx.run_until_parked();
        batch
    };
    let failed = batch(&mut f, &["up", "up", "queue", "fail", "up"]);
    assert!(failed.outcomes.is_empty());
    assert_eq!(
        failed.error,
        Some(BatchError {
            index: 3,
            error: panicked(id, "fail"),
        })
    );
    assert_eq!(
        log.take(),
        [
            "up true",
            "up true",
            "queue true",
            "fail false",
            "end false"
        ]
    );
    assert_eq!(f.state().n, 1);
    assert_eq!(f.history().len(), 2, "one step, undone and redone");
    assert_eq!(f.panics.take(), ["action: step exploded"]);
    assert_eq!(f.cx.update(|_, cx| ActionBus::open_batch(cx)), None);

    // A later batch is one step again.
    assert!(batch(&mut f, &["up", "up"]).into_result().is_ok());
    assert_eq!(f.state().n, 3);
    let states: Vec<u32> = f.history().iter().map(|s| s.n).collect();
    assert_eq!(states, [1, 0, 1, 3]);
}

#[guiraffe_gpui::test]
fn an_action_fails_with_the_event_it_dispatches_now(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    let store = f.store.clone();
    let id = f.control("doc/now", move |_, _, cx| {
        store.dispatch_now(SetN(5), cx);
        store.dispatch_now(Explode, cx);
        store.dispatch_now(SetN(6), cx);
    });
    assert_eq!(f.dispatch(id, "go"), Err(panicked(id, "go")));
    assert_eq!(f.state().n, 0);
    assert!(f.history().is_empty());
    assert_eq!(
        f.errors.take(),
        ["a store's event handler panicked: event exploded"]
    );
    assert_eq!(f.panics.take(), ["action: event exploded"]);
}

#[guiraffe_gpui::test]
fn a_nested_action_fails_alone(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    let store = f.store.clone();
    let inner = f.control("doc/inner", move |_, _, cx| {
        store.dispatch_now(SetN(9), cx);
        panic!("inner exploded");
    });
    let store = f.store.clone();
    let outer = f.control("doc/outer", move |act, window, cx| {
        store.dispatch_now(SetN(1), cx);
        let result = ActionBus::dispatch(inner, &action("go"), Source::Script, window, cx);
        assert_eq!(result, Err(panicked(inner, "go")));
        assert_eq!(store.state(cx).n, 1);
        store.dispatch_now(SetN(2), cx);
        if act.name == "fail" {
            panic!("outer exploded");
        }
    });
    assert_eq!(f.dispatch(outer, "fail"), Err(panicked(outer, "fail")));
    assert_eq!(f.state().n, 0);
    assert_eq!(f.dispatch(outer, "go"), Ok(Outcome::EMPTY));
    assert_eq!(f.state().n, 2);
}

#[guiraffe_gpui::test]
fn a_panicking_event_changes_nothing_and_the_next_one_runs(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    let effects = Rc::new(RefCell::new(0));
    let ran = effects.clone();
    f.cx.update(|_, cx| {
        f.store
            .on_effect::<()>(cx, move |(), _, _| *ran.borrow_mut() += 1);
        for event in [
            Edit::Set(1),
            Edit::ThenPanic(Box::new(Edit::Set(2))),
            Edit::Insert(0, 1, 10),
        ] {
            f.store.dispatch(event, cx);
        }
    });
    f.cx.run_until_parked();
    let state = f.state();
    assert_eq!((state.n, state.rows.len()), (1, 1));
    assert_eq!(*effects.borrow(), 0, "a failed event's effects do not run");
    assert_eq!(f.history().len(), 4, "two steps, undone and redone");
    assert_eq!(f.panics.take(), ["event handler: edit exploded"]);
    f.cx.update(|_, cx| {
        assert_eq!(
            f.store.stats(cx).last_error,
            None,
            "later flushes were clean"
        );
    });
}

#[guiraffe_gpui::test]
fn panics_in_store_callbacks_are_contained(cx: &mut TestAppContext) {
    struct Watch;
    impl StoreInterceptor<Doc> for Watch {
        fn after(&mut self, _: &EventRecord, _: &Arc<Doc>, after: &Arc<Doc>) {
            assert!(after.n != 3, "interceptor exploded");
        }
    }
    let mut f = fixture(cx);
    let store = f.store.clone();
    let view = f.cx.update(|_, cx| {
        store.add_interceptor(Watch, cx);
        store.on_effect::<()>(cx, |(), _, _| panic!("effect exploded"));
        cx.new(|cx: &mut Context<Labels>| Labels {
            n: store.select(cx, |s| {
                assert!(s.n != 2, "selection exploded");
                s.n
            }),
        })
    });
    let selected = |f: &mut Fixture<'_>| f.cx.update(|_, cx| *view.read(cx).n.get(cx));
    f.now(SetN(1));
    f.now(SetN(2));
    f.cx.run_until_parked();
    assert_eq!(f.state().n, 2, "the write stands");
    assert_eq!(selected(&mut f), 1, "the selection keeps its last value");
    assert_eq!(f.panics.take(), ["selection: selection exploded"]);
    assert_eq!(
        f.cx.update(|_, cx| f.store.stats(cx).last_error),
        Some(EngineError::Panicked {
            boundary: "selection",
            message: "selection exploded".into(),
        })
    );

    f.now(SetN(3));
    f.cx.run_until_parked();
    assert_eq!((f.state().n, selected(&mut f)), (3, 3));
    assert_eq!(f.panics.take(), ["store interceptor: interceptor exploded"]);

    #[derive(Debug)]
    struct Effect;
    impl Event<Doc> for Effect {
        fn handle(self, fx: &mut Fx<'_, Doc>) {
            fx.set_at(Doc::n, 4);
            fx.effect(());
        }
    }
    f.now(Effect);
    f.cx.run_until_parked();
    assert_eq!((f.state().n, selected(&mut f)), (4, 4));
    assert_eq!(f.panics.take(), ["effect handler: effect exploded"]);
    assert_eq!(f.errors.borrow().len(), 3);
}

#[guiraffe_gpui::test]
fn panicking_hooks_do_not_undo_what_they_watch(cx: &mut TestAppContext) {
    struct Bad(&'static str);
    impl Interceptor for Bad {
        fn before(
            &self,
            _: ControlId,
            _: &Action,
            _: Source,
            _: &Window,
            _: &App,
        ) -> Result<(), ActionError> {
            assert!(self.0 != "before", "before exploded");
            Ok(())
        }
        fn after(
            &self,
            _: ControlId,
            _: &Action,
            _: Source,
            _: &Result<Outcome, ActionError>,
            _: &Window,
            _: &App,
        ) {
            assert!(self.0 != "after", "after exploded");
        }
    }
    let mut f = fixture(cx);
    let store = f.store.clone();
    let id = f.control("doc/up", move |_, _, cx| {
        store.dispatch_now(SetN(store.state(cx).n + 1), cx);
    });
    f.cx.update(|window, cx| ActionBus::add_interceptor(Rc::new(Bad("after")), window, cx));
    assert_eq!(f.dispatch(id, "up"), Ok(Outcome::EMPTY));
    assert_eq!(f.state().n, 1);
    assert_eq!(f.panics.take(), ["action interceptor: after exploded"]);
    f.cx.update(|window, cx| ActionBus::add_interceptor(Rc::new(Bad("before")), window, cx));
    assert_eq!(f.dispatch(id, "up"), Err(panicked(id, "up")));
    assert_eq!(f.state().n, 1, "a hook that cannot decide vetoes");
    assert_eq!(
        f.cx.update(|window, cx| ActionBus::query(id, window, cx)),
        Err(panicked(id, "query"))
    );
}

/// The app's own undo closures may panic too.
#[guiraffe_gpui::test]
fn a_panicking_restore_leaves_the_state(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    f.cx.update(|_, cx| {
        f.store.enable_undo_lens(
            50,
            |s: &Doc| s.n,
            |s, n| {
                s.n = n;
                assert!(n != 1, "restore exploded");
            },
            cx,
        );
    });
    for n in 1..=3 {
        f.now(SetN(n));
    }
    f.now(UndoEvent);
    assert_eq!(f.state().n, 2);
    f.now(UndoEvent);
    f.cx.run_until_parked();
    assert_eq!(f.state().n, 2);
    assert_eq!(f.panics.take(), ["event handler: restore exploded"]);
    f.now(UndoEvent);
    assert_eq!(f.state().n, 0, "the steps before it still work");
}

/// Random runs of every kind of write, undo and redo inside a failing action, against small
/// history limits: the state and all the history leads to must be what they were, and later
/// edits must do what they do to a twin that never saw the failures.
#[guiraffe_gpui::test]
fn any_failed_run_of_edits_is_taken_back_exactly(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    let twin = f.cx.update(|_, cx| {
        f.store.enable_undo(5, cx);
        let twin = Store::new(Doc::default(), cx);
        twin.enable_undo(5, cx);
        twin
    });
    let script: Rc<RefCell<Vec<u64>>> = Rc::default();
    let (store, other, steps) = (f.store.clone(), twin.clone(), script.clone());
    let id = f.control("doc/fuzz", move |action, _, cx| {
        for &r in steps.borrow().iter() {
            apply(&store, r, cx);
            if action.name == "go" {
                apply(&other, r, cx);
            }
        }
        if action.name == "fail" {
            panic!("fuzz exploded");
        }
    });
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for round in 0..300 {
        *script.borrow_mut() = (0..random() % 12).map(|_| random()).collect();
        // As text too: lists with the same order stamp count as equal without a look.
        let text = |states: &[Doc]| format!("{states:?}");
        let one = std::slice::from_ref::<Doc>;
        let before = (*f.state()).clone();
        // Walking the history ends the step an open group is in, so most rounds do not,
        // and the twin walks its history too.
        let probe = random().is_multiple_of(3);
        let led_to = probe.then(|| {
            f.cx.update(|_, cx| history(&twin, cx));
            f.history()
        });
        assert_eq!(text(one(&f.state())), text(one(&before)));
        // Half the rounds share the state, so writes copy it instead of editing in place.
        let shared = (round % 2 == 0).then(|| f.state());
        assert_eq!(f.dispatch(id, "fail"), Err(panicked(id, "fail")));
        assert_eq!(
            text(one(&f.state())),
            text(one(&before)),
            "round {round}: {:?}",
            script.borrow()
        );
        assert_eq!(f.state().rows.order_stamp(), before.rows.order_stamp());
        if let Some(led_to) = led_to {
            assert_eq!(
                text(&f.history()),
                text(&led_to),
                "round {round}: {:?}",
                script.borrow()
            );
        }
        drop(shared);
        assert_eq!(f.dispatch(id, "go"), Ok(Outcome::EMPTY));
        if random().is_multiple_of(3) {
            let expected = f.cx.update(|_, cx| history(&twin, cx));
            assert_eq!(text(&f.history()), text(&expected), "round {round}");
        }
    }
}

fn apply(store: &Store<Doc>, r: u64, cx: &mut App) {
    let (kind, value, key, at) = (
        r % 13,
        (r >> 8) as u32 % 50,
        (r >> 16) % 6,
        (r >> 24) as usize % 5,
    );
    let mut edit = |edit| {
        if (r >> 32).is_multiple_of(2) {
            store.dispatch_now(edit, cx);
        } else {
            store.dispatch_now(Edit::Quiet(Box::new(edit)), cx);
        }
    };
    match kind {
        0 | 1 => edit(Edit::Set(value)),
        2 => edit(Edit::Scroll(value)),
        3 => edit(Edit::Field(value)),
        4 | 5 => edit(Edit::Insert(at, key, value)),
        6 => edit(Edit::Remove(key)),
        7 => edit(Edit::Move(key, at)),
        8 => store.dispatch_now(UndoEvent, cx),
        9 => store.dispatch_now(RedoEvent, cx),
        10 => store.begin_undo_group(cx),
        _ => store.end_undo_group(cx),
    }
}
