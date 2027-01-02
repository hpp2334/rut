//! Types and the type slot. `TypeKind`-era names carry the `Ty` prefix
//! (the compiler's type-table kind owns `TyKind`). Each type kind is
//! the file named for it beside this surface.

mod array;
mod fn_;
mod opt;
mod path;
mod tuple;
mod union;

pub use array::TyArrayNode;
pub use fn_::TyFnNode;
pub use opt::TyOptNode;
pub use path::{SelfTyNode, TyPathNode};
pub use tuple::TyTupleNode;
pub use union::TyUnionNode;

use crate::ast::error::ErrorNode;
use crate::ast::handle::{AnyHandle, Handle};
use crate::lexer::span::Span;

#[derive(Clone, Copy, Debug)]
pub enum TyRef {
    Path(Handle<TyPathNode>),
    Self_(Handle<SelfTyNode>),
    Fn(Handle<TyFnNode>),
    Opt(Handle<TyOptNode>),
    Array(Handle<TyArrayNode>),
    Tuple(Handle<TyTupleNode>),
    Union(Handle<TyUnionNode>),
    Error(Handle<ErrorNode>),
}

impl TyRef {
    pub fn span(self, ctx: &crate::Ast) -> Span {
        crate::slot_span!(
            self,
            ctx,
            TyRef::Path,
            TyRef::Self_,
            TyRef::Fn,
            TyRef::Opt,
            TyRef::Array,
            TyRef::Tuple,
            TyRef::Union,
            TyRef::Error,
        )
    }
    /// the universal address — the tree index's walk currency
    pub fn any(self) -> AnyHandle {
        crate::slot_any!(
            self,
            TyRef::Path,
            TyRef::Self_,
            TyRef::Fn,
            TyRef::Opt,
            TyRef::Array,
            TyRef::Tuple,
            TyRef::Union,
            TyRef::Error,
        )
    }
    /// the `Self` type spelling — the enclosing type's own name (the
    /// tree-driven kind; no text comparison downstream)
    pub fn is_self(self) -> bool {
        matches!(self, TyRef::Self_(_))
    }
    /// the slot's structural children — each variant's node hands the
    /// walk its own declaration
    pub fn children(self, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        crate::slot_children!(
            self,
            ast,
            visit,
            TyRef::Path,
            TyRef::Self_,
            TyRef::Fn,
            TyRef::Opt,
            TyRef::Array,
            TyRef::Tuple,
            TyRef::Union,
            TyRef::Error,
        )
    }
}
