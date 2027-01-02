//! `__builtin_typeof` — the type-identity VALUE in expression position.

use super::ExprRef;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::ty::TyRef;
use crate::lexer::span::Span;
use crate::slot_alloc;

/// `__builtin_typeof T` — the type-identity VALUE (a `u32`, folded at
/// compile time): one type operand in expression position, no
/// parenthesized call form. Aliases expand first at lowering.
#[derive(Clone, Debug)]
pub struct TypeidNode {
    pub span: Span,
    pub ty: TyRef,
}

slot_alloc!(TypeidNode, ExprRef::Typeid);

impl NodeChildren for TypeidNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        visit(h.get(ast).ty.any());
    }
}
