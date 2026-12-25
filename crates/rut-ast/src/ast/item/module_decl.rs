//! Module declarations: the root module — the tree's door. A module
//! is a FILE (the file-is-the-module law): nothing declares one, so
//! the old `mod NAME;` decl node is gone.

use crate::ast::item::ItemRef;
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
