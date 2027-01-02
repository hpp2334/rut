//! Items and the item slot. One struct per kind; data (span, name,
//! doc) directly inside; `ItemRef` is the small tagged-handle walk
//! surface with its `Error` variant. Each kind is the file named for
//! it beside this surface.

mod alias;
mod const_;
mod enum_;
mod field;
mod function;
mod import;
mod interface;
mod method;
mod modifier;
mod module;
mod param;
mod primitive;
mod struct_;

pub use alias::AliasNode;
pub use const_::ModuleConstNode;
pub use enum_::{EnumMemberNode, EnumNode, MemberRef};
pub use field::{FieldDeclNode, FieldRef};
pub use function::FnNode;
pub use import::{ImportClause, ImportName, ImportNode, Specifier};
pub use interface::InterfaceNode;
pub use method::{MethodDeclNode, MethodRef};
pub use modifier::{item_is_async, item_linkage, item_vis, Linkage, ModKind, ModifierNode, Vis};
pub use module::ModuleNode;
pub use param::{ParamNode, ParamRef, SelfParamNode};
pub use primitive::PrimitiveNode;
pub use struct_::StructNode;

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
    /// the slot's structural children — each variant's node hands the
    /// walk its own declaration
    pub fn children(self, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        crate::slot_children!(
            self,
            ast,
            visit,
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

impl Handle<ModuleNode> {
    /// the module's items — the most-walked list in the tree
    pub fn items(self, ctx: &crate::Ast) -> &[ItemRef] {
        &self.get(ctx).items
    }
}
