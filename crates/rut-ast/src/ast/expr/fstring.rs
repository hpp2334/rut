//! f-strings: literal text and interpolation references. An interpolation
//! holds one reference (`self` or a `::` path); an unparseable one is an
//! `Error` target, never a failed string.

use super::{ExprRef, PathNode, SelfNode};
use crate::ast::error::ErrorNode;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::{plain_alloc, slot_alloc};

#[derive(Clone, Debug)]
pub enum FPartAst {
    Lit(String),
    Interpolation(Handle<InterpolationExpr>),
}

impl FPartAst {
    /// the part's structural children — a literal visits nothing; an
    /// interpolation node is the child (its own target rides the
    /// interpolation's declaration)
    pub fn children(&self, _ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        match self {
            FPartAst::Lit(_) => {}
            FPartAst::Interpolation(h) => visit(h.any()),
        }
    }
}

/// one interpolation: `{ Trivia* Reference Trivia* }`. `span` is
/// brace-inclusive for a closed interpolation and `{`..stop for an
/// unterminated one.
#[derive(Clone, Debug)]
pub struct InterpolationExpr {
    pub span: Span,
    pub target: InterpolationRef,
}

/// the reference an interpolation holds.
#[derive(Clone, Copy, Debug)]
pub enum InterpolationRef {
    Path(Handle<PathNode>),
    Self_(Handle<SelfNode>),
    Error(Handle<ErrorNode>),
}

impl InterpolationRef {
    /// the universal address — the tree index's walk currency
    pub fn any(self) -> crate::ast::handle::AnyHandle {
        crate::slot_any!(
            self,
            InterpolationRef::Path,
            InterpolationRef::Self_,
            InterpolationRef::Error
        )
    }
    /// the slot's structural children — each variant's node hands the
    /// walk its own declaration
    pub fn children(self, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        crate::slot_children!(
            self,
            ast,
            visit,
            InterpolationRef::Path,
            InterpolationRef::Self_,
            InterpolationRef::Error
        )
    }
}

#[derive(Clone, Debug)]
pub struct FStrNode {
    pub span: Span,
    pub parts: Vec<FPartAst>,
}

plain_alloc!(InterpolationExpr);
slot_alloc!(FStrNode, ExprRef::FStr);

impl NodeChildren for FStrNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        for p in &h.get(ast).parts {
            p.children(ast, visit);
        }
    }
}

impl NodeChildren for InterpolationExpr {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        visit(h.get(ast).target.any());
    }
}
