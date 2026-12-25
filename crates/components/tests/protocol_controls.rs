//! Every adopted control: physical input and bus input give the same events and state,
//! and a registered control's physical input passes through the bus.
use std::{cell::RefCell, rc::Rc};

use guiraffe_components::button::Button;
use guiraffe_components::controls::*;
use guiraffe_components::icon::IconName;
use guiraffe_components::input::{InputEvent, InputState};
use guiraffe_components::menu::{MenuEvent, PopupMenu, PopupMenuItem};
use guiraffe_components::select::{SelectEvent, SelectState, SelectValue};
use guiraffe_core::props::Disableable;
use guiraffe_core::protocol::{
    Action, ActionBus, ActionError, ControlId, ControlSnapshot, Interceptor, Outcome, Source, names,
};
use guiraffe_core::widget_value::Value;
use guiraffe_gpui::AppContext;
use guiraffe_gpui::{
    AnyView, App, Context, Entity, EventEmitter, Focusable, IntoElement, ParentElement, Render,
    Styled, TestAppContext, VisualTestContext, Window, div, px, test::TestWindowExt,
};

struct Host(Vec<AnyView>);
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(600.)).flex().flex_col().children(self.0.clone())
    }
}

/// Records each dispatch's source, so a test can see physical input on the bus.
#[derive(Default)]
struct Sources(RefCell<Vec<Source>>, Option<ActionError>);
impl Interceptor for Sources {
    fn before(
        &self,
        _: ControlId,
        _: &Action,
        source: Source,
        _: &Window,
        _: &App,
    ) -> Result<(), ActionError> {
        self.0.borrow_mut().push(source);
        self.1.clone().map_or(Ok(()), Err)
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
    }
}

type Built<T> = (Entity<T>, Entity<T>, Entity<T>);

/// Builds three identical controls: unregistered, registered for physical input and
/// registered for bus input.
fn mount<T: Render>(
    cx: &mut TestAppContext,
    make: impl Fn(Option<&'static str>, &mut Window, &mut App) -> Entity<T>,
) -> (Built<T>, &mut VisualTestContext) {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let plain = make(None, window, cx);
        let physical = make(Some("test/physical"), window, cx);
        let bus = make(Some("test/bus"), window, cx);
        let views = vec![
            plain.clone().into(),
            physical.clone().into(),
            bus.clone().into(),
        ];
        built = Some((plain, physical, bus));
        Host(views)
    });
    vcx.run_until_parked();
    let built = built.unwrap_or_else(|| unreachable!());
    (built, vcx)
}

fn record<T: EventEmitter<E>, E: Clone + 'static>(
    vcx: &mut VisualTestContext,
    entity: &Entity<T>,
) -> Rc<RefCell<Vec<E>>> {
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    vcx.update(|_, cx| {
        cx.subscribe(entity, move |_, event: &E, _| {
            sink.borrow_mut().push(event.clone())
        })
        .detach()
    });
    log
}

fn sources(vcx: &mut VisualTestContext, deny: Option<ActionError>) -> Rc<Sources> {
    let hook = Rc::new(Sources(RefCell::default(), deny));
    vcx.update(|window, cx| ActionBus::add_interceptor(hook.clone(), window, cx));
    hook
}

fn bus(
    vcx: &mut VisualTestContext,
    path: &str,
    name: &'static str,
    payload: Value,
) -> Result<Outcome, ActionError> {
    vcx.update(|window, cx| {
        let id = ControlId::lookup(path, cx).ok_or(ActionError::UnknownTarget)?;
        let action = Action {
            name: name.into(),
            payload,
        };
        ActionBus::dispatch(id, &action, Source::Mcp, window, cx)
    })
}

fn snapshot(vcx: &mut VisualTestContext, path: &str) -> Option<ControlSnapshot> {
    vcx.update(|window, cx| ActionBus::query(ControlId::lookup(path, cx)?, window, cx).ok())
}

fn click<T: 'static>(
    vcx: &mut VisualTestContext,
    entity: &Entity<T>,
    id: impl Fn(&T) -> guiraffe_gpui::ElementId,
) {
    let id = vcx.update(|_, cx| id(entity.read(cx)));
    vcx.update(|window, cx| window.click(id, cx));
    vcx.run_until_parked();
}

/// Open the select's menu and click a row of it.
fn pick_row<T: SelectValue>(
    vcx: &mut VisualTestContext,
    entity: &Entity<SelectState<T>>,
    row: usize,
) {
    vcx.update(|window, cx| {
        entity.update(cx, |select, cx| select.set_open(true, window, cx));
        window.render_frame(cx);
        window.click(
            guiraffe_gpui::SharedString::from(format!("list-item-0,{row}")),
            cx,
        );
    });
    vcx.run_until_parked();
}

/// The events of a pick: a pointer's opens and closes the menu around it, a bus client's
/// does not.
fn picked<T: Clone>(change: SelectEvent<T>) -> Vec<SelectEvent<T>> {
    match change {
        SelectEvent::Changed(_, Source::Pointer) => vec![
            SelectEvent::OpenChanged(true),
            change,
            SelectEvent::OpenChanged(false),
        ],
        _ => vec![change],
    }
}

struct ButtonHost {
    path: Option<&'static str>,
    label: &'static str,
    disabled: bool,
    variant: Variant,
    log: Rc<RefCell<Vec<Source>>>,
}

impl ButtonHost {
    fn element_id(&self) -> guiraffe_gpui::ElementId {
        self.path.unwrap_or("plain").into()
    }
}

impl Render for ButtonHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let log = self.log.clone();
        let button = Button::new(self.element_id())
            .label(self.label)
            .disabled(self.disabled)
            .variant(self.variant)
            .on_activate(move |source, _, _| log.borrow_mut().push(source));
        match self.path {
            Some(path) => button.path(path),
            None => button,
        }
    }
}

fn button_fixture(
    path: Option<&'static str>,
    label: &'static str,
    variant: Variant,
    cx: &mut App,
) -> Entity<ButtonHost> {
    cx.new(|_| ButtonHost {
        path,
        label,
        variant,
        disabled: false,
        log: Rc::default(),
    })
}

#[guiraffe_gpui::test]
fn button_pointer_and_bus_activate_identically(cx: &mut TestAppContext) {
    let ((plain, physical, bus_side), vcx) = mount(cx, |path, _, cx| {
        button_fixture(path, "Save", Variant::Default, cx)
    });
    let hook = sources(vcx, None);
    let logs = [
        vcx.update(|_, cx| plain.read(cx).log.clone()),
        vcx.update(|_, cx| physical.read(cx).log.clone()),
        vcx.update(|_, cx| bus_side.read(cx).log.clone()),
    ];
    click(vcx, &plain, ButtonHost::element_id);
    click(vcx, &physical, ButtonHost::element_id);
    assert_eq!(
        bus(vcx, "test/bus", names::ACTIVATE, Value::Null),
        Ok(Outcome::EMPTY)
    );
    for (log, source) in logs
        .iter()
        .zip([Source::Pointer, Source::Pointer, Source::Mcp])
    {
        assert_eq!(*log.borrow(), [source]);
    }
    assert_eq!(*hook.0.borrow(), [Source::Pointer, Source::Mcp]);
    assert_eq!(snapshot(vcx, "test/physical"), snapshot(vcx, "test/bus"));
}

fn toggle_case<T>(
    cx: &mut TestAppContext,
    make: impl Fn(Option<&'static str>, &mut Window, &mut App) -> Entity<T>,
) where
    T: Render + EventEmitter<ToggleEvent>,
{
    let ((plain, physical, bus_side), vcx) = mount(cx, make);
    let hook = sources(vcx, None);
    let logs = [
        record(vcx, &plain),
        record(vcx, &physical),
        record(vcx, &bus_side),
    ];
    for entity in [&plain, &physical] {
        let element = vcx.update(|_, cx| element_of(entity, cx));
        vcx.update(|window, cx| window.click(element, cx));
        vcx.run_until_parked();
    }
    assert_eq!(
        bus(vcx, "test/bus", names::TOGGLE, Value::Null),
        Ok(Outcome(Value::Bool(true)))
    );
    for (log, source) in logs
        .iter()
        .zip([Source::Pointer, Source::Pointer, Source::Mcp])
    {
        assert_eq!(*log.borrow(), [ToggleEvent::Changed(true, source)]);
    }
    assert_eq!(*hook.0.borrow(), [Source::Pointer, Source::Mcp]);
    let physical_state = snapshot(vcx, "test/physical");
    assert_eq!(physical_state.as_ref().and_then(|s| s.checked), Some(true));
    assert_eq!(physical_state, snapshot(vcx, "test/bus"));
    // Setting the current value is a no-op; an invalid payload changes nothing.
    assert_eq!(
        bus(vcx, "test/bus", names::SET_VALUE, Value::Bool(true)),
        Ok(Outcome(Value::Bool(true)))
    );
    assert!(bus(vcx, "test/bus", names::SET_VALUE, Value::Num(1.0)).is_err());
    assert_eq!(logs[2].borrow().len(), 1);
}

fn element_of<T: 'static>(entity: &Entity<T>, cx: &App) -> guiraffe_gpui::ElementId {
    let any = entity.clone().into_any();
    if let Ok(c) = any.downcast::<ToggleControl>() {
        return c.read(cx).element_id();
    }
    unreachable!("not a toggle control")
}

#[guiraffe_gpui::test]
fn checkbox_pointer_and_bus_toggle_identically(cx: &mut TestAppContext) {
    toggle_case(cx, |path, window, cx| {
        let b = ToggleControl::new(ToggleStyle::CHECKBOX).label("Dark");
        match path {
            Some(path) => b.path(path),
            None => b,
        }
        .build(window, cx)
    });
}

#[guiraffe_gpui::test]
fn switch_pointer_and_bus_toggle_identically(cx: &mut TestAppContext) {
    toggle_case(cx, |path, window, cx| {
        let b = ToggleControl::new(ToggleStyle::SWITCH).label("Wi-Fi");
        match path {
            Some(path) => b.path(path),
            None => b,
        }
        .build(window, cx)
    });
}

#[guiraffe_gpui::test]
fn vetoed_pointer_input_leaves_state_unchanged(cx: &mut TestAppContext) {
    let ((_, physical, _), vcx) = mount(cx, |path, window, cx| {
        let b = ToggleControl::new(ToggleStyle::CHECKBOX);
        match path {
            Some(path) => b.path(path),
            None => b,
        }
        .build(window, cx)
    });
    let hook = sources(vcx, Some(ActionError::ReadOnly));
    let log = record(vcx, &physical);
    click(vcx, &physical, ToggleControl::element_id);
    assert_eq!(*hook.0.borrow(), [Source::Pointer]);
    assert!(log.borrow().is_empty());
    assert!(!vcx.update(|_, cx| physical.read(cx).checked()));
}

/// One arrow-key press on a focused control, as a user sends it.
fn key_step<T: guiraffe_gpui::Focusable>(
    vcx: &mut VisualTestContext,
    entity: &Entity<T>,
    key: &str,
) {
    vcx.update(|window, cx| {
        let focus = guiraffe_gpui::Focusable::focus_handle(entity.read(cx), cx);
        window.focus(&focus, cx);
    });
    vcx.simulate_keystrokes(key);
    vcx.run_until_parked();
}

#[guiraffe_gpui::test]
fn slider_keyboard_step_and_bus_increment_identically(cx: &mut TestAppContext) {
    let ((plain, physical, bus_side), vcx) = mount(cx, |path, window, cx| {
        let b = ValueControl::new()
            .style(ValueStyle::SLIDER)
            .mapping(guiraffe_components::mapping::ValueMap::new(0.0, 10.0).step(1.0))
            .value(4.0);
        match path {
            Some(path) => b.path(path),
            None => b,
        }
        .build(window, cx)
    });
    let hook = sources(vcx, None);
    let logs = [
        record(vcx, &plain),
        record(vcx, &physical),
        record(vcx, &bus_side),
    ];
    for entity in [&plain, &physical] {
        key_step(vcx, entity, "right");
    }
    assert_eq!(
        bus(vcx, "test/bus", names::INCREMENT, Value::Null),
        Ok(Outcome(Value::Num(5.0)))
    );
    for ((log, entity), source) in logs.iter().zip([&plain, &physical, &bus_side]).zip([
        Source::Keyboard,
        Source::Keyboard,
        Source::Mcp,
    ]) {
        assert_eq!(*log.borrow(), [ValueEvent::Changed(5.0, source)]);
        assert_eq!(vcx.update(|_, cx| entity.read(cx).value()), 5.0);
    }
    assert_eq!(*hook.0.borrow(), [Source::Keyboard, Source::Mcp]);
    assert_eq!(snapshot(vcx, "test/physical"), snapshot(vcx, "test/bus"));
    assert!(bus(vcx, "test/bus", names::SET_VALUE, Value::Str("x".into())).is_err());
}

#[guiraffe_gpui::test]
fn vetoed_slider_input_changes_nothing(cx: &mut TestAppContext) {
    let ((_, physical, _), vcx) = mount(cx, |path, window, cx| {
        let b = ValueControl::new()
            .style(ValueStyle::SLIDER)
            .mapping(guiraffe_components::mapping::ValueMap::new(0.0, 10.0).step(1.0))
            .value(4.0);
        match path {
            Some(path) => b.path(path),
            None => b,
        }
        .build(window, cx)
    });
    sources(vcx, Some(ActionError::ReadOnly));
    let log = record(vcx, &physical);
    key_step(vcx, &physical, "right");
    assert_eq!(vcx.update(|_, cx| physical.read(cx).value()), 4.0);
    assert_eq!(vcx.update(|_, cx| physical.read(cx).shown()), 4.0);
    assert!(log.borrow().is_empty());
}

#[guiraffe_gpui::test]
fn text_input_typing_and_bus_set_value_identically(cx: &mut TestAppContext) {
    let ((plain, physical, bus_side), vcx) = mount(cx, |path, window, cx| {
        let b = InputState::builder().placeholder("Name");
        match path {
            Some(path) => b.path(path),
            None => b,
        }
        .build(window, cx)
    });
    let hook = sources(vcx, None);
    let logs = [
        record(vcx, &plain),
        record(vcx, &physical),
        record(vcx, &bus_side),
    ];
    for entity in [&plain, &physical] {
        let input = entity;
        vcx.update(|window, cx| {
            input.update(cx, |s, cx| s.focus(window, cx));
            window.input("Ada", cx);
        });
        vcx.run_until_parked();
    }
    assert_eq!(
        bus(vcx, "test/bus", names::SET_VALUE, Value::Str("Ada".into())),
        Ok(Outcome(Value::Str("Ada".into())))
    );
    for ((log, entity), source) in logs.iter().zip([&plain, &physical, &bus_side]).zip([
        Source::Keyboard,
        Source::Keyboard,
        Source::Mcp,
    ]) {
        assert_eq!(
            log.borrow()
                .iter()
                .filter(|e| matches!(e, InputEvent::Changed(_)))
                .cloned()
                .collect::<Vec<_>>(),
            [InputEvent::Changed(source)]
        );
        let value = vcx.update(|_, cx| entity.read(cx).value());
        assert_eq!(value.as_ref(), "Ada");
    }
    assert_eq!(*hook.0.borrow(), [Source::Keyboard, Source::Mcp]);
    assert_eq!(snapshot(vcx, "test/physical"), snapshot(vcx, "test/bus"));
    assert_eq!(
        bus(vcx, "test/bus", names::FOCUS, Value::Null),
        Ok(Outcome::EMPTY)
    );
}

#[guiraffe_gpui::test]
fn select_confirm_and_bus_select_identically(cx: &mut TestAppContext) {
    let ((plain, physical, bus_side), vcx) = mount(cx, |path, window, cx| {
        let b = SelectState::builder()
            .options(["Red", "Green", "Blue"])
            .selected(0);
        match path {
            Some(path) => b.path(path),
            None => b,
        }
        .build(window, cx)
    });
    let hook = sources(vcx, None);
    let logs = [
        record::<_, SelectEvent>(vcx, &plain),
        record::<_, SelectEvent>(vcx, &physical),
        record::<_, SelectEvent>(vcx, &bus_side),
    ];
    for entity in [&plain, &physical] {
        pick_row(vcx, entity, 2);
    }
    assert_eq!(
        bus(vcx, "test/bus", names::SELECT, Value::Num(2.0)),
        Ok(Outcome(Value::Str("Blue".into())))
    );
    for ((log, entity), source) in logs.iter().zip([&plain, &physical, &bus_side]).zip([
        Source::Pointer,
        Source::Pointer,
        Source::Mcp,
    ]) {
        assert_eq!(
            *log.borrow(),
            picked(SelectEvent::Changed(Some("Blue".into()), source))
        );
        assert_eq!(vcx.update(|_, cx| entity.read(cx).selected()), Some(2));
    }
    assert_eq!(*hook.0.borrow(), [Source::Pointer, Source::Mcp]);
    assert_eq!(snapshot(vcx, "test/physical"), snapshot(vcx, "test/bus"));
    assert!(bus(vcx, "test/bus", names::SELECT, Value::Num(3.0)).is_err());
}

/// The tab row (the segmented control with the tabs preset; it replaced `TabsControl`):
/// a click and a bus `select` give the same event, and `set_value` selects by index.
#[guiraffe_gpui::test]
fn tabs_click_and_bus_select_identically(cx: &mut TestAppContext) {
    use guiraffe_components::{
        SegmentId, SegmentedControl, SegmentedEvent, SegmentedStyle, segmented::tab_element_id,
    };
    let ((plain, physical, bus_side), vcx) = mount(cx, |path, window, cx| {
        let tabs = SegmentedControl::new(["One", "Two", "Three"], cx);
        tabs.update(cx, |t, cx| t.set_style(SegmentedStyle::TABS, cx));
        if let Some(path) = path {
            SegmentedControl::register(&tabs, path, window, cx);
        }
        tabs
    });
    let hook = sources(vcx, None);
    let logs = [
        record(vcx, &plain),
        record(vcx, &physical),
        record(vcx, &bus_side),
    ];
    // Three rows share their element ids; the first two (top to bottom) take a click.
    for row in 0..2 {
        let bounds =
            vcx.update(|window, _| window.find_all(tab_element_id(SegmentId(1)))[row].bounds());
        let at = bounds.center();
        vcx.simulate_mouse_down(at, guiraffe_gpui::MouseButton::Left, Default::default());
        vcx.simulate_mouse_up(at, guiraffe_gpui::MouseButton::Left, Default::default());
        vcx.run_until_parked();
    }
    assert!(bus(vcx, "test/bus", names::SELECT, Value::Num(1.0)).is_ok());
    for ((log, entity), source) in logs.iter().zip([&plain, &physical, &bus_side]).zip([
        Source::Pointer,
        Source::Pointer,
        Source::Mcp,
    ]) {
        assert_eq!(
            *log.borrow(),
            [SegmentedEvent::Selected {
                id: SegmentId(1),
                index: 1,
                source
            }]
        );
        assert_eq!(
            vcx.update(|_, cx| entity.read(cx).selected_index(cx)),
            Some(1)
        );
    }
    assert_eq!(*hook.0.borrow(), [Source::Pointer, Source::Mcp]);
    assert_eq!(snapshot(vcx, "test/physical"), snapshot(vcx, "test/bus"));
    assert!(bus(vcx, "test/bus", names::SET_VALUE, Value::Num(2.0)).is_ok());
    assert_eq!(
        vcx.update(|_, cx| bus_side.read(cx).selected_index(cx)),
        Some(2),
        "set_value selects by index"
    );
}

#[guiraffe_gpui::test]
fn menu_click_key_and_bus_activate_identically(cx: &mut TestAppContext) {
    let runs = Rc::new(RefCell::new(0));
    let ((plain, physical, bus_side), vcx) = mount(cx, |path, window, cx| {
        let runs = runs.clone();
        PopupMenu::build(window, cx, |menu, window, cx| {
            let menu = menu
                .item(PopupMenuItem::new("Open"))
                .item(PopupMenuItem::new("Save").on_click(move |_, _, _| *runs.borrow_mut() += 1))
                .item(PopupMenuItem::new("Print").disabled(true))
                .label("More")
                .submenu("Recent", window, cx, |menu, _, _| {
                    menu.item(PopupMenuItem::new("Song"))
                });
            match path {
                Some(path) => menu.path(path),
                None => menu,
            }
        })
    });
    let hook = sources(vcx, None);
    let logs: [Rc<RefCell<Vec<MenuEvent>>>; 3] = [
        record(vcx, &plain),
        record(vcx, &physical),
        record(vcx, &bus_side),
    ];
    // A row's id is its number, so the menus are told apart by where they are.
    vcx.update(|window, cx| window.render_frame(cx));
    for entity in [&plain, &physical] {
        vcx.update(|window, cx| {
            entity.read(cx).focus_handle(cx).focus(window, cx);
        });
        for key in ["down", "down", "enter"] {
            vcx.simulate_keystrokes(key);
        }
        vcx.run_until_parked();
    }
    assert_eq!(
        bus(vcx, "test/bus", names::ACTIVATE, Value::Num(1.0)),
        Ok(Outcome(Value::Num(1.0)))
    );
    for (log, source) in logs
        .iter()
        .zip([Source::Keyboard, Source::Keyboard, Source::Mcp])
    {
        assert_eq!(*log.borrow(), [MenuEvent::Activated(1, source)]);
    }
    assert_eq!(*runs.borrow(), 3, "each pick runs the row's handler once");
    assert_eq!(*hook.0.borrow(), [Source::Keyboard, Source::Mcp]);
    for (row, error) in [
        (2.0, ActionError::Disabled),
        (3.0, ActionError::Invalid("the row is not a command")),
        (9.0, ActionError::Invalid("index out of range")),
    ] {
        assert_eq!(
            bus(vcx, "test/bus", names::ACTIVATE, Value::Num(row)),
            Err(error)
        );
    }
    // A submenu row opens; nothing was picked.
    assert_eq!(
        bus(vcx, "test/bus", names::ACTIVATE, Value::Num(4.0)),
        Ok(Outcome(Value::Num(4.0)))
    );
    assert_eq!(logs[2].borrow().len(), 1);
    assert_eq!(
        snapshot(vcx, "test/bus").and_then(|menu| menu.selected),
        Some(Rc::from([4]))
    );
}

/// An interceptor that refuses a click leaves the menu open and its handler unrun; the
/// click's own event reaches the handler of one it lets through.
#[guiraffe_gpui::test]
fn a_registered_menu_routes_its_clicks(cx: &mut TestAppContext) {
    for deny in [None, Some(ActionError::ReadOnly)] {
        cx.update(guiraffe_components::init);
        let clicks = Rc::new(RefCell::new(Vec::new()));
        let mut built = None;
        let (_, vcx) = cx.add_window_view(|window, cx| {
            let clicks = clicks.clone();
            let menu = PopupMenu::build(window, cx, |menu, _, _| {
                menu.path("test/menu")
                    .item(PopupMenuItem::new("Go").on_click(move |event, _, _| {
                        clicks.borrow_mut().push(event.mouse_position().is_some())
                    }))
            });
            built = Some(menu.clone());
            Host(vec![menu.into()])
        });
        let menu = built.unwrap_or_else(|| unreachable!());
        let hook = sources(vcx, deny.clone());
        let closed = Rc::new(RefCell::new(0));
        vcx.update(|_, cx| {
            let closed = closed.clone();
            cx.subscribe(&menu, move |_, _: &guiraffe_gpui::DismissEvent, _| {
                *closed.borrow_mut() += 1
            })
            .detach();
        });
        click(vcx, &menu, |_| 0usize.into());
        assert_eq!(*hook.0.borrow(), [Source::Pointer]);
        let ran = deny.is_none();
        assert_eq!(*clicks.borrow(), vec![true; usize::from(ran)]);
        assert_eq!(*closed.borrow(), usize::from(ran));
    }
}

#[guiraffe_gpui::test]
fn unbound_controls_register_nothing(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let views: Vec<AnyView> = vec![
            button_fixture(None, "Go", Variant::Default, cx).into(),
            ToggleControl::new(ToggleStyle::CHECKBOX)
                .build(window, cx)
                .into(),
            ValueControl::new()
                .style(ValueStyle::SLIDER)
                .build(window, cx)
                .into(),
            InputState::builder().build(window, cx).into(),
            SelectState::builder()
                .options(["a"])
                .build(window, cx)
                .into(),
            guiraffe_components::SegmentedControl::new(["a"], cx).into(),
            PopupMenu::build(window, cx, |menu, _, _| menu.label("a")).into(),
        ];
        Host(views)
    });
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|window, cx| ActionBus::controls(window, cx).count()),
        0
    );
}

#[guiraffe_gpui::test]
fn host_setters_need_no_window_and_never_emit(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let slider = ValueControl::new()
            .style(ValueStyle::SLIDER)
            .range(0.0, 10.0)
            .path("host/slider")
            .build(window, cx);
        let input = InputState::builder().path("host/input").build(window, cx);
        let select = SelectState::builder()
            .options(["a", "b"])
            .path("host/select")
            .build(window, cx);
        let views: Vec<AnyView> = vec![
            slider.clone().into(),
            input.clone().into(),
            select.clone().into(),
        ];
        built = Some((slider, input, select));
        Host(views)
    });
    let (slider, input, select) = built.unwrap_or_else(|| unreachable!());
    vcx.run_until_parked();
    let slider_log = record(vcx, &slider);
    let input_log = record::<_, InputEvent>(vcx, &input);
    let select_log = record::<_, SelectEvent>(vcx, &select);
    // App-only context, as inside a Store watch: no window in reach.
    vcx.update(|_, cx| {
        let app: &mut App = cx;
        slider.update(app, |c, cx| {
            c.set_value(7.0, cx);
            c.set_label("Volume", cx);
            c.set_disabled(true, cx);
        });
        input.update(app, |c, cx| {
            c.set_bound_value("typed by host".into(), cx);
            c.set_bound_placeholder("Name", cx);
        });
        select.update(app, |c, cx| c.set_selected(Some(1), cx));
    });
    vcx.run_until_parked();
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    let (slider_value, kit_input, selected) = vcx.update(|_, cx| {
        (
            slider.read(cx).value(),
            input.read(cx).value(),
            select.read(cx).selected(),
        )
    });
    assert_eq!(slider_value, 7.0);
    assert_eq!(kit_input.as_ref(), "typed by host");
    assert_eq!(selected, Some(1));
    assert!(slider_log.borrow().is_empty());
    assert!(input_log.borrow().is_empty());
    assert!(select_log.borrow().is_empty());
    let snap = snapshot(vcx, "host/slider");
    assert_eq!(
        snap.as_ref().and_then(|s| s.label.as_deref()),
        Some("Volume: 7"),
        "the accessible name with the formatted value"
    );
    assert_eq!(
        bus(vcx, "host/slider", names::INCREMENT, Value::Null),
        Err(ActionError::Disabled),
        "a host-disabled control rejects bus input"
    );
    assert_eq!(
        snapshot(vcx, "host/input").and_then(|s| s.label).as_deref(),
        Some("Name")
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Theme {
    Light,
    Dark,
    System,
}

#[guiraffe_gpui::test]
fn typed_select_binds_values_by_pointer_and_bus(cx: &mut TestAppContext) {
    let ((plain, physical, bus_side), vcx) = mount(cx, |path, window, cx| {
        let b = SelectState::builder()
            .options([
                (Theme::Light, "Light"),
                (Theme::Dark, "Dark"),
                (Theme::System, "System"),
            ])
            .selected_value(Theme::Light);
        match path {
            Some(path) => b.path(path),
            None => b,
        }
        .build(window, cx)
    });
    let hook = sources(vcx, None);
    let logs = [
        record::<_, SelectEvent<Theme>>(vcx, &plain),
        record::<_, SelectEvent<Theme>>(vcx, &physical),
        record::<_, SelectEvent<Theme>>(vcx, &bus_side),
    ];
    for entity in [&plain, &physical] {
        pick_row(vcx, entity, 1);
    }
    assert_eq!(
        bus(vcx, "test/bus", names::SELECT, Value::Num(1.0)),
        Ok(Outcome(Value::Str("Dark".into())))
    );
    for ((log, entity), source) in logs.iter().zip([&plain, &physical, &bus_side]).zip([
        Source::Pointer,
        Source::Pointer,
        Source::Mcp,
    ]) {
        assert_eq!(
            *log.borrow(),
            picked(SelectEvent::Changed(Some(Theme::Dark), source))
        );
        assert_eq!(
            vcx.update(|_, cx| entity.read(cx).selected_value().copied()),
            Some(Theme::Dark)
        );
    }
    assert_eq!(*hook.0.borrow(), [Source::Pointer, Source::Mcp]);
    assert_eq!(snapshot(vcx, "test/physical"), snapshot(vcx, "test/bus"));
    // A host write by value selects without emitting.
    let found =
        vcx.update(|_, cx| bus_side.update(cx, |c, cx| c.set_selected_value(&Theme::System, cx)));
    assert!(found);
    vcx.run_until_parked();
    assert_eq!(logs[2].borrow().len(), 1);
    assert_eq!(vcx.update(|_, cx| bus_side.read(cx).selected()), Some(2));
}

#[guiraffe_gpui::test]
fn one_way_disabled_blocks_pointer_and_bus(cx: &mut TestAppContext) {
    let ((_, physical, bus_side), vcx) = mount(cx, |path, _, cx| {
        button_fixture(path, "Go", Variant::Default, cx)
    });
    let logs = [
        vcx.update(|_, cx| physical.read(cx).log.clone()),
        vcx.update(|_, cx| bus_side.read(cx).log.clone()),
    ];
    vcx.update(|_, cx| {
        for entity in [&physical, &bus_side] {
            entity.update(cx, |c, cx| {
                c.disabled = true;
                c.label = "Stop";
                cx.notify();
            });
        }
    });
    vcx.run_until_parked();
    click(vcx, &physical, ButtonHost::element_id);
    assert_eq!(
        bus(vcx, "test/bus", names::ACTIVATE, Value::Null),
        Err(ActionError::Disabled)
    );
    for log in &logs {
        assert!(log.borrow().is_empty());
    }
    assert_eq!(snapshot(vcx, "test/physical"), snapshot(vcx, "test/bus"));
    assert_eq!(
        snapshot(vcx, "test/bus").and_then(|s| s.label).as_deref(),
        Some("Stop")
    );
}

#[guiraffe_gpui::test]
fn events_carry_the_dispatch_source(cx: &mut TestAppContext) {
    use guiraffe_core::protocol::Drive;
    let ((plain, _, bus_side), vcx) = mount(cx, |path, window, cx| {
        let b = ToggleControl::new(ToggleStyle::SWITCH);
        match path {
            Some(path) => b.path(path),
            None => b,
        }
        .build(window, cx)
    });
    let bus_log = record(vcx, &bus_side);
    let plain_log = record(vcx, &plain);
    vcx.update(|window, cx| {
        let id = bus_side
            .read(cx)
            .control_id()
            .unwrap_or_else(|| unreachable!());
        let toggle = Action {
            name: names::TOGGLE.into(),
            payload: Value::Null,
        };
        assert!(ActionBus::dispatch(id, &toggle, Source::Script, window, cx).is_ok());
        let batch = ActionBus::dispatch_batch(id, &[toggle], Source::Ribbon, window, cx);
        assert!(batch.into_result().is_ok());
        // A host applying a typed action itself, outside any dispatch.
        plain.update(cx, |c, cx| {
            c.apply(ToggleAction::Toggle, window, cx).map(drop)
        })
    })
    .unwrap_or_else(|e| panic!("{e:?}"));
    vcx.run_until_parked();
    assert_eq!(
        *bus_log.borrow(),
        [
            ToggleEvent::Changed(true, Source::Script),
            ToggleEvent::Changed(false, Source::Ribbon)
        ]
    );
    assert_eq!(
        *plain_log.borrow(),
        [ToggleEvent::Changed(true, Source::Host)]
    );
}

#[guiraffe_gpui::test]
fn button_variants_survive_host_writes(cx: &mut TestAppContext) {
    let ((_, physical, bus_side), vcx) = mount(cx, |path, _, cx| {
        button_fixture(path, "Reject", Variant::Outline, cx)
    });
    let logs = [
        vcx.update(|_, cx| physical.read(cx).log.clone()),
        vcx.update(|_, cx| bus_side.read(cx).log.clone()),
    ];
    assert_eq!(
        vcx.update(|_, cx| physical.read(cx).variant),
        Variant::Outline
    );
    vcx.update(|_, cx| {
        physical.update(cx, |b, cx| {
            b.label = "Accept";
            cx.notify()
        });
        bus_side.update(cx, |b, cx| {
            b.variant = Variant::Filled;
            cx.notify()
        });
    });
    vcx.run_until_parked();
    click(vcx, &physical, ButtonHost::element_id);
    assert_eq!(
        bus(vcx, "test/bus", names::ACTIVATE, Value::Null),
        Ok(Outcome::EMPTY)
    );
    assert_eq!(*logs[0].borrow(), [Source::Pointer]);
    assert_eq!(*logs[1].borrow(), [Source::Mcp]);
    let (a, b) = vcx.update(|_, cx| (physical.read(cx).variant, bus_side.read(cx).variant));
    assert_eq!((a, b), (Variant::Outline, Variant::Filled));
}

#[guiraffe_gpui::test]
fn latched_button_pointer_and_bus_toggle_identically(cx: &mut TestAppContext) {
    let ((plain, physical, bus_side), vcx) = mount(cx, |path, window, cx| {
        let b = ToggleControl::new(ToggleStyle {
            size: Some(ControlSize::XSmall),
            ..ToggleStyle::LATCHED
        })
        .icon(IconName::Play)
        .tooltip("Record");
        match path {
            Some(path) => b.path(path),
            None => b,
        }
        .build(window, cx)
    });
    let hook = sources(vcx, None);
    let logs = [
        record::<_, ToggleEvent>(vcx, &plain),
        record::<_, ToggleEvent>(vcx, &physical),
        record::<_, ToggleEvent>(vcx, &bus_side),
    ];
    click(vcx, &plain, ToggleControl::element_id);
    click(vcx, &physical, ToggleControl::element_id);
    assert_eq!(
        bus(vcx, "test/bus", names::TOGGLE, Value::Null),
        Ok(Outcome(Value::Bool(true)))
    );
    for (log, source) in logs
        .iter()
        .zip([Source::Pointer, Source::Pointer, Source::Mcp])
    {
        assert_eq!(*log.borrow(), [ToggleEvent::Changed(true, source)]);
    }
    assert_eq!(*hook.0.borrow(), [Source::Pointer, Source::Mcp]);
    assert_eq!(snapshot(vcx, "test/physical"), snapshot(vcx, "test/bus"));
    let snap = snapshot(vcx, "test/bus");
    assert_eq!(snap.as_ref().and_then(|s| s.checked), Some(true));
    assert_eq!(
        snap.and_then(|s| s.label).as_deref(),
        Some("Record"),
        "an icon-only button is named by its tooltip"
    );
    assert_eq!(
        bus(vcx, "test/bus", names::ACTIVATE, Value::Null),
        Err(ActionError::Unsupported)
    );
    assert_eq!(
        bus(vcx, "test/bus", names::SET_VALUE, Value::Bool(false)),
        Ok(Outcome(Value::Bool(false)))
    );
    // A host write: no window, no event.
    vcx.update(|_, cx| {
        let app: &mut App = cx;
        bus_side.update(app, |b, cx| b.set_checked(true, cx));
        physical.update(app, |b, cx| b.set_checked(false, cx));
    });
    vcx.run_until_parked();
    assert_eq!(logs[2].borrow().len(), 2);
    assert!(vcx.update(|_, cx| bus_side.read(cx).checked()));
}

#[guiraffe_gpui::test]
fn toggle_chip_pointer_and_bus_toggle_identically(cx: &mut TestAppContext) {
    let ((plain, physical, bus_side), vcx) = mount(cx, |path, window, cx| {
        let b = ToggleControl::new(ToggleStyle::CHIP)
            .label("M")
            .tooltip("Mute");
        match path {
            Some(path) => b.path(path),
            None => b,
        }
        .build(window, cx)
    });
    let hook = sources(vcx, None);
    let logs = [
        record(vcx, &plain),
        record(vcx, &physical),
        record(vcx, &bus_side),
    ];
    click(vcx, &plain, ToggleControl::element_id);
    click(vcx, &physical, ToggleControl::element_id);
    assert_eq!(
        bus(vcx, "test/bus", names::SET_VALUE, Value::Bool(true)),
        Ok(Outcome(Value::Bool(true)))
    );
    for (log, source) in logs
        .iter()
        .zip([Source::Pointer, Source::Pointer, Source::Mcp])
    {
        assert_eq!(*log.borrow(), [ToggleEvent::Changed(true, source)]);
    }
    assert_eq!(*hook.0.borrow(), [Source::Pointer, Source::Mcp]);
    assert_eq!(snapshot(vcx, "test/physical"), snapshot(vcx, "test/bus"));
    assert_eq!(
        snapshot(vcx, "test/bus").and_then(|s| s.label).as_deref(),
        Some("Mute")
    );
    vcx.update(|_, cx| bus_side.update(cx, |c, cx| c.set_checked(false, cx)));
    vcx.run_until_parked();
    assert_eq!(logs[2].borrow().len(), 1);
    assert!(!vcx.update(|_, cx| bus_side.read(cx).checked()));
}

#[guiraffe_gpui::test]
fn vertical_slider_steps_and_bus_like_horizontal(cx: &mut TestAppContext) {
    let ((plain, physical, bus_side), vcx) = mount(cx, |path, window, cx| {
        let b = ValueControl::new()
            .style(ValueStyle {
                length: Some(120.),
                ..ValueStyle::FADER
            })
            .mapping(guiraffe_components::mapping::ValueMap::new(0.0, 10.0).step(1.0))
            .value(4.0);
        match path {
            Some(path) => b.path(path),
            None => b,
        }
        .build(window, cx)
    });
    let hook = sources(vcx, None);
    let logs = [
        record(vcx, &plain),
        record(vcx, &physical),
        record(vcx, &bus_side),
    ];
    for entity in [&plain, &physical] {
        key_step(vcx, entity, "up");
    }
    assert_eq!(
        bus(vcx, "test/bus", names::SET_VALUE, Value::Num(5.0)),
        Ok(Outcome(Value::Num(5.0)))
    );
    for (log, source) in logs
        .iter()
        .zip([Source::Keyboard, Source::Keyboard, Source::Mcp])
    {
        assert_eq!(*log.borrow(), [ValueEvent::Changed(5.0, source)]);
    }
    assert_eq!(*hook.0.borrow(), [Source::Keyboard, Source::Mcp]);
    assert_eq!(snapshot(vcx, "test/physical"), snapshot(vcx, "test/bus"));
    let track = vcx.update(|window, cx| {
        window.render_frame(cx);
        physical.read(cx).painted_bounds().expect("painted")
    });
    let (w, h) = (f32::from(track.size.width), f32::from(track.size.height));
    assert!(h > w, "a vertical track: {w}x{h}");
    assert_eq!(h, 120.0, "the fader's length is the track's");
}

#[guiraffe_gpui::test]
fn cycle_routes_pointer_keyboard_and_bus_through_the_same_transition(cx: &mut TestAppContext) {
    use guiraffe_gpui::{Modifiers, MouseButton, point};
    cx.update(guiraffe_components::init);
    let cycle = cx.update(|cx| {
        CycleControl::new()
            .options(["4", "8", "16"].map(|v| CycleOption::new(v, v)))
            .element_id("resolution")
            .path("grid/resolution")
            .build_later(cx)
    });
    let (_, vcx) = cx.add_window_view(|_, _| Host(vec![cycle.clone().into()]));
    vcx.run_until_parked();
    let log = record::<_, CycleEvent>(vcx, &cycle);
    click(vcx, &cycle, CycleControl::element_id);
    let pos = point(px(8.), px(8.));
    vcx.simulate_mouse_down(pos, MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(pos, MouseButton::Right, Modifiers::default());
    vcx.update(|window, cx| window.focus_next(cx));
    vcx.update(|window, cx| {
        assert!(window.focused(cx).is_some());
        window.draw(cx).clear(cx);
    });
    let key = guiraffe_gpui::Keystroke::parse("space").expect("space key");
    vcx.simulate_event(guiraffe_gpui::KeyDownEvent {
        keystroke: key.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    vcx.simulate_event(guiraffe_gpui::KeyUpEvent { keystroke: key });
    let path = "grid/resolution";
    assert_eq!(
        bus(vcx, path, names::PREVIOUS, Value::Null),
        Ok(Outcome(Value::Str("4".into())))
    );
    assert_eq!(
        bus(vcx, path, names::SET_VALUE, Value::Str("16".into())),
        Ok(Outcome(Value::Str("16".into())))
    );
    assert_eq!(
        bus(vcx, path, names::NEXT, Value::Null),
        Ok(Outcome(Value::Str("4".into())))
    );
    vcx.update(|_, cx| {
        cycle.update(cx, |cycle, cx| {
            assert!(cycle.set_value("8", cx).is_ok());
            cycle.set_disabled(true, cx);
        })
    });
    assert_eq!(
        bus(vcx, path, names::NEXT, Value::Null),
        Err(ActionError::Disabled)
    );
    assert_eq!(
        *log.borrow(),
        [
            ("8", Source::Pointer),
            ("4", Source::Pointer),
            ("8", Source::Keyboard),
            ("4", Source::Mcp),
            ("16", Source::Mcp),
            ("4", Source::Mcp)
        ]
        .map(|(v, s)| CycleEvent::Changed(v.into(), s))
    );
}

#[guiraffe_gpui::test]
fn cycle_toolbar_labels_meet_contrast_in_both_schemes(cx: &mut TestAppContext) {
    use guiraffe_core::ActiveTheme;
    use guiraffe_core::{GuiraffeTheme, Rgb, Scheme};
    fn rgb(color: guiraffe_gpui::Hsla) -> Rgb {
        let c = color.to_rgb();
        Rgb {
            r: (255. * c.r).round() as u8,
            g: (255. * c.g).round() as u8,
            b: (255. * c.b).round() as u8,
            a: (255. * c.a).round() as u8,
        }
    }
    cx.update(guiraffe_components::init);
    cx.update(|cx| {
        for scheme in [Scheme::Light, Scheme::Dark] {
            let theme = GuiraffeTheme {
                scheme,
                ..Default::default()
            };
            let surface = theme.surfaces().body;
            guiraffe_core::apply(theme, cx);
            let kit = cx.theme();
            for (label, background) in [
                (kit.button_foreground, rgb(kit.button).over(surface)),
                (kit.secondary_foreground, surface),
            ] {
                let ratio = rgb(label).over(background).contrast(background);
                assert!(ratio >= 4.5, "{scheme:?} label contrast {ratio}");
            }
        }
    });
}

#[guiraffe_gpui::test]
fn one_toggle_restyled_keeps_its_state_and_events(cx: &mut TestAppContext) {
    let ((_, physical, _), vcx) = mount(cx, |path, window, cx| {
        let b = ToggleControl::new(ToggleStyle::CHIP)
            .label("M")
            .tooltip("Mute");
        match path {
            Some(path) => b.path(path),
            None => b,
        }
        .build(window, cx)
    });
    let log = record(vcx, &physical);
    click(vcx, &physical, ToggleControl::element_id);
    // The same control drawn as a switch, then a checkbox: a click still toggles it.
    vcx.update(|_, cx| physical.update(cx, |c, cx| c.set_style(ToggleStyle::SWITCH, cx)));
    vcx.run_until_parked();
    click(vcx, &physical, ToggleControl::element_id);
    vcx.update(|_, cx| {
        physical.update(cx, |c, cx| {
            c.update_style(|s| s.look = ToggleLook::Checkbox, cx)
        })
    });
    vcx.run_until_parked();
    click(vcx, &physical, ToggleControl::element_id);
    assert_eq!(
        *log.borrow(),
        [
            ToggleEvent::Changed(true, Source::Pointer),
            ToggleEvent::Changed(false, Source::Pointer),
            ToggleEvent::Changed(true, Source::Pointer),
        ]
    );
    let style = vcx.update(|_, cx| *physical.read(cx).style());
    assert_eq!(
        style,
        ToggleStyle {
            look: ToggleLook::Checkbox,
            ..ToggleStyle::SWITCH
        }
    );
}

#[guiraffe_gpui::test]
fn input_host_writes_are_silent_and_vetoed_edits_restore_the_host_value(cx: &mut TestAppContext) {
    let ((_, input, _), vcx) = mount(cx, |path, window, cx| {
        let builder = InputState::builder();
        match path {
            Some(path) => builder.path(path),
            None => builder,
        }
        .build(window, cx)
    });
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
    let log = record::<_, InputEvent>(vcx, &input);
    vcx.update(|window, cx| input.update(cx, |s, cx| s.set_value("original", window, cx)));
    vcx.run_until_parked();
    assert!(log.borrow().is_empty());
    let hook = sources(vcx, Some(ActionError::ReadOnly));
    vcx.update(|window, cx| {
        input.update(cx, |s, cx| s.focus(window, cx));
        window.input("x", cx);
    });
    vcx.run_until_parked();
    assert_eq!(*hook.0.borrow(), [Source::Keyboard]);
    assert_eq!(vcx.update(|_, cx| input.read(cx).value()), "original");
    assert_eq!(*log.borrow(), [InputEvent::Focus]);
}

#[guiraffe_gpui::test]
fn input_reports_focus_submit_and_blur_in_order(cx: &mut TestAppContext) {
    let ((input, _, _), vcx) = mount(cx, |_, window, cx| InputState::builder().build(window, cx));
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
    let log = record::<_, InputEvent>(vcx, &input);
    vcx.update(|window, cx| {
        input.update(cx, |s, cx| s.focus(window, cx));
        window.render_frame(cx);
        window.dispatch_action(
            Box::new(guiraffe_components::input::Enter {
                secondary: false,
                shift: false,
            }),
            cx,
        );
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.blur(cx);
        window.render_frame(cx);
    });
    vcx.run_until_parked();
    assert_eq!(
        *log.borrow(),
        [
            InputEvent::Focus,
            InputEvent::Submitted {
                source: Source::Keyboard,
                secondary: false,
                shift: false,
            },
            InputEvent::Blur
        ]
    );
}
