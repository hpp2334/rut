//! Method-call expressions — the INCOMPLETE rung's member and
//! `rparen` slots (the tree always has a real node at the typing edge).

use super::{expr_children, ExprRef};
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::ty::TyRef;
use crate::lexer::span::Span;
use crate::{slot_alloc, Name};

#[derive(Clone, Debug)]
pub struct MethodNode {
    pub span: Span,
    pub recv: ExprRef,
    /// the member — `None` for the incomplete shape (`recv.` at the
    /// typing edge: the member is being typed)
    pub member: Option<Name>,
    pub generics: Vec<TyRef>,
    pub args: Vec<ExprRef>,
    /// the `)`'s own span — `None` while the call stays unclosed (the
    /// incomplete shape)
    pub rparen: Option<Span>,
}

slot_alloc!(MethodNode, ExprRef::Method);

impl NodeChildren for MethodNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        expr_children(ast, ExprRef::Method(h), &mut |c| visit(c.any()));
        for t in &h.get(ast).generics {
            visit(t.any());
        }
    }
}
