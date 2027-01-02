//! Field access — `.name` and the tuple-index spelling `.0`.

use super::{expr_children, ExprRef};
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::{slot_alloc, Name};

#[derive(Clone, Debug)]
pub struct FieldNode {
    pub span: Span,
    pub recv: ExprRef,
    /// the member ident (`.name` — or the tuple-index token, spelled
    /// `.0`) and its own span
    pub name: Name,
}

slot_alloc!(FieldNode, ExprRef::Field);

impl NodeChildren for FieldNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        expr_children(ast, ExprRef::Field(h), &mut |c| visit(c.any()));
    }
}
