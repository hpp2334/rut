//! The loop statements — `while`, `for (.. of ..)`, and the for-c
//! header form.

use crate::ast::expr::BlockNode;
use crate::ast::expr::ExprRef;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::StmtRef;
use crate::{slot_alloc, Name};

#[derive(Clone, Debug)]
pub struct WhileNode {
    pub span: Span,
    pub cond: ExprRef,
    pub body: Handle<BlockNode>,
}

#[derive(Clone, Debug)]
pub struct ForOfNode {
    pub span: Span,
    pub var: Name,
    /// `for (const (a, b) of ..)` — tuple destructuring: the full name
    /// list (the first name included, which is also `var`), the
    /// `LetStmtNode` shape
    pub destructure: Option<Vec<Name>>,
    /// the header spelled `const` — a fresh per-iteration binding that
    /// the body may not reassign
    pub is_const: bool,
    pub iter: ExprRef,
    pub body: Handle<BlockNode>,
}

#[derive(Clone, Debug)]
pub struct ForCNode {
    pub span: Span,
    pub var: Name,
    /// `const` in a for-c header is refused at parse (the induction
    /// variable is genuinely reassigned) — there is no flag to carry
    pub init: ExprRef,
    pub cond: ExprRef,
    pub update: ExprRef,
    pub body: Handle<BlockNode>,
}

slot_alloc!(WhileNode, StmtRef::While);
slot_alloc!(ForOfNode, StmtRef::ForOf);
slot_alloc!(ForCNode, StmtRef::ForC);

impl NodeChildren for WhileNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        let d = h.get(ast);
        visit(d.cond.any());
        visit(d.body.any());
    }
}

impl NodeChildren for ForOfNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        let d = h.get(ast);
        visit(d.iter.any());
        visit(d.body.any());
    }
}

impl NodeChildren for ForCNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        let d = h.get(ast);
        visit(d.init.any());
        visit(d.cond.any());
        visit(d.update.any());
        visit(d.body.any());
    }
}
