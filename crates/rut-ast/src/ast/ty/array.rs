//! `[T]` — the growable heap array type.

use super::TyRef;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;

/// `[T]` — the growable heap array
#[derive(Clone, Debug)]
pub struct TyArrayNode {
    pub span: Span,
    pub elem: TyRef,
}

slot_alloc!(TyArrayNode, TyRef::Array);

impl NodeChildren for TyArrayNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        visit(h.get(ast).elem.any());
    }
}
