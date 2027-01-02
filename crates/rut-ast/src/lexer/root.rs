//! Root context: the bottom frame of the passive stack holds no
//! per-lexeme state; ordinary code is the scan unit's root mode.

/// The root normal-mode frame's context. It holds no per-lexeme state.
pub(super) struct RootCtx;

impl RootCtx {
    pub(super) fn new() -> RootCtx {
        RootCtx
    }
}
