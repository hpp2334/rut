//! The passive frame stack: Root, Literal, and Interpolation. Frames are
//! plain state only; `Lexer` owns all scanning.

use super::interpolation::InterpolationCtx;
use super::literal::LiteralState;
use super::root::RootCtx;

pub(super) enum LexFrame {
    Root(RootCtx),
    Literal(LiteralState),
    Interpolation(InterpolationCtx),
}

pub(super) fn is_literal(frame: &LexFrame) -> bool {
    matches!(frame, LexFrame::Literal(_))
}
