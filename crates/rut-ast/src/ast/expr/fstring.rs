//! f-strings: literal text and interpolation references. An interpolation
//! holds one reference (`self` or a `::` path); an unparseable one is an
//! `Error` target, never a failed string.

use crate::ast::error::ErrorNode;
use crate::ast::expr::{ExprRef, PathNode, SelfNode};
use crate::ast::handle::Handle;
use crate::lexer::span::Span;
use crate::{plain_alloc, slot_alloc};

#[derive(Clone, Debug)]
pub enum FPartAst {
    Lit(String),
    Interpolation(Handle<InterpolationExpr>),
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
}

#[derive(Clone, Debug)]
pub struct FStrNode {
    pub span: Span,
    pub parts: Vec<FPartAst>,
}

plain_alloc!(InterpolationExpr);
slot_alloc!(FStrNode, ExprRef::FStr);
