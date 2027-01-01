//! Items and the item slot. One struct per kind; data (span, name,
//! doc) directly inside (D1); `ItemRef` is the small tagged-handle
//! walk surface with its `Error` variant (D2).

mod const_decl;
mod enum_decl;
mod func;
mod import;
mod module_decl;
mod record;
mod type_alias;

pub use const_decl::ModuleConstNode;
pub use enum_decl::{EnumMemberNode, EnumNode, MemberRef};
pub use func::{FnNode, ParamNode, ParamRef, SelfParamNode};
pub use import::{ImportClause, ImportName, ImportNode, Specifier};
pub use module_decl::ModuleNode;
pub use record::{
    item_is_async, item_linkage, item_vis, FieldDeclNode, FieldRef, InterfaceNode, Linkage,
    MethodDeclNode, MethodRef, ModKind, ModifierNode, PrimitiveNode, StructNode,
};
pub use type_alias::AliasNode;

use crate::ast::error::ErrorNode;
use crate::ast::handle::{AnyHandle, Handle};
use crate::lexer::span::Span;

/// the item walk surface — a tagged handle per kind + the recovery
/// slot. Dispatch once, then hold a typed handle.
#[derive(Clone, Copy, Debug)]
pub enum ItemRef {
    Module(Handle<ModuleNode>),
    Import(Handle<ImportNode>),
    Alias(Handle<AliasNode>),
    ModuleConst(Handle<ModuleConstNode>),
    Enum(Handle<EnumNode>),
    Struct(Handle<StructNode>),
    Interface(Handle<InterfaceNode>),
    Fn(Handle<FnNode>),
    Primitive(Handle<PrimitiveNode>),
    Error(Handle<ErrorNode>),
}

impl ItemRef {
    pub fn span(self, ctx: &crate::Ast) -> Span {
        crate::slot_span!(
            self,
            ctx,
            ItemRef::Module,
            ItemRef::Import,
            ItemRef::Alias,
            ItemRef::ModuleConst,
            ItemRef::Enum,
            ItemRef::Struct,
            ItemRef::Interface,
            ItemRef::Fn,
            ItemRef::Primitive,
            ItemRef::Error,
        )
    }
    /// the universal address — the tree index's walk currency
    pub fn any(self) -> AnyHandle {
        crate::slot_any!(
            self,
            ItemRef::Module,
            ItemRef::Import,
            ItemRef::Alias,
            ItemRef::ModuleConst,
            ItemRef::Enum,
            ItemRef::Struct,
            ItemRef::Interface,
            ItemRef::Fn,
            ItemRef::Primitive,
            ItemRef::Error,
        )
    }
}

/// module-item visibility — the three flat tiers
/// (`export`/`public` spellings; members keep the member dial)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vis {
    /// `export` (an item) / `public` (a member) — crosses packages
    Pub,
    /// `export(pkg)` / `public(pkg)` — package-wide, no further
    Pkg,
    /// unannotated module items **and members** — file-private
    /// (the default)
    Self_,
}

impl Handle<ModuleNode> {
    /// the module's items — the most-walked list in the tree
    pub fn items(self, ctx: &crate::Ast) -> &[ItemRef] {
        &self.get(ctx).items
    }
}
