//! Free functions and the parameter vocabulary shared by fns,
//! methods, and lambdas. Param lists are SLOTS: a broken parameter is
//! a `ParamRef::Error` beside the survivors — the fn allocates anyway
//! (the recovery ladder's PART tier).

use crate::ast::doc::DocData;
use crate::ast::error::ErrorNode;
use crate::ast::expr::BlockNode;
use crate::ast::handle::{AnyHandle, Handle};
use crate::ast::item::class::{
    item_ambient, item_is_async, item_linkage, item_vis, Linkage, ModKind, ModifierNode,
};
use crate::ast::item::{ItemRef, Vis};
use crate::ast::ty::TyRef;
use crate::slot_alloc;
use crate::Name;
use rut_core::IdentId;
use rut_lexer::span::Span;

/// `pub(..)? async? entry? fn Name<..>(params) -> T { body }` — or
/// the crossing signatures (`host fn f(..);` / `builtin fn f(..);`):
/// one node per kind; the linkage rides the modifier chain and the
/// parse mode gates the body (Decl mode spells `;` — `body: None`).
#[derive(Clone, Debug)]
pub struct FnNode {
    /// starts at the item's FIRST token — the leading modifier when
    /// one is spelled, `fn` otherwise
    pub span: Span,
    /// the modifier chain in source order — `vis()`/`is_async()`/
    /// `entry()`/`linkage()` derive from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub generics: Vec<IdentId>,
    /// inline admission-only bounds (`fn f<T requires A | B>(..)`)
    pub bounds: Vec<(IdentId, TyRef)>,
    pub params: Vec<ParamRef>,
    pub ret: Option<TyRef>,
    /// `None` for the bodiless signatures (Decl mode's `fn f(..);`,
    /// the crossing rows) — the parse mode gates the body
    pub body: Option<Handle<BlockNode>>,
    /// did the body's block eat its own `}`? `false` when the parse
    /// closed the body at EOF — the fn is still open (the edit lane's
    /// survivor rule asks exactly this); `true` for the bodiless
    /// signature (the `;` closed it) and the synthesized bodiless
    /// fn of an EOF-truncated body
    pub closed: bool,
    pub doc: DocData,
}

impl FnNode {
    /// the spelled item visibility — `Vis::Self_` when unannotated
    pub fn vis(&self) -> Vis {
        item_vis(&self.modifiers)
    }
    /// spelled `async`?
    pub fn is_async(&self) -> bool {
        item_is_async(&self.modifiers)
    }
    /// spelled `entry`? — the host-callable surface
    pub fn entry(&self) -> bool {
        self.modifiers
            .iter()
            .any(|m| matches!(m.kind, ModKind::Entry))
    }
    /// the spelled linkage — `Plain` / `Host` (`host fn`) /
    /// `Builtin { ambient }` (`builtin fn`)
    pub fn linkage(&self) -> Linkage {
        item_linkage(&self.modifiers)
    }
    /// `prelude builtin` (ambient) — binds without `use`
    pub fn ambient(&self) -> bool {
        item_ambient(&self.modifiers)
    }
}

/// name: ty — or a type-less lambda param `(x)`; params are mutable by
/// default, no const params in v1
#[derive(Clone, Debug)]
pub struct ParamNode {
    pub span: Span,
    pub name: Name,
    pub ty: Option<TyRef>,
}

/// `self`
#[derive(Clone, Debug)]
pub struct SelfParamNode {
    pub span: Span,
}

/// the parameter slot — Param, SelfParam, or an ErrorNode in place
#[derive(Clone, Copy, Debug)]
pub enum ParamRef {
    Param(Handle<ParamNode>),
    SelfParam(Handle<SelfParamNode>),
    Error(Handle<ErrorNode>),
}

impl ParamRef {
    /// the universal address — the tree index's walk currency
    pub fn any(self) -> AnyHandle {
        crate::slot_any!(self, ParamRef::Param, ParamRef::SelfParam, ParamRef::Error)
    }
    pub fn span(self, ctx: &crate::Ast) -> Span {
        match self {
            ParamRef::Param(h) => h.span(ctx),
            ParamRef::SelfParam(h) => h.span(ctx),
            ParamRef::Error(h) => h.span(ctx),
        }
    }
    pub fn is_error(self) -> bool {
        matches!(self, ParamRef::Error(_))
    }
    pub fn as_param(self) -> Option<Handle<ParamNode>> {
        match self {
            ParamRef::Param(h) => Some(h),
            _ => None,
        }
    }
    pub fn as_self_param(self) -> Option<Handle<SelfParamNode>> {
        match self {
            ParamRef::SelfParam(h) => Some(h),
            _ => None,
        }
    }
}

slot_alloc!(ParamNode, ParamRef::Param);
slot_alloc!(SelfParamNode, ParamRef::SelfParam);
slot_alloc!(FnNode, ItemRef::Fn);
