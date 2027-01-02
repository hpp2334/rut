//! `let`/`const` — the binding statement, tuple destructuring
//! included; `is_const` is the head keyword's shallow opt-out.

use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::ty::TyRef;
use crate::lexer::span::Span;
use crate::StmtRef;
use crate::{slot_alloc, Name};

#[derive(Clone, Debug)]
pub struct LetStmtNode {
    pub span: Span,
    /// the head spelled `const` — a shallow opt-out: reassignment of
    /// the binding itself errors, writes through it (`x.f = ..`) are
    /// allowed
    pub is_const: bool,
    pub name: Name,
    /// `let (a, b) = ..` — tuple destructuring: each member's name +
    /// its own token span (`name` is names\[0]; the per-member spans
    /// are the bindings pass's decl targets — no token recovery)
    pub destructure: Option<Vec<Name>>,
    pub ty: Option<TyRef>,
    pub init: crate::ast::expr::ExprRef,
}

slot_alloc!(LetStmtNode, StmtRef::Let);

impl NodeChildren for LetStmtNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        let d = h.get(ast);
        if let Some(t) = d.ty {
            visit(t.any());
        }
        visit(d.init.any());
    }
}
