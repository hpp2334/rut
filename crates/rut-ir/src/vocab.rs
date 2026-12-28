//! Retained semantic vocabulary shared by the compiler and the typed IR:
//! declaration linkage and disposal marker wire codes. No executable
//! layers live here.

/// The declaration's linkage as it rides a compiled row. `Plain` is
/// an ordinary source declaration; `Host` is the embedder's linkage;
/// `Intrinsic` is the engine's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Linkage {
    Plain,
    Host,
    Intrinsic,
}

/// The marker wire codes.
pub const MARKER_DISPOSAL: u8 = 1;
