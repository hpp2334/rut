//! `::`-separated value paths, possibly with generic arguments.

use super::ExprRef;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::path::PathSeg;
use crate::lexer::span::Span;
use crate::slot_alloc;

/// `::`-separated path, possibly with generic args on any segment:
/// `primes`, `Color::Red`, `Vec::from`, `MyMap::<K, V>::new`. Dotted
/// access is a `FieldNode` and never a `PathNode`; interpolation
/// references have empty generics and no `.`/call/index access.
#[derive(Clone, Debug)]
pub struct PathNode {
    pub span: Span,
    pub segs: Vec<PathSeg>,
}

slot_alloc!(PathNode, ExprRef::Path);

impl NodeChildren for PathNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        for seg in &h.get(ast).segs {
            for &t in &seg.generics {
                visit(t.any());
            }
        }
    }
}
