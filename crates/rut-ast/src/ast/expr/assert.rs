//! The postfix non-null assert `e!`.

use super::{expr_children, ExprRef};
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;

/// the postfix non-null assert `e!` — one `?` layer peeled per `!`
/// (the explicit-deref law's spelling). The span covers the whole form
/// (the operand's first token through the `!`); the trap on nil lands
/// at this site.
#[derive(Clone, Debug)]
pub struct AssertNode {
    pub span: Span,
    pub expr: ExprRef,
}

slot_alloc!(AssertNode, ExprRef::Assert);

impl NodeChildren for AssertNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        expr_children(ast, ExprRef::Assert(h), &mut |c| visit(c.any()));
    }
}
