//! `?T` — the nullable type, prefix-only.

use super::TyRef;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;

/// `?T` — the nullable, prefix-only
#[derive(Clone, Debug)]
pub struct TyOptNode {
    pub span: Span,
    pub inner: TyRef,
}

slot_alloc!(TyOptNode, TyRef::Opt);

impl NodeChildren for TyOptNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        visit(h.get(ast).inner.any());
    }
}
