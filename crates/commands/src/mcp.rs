//! The command tools of an MCP client or a script.
use crate::{Args, Choices, CommandId, Commands, Source};
use guiraffe_gpui::App;
use guiraffe_mcp::{Tool, Toolset};
use serde_json::{Value, json};

/// `list_commands` and `run_command`, for `guiraffe_mcp::AppTools::with`.
///
/// The default offers the commands of the app's default registry ([`crate::registry`]).
#[derive(Clone, Default)]
pub struct CommandTools(Option<Commands>);

impl CommandTools {
    /// Offer the commands of this service.
    pub fn new(commands: &Commands) -> Self {
        Self(Some(commands.clone()))
    }

    fn service(&self, cx: &App) -> Result<Commands, String> {
        match &self.0 {
            Some(commands) => Ok(commands.clone()),
            None => crate::registry(cx).map_err(|error| error.to_string()),
        }
    }

    fn list(&self, cx: &App) -> Result<Value, String> {
        let commands = self.service(cx)?;
        let catalog = commands.entity().read(cx).catalog();
        let none = Choices::default();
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

    fn run(&self, arguments: &Value, source: Source, cx: &mut App) -> Result<Value, String> {
        let text = |error: crate::Error| error.to_string();
        let commands = self.service(cx)?;
        let id = arguments["id"].as_str().ok_or("`id` must be a string")?;
        let id = CommandId::parse(id).map_err(text)?;
        let args = match arguments.get("arguments") {
            None | Some(Value::Null) => Args::new(),
            Some(args) => Args::from_json(args).map_err(text)?,
        };
        let run = commands.invoke(&id).args(args).source(source);
        let outcome = run.run(cx).map_err(text)?;
        Ok(json!({ "result": outcome.0.to_json() }))
    }
}

impl Toolset for CommandTools {
    fn tools(&self, read_only: bool, _: &App) -> Vec<Tool> {
        let mut tools = vec![Tool::new(
            "list_commands",
            "The app's commands: id, title, category, whether each is enabled, and the JSON \
             Schema of its arguments.",
            json!({ "type": "object", "properties": {} }),
        )];
        if !read_only {
            tools.push(Tool::new(
                "run_command",
                "Run a command by id, and answer its result.",
                json!({
                    "type": "object",
                    "properties": {
                        "id": { "type": "string" },
                        "arguments": { "type": "object" },
                    },
                    "required": ["id"],
                }),
            ));
        }
        tools
    }

    fn call(
        &self,
        name: &str,
        arguments: &Value,
        source: Source,
        cx: &mut App,
    ) -> Option<Result<Value, String>> {
        match name {
            "list_commands" => Some(self.list(cx)),
            "run_command" => Some(self.run(arguments, source, cx)),
            _ => None,
        }
    }
}
