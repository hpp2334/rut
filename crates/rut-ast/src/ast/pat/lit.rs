//! Literal patterns — an expression node, literal only.

use crate::ast::expr::ExprRef;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;
use crate::PatRef;

/// literal pattern — an expression node, literal only
#[derive(Clone, Debug)]
pub struct PatLitNode {
    pub span: Span,
    pub expr: ExprRef,
}

slot_alloc!(PatLitNode, PatRef::Lit);

impl NodeChildren for PatLitNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        visit(h.get(ast).expr.any());
    }
}
