//! `A | B` — bound-only unions (requires bounds and union aliases).

use super::TyRef;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;

/// `A | B` — bound-only union (requires bounds and union aliases)
#[derive(Clone, Debug)]
pub struct TyUnionNode {
    pub span: Span,
    pub elems: Vec<TyRef>,
}

slot_alloc!(TyUnionNode, TyRef::Union);

impl NodeChildren for TyUnionNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        for &t in &h.get(ast).elems {
            visit(t.any());
        }
    }
}
