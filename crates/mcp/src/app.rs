//! The tools over an app: whatever it put on the action bus, and its commands.
use crate::{Host, Tool, ToolAnswer};
use guiraffe_core::protocol::{Action, ActionBus, ControlId, ControlInfo, Source, Target};
use guiraffe_gpui::App;
use serde_json::{Value, json};

/// The tools an MCP client or a script gets over this app.
///
/// `list_targets`, `query`, `apply` and `apply_batch` reach every control and store on the
/// action bus; `list_commands` and `run_command` the app's commands. What a client may do is
/// what the app registered. An [`Interceptor`](guiraffe_core::protocol::Interceptor) can
/// refuse actions by their [`Source`], and [`AppTools::read_only`] offers none.
#[derive(Clone)]
pub struct AppTools {
    name: String,
    source: Source,
    read_only: bool,
    #[cfg(feature = "commands")]
    commands: Option<guiraffe_commands::Commands>,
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
            #[cfg(feature = "commands")]
            commands: None,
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

    /// Offer the commands of this service instead of the app's default registry.
    #[cfg(feature = "commands")]
    pub fn commands(mut self, commands: &guiraffe_commands::Commands) -> Self {
        self.commands = Some(commands.clone());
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
        #[cfg(feature = "commands")]
        tools.push(Tool::new(
            "list_commands",
            "The app's commands: id, title, category, whether each is enabled, and the JSON \
             Schema of its arguments.",
            json!({ "type": "object", "properties": {} }),
        ));
        if self.tools.read_only {
            return tools;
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
        #[cfg(feature = "commands")]
        tools.push(Tool::new(
            "run_command",
            "Run a command by id, and answer its result.",
            json!({
                "type": "object",
                "properties": { "id": { "type": "string" }, "arguments": { "type": "object" } },
                "required": ["id"],
            }),
        ));
        tools
    }

    fn call(&mut self, name: &str, arguments: &Value) -> Option<ToolAnswer> {
        let result = match name {
            "list_targets" => Ok(self.list_targets(arguments)),
            "query" => self.query(arguments),
            #[cfg(feature = "commands")]
            "list_commands" => self.list_commands(),
            _ if self.tools.read_only => return None,
            "apply" => self.apply(arguments),
            "apply_batch" => self.apply_batch(arguments),
            #[cfg(feature = "commands")]
            "run_command" => self.run_command(arguments),
            _ => return None,
        };
        Some(match result {
            Ok(value) => ToolAnswer::json(&value),
            Err(reason) => ToolAnswer::error(reason),
        })
    }
}

impl AppHost<'_> {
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

#[cfg(feature = "commands")]
impl AppHost<'_> {
    fn service(&self) -> Result<guiraffe_commands::Commands, String> {
        match &self.tools.commands {
            Some(commands) => Ok(commands.clone()),
            None => guiraffe_commands::registry(self.cx).map_err(|error| error.to_string()),
        }
    }

    fn list_commands(&self) -> Result<Value, String> {
        let commands = self.service()?;
        let catalog = commands.entity().read(self.cx).catalog();
        let none = guiraffe_commands::Choices::default();
        let listed = catalog.ordered().map(|command| {
            let params = command.params.iter();
            let properties: serde_json::Map<_, _> = params
                .map(|param| (param.id.clone(), param.json_schema(&none)))
                .collect();
            let required: Vec<_> = command.params.iter().map(|param| &param.id).collect();
            let mut entry = json!({
                "id": command.id.as_str(),
                "title": command.title,
                "category": command.category,
                "enabled": command.enabled,
                "arguments": {
                    "type": "object",
                    "properties": properties,
                    "required": required,
                },
            });
            if let Some(reason) = &command.disabled_reason {
                entry["disabled_reason"] = reason.as_str().into();
            }
            entry
        });
        Ok(listed.collect())
    }

    fn run_command(&mut self, arguments: &Value) -> Result<Value, String> {
        let text = |error: guiraffe_commands::Error| error.to_string();
        let commands = self.service()?;
        let id = arguments["id"].as_str().ok_or("`id` must be a string")?;
        let id = guiraffe_commands::CommandId::parse(id).map_err(text)?;
        let args = match arguments.get("arguments") {
            None | Some(Value::Null) => guiraffe_commands::Args::new(),
            Some(args) => guiraffe_commands::Args::from_json(args).map_err(text)?,
        };
        let run = commands.invoke(&id).args(args).source(self.tools.source);
        let outcome = run.run(self.cx).map_err(text)?;
        Ok(json!({ "result": outcome.0.to_json() }))
    }
}
