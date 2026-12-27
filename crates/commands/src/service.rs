use crate::{
    Args, Choices, Command, CommandAvailability, CommandId, ContextStack, Error, Keybinding,
    Platform, model,
};
use guiraffe_core::keys;
use guiraffe_core::protocol::{
    Action, ActionBus, ActionError, CommandFailure, CommandRun, Outcome, Source, set_command_runner,
};
use guiraffe_core::widget_value::Value;
use guiraffe_gpui::{
    AnyWindowHandle, App, AppContext, BorrowAppContext, Entity, Global, KeyBinding, WeakEntity,
    Window,
};
use std::{cell::OnceCell, collections::HashMap, rc::Rc};

/// One run of a command, as its handler sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Payload {
    id: CommandId,
    source: Source,
    args: Args,
}
impl Payload {
    pub fn id(&self) -> &CommandId {
        &self.id
    }
    pub fn source(&self) -> Source {
        self.source
    }
    /// The validated arguments, one per declared parameter.
    pub fn args(&self) -> &Args {
        &self.args
    }
    /// One argument. The typed getters ([`Payload::str`], [`Payload::number`],
    /// [`Payload::integer`], [`Payload::bool`]) return an error a handler can pass on.
    pub fn arg(&self, id: &str) -> Option<&Value> {
        self.args.get(id)
    }
    pub fn str(&self, id: &str) -> Result<&str, Error> {
        self.args.str(id)
    }
    pub fn number(&self, id: &str) -> Result<f64, Error> {
        self.args.number(id)
    }
    pub fn integer(&self, id: &str) -> Result<i64, Error> {
        self.args.integer(id)
    }
    pub fn bool(&self, id: &str) -> Result<bool, Error> {
        self.args.bool(id)
    }
}

/// What a command handler runs with: the [`App`] (this derefs to it), and the window when
/// there is one. Commands that only change state never ask for the window, so they also run
/// from scripts, tests and MCP clients with no window open.
pub struct CommandContext<'a> {
    cx: &'a mut App,
    window: Option<&'a mut Window>,
}
impl CommandContext<'_> {
    pub fn window(&mut self) -> Option<&mut Window> {
        self.window.as_deref_mut()
    }
    /// The window and the app, for work that lives in a window, or [`Error::NeedsWindow`].
    pub fn require_window(&mut self) -> Result<(&mut Window, &mut App), Error> {
        match &mut self.window {
            Some(window) => Ok((window, self.cx)),
            None => Err(Error::NeedsWindow),
        }
    }
}
impl std::ops::Deref for CommandContext<'_> {
    type Target = App;
    fn deref(&self) -> &App {
        self.cx
    }
}
impl std::ops::DerefMut for CommandContext<'_> {
    fn deref_mut(&mut self) -> &mut App {
        self.cx
    }
}
guiraffe_core::forward_app_context!([] CommandContext<'_>, cx);

/// What a command handler may return: nothing, a value, an [`Outcome`], or a `Result` of
/// one of them.
pub trait CommandResult {
    fn into_result(self) -> Result<Outcome, Error>;
}
impl CommandResult for () {
    fn into_result(self) -> Result<Outcome, Error> {
        Ok(Outcome::EMPTY)
    }
}
impl CommandResult for Value {
    fn into_result(self) -> Result<Outcome, Error> {
        Ok(Outcome(self))
    }
}
impl CommandResult for Outcome {
    fn into_result(self) -> Result<Outcome, Error> {
        Ok(self)
    }
}
impl<T: CommandResult> CommandResult for Result<T, Error> {
    fn into_result(self) -> Result<Outcome, Error> {
        self.and_then(T::into_result)
    }
}

/// Whether a key whose command answered `error` is used up: the command panicked or was
/// refused, so it was the one the key meant, and no other handler may act instead.
fn ran_or_refused(error: &Error) -> bool {
    matches!(error, Error::HandlerPanicked(_) | Error::Refused(_))
}

type Run = dyn Fn(&Payload, &mut CommandContext<'_>) -> Result<Outcome, Error>;
/// What a command does: a closure, or a declarative "apply action X to control Y".
#[derive(Clone)]
pub struct Handler(HandlerKind);
#[derive(Clone)]
enum HandlerKind {
    Run(Rc<Run>),
    Apply(Rc<crate::control::ControlAction>),
}
impl Handler {
    /// A closure returning any [`CommandResult`]: nothing, a value, or a `Result`.
    pub fn new<R: CommandResult>(
        f: impl Fn(&Payload, &mut CommandContext<'_>) -> R + 'static,
    ) -> Self {
        Self(HandlerKind::Run(Rc::new(move |payload, cx| {
            f(payload, cx).into_result()
        })))
    }
    /// A closure that always works on a window: focus, dialogs, menus. Without a window the
    /// command answers [`Error::NeedsWindow`].
    pub fn in_window<R: CommandResult>(
        f: impl Fn(&Payload, &mut Window, &mut App) -> R + 'static,
    ) -> Self {
        Self::new(move |payload, cx| {
            let (window, cx) = cx.require_window()?;
            f(payload, window, cx).into_result()
        })
    }
    /// Apply `action` to the control or store at `path` on the action bus, with the
    /// invocation's source. No closure, so the binding is data (serialisable, inspectable).
    pub fn apply(path: impl Into<guiraffe_gpui::SharedString>, action: Action) -> Self {
        Self(HandlerKind::Apply(Rc::new(crate::control::ControlAction {
            path: path.into(),
            action,
        })))
    }
    /// The declarative target, when this handler is one.
    pub fn control_action(&self) -> Option<&crate::control::ControlAction> {
        match &self.0 {
            HandlerKind::Apply(apply) => Some(apply),
            HandlerKind::Run(_) => None,
        }
    }
    /// Run as one unit, between the interceptors of the action bus. An action on a control is
    /// both already on the bus, so it is not wrapped again.
    fn invoke(
        &self,
        payload: &Payload,
        window: Option<&mut Window>,
        handle: Option<AnyWindowHandle>,
        cx: &mut App,
    ) -> Result<Outcome, Error> {
        let run = match &self.0 {
            HandlerKind::Run(run) => run,
            HandlerKind::Apply(apply) => {
                return apply.run(Some(payload.id.as_str()), payload.source, window, cx);
            }
        };
        let command = CommandRun {
            id: payload.id.as_str(),
            source: payload.source,
            window,
            handle,
        };
        ActionBus::run_command(
            command,
            || payload.args.to_value(),
            cx,
            |window, cx| run(payload, &mut CommandContext { cx, window }),
            Error::to_action_error,
        )
        .map_err(|failure| match failure {
            CommandFailure::Refused(error) => Error::Refused(error),
            CommandFailure::Panicked => Error::HandlerPanicked(payload.id.to_string()),
            CommandFailure::Failed(error) => error,
        })
    }
}
impl PartialEq for Handler {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (HandlerKind::Run(a), HandlerKind::Run(b)) => Rc::ptr_eq(a, b),
            (HandlerKind::Apply(a), HandlerKind::Apply(b)) => a == b,
            _ => false,
        }
    }
}
impl Eq for Handler {}
/// Every conflict in the active keymap: same binding on several commands, and bindings
/// that are a chord prefix of another (the shorter one waits for a possible second key).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConflictReport {
    pub exact: Vec<model::Conflict>,
    pub prefixes: Vec<model::PrefixConflict>,
}
impl ConflictReport {
    pub fn is_empty(&self) -> bool {
        self.exact.is_empty() && self.prefixes.is_empty()
    }
}
#[derive(Clone)]
pub(crate) enum MenuRow {
    Heading(guiraffe_gpui::SharedString),
    Item {
        id: CommandId,
        /// The button's element id, built once per row instead of per frame.
        element_id: guiraffe_gpui::SharedString,
        title: guiraffe_gpui::SharedString,
        hint: guiraffe_gpui::SharedString,
    },
}
/// What changed in a [`RegistryState`] beyond a plain notification.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RegistryEvent {
    /// One command's availability (enabled flag or disabled reason) changed. The registry
    /// also notifies, but its [`RegistryState::revision`] does not move: listings stay valid
    /// and only that command's row needs repainting.
    AvailabilityChanged(CommandId),
    /// One toggle command's [`crate::Command::checked`] state changed. Like availability,
    /// the revision does not move: open surfaces repaint that row in place.
    CheckedChanged(CommandId),
}
impl guiraffe_gpui::EventEmitter<RegistryEvent> for RegistryState {}
/// Mutable service state lives in an entity, never in the configuration global.
pub struct RegistryState {
    catalog: model::Registry<Handler>,
    contexts: ContextStack,
    revision: u64,
    /// Menu projections, built lazily on first render after a change.
    rows: OnceCell<Rc<Vec<MenuRow>>>,
    flat_rows: OnceCell<Rc<Vec<MenuRow>>>,
    /// Recently run Spotlight commands, most recent first (kept across palette openings).
    spotlight_recents: Vec<guiraffe_gpui::SharedString>,
}
impl RegistryState {
    pub fn catalog(&self) -> &model::Registry<Handler> {
        &self.catalog
    }
    pub fn contexts(&self) -> &ContextStack {
        &self.contexts
    }
    /// Counts changes to what is listed (commands, bindings, host contexts). Availability
    /// changes do not count: they emit [`RegistryEvent::AvailabilityChanged`] instead.
    pub fn revision(&self) -> u64 {
        self.revision
    }
    fn new(platform: Platform) -> Self {
        Self {
            catalog: model::Registry::with_platform(platform),
            contexts: ContextStack::default(),
            revision: 0,
            rows: OnceCell::new(),
            flat_rows: OnceCell::new(),
            spotlight_recents: Vec::new(),
        }
    }
    /// Command ids recently run from Spotlight, most recent first.
    pub fn spotlight_recents(&self) -> &[guiraffe_gpui::SharedString] {
        &self.spotlight_recents
    }
    fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.rows = OnceCell::new();
        self.flat_rows = OnceCell::new();
    }
    /// Menu rows for the current catalog and host contexts; computed once per revision.
    pub(crate) fn rows(&self, grouped: bool) -> Rc<Vec<MenuRow>> {
        let cell = if grouped { &self.rows } else { &self.flat_rows };
        cell.get_or_init(|| Rc::new(self.build_rows(grouped)))
            .clone()
    }
    fn build_rows(&self, with_headings: bool) -> Vec<MenuRow> {
        let platform = self.catalog.platform();
        let mut grouped = Vec::new();
        let mut flat = Vec::new();
        let mut category = None;
        for command in self.catalog.visible(&self.contexts) {
            if category != Some(command.category.as_str()) {
                category = Some(&command.category);
                grouped.push(MenuRow::Heading(if command.category.is_empty() {
                    "General".into()
                } else {
                    command.category.clone().into()
                }));
            }
            let row = MenuRow::Item {
                element_id: command.id.as_str().to_owned().into(),
                id: command.id.clone(),
                title: command.title.clone().into(),
                hint: command
                    .keybinding
                    .as_ref()
                    .map(|b| b.label(platform))
                    .unwrap_or_default()
                    .into(),
            };
            grouped.push(row.clone());
            flat.push(row);
        }
        if with_headings { grouped } else { flat }
    }
}
#[derive(Clone)]
pub struct Commands {
    state: Entity<RegistryState>,
}
struct Configuration {
    /// Native route (platform-resolved canonical binding) -> number of commands, across
    /// every live service, bound to it. A route is removed from the GPUI keymap when its
    /// count drops to zero, so unmounted views leave no stale bindings behind.
    routes: HashMap<String, usize>,
    default: Commands,
    /// The other live services, oldest first, for replaying a recorded command.
    services: Vec<WeakEntity<RegistryState>>,
}
impl Global for Configuration {}
guiraffe_gpui::actions!(guiraffe_commands, [ShowCommands]);
#[derive(Clone, PartialEq, serde::Deserialize, guiraffe_gpui::Action)]
#[action(namespace=guiraffe_commands,no_json)]
pub(crate) struct InvokeBinding {
    /// Platform-resolved canonical binding; an index key, never re-parsed per keystroke.
    pub binding: String,
}
/// The palette shortcut: ⌘⇧P on macOS, Ctrl+Shift+P elsewhere.
pub const PALETTE_SHORTCUT: &str = "secondary-shift-p";
/// The keyboard convention GPUI reports for this app (tests may emulate another OS).
pub fn platform(cx: &App) -> Platform {
    if cx.platform_info().os == guiraffe_gpui::OperatingSystem::Mac {
        Platform::Mac
    } else {
        Platform::Other
    }
}
/// Register the `GrCommand` scope and its palette action once. Returns bindings GPUI
/// rejected (none for the built-in shortcut); dynamic shortcuts use the same fallible path.
pub fn init(cx: &mut App) -> Vec<guiraffe_core::keys::InvalidBinding> {
    if cx.has_global::<Configuration>() {
        return Vec::new();
    }
    guiraffe_overlays::init(cx);
    let default = Commands::empty(cx);
    cx.set_global(Configuration {
        routes: HashMap::new(),
        default,
        services: Vec::new(),
    });
    set_command_runner(replay, cx);
    crate::document::register(cx);
    let palette = keys::binding(PALETTE_SHORTCUT, ShowCommands, Some("GrCommand"), cx);
    keys::bind_keys(vec![palette], cx)
}
pub fn registry(cx: &App) -> Result<Commands, Error> {
    cx.try_global::<Configuration>()
        .map(|config| config.default.clone())
        .ok_or(Error::NotInitialized)
}
/// Run the command a recording names, in the default registry or else the newest service that
/// has it.
fn replay(
    id: &str,
    args: &Value,
    source: Source,
    window: Option<&mut Window>,
    cx: &mut App,
) -> Result<Outcome, ActionError> {
    let id = CommandId::parse(id).map_err(|error| error.to_action_error())?;
    let config = cx.global::<Configuration>();
    let others = config.services.iter().rev().filter_map(|service| {
        let state = service.upgrade()?;
        Some(Commands { state })
    });
    let service = std::iter::once(config.default.clone())
        .chain(others)
        .find(|service| service.state.read(cx).catalog.lookup(&id).is_some())
        .ok_or(ActionError::UnknownTarget)?;
    let args = Args::from_value(args);
    // The catalogues a surface offered are gone. The recorded values came from them.
    let mut choices = Choices::default();
    if let Some(command) = service.state.read(cx).catalog.lookup(&id) {
        for param in &command.params {
            if let crate::ParamKind::Dynamic(key) = &param.kind
                && let Some(value) = args.get(&param.id).and_then(Value::as_str)
            {
                let mut offered = choices.get(key).to_vec();
                offered.push(crate::Choice::new(value, value));
                choices.set(key.clone(), offered);
            }
        }
    }
    let run = service
        .invoke(&id)
        .args(args)
        .choices(&choices)
        .source(source);
    match window {
        Some(window) => run.run_in(window, cx),
        None => run.run(cx),
    }
    .map_err(|error| error.to_action_error())
}
/// Parse a native route without installing it, so a bad binding fails before any write.
fn native_route(resolved: &Keybinding, cx: &App) -> Result<Option<KeyBinding>, Error> {
    let config = cx
        .try_global::<Configuration>()
        .ok_or(Error::NotInitialized)?;
    if config.routes.contains_key(resolved.as_str()) {
        return Ok(None);
    }
    let action = InvokeBinding {
        binding: resolved.as_str().to_owned(),
    };
    keys::binding(resolved.gpui_keystrokes(), action, Some("GrCommand"), cx)
        .map(Some)
        .map_err(|error| Error::NativeBinding(error.to_string()))
}
fn is_route(binding: &KeyBinding, resolved: &str) -> bool {
    binding
        .action()
        .as_any()
        .downcast_ref::<InvokeBinding>()
        .is_some_and(|route| route.binding == resolved)
}
/// Take one reference on a route, installing it on the first.
fn acquire(resolved: &Keybinding, native: Option<KeyBinding>, cx: &mut App) {
    let first = cx.update_global::<Configuration, _>(|config, _| {
        let count = config
            .routes
            .entry(resolved.as_str().to_owned())
            .or_insert(0);
        *count += 1;
        *count == 1
    });
    if first {
        // `native_route` built it when the route was absent; rebuild only if it raced.
        let native = native.or_else(|| {
            let action = InvokeBinding {
                binding: resolved.as_str().to_owned(),
            };
            keys::binding(resolved.gpui_keystrokes(), action, Some("GrCommand"), cx).ok()
        });
        let keymap = cx.key_bindings();
        let present = keymap
            .borrow()
            .bindings()
            .any(|b| is_route(b, resolved.as_str()));
        if !present && let Some(native) = native {
            cx.bind_keys([native]);
        }
    }
}
/// Drop one reference on a route; the last one removes it from the GPUI keymap while
/// keeping every other (application) binding and its precedence order.
fn release(resolved: &str, cx: &mut App) {
    let Some(config) = cx.try_global::<Configuration>() else {
        return;
    };
    if !config.routes.contains_key(resolved) {
        return;
    }
    let last = cx.update_global::<Configuration, _>(|config, _| {
        let Some(count) = config.routes.get_mut(resolved) else {
            return false;
        };
        *count = count.saturating_sub(1);
        if *count == 0 {
            config.routes.remove(resolved);
            true
        } else {
            false
        }
    });
    if last {
        let keymap = cx.key_bindings();
        let kept = keymap
            .borrow()
            .bindings()
            .filter(|b| !is_route(b, resolved))
            .cloned()
            .collect::<Vec<_>>();
        cx.clear_key_bindings();
        cx.bind_keys(kept);
    }
}
fn resolved(binding: &Option<Keybinding>, platform: Platform) -> Option<Keybinding> {
    binding.as_ref().map(|b| b.resolve(platform))
}
impl Commands {
    fn empty(cx: &mut App) -> Self {
        let platform = platform(cx);
        let state = cx.new(|_| RegistryState::new(platform));
        // A dropped service (an unmounted view's registry) releases all of its routes.
        cx.observe_release(&state, |state: &mut RegistryState, cx| {
            let held = state
                .catalog
                .ordered()
                .filter_map(|c| resolved(&c.keybinding, state.catalog.platform()))
                .collect::<Vec<_>>();
            for binding in held {
                release(binding.as_str(), cx);
            }
        })
        .detach();
        Self { state }
    }
    /// Prefer a distinct service per window when application contexts differ.
    pub fn new(cx: &mut App) -> Self {
        init(cx);
        let service = Self::empty(cx);
        let services = &mut cx.global_mut::<Configuration>().services;
        services.retain(|service| service.is_upgradable());
        services.push(service.state.downgrade());
        service
    }
    pub fn entity(&self) -> &Entity<RegistryState> {
        &self.state
    }
    /// The keyboard convention this service resolves `secondary` for.
    pub fn platform(&self, cx: &App) -> Platform {
        self.state.read(cx).catalog.platform()
    }
    /// Swap the route held for `old` to `new` (both platform-resolved), validating `new`
    /// first. Returns the parsed native binding to pass to `acquire`.
    fn prepare(&self, new: &Option<Keybinding>, cx: &App) -> Result<Option<KeyBinding>, Error> {
        match new {
            Some(binding) => native_route(binding, cx),
            None => Ok(None),
        }
    }
    fn swap_routes(
        old: Option<Keybinding>,
        new: Option<Keybinding>,
        native: Option<KeyBinding>,
        cx: &mut App,
    ) {
        if old == new {
            return;
        }
        if let Some(new) = &new {
            acquire(new, native, cx);
        }
        if let Some(old) = &old {
            release(old.as_str(), cx);
        }
    }
    /// Register a command whose handler is a closure returning any [`CommandResult`]. Use
    /// [`Commands::register_handler`] with [`Handler::in_window`] for one that needs the
    /// window.
    #[must_use = "a rejected command is not registered; handle or log the error"]
    pub fn register<F, R>(&self, command: Command<F>, cx: &mut App) -> Result<(), Error>
    where
        F: Fn(&Payload, &mut CommandContext<'_>) -> R + 'static,
        R: CommandResult,
    {
        self.register_handler(command.map_run(Handler::new), cx)
    }
    /// Register a command whose handler is already built, such as [`Handler::apply`]
    /// or a [`Commands::control_command`].
    #[must_use = "a rejected command is not registered; handle or log the error"]
    pub fn register_handler(&self, command: Command<Handler>, cx: &mut App) -> Result<(), Error> {
        let id = command.id.clone();
        let result = self.register_checked(command, cx);
        if let Err(error) = &result {
            report_rejected(&id, error);
        }
        result
    }
    fn register_checked(&self, command: Command<Handler>, cx: &mut App) -> Result<(), Error> {
        command.validate()?;
        if self.state.read(cx).catalog.lookup(&command.id).is_some() {
            return Err(Error::Duplicate(command.id.to_string()));
        }
        let new = resolved(&command.keybinding, self.platform(cx));
        let native = self.prepare(&new, cx)?;
        self.state.update(cx, |state, _| {
            state.catalog.register(command)?;
            state.changed();
            Ok::<(), Error>(())
        })?;
        Self::swap_routes(None, new, native, cx);
        cx.notify(self.state.entity_id());
        Ok(())
    }
    pub fn unregister(&self, id: &CommandId, cx: &mut App) -> bool {
        let Some(old) = self
            .state
            .read(cx)
            .catalog
            .lookup(id)
            .map(|c| c.keybinding.clone())
        else {
            return false;
        };
        let old = resolved(&old, self.platform(cx));
        self.state.update(cx, |state, _| {
            state.catalog.unregister(id);
            state.changed();
        });
        Self::swap_routes(old, None, None, cx);
        cx.notify(self.state.entity_id());
        true
    }
    pub fn lookup(&self, id: &CommandId, cx: &App) -> Option<Command<Handler>> {
        self.state.read(cx).catalog.lookup(id).cloned()
    }
    /// Clone a stored command, edit metadata, then replace. Handler clones preserve
    /// identity, so replacing an unchanged descriptor performs no entity write.
    pub fn replace(&self, command: Command<Handler>, cx: &mut App) -> Result<bool, Error> {
        command.validate()?;
        let old = self
            .state
            .read(cx)
            .catalog
            .lookup(&command.id)
            .ok_or_else(|| Error::NotFound(command.id.to_string()))?;
        if old == &command {
            return Ok(false);
        }
        let platform = self.platform(cx);
        let old = resolved(&old.keybinding, platform);
        let new = resolved(&command.keybinding, platform);
        let native = self.prepare(&new, cx)?;
        self.state.update(cx, |state, _| {
            state.catalog.replace(command)?;
            state.changed();
            Ok::<(), Error>(())
        })?;
        Self::swap_routes(old, new, native, cx);
        cx.notify(self.state.entity_id());
        Ok(true)
    }
    /// Enable or disable a command. Open palettes and menus repaint that row in place.
    pub fn set_enabled(&self, id: &CommandId, enabled: bool, cx: &mut App) -> Result<bool, Error> {
        self.set_availability(id, cx, |catalog| catalog.set_enabled(id, enabled))
    }
    /// Set (or clear) why a command is disabled; every surface shows it while the command is
    /// disabled. Cheap enough to call several times a second: open palettes and menus
    /// repaint that row in place, without rebuilding their lists.
    pub fn set_disabled_reason(
        &self,
        id: &CommandId,
        reason: Option<String>,
        cx: &mut App,
    ) -> Result<bool, Error> {
        self.set_availability(id, cx, |catalog| catalog.set_disabled_reason(id, reason))
    }
    /// Set a toggle command's state (`None` makes it a plain command again). Cheap enough to
    /// call whenever the app's mode changes: open palettes, ribbons and menus repaint that
    /// row in place. Returns whether it changed.
    pub fn set_checked(
        &self,
        id: &CommandId,
        state: Option<guiraffe_core::CheckState>,
        cx: &mut App,
    ) -> Result<bool, Error> {
        self.state.update(cx, |registry, cx| {
            let changed = registry.catalog.set_checked(id, state)?;
            if changed {
                cx.emit(RegistryEvent::CheckedChanged(id.clone()));
                cx.notify();
            }
            Ok(changed)
        })
    }
    fn set_availability(
        &self,
        id: &CommandId,
        cx: &mut App,
        apply: impl FnOnce(&mut model::Registry<Handler>) -> Result<bool, Error>,
    ) -> Result<bool, Error> {
        self.state.update(cx, |state, cx| {
            let changed = apply(&mut state.catalog)?;
            if changed {
                cx.emit(RegistryEvent::AvailabilityChanged(id.clone()));
                cx.notify();
            }
            Ok(changed)
        })
    }
    pub fn set_keybinding(
        &self,
        id: &CommandId,
        binding: Option<Keybinding>,
        cx: &mut App,
    ) -> Result<bool, Error> {
        let old = self
            .state
            .read(cx)
            .catalog
            .lookup(id)
            .ok_or_else(|| Error::NotFound(id.to_string()))?;
        if old.keybinding == binding {
            return Ok(false);
        }
        let platform = self.platform(cx);
        let old = resolved(&old.keybinding, platform);
        let new = resolved(&binding, platform);
        let native = self.prepare(&new, cx)?;
        self.state.update(cx, |state, _| {
            state.catalog.set_keybinding(id, binding)?;
            state.changed();
            Ok::<(), Error>(())
        })?;
        Self::swap_routes(old, new, native, cx);
        cx.notify(self.state.entity_id());
        Ok(true)
    }
    pub fn set_contexts(&self, contexts: ContextStack, cx: &mut App) -> bool {
        if self.state.read(cx).contexts == contexts {
            return false;
        }
        self.state.update(cx, |state, _| {
            state.contexts = contexts;
            state.changed();
        });
        cx.notify(self.state.entity_id());
        true
    }
    /// Exact and chord-prefix conflicts among the commands active in `contexts`.
    pub fn conflict_report(&self, contexts: &ContextStack, cx: &App) -> ConflictReport {
        let bindings = self.state.read(cx).catalog.bindings(contexts);
        ConflictReport {
            exact: bindings.conflicts,
            prefixes: bindings.prefixes,
        }
    }
    pub fn binding_conflicts(&self, contexts: &ContextStack, cx: &App) -> Vec<model::Conflict> {
        self.state.read(cx).catalog.bindings(contexts).conflicts
    }
    /// Run a command that takes no arguments. See [`Commands::invoke`] for arguments, a
    /// chosen window or other contexts.
    pub fn execute(&self, id: &CommandId, source: Source, cx: &mut App) -> Result<Outcome, Error> {
        self.invoke(id).source(source).run(cx)
    }
    /// [`Commands::execute`] from code that holds the window.
    pub fn execute_in(
        &self,
        id: &CommandId,
        source: Source,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Outcome, Error> {
        self.invoke(id).source(source).run_in(window, cx)
    }
    /// Prepare a run of `id`. It passes the action bus's interceptors, which may refuse it
    /// ([`Error::Refused`]), and runs as one unit: if its handler panics, the stores it wrote
    /// go back to their state and history before it ([`Error::HandlerPanicked`]).
    ///
    /// `commands.invoke(&id).arg("bars", 4i64).source(Source::Script).run(cx)?`.
    pub fn invoke<'a>(&'a self, id: &'a CommandId) -> Invocation<'a> {
        Invocation {
            commands: self,
            id,
            args: Args::new(),
            choices: None,
            contexts: None,
            source: Source::Host,
            window: None,
        }
    }
    pub(crate) fn dispatch_binding(
        &self,
        binding: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        // Fast path: a route this service has no command for costs one hash lookup.
        if self
            .state
            .read(cx)
            .catalog
            .bound_to_native(binding)
            .next()
            .is_none()
        {
            return false;
        }
        let contexts = self.window_contexts(window, cx);
        let id = self
            .state
            .read(cx)
            .catalog
            .resolve_native(binding, &contexts)
            .map(|command| command.id.clone());
        id.is_some_and(|id| {
            self.invoke(&id)
                .contexts(&contexts)
                .source(Source::Shortcut)
                .run_in(window, cx)
                .map_or_else(|error| ran_or_refused(&error), |_| true)
        })
    }
    /// Reuse the focused window's actual GPUI contexts, plus explicit host contexts.
    pub fn window_contexts(&self, window: &Window, cx: &App) -> ContextStack {
        let mut result = self.state.read(cx).contexts.clone();
        result.extend(&native_contexts(window));
        result
    }
    /// Projection for the existing overlays API; its id/label/keywords/disabled Command
    /// type is unchanged. A palette opened by `open_spotlight` re-projects on every
    /// registry change.
    pub fn spotlight_commands(
        &self,
        contexts: &ContextStack,
        cx: &App,
    ) -> Vec<guiraffe_overlays::search::Command> {
        self.state
            .read(cx)
            .catalog
            .visible(contexts)
            .map(|command| guiraffe_overlays::search::Command {
                id: command.id.to_string(),
                label: command.title.clone(),
                keywords: format!("{} {}", command.category, command.keywords),
                disabled: !command.enabled,
            })
            .collect()
    }
    /// Spotlight actions for the commands visible in `contexts`: the title, the category
    /// as the group, keywords, and the platform's shortcut label as keycap chips.
    pub fn spotlight_actions(
        &self,
        contexts: &ContextStack,
        cx: &App,
    ) -> Vec<guiraffe_overlays::SpotlightAction> {
        let state = self.state.read(cx);
        let platform = state.catalog.platform();
        state
            .catalog
            .visible(contexts)
            .map(|command| {
                let mut action = CommandAvailability::of(command, contexts).spotlight(
                    guiraffe_overlays::SpotlightAction::new(
                        command.id.to_string(),
                        command.title.clone(),
                    )
                    .keywords(command.keywords.clone()),
                );
                if !command.category.is_empty() {
                    action = action.group(command.category.clone());
                }
                if let Some(binding) = &command.keybinding {
                    action = action.shortcut(&binding.label(platform));
                }
                action.checked = command.checked;
                action
            })
            .collect()
    }
    /// Open the command palette over the focused window. Commands run through
    /// [`Commands::execute`] with the contexts focused when it opened, so a command that
    /// became disabled or inactive meanwhile does not run. The palette follows registry
    /// changes while open and remembers recently run commands.
    pub fn open_spotlight(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Entity<guiraffe_overlays::SpotlightState>, guiraffe_overlays::OverlayError> {
        let origin = native_contexts(window);
        let mut contexts = self.state.read(cx).contexts.clone();
        contexts.extend(&origin);
        // Control actions are enumerated only now, when the palette opens (no idle cost).
        let mut controls = crate::control::spotlight_actions(window, cx);
        // A control action already registered as a command (for its shortcut) is listed once.
        controls.retain(|action| {
            CommandId::parse(&action.id)
                .ok()
                .is_none_or(|id| self.state.read(cx).catalog.lookup(&id).is_none())
        });
        let controls = Rc::new(controls);
        let mut actions = self.spotlight_actions(&contexts, cx);
        actions.extend(controls.iter().cloned());
        let recents = self.state.read(cx).spotlight_recents.clone();
        let live_controls = controls.clone();
        let weak = self.state.downgrade();
        let recorded = self.state.downgrade();
        let observed = self.state.clone();
        let live_origin = origin.clone();
        let listed = std::cell::Cell::new(self.state.read(cx).revision);
        let patch_origin = origin.clone();
        let palette = cx.new(|cx| {
            // A reason, enabled flag or toggle state changing repaints that one row in place.
            cx.subscribe(
                &observed,
                move |palette: &mut guiraffe_overlays::SpotlightState, state, event, cx| {
                    let state = state.read(cx);
                    let id = match event {
                        RegistryEvent::CheckedChanged(id) => {
                            let checked = state.catalog.lookup(id).and_then(|c| c.checked);
                            palette.set_checked(id.as_str(), checked, cx);
                            return;
                        }
                        RegistryEvent::AvailabilityChanged(id) => id,
                    };
                    let Some(command) = state.catalog.lookup(id) else {
                        return;
                    };
                    let mut contexts = state.contexts.clone();
                    contexts.extend(&patch_origin);
                    let shown = CommandAvailability::of(command, &contexts);
                    palette.set_availability(
                        id.as_str(),
                        !shown.enabled(),
                        shown.reason().cloned(),
                        cx,
                    );
                },
            )
            .detach();
            // Keep an open palette in sync with the registry (add/remove/rebind/contexts);
            // availability-only notifications leave the revision alone and are skipped.
            cx.observe(
                &observed,
                move |palette: &mut guiraffe_overlays::SpotlightState, state, cx| {
                    let revision = state.read(cx).revision;
                    if listed.replace(revision) == revision {
                        return;
                    }
                    let service = Commands { state };
                    let mut contexts = service.state.read(cx).contexts.clone();
                    contexts.extend(&live_origin);
                    let mut actions = service.spotlight_actions(&contexts, cx);
                    actions.extend(live_controls.iter().cloned());
                    palette.set_actions(actions, cx);
                },
            )
            .detach();
            // Remember recents on the registry (without notifying its observers).
            cx.subscribe_self(move |palette, event, cx| {
                if let guiraffe_overlays::SpotlightEvent::Activated(_) = event {
                    let recents = palette.recent_ids().to_vec();
                    if let Some(state) = recorded.upgrade() {
                        state.update(cx, |state, _| state.spotlight_recents = recents);
                    }
                }
            })
            .detach();
            guiraffe_overlays::SpotlightState::new(window, cx)
                .actions(actions)
                .recents(recents)
                .on_activate(move |value, window, cx| {
                    let Some(state) = weak.upgrade() else { return };
                    let Ok(id) = CommandId::parse(value) else {
                        // A control path that is not a valid slug still runs on the bus.
                        if let Some(apply) = crate::control::ControlAction::parse(value) {
                            let _ = apply.dispatch_in(Source::Spotlight, window, cx);
                        }
                        return;
                    };
                    let service = Commands { state };
                    let mut contexts = service.state.read(cx).contexts.clone();
                    contexts.extend(&origin);
                    let _ = service
                        .invoke(&id)
                        .contexts(&contexts)
                        .source(Source::Spotlight)
                        .run_in(window, cx);
                })
        });
        guiraffe_overlays::SpotlightState::open(&palette, window, cx)?;
        Ok(palette)
    }
}
pub(crate) fn native_contexts(window: &Window) -> ContextStack {
    let mut result = ContextStack::default();
    for context in window.context_stack() {
        let mut frame = crate::WhenContext::default();
        for entry in context.primary().into_iter().chain(context.secondary()) {
            let _ = frame.insert(&entry.key, entry.value.as_ref().map(|value| value.as_ref()));
        }
        result.push(frame);
    }
    result
}
/// Convenience for the application-wide default service. Window-local instances
/// expose the same methods directly.
/// Debug builds print every rejected registration, so a dropped `Result` stays visible.
fn report_rejected(id: &CommandId, error: &Error) {
    if cfg!(debug_assertions) {
        eprintln!("guiraffe-commands: command `{id}` was NOT registered: {error}");
    }
}

#[must_use = "a rejected command is not registered; handle or log the error"]
pub fn register<F, R>(command: Command<F>, cx: &mut App) -> Result<(), Error>
where
    F: Fn(&Payload, &mut CommandContext<'_>) -> R + 'static,
    R: CommandResult,
{
    registry(cx)?.register(command, cx)
}
pub fn unregister(id: &CommandId, cx: &mut App) -> Result<bool, Error> {
    Ok(registry(cx)?.unregister(id, cx))
}
/// Run a command of the application-wide service with [`Source::Host`].
pub fn execute(id: &CommandId, cx: &mut App) -> Result<Outcome, Error> {
    registry(cx)?.execute(id, Source::Host, cx)
}

/// One run of a command, being prepared. Made by [`Commands::invoke`].
///
/// Without a chosen window, [`Invocation::run`] uses the active window, or the only one
/// open; with none, the command runs without a window. The contexts are the service's, plus
/// what is focused in that window, unless [`Invocation::contexts`] gives others.
#[must_use = "nothing runs until `run` or `run_in`"]
pub struct Invocation<'a> {
    commands: &'a Commands,
    id: &'a CommandId,
    args: Args,
    choices: Option<&'a Choices>,
    contexts: Option<&'a ContextStack>,
    source: Source,
    window: Option<AnyWindowHandle>,
}
impl<'a> Invocation<'a> {
    pub fn arg(
        mut self,
        id: impl Into<guiraffe_gpui::SharedString>,
        value: impl Into<Value>,
    ) -> Self {
        self.args.set(id, value);
        self
    }
    /// Replace all arguments.
    pub fn args(mut self, args: Args) -> Self {
        self.args = args;
        self
    }
    /// The catalogues of [`crate::ParamKind::Dynamic`] parameters.
    pub fn choices(mut self, choices: &'a Choices) -> Self {
        self.choices = Some(choices);
        self
    }
    /// Check the command's `when` against exactly these contexts.
    pub fn contexts(mut self, contexts: &'a ContextStack) -> Self {
        self.contexts = Some(contexts);
        self
    }
    /// Who asked; [`Source::Host`] by default.
    pub fn source(mut self, source: Source) -> Self {
        self.source = source;
        self
    }
    /// The window to run in.
    pub fn window(mut self, window: impl Into<AnyWindowHandle>) -> Self {
        self.window = Some(window.into());
        self
    }
    /// Run the command, entering its window if it has one.
    pub fn run(self, cx: &mut App) -> Result<Outcome, Error> {
        let window = self.window.or_else(|| cx.active_window()).or_else(|| {
            let windows = cx.windows();
            match windows.as_slice() {
                [only] => Some(*only),
                _ => None,
            }
        });
        match window {
            None => self.start(None, None, cx),
            Some(handle) => guiraffe_core::protocol::enter_window(handle, cx, |window, cx| {
                self.start(window, Some(handle), cx)
            })
            .unwrap_or(Err(Error::NeedsWindow)),
        }
    }
    /// Run the command from code that holds the window.
    pub fn run_in(self, window: &mut Window, cx: &mut App) -> Result<Outcome, Error> {
        let handle = window.window_handle();
        self.start(Some(window), Some(handle), cx)
    }
    /// Arguments are validated against the command's parameters immediately before the
    /// handler runs, so no entry point can run it without complete, valid ones.
    fn start(
        self,
        window: Option<&mut Window>,
        handle: Option<AnyWindowHandle>,
        cx: &mut App,
    ) -> Result<Outcome, Error> {
        // Release the registry borrow before calling user code. A handler may
        // register/unregister commands or invoke another command reentrantly.
        let id = self.id;
        let state = self.commands.state.read(cx);
        let Some(command) = state.catalog.lookup(id) else {
            // Every registered control action is a command without being registered:
            // `control.<path>.<action>` resolves on the bus only when invoked.
            return match crate::control::ControlAction::parse(id.as_str()) {
                Some(apply) => apply.run(None, self.source, window, cx),
                None => Err(Error::NotFound(id.to_string())),
            };
        };
        if !command.enabled {
            return Err(Error::Disabled(id.to_string()));
        }
        let matches = match self.contexts {
            Some(contexts) => command.when.matches(contexts),
            None => {
                let mut contexts = state.contexts.clone();
                if let Some(window) = window.as_deref() {
                    contexts.extend(&native_contexts(window));
                }
                command.when.matches(&contexts)
            }
        };
        if !matches {
            return Err(Error::Inactive(id.to_string()));
        }
        let none = Choices::default();
        crate::params::validate(command, &self.args, self.choices.unwrap_or(&none))
            .map_err(|reason| Error::InvalidArguments(format!("{id}: {reason}")))?;
        let handler = command.run.clone();
        let payload = Payload {
            id: id.clone(),
            source: self.source,
            args: self.args,
        };
        handler.invoke(&payload, window, handle, cx)
    }
}
