//! The logic tier: operations that compute and return — no argv, no
//! stdout/stderr, no exit. Each domain answers `Result<_, XError>` where
//! `XError` is its thiserror enum (`RunError`, `InstallError`, …); the
//! face maps the enum's class to an exit code through [`Failure`]. What
//! must be reported while work is running travels as [`Event`]s through
//! the caller's [`Sink`]. `deps` answers `Result`/`String`.

pub(crate) mod deps;
pub(crate) mod dump;
pub(crate) mod fmt;
pub(crate) mod install;
pub(crate) mod new;
pub(crate) mod pack;
pub(crate) mod run;

/// Why an operation stopped. The face maps Usage → 2, Runtime → 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FailureKind {
    Usage,
    Runtime,
}

/// The operation's refusal: the exact stderr block (trailing newline
/// included), plus the class the face turns into an exit code. The
/// domain enums (`RunError`, `InstallError`, …) derive thiserror and
/// convert here; this struct is the face's one exit boundary.
#[derive(Debug, thiserror::Error)]
#[error("{text}")]
pub(crate) struct Failure {
    pub(crate) kind: FailureKind,
    pub(crate) text: String,
}

impl Failure {
    pub(crate) fn usage(text: impl Into<String>) -> Failure {
        Failure {
            kind: FailureKind::Usage,
            text: with_newline(text.into()),
        }
    }

    pub(crate) fn runtime(text: impl Into<String>) -> Failure {
        Failure {
            kind: FailureKind::Runtime,
            text: with_newline(text.into()),
        }
    }
}

/// Give a stderr block its trailing newline when the caller omitted it.
fn with_newline(mut text: String) -> String {
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

/// Output that must stream while work is still running.
pub(crate) enum Event {
    /// one url dep answered from the depot: spec + artifact bytes
    DepHit { spec: String, bytes: usize },
    /// one url dep about to hit the wire
    DepDownloading { spec: String, url: String },
    /// one url dep fetched: spec + artifact bytes
    DepDownloaded { spec: String, bytes: usize },
    /// the plain lane's resolution summary
    Resolved {
        rows: usize,
        downloaded: usize,
        hits: usize,
        bytes: usize,
    },
    /// a concurrent install holds this project
    LockWaiting { holder: String },
    /// the lock landed, with its row diff vs the old one
    LockWritten {
        rows: usize,
        added: usize,
        changed: usize,
        dropped: usize,
    },
    /// the lock already matched the closure
    LockUnchanged { rows: usize },
    /// the `--locked` verification summary
    Verified {
        rows: usize,
        downloaded: usize,
        hits: usize,
    },
    /// the legacy `.rut/unpacked/` area was removed
    CleanupRemoved { path: String },
    /// `.rut` holds foreign content; everything stays
    CleanupLeft { dir: String, entries: String },
    /// no lock, no url deps — nothing to verify
    Lockless,
    /// a non-fatal warning block
    Warning { text: String },
}

/// Where an operation's running output goes — the command supplies it.
pub(crate) trait Sink {
    fn event(&mut self, event: Event);
}
