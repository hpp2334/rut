//! Items and the item slot. One struct per kind; data (span, name,
//! doc) directly inside (D1); `ItemRef` is the small tagged-handle
//! walk surface with its `Error` variant (D2).

mod class;
mod const_decl;
mod enum_decl;
mod func;
mod impl_block;
mod import;
mod module_decl;
mod type_alias;

pub use class::{
    item_ambient, item_is_async, item_linkage, item_vis, ClassNode, FieldDeclNode, FieldRef,
    InterfaceNode, Linkage, MethodDeclNode, MethodRef, ModKind, ModifierNode, PrimitiveNode,
    StructNode,
};
pub use const_decl::ModuleConstNode;
pub use enum_decl::{EnumMemberNode, EnumNode, MemberRef};
pub use func::{FnNode, ParamNode, ParamRef, SelfParamNode};
pub use impl_block::ImplNode;
pub use import::UseNode;
pub use module_decl::{ModDeclNode, ModuleNode};
pub use type_alias::AliasNode;

use crate::ast::error::ErrorNode;
use crate::ast::handle::{AnyHandle, Handle};
use rut_lexer::span::Span;

/// the item walk surface — a tagged handle per kind + the recovery
/// slot. Dispatch once, then hold a typed handle.
#[derive(Clone, Copy, Debug)]
pub enum ItemRef {
    Module(Handle<ModuleNode>),
    ModDecl(Handle<ModDeclNode>),
    Use(Handle<UseNode>),
    Alias(Handle<AliasNode>),
    ModuleConst(Handle<ModuleConstNode>),
    Enum(Handle<EnumNode>),
    Struct(Handle<StructNode>),
    Class(Handle<ClassNode>),
    Interface(Handle<InterfaceNode>),
    Impl(Handle<ImplNode>),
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
            ItemRef::ModDecl,
            ItemRef::Use,
            ItemRef::Alias,
            ItemRef::ModuleConst,
            ItemRef::Enum,
            ItemRef::Struct,
            ItemRef::Class,
            ItemRef::Interface,
            ItemRef::Impl,
            ItemRef::Fn,
            ItemRef::Primitive,
            ItemRef::Error,
        )
    }
    pub fn is_error(self) -> bool {
        matches!(self, ItemRef::Error(_))
    }
    // checked narrowing — the `as_xxx` law (D5)
    pub fn as_module(self) -> Option<Handle<ModuleNode>> {
        match self {
            ItemRef::Module(h) => Some(h),
            _ => None,
        }
    }
    pub fn as_mod_decl(self) -> Option<Handle<ModDeclNode>> {
        match self {
            ItemRef::ModDecl(h) => Some(h),
            _ => None,
        }
    }
    pub fn as_use(self) -> Option<Handle<UseNode>> {
        match self {
            ItemRef::Use(h) => Some(h),
            _ => None,
        }
    }
    pub fn as_alias(self) -> Option<Handle<AliasNode>> {
        match self {
            ItemRef::Alias(h) => Some(h),
            _ => None,
        }
    }
    pub fn as_module_const(self) -> Option<Handle<ModuleConstNode>> {
        match self {
            ItemRef::ModuleConst(h) => Some(h),
            _ => None,
        }
    }
    pub fn as_enum(self) -> Option<Handle<EnumNode>> {
        match self {
            ItemRef::Enum(h) => Some(h),
            _ => None,
        }
    }
    pub fn as_struct(self) -> Option<Handle<StructNode>> {
        match self {
            ItemRef::Struct(h) => Some(h),
            _ => None,
        }
    }
    pub fn as_class(self) -> Option<Handle<ClassNode>> {
        match self {
            ItemRef::Class(h) => Some(h),
            _ => None,
        }
    }
    pub fn as_interface(self) -> Option<Handle<InterfaceNode>> {
        match self {
            ItemRef::Interface(h) => Some(h),
            _ => None,
        }
    }
    pub fn as_impl(self) -> Option<Handle<ImplNode>> {
        match self {
            ItemRef::Impl(h) => Some(h),
            _ => None,
        }
    }
    pub fn as_fn(self) -> Option<Handle<FnNode>> {
        match self {
            ItemRef::Fn(h) => Some(h),
            _ => None,
        }
    }
    pub fn as_primitive(self) -> Option<Handle<PrimitiveNode>> {
        match self {
            ItemRef::Primitive(h) => Some(h),
            _ => None,
        }
    }
    /// the universal address — the tree index's walk currency
    pub fn any(self) -> AnyHandle {
        crate::slot_any!(
            self,
            ItemRef::Module,
            ItemRef::ModDecl,
            ItemRef::Use,
            ItemRef::Alias,
            ItemRef::ModuleConst,
            ItemRef::Enum,
            ItemRef::Struct,
            ItemRef::Class,
            ItemRef::Interface,
            ItemRef::Impl,
            ItemRef::Fn,
            ItemRef::Primitive,
            ItemRef::Error,
        )
    }
}

/// module-item visibility — `pub` scopes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vis {
    /// `pub` — usable from anywhere
    Pub,
    /// `pub(super)` — the parent module's subtree
    Super,
    /// `pub(pkg)` — package-wide, no further
    Pkg,
    /// unannotated module items **and members** — module-private
    /// (the default; the `pub(self)` spelling is gone)
    Self_,
}

impl Handle<ModuleNode> {
    /// the module's items — the most-walked list in the tree
    pub fn items(self, ctx: &crate::Ast) -> &[ItemRef] {
        &self.get(ctx).items
    }
}
