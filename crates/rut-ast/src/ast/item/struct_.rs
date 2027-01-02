//! `struct` — the ONE user-defined record declaration: fields and
//! methods, the head's `implement` clause, and the `{..}` body span.

use super::field::FieldRef;
use super::method::MethodRef;
use super::modifier::{item_linkage, item_vis, Linkage, ModifierNode};
use super::ItemRef;
use super::Vis;
use crate::ast::doc::DocData;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::ty::TyRef;
use crate::lexer::span::Span;
use crate::{slot_alloc, Name};

/// `struct Name<..> { fields; methods }`
#[derive(Clone, Debug)]
pub struct StructNode {
    pub span: Span,
    /// the `{..}` region, braces included — the head slice's right cut
    pub body_span: Span,
    /// the modifier chain in source order — `vis()` derives from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub generics: Vec<Name>,
    /// admission-only bounds on the struct's own generics
    /// (`struct HashMap<K requires Hashable, V>`)
    pub requires: Vec<(Name, TyRef)>,
    /// the head's declared interfaces, in source order — signatures
    /// only, the members stay in the body
    pub impls: Vec<TyRef>,
    /// did the body frame eat the decl's own `}`? `false` when the
    /// parse closed the body at EOF — the decl is still open
    pub closed: bool,
    pub fields: Vec<FieldRef>,
    pub methods: Vec<MethodRef>,
    pub doc: DocData,
}

impl StructNode {
    /// the spelled item visibility — `Vis::Self_` when unannotated
    pub fn vis(&self) -> Vis {
        item_vis(&self.modifiers)
    }
    /// the spelled linkage — `Plain` / `Intrinsic` (an `intrinsic
    /// struct` is the engine's hidden-layout type)
    pub fn linkage(&self) -> Linkage {
        item_linkage(&self.modifiers)
    }
}

slot_alloc!(StructNode, ItemRef::Struct);

impl NodeChildren for StructNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        let d = h.get(ast);
        for &(_, t) in &d.requires {
            visit(t.any());
        }
        for &t in &d.impls {
            visit(t.any());
        }
        for &f in &d.fields {
            visit(f.any());
        }
        for &m in &d.methods {
            visit(m.any());
        }
    }
}
