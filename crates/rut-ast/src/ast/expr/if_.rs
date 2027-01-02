//! The if EXPRESSION — `else if` chains hold if-STATEMENT handles,
//! exactly like the statement form.

use super::{BlockNode, ExprRef};
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::stmt::ElseBranch;
use crate::lexer::span::Span;
use crate::slot_alloc;

/// `if (cond) { then } else { els }` as an EXPRESSION (`else if`
/// chains hold if-STATEMENT handles, exactly like the statement form)
#[derive(Clone, Debug)]
pub struct IfExprNode {
    pub span: Span,
    pub cond: ExprRef,
    pub then: Handle<BlockNode>,
    pub els: Option<ElseBranch>,
}

slot_alloc!(IfExprNode, ExprRef::If);

impl NodeChildren for IfExprNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        let d = h.get(ast);
        visit(d.cond.any());
        visit(d.then.any());
        if let Some(e) = d.els {
            visit(e.any());
        }
    }
}
