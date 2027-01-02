//! `when` expressions and the when arm (shared by stmt/expr `when`).

use super::ExprRef;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::pat::PatRef;
use crate::lexer::span::Span;
use crate::{plain_alloc, slot_alloc};

/// `when ( expr ) { arms }` as an expression
#[derive(Clone, Debug)]
pub struct WhenExprNode {
    pub span: Span,
    pub scrut: ExprRef,
    pub arms: Vec<Handle<WhenArmNode>>,
}

/// one when arm: `pats -> body` (body is block-or-expr)
#[derive(Clone, Debug)]
pub struct WhenArmNode {
    pub span: Span,
    pub pats: Vec<PatRef>,
    pub body: ExprRef,
}

plain_alloc!(WhenArmNode);
slot_alloc!(WhenExprNode, ExprRef::WhenExpr);

impl NodeChildren for WhenExprNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        let d = h.get(ast);
        visit(d.scrut.any());
        for &a in &d.arms {
            visit(a.any());
        }
    }
}

impl NodeChildren for WhenArmNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        let d = h.get(ast);
        for p in &d.pats {
            visit(p.any());
        }
        visit(d.body.any());
    }
}
