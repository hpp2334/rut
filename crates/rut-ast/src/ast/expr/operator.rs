//! Operators: unary/binary/assignment. `UnOp`/`BinOp` are small DATA
//! enums — payload, not node identity.

use super::{expr_children, ExprRef};
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;

#[derive(Clone, Debug)]
pub struct UnaryNode {
    pub span: Span,
    pub op: UnOp,
    pub expr: ExprRef,
}

#[derive(Clone, Debug)]
pub struct BinaryNode {
    pub span: Span,
    pub op: BinOp,
    pub lhs: ExprRef,
    pub rhs: ExprRef,
}

/// `target = v` / `target op= v`
#[derive(Clone, Debug)]
pub struct AssignNode {
    pub span: Span,
    pub op: Option<BinOp>,
    pub target: ExprRef,
    pub value: ExprRef,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    And,
    Or, // logical short-circuit
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

slot_alloc!(UnaryNode, ExprRef::Unary);
slot_alloc!(BinaryNode, ExprRef::Binary);
slot_alloc!(AssignNode, ExprRef::Assign);

impl NodeChildren for UnaryNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        expr_children(ast, ExprRef::Unary(h), &mut |c| visit(c.any()));
    }
}

impl NodeChildren for BinaryNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        expr_children(ast, ExprRef::Binary(h), &mut |c| visit(c.any()));
    }
}

impl NodeChildren for AssignNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        expr_children(ast, ExprRef::Assign(h), &mut |c| visit(c.any()));
    }
}
