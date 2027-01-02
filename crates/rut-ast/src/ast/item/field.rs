//! Struct fields — the member satellite with the member visibility
//! dial (`public`/`public(pkg)`) and the static/const dials.

use super::modifier::{ModKind, ModifierNode, Vis};
use crate::ast::doc::DocData;
use crate::ast::error::ErrorNode;
use crate::ast::expr::ExprRef;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::ty::TyRef;
use crate::lexer::span::Span;
use crate::{slot_alloc, Name};

/// struct field: `public(..)`? `static`? name: ty (= init)?
#[derive(Clone, Debug)]
pub struct FieldDeclNode {
    pub span: Span,
    /// the modifier chain in source order — `vis()`/`is_static()`/
    /// `is_const()` derive from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub ty: TyRef,
    pub init: Option<ExprRef>,
    pub doc: DocData,
}

impl FieldDeclNode {
    /// the spelled member visibility, if any — the member dial
    /// (`public`/`public(pkg)`) only
    pub fn vis(&self) -> Option<Vis> {
        self.modifiers.iter().find_map(|m| match m.kind {
            ModKind::Public(v) => Some(v),
            _ => None,
        })
    }
    /// spelled `static`?
    pub fn is_static(&self) -> bool {
        self.modifiers
            .iter()
            .any(|m| matches!(m.kind, ModKind::Static))
    }
    /// spelled `const`?
    pub fn is_const(&self) -> bool {
        self.modifiers
            .iter()
            .any(|m| matches!(m.kind, ModKind::Const))
    }
}

/// the field slot — a field or an ErrorNode in its place
#[derive(Clone, Copy, Debug)]
pub enum FieldRef {
    Field(Handle<FieldDeclNode>),
    Error(Handle<ErrorNode>),
}

impl FieldRef {
    /// the universal address — the tree index's walk currency
    pub fn any(self) -> AnyHandle {
        crate::slot_any!(self, FieldRef::Field, FieldRef::Error)
    }
    /// the slot's structural children — each variant's node hands the
    /// walk its own declaration
    pub fn children(self, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        crate::slot_children!(self, ast, visit, FieldRef::Field, FieldRef::Error)
    }
    pub fn span(self, ctx: &crate::Ast) -> Span {
        match self {
            FieldRef::Field(h) => h.span(ctx),
            FieldRef::Error(h) => h.span(ctx),
        }
    }
}

slot_alloc!(FieldDeclNode, FieldRef::Field);

impl NodeChildren for FieldDeclNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        let d = h.get(ast);
        visit(d.ty.any());
        if let Some(i) = d.init {
            visit(i.any());
        }
    }
}
