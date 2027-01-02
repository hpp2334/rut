//! The pattern frame — literal, negative-literal, wildcard/else, and
//! the `::`-separated path with its generic arguments.

use super::atom::{AtomFrame, AtomMode};
use super::expr::{ExprFrame, ExprMode};
use super::type_::TypeFrame;
use super::{Depth, Done, Frame, Step};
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
        }
    }

    pub(crate) fn opener(&self) -> Span {
        self.opener
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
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
                PatElseNode { span: self.sp }.allocate(&mut p.ast),
                Depth::ZERO,
            ));
        }
        if p.at_kw("_") {
            p.bump();
            return Step::Pop(Done::Pat(
                PatWildNode { span: self.sp }.allocate(&mut p.ast),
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
                PatPathNode {
                    span: self.sp,
                    segs: vec![PathSeg {
                        name: Name { ident, span: sp },
                        generics: Vec::new(),
                    }],
                }
                .allocate(&mut p.ast),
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
            seg.generics.iter().fold(acc, |a, g| a.to(g.span(&p.ast)))
        });
        Step::Pop(Done::Pat(
            PatPathNode { span, segs }.allocate(&mut p.ast),
            depth,
        ))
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

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
            Done::Expr(e, d) => match self.stage {
                PatStage::Lit | PatStage::NegLit => Step::Pop(Done::Pat(
                    // THE ENVELOPE LAW: the literal pattern spans its
                    // own tokens and its `expr` slot — the negation
                    // operator and the literal it negates (one
                    // envelope for both stages)
                    PatLitNode {
                        span: self.sp.to(e.span(&p.ast)),
                        expr: e,
                    }
                    .allocate(&mut p.ast),
                    Depth::wrap(d, self.opener),
                )),
                _ => unreachable!("pattern frame received a stray expression"),
            },
            Done::Ty(t, d) => {
                debug_assert!(matches!(self.stage, PatStage::GenArgs { .. }));
                self.ty_depth = self.ty_depth.max(d);
                self.genargs.push(t);
                if p.eat_punct(Tok::Comma) {
                    self.genargs_top(p)
                } else {
                    p.expect_gt();
                    self.genargs_done(p)
                }
            }
            Done::Fenced(f) => {
                let h = f.error.alloc_plain(&mut p.ast);
                match self.stage {
                    PatStage::GenArgs { .. } => {
                        self.absorb(p, Done::Ty(TyRef::Error(h), Depth::poison(p.span())))
                    }
                    _ => self.absorb(p, Done::Expr(ExprRef::Error(h), Depth::poison(p.span()))),
                }
            }
            Done::Failed => Step::Pop(Done::Failed),
            _ => unreachable!("pattern frame receives expressions or types"),
        }
    }
}
