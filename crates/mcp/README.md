# guiraffe-mcp

Lets MCP clients and scripts drive a GUIraffe app through the action bus: the controls and
stores it registered, and its commands. The app needs no change beyond registering them, and
needs no open window.

Nothing listens by default. The app starts one transport itself:

```rust,ignore
use guiraffe_mcp::{AppServer, AppTools};

// A Unix socket only this user can open. Keep the server: dropping it stops it.
let server = AppServer::socket(&path, AppTools::new(), cx)?;
```

- `AppServer::stdio` serves the process's own stdin and stdout, for a client that starts the
  app itself.
- `AppTools::read_only` offers no tool that changes anything.
- Every action reaches the bus as `Source::Mcp`, so an `Interceptor` can refuse some of them.
- `Host` and `respond` serve tools of your own over the same transports.

A request or an answer is at most 1 MiB. A socket serves at most 8 clients at a time and drops
one that is silent for 30 seconds; it can connect again.

See the [commands and scripting guide](https://github.com/hivemind-ai-core/guiraffe/blob/main/docs/guides/scripting.md).
