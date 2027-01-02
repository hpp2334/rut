//! `when ( expr ) { arms }` as a statement — the arms are the
//! expression side's shared `WhenArmNode`s.

use crate::ast::expr::ExprRef;
use crate::ast::expr::WhenArmNode;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;
use crate::StmtRef;

/// `when ( expr ) { arms }` as a statement
#[derive(Clone, Debug)]
pub struct WhenStmtNode {
    pub span: Span,
    pub scrut: ExprRef,
    pub arms: Vec<Handle<WhenArmNode>>,
}

slot_alloc!(WhenStmtNode, StmtRef::When);

impl NodeChildren for WhenStmtNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        let d = h.get(ast);
        visit(d.scrut.any());
        for &a in &d.arms {
            visit(a.any());
        }
    }
}
