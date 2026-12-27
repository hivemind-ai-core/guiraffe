//! A store on the action bus: events by name, state as a record, and the guarantees controls
//! have (undo steps, sources, recording), without rendering more than the change needs.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use std::{cell::Cell, rc::Rc};

use guiraffe_core::protocol::{
    Action, ActionBus, ActionCall, ActionError, ControlId, Interceptor, Recorder, Source, replay,
};
use guiraffe_core::widget_value::Value;
use guiraffe_gpui::{
    App, AppContext, Context, Entity, IntoElement, PanicPolicy, ParentElement, Render,
    TestAppContext, Window, div,
};
use guiraffe_state::{BusActions, KeyedList, Selected, Store, store};

store! {
    Song {
        title: String = "Untitled".into() #[bus],
        gain: f32 = 0.0 where -60.0..=6.0 #[bus],
        bars: u32 = 4 #[bus(read)],
        clips: KeyedList<u64, String> = KeyedList::default(),
        private: u32 = 0,
    }
    events {
        #[bus]
        InsertBars(count: u32, label: Option<String>) => |s| {
            s.bars += count;
            if let Some(label) = label { s.title = label; }
        },
        #[bus]
        Clear => |s| s.bars = 0,
        #[bus]
        Explode => |s| {
            s.bars = 99;
            panic!("event exploded")
        },
        Hidden => |s| s.private += 1,
    }
}

fn action(name: &'static str, payload: serde_json::Value) -> Action {
    Action {
        name: name.into(),
        payload: Value::item_from_json(&payload).unwrap(),
    }
}
fn exposed(cx: &mut App) -> (Store<Song>, ControlId) {
    let store = Song::store(cx);
    store.enable_undo(100, cx);
    let actions = Song::bus().query("clip_count", |song| song.clips.len());
    let id = store.expose("song", actions, cx);
    (store, id)
}
fn state(id: ControlId, cx: &App) -> serde_json::Value {
    ActionBus::query(id, cx).unwrap().value.unwrap().to_json()
}

#[guiraffe_gpui::test]
fn a_store_answers_by_path_with_no_window(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let (_store, id) = exposed(cx);
        assert_eq!(ControlId::lookup("song", cx), Some(id));
        assert_eq!(
            state(id, cx),
            serde_json::json!({"title": "Untitled", "gain": 0, "bars": 4, "clip_count": 0})
        );
        let run = |name, payload, cx: &mut App| {
            ActionBus::dispatch(id, &action(name, payload), Source::Script, cx)
        };
        run("insert_bars", serde_json::json!({"count": 8}), cx).unwrap();
        assert_eq!(state(id, cx)["bars"], 12, "applied when it returns");
        run("set", serde_json::json!({"title": "Dawn", "gain": 99}), cx).unwrap();
        assert_eq!(state(id, cx)["title"], "Dawn");
        assert_eq!(state(id, cx)["gain"], 6, "the lens clamps");

        for (name, payload, error) in [
            (
                "insert_bars",
                serde_json::json!({"count": -1}),
                ActionError::Invalid("count"),
            ),
            (
                "insert_bars",
                serde_json::json!({}),
                ActionError::Invalid("count"),
            ),
            ("set", serde_json::json!({"bars": 1}), ActionError::ReadOnly),
            (
                "set",
                serde_json::json!({"private": 1}),
                ActionError::Invalid("unknown field"),
            ),
            (
                "set",
                serde_json::json!({"gain": -3, "title": 1}),
                ActionError::Invalid("title"),
            ),
            ("hidden", serde_json::json!({}), ActionError::Unsupported),
        ] {
            assert_eq!(run(name, payload, cx), Err(error), "{name}");
        }
        assert_eq!(state(id, cx)["gain"], 6, "a refused set writes nothing");

        let listed: Vec<_> = ActionBus::actions(id, cx)
            .unwrap()
            .iter()
            .map(|spec| (spec.name.to_string(), spec.args.join(" ")))
            .collect();
        let expected = [
            ("insert_bars", "count label"),
            ("clear", ""),
            ("explode", ""),
            ("set", "title gain"),
            ("undo", ""),
            ("redo", ""),
        ];
        assert_eq!(listed, expected.map(|(a, b)| (a.to_owned(), b.to_owned())));
    });
}

#[guiraffe_gpui::test]
fn batches_and_sets_are_one_undo_step(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let (store, id) = exposed(cx);
        let one = || action("insert_bars", serde_json::json!({"count": 1}));
        let batch = ActionBus::dispatch_batch(id, &[one(), one(), one()], Source::Mcp, cx);
        batch.into_result().unwrap();
        assert_eq!(store.state(cx).bars, 7);
        let both = action("set", serde_json::json!({"title": "A", "gain": -6}));
        ActionBus::dispatch(id, &both, Source::Mcp, cx).unwrap();

        let undo = action("undo", serde_json::json!(null));
        let step = |cx: &mut App| ActionBus::dispatch(id, &undo, Source::Shortcut, cx);
        step(cx).unwrap();
        assert_eq!((store.state(cx).gain, store.state(cx).bars), (0.0, 7));
        step(cx).unwrap();
        assert_eq!(store.state(cx).bars, 4);
        assert_eq!(step(cx), Err(ActionError::Disabled));
        let redo = action("redo", serde_json::json!(null));
        ActionBus::dispatch(id, &redo, Source::Shortcut, cx).unwrap();
        assert_eq!(store.state(cx).bars, 7);
    });
}

#[guiraffe_gpui::test]
fn interceptors_recording_and_sources_see_store_actions(cx: &mut TestAppContext) {
    struct Guard;
    impl Interceptor for Guard {
        fn before(&self, call: &ActionCall<'_>, _: &App) -> Result<(), ActionError> {
            if call.source() == Source::Mcp && call.action().name == "clear" {
                return Err(ActionError::ReadOnly);
            }
            Ok(())
        }
    }
    cx.update(|cx| {
        let (store, id) = exposed(cx);
        let recorder = Rc::new(Recorder::default());
        ActionBus::add_interceptor(Rc::new(Guard), cx);
        ActionBus::add_interceptor(recorder.clone(), cx);
        let clear = action("clear", serde_json::json!(null));
        let refused = ActionBus::dispatch(id, &clear, Source::Mcp, cx);
        assert_eq!(refused, Err(ActionError::ReadOnly));
        assert_eq!(store.state(cx).bars, 4);
        let more = action("insert_bars", serde_json::json!({"count": 3}));
        ActionBus::dispatch(id, &clear, Source::Script, cx).unwrap();
        ActionBus::dispatch(id, &more, Source::Script, cx).unwrap();
        let log = recorder.take();

        store.set(Song::bars, 40, cx);
        replay(&log, cx).unwrap();
        assert_eq!(store.state(cx).bars, 3);
    });
}

#[guiraffe_gpui::test]
fn the_registration_lives_as_long_as_the_store(cx: &mut TestAppContext) {
    let (store, id) = cx.update(exposed);
    cx.update(|cx| {
        // Exposing again replaces what the path offers.
        store.expose("song", BusActions::new().read_only(Song::title), cx);
        assert_eq!(state(id, cx), serde_json::json!({"title": "Untitled"}));
        assert!(store.unexpose("song", cx));
        assert!(!store.unexpose("song", cx));
        assert!(ActionBus::query(id, cx).is_err());
        store.expose("song", Song::bus(), cx);
    });
    cx.update(|_| drop(store));
    cx.update(|cx| assert_eq!(ActionBus::query(id, cx), Err(ActionError::UnknownTarget)));
}

/// Shows one selected value and counts its renders.
struct Label {
    value: Selected<String>,
    renders: Rc<Cell<usize>>,
}
impl Render for Label {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        div().child(self.value.get(cx).clone())
    }
}
struct Page(Vec<Entity<Label>>, Rc<Cell<usize>>);
impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.1.set(self.1.get() + 1);
        div().children(self.0.iter().cloned())
    }
}

#[guiraffe_gpui::test]
fn an_action_renders_only_the_views_whose_value_changed(cx: &mut TestAppContext) {
    let (store, id) = cx.update(exposed);
    let counts: [Rc<Cell<usize>>; 3] = Default::default();
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let show = |read: fn(&Song) -> String, renders: &Rc<Cell<usize>>, cx: &mut App| {
            let renders = renders.clone();
            cx.new(|cx| Label {
                value: store.select(cx, read),
                renders,
            })
        };
        let title = show(|song| song.title.clone(), &counts[0], cx);
        let bars = show(|song| song.bars.to_string(), &counts[1], cx);
        Page(vec![title, bars], counts[2].clone())
    });
    vcx.run_until_parked();
    let renders = |name, payload| {
        let before = counts.each_ref().map(|count| count.get());
        // From outside the window, as a script or an MCP client does.
        vcx.cx.update(|cx| {
            ActionBus::dispatch(id, &action(name, payload), Source::Mcp, cx).unwrap();
            ActionBus::query(id, cx).unwrap();
        });
        vcx.run_until_parked();
        let after = counts.each_ref().map(|count| count.get());
        [0, 1, 2].map(|i| after[i] - before[i])
    };
    assert_eq!(
        renders("set", serde_json::json!({"title": "Dusk"})),
        [1, 0, 0]
    );
    assert_eq!(
        renders("insert_bars", serde_json::json!({"count": 1})),
        [0, 1, 0]
    );
    assert_eq!(renders("set", serde_json::json!({"gain": -3})), [0, 0, 0]);
    assert_eq!(
        renders("set", serde_json::json!({"title": "Dusk"})),
        [0, 0, 0]
    );
}

#[guiraffe_gpui::test]
fn a_panicking_action_by_name_is_taken_back(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_panic_policy(PanicPolicy::Contain);
        let (store, id) = exposed(cx);
        let insert = action("insert_bars", serde_json::json!({"count": 1}));
        let explode = action("explode", serde_json::Value::Null);
        ActionBus::dispatch(id, &insert, Source::Script, cx).unwrap();
        let error = ActionError::HandlerPanicked {
            control: Some(id),
            action: "explode".into(),
        };
        assert_eq!(
            ActionBus::dispatch(id, &explode, Source::Script, cx),
            Err(error.clone())
        );
        let actions = [insert.clone(), insert, explode];
        let recorder = Recorder::new();
        // A batch without interceptors takes another path than one with them.
        for _ in 0..2 {
            let batch = ActionBus::dispatch_batch(id, &actions, Source::Script, cx);
            assert!(batch.outcomes.is_empty());
            let failed = batch.error.unwrap();
            assert_eq!((failed.index, failed.error), (2, error.clone()));
            ActionBus::add_interceptor(recorder.clone(), cx);
        }
        assert!(recorder.is_empty(), "what was taken back is not replayed");
        assert_eq!(store.state(cx).bars, 5);
        store.dispatch_now(guiraffe_state::UndoEvent, cx);
        assert_eq!(store.state(cx).bars, 4);
        assert!(!store.can_undo(cx));
    });
}
