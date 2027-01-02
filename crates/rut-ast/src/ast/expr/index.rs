//! Index expressions `recv[idx]`.

use super::{expr_children, ExprRef};
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;

#[derive(Clone, Debug)]
pub struct IndexNode {
    pub span: Span,
    pub recv: ExprRef,
    pub idx: ExprRef,
}

slot_alloc!(IndexNode, ExprRef::Index);

impl NodeChildren for IndexNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        expr_children(ast, ExprRef::Index(h), &mut |c| visit(c.any()));
    }
}
