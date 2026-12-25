//! Mounted 1,000-control fixture for the provisional protocol gates.
use guiraffe_core::{protocol::*, widget_value::Value};
use guiraffe_gpui::{
    App, AppContext, Context, Entity, HeadlessAppContext, IntoElement, ParentElement, Render,
    Window, WindowHandle, div, px, size,
};
use std::sync::Arc;

struct Counter(bool);
impl Observe for Counter {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot {
            checked: Some(self.0),
            ..Default::default()
        }
    }
}
impl Drive for Counter {
    type Action = ();
    type Output = ();
    fn decode(action: &Action) -> Result<(), ActionError> {
        if action.name.as_ref() == names::TOGGLE {
            Ok(())
        } else {
            Err(ActionError::Unsupported)
        }
    }
    fn apply(&mut self, _: (), _: &mut Window, _: &mut Context<Self>) -> Result<(), ActionError> {
        self.0 = !self.0;
        Ok(())
    }
}
struct Host(Vec<Entity<Counter>>);
impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().children(self.0.iter().map(|e| {
            if e.read(cx).0 {
                div().child("on")
            } else {
                div()
            }
        }))
    }
}
pub struct Fixture {
    app: HeadlessAppContext,
    window: WindowHandle<Host>,
    id: Option<ControlId>,
    action: Action,
    batch: Vec<Action>,
}
/// Actions in the measured batch: the inline capacity of `Outcomes`.
pub const BATCH: usize = 8;
impl Fixture {
    pub fn new(registered: bool) -> anyhow::Result<Self> {
        let text = guiraffe_gpui::platform::current_platform(true).text_system();
        let mut app = HeadlessAppContext::with_platform(
            text,
            Arc::new(guiraffe_icons::GuiraffeAssets::COMPONENT),
            || Ok(None),
        );
        let mut id = None;
        let window = app.open_window(size(px(800.), px(600.)), |window, cx| {
            let controls = (0..1000)
                .map(|i| {
                    let entity = cx.new(|_| Counter(false));
                    if registered {
                        id = Some(ActionBus::register(
                            &format!("page/{i}"),
                            &entity,
                            "toggle",
                            Capabilities::TOGGLE,
                            window,
                            cx,
                        ));
                    }
                    entity
                })
                .collect();
            cx.new(|_| Host(controls))
        })?;
        let mut fixture = Self {
            app,
            window,
            id,
            action: Action {
                name: names::TOGGLE.into(),
                payload: Value::Null,
            },
            batch: vec![
                Action {
                    name: names::TOGGLE.into(),
                    payload: Value::Null,
                };
                BATCH
            ],
        };
        for _ in 0..4 {
            fixture.draw()?;
        }
        Ok(fixture)
    }
    pub fn draw(&mut self) -> anyhow::Result<()> {
        self.app
            .update_window(self.window.into(), |_, w, cx| w.draw(cx).clear(cx))?;
        Ok(())
    }
    /// Execute the measured operation outside Callgrind's generated wrapper module.
    pub fn dispatch_once(&mut self) -> anyhow::Result<()> {
        self.dispatch(|call| call())
    }
    /// Measure only the synchronous body within an existing window update.
    pub fn dispatch<R>(
        &mut self,
        measure: impl FnOnce(&mut dyn FnMut()) -> R,
    ) -> anyhow::Result<R> {
        let id = self
            .id
            .ok_or_else(|| anyhow::anyhow!("fixture has no registered target"))?;
        self.app.update_window(self.window.into(), |_, w, cx| {
            // Path resolution is a client-boundary cost; the measured body is dispatch alone.
            assert_eq!(ControlId::lookup("page/999", cx), Some(id));
            let mut result = Ok(Outcome::EMPTY);
            let measured = measure(&mut || {
                result = ActionBus::dispatch(id, &self.action, Source::Script, w, cx);
            });
            result
                .map(|_| measured)
                .map_err(|e| anyhow::anyhow!("dispatch failed: {e:?}"))
        })?
    }
    /// Execute one measured batch outside Callgrind's generated wrapper module.
    pub fn dispatch_batch_once(&mut self) -> anyhow::Result<()> {
        self.dispatch_batch(|call| call())
    }
    /// Measure one `dispatch_batch` of [`BATCH`] toggles within an existing window update.
    pub fn dispatch_batch<R>(
        &mut self,
        measure: impl FnOnce(&mut dyn FnMut()) -> R,
    ) -> anyhow::Result<R> {
        let id = self
            .id
            .ok_or_else(|| anyhow::anyhow!("fixture has no registered target"))?;
        self.app.update_window(self.window.into(), |_, w, cx| {
            let mut result = Ok(Outcomes::new());
            let measured = measure(&mut || {
                result = ActionBus::dispatch_batch(id, &self.batch, Source::Pointer, w, cx)
                    .into_result();
            });
            match result {
                Ok(outcomes) if outcomes.len() == BATCH => Ok(measured),
                other => Err(anyhow::anyhow!("batch failed: {other:?}")),
            }
        })?
    }
}

/// 1,000 adopted control entities of every kind, bound to paths or unbound.
pub struct Controls {
    app: HeadlessAppContext,
    window: WindowHandle<ControlHost>,
}
struct ControlHost(Vec<guiraffe_gpui::AnyView>);
struct Transport {
    id: guiraffe_gpui::SharedString,
    bound: bool,
    label: &'static str,
    disabled: bool,
}
impl Render for Transport {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        use guiraffe_components::button::Button;
        use guiraffe_components::kit::Disableable;
        let button = Button::new(self.id.clone())
            .label(self.label)
            .disabled(self.disabled)
            .on_activate(|_, _, _| {});
        if self.bound {
            button.path(self.id.clone())
        } else {
            button
        }
    }
}
impl Render for ControlHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().children(self.0.iter().cloned().map(|view| {
            use guiraffe_components::{
                input::{Input, InputState},
                kit::{Sizable, Size},
            };
            match view.downcast::<InputState>() {
                Ok(input) => Input::new(&input)
                    .with_size(Size::Medium)
                    .into_any_element(),
                Err(view) => view.into_any_element(),
            }
        }))
    }
}
impl Controls {
    pub fn new(bound: bool) -> anyhow::Result<Self> {
        use guiraffe_components::controls::*;
        let text = guiraffe_gpui::platform::current_platform(true).text_system();
        let mut app = HeadlessAppContext::with_platform(
            text,
            Arc::new(guiraffe_icons::GuiraffeAssets::COMPONENT),
            || Ok(None),
        );
        app.update(guiraffe_components::init);
        let window = app.open_window(size(px(800.), px(600.)), |window, cx| {
            let views = (0..1000)
                .map(|i| {
                    let path = (bound, format!("page/{i}"));
                    let view: guiraffe_gpui::AnyView = match i % 10 {
                        0 => cx
                            .new(|_| Transport {
                                id: path.1.into(),
                                bound,
                                label: "Go",
                                disabled: false,
                            })
                            .into(),
                        1 => with_path(
                            ToggleControl::new(ToggleStyle::CHECKBOX).label("On"),
                            path,
                            ToggleBuilder::path,
                            ToggleBuilder::element_id,
                        )
                        .build(window, cx)
                        .into(),
                        2 => with_path(
                            ToggleControl::new(ToggleStyle::SWITCH),
                            path,
                            ToggleBuilder::path,
                            ToggleBuilder::element_id,
                        )
                        .build(window, cx)
                        .into(),
                        3 => with_path(
                            ValueControl::new().style(ValueStyle::SLIDER),
                            path,
                            ValueBuilder::path,
                            ValueBuilder::element_id,
                        )
                        .build(window, cx)
                        .into(),
                        4 => with_path(
                            guiraffe_components::input::InputState::builder().value("x"),
                            path,
                            guiraffe_components::input::InputBuilder::path,
                            guiraffe_components::input::InputBuilder::element_id,
                        )
                        .build(window, cx)
                        .into(),
                        5 => with_path(
                            guiraffe_components::SelectState::builder().options(["a", "b"]),
                            path,
                            guiraffe_components::select::SelectBuilder::path,
                            guiraffe_components::select::SelectBuilder::element_id,
                        )
                        .build(window, cx)
                        .into(),
                        6 => {
                            let tabs = guiraffe_components::SegmentedControl::new(["a", "b"], cx);
                            tabs.update(cx, |t, cx| {
                                t.set_style(guiraffe_components::SegmentedStyle::TABS, cx)
                            });
                            if let (true, path) = path {
                                guiraffe_components::SegmentedControl::register(
                                    &tabs, &path, window, cx,
                                );
                            }
                            tabs.into()
                        }
                        8 => with_path(
                            ToggleControl::new(ToggleStyle::CHIP).label("M"),
                            path,
                            ToggleBuilder::path,
                            ToggleBuilder::element_id,
                        )
                        .build(window, cx)
                        .into(),
                        9 => with_path(
                            ToggleControl::new(ToggleStyle::LATCHED).tooltip("Rec"),
                            path,
                            ToggleBuilder::path,
                            ToggleBuilder::element_id,
                        )
                        .build(window, cx)
                        .into(),
                        _ => {
                            guiraffe_components::menu::PopupMenu::build(window, cx, |menu, _, _| {
                                let menu =
                                    menu.item(guiraffe_components::menu::PopupMenuItem::new("a"));
                                if bound { menu.path(path.1) } else { menu }
                            })
                            .into()
                        }
                    };
                    view
                })
                .collect();
            cx.new(|_| ControlHost(views))
        })?;
        let mut controls = Self { app, window };
        for _ in 0..4 {
            controls.draw()?;
        }
        Ok(controls)
    }
    pub fn draw(&mut self) -> anyhow::Result<()> {
        self.app
            .update_window(self.window.into(), |_, w, cx| w.draw(cx).clear(cx))?;
        Ok(())
    }
    pub fn registered(&mut self) -> anyhow::Result<usize> {
        self.app.update_window(self.window.into(), |_, w, cx| {
            ActionBus::controls(w, cx).count()
        })
    }
}

/// Bound controls get `path`; unbound ones the same text as an element id, so the
/// two fixtures differ only by registration.
fn with_path<B>(
    builder: B,
    path: (bool, String),
    set: fn(B, String) -> B,
    name: fn(B, String) -> B,
) -> B {
    match path {
        (true, path) => set(builder, path),
        (false, path) => name(builder, path),
    }
}

/// One control of each kind with a host setter, written as a Store watch would:
/// inside an App update, without a window.
pub struct HostWrites {
    app: HeadlessAppContext,
    window: WindowHandle<ControlHost>,
    controls: HostControls,
    flip: bool,
}
struct HostControls {
    button: Entity<Transport>,
    checkbox: Entity<guiraffe_components::controls::ToggleControl>,
    slider: Entity<guiraffe_components::controls::ValueControl>,
    input: Entity<guiraffe_components::input::InputState>,
    select: Entity<guiraffe_components::SelectState>,
    tabs: Entity<guiraffe_components::SegmentedControl>,
    latched: Entity<guiraffe_components::controls::ToggleControl>,
    chip: Entity<guiraffe_components::controls::ToggleControl>,
}
impl HostWrites {
    pub fn new() -> anyhow::Result<Self> {
        use guiraffe_components::controls::*;
        let text = guiraffe_gpui::platform::current_platform(true).text_system();
        let mut app = HeadlessAppContext::with_platform(
            text,
            Arc::new(guiraffe_icons::GuiraffeAssets::COMPONENT),
            || Ok(None),
        );
        app.update(guiraffe_components::init);
        let mut controls = None;
        let window = app.open_window(size(px(800.), px(600.)), |window, cx| {
            let c = HostControls {
                button: cx.new(|_| Transport {
                    id: "host/button".into(),
                    bound: true,
                    label: "",
                    disabled: false,
                }),
                checkbox: ToggleControl::new(ToggleStyle::CHECKBOX)
                    .path("host/checkbox")
                    .build(window, cx),
                slider: ValueControl::new()
                    .style(ValueStyle::SLIDER)
                    .path("host/slider")
                    .build(window, cx),
                input: guiraffe_components::input::InputState::builder()
                    .path("host/input")
                    .build(window, cx),
                select: guiraffe_components::SelectState::builder()
                    .options(["a", "b"])
                    .path("host/select")
                    .build(window, cx),
                tabs: {
                    let tabs = guiraffe_components::SegmentedControl::new(["a", "b"], cx);
                    tabs.update(cx, |t, cx| {
                        t.set_style(guiraffe_components::SegmentedStyle::TABS, cx)
                    });
                    guiraffe_components::SegmentedControl::register(&tabs, "host/tabs", window, cx);
                    tabs
                },
                latched: ToggleControl::new(ToggleStyle::LATCHED)
                    .tooltip("Rec")
                    .path("host/latched")
                    .build(window, cx),
                chip: ToggleControl::new(ToggleStyle::CHIP)
                    .label("M")
                    .path("host/chip")
                    .build(window, cx),
            };
            let views = vec![
                c.button.clone().into(),
                c.checkbox.clone().into(),
                c.slider.clone().into(),
                c.input.clone().into(),
                c.select.clone().into(),
                c.tabs.clone().into(),
                c.latched.clone().into(),
                c.chip.clone().into(),
            ];
            controls = Some(c);
            cx.new(|_| ControlHost(views))
        })?;
        let controls = controls.ok_or_else(|| anyhow::anyhow!("controls were not built"))?;
        let mut fixture = Self {
            app,
            window,
            controls,
            flip: false,
        };
        for _ in 0..4 {
            fixture.write(|call| call())?;
        }
        Ok(fixture)
    }
    /// Run one round of host writes, every value changing, within `measure`.
    pub fn write<R>(&mut self, measure: impl FnOnce(&mut dyn FnMut()) -> R) -> anyhow::Result<R> {
        self.flip = !self.flip;
        let on = self.flip;
        let c = &self.controls;
        // Inside one effect cycle, as in a Store flush; the setters get no window.
        self.app.update_window(self.window.into(), |_, _, cx| {
            measure(&mut || {
                let label = if on { "On" } else { "Off" };
                c.button.update(cx, |b, cx| {
                    b.disabled = on;
                    b.label = label;
                    cx.notify();
                });
                c.checkbox.update(cx, |b, cx| {
                    b.set_checked(on, cx);
                    b.set_label(label, cx);
                });
                c.slider.update(cx, |s, cx| {
                    s.set_value(if on { 30.0 } else { 70.0 }, cx);
                    s.set_label(label, cx);
                });
                c.input.update(cx, |s, cx| {
                    s.set_bound_value(label.into(), cx);
                    s.set_bound_placeholder(label, cx);
                });
                c.select.update(cx, |s, cx| {
                    s.set_selected(Some(usize::from(on)), cx);
                    s.set_label(label, cx);
                });
                c.tabs
                    .update(cx, |s, cx| s.set_selected_index(Some(usize::from(on)), cx));
                c.latched.update(cx, |b, cx| b.set_checked(on, cx));
                c.chip.update(cx, |b, cx| {
                    b.set_checked(on, cx);
                    b.set_label(label, cx);
                });
            })
        })
    }
}
