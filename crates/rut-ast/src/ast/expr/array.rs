//! Array literals `[e1, .., en]`.

use super::{expr_children, ExprRef};
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;

/// `[e1, .., en] : [T]`
#[derive(Clone, Debug)]
pub struct ArrayLitNode {
    pub span: Span,
    pub elems: Vec<ExprRef>,
}

slot_alloc!(ArrayLitNode, ExprRef::ArrayLit);

impl NodeChildren for ArrayLitNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        expr_children(ast, ExprRef::ArrayLit(h), &mut |c| visit(c.any()));
    }
}
