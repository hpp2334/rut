//! f-strings: the hole tiling. Parts are literal text or expression
//! holes — the holes are expression SLOTS (an unparseable hole is an
//! `Error` slot, not a failed string).

use crate::ast::expr::ExprRef;
use crate::lexer::span::Span;
use crate::slot_alloc;

#[derive(Clone, Debug)]
pub enum FPartAst {
    Lit(String),
    Hole(ExprRef),
}

#[derive(Clone, Debug)]
pub struct FStrNode {
    pub span: Span,
    pub parts: Vec<FPartAst>,
}

slot_alloc!(FStrNode, ExprRef::FStr);
