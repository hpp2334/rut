//! The array repeat construction `[v; n]`.

use super::{expr_children, ExprRef};
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;

/// `[v; n] : [T]` — the repeat construction
#[derive(Clone, Debug)]
pub struct ArrayRepeatNode {
    pub span: Span,
    pub value: ExprRef,
    pub count: ExprRef,
}

slot_alloc!(ArrayRepeatNode, ExprRef::ArrayRepeat);

impl NodeChildren for ArrayRepeatNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        expr_children(ast, ExprRef::ArrayRepeat(h), &mut |c| visit(c.any()));
    }
}
