//! The tools over an app: whatever it put on the action bus, and the sets it adds.
use crate::{Host, Tool, ToolAnswer};
use guiraffe_core::protocol::{
    Action, ActionBus, ControlId, ControlInfo, Source, Target, transaction::transact,
};
use guiraffe_gpui::{App, PanicPolicy, catch_panic};
use serde_json::{Value, json};
use std::rc::Rc;

/// More tools for [`AppTools`]: `CommandTools` of `guiraffe-commands`, or your own.
pub trait Toolset {
    /// The tools to offer. With `read_only`, only those that change nothing.
    fn tools(&self, read_only: bool, cx: &App) -> Vec<Tool>;
    /// Run a tool of this set with `source` as who asked. `None` when the set has no tool of
    /// that name. Only tools that [`Toolset::tools`] lists for this client are called.
    fn call(
        &self,
        name: &str,
        arguments: &Value,
        source: Source,
        cx: &mut App,
    ) -> Option<Result<Value, String>>;
}

/// The tools an MCP client or a script gets over this app.
///
/// `list_targets`, `query`, `apply` and `apply_batch` reach every control and store on the
/// action bus. [`AppTools::with`] adds more, such as the app's commands. What a client may do
/// is what the app registered. An [`Interceptor`](guiraffe_core::protocol::Interceptor) can
/// refuse actions by their [`Source`], and [`AppTools::read_only`] offers none.
#[derive(Clone)]
pub struct AppTools {
    name: String,
    source: Source,
    read_only: bool,
    sets: Vec<Rc<dyn Toolset>>,
}

impl Default for AppTools {
    fn default() -> Self {
        Self::new()
    }
}

impl AppTools {
    pub fn new() -> Self {
        Self {
            name: "guiraffe".into(),
            source: Source::Mcp,
            read_only: false,
            sets: Vec::new(),
        }
    }

    /// The name clients show for the app.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// Offer only the tools that look.
    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    /// What actions and commands are tagged with: [`Source::Mcp`] by default,
    /// [`Source::Script`] for a script runner.
    pub fn source(mut self, source: Source) -> Self {
        self.source = source;
        self
    }

    /// Offer the tools of `set` too. A name the bus tools or an earlier set has wins.
    pub fn with(mut self, set: impl Toolset + 'static) -> Self {
        self.sets.push(Rc::new(set));
        self
    }

    /// These tools on `cx`, for [`crate::respond`].
    pub fn host<'a>(&'a self, cx: &'a mut App) -> AppHost<'a> {
        AppHost { tools: self, cx }
    }
}

/// [`AppTools`] with the app they work on.
pub struct AppHost<'a> {
    tools: &'a AppTools,
    cx: &'a mut App,
}

impl Host for AppHost<'_> {
    fn name(&self) -> String {
        self.tools.name.clone()
    }

    fn tools(&self) -> Vec<Tool> {
        let path = json!({"type": "string", "description": "The target's path."});
        let window = json!({
            "type": "integer",
            "description": "The window, when several hold the path.",
        });
        let action = json!({
            "type": "object",
            "properties": { "name": { "type": "string" }, "payload": {} },
            "required": ["name"],
        });
        let mut tools = vec![
            Tool::new(
                "list_targets",
                "The controls and stores of the app: path, kind, window, and the actions each \
                 takes with their payload fields.",
                json!({
                    "type": "object",
                    "properties": { "prefix": {
                        "type": "string",
                        "description": "Only paths that start with this.",
                    } },
                }),
            ),
            Tool::new(
                "query",
                "The current state of a control or store, by path.",
                json!({
                    "type": "object",
                    "properties": { "path": path, "window": window },
                    "required": ["path"],
                }),
            ),
        ];
        if self.tools.read_only {
            return self.with_sets(tools);
        }
        tools.push(Tool::new(
            "apply",
            "Apply one action to a control or store, and answer its outcome.",
            json!({
                "type": "object",
                "properties": { "path": path, "window": window, "action": action },
                "required": ["path", "action"],
            }),
        ));
        tools.push(Tool::new(
            "apply_batch",
            "Apply actions to one control or store in order, as one undo step. Stops at the \
             first that is refused.",
            json!({
                "type": "object",
                "properties": {
                    "path": path,
                    "window": window,
                    "actions": { "type": "array", "items": action },
                },
                "required": ["path", "actions"],
            }),
        ));
        self.with_sets(tools)
    }

    /// Each call is one unit, so a tool that panics leaves every store as it was and answers an
    /// error; the server goes on.
    fn call(&mut self, name: &str, arguments: &Value) -> Option<ToolAnswer> {
        let tools = self.tools;
        transact(self.cx, |cx| {
            AppHost { tools, cx }.run_tool(name, arguments)
        })
        .unwrap_or_else(|payload| {
            self.cx.report_panic("mcp tool", payload);
            Some(ToolAnswer::error(format!(
                "the tool {name:?} panicked; its changes were taken back"
            )))
        })
    }
}

impl AppHost<'_> {
    fn run_tool(&mut self, name: &str, arguments: &Value) -> Option<ToolAnswer> {
        let result = match name {
            "list_targets" => Ok(self.list_targets(arguments)),
            "query" => self.query(arguments),
            "apply" if !self.tools.read_only => self.apply(arguments),
            "apply_batch" if !self.tools.read_only => self.apply_batch(arguments),
            // A bus tool this client was not offered must not fall through to a set.
            "apply" | "apply_batch" => return None,
            _ => self.call_set(name, arguments)?,
        };
        Some(match result {
            Ok(value) => ToolAnswer::json(&value),
            Err(reason) => ToolAnswer::error(reason),
        })
    }
}

impl AppHost<'_> {
    fn with_sets(&self, mut tools: Vec<Tool>) -> Vec<Tool> {
        for set in &self.tools.sets {
            for tool in self.set_tools(&**set) {
                if !tools.iter().any(|known| known.name == tool.name) {
                    tools.push(tool);
                }
            }
        }
        tools
    }

    /// The tools of `set`, or none if listing them panics.
    fn set_tools(&self, set: &dyn Toolset) -> Vec<Tool> {
        catch_panic(|| set.tools(self.tools.read_only, self.cx)).unwrap_or_else(|payload| {
            if self.cx.panic_policy() == PanicPolicy::Propagate {
                payload.resume();
            }
            Vec::new()
        })
    }

    /// The first set that offers `name` to this client answers.
    fn call_set(&mut self, name: &str, arguments: &Value) -> Option<Result<Value, String>> {
        let AppTools { sets, source, .. } = self.tools;
        let offers = |set: &&Rc<dyn Toolset>| {
            let tools = self.set_tools(&***set);
            tools.iter().any(|tool| tool.name == name)
        };
        let set = sets.iter().find(offers)?;
        set.call(name, arguments, *source, self.cx)
    }

    fn list_targets(&self, arguments: &Value) -> Value {
        let prefix = arguments["prefix"].as_str().unwrap_or_default();
        let mut found: Vec<(&str, ControlInfo)> = ActionBus::controls(self.cx)
            .filter_map(|info| Some((info.id.path(self.cx)?, info)))
            .filter(|(path, _)| path.starts_with(prefix))
            .collect();
        let window = |info: &ControlInfo| info.window.map(|w| w.window_id().as_u64());
        found.sort_by_key(|(path, info)| (*path, window(info)));
        let targets = found.into_iter().map(|(path, info)| {
            let target = match info.window {
                Some(window) => info.id.at(window),
                None => info.id.into(),
            };
            let shared = info.capabilities.action_names();
            let own = ActionBus::actions(target, self.cx).unwrap_or_default();
            let actions: Vec<_> = shared
                .map(|name| json!({ "name": name }))
                .chain(own.iter().map(|spec| {
                    let args: Vec<_> = spec.args.iter().map(AsRef::<str>::as_ref).collect();
                    json!({ "name": spec.name.as_ref(), "payload": args })
                }))
                .collect();
            let mut entry = json!({ "path": path, "kind": info.kind, "actions": actions });
            if let Some(window) = window(&info) {
                entry["window"] = window.into();
            }
            entry
        });
        targets.collect()
    }

    fn target(&self, arguments: &Value) -> Result<Target, String> {
        let path = arguments["path"]
            .as_str()
            .ok_or("`path` must be a string")?;
        let id = ControlId::lookup(path, self.cx)
            .ok_or_else(|| format!("there is no target at {path:?}"))?;
        let Some(window) = arguments.get("window").filter(|w| !w.is_null()) else {
            return Ok(id.into());
        };
        let windows = self.cx.windows();
        let open = |number| windows.iter().find(|w| w.window_id().as_u64() == number);
        window
            .as_u64()
            .and_then(open)
            .map(|window| id.at(*window))
            .ok_or_else(|| format!("there is no window {window}"))
    }

    fn query(&self, arguments: &Value) -> Result<Value, String> {
        ActionBus::query(self.target(arguments)?, self.cx)
            .map(|snapshot| snapshot.to_json())
            .map_err(|error| error.to_string())
    }

    fn apply(&mut self, arguments: &Value) -> Result<Value, String> {
        let target = self.target(arguments)?;
        let action = action(&arguments["action"])?;
        ActionBus::dispatch(target, &action, self.tools.source, self.cx)
            .map(|outcome| json!({ "outcome": outcome.0.to_json() }))
            .map_err(|error| error.to_string())
    }

    fn apply_batch(&mut self, arguments: &Value) -> Result<Value, String> {
        let target = self.target(arguments)?;
        let actions = arguments["actions"]
            .as_array()
            .ok_or("`actions` must be a list")?
            .iter()
            .map(action)
            .collect::<Result<Vec<_>, _>>()?;
        let batch = ActionBus::dispatch_batch(target, &actions, self.tools.source, self.cx);
        match batch.error {
            // The applied actions stay applied, so the client must learn how many.
            Some(failed) => Err(format!(
                "action {} was refused: {} (the {} before it were applied)",
                failed.index, failed.error, failed.index
            )),
            None => {
                let outcomes = batch.outcomes.iter().map(|outcome| outcome.0.to_json());
                Ok(json!({ "outcomes": outcomes.collect::<Vec<_>>() }))
            }
        }
    }
}

/// An action as a client writes it; the payload may be left out.
fn action(json: &Value) -> Result<Action, String> {
    let name = json["name"]
        .as_str()
        .ok_or("an action needs a `name`, and a `payload` if it takes one")?;
    let payload = json.get("payload").cloned().unwrap_or_default();
    Action::from_json(&json!({ "name": name, "payload": payload }))
        .map_err(|error| error.to_string())
}
