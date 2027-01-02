//! `pub(..)? type Name = Target;` — the transparent alias (or the
//! bound-only union alias `A | B`). Non-generic by law.

use super::modifier::{item_vis, ModifierNode};
use super::{ItemRef, Vis};
use crate::ast::doc::DocData;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::ty::TyRef;
use crate::lexer::span::Span;
use crate::slot_alloc;
use crate::Name;

/// `type X = A;` / `type X = A | B;` — `target` may be a plain type or
/// a `TyUnion` (bound-only, never a value type).
#[derive(Clone, Debug)]
pub struct AliasNode {
    /// starts at the item's FIRST token — the leading modifier when
    /// one is spelled, `type` otherwise
    pub span: Span,
    /// the modifier chain in source order — `vis()` derives from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub target: TyRef,
    pub doc: DocData,
}

impl AliasNode {
    /// the spelled item visibility — `Vis::Self_` when unannotated
    pub fn vis(&self) -> Vis {
        item_vis(&self.modifiers)
    }
}

slot_alloc!(AliasNode, ItemRef::Alias);

impl NodeChildren for AliasNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        visit(h.get(ast).target.any());
    }
}
