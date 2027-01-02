//! The lambda frame — `function ( params ) (-> Type)? { ... }`; the
//! body rides the block frame and the type depths fold into the
//! hand-off Depth.

use super::block::BlockFrame;
use super::expr::{ExprFrame, ExprMode};
use super::params::ParamsFrame;
use super::type_::TypeFrame;
use super::{Depth, Done, FenceKind, Frame, Inbox, Step};
use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::parser::Parser;
use crate::{ExprRef, LambdaNode, ParamRef, TyRef};

/// The AST depth of a concrete type node (leaf paths 0, every `?`,
/// `[T]`, tuple, fn, union, or generic-argument wrapper +1), with the
/// crossing opener/operator of the deepest node. Used by lambda frames
/// that consume a type child after the TypeFrame popped.
impl Parser<'_> {
    /// The AST depth of a concrete type node (leaf paths 0, every `?`,
    /// `[T]`, tuple, fn, union, or generic-argument wrapper +1), with the
    /// crossing opener/operator of the deepest node. Used by lambda frames
    /// that consume a type child after the TypeFrame popped.
    pub(crate) fn ty_ref_depth(&self, ty: TyRef) -> Depth {
        match ty {
            TyRef::Self_(_) | TyRef::Error(_) => Depth::ZERO,
            TyRef::Path(h) => {
                let n = self.get(h);
                let mut max = Depth::ZERO;
                let mut any = false;
                for seg in &n.segs {
                    for g in &seg.generics {
                        any = true;
                        max = max.max(self.ty_ref_depth(*g));
                    }
                }
                if any {
                    Depth::wrap(max, n.span)
                } else {
                    Depth::ZERO
                }
            }
            TyRef::Opt(h) => {
                let n = self.get(h);
                Depth::wrap(self.ty_ref_depth(n.inner), n.span)
            }
            TyRef::Array(h) => {
                let n = self.get(h);
                Depth::wrap(self.ty_ref_depth(n.elem), n.span)
            }
            TyRef::Tuple(h) => {
                let n = self.get(h);
                let max = n
                    .elems
                    .iter()
                    .fold(Depth::ZERO, |m, t| m.max(self.ty_ref_depth(*t)));
                Depth::wrap(max, n.span)
            }
            TyRef::Union(h) => {
                let n = self.get(h);
                let max = n
                    .elems
                    .iter()
                    .fold(Depth::ZERO, |m, t| m.max(self.ty_ref_depth(*t)));
                Depth::wrap(max, n.span)
            }
            TyRef::Fn(h) => {
                let n = self.get(h);
                let mut max = n
                    .params
                    .iter()
                    .fold(Depth::ZERO, |m, t| m.max(self.ty_ref_depth(*t)));
                if let Some(r) = n.ret {
                    max = max.max(self.ty_ref_depth(r));
                }
                Depth::wrap(max, n.span)
            }
        }
    }
}

pub(crate) struct LambdaFrame {
    sp: Span,
    params: Option<Vec<ParamRef>>,
    ret: Option<crate::TyRef>,
    /// the body's completed structural Depth
    body: Depth,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
}

impl LambdaFrame {
    /// `function (params) -> T { .. }` — the `(` was not consumed
    pub(crate) fn new(sp: Span) -> Self {
        LambdaFrame {
            sp,
            params: None,
            ret: None,
            body: Depth::ZERO,
            inbox: Inbox::EMPTY,
        }
    }

    pub(crate) fn opener(&self) -> Span {
        self.sp
    }

    /// The driver's one write into this frame (`Frame::deliver`).
    pub(super) fn deliver(&mut self, d: Done) {
        self.inbox.deliver(d)
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        match self.inbox.take() {
            None => Step::Push(Frame::Params(ParamsFrame::new())),
            Some(d) => match d {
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
                        let h = p.alloc(f.error);
                        self.ret = Some(TyRef::Error(h));
                        self.body(p)
                    }
                    FenceKind::Block => {
                        let h = p.alloc(f.error);
                        let (b, d) = p.shallow_block(h, f.depth);
                        self.body = d;
                        let (e, depth) = self.mk(p, ExprRef::Block(b));
                        Step::Pop(Done::Expr(e, depth))
                    }
                    _ => {
                        let h = p.alloc(f.error);
                        self.body = Depth::ZERO;
                        let (e, depth) = self.mk(p, ExprRef::Error(h));
                        Step::Pop(Done::Expr(e, depth))
                    }
                },
                Done::Failed => Step::Pop(Done::Failed),
                _ => unreachable!("lambda frame receives params/types/exprs"),
            },
        }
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

    fn mk(&mut self, p: &mut Parser, body: ExprRef) -> (ExprRef, Depth) {
        let params = self.params.take().expect("lambda without params");
        let params_depth = params
            .iter()
            .filter_map(|pr| match pr {
                crate::ParamRef::Param(h) => p.get(*h).ty,
                _ => None,
            })
            .fold(Depth::ZERO, |m, t| m.max(p.ty_ref_depth(t)));
        let ret = self.ret.take();
        let ret_depth = ret.map(|t| p.ty_ref_depth(t)).unwrap_or(Depth::ZERO);
        let child = self.body.max(params_depth).max(ret_depth);
        let depth = Depth::wrap(child, self.sp);
        let node = p.alloc(LambdaNode {
            span: p.span_from(self.sp.lo),
            params,
            ret,
            body,
        });
        (node, depth)
    }
}
