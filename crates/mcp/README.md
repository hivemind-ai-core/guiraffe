# guiraffe-mcp

Lets MCP clients and scripts drive a GUIraffe app through the action bus: the controls and
stores it registered, its commands, and tools of your own. The app needs no change beyond registering them, and
needs no open window.

Nothing listens by default. The app starts one transport itself:

```rust,ignore
use guiraffe_mcp::{AppServer, AppTools};

// A Unix socket only this user can open. Keep the server: dropping it stops it.
let server = AppServer::socket(&path, AppTools::new(), cx)?;
```

- `AppServer::stdio` serves the process's own stdin and stdout, for a client that starts the
  app itself.
- `AppTools::with(CommandTools::default())` adds `list_commands` and `run_command`.
  `CommandTools` is in `guiraffe-commands`, feature `mcp`. Implement `Toolset` for your own.
- `AppTools::read_only` offers no tool that changes anything.
- Every action and command carries `Source::Mcp`, so an `Interceptor` can refuse some of them.
- `Host` and `respond` serve other tools, without an app, over the same transports.

A request or an answer is at most 1 MiB. A socket serves at most 8 clients at a time and drops
one that is silent for 30 seconds; it can connect again.

See the [commands and scripting guide](https://github.com/hivemind-ai-core/guiraffe/blob/main/docs/guides/scripting.md).
