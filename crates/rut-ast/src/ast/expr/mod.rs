//! Expressions and the expression slot. `BlockNode` is an expression
//! (fn/loop/if bodies, block arms); the slot enum and the one child
//! walk (`expr_children`) are this surface's; every node kind is the
//! file named for it beside this one.

mod array;
mod assert;
mod async_;
mod block;
mod call;
mod cast;
mod field;
mod fstring;
mod if_;
mod index;
mod lambda;
mod literal;
mod method;
mod operator;
mod path;
mod record;
mod repeat;
mod self_;
mod tuple;
mod typeid;
mod when;

pub use array::ArrayLitNode;
pub use assert::AssertNode;
pub use async_::{AsyncBlockNode, AwaitNode};
pub use block::BlockNode;
pub use call::CallNode;
pub use cast::CastNode;
pub use field::FieldNode;
pub use fstring::{FPartAst, FStrNode, InterpolationExpr, InterpolationRef};
pub use if_::IfExprNode;
pub use index::IndexNode;
pub use lambda::LambdaNode;
pub use literal::{Lit, LitNode};
pub use method::MethodNode;
pub use operator::{AssignNode, BinOp, BinaryNode, UnOp, UnaryNode};
pub use path::PathNode;
pub use record::{FieldInit, RecordLitNode};
pub use repeat::ArrayRepeatNode;
pub use self_::SelfNode;
pub use tuple::TupleNode;
pub use typeid::TypeidNode;
pub use when::{WhenArmNode, WhenExprNode};

use crate::ast::error::ErrorNode;
use crate::ast::handle::{AnyHandle, Handle};
use crate::ast::stmt::ElseBranch;
use crate::lexer::span::Span;

/// the expression walk surface — a tagged handle per kind + the
/// recovery slot (an ErrorNode may occupy any expr position).
#[derive(Clone, Copy, Debug)]
pub enum ExprRef {
    Block(Handle<BlockNode>),
    Lit(Handle<LitNode>),
    Path(Handle<PathNode>),
    Self_(Handle<SelfNode>),
    Call(Handle<CallNode>),
    Method(Handle<MethodNode>),
    Field(Handle<FieldNode>),
    Index(Handle<IndexNode>),
    Assert(Handle<AssertNode>),
    Unary(Handle<UnaryNode>),
    Binary(Handle<BinaryNode>),
    Assign(Handle<AssignNode>),
    Lambda(Handle<LambdaNode>),
    FStr(Handle<FStrNode>),
    Record(Handle<RecordLitNode>),
    Tuple(Handle<TupleNode>),
    ArrayLit(Handle<ArrayLitNode>),
    ArrayRepeat(Handle<ArrayRepeatNode>),
    WhenExpr(Handle<WhenExprNode>),
    If(Handle<IfExprNode>),
    Await(Handle<AwaitNode>),
    AsyncBlock(Handle<AsyncBlockNode>),
    Typeid(Handle<TypeidNode>),
    Cast(Handle<CastNode>),
    Error(Handle<ErrorNode>),
}

impl ExprRef {
    pub fn span(self, ctx: &crate::Ast) -> Span {
        crate::slot_span!(
            self,
            ctx,
            ExprRef::Block,
            ExprRef::Lit,
            ExprRef::Path,
            ExprRef::Self_,
            ExprRef::Call,
            ExprRef::Method,
            ExprRef::Field,
            ExprRef::Index,
            ExprRef::Assert,
            ExprRef::Unary,
            ExprRef::Binary,
            ExprRef::Assign,
            ExprRef::Lambda,
            ExprRef::FStr,
            ExprRef::Record,
            ExprRef::Tuple,
            ExprRef::ArrayLit,
            ExprRef::ArrayRepeat,
            ExprRef::WhenExpr,
            ExprRef::If,
            ExprRef::Await,
            ExprRef::AsyncBlock,
            ExprRef::Typeid,
            ExprRef::Cast,
            ExprRef::Error,
        )
    }
    /// the universal address — the tree index's walk currency
    pub fn any(self) -> AnyHandle {
        crate::slot_any!(
            self,
            ExprRef::Block,
            ExprRef::Lit,
            ExprRef::Path,
            ExprRef::Self_,
            ExprRef::Call,
            ExprRef::Method,
            ExprRef::Field,
            ExprRef::Index,
            ExprRef::Assert,
            ExprRef::Unary,
            ExprRef::Binary,
            ExprRef::Assign,
            ExprRef::Lambda,
            ExprRef::FStr,
            ExprRef::Record,
            ExprRef::Tuple,
            ExprRef::ArrayLit,
            ExprRef::ArrayRepeat,
            ExprRef::WhenExpr,
            ExprRef::If,
            ExprRef::Await,
            ExprRef::AsyncBlock,
            ExprRef::Typeid,
            ExprRef::Cast,
            ExprRef::Error,
        )
    }
    pub fn as_block(self) -> Option<Handle<BlockNode>> {
        match self {
            ExprRef::Block(h) => Some(h),
            _ => None,
        }
    }
    /// the slot's structural children — each variant's node hands the
    /// walk its own declaration (the one expression child-walk's slot
    /// face)
    pub fn children(self, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        crate::slot_children!(
            self,
            ast,
            visit,
            ExprRef::Block,
            ExprRef::Lit,
            ExprRef::Path,
            ExprRef::Self_,
            ExprRef::Call,
            ExprRef::Method,
            ExprRef::Field,
            ExprRef::Index,
            ExprRef::Assert,
            ExprRef::Unary,
            ExprRef::Binary,
            ExprRef::Assign,
            ExprRef::Lambda,
            ExprRef::FStr,
            ExprRef::Record,
            ExprRef::Tuple,
            ExprRef::ArrayLit,
            ExprRef::ArrayRepeat,
            ExprRef::WhenExpr,
            ExprRef::If,
            ExprRef::Await,
            ExprRef::AsyncBlock,
            ExprRef::Typeid,
            ExprRef::Cast,
            ExprRef::Error,
        )
    }
}

/// direct expression children — the one expression child-walk
/// enumeration. Exhaustive over every `ExprRef` variant (no wildcard):
/// the scope walk, the tree index's expression edges, and name
/// classification all recurse through this door, visiting each child in
/// source order. `FStr` yields each interpolation's target
/// (`Path`/`Self_`/`Error`); `Block` yields its tail and `Lambda` its
/// body.
pub fn expr_children(ast: &crate::Ast, e: ExprRef, visit: &mut impl FnMut(ExprRef)) {
    match e {
        ExprRef::Block(h) => {
            if let Some(tail) = h.get(ast).tail {
                visit(tail);
            }
        }
        ExprRef::Lit(_) | ExprRef::Path(_) | ExprRef::Self_(_) | ExprRef::Error(_) => {}
        ExprRef::Call(h) => {
            let d = h.get(ast);
            visit(d.callee);
            for &a in &d.args {
                visit(a);
            }
        }
        ExprRef::Method(h) => {
            let d = h.get(ast);
            visit(d.recv);
            for &a in &d.args {
                visit(a);
            }
        }
        ExprRef::Field(h) => visit(h.get(ast).recv),
        ExprRef::Index(h) => {
            let d = h.get(ast);
            visit(d.recv);
            visit(d.idx);
        }
        ExprRef::Assert(h) => visit(h.get(ast).expr),
        ExprRef::Unary(h) => visit(h.get(ast).expr),
        ExprRef::Binary(h) => {
            let d = h.get(ast);
            visit(d.lhs);
            visit(d.rhs);
        }
        ExprRef::Assign(h) => {
            let d = h.get(ast);
            visit(d.target);
            visit(d.value);
        }
        ExprRef::Lambda(h) => visit(h.get(ast).body),
        ExprRef::FStr(h) => {
            for part in &h.get(ast).parts {
                if let FPartAst::Interpolation(interp) = part {
                    match interp.get(ast).target {
                        InterpolationRef::Path(p) => visit(ExprRef::Path(p)),
                        InterpolationRef::Self_(s) => visit(ExprRef::Self_(s)),
                        InterpolationRef::Error(e) => visit(ExprRef::Error(e)),
                    }
                }
            }
        }
        ExprRef::Record(h) => {
            let d = h.get(ast);
            for fi in &d.fields {
                // a shorthand entry stores one expression in both slots;
                // every distinct key expression is a child before its value
                if fi.key.any() != fi.value.any() {
                    visit(fi.key);
                }
                visit(fi.value);
            }
        }
        ExprRef::Tuple(h) => {
            for &e in &h.get(ast).elems {
                visit(e);
            }
        }
        ExprRef::ArrayLit(h) => {
            for &e in &h.get(ast).elems {
                visit(e);
            }
        }
        ExprRef::ArrayRepeat(h) => {
            let d = h.get(ast);
            visit(d.value);
            visit(d.count);
        }
        ExprRef::WhenExpr(h) => {
            let d = h.get(ast);
            visit(d.scrut);
            for a in &d.arms {
                visit(a.get(ast).body);
            }
        }
        ExprRef::If(h) => {
            let d = h.get(ast);
            visit(d.cond);
            visit(ExprRef::Block(d.then));
            // `else if` links hold if STATEMENTS (the shared ElseBranch):
            // flattened — each link's condition and block join the child
            // list so the walk descends uniformly (blocks are expression
            // nodes; the walker's Block arm resumes through them)
            let mut link = d.els;
            while let Some(e) = link {
                match e {
                    ElseBranch::Block(b) => {
                        visit(ExprRef::Block(b));
                        break;
                    }
                    ElseBranch::If(ih) => {
                        let nd = ih.get(ast);
                        visit(nd.cond);
                        visit(ExprRef::Block(nd.then));
                        link = nd.els;
                    }
                }
            }
        }
        ExprRef::Await(h) => visit(h.get(ast).expr),
        ExprRef::AsyncBlock(h) => visit(ExprRef::Block(h.get(ast).body)),
        ExprRef::Typeid(_) => {}
        ExprRef::Cast(h) => visit(h.get(ast).expr),
    }
}
