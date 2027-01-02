//! `self` — the receiver value; one token, no segments.

use super::ExprRef;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;

/// `self` — the receiver value. One token, no segments; the `Self`
/// type spelling is `SelfTyNode` (type positions and the `Self { .. }`
/// record head), and any other `Self` in value position is a parser
/// diagnostic.
#[derive(Clone, Copy, Debug)]
pub struct SelfNode {
    pub span: Span,
}

slot_alloc!(SelfNode, ExprRef::Self_);

impl NodeChildren for SelfNode {
    fn children(_h: Handle<Self>, _ast: &crate::Ast, _visit: &mut dyn FnMut(AnyHandle)) {}
}
