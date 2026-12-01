//! `ui!` store binding: one-way and two-way bindings, render isolation, coalescing, undo,
//! stateful components on the action bus, and virtualized store-bound lists.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::Arc,
};

use gpui_kit::{
    App, Context, IntoElement, ParentElement, Render, RenderOnce, SharedString, Styled,
    TestAppContext, VisualTestContext, Window, div, px,
};
use guiraffe_core::protocol::{Action, ActionBus, ControlId, Source, names};
use guiraffe_core::widget_value::Value;
use guiraffe_state::{EventRecord, Interceptor, KeyedList, Store, UndoEvent, store};
use guiraffe_ui::{component, ui};

type Callback = Rc<dyn Fn(&u32, &mut Window, &mut App)>;

thread_local! {
    static CALLBACKS: RefCell<HashMap<&'static str, Callback>> = RefCell::default();
    static RENDERS: RefCell<HashMap<&'static str, usize>> = RefCell::default();
    static LABELS: RefCell<Vec<String>> = RefCell::default();
}

fn renders(id: &'static str) -> usize {
    RENDERS.with(|r| r.borrow().get(id).copied().unwrap_or_default())
}

/// The user's gesture: call the change callback the control last rendered with.
fn change(cx: &mut VisualTestContext, id: &'static str, value: u32) {
    let callback = CALLBACKS.with(|c| c.borrow().get(id).cloned());
    let callback = callback.expect("control rendered with a change callback");
    cx.update(|window, cx| callback(&value, window, cx));
    cx.run_until_parked();
}

/// A minimal controlled input: `value` plus `on_change`, counting its renders.
#[derive(IntoElement)]
struct Knob {
    id: &'static str,
    value: u32,
    label: SharedString,
}

impl Knob {
    fn new(id: &'static str) -> Self {
        Self {
            id,
            value: 0,
            label: SharedString::default(),
        }
    }
    fn value(mut self, value: u32) -> Self {
        self.value = value;
        self
    }
    fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }
    fn on_change(self, f: impl Fn(&u32, &mut Window, &mut App) + 'static) -> Self {
        let id = self.id;
        CALLBACKS.with(|c| c.borrow_mut().insert(id, Rc::new(f)));
        self
    }
}

impl RenderOnce for Knob {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        RENDERS.with(|r| *r.borrow_mut().entry(self.id).or_default() += 1);
        let text = format!("{} {}", self.label, self.value);
        if self.id == "gain" {
            LABELS.with(|l| l.borrow_mut().push(text.clone()));
        }
        div().child(text)
    }
}

store! {
    pub Mixer {
        gain: u32 = 10 where 0..=100,
        pan: u32 = 50,
        title: SharedString = SharedString::new_static("Mix"),
        muted: bool = false,
    }
}

struct Page {
    store: Store<Mixer>,
    renders: Rc<Cell<usize>>,
    suffix: &'static str,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        let store = self.store.clone();
        let suffix = self.suffix;
        ui! {
            div {
                store(store) {
                    Knob("gain") { value <=> gain  label: suffix }
                    Knob("pan") { value <= pan  label: "Pan" }
                    div { {<= title} }
                    if <= muted { "Muted" } else { "Live" }
                }
            }
        }
    }
}

fn page(cx: &mut TestAppContext) -> (Store<Mixer>, Rc<Cell<usize>>, &mut VisualTestContext) {
    let store = cx.update(Mixer::store);
    let renders = Rc::new(Cell::new(0));
    let (_, vcx) = cx.add_window_view({
        let store = store.clone();
        let renders = renders.clone();
        move |_, _| Page {
            store,
            renders,
            suffix: "",
        }
    });
    vcx.run_until_parked();
    (store, renders, vcx)
}

#[gpui_kit::test]
fn two_way_binding_round_trips_and_isolates_renders(cx: &mut TestAppContext) {
    let (store, page_renders, vcx) = page(cx);
    let (page, gain, pan) = (page_renders.get(), renders("gain"), renders("pan"));
    assert!(gain > 0 && pan > 0);

    // A gesture writes the store through the generated Set event.
    change(vcx, "gain", 42);
    vcx.update(|_, cx| assert_eq!(store.state(cx).gain, 42));
    // Upstream GPUI re-renders the ancestors of a notified view (architecture.md), so render
    // isolation is a gpui-fast property; the Store's work is isolated on both.
    if gpui_kit::GPUI_FAST {
        assert_eq!(renders("gain"), gain + 1, "the bound control re-rendered");
        assert_eq!(
            renders("pan"),
            pan,
            "a control bound to another field did not"
        );
        assert_eq!(page_renders.get(), page, "the parent did not re-render");
    } else {
        assert!(renders("gain") > gain);
    }

    // Validation applies to bound edits.
    change(vcx, "gain", 500);
    vcx.update(|_, cx| assert_eq!(store.state(cx).gain, 100));

    // A host write updates the control and never comes back as an edit.
    vcx.update(|_, cx| store.set(Mixer::pan, 7, cx));
    vcx.run_until_parked();
    vcx.update(|_, cx| assert_eq!(store.state(cx).gain, 100, "no echo"));
    if gpui_kit::GPUI_FAST {
        assert_eq!(renders("pan"), pan + 1);
        assert_eq!(page_renders.get(), page);
    }

    // A parent re-render passes new unbound props to the bound control.
    LABELS.with(|l| l.borrow_mut().clear());
    vcx.update(|window, cx| {
        if let Some(Some(page)) = window.root::<Page>() {
            page.update(cx, |page, cx| {
                page.suffix = "dB";
                cx.notify();
            });
        }
    });
    vcx.run_until_parked();
    assert_eq!(
        LABELS.with(|l| l.borrow().clone()),
        ["dB 100"],
        "the bound control rendered the parent's new label in the parent's frame"
    );
}

#[gpui_kit::test]
fn a_parent_render_and_a_store_write_in_one_tick_show_together(cx: &mut TestAppContext) {
    let (store, page_renders, vcx) = page(cx);
    let page = page_renders.get();
    LABELS.with(|l| l.borrow_mut().clear());
    vcx.update(|window, cx| {
        store.set(Mixer::gain, 77, cx);
        if let Some(Some(page)) = window.root::<Page>() {
            page.update(cx, |page, cx| {
                page.suffix = "dB";
                cx.notify();
            });
        }
    });
    vcx.run_until_parked();
    assert_eq!(page_renders.get(), page + 1);
    // One render, in one frame, with both the parent's new prop and the store's new value:
    // never a frame with one of them stale.
    assert_eq!(LABELS.with(|l| l.borrow().clone()), ["dB 77"]);
}

#[gpui_kit::test]
fn notifications_coalesce_to_one_render_per_frame(cx: &mut TestAppContext) {
    let (store, _, vcx) = page(cx);
    let gain = renders("gain");
    vcx.update(|_, cx| {
        for value in [1, 2, 3, 4] {
            store.set(Mixer::gain, value, cx);
        }
    });
    vcx.run_until_parked();
    assert_eq!(
        renders("gain"),
        gain + 1,
        "four writes, one frame, one render"
    );
    vcx.update(|_, cx| assert_eq!(store.state(cx).gain, 4));
}

#[gpui_kit::test]
fn undo_restores_bound_controls(cx: &mut TestAppContext) {
    let (store, _, vcx) = page(cx);
    vcx.update(|_, cx| store.enable_undo(8, cx));
    change(vcx, "gain", 30);
    change(vcx, "gain", 60);
    let gain = renders("gain");
    vcx.update(|_, cx| store.dispatch_now(UndoEvent, cx));
    vcx.run_until_parked();
    vcx.update(|_, cx| assert_eq!(store.state(cx).gain, 30));
    assert_eq!(renders("gain"), gain + 1);
}

// ---- Stateful components ---------------------------------------------------------------

#[component(stateful)]
fn Counter(#[state] count: u32, step: u32) -> impl IntoElement {
    ui! {
        div {
            Knob("counter") {
                value: count
                on_change => count += step
            }
        }
    }
}

store! {
    pub Clicks {
        clicks: u32 = 0,
    }
}

struct Counters {
    store: Store<Clicks>,
}

impl Render for Counters {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.clone();
        ui! {
            div {
                Counter("local", 2) {}
                store(store) {
                    Counter("bound", 5) { count <=> clicks }
                }
            }
        }
    }
}

#[derive(Default)]
struct Sources(Rc<RefCell<Vec<Source>>>);

impl Interceptor<Clicks> for Sources {
    fn after(&mut self, record: &EventRecord, _: &Arc<Clicks>, _: &Arc<Clicks>) {
        self.0.borrow_mut().push(record.source);
    }
}

#[gpui_kit::test]
fn stateful_components_are_observed_and_driven_over_the_bus(cx: &mut TestAppContext) {
    let sources = Rc::new(RefCell::new(Vec::new()));
    let store = cx.update(|cx| {
        let store = Clicks::store(cx);
        store.add_interceptor(Sources(sources.clone()), cx);
        store
    });
    let (_, vcx) = cx.add_window_view({
        let store = store.clone();
        move |_, _| Counters { store }
    });
    vcx.run_until_parked();
    let set = |n: f64| Action {
        name: names::SET_VALUE.into(),
        payload: Value::Num(n),
    };
    vcx.update(|window, cx| {
        let local = ControlId::lookup("local", cx).expect("registered at its id");
        assert_eq!(
            ActionBus::query(local, window, cx).map(|s| s.value),
            Ok(Some(Value::Num(0.0)))
        );
        assert!(ActionBus::dispatch(local, &set(9.0), Source::Mcp, window, cx).is_ok());
        assert_eq!(
            ActionBus::query(local, window, cx).map(|s| s.value),
            Ok(Some(Value::Num(9.0)))
        );
        let invalid = Action {
            name: names::SET_VALUE.into(),
            payload: Value::Str("nine".into()),
        };
        assert!(ActionBus::dispatch(local, &invalid, Source::Mcp, window, cx).is_err());

        // Bound state goes to the store, tagged with the bus source.
        let bound = ControlId::lookup("bound", cx).expect("registered");
        assert!(ActionBus::dispatch(bound, &set(3.0), Source::Shortcut, window, cx).is_ok());
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| assert_eq!(store.state(cx).clicks, 3));
    assert_eq!(*sources.borrow(), [Source::Shortcut]);
    vcx.update(|window, cx| {
        let bound = ControlId::lookup("bound", cx).expect("registered");
        assert_eq!(
            ActionBus::query(bound, window, cx).map(|s| s.value),
            Ok(Some(Value::Num(3.0))),
            "the snapshot mirrors the store"
        );
    });
}

// ---- Store-bound lists -----------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, guiraffe_state::Lens)]
pub struct Step {
    pub velocity: u32,
}

store! {
    pub Pattern {
        steps: KeyedList<u32, Step> = KeyedList::new(),
    }
}

thread_local! {
    static ROW_RENDERS: RefCell<HashMap<u32, usize>> = RefCell::default();
}

struct Sequencer {
    store: Store<Pattern>,
    renders: Rc<Cell<usize>>,
}

impl Render for Sequencer {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        let store = self.store.clone();
        ui! {
            div {
                size_full
                store(store) {
                    for step in <= steps, row_height: px(20.) {
                        div {
                            h: px(20.)
                            {
                                ROW_RENDERS.with(|r| *r.borrow_mut().entry(step.velocity).or_default() += 1);
                                format!("{}", step.velocity)
                            }
                        }
                    }
                }
            }
        }
    }
}

fn row_renders() -> usize {
    ROW_RENDERS.with(|r| r.borrow().values().sum())
}

#[gpui_kit::test]
fn bound_lists_virtualize_and_edit_one_row(cx: &mut TestAppContext) {
    let n = 10_000u32;
    let store = cx.update(|cx| {
        Store::new(
            Pattern {
                steps: (0..n).map(|k| (k, Step { velocity: k })).collect(),
            },
            cx,
        )
    });
    let renders = Rc::new(Cell::new(0));
    let (_, vcx) = cx.add_window_view({
        let store = store.clone();
        let renders = renders.clone();
        move |_, _| Sequencer { store, renders }
    });
    vcx.simulate_resize(gpui_kit::size(px(200.), px(400.)));
    vcx.run_until_parked();
    let mounted = ROW_RENDERS.with(|r| r.borrow().len());
    assert!(
        (1..=100).contains(&mounted),
        "only the viewport mounts: {mounted} of {n} rows rendered"
    );
    let page = renders.get();

    // An offscreen row edit renders nothing.
    let before = row_renders();
    vcx.update(|_, cx| store.set(Pattern::steps.by_key(n - 1).then(Step::velocity), 1, cx));
    vcx.run_until_parked();
    assert_eq!(row_renders(), before);

    // A visible row edit renders that row alone on gpui-fast.
    vcx.update(|_, cx| store.set(Pattern::steps.by_key(3).then(Step::velocity), 77_777, cx));
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert_eq!(
            store.state(cx).steps.get(&3),
            Some(&Step { velocity: 77_777 })
        );
    });
    if gpui_kit::GPUI_FAST {
        assert_eq!(row_renders(), before + 1);
        assert_eq!(renders.get(), page, "the page never re-renders");
    }
    assert!(
        ROW_RENDERS.with(|r| r.borrow().contains_key(&77_777)),
        "the edit drew"
    );

    // An insert at the top shifts the viewport; existing rows keep their views.
    vcx.update(|_, cx| {
        store.dispatch_now(InsertStep(n + 1), cx);
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| assert_eq!(store.state(cx).steps.key_at(0), Some(&(n + 1))));
}

#[derive(Debug)]
struct InsertStep(u32);

impl guiraffe_state::Event<Pattern> for InsertStep {
    fn handle(self, fx: &mut guiraffe_state::Fx<'_, Pattern>) {
        fx.list_insert(Pattern::steps, 0, self.0, Step { velocity: 0 });
    }
}

// ---- Protocol control entities ---------------------------------------------------------

store! {
    pub Prefs {
        dark: bool = false,
        volume: f32 = 0.5,
    }
}

struct PrefsPage {
    store: Store<Prefs>,
}

impl Render for PrefsPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.clone();
        ui! {
            div {
                store(store) {
                    guiraffe_components::controls::ToggleControl {
                        checked <=> dark
                        .style(guiraffe_components::controls::ToggleStyle::SWITCH)
                        .path("prefs/dark")
                        .label("Dark")
                    }
                    guiraffe_components::controls::SliderControl {
                        value <=> volume
                        .path("prefs/volume")
                        .range(0., 1.)
                    }
                }
            }
        }
    }
}

#[gpui_kit::test]
fn control_entities_bind_through_their_events_and_host_setters(cx: &mut TestAppContext) {
    let sources = Rc::new(RefCell::new(Vec::new()));
    let store = cx.update(|cx| {
        guiraffe_components::init(cx);
        let store = Prefs::store(cx);
        store.add_interceptor(PrefSources(sources.clone()), cx);
        store
    });
    let (_, vcx) = cx.add_window_view({
        let store = store.clone();
        move |_, _| PrefsPage { store }
    });
    vcx.run_until_parked();
    let toggle = Action {
        name: names::TOGGLE.into(),
        payload: Value::Null,
    };
    vcx.update(|window, cx| {
        let dark = ControlId::lookup("prefs/dark", cx).expect("registered by .path");
        assert!(ActionBus::dispatch(dark, &toggle, Source::Mcp, window, cx).is_ok());
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| assert!(store.state(cx).dark, "the bus edit reached the store"));
    assert_eq!(
        *sources.borrow(),
        [Source::Mcp],
        "the event carries the bus source"
    );

    // A host write reaches the control without echoing back as an edit.
    vcx.update(|_, cx| store.set(Prefs::volume, 0.25, cx));
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let volume = ControlId::lookup("prefs/volume", cx).expect("registered");
        assert_eq!(
            ActionBus::query(volume, window, cx).map(|s| s.value),
            Ok(Some(Value::Num(0.25)))
        );
    });
    assert_eq!(sources.borrow().len(), 2, "one host write, no echo");
}

struct PrefSources(Rc<RefCell<Vec<Source>>>);

impl Interceptor<Prefs> for PrefSources {
    fn after(&mut self, record: &EventRecord, _: &Arc<Prefs>, _: &Arc<Prefs>) {
        self.0.borrow_mut().push(record.source);
    }
}

// ---- Handles, derived values, row context, activation ---------------------------------

store! {
    pub Inbox {
        items: KeyedList<u32, Step> = KeyedList::new(),
        selected: u32 = 0,
        count: u32 = 0,
        note: SharedString = SharedString::default(),
    }
    events {
        Bump => |s| s.count += 1,
        Shift => |s| { s.count += 1; s.selected -= 1; },
    }
}

thread_local! {
    static INBOX_ROWS: RefCell<Vec<(u32, bool)>> = RefCell::default();
    static PARITY: RefCell<Vec<SharedString>> = RefCell::default();
    static SUMS: RefCell<Vec<u32>> = RefCell::default();
}

struct InboxPage {
    store: Store<Inbox>,
    note: guiraffe_ui::ControlHandle<guiraffe_components::controls::TextInputControl>,
}

impl Render for InboxPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.clone();
        let note = self.note.clone();
        ui! {
            div {
                size_full
                store(store) {
                    guiraffe_components::controls::TextInputControl {
                        value <=> note
                        .path("inbox/note")
                        .element_id("inbox-note")
                        handle: note
                    }
                    guiraffe_components::controls::ButtonControl {
                        .label("Bump")
                        .path("inbox/bump")
                        on_click => Bump
                    }
                    div {
                        let parity <= derived(count, |n| if n % 2 == 0 { "even" } else { "odd" });
                        {
                            PARITY.with(|p| p.borrow_mut().push((*parity).into()));
                            *parity
                        }
                    }
                    div {
                        let sum <= derived((count, selected), |c, s| c + s);
                        {
                            SUMS.with(|p| p.borrow_mut().push(*sum));
                            format!("{sum}")
                        }
                    }
                    for (key, item) in <= items, row_height: px(20.) {
                        div {
                            let selected <= derived(selected, move |s| *s == key);
                            h: px(20.)
                            {
                                // Row bodies get the window and app: theme reads are live.
                                let _theme = guiraffe_core::GuiraffeTheme::global(cx);
                                INBOX_ROWS.with(|r| r.borrow_mut().push((key, *selected)));
                                format!("{} {}", item.velocity, selected)
                            }
                        }
                    }
                }
            }
        }
    }
}

fn inbox(
    cx: &mut TestAppContext,
) -> (
    Store<Inbox>,
    guiraffe_ui::ControlHandle<guiraffe_components::controls::TextInputControl>,
    &mut VisualTestContext,
) {
    let store = cx.update(|cx| {
        guiraffe_components::init(cx);
        Store::new(
            Inbox {
                items: (0..50).map(|k| (k, Step { velocity: k })).collect(),
                ..Inbox::default()
            },
            cx,
        )
    });
    let note = guiraffe_ui::ControlHandle::new();
    let (_, vcx) = cx.add_window_view({
        let store = store.clone();
        let note = note.clone();
        move |_, _| InboxPage { store, note }
    });
    vcx.simulate_resize(gpui_kit::size(px(300.), px(400.)));
    vcx.run_until_parked();
    (store, note, vcx)
}

#[gpui_kit::test]
fn ui_built_controls_expose_handles_and_focus(cx: &mut TestAppContext) {
    let (store, note, vcx) = inbox(cx);
    vcx.update(|window, cx| {
        let control = note.entity().expect("the handle fills on mount");
        // Both the path and the element id name the control.
        assert_eq!(
            control.read(cx).element_id(),
            gpui_kit::ElementId::Name("inbox-note".into())
        );
        assert!(ControlId::lookup("inbox/note", cx).is_some());
        let focus = note.focus_handle(cx).expect("a text input takes focus");
        window.focus(&focus, cx);
        assert!(focus.is_focused(window));
    });
    // `on_click => Event` on a button control dispatches with the activation's source.
    let sources = Rc::new(RefCell::new(Vec::new()));
    vcx.update(|_, cx| store.add_interceptor(InboxSources(sources.clone()), cx));
    vcx.update(|window, cx| {
        let bump = ControlId::lookup("inbox/bump", cx).expect("registered");
        let activate = Action {
            name: names::ACTIVATE.into(),
            payload: Value::Null,
        };
        assert!(ActionBus::dispatch(bump, &activate, Source::Shortcut, window, cx).is_ok());
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| assert_eq!(store.state(cx).count, 1));
    assert_eq!(*sources.borrow(), [Source::Shortcut]);
}

struct InboxSources(Rc<RefCell<Vec<Source>>>);

impl Interceptor<Inbox> for InboxSources {
    fn after(&mut self, record: &EventRecord, _: &Arc<Inbox>, _: &Arc<Inbox>) {
        self.0.borrow_mut().push(record.source);
    }
}

#[gpui_kit::test]
fn derived_values_notify_only_when_the_result_changes(cx: &mut TestAppContext) {
    let (store, _, vcx) = inbox(cx);
    PARITY.with(|p| p.borrow_mut().clear());
    vcx.update(|_, cx| store.set(Inbox::count, 2, cx));
    vcx.run_until_parked();
    if gpui_kit::GPUI_FAST {
        assert!(
            PARITY.with(|p| p.borrow().is_empty()),
            "0 -> 2 is still even"
        );
    }
    vcx.update(|_, cx| {
        store.set(Inbox::count, 3, cx);
        store.set(Inbox::count, 5, cx);
    });
    vcx.run_until_parked();
    // Upstream renders bound children with their notified ancestors: render counts are a
    // gpui-fast property; the values hold on both.
    if gpui_kit::GPUI_FAST {
        assert_eq!(
            PARITY.with(|p| p.borrow().clone()),
            ["odd"],
            "coalesced to one render"
        );
    }
    assert_eq!(
        PARITY.with(|p| p.borrow().last().cloned()),
        Some("odd".into())
    );
}

#[gpui_kit::test]
fn rows_read_the_selection_and_only_two_rows_render(cx: &mut TestAppContext) {
    let (store, _, vcx) = inbox(cx);
    vcx.update(|_, cx| store.set(Inbox::count, 2, cx));
    vcx.run_until_parked();
    INBOX_ROWS.with(|r| r.borrow_mut().clear());
    vcx.update(|_, cx| store.set(Inbox::selected, 4, cx));
    vcx.run_until_parked();
    let mut rendered = INBOX_ROWS.with(|r| r.borrow().clone());
    rendered.sort_unstable();
    assert_eq!(
        rendered,
        [(0, false), (4, true)],
        "the old and new selection only"
    );
}

#[gpui_kit::test]
fn derived_over_several_lenses_recomputes_on_any_input_only(cx: &mut TestAppContext) {
    let (store, _, vcx) = inbox(cx);
    SUMS.with(|p| p.borrow_mut().clear());
    // An unrelated field: no render.
    vcx.update(|_, cx| store.set(Inbox::note, "hi".into(), cx));
    vcx.run_until_parked();
    let fast = gpui_kit::GPUI_FAST;
    assert!(!fast || SUMS.with(|p| p.borrow().is_empty()));
    // Either input: one render; both in one tick: still one.
    vcx.update(|_, cx| store.set(Inbox::count, 2, cx));
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        store.set(Inbox::count, 3, cx);
        store.set(Inbox::selected, 4, cx);
    });
    vcx.run_until_parked();
    if fast {
        assert_eq!(SUMS.with(|p| p.borrow().clone()), [2, 7]);
    }
    assert_eq!(SUMS.with(|p| p.borrow().last().copied()), Some(7));
    // Both inputs change in one flush and the result stays put: no render. (Two separate
    // flushes would notify for the intermediate result, and render once with the last.)
    vcx.update(|_, cx| store.dispatch_now(Shift, cx));
    vcx.run_until_parked();
    if fast {
        assert_eq!(SUMS.with(|p| p.borrow().clone()), [2, 7]);
    }
    assert_eq!(SUMS.with(|p| p.borrow().last().copied()), Some(7));
}
