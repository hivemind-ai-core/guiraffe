use super::*;
use gpui::Context;
use guiraffe_core::{
    protocol::{
        Action, ActionBus, ActionContext, ActionError, Capabilities, ControlSnapshot, Drive,
        Observe, Outcome, Source, names, with_source,
    },
    widget_value::Value,
};
use std::cell::{Cell, RefCell};

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

struct Mount {
    dispatch: Handler,
    binding: RefCell<Binding>,
    click: Rc<Cell<Click>>,
}

// Physical events must run synchronously for propagation, but the callback
// must be free to query or activate this same button after dispatch releases it.
#[derive(Default)]
enum Click {
    #[default]
    Idle,
    Pending,
    Approved(Handler),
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
                ActionBus::current_source(cx).unwrap_or_else(|| source(event)),
                w,
                cx,
            )
        })
    }

    pub(super) fn mount_path(&mut self, window: &mut Window, cx: &mut App) {
        let Some(path) = self.path.take() else { return };
        let mount = window.use_keyed_state(path.clone(), cx, |w, cx: &mut Context<Mount>| {
            let id = ActionBus::register_in(
                &path,
                &cx.entity(),
                "button",
                Capabilities::ACTIVATE,
                w,
                cx,
            );
            let pending = Rc::new(Cell::new(Click::Idle));
            let click = pending.clone();
            let dispatch: Handler = Rc::new(move |event, w, cx| {
                let source = source(event);
                click.set(Click::Pending);
                let result = ActionBus::dispatch_in(
                    id,
                    &Action {
                        name: names::ACTIVATE.into(),
                        payload: Value::Null,
                    },
                    source,
                    w,
                    cx,
                );
                if let Click::Approved(handler) = click.take()
                    && result.is_ok()
                {
                    with_source(source, || handler(event, w, cx));
                }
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
    fn apply(&mut self, (): (), cx: &mut ActionContext<'_, Self>) -> Result<Outcome, ActionError> {
        let binding = self.binding.get_mut();
        if binding.disabled {
            return Err(ActionError::Disabled);
        }
        if let Some(handler) = &binding.handler {
            let handler = handler.clone();
            if matches!(self.click.take(), Click::Pending) {
                self.click.set(Click::Approved(handler));
            } else if let Some(source) = ActionBus::current_source(cx) {
                // Deferred by handle, so a command may press a button of its own window.
                let window = cx.window_handle().ok_or(ActionError::NeedsWindow)?;
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, w, cx| {
                        with_source(source, || handler(&ClickEvent::default(), w, cx));
                    });
                });
            }
        }
        Ok(Outcome::EMPTY)
    }
}
