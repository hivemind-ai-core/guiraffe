//! Shared registration and routing for stateful controls.
use super::{
    Action, ActionBus, ActionContext, ActionError, Capabilities, ControlId, Drive, Observe,
    Outcome, Source, Value,
};
use guiraffe_gpui::{
    AnyWindowHandle, App, AppContext, Context, ElementId, Entity, Render, SharedString, WeakEntity,
    Window,
};
use std::rc::Rc;

/// Identity shared by every control: its bus handle and element id base.
#[derive(Clone, Debug, Default)]
pub struct Identity {
    pub id: Option<ControlId>,
    base: SharedString,
    /// Source of a direct (unregistered) input while its `apply` runs.
    direct: Option<Source>,
    /// For a control built without a window ([`ActionBus::reserve`]): what it registers
    /// as, in the window it renders in.
    deferred: Option<(&'static str, Capabilities)>,
    /// The window a deferred control is registered in.
    mounted: Option<guiraffe_gpui::WindowId>,
    /// The window the control was built for or last rendered in, which a kit state
    /// subscription routes its input through ([`route_in`]).
    pub window: WindowCell,
}

/// The window a control lives in, shared with its kit state subscriptions.
pub type WindowCell = Rc<std::cell::Cell<Option<AnyWindowHandle>>>;

impl Identity {
    pub fn element(&self) -> ElementId {
        ElementId::Name(self.base.clone())
    }
    pub fn child(&self, ix: usize) -> ElementId {
        ElementId::NamedInteger(self.base.clone(), ix as u64)
    }
    /// The source of the edit being applied: the bus dispatch's, else the direct
    /// input's. A host calling `apply` itself is tagged `Host`.
    pub fn source(&self, cx: &App) -> Source {
        ActionBus::current_source(cx)
            .or(self.direct)
            .unwrap_or(Source::Host)
    }
}

/// Build a control, registering its path in `window`; or, without a window, reserving the
/// path for the window it first renders in ([`mount`]).
pub fn build<T: Observe + Drive + Render + Identified>(
    kind: &'static str,
    capabilities: Capabilities,
    path: Option<SharedString>,
    name: Option<SharedString>,
    mut window: Option<&mut Window>,
    cx: &mut App,
    make: impl FnOnce(Identity, Option<&mut Window>, &mut Context<T>) -> T,
) -> Entity<T> {
    let entity = cx.new(|cx| {
        // An explicit element id names the element even when a path registers the control,
        // so tests can find it by either.
        let base = name
            .or_else(|| path.clone())
            .unwrap_or_else(|| format!("{kind}-{}", cx.entity_id().as_u64()).into());
        make(
            Identity {
                id: None,
                base,
                direct: None,
                deferred: None,
                mounted: None,
                window: Rc::new(std::cell::Cell::new(
                    window.as_ref().map(|window| window.window_handle()),
                )),
            },
            window.as_deref_mut(),
            cx,
        )
    });
    if let Some(path) = path {
        match window {
            Some(window) => {
                let id = ActionBus::register_in(&path, &entity, kind, capabilities, window, cx);
                entity.update(cx, |control, _| control.identity_mut().id = Some(id));
            }
            None => {
                let id = ActionBus::reserve(&path, &entity, cx);
                entity.update(cx, |control, _| {
                    let identity = control.identity_mut();
                    identity.id = Some(id);
                    identity.deferred = Some((kind, capabilities));
                });
            }
        }
    }
    entity
}

/// Register a control built without a window in the window it renders in, at its first
/// render there. Once registered, a frame in the same window is one comparison.
pub fn mount<T: Observe + Drive + Identified>(
    control: &mut T,
    window: &Window,
    cx: &mut Context<T>,
) {
    let identity = control.identity_mut();
    let handle = window.window_handle();
    if identity.window.get() != Some(handle) {
        identity.window.set(Some(handle));
    }
    let Some((kind, capabilities)) = identity.deferred else {
        return;
    };
    let here = window.window_handle().window_id();
    if identity.mounted == Some(here) {
        return;
    }
    identity.mounted = Some(here);
    if let Some(id) = identity.id {
        ActionBus::mount(id, &cx.entity(), kind, capabilities, window, cx);
    }
}

/// Access to the shared identity, for the routing helpers.
pub trait Identified {
    fn identity_mut(&mut self) -> &mut Identity;
    fn identity(&self) -> &Identity;
}

/// Route a physical input exactly as a bus client would send it.
pub fn route<T: Observe + Drive + Identified>(
    this: &WeakEntity<T>,
    action: Action,
    source: Source,
    window: &mut Window,
    cx: &mut App,
) -> Result<Outcome, ActionError> {
    let entity = this.upgrade().ok_or(ActionError::UnknownTarget)?;
    match entity.read(cx).identity().id {
        Some(id) => ActionBus::dispatch_in(id, &action, source, window, cx),
        None => entity
            .update(cx, |control, cx| {
                let typed = control.decode_for(&action)?;
                control.identity_mut().direct = Some(source);
                let result =
                    control.apply(typed, &mut ActionContext::new(source, Some(window), cx));
                control.identity_mut().direct = None;
                result
            })
            .map(Into::into),
    }
}

/// Route from a kit state subscription, which runs outside any window update, in the
/// window the control lives in.
pub fn route_in<T: Observe + Drive + Identified>(
    window: &WindowCell,
    this: &WeakEntity<T>,
    action: Action,
    source: Source,
    cx: &mut App,
) -> Result<Outcome, ActionError> {
    let handle = window.get().ok_or(ActionError::NotMounted)?;
    handle
        .update(cx, |_, window, cx| route(this, action, source, window, cx))
        .unwrap_or(Err(ActionError::UnknownTarget))
}

/// Run `f` in the window the control lives in, if it lives in one.
pub fn in_window(window: &WindowCell, cx: &mut App, f: impl FnOnce(&mut Window, &mut App)) {
    if let Some(handle) = window.get() {
        handle.update(cx, |_, window, cx| f(window, cx)).ok();
    }
}

pub fn action(name: &'static str, payload: Value) -> Action {
    Action {
        name: name.into(),
        payload,
    }
}

pub fn bool_payload(action: &Action) -> Result<bool, ActionError> {
    match action.payload {
        Value::Bool(value) => Ok(value),
        _ => Err(ActionError::Invalid("set_value expects a bool")),
    }
}

pub fn num_payload(action: &Action) -> Result<f64, ActionError> {
    match action.payload {
        Value::Num(value) if value.is_finite() => Ok(value),
        _ => Err(ActionError::Invalid("expected a finite number")),
    }
}

pub fn index_payload(action: &Action, len: usize) -> Result<usize, ActionError> {
    let value = num_payload(action)?;
    if value < 0.0 || value.fract() != 0.0 || value >= len as f64 {
        return Err(ActionError::Invalid("index out of range"));
    }
    Ok(value as usize)
}

pub fn enabled(disabled: bool) -> Result<(), ActionError> {
    if disabled {
        Err(ActionError::Disabled)
    } else {
        Ok(())
    }
}
