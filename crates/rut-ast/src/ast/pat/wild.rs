//! The wildcard `_` and the `else` arm pattern.

use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;
use crate::PatRef;

#[derive(Clone, Debug)]
pub struct PatWildNode {
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct PatElseNode {
    pub span: Span,
}

slot_alloc!(PatWildNode, PatRef::Wild);
slot_alloc!(PatElseNode, PatRef::Else);

impl NodeChildren for PatWildNode {
    fn children(_h: Handle<Self>, _ast: &crate::Ast, _visit: &mut dyn FnMut(AnyHandle)) {}
}

impl NodeChildren for PatElseNode {
    fn children(_h: Handle<Self>, _ast: &crate::Ast, _visit: &mut dyn FnMut(AnyHandle)) {}
}
