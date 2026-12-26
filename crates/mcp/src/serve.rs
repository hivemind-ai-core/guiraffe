//! Serving a running app: a transport in the background, answers on the app's own thread.
use crate::{AppTools, Request, Socket, respond, transport::serve_lines};
use futures::{StreamExt, channel::mpsc};
use guiraffe_gpui::{App, Task};
use std::{io, path::Path};

/// [`AppTools`] served from a running app. Requests are answered one at a time between
/// frames, on the app's thread, with the same rules as any other action.
///
/// Keep it for as long as clients may connect: dropping it stops the server.
#[must_use = "dropping the server stops it"]
pub struct AppServer {
    socket: Option<Socket>,
    _answers: Task<()>,
}

impl AppServer {
    /// Serve on a Unix socket at `path`, which only this user can open. See [`Socket`] for its
    /// limits. Put it in a directory of this user's, such as `$XDG_RUNTIME_DIR`.
    pub fn socket(path: &Path, tools: AppTools, cx: &mut App) -> io::Result<Self> {
        let (sender, requests) = mpsc::unbounded();
        let socket =
            Socket::start_with(path, move |request| sender.unbounded_send(request).is_ok())?;
        Ok(Self {
            socket: Some(socket),
            _answers: answer(requests, tools, |_| {}, cx),
        })
    }

    /// Serve this process's stdin and stdout, for a client that starts the app itself.
    /// `closed` runs when the client is gone; quitting the app is the usual answer.
    ///
    /// The app must print nothing else to stdout.
    pub fn stdio(
        tools: AppTools,
        closed: impl FnOnce(&mut App) + 'static,
        cx: &mut App,
    ) -> io::Result<Self> {
        let (sender, requests) = mpsc::unbounded();
        std::thread::Builder::new()
            .name("guiraffe-stdio".into())
            .spawn(move || {
                let (reader, writer) = (io::stdin().lock(), io::stdout().lock());
                // The end of either stream ends the requests, which runs `closed`.
                let _ = serve_lines(reader, writer, |request| {
                    sender.unbounded_send(request).is_ok()
                });
            })?;
        Ok(Self {
            socket: None,
            _answers: answer(requests, tools, closed, cx),
        })
    }

    /// How many socket clients are connected.
    pub fn clients(&self) -> usize {
        self.socket.as_ref().map_or(0, Socket::clients)
    }
}

/// Answer requests as they come. A client has one request open at a time, so at most
/// [`crate::MAX_CLIENTS`] wait here.
fn answer(
    mut requests: mpsc::UnboundedReceiver<Request>,
    tools: AppTools,
    closed: impl FnOnce(&mut App) + 'static,
    cx: &mut App,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Some(request) = requests.next().await {
            if let Some(answer) = cx.update(|cx| respond(request.text(), &mut tools.host(cx))) {
                request.answer(answer);
            }
        }
        cx.update(closed);
    })
}
