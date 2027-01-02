//! `interface` — signatures only; a type conforms by naming the
//! interface on its own head.

use super::method::MethodRef;
use super::modifier::{item_vis, ModifierNode};
use super::{ItemRef, Vis};
use crate::ast::doc::DocData;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::{slot_alloc, Name};

/// `interface Name<..> { function sig(..) -> T; .. }` — signatures only;
/// a type conforms by naming the interface on its own head.
#[derive(Clone, Debug)]
pub struct InterfaceNode {
    pub span: Span,
    /// the `{..}` region, braces included — the head slice's right cut
    pub body_span: Span,
    /// did the body frame eat the interface's own `}`? `false` when
    /// the parse closed the body at EOF — the interface is still open
    pub closed: bool,
    /// the modifier chain in source order — `vis()` derives from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub generics: Vec<Name>,
    pub methods: Vec<MethodRef>,
    pub doc: DocData,
}

impl InterfaceNode {
    /// the spelled item visibility — `Vis::Self_` when unannotated
    pub fn vis(&self) -> Vis {
        item_vis(&self.modifiers)
    }
}

slot_alloc!(InterfaceNode, ItemRef::Interface);

impl NodeChildren for InterfaceNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        for &m in &h.get(ast).methods {
            visit(m.any());
        }
    }
}
