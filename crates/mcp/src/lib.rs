//! Drive a GUIraffe app from outside it: an MCP server and a line-based transport for
//! scripts, over the app's action bus.
//!
//! - [`AppTools`] are the MCP tools over whatever the app registered: list, query and drive
//!   controls and stores. A [`Toolset`] adds more: `CommandTools` of `guiraffe-commands`
//!   (feature `mcp`) lists and runs commands.
//! - [`AppServer`] serves them from a running app, on a Unix socket or on stdio.
//! - [`Host`] and [`respond`] are the protocol alone, for tools of your own.
//! - [`Socket`] and [`serve_stdio`] are the transports alone.
//!
//! Nothing listens until the app starts a server, and none of them opens a network port.
//!
//! ```
//! use guiraffe_mcp::{AppTools, respond};
//! # fn example(cx: &mut guiraffe_gpui::App) {
//! // No transport and no window: answer a request directly, as a test does.
//! let request = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
//! let answer = respond(request, &mut AppTools::new().host(cx));
//! # let _ = answer;
//! # }
//! ```

mod app;
mod rpc;
mod serve;
mod transport;

pub use app::{AppHost, AppTools, Toolset};
pub use rpc::{Host, Tool, ToolAnswer, respond};
pub use serve::AppServer;
pub use transport::{MAX_CLIENTS, MAX_MESSAGE, Request, Socket, read_request, serve_stdio};
