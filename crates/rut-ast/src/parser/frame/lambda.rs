//! The lambda frame — `function ( params ) (-> Type)? { ... }`; the
//! body rides the block frame and the type depths fold into the
//! hand-off Depth.

use super::block::BlockFrame;
use super::expr::{ExprFrame, ExprMode};
use super::params::ParamsFrame;
use super::type_::TypeFrame;
use super::{Depth, Done, FenceKind, Frame, Step};
use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::parser::Parser;
use crate::{ExprRef, LambdaNode, ParamRef, TyRef};

/// The AST depth of a concrete type node (leaf paths 0, every `?`,
/// `[T]`, tuple, fn, union, or generic-argument wrapper +1), with the
/// crossing opener/operator of the deepest node. Used by lambda frames
/// that consume a type child after the TypeFrame popped.
pub(crate) fn ty_ref_depth(ast: &crate::Ast, ty: TyRef) -> Depth {
    match ty {
        TyRef::Self_(_) | TyRef::Error(_) => Depth::ZERO,
        TyRef::Path(h) => {
            let n = h.get(ast);
            let mut max = Depth::ZERO;
            let mut any = false;
            for seg in &n.segs {
                for g in &seg.generics {
                    any = true;
                    max = max.max(ty_ref_depth(ast, *g));
                }
            }
            if any {
                Depth::wrap(max, n.span)
            } else {
                Depth::ZERO
            }
        }
        TyRef::Opt(h) => {
            let n = h.get(ast);
            Depth::wrap(ty_ref_depth(ast, n.inner), n.span)
        }
        TyRef::Array(h) => {
            let n = h.get(ast);
            Depth::wrap(ty_ref_depth(ast, n.elem), n.span)
        }
        TyRef::Tuple(h) => {
            let n = h.get(ast);
            let max = n
                .elems
                .iter()
                .fold(Depth::ZERO, |m, t| m.max(ty_ref_depth(ast, *t)));
            Depth::wrap(max, n.span)
        }
        TyRef::Union(h) => {
            let n = h.get(ast);
            let max = n
                .elems
                .iter()
                .fold(Depth::ZERO, |m, t| m.max(ty_ref_depth(ast, *t)));
            Depth::wrap(max, n.span)
        }
        TyRef::Fn(h) => {
            let n = h.get(ast);
            let mut max = n
                .params
                .iter()
                .fold(Depth::ZERO, |m, t| m.max(ty_ref_depth(ast, *t)));
            if let Some(r) = n.ret {
                max = max.max(ty_ref_depth(ast, r));
            }
            Depth::wrap(max, n.span)
        }
    }
}

pub(crate) struct LambdaFrame {
    sp: Span,
    params: Option<Vec<ParamRef>>,
    ret: Option<crate::TyRef>,
    /// the body's completed structural Depth
    body: Depth,
}

impl LambdaFrame {
    /// `function (params) -> T { .. }` — the `(` was not consumed
    pub(crate) fn new(sp: Span) -> Self {
        LambdaFrame {
            sp,
            params: None,
            ret: None,
            body: Depth::ZERO,
        }
    }

    pub(crate) fn opener(&self) -> Span {
        self.sp
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        if self.params.is_none() {
            return Step::Push(Frame::Params(ParamsFrame::new()));
        }
        self.body(p)
    }

    fn after_params(&mut self, p: &mut Parser) -> Step {
        if matches!(p.tok(), Tok::Arrow) {
            let arrow = p.bump();
            return Step::Push(Frame::Type(TypeFrame::at(p, arrow)));
        }
        self.body(p)
    }

    fn body(&mut self, p: &mut Parser) -> Step {
        // closures are block-bodied: `function (..) { .. }`
        if !matches!(p.tok(), Tok::LBrace) {
            p.err_here("anonymous closures take a block — `function (..) { .. }`");
        }
        if matches!(p.tok(), Tok::LBrace) {
            Step::Push(Frame::Block(BlockFrame::strict(p)))
        } else {
            Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
        }
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
            Done::Members(ps, _) => {
                self.params = Some(ps);
                self.after_params(p)
            }
            Done::Ty(t, _) => {
                self.ret = Some(t);
                self.body(p)
            }
            Done::Expr(e, d) => {
                self.body = d;
                let (e, depth) = self.mk(p, e);
                Step::Pop(Done::Expr(e, depth))
            }
            Done::Block(b, d) => {
                self.body = d;
                let (e, depth) = self.mk(p, ExprRef::Block(b));
                Step::Pop(Done::Expr(e, depth))
            }
            Done::Fenced(f) => match f.kind {
                FenceKind::Ty => {
                    let h = f.error.alloc_plain(&mut p.ast);
                    self.ret = Some(TyRef::Error(h));
                    self.body(p)
                }
                FenceKind::Block => {
                    let h = f.error.alloc_plain(&mut p.ast);
                    let (b, d) = p.shallow_block(h, f.depth);
                    self.body = d;
                    let (e, depth) = self.mk(p, ExprRef::Block(b));
                    Step::Pop(Done::Expr(e, depth))
                }
                _ => {
                    let h = f.error.alloc_plain(&mut p.ast);
                    self.body = Depth::ZERO;
                    let (e, depth) = self.mk(p, ExprRef::Error(h));
                    Step::Pop(Done::Expr(e, depth))
                }
            },
            Done::Failed => Step::Pop(Done::Failed),
            _ => unreachable!("lambda frame receives params/types/exprs"),
        }
    }

    fn mk(&mut self, p: &mut Parser, body: ExprRef) -> (ExprRef, Depth) {
        let params = self.params.take().expect("lambda without params");
        let params_depth = params
            .iter()
            .filter_map(|pr| match pr {
                crate::ParamRef::Param(h) => h.get(&p.ast).ty,
                _ => None,
            })
            .fold(Depth::ZERO, |m, t| m.max(ty_ref_depth(&p.ast, t)));
        let ret = self.ret.take();
        let ret_depth = ret.map(|t| ty_ref_depth(&p.ast, t)).unwrap_or(Depth::ZERO);
        let child = self.body.max(params_depth).max(ret_depth);
        let depth = Depth::wrap(child, self.sp);
        let node = LambdaNode {
            span: Span::new(self.sp.lo, p.prev_end.max(self.sp.lo)),
            params,
            ret,
            body,
        }
        .allocate(&mut p.ast);
        (node, depth)
    }
}
