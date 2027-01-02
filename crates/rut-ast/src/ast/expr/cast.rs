//! The numeric cast `expr as T`.

use super::{expr_children, ExprRef};
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::ty::TyRef;
use crate::lexer::span::Span;
use crate::slot_alloc;

/// `expr as T` — the numeric cast
#[derive(Clone, Debug)]
pub struct CastNode {
    pub span: Span,
    pub expr: ExprRef,
    pub ty: TyRef,
}

slot_alloc!(CastNode, ExprRef::Cast);

impl NodeChildren for CastNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        visit(h.get(ast).ty.any());
        expr_children(ast, ExprRef::Cast(h), &mut |c| visit(c.any()));
    }
}
