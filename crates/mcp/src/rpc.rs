//! JSON-RPC 2.0 as MCP uses it: one request in, one answer out, over any [`Host`].
use crate::MAX_MESSAGE;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const INTERNAL_ERROR: i32 = -32603;

/// A tool as `tools/list` describes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    pub name: String,
    pub description: String,
    /// The JSON Schema of the arguments.
    #[serde(rename = "inputSchema")]
    pub input_schema: Value,
}

impl Tool {
    pub fn new(name: &str, description: &str, input_schema: Value) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            input_schema,
        }
    }
}

/// What a tool call answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolAnswer {
    /// The answer's text, usually a JSON document.
    pub text: String,
    /// Whether the tool failed: the client's model reads `text` as the reason.
    pub is_error: bool,
}

impl ToolAnswer {
    pub fn json(value: &Value) -> Self {
        Self {
            text: value.to_string(),
            is_error: false,
        }
    }
    pub fn error(reason: impl std::fmt::Display) -> Self {
        Self {
            text: reason.to_string(),
            is_error: true,
        }
    }
}

/// A set of tools behind [`respond`].
pub trait Host {
    /// The server's name, shown by clients.
    fn name(&self) -> String;
    fn tools(&self) -> Vec<Tool>;
    /// Call the tool `name`, or `None` when there is no such tool.
    fn call(&mut self, name: &str, arguments: &Value) -> Option<ToolAnswer>;
}

/// Answer one JSON-RPC request, or `None` for a notification, which wants no answer.
pub fn respond(request: &str, host: &mut impl Host) -> Option<String> {
    let Ok(request) = serde_json::from_str::<Value>(request) else {
        return Some(failure(Value::Null, PARSE_ERROR, "the request is not JSON"));
    };
    let Some(method) = request.get("method").and_then(Value::as_str) else {
        let id = request.get("id").cloned().unwrap_or_default();
        return Some(failure(id, INVALID_REQUEST, "the request names no method"));
    };
    // A notification runs nothing: every MCP method that does something is a request.
    let id = request.get("id")?.clone();
    let empty = Value::Null;
    let params = request.get("params").unwrap_or(&empty);
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": { "name": host.name(), "version": env!("CARGO_PKG_VERSION") },
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": host.tools() })),
        "tools/call" => call(params, host),
        _ => Err((METHOD_NOT_FOUND, format!("there is no method {method:?}"))),
    };
    Some(match result {
        Ok(result) => {
            let answer = json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string();
            if answer.len() > MAX_MESSAGE {
                failure(id, INTERNAL_ERROR, "the answer is larger than one MiB")
            } else {
                answer
            }
        }
        Err((code, message)) => failure(id, code, &message),
    })
}

fn call(params: &Value, host: &mut impl Host) -> Result<Value, (i32, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| (INVALID_PARAMS, "the call names no tool".to_owned()))?;
    let empty = json!({});
    let arguments = params.get("arguments").unwrap_or(&empty);
    let answer = host
        .call(name, arguments)
        .ok_or_else(|| (INVALID_PARAMS, format!("there is no tool {name:?}")))?;
    Ok(json!({
        "content": [{ "type": "text", "text": answer.text }],
        "isError": answer.is_error,
    }))
}

fn failure(id: Value, code: i32, message: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo(usize);
    impl Host for Echo {
        fn name(&self) -> String {
            "echo".into()
        }
        fn tools(&self) -> Vec<Tool> {
            vec![Tool::new(
                "echo",
                "Answers its arguments.",
                json!({"type": "object"}),
            )]
        }
        fn call(&mut self, name: &str, arguments: &Value) -> Option<ToolAnswer> {
            self.0 += 1;
            match name {
                "echo" => Some(ToolAnswer::json(arguments)),
                "big" => Some(ToolAnswer::error("x".repeat(MAX_MESSAGE))),
                _ => None,
            }
        }
    }
    fn ask(request: &str) -> Value {
        respond(request, &mut Echo(0))
            .and_then(|answer| serde_json::from_str(&answer).ok())
            .unwrap_or_default()
    }

    #[test]
    fn requests_answer_with_their_id_and_result() {
        let hello = ask(r#"{"jsonrpc":"2.0","id":"a","method":"initialize","params":{}}"#);
        assert_eq!(hello["id"], "a");
        assert_eq!(hello["result"]["serverInfo"]["name"], "echo");
        let list = ask(r#"{"id":1,"method":"tools/list"}"#);
        assert_eq!(list["result"]["tools"][0]["inputSchema"]["type"], "object");
        let call =
            ask(r#"{"id":2,"method":"tools/call","params":{"name":"echo","arguments":{"a":1}}}"#);
        assert_eq!(call["result"]["content"][0]["text"], r#"{"a":1}"#);
        assert_eq!(call["result"]["isError"], false);
    }

    #[test]
    fn mistakes_answer_with_an_error_code() {
        for (request, code) in [
            ("nonsense", PARSE_ERROR),
            (r#"{"id":1}"#, INVALID_REQUEST),
            (r#"{"id":1,"method":"dance"}"#, METHOD_NOT_FOUND),
            (r#"{"id":1,"method":"tools/call"}"#, INVALID_PARAMS),
            (
                r#"{"id":1,"method":"tools/call","params":{"name":"no"}}"#,
                INVALID_PARAMS,
            ),
            (
                r#"{"id":1,"method":"tools/call","params":{"name":"big"}}"#,
                INTERNAL_ERROR,
            ),
        ] {
            assert_eq!(ask(request)["error"]["code"], code, "{request}");
        }
    }

    #[test]
    fn a_notification_gets_no_answer_and_calls_nothing() {
        let mut echo = Echo(0);
        for request in [
            r#"{"method":"notifications/initialized"}"#,
            r#"{"method":"tools/call","params":{"name":"echo"}}"#,
        ] {
            assert_eq!(respond(request, &mut echo), None);
        }
        assert_eq!(echo.0, 0);
    }
}
