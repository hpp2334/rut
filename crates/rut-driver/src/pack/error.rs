//! The pack lane's error currency — real types, not `String`:
//! structured variants for the structs that carry data, a `Law` tail
//! for the long-tail refusals. Display text is byte-for-byte today's
//! messages. The FS half (rut-native) maps its own errors in.

use thiserror::Error;

use crate::package::manifest::ManifestError;
use crate::run::RunError;

/// Why a directory did not pack.
#[derive(Debug, Error)]
pub enum PackError {
    /// a filesystem read failed — the path names the file. The pack
    /// lane's name rides the Display: every input/refusal PackError text
    /// carries exactly one `pack: ` prefix (the message owns the lane
    /// name — one prefix per message), so this variant's Display is the
    /// one home for every Io construction.
    #[error("pack: cannot read {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    /// the manifest grammar refused. The grammar's own text is
    /// unprefixed (its lane speaks manifest law); surfacing THROUGH a
    /// pack failure, the pack lane's name rides this Display — the
    /// transparent passthrough is the one home for every
    /// ManifestError construction.
    #[error("pack: {0}")]
    Manifest(#[from] ManifestError),
    /// source diagnostics rendered through the shared Doc renderer
    /// (exit 1: source diagnostics, never a tree/input refusal)
    #[error("{0}")]
    Source(String),
    /// the long tail: today's refusal text, verbatim
    #[error("{0}")]
    Law(String),
}

impl PackError {
    /// A long-tail refusal — the message IS the error's text.
    pub fn law(msg: impl Into<String>) -> Self {
        PackError::Law(msg.into())
    }

    /// Source diagnostics (rendered through the shared Doc renderer).
    pub fn source(rendered: impl Into<String>) -> Self {
        PackError::Source(rendered.into())
    }

    /// A filesystem read failure at `path`.
    pub fn io(path: impl std::fmt::Display, source: std::io::Error) -> Self {
        PackError::Io {
            path: path.to_string(),
            source,
        }
    }
}

/// The walk's error currency (moved home from rut-native with the
/// walk): structured variants for the structs that carry data, a
/// `Law` tail for the long-tail refusals whose text is built at the
/// refusal site. LAW: every `Display` spells the messages
/// byte-for-byte, so existing assertions keep passing.
///
/// The variants the bytes-map lanes carried are gone with their
/// producers: `Io` (the loose-file read lanes died with the move —
/// the walk renders its read failures as [`LoadError::Law`]), `Pin`
/// (the depot lane vouches the sha — a mismatch is a miss by the
/// depot's law, never a hash the walk re-runs), `Remote` (the wire is
/// rut-native's, invisible here), and `Shape` (the two-shape entry
/// lanes died with the load doors). The remaining variants flatten
/// into the run chain's one error type at the walk doors.
#[derive(Debug, Error)]
pub(crate) enum LoadError {
    /// the manifest grammar refused (a syntax or value law)
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    /// a dep's manifest name disagrees with its key
    #[error("dep `{spec}` points at `{location}` — the manifest there names it `{actual}`")]
    DepName {
        spec: String,
        location: String,
        actual: String,
    },
    /// the long tail: today's refusal text, verbatim
    #[error("{0}")]
    Law(String),
}

impl LoadError {
    /// A long-tail refusal — the message IS the error's text.
    pub(crate) fn law(msg: impl Into<String>) -> Self {
        LoadError::Law(msg.into())
    }
}

/// The walk doors surface the run chain's one error type (the
/// message IS the diagnostic — the walk's own callers flattened the
/// structured variants the same way before the move).
impl From<LoadError> for RunError {
    fn from(e: LoadError) -> RunError {
        RunError::law(e.to_string())
    }
}
