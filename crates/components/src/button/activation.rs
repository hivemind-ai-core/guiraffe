use super::*;
use gpui::Context;
use guiraffe_core::{
    protocol::{
        Action, ActionBus, ActionError, Capabilities, ControlSnapshot, Drive, Observe, Outcome,
        Source, names,
    },
    widget_value::Value,
};
use std::cell::{Cell, RefCell};

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

struct Mount {
    dispatch: Handler,
    binding: RefCell<Binding>,
    click: Rc<Cell<Option<ClickEvent>>>,
}

#[derive(Default)]
struct Binding {
    label: Option<SharedString>,
    disabled: bool,
    handler: Option<Handler>,
}

fn source(event: &ClickEvent) -> Source {
    match event {
        ClickEvent::Keyboard(_) => Source::Keyboard,
        ClickEvent::Mouse(_) | ClickEvent::Touch(_) => Source::Pointer,
    }
}

impl Button {
    /// Register for inspection and activation while mounted in this window.
    pub fn path(mut self, path: impl Into<SharedString>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Handle physical and programmatic activations with their original source.
    pub fn on_activate(self, handler: impl Fn(Source, &mut Window, &mut App) + 'static) -> Self {
        self.on_click(move |event, w, cx| {
            handler(
                ActionBus::current_source(cx).map_or_else(|| source(event), |s| s),
                w,
                cx,
            )
        })
    }

    pub(super) fn mount_path(&mut self, window: &mut Window, cx: &mut App) {
        let Some(path) = self.path.take() else { return };
        let mount = window.use_keyed_state(path.clone(), cx, |w, cx: &mut Context<Mount>| {
            let id =
                ActionBus::register(&path, &cx.entity(), "button", Capabilities::ACTIVATE, w, cx);
            let pending = Rc::new(Cell::new(None));
            let click = pending.clone();
            let dispatch: Handler = Rc::new(move |event, w, cx| {
                click.set(Some(event.clone()));
                let _ = ActionBus::dispatch(
                    id,
                    &Action {
                        name: names::ACTIVATE.into(),
                        payload: Value::Null,
                    },
                    source(event),
                    w,
                    cx,
                );
                click.set(None);
            });
            Mount {
                dispatch,
                binding: RefCell::default(),
                click: pending,
            }
        });
        let mount = mount.read(cx);
        mount.binding.replace(Binding {
            label: self
                .accessibility_label
                .clone()
                .or_else(|| self.label.clone())
                .or_else(|| self.tooltip.as_ref().map(|t| t.0.clone())),
            disabled: !self.interactive(),
            handler: self.on_click.take(),
        });
        self.on_click = Some(mount.dispatch.clone());
    }
}

impl Observe for Mount {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        let binding = self.binding.borrow();
        ControlSnapshot {
            label: binding.label.as_ref().map(|s| s.as_ref().into()),
            disabled: Some(binding.disabled),
            ..Default::default()
        }
    }
}
impl Drive for Mount {
    type Action = ();
    type Output = Outcome;
    fn decode(action: &Action) -> Result<(), ActionError> {
        (action.name == names::ACTIVATE)
            .then_some(())
            .ok_or(ActionError::Unsupported)
    }
    fn apply(
        &mut self,
        (): (),
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Outcome, ActionError> {
        let binding = self.binding.get_mut();
        if binding.disabled {
            return Err(ActionError::Disabled);
        }
        if let Some(handler) = &binding.handler {
            handler(&self.click.take().unwrap_or_default(), w, cx);
        }
        Ok(Outcome::EMPTY)
    }
}
