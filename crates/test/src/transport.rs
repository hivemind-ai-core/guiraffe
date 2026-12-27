//! The inspect and drive API over a local socket and as MCP tools, on the transports of
//! `guiraffe-mcp`.
//!
//! The socket speaks one JSON document per line: a [`Call`] in, an [`Answer`] out. The MCP
//! server speaks JSON-RPC 2.0 and serves the same calls as tools.

use std::path::Path;

use guiraffe_core::GuiraffeTheme;
use guiraffe_mcp::{Host, Socket, Tool, ToolAnswer};
use serde::{Deserialize, Serialize};

use crate::checks::CheckReport;
use crate::drive::{Action, DriveResult, Driver};
use crate::inspect::{
    A11yReport, InspectTarget, LayoutReport, NodeId, NodeIndex, RecordedEvent, StyleReport,
};
use crate::replay::{ReplayResult, Script};

/// A call of the API.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum Call {
    /// The nodes of the last frame.
    Nodes,
    /// The layout of a node, or of every node.
    Layout {
        #[serde(default)]
        id: Option<NodeId>,
    },
    /// The accessibility facts and the Tab order.
    A11y,
    /// The resolved tokens of the app.
    Style,
    /// The events the app emitted.
    Events,
    /// A screenshot of the window, or of a node, as a PNG.
    Screenshot {
        #[serde(default)]
        id: Option<NodeId>,
    },
    /// An action on the app.
    Drive { action: Action },
    /// The checks of the screen.
    Check,
    /// A recorded script, run again.
    Replay { script: Script },
    /// The snapshot of a registered control, by path.
    Query { control: String },
}

/// The answer of a call.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    /// Whether the call was answered.
    pub ok: bool,
    /// Why it was not, when it was not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The nodes of the last frame.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nodes: Option<NodeIndex>,
    /// The layout of the nodes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<LayoutReport>,
    /// The accessibility facts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub a11y: Option<A11yReport>,
    /// The resolved tokens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<StyleReport>,
    /// The events.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub events: Option<Vec<RecordedEvent>>,
    /// A screenshot, as the hexadecimal bytes of a PNG.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screenshot: Option<String>,
    /// What an action changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drive: Option<DriveResult>,
    /// The findings of the checks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checks: Option<CheckReport>,
    /// What a run of a script did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replay: Option<ReplayResult>,
    /// The snapshot of a control.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<serde_json::Value>,
}

/// The server: answers the calls of the API.
pub struct Server<'a, T> {
    driver: Driver<'a, T>,
    theme: GuiraffeTheme,
}

impl<'a, T: InspectTarget> Server<'a, T> {
    /// A server over a running app.
    pub fn new(driver: Driver<'a, T>) -> Self {
        Self {
            driver,
            theme: GuiraffeTheme::default(),
        }
    }

    /// The driver of the app, for the calls that drive it.
    pub fn driver_mut(&mut self) -> &mut Driver<'a, T> {
        &mut self.driver
    }

    /// Runs until the app has nothing left to do.
    pub fn park(&mut self) {
        self.driver.park();
    }

    /// Answers one line of the socket: a [`Call`] as JSON.
    pub fn answer(&mut self, line: &str) -> String {
        let answer = match serde_json::from_str::<Call>(line) {
            Ok(call) => self.call(call),
            Err(error) => Answer {
                ok: false,
                error: Some(format!("the call does not parse: {error}")),
                ..Default::default()
            },
        };
        serde_json::to_string(&answer).unwrap_or_default()
    }

    /// Answers a call.
    pub fn call(&mut self, call: Call) -> Answer {
        match call {
            Call::Nodes => Answer {
                ok: true,
                nodes: Some(self.driver.nodes()),
                ..Default::default()
            },
            Call::Layout { id } => Answer {
                ok: true,
                layout: Some(self.driver.layout(id.as_ref())),
                ..Default::default()
            },
            Call::A11y => Answer {
                ok: true,
                a11y: Some(self.driver.a11y()),
                ..Default::default()
            },
            Call::Style => Answer {
                ok: true,
                style: Some(self.driver.style()),
                ..Default::default()
            },
            Call::Events => Answer {
                ok: true,
                events: Some(self.driver.event_log()),
                ..Default::default()
            },
            Call::Screenshot { id } => match self.driver.screenshot(id.as_ref()) {
                Some(png) => Answer {
                    ok: true,
                    screenshot: Some(hex(&png)),
                    ..Default::default()
                },
                None => Answer {
                    ok: false,
                    error: Some("the platform cannot render the window".into()),
                    ..Default::default()
                },
            },
            Call::Drive { action } => {
                let result = self.driver.drive(&action);
                Answer {
                    ok: result.ok,
                    error: result.error.clone(),
                    drive: Some(result),
                    ..Default::default()
                }
            }
            Call::Check => {
                let report = crate::checks::run(&mut self.driver, &self.theme);
                Answer {
                    ok: true,
                    checks: Some(report),
                    ..Default::default()
                }
            }
            Call::Query { control } => match self.driver.query(&control) {
                Ok(snapshot) => Answer {
                    ok: true,
                    snapshot: Some(snapshot),
                    ..Default::default()
                },
                Err(error) => Answer {
                    ok: false,
                    error: Some(error),
                    ..Default::default()
                },
            },
            Call::Replay { script } => {
                let result = crate::replay::run(&mut self.driver, &script);
                Answer {
                    ok: result.ok(),
                    replay: Some(result),
                    ..Default::default()
                }
            }
        }
    }
}

/// The hexadecimal bytes of a PNG.
fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// The tools the MCP server serves.
pub fn tools() -> Vec<Tool> {
    let empty = serde_json::json!({ "type": "object", "properties": {} });
    vec![
        Tool {
            name: "inspect_nodes".into(),
            description: "The nodes of the running app, with their bounds and their accessibility facts.".into(),
            input_schema: empty.clone(),
        },
        Tool {
            name: "inspect_layout".into(),
            description: "The layout of a node (or of every node): bounds, content against the box, overflow, clipping and truncation.".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": { "id": { "type": "string" } }
            }),
        },
        Tool {
            name: "inspect_a11y".into(),
            description: "The accessibility facts of the running app and the order the Tab key visits the nodes in.".into(),
            input_schema: empty.clone(),
        },
        Tool {
            name: "inspect_style".into(),
            description: "The resolved tokens of the app and the context they came from.".into(),
            input_schema: empty.clone(),
        },
        Tool {
            name: "inspect_events".into(),
            description: "The events the app emitted, oldest first.".into(),
            input_schema: empty.clone(),
        },
        Tool {
            name: "inspect_screenshot".into(),
            description: "A PNG of the window or of a node, as hexadecimal bytes.".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": { "id": { "type": "string" } }
            }),
        },
        Tool {
            name: "drive".into(),
            description: "Performs an action on the app (click, hover, type, key, focus, scroll, drag, resize, set_theme, set_fixture) and answers what it changed.".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": { "action": { "type": "object" } },
                "required": ["action"]
            }),
        },
        Tool {
            name: "query".into(),
            description: "The snapshot of a registered control (value, checked, selected, open, disabled, focused, label), by control path.".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": { "control": { "type": "string" } },
                "required": ["control"]
            }),
        },
        Tool {
            name: "apply".into(),
            description: "Applies an action ({\"name\", \"payload\"}) to a registered control on the action bus and answers what it changed.".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": { "control": { "type": "string" }, "action": { "type": "object" } },
                "required": ["control", "action"]
            }),
        },
        Tool {
            name: "check".into(),
            description: "The findings of the checks of the screen (clipped text, small targets, contrast, unlabeled nodes, focus traps, tab order, layout jumps).".into(),
            input_schema: empty.clone(),
        },
        Tool {
            name: "replay".into(),
            description: "Runs a recorded interaction script again and answers with the failures of its assertions.".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": { "script": { "type": "object" } },
                "required": ["script"]
            }),
        },
    ]
}

/// Answers one JSON-RPC request of the MCP server, or `None` when the request is a
/// notification.
pub fn mcp<T: InspectTarget>(request: &str, server: &mut Server<'_, T>) -> Option<String> {
    guiraffe_mcp::respond(request, server)
}

impl<T: InspectTarget> Host for Server<'_, T> {
    fn name(&self) -> String {
        "guiraffe".into()
    }

    fn tools(&self) -> Vec<Tool> {
        tools()
    }

    fn call(&mut self, name: &str, arguments: &serde_json::Value) -> Option<ToolAnswer> {
        let call = call_of(name, arguments.clone())?;
        // Actions an MCP client applies reach the bus as `Source::Mcp`.
        let previous = self.driver.source();
        self.driver.set_source(guiraffe_core::protocol::Source::Mcp);
        let answer = Server::call(self, call);
        self.driver.set_source(previous);
        Some(ToolAnswer {
            text: serde_json::to_string(&answer).unwrap_or_default(),
            is_error: !answer.ok,
        })
    }
}

/// The call of a tool, from its arguments.
fn call_of(name: &str, arguments: serde_json::Value) -> Option<Call> {
    let call = match name {
        "inspect_nodes" => Call::Nodes,
        "inspect_layout" => Call::Layout {
            id: arguments
                .get("id")
                .and_then(|id| id.as_str())
                .map(NodeId::new),
        },
        "inspect_a11y" => Call::A11y,
        "inspect_style" => Call::Style,
        "inspect_events" => Call::Events,
        "inspect_screenshot" => Call::Screenshot {
            id: arguments
                .get("id")
                .and_then(|id| id.as_str())
                .map(NodeId::new),
        },
        "drive" => Call::Drive {
            action: serde_json::from_value(arguments.get("action")?.clone()).ok()?,
        },
        "query" => Call::Query {
            control: arguments.get("control")?.as_str()?.to_owned(),
        },
        "apply" => {
            let action = arguments.get("action")?;
            Call::Drive {
                action: Action::Apply {
                    control: arguments.get("control")?.as_str()?.to_owned(),
                    name: action.get("name")?.as_str()?.to_owned(),
                    payload: action.get("payload").cloned().unwrap_or_default(),
                },
            }
        }
        "check" => Call::Check,
        "replay" => Call::Replay {
            script: serde_json::from_value(arguments.get("script")?.clone()).ok()?,
        },
        _ => return None,
    };
    Some(call)
}

/// Serves the API on a local socket, one JSON document per line, until the socket fails.
/// See [`Socket`] for who can reach it and for its limits.
pub fn serve<T: InspectTarget>(path: &Path, server: &mut Server<'_, T>) -> std::io::Result<()> {
    let socket = Socket::start(path)?;
    while let Some(request) = socket.next_request() {
        let answer = server.answer(request.text());
        request.answer(answer);
    }
    Ok(())
}
