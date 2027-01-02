//! Anonymous closures — `function ( params ) (-> Type)? { ... }`.

use super::{expr_children, ExprRef};
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::item::ParamRef;
use crate::ast::ty::TyRef;
use crate::lexer::span::Span;
use crate::slot_alloc;

/// `function ( params ) (-> Type)? { ... }`
#[derive(Clone, Debug)]
pub struct LambdaNode {
    pub span: Span,
    pub params: Vec<ParamRef>,
    pub ret: Option<TyRef>,
    pub body: ExprRef,
}

slot_alloc!(LambdaNode, ExprRef::Lambda);

impl NodeChildren for LambdaNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        let d = h.get(ast);
        for &p in &d.params {
            visit(p.any());
        }
        if let Some(r) = d.ret {
            visit(r.any());
        }
        expr_children(ast, ExprRef::Lambda(h), &mut |c| visit(c.any()));
    }
}
