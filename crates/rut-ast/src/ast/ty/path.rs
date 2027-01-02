//! Path types and the `Self` type spelling — a trait name in type
//! position is the object type.

use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::path::PathSeg;
use crate::lexer::span::Span;
use crate::slot_alloc;
use crate::TyRef;

/// path type — a trait name in type position is the object type
#[derive(Clone, Debug)]
pub struct TyPathNode {
    pub span: Span,
    pub segs: Vec<PathSeg>,
}

/// `Self` — the enclosing type's own name in type position (`-> Self`,
/// `?Self`, `impl Self`, the `Self { .. }` literal's head). One token,
/// no segments.
#[derive(Clone, Debug)]
pub struct SelfTyNode {
    pub span: Span,
}

slot_alloc!(TyPathNode, TyRef::Path);
slot_alloc!(SelfTyNode, TyRef::Self_);

impl NodeChildren for TyPathNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        for seg in &h.get(ast).segs {
            for &t in &seg.generics {
                visit(t.any());
            }
        }
    }
}

impl NodeChildren for SelfTyNode {
    fn children(_h: Handle<Self>, _ast: &crate::Ast, _visit: &mut dyn FnMut(AnyHandle)) {}
}
