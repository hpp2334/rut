//! The if statement and the `else if` chain (`ElseBranch`).

use crate::ast::expr::BlockNode;
use crate::ast::expr::ExprRef;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::plain_alloc;

#[derive(Clone, Debug)]
pub struct IfNode {
    pub span: Span,
    pub cond: ExprRef,
    pub then: Handle<BlockNode>,
    pub els: Option<ElseBranch>,
}

/// `else if` chains re-enter the if statement; plain `else` is a block
#[derive(Clone, Copy, Debug)]
pub enum ElseBranch {
    If(Handle<IfNode>),
    Block(Handle<BlockNode>),
}

impl ElseBranch {
    /// the universal address — the tree index's walk currency
    pub fn any(self) -> AnyHandle {
        crate::slot_any!(self, ElseBranch::If, ElseBranch::Block)
    }
    /// the slot's structural children — each variant's node hands the
    /// walk its own declaration
    pub fn children(self, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        crate::slot_children!(self, ast, visit, ElseBranch::If, ElseBranch::Block)
    }
}

plain_alloc!(IfNode);

impl NodeChildren for IfNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        let d = h.get(ast);
        visit(d.cond.any());
        visit(d.then.any());
        if let Some(e) = d.els {
            visit(e.any());
        }
    }
}
