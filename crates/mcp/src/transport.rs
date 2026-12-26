//! Requests and answers as lines of text, over a Unix socket or stdio. The transports run in
//! threads of their own and never touch the app: whoever owns it takes each [`Request`] and
//! answers it.
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
#[cfg(unix)]
use std::time::Duration;

/// How many clients a [`Socket`] serves at the same time.
pub const MAX_CLIENTS: usize = 8;

/// How large a request or an answer may be, in bytes.
pub const MAX_MESSAGE: usize = 1024 * 1024;

/// How long a client may take to send a request or to read an answer.
#[cfg(unix)]
const TIMEOUT: Duration = Duration::from_secs(30);

/// Read one line into `line`, at most [`MAX_MESSAGE`] bytes with its delimiter. Returns
/// false at the end of the input.
pub fn read_request(reader: &mut impl BufRead, line: &mut String) -> io::Result<bool> {
    line.clear();
    let bytes = reader.take((MAX_MESSAGE + 1) as u64).read_line(line)?;
    if bytes > MAX_MESSAGE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "request exceeds one MiB",
        ));
    }
    Ok(bytes != 0)
}

/// One line a client sent. Its client waits until this is answered or dropped; dropping it
/// sends nothing back, as a JSON-RPC notification expects.
#[derive(Debug)]
pub struct Request {
    text: String,
    reply: mpsc::Sender<String>,
}

impl Request {
    pub fn text(&self) -> &str {
        &self.text
    }
    /// Send `answer`, one line, back to the client.
    pub fn answer(self, answer: impl Into<String>) {
        // The client may be gone; there is nobody left to tell.
        let _ = self.reply.send(answer.into());
    }
}

/// Serve one client's lines until it ends: each goes to `sink`, which returns false when
/// nobody takes requests any more.
pub(crate) fn serve_lines(
    mut reader: impl BufRead,
    mut writer: impl Write,
    sink: impl Fn(Request) -> bool,
) -> io::Result<()> {
    let mut line = String::new();
    while read_request(&mut reader, &mut line)? {
        if line.trim().is_empty() {
            continue;
        }
        let (reply, answer) = mpsc::channel();
        let text = line.trim_end().to_owned();
        if !sink(Request { text, reply }) {
            break;
        }
        let Ok(answer) = answer.recv() else {
            continue;
        };
        if answer.len() > MAX_MESSAGE {
            writeln!(
                writer,
                r#"{{"ok":false,"error":"the answer is too large"}}"#
            )?;
        } else {
            writeln!(writer, "{answer}")?;
        }
        writer.flush()?;
    }
    Ok(())
}

/// Serve this process's stdin and stdout on the calling thread until stdin ends, for a
/// headless process that does nothing else. `answer` returns `None` to send nothing. Use
/// [`crate::AppServer::stdio`] in a running app.
///
/// Nothing else may print to stdout meanwhile.
pub fn serve_stdio(mut answer: impl FnMut(&str) -> Option<String>) -> io::Result<()> {
    let mut reader = io::stdin().lock();
    let mut writer = io::stdout().lock();
    let mut line = String::new();
    while read_request(&mut reader, &mut line)? {
        if line.trim().is_empty() {
            continue;
        }
        if let Some(answer) = answer(line.trim_end()) {
            writeln!(writer, "{answer}")?;
            writer.flush()?;
        }
    }
    Ok(())
}

/// A Unix socket that takes one request per line and answers each with one line.
///
/// Only this machine can reach it, and only the user who started it: the socket file is
/// readable and writable by its owner alone. It serves [`MAX_CLIENTS`] clients at a time,
/// refuses messages over [`MAX_MESSAGE`], and drops a client that is silent for 30 seconds.
/// Dropping the socket stops it and removes its file.
pub struct Socket {
    incoming: Option<mpsc::Receiver<Request>>,
    path: PathBuf,
    stopped: Arc<AtomicBool>,
    clients: Arc<AtomicUsize>,
}

impl Socket {
    /// Listen at `path`, replacing the socket a run that died left there. A file of any
    /// other kind at `path` is an error and stays.
    pub fn start(path: &Path) -> io::Result<Self> {
        let (sender, incoming) = mpsc::channel();
        let mut socket = Self::start_with(path, move |request| sender.send(request).is_ok())?;
        socket.incoming = Some(incoming);
        Ok(socket)
    }

    /// [`Socket::start`] handing each request to `sink` on the client's own thread.
    #[cfg(unix)]
    pub(crate) fn start_with(
        path: &Path,
        sink: impl Fn(Request) -> bool + Clone + Send + 'static,
    ) -> io::Result<Self> {
        use std::os::unix::fs::{FileTypeExt, PermissionsExt};
        match std::fs::symlink_metadata(path) {
            Ok(old) if old.file_type().is_socket() => std::fs::remove_file(path)?,
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "the path holds a file that is not a socket",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let listener = std::os::unix::net::UnixListener::bind(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        // Someone else may have connected before the file was private: turn them away.
        listener.set_nonblocking(true)?;
        while listener.accept().is_ok() {}
        listener.set_nonblocking(false)?;
        let stopped = Arc::new(AtomicBool::new(false));
        let clients = Arc::new(AtomicUsize::new(0));
        let (stop, count) = (stopped.clone(), clients.clone());
        std::thread::Builder::new()
            .name("guiraffe-socket".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    let Ok(stream) = stream else { break };
                    // Too many clients: this one is closed again right away.
                    if count.load(Ordering::Relaxed) >= MAX_CLIENTS {
                        continue;
                    }
                    let client = Client::enter(&count);
                    let sink = sink.clone();
                    let _ = std::thread::Builder::new()
                        .name("guiraffe-client".into())
                        .spawn(move || {
                            let _client = client;
                            let _ = serve_stream(stream, sink);
                        });
                }
            })?;
        Ok(Self {
            incoming: None,
            path: path.to_owned(),
            stopped,
            clients,
        })
    }

    #[cfg(not(unix))]
    pub(crate) fn start_with(
        _: &Path,
        _: impl Fn(Request) -> bool + Clone + Send + 'static,
    ) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Wait for the next request.
    pub fn next_request(&self) -> Option<Request> {
        self.incoming.as_ref()?.recv().ok()
    }

    /// The next request, if one is waiting.
    pub fn try_next_request(&self) -> Option<Request> {
        self.incoming.as_ref()?.try_recv().ok()
    }

    /// How many clients are connected.
    pub fn clients(&self) -> usize {
        self.clients.load(Ordering::Relaxed)
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        // Wake the listener so its thread sees the flag and ends.
        #[cfg(unix)]
        let _ = std::os::unix::net::UnixStream::connect(&self.path);
        let _ = std::fs::remove_file(&self.path);
    }
}

/// One connected client in the count, also when its thread panics or never starts.
#[cfg(unix)]
struct Client(Arc<AtomicUsize>);

#[cfg(unix)]
impl Client {
    fn enter(count: &Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        Self(count.clone())
    }
}

#[cfg(unix)]
impl Drop for Client {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

#[cfg(unix)]
fn serve_stream(
    stream: std::os::unix::net::UnixStream,
    sink: impl Fn(Request) -> bool,
) -> io::Result<()> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    serve_lines(io::BufReader::new(stream.try_clone()?), stream, sink)
}
