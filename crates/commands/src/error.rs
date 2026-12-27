//! Errors are data; invalid registration never partially mutates the catalog.
use guiraffe_core::protocol::ActionError;

/// Why a command was not registered or did not run. More variants may follow.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("invalid command slug: {0}")]
    InvalidId(String),
    #[error("invalid keybinding: {0}")]
    InvalidBinding(String),
    #[error("invalid context expression: {0}")]
    InvalidContext(String),
    #[error("duplicate command: {0}")]
    Duplicate(String),
    #[error("unknown command: {0}")]
    NotFound(String),
    #[error("command title must not be empty")]
    EmptyTitle,
    #[error("command is disabled: {0}")]
    Disabled(String),
    #[error("command context is not active: {0}")]
    Inactive(String),
    #[error("native keybinding rejected: {0}")]
    NativeBinding(String),
    #[error("invalid command parameter: {0}")]
    InvalidParameter(String),
    #[error("missing or invalid arguments: {0}")]
    InvalidArguments(String),
    #[error("control action rejected: {path}: {error}")]
    Action { path: String, error: ActionError },
    /// The command works on a window, and it was run without one.
    #[error("the command needs a window")]
    NeedsWindow,
    /// The command ran and reported a failure of its own.
    #[error("{0}")]
    Failed(String),
    /// An interceptor refused the command, and its handler did not run.
    #[error("the command was refused: {0}")]
    Refused(ActionError),
    /// The command's handler panicked. Stores are back to what they held before it ran.
    #[error("command handler panicked: {0}")]
    HandlerPanicked(String),
    #[error("commands service is not initialized")]
    NotInitialized,
}

impl Error {
    /// A failure of the command itself, for a handler to return.
    pub fn failed(reason: impl std::fmt::Display) -> Self {
        Self::Failed(reason.to_string())
    }

    /// What the action bus and its interceptors see of this.
    pub(crate) fn to_action_error(&self) -> ActionError {
        match self {
            Self::Action { error, .. } | Self::Refused(error) => error.clone(),
            Self::NeedsWindow => ActionError::NeedsWindow,
            Self::Disabled(_) => ActionError::Disabled,
            Self::NotFound(_) | Self::NotInitialized => ActionError::UnknownTarget,
            other => ActionError::Failed(other.to_string().into()),
        }
    }
}
