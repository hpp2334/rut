//! The async primitive — `async { .. }` and `await`.

use super::{expr_children, BlockNode, ExprRef};
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;

#[derive(Clone, Debug)]
pub struct AwaitNode {
    pub span: Span,
    pub expr: ExprRef,
}

/// `async { .. }` — the async primitive: evaluating MINTS the frame;
/// its type is `Future<T>` with `T` from the body's `return`s.
#[derive(Clone, Debug)]
pub struct AsyncBlockNode {
    pub span: Span,
    pub body: Handle<BlockNode>,
}

slot_alloc!(AwaitNode, ExprRef::Await);
slot_alloc!(AsyncBlockNode, ExprRef::AsyncBlock);

impl NodeChildren for AwaitNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        expr_children(ast, ExprRef::Await(h), &mut |c| visit(c.any()));
    }
}

impl NodeChildren for AsyncBlockNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        expr_children(ast, ExprRef::AsyncBlock(h), &mut |c| visit(c.any()));
    }
}
