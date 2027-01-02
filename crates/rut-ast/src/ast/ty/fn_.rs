//! fn types `fn(Store, P) -> R` — an omitted return is STRUCTURE.

use super::TyRef;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;

/// fn type: `fn(Store, P) -> R` — params are bare types; an omitted
/// return is STRUCTURE (`ret: None` — the implicit nil is not a name;
/// the printer and the formatter render the same `nil` bytes it always
/// did)
#[derive(Clone, Debug)]
pub struct TyFnNode {
    pub span: Span,
    pub params: Vec<TyRef>,
    pub ret: Option<TyRef>,
}

slot_alloc!(TyFnNode, TyRef::Fn);

impl NodeChildren for TyFnNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        let d = h.get(ast);
        for &t in &d.params {
            visit(t.any());
        }
        if let Some(r) = d.ret {
            visit(r.any());
        }
    }
}
