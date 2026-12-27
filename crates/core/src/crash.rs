//! Crash reports: what a panic said, where, and the bus actions that led to it.
//!
//! [`install`] adds a panic hook that hands a [`CrashReport`] to the app, which decides what to
//! do with it: write a file, show a dialog on the next start, send it with the user's consent.
//! GUIraffe itself sends nothing.

use crate::protocol::{Action, ControlId, Recorded, Source};
use guiraffe_gpui::App;
use std::{
    cell::RefCell,
    collections::VecDeque,
    panic::PanicHookInfo,
    sync::{
        Arc, Mutex, Once, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// How many bus actions a report carries.
pub const CRASH_ACTIONS: usize = 32;

/// One panic, as [`install`]'s callback sees it.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct CrashReport {
    pub message: String,
    /// `file:line:column` of the panic, when known.
    pub location: Option<String>,
    /// Name of the thread that panicked, if it has one.
    pub thread: Option<String>,
    /// The last [`CRASH_ACTIONS`] actions dispatched and commands run on this thread, oldest
    /// first, as JSON objects with `path`, `name`, `payload` and `source`, and `command: true`
    /// for a command. The last may be the one that panicked. They hold what the user typed
    /// into bus-registered controls and command prompts.
    pub actions: Vec<serde_json::Value>,
    /// GUIraffe's version.
    pub version: &'static str,
}

impl CrashReport {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "message": self.message,
            "location": self.location,
            "thread": self.thread,
            "actions": self.actions,
            "guiraffe_version": self.version,
        })
    }
}

type Callback = Arc<dyn Fn(&CrashReport) + Send + Sync>;

static INSTALL: Once = Once::new();
static INSTALLED: AtomicBool = AtomicBool::new(false);
static CALLBACK: Mutex<Option<Callback>> = Mutex::new(None);

thread_local! {
    static RECENT: RefCell<VecDeque<Recorded>> = const { RefCell::new(VecDeque::new()) };
}

/// Call `f` with a report for every panic from now on, on any thread, after the panic hook
/// that was there before. Installing again replaces `f`.
///
/// This includes panics GUIraffe contains, so a report does not mean the app is ending. `f`
/// runs inside the panic hook, possibly just before the process aborts: do the writing there,
/// and do not panic, which aborts at once.
///
/// ```no_run
/// guiraffe_core::crash::install(|report| {
///     let _ = std::fs::write("crash.json", report.to_json().to_string());
/// });
/// ```
pub fn install(f: impl Fn(&CrashReport) + Send + Sync + 'static) {
    *CALLBACK.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(f));
    INSTALLED.store(true, Ordering::Relaxed);
    INSTALL.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            previous(info);
            let callback = CALLBACK
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            if let Some(callback) = callback {
                callback(&report(info));
            }
        }));
    });
}

fn report(info: &PanicHookInfo<'_>) -> CrashReport {
    CrashReport {
        message: info
            .payload_as_str()
            .unwrap_or("panic with a payload that is not text")
            .to_owned(),
        location: info.location().map(ToString::to_string),
        thread: std::thread::current().name().map(str::to_owned),
        // Another thread, or one that is ending, has none.
        actions: RECENT
            .try_with(|recent| {
                recent
                    .try_borrow()
                    .map(|recent| recent.iter().map(Recorded::to_json).collect())
            })
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default(),
        version: env!("CARGO_PKG_VERSION"),
    }
}

/// Remember an action about to be dispatched. One relaxed load when no hook is installed.
#[inline]
pub(crate) fn note_action(id: ControlId, action: &Action, source: Source, cx: &App) {
    if installed() {
        remember(id, action, source, cx);
    }
}

/// Whether anyone reads the actions [`note_action`] and [`note_command`] keep.
#[inline]
pub(crate) fn installed() -> bool {
    INSTALLED.load(Ordering::Relaxed)
}

/// Remember a command about to run; `action` is as interceptors see it.
pub(crate) fn note_command(action: &Action, source: Source) {
    if installed() {
        push(Recorded {
            path: action.name.as_ref().into(),
            command: true,
            action: action.clone(),
            source,
            group: None,
        });
    }
}

#[cold]
fn remember(id: ControlId, action: &Action, source: Source, cx: &App) {
    if let Some(path) = id.shared_path(cx) {
        push(Recorded {
            path,
            command: false,
            action: action.clone(),
            source,
            group: None,
        });
    }
}

fn push(recorded: Recorded) {
    RECENT.with_borrow_mut(|recent| {
        if recent.len() == CRASH_ACTIONS {
            recent.pop_front();
        }
        recent.push_back(recorded);
    });
}
