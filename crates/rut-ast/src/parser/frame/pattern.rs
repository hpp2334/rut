//! The pattern frame — literal, negative-literal, wildcard/else, and
//! the `::`-separated path with its generic arguments.

use super::atom::{AtomFrame, AtomMode};
use super::expr::{ExprFrame, ExprMode};
use super::type_::TypeFrame;
use super::{Depth, Done, Frame, Inbox, Step};
use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::parser::{Name, Parser};
use crate::{ExprRef, PatElseNode, PatLitNode, PatPathNode, PatWildNode, PathSeg, TyRef};

// ---- patterns ----

pub(crate) struct PatternFrame {
    /// the pattern's first token captured before consumption
    opener: Span,
    sp: Span,
    stage: PatStage,
    segs: Vec<PathSeg>,
    genargs: Vec<TyRef>,
    /// the `<` opener of the current generic-argument list
    gen_open: Span,
    /// deepest generic-argument type depth in the path pattern
    ty_depth: Depth,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
}

enum PatStage {
    /// waiting for a literal (a bare atom)
    Lit,
    /// waiting for a negative literal (a unary-level expression)
    NegLit,
    /// building a (possibly dotted, possibly generic) path
    Path,
    /// inside the path's `<..>`
    GenArgs { seg_name: Name },
}

impl PatternFrame {
    pub(crate) fn new(p: &Parser) -> Self {
        let sp = p.span();
        PatternFrame {
            opener: sp,
            sp,
            stage: PatStage::Path,
            segs: Vec::new(),
            genargs: Vec::new(),
            gen_open: sp,
            ty_depth: Depth::ZERO,
            inbox: Inbox::EMPTY,
        }
    }

    pub(crate) fn opener(&self) -> Span {
        self.opener
    }

    /// The driver's one write into this frame (`Frame::deliver`).
    pub(super) fn deliver(&mut self, d: Done) {
        self.inbox.deliver(d)
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        match self.inbox.take() {
            None => self.enter(p),
            Some(d) => match d {
                Done::Expr(e, d) => self.lit_done(p, e, d),
                Done::Ty(t, d) => self.ty_done(p, t, d),
                Done::Fenced(f) => {
                    let h = p.alloc(f.error);
                    match self.stage {
                        PatStage::GenArgs { .. } => {
                            self.ty_done(p, TyRef::Error(h), Depth::poison(p.span()))
                        }
                        _ => self.lit_done(p, ExprRef::Error(h), Depth::poison(p.span())),
                    }
                }
                Done::Failed => Step::Pop(Done::Failed),
                _ => unreachable!("pattern frame receives expressions or types"),
            },
        }
    }

    /// The pattern's first entry: literal, negative-literal, wildcard,
    /// `else`, `nil`, or the path head.
    fn enter(&mut self, p: &mut Parser) -> Step {
        if matches!(
            p.tok(),
            Tok::Int(..) | Tok::Float(..) | Tok::Bool(_) | Tok::Str(_) | Tok::RawStr(_)
        ) {
            self.stage = PatStage::Lit;
            return Step::Push(Frame::Atom(AtomFrame::new(self.sp, AtomMode::Bare)));
        }
        if matches!(p.tok(), Tok::Minus) {
            // negative literal pattern
            self.stage = PatStage::NegLit;
            return Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::UnaryOnly)));
        }
        if p.at_kw("else") {
            p.bump();
            return Step::Pop(Done::Pat(
                p.alloc(PatElseNode { span: self.sp }),
                Depth::ZERO,
            ));
        }
        if p.at_kw("_") {
            p.bump();
            return Step::Pop(Done::Pat(
                p.alloc(PatWildNode { span: self.sp }),
                Depth::ZERO,
            ));
        }
        if p.at_kw("nil") {
            // `nil` is a reserved word, not a path name — keep it as a
            // one-segment pattern path so the compiler owns the
            // `nil`-is-not-a-pattern diagnostic.
            let sp = p.bump();
            let ident = p.names.intern("nil");
            return Step::Pop(Done::Pat(
                p.alloc(PatPathNode {
                    span: self.sp,
                    segs: vec![PathSeg {
                        name: Name { ident, span: sp },
                        generics: Vec::new(),
                    }],
                }),
                Depth::ZERO,
            ));
        }
        if matches!(p.tok(), Tok::Ident) {
            // path, possibly with generic args, possibly a constructor
            self.stage = PatStage::Path;
            return self.path_run(p);
        }
        p.err_with(p.span(), |p| {
            format!("expected a pattern, found {}", p.describe_here())
        });
        Step::Pop(Done::Failed)
    }

    /// `::`-separated path segments; generic args pause at a child frame
    /// and resume through `genargs_done` — the loops are iterative (C2).
    fn path_run(&mut self, p: &mut Parser) -> Step {
        loop {
            let Some(name) = p.expect_ident("a pattern name") else {
                return Step::Pop(Done::Failed);
            };
            self.sp = self.sp.to(name.span);
            if matches!(p.tok(), Tok::Lt) {
                // pattern position: `<` is always generic args — there is
                // no comparison operator in a pattern
                self.gen_open = p.bump();
                self.stage = PatStage::GenArgs { seg_name: name };
                return self.genargs_top(p);
            }
            self.segs.push(PathSeg {
                name,
                generics: Vec::new(),
            });
            if !p.eat_punct(Tok::Colon2) {
                return self.path_end(p);
            }
        }
    }

    fn path_resume(&mut self, p: &mut Parser) -> Step {
        if p.eat_punct(Tok::Colon2) {
            self.path_run(p)
        } else {
            self.path_end(p)
        }
    }

    fn path_end(&mut self, p: &mut Parser) -> Step {
        let segs = std::mem::take(&mut self.segs);
        let depth = if self.ty_depth.n > 0 {
            Depth::wrap(self.ty_depth, self.gen_open)
        } else {
            Depth::ZERO
        };
        // THE ENVELOPE LAW: the node's span is the envelope of its own
        // tokens and its slots — the head segment through every
        // segment's generic arguments, never just the head token
        let span = segs.iter().fold(self.sp, |acc, seg| {
            seg.generics.iter().fold(acc, |a, g| a.to(p.ty_span(*g)))
        });
        Step::Pop(Done::Pat(p.alloc(PatPathNode { span, segs }), depth))
    }

    fn genargs_top(&mut self, p: &mut Parser) -> Step {
        if p.eat_punct(Tok::Gt) {
            return self.genargs_done(p);
        }
        Step::Push(Frame::Type(TypeFrame::at(p, self.gen_open)))
    }

    fn genargs_done(&mut self, p: &mut Parser) -> Step {
        let seg_name = match &mut self.stage {
            PatStage::GenArgs { seg_name } => *seg_name,
            _ => unreachable!(),
        };
        let generics = std::mem::take(&mut self.genargs);
        self.stage = PatStage::Path;
        self.segs.push(PathSeg {
            name: seg_name,
            generics,
        });
        self.path_resume(p)
    }

    fn lit_done(&mut self, p: &mut Parser, e: ExprRef, d: Depth) -> Step {
        match self.stage {
            PatStage::Lit | PatStage::NegLit => Step::Pop(Done::Pat(
                // THE ENVELOPE LAW: the literal pattern spans its
                // own tokens and its `expr` slot — the negation
                // operator and the literal it negates (one
                // envelope for both stages)
                p.alloc(PatLitNode {
                    span: self.sp.to(p.expr_span(e)),
                    expr: e,
                }),
                Depth::wrap(d, self.opener),
            )),
            _ => unreachable!("pattern frame received a stray expression"),
        }
    }

    fn ty_done(&mut self, p: &mut Parser, t: TyRef, d: Depth) -> Step {
        debug_assert!(
            matches!(self.stage, PatStage::GenArgs { .. }),
            "pattern frame received a type outside generic arguments"
        );
        self.ty_depth = self.ty_depth.max(d);
        self.genargs.push(t);
        if p.eat_punct(Tok::Comma) {
            self.genargs_top(p)
        } else {
            p.expect_gt();
            self.genargs_done(p)
        }
    }
}
