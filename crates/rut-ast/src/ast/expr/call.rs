//! Call expressions — the INCOMPLETE rung's `rparen` slot.

use super::{expr_children, ExprRef};
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;

#[derive(Clone, Debug)]
pub struct CallNode {
    pub span: Span,
    pub callee: ExprRef,
    pub args: Vec<ExprRef>,
    /// the `)`'s own span — `None` while the call stays unclosed (the
    /// incomplete shape)
    pub rparen: Option<Span>,
}

slot_alloc!(CallNode, ExprRef::Call);

impl NodeChildren for CallNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        expr_children(ast, ExprRef::Call(h), &mut |c| visit(c.any()));
    }
}
