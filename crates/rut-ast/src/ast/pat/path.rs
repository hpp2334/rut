//! Enum-member path patterns — `Color.Red`.

use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::path::PathSeg;
use crate::lexer::span::Span;
use crate::slot_alloc;
use crate::PatRef;

/// enum-member path: `Color.Red`
#[derive(Clone, Debug)]
pub struct PatPathNode {
    pub span: Span,
    pub segs: Vec<PathSeg>,
}

slot_alloc!(PatPathNode, PatRef::Path);

impl NodeChildren for PatPathNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        for seg in &h.get(ast).segs {
            for &t in &seg.generics {
                visit(t.any());
            }
        }
    }
}
