//! Block expressions — fn/loop/if bodies, block arms/lambda bodies.

use super::{expr_children, ExprRef};
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::stmt::StmtRef;
use crate::lexer::span::Span;
use crate::plain_alloc;

/// block expression — fn bodies, loop bodies, block arms/lambda bodies.
/// Rust-style tail value: the last statement WITHOUT `;` is the
/// block's value; `None` ⇒ nil.
#[derive(Clone, Debug)]
pub struct BlockNode {
    pub span: Span,
    /// did the frame eat the block's own `}`? `false` when the parse
    /// closed the block at EOF (the construct is still open) or never
    /// received its `{` — the completeness query's absence rule for
    /// the brace, the same rung as a call without its `)`
    pub closed: bool,
    pub stmts: Vec<StmtRef>,
    pub tail: Option<ExprRef>,
}

plain_alloc!(BlockNode);

impl NodeChildren for BlockNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        for s in &h.get(ast).stmts {
            visit(s.any());
        }
        expr_children(ast, ExprRef::Block(h), &mut |c| visit(c.any()));
    }
}
