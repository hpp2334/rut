//! The root module — the tree's door. A module is a FILE (the
//! file-is-the-module law): nothing declares one.

use super::ItemRef;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::plain_alloc;

/// the root module — the tree's door (`ast.root()`). No name, no doc:
/// it is the container, not a declaration.
#[derive(Clone, Debug)]
pub struct ModuleNode {
    pub span: Span,
    pub items: Vec<ItemRef>,
}

plain_alloc!(ModuleNode);

impl NodeChildren for ModuleNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        for &i in &h.get(ast).items {
            visit(i.any());
        }
    }
}
