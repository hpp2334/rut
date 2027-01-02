//! The jump statements — `return`, `break`, `continue`.

use crate::ast::expr::ExprRef;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;
use crate::StmtRef;

#[derive(Clone, Debug)]
pub struct ReturnNode {
    pub span: Span,
    pub value: Option<ExprRef>,
}

#[derive(Clone, Debug)]
pub struct BreakNode {
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct ContinueNode {
    pub span: Span,
}

slot_alloc!(ReturnNode, StmtRef::Return);
slot_alloc!(BreakNode, StmtRef::Break);
slot_alloc!(ContinueNode, StmtRef::Continue);

impl NodeChildren for ReturnNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        if let Some(v) = h.get(ast).value {
            visit(v.any());
        }
    }
}

impl NodeChildren for BreakNode {
    fn children(_h: Handle<Self>, _ast: &crate::Ast, _visit: &mut dyn FnMut(AnyHandle)) {}
}

impl NodeChildren for ContinueNode {
    fn children(_h: Handle<Self>, _ast: &crate::Ast, _visit: &mut dyn FnMut(AnyHandle)) {}
}
