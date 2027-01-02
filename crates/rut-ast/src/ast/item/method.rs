//! Method declarations — the struct/interface/primitive member with
//! the member visibility dial and the optional body.

use super::modifier::{ModKind, ModifierNode, Vis};
use super::param::ParamRef;
use crate::ast::doc::DocData;
use crate::ast::error::ErrorNode;
use crate::ast::expr::BlockNode;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::ty::TyRef;
use crate::lexer::span::Span;
use crate::{slot_alloc, Name};

/// `public(..)`? `async`? function name<..>(self, ..) -> T { .. }`
#[derive(Clone, Debug)]
pub struct MethodDeclNode {
    /// starts at the member's FIRST token — the leading modifier when
    /// one is spelled, `function` otherwise
    pub span: Span,
    /// the modifier chain in source order — `vis()`/`is_async()` derive
    /// from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub generics: Vec<Name>,
    /// inline admission-only bounds on the method's own generics
    pub bounds: Vec<(Name, TyRef)>,
    pub params: Vec<ParamRef>,
    pub ret: Option<TyRef>,
    /// `None` in interfaces / intrinsic members / bodiless signatures
    pub body: Option<Handle<BlockNode>>,
    pub doc: DocData,
}

impl MethodDeclNode {
    /// the spelled member visibility, if any — the member dial
    /// (`public`/`public(pkg)`) only
    pub fn vis(&self) -> Option<Vis> {
        self.modifiers.iter().find_map(|m| match m.kind {
            ModKind::Public(v) => Some(v),
            _ => None,
        })
    }
    /// spelled `async`?
    pub fn is_async(&self) -> bool {
        self.modifiers
            .iter()
            .any(|m| matches!(m.kind, ModKind::Async))
    }
}

/// the method slot — a method or an ErrorNode in its place
#[derive(Clone, Copy, Debug)]
pub enum MethodRef {
    Method(Handle<MethodDeclNode>),
    Error(Handle<ErrorNode>),
}

impl MethodRef {
    /// the universal address — the tree index's walk currency
    pub fn any(self) -> AnyHandle {
        crate::slot_any!(self, MethodRef::Method, MethodRef::Error)
    }
    /// the slot's structural children — each variant's node hands the
    /// walk its own declaration
    pub fn children(self, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        crate::slot_children!(self, ast, visit, MethodRef::Method, MethodRef::Error)
    }
    pub fn span(self, ctx: &crate::Ast) -> Span {
        match self {
            MethodRef::Method(h) => h.span(ctx),
            MethodRef::Error(h) => h.span(ctx),
        }
    }
}

slot_alloc!(MethodDeclNode, MethodRef::Method);

impl NodeChildren for MethodDeclNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        let d = h.get(ast);
        for &(_, t) in &d.bounds {
            visit(t.any());
        }
        for &p in &d.params {
            visit(p.any());
        }
        if let Some(r) = d.ret {
            visit(r.any());
        }
        if let Some(b) = d.body {
            visit(b.any());
        }
    }
}
