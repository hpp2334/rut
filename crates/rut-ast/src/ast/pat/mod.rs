//! Patterns and the pattern slot (literal/path forms). Each kind is
//! the file named for it beside this surface.

mod lit;
mod path;
mod wild;

pub use lit::PatLitNode;
pub use path::PatPathNode;
pub use wild::{PatElseNode, PatWildNode};

use crate::ast::error::ErrorNode;
use crate::ast::handle::{AnyHandle, Handle};
use crate::lexer::span::Span;

#[derive(Clone, Copy, Debug)]
pub enum PatRef {
    Lit(Handle<PatLitNode>),
    Path(Handle<PatPathNode>),
    Wild(Handle<PatWildNode>),
    Else(Handle<PatElseNode>),
    Error(Handle<ErrorNode>),
}

impl PatRef {
    pub fn span(self, ctx: &crate::Ast) -> Span {
        crate::slot_span!(
            self,
            ctx,
            PatRef::Lit,
            PatRef::Path,
            PatRef::Wild,
            PatRef::Else,
            PatRef::Error,
        )
    }
    /// the universal address — the tree index's walk currency
    pub fn any(self) -> AnyHandle {
        crate::slot_any!(
            self,
            PatRef::Lit,
            PatRef::Path,
            PatRef::Wild,
            PatRef::Else,
            PatRef::Error,
        )
    }
    /// the slot's structural children — each variant's node hands the
    /// walk its own declaration
    pub fn children(self, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        crate::slot_children!(
            self,
            ast,
            visit,
            PatRef::Lit,
            PatRef::Path,
            PatRef::Wild,
            PatRef::Else,
            PatRef::Error,
        )
    }
}
