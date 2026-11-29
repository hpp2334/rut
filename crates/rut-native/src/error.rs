//! The native lanes' error currency: [`RemoteError`] — the wire's one
//! message type. The walk's structured errors moved home with the walk
//! (`rut_driver::pack`'s `LoadError`, `pub(crate)`).

use thiserror::Error;

/// A remote-policy failure — the [`crate::DepRemote`] trait's error
/// currency: one message (the transport's own error, when there is one,
/// is rendered into it at the call site).
#[derive(Debug, Error)]
#[error("{msg}")]
pub struct RemoteError {
    msg: String,
}

impl RemoteError {
    /// A message-only failure.
    pub fn new(msg: impl Into<String>) -> Self {
        RemoteError { msg: msg.into() }
    }
}
