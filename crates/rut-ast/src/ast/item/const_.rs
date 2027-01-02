//! Module-scope `const` — a real definition.

use super::modifier::{item_vis, ModifierNode};
use super::{ItemRef, Vis};
use crate::ast::doc::DocData;
use crate::ast::expr::ExprRef;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::ty::TyRef;
use crate::lexer::span::Span;
use crate::slot_alloc;
use crate::Name;

#[derive(Clone, Debug)]
pub struct ModuleConstNode {
    /// starts at the item's FIRST token — the leading modifier when
    /// one is spelled, `const` otherwise
    pub span: Span,
    /// the modifier chain in source order — `vis()` derives from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub ty: Option<TyRef>,
    pub init: ExprRef,
    pub doc: DocData,
}

impl ModuleConstNode {
    /// the spelled item visibility — `Vis::Self_` when unannotated
    pub fn vis(&self) -> Vis {
        item_vis(&self.modifiers)
    }
}

slot_alloc!(ModuleConstNode, ItemRef::ModuleConst);

impl NodeChildren for ModuleConstNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        let d = h.get(ast);
        if let Some(t) = d.ty {
            visit(t.any());
        }
        visit(d.init.any());
    }
}
