//! Statements and the statement slot. `ExprStmt` is folded: a bare
//! expression statement is `StmtRef::Expr(ExprRef)` — the slot embeds
//! the expr slot (whose `Error` variant is the broken-stmt recovery).
//! Each statement kind is the file named for it beside this surface.

mod if_;
mod jump;
mod let_;
mod loop_;
mod when;

pub use if_::{ElseBranch, IfNode};
pub use jump::{BreakNode, ContinueNode, ReturnNode};
pub use let_::LetStmtNode;
pub use loop_::{ForCNode, ForOfNode, WhileNode};
pub use when::WhenStmtNode;

use crate::ast::error::ErrorNode;
use crate::ast::expr::ExprRef;
use crate::ast::handle::{AnyHandle, Handle};
use crate::lexer::span::Span;

/// the statement walk surface
#[derive(Clone, Copy, Debug)]
pub enum StmtRef {
    Let(Handle<LetStmtNode>),
    If(Handle<IfNode>),
    While(Handle<WhileNode>),
    ForOf(Handle<ForOfNode>),
    ForC(Handle<ForCNode>),
    Return(Handle<ReturnNode>),
    Break(Handle<BreakNode>),
    Continue(Handle<ContinueNode>),
    When(Handle<WhenStmtNode>),
    /// a bare expression statement — the expr slot embedded directly
    Expr(ExprRef),
    Error(Handle<ErrorNode>),
}

impl StmtRef {
    pub fn span(self, ctx: &crate::Ast) -> Span {
        crate::slot_span!(
            self,
            ctx,
            StmtRef::Let,
            StmtRef::If,
            StmtRef::While,
            StmtRef::ForOf,
            StmtRef::ForC,
            StmtRef::Return,
            StmtRef::Break,
            StmtRef::Continue,
            StmtRef::When,
            StmtRef::Error,
            StmtRef::Expr,
        ) // the Expr arm binds an ExprRef — which has the same
          // `span(ctx)` shape, so one macro covers both
    }
    /// the universal address — the tree index's walk currency
    pub fn any(self) -> AnyHandle {
        crate::slot_any!(
            self,
            StmtRef::Let,
            StmtRef::If,
            StmtRef::While,
            StmtRef::ForOf,
            StmtRef::ForC,
            StmtRef::Return,
            StmtRef::Break,
            StmtRef::Continue,
            StmtRef::When,
            StmtRef::Error,
            StmtRef::Expr,
        )
    }
    /// the slot's structural children — each variant's node hands the
    /// walk its own declaration (the bare expression statement rides
    /// the expr slot's own method)
    pub fn children(self, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        crate::slot_children!(
            self,
            ast,
            visit,
            StmtRef::Let,
            StmtRef::If,
            StmtRef::While,
            StmtRef::ForOf,
            StmtRef::ForC,
            StmtRef::Return,
            StmtRef::Break,
            StmtRef::Continue,
            StmtRef::When,
            StmtRef::Error,
            StmtRef::Expr,
        )
    }
}
