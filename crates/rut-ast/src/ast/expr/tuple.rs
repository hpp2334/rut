//! Tuple expressions `(a, b, ..)` — a record with numeric fields.

use super::{expr_children, ExprRef};
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;

/// tuple expression `(a, b, ..)` — a record with numeric fields
/// (`()` is rejected — the empty value is `nil`)
#[derive(Clone, Debug)]
pub struct TupleNode {
    pub span: Span,
    pub elems: Vec<ExprRef>,
}

slot_alloc!(TupleNode, ExprRef::Tuple);

impl NodeChildren for TupleNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        expr_children(ast, ExprRef::Tuple(h), &mut |c| visit(c.any()));
    }
}
