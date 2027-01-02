//! Parameters — the vocabulary shared by fns, methods, and lambdas.
//! Param lists are SLOTS: a broken parameter is a `ParamRef::Error`
//! beside the survivors (the recovery ladder's PART tier).

use crate::ast::error::ErrorNode;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::ty::TyRef;
use crate::lexer::span::Span;
use crate::{slot_alloc, Name};

/// name: ty — or a type-less lambda param `(x)`; params are mutable by
/// default, no const params in v1
#[derive(Clone, Debug)]
pub struct ParamNode {
    pub span: Span,
    pub name: Name,
    pub ty: Option<TyRef>,
}

/// `self`
#[derive(Clone, Debug)]
pub struct SelfParamNode {
    pub span: Span,
}

/// the parameter slot — Param, SelfParam, or an ErrorNode in place
#[derive(Clone, Copy, Debug)]
pub enum ParamRef {
    Param(Handle<ParamNode>),
    SelfParam(Handle<SelfParamNode>),
    Error(Handle<ErrorNode>),
}

impl ParamRef {
    /// the universal address — the tree index's walk currency
    pub fn any(self) -> AnyHandle {
        crate::slot_any!(self, ParamRef::Param, ParamRef::SelfParam, ParamRef::Error)
    }
    /// the slot's structural children — each variant's node hands the
    /// walk its own declaration
    pub fn children(self, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        crate::slot_children!(
            self,
            ast,
            visit,
            ParamRef::Param,
            ParamRef::SelfParam,
            ParamRef::Error
        )
    }
    pub fn span(self, ctx: &crate::Ast) -> Span {
        match self {
            ParamRef::Param(h) => h.span(ctx),
            ParamRef::SelfParam(h) => h.span(ctx),
            ParamRef::Error(h) => h.span(ctx),
        }
    }
}

slot_alloc!(ParamNode, ParamRef::Param);
slot_alloc!(SelfParamNode, ParamRef::SelfParam);

impl NodeChildren for ParamNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        if let Some(t) = h.get(ast).ty {
            visit(t.any());
        }
    }
}

impl NodeChildren for SelfParamNode {
    fn children(_h: Handle<Self>, _ast: &crate::Ast, _visit: &mut dyn FnMut(AnyHandle)) {}
}
