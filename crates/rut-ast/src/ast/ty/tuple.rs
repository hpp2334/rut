//! Tuple types `(A, B, ..)`.

use super::TyRef;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;

/// tuple type `(A, B, ..)`
#[derive(Clone, Debug)]
pub struct TyTupleNode {
    pub span: Span,
    pub elems: Vec<TyRef>,
}

slot_alloc!(TyTupleNode, TyRef::Tuple);

impl NodeChildren for TyTupleNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        for &t in &h.get(ast).elems {
            visit(t.any());
        }
    }
}
