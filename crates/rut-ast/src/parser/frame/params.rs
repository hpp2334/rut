//! The parameter-list frame — `self` receivers, named parameters with
//! optional types, and the fence bound at the param list.

use super::type_::TypeFrame;
use super::{Boundary, Depth, Done, FenceKind, Frame, FrameEntry, RecoverReq, Step};
use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::parser::{Name, Parser};
use crate::{ParamNode, ParamRef, SelfParamNode};

// ---- parameter list ----

pub(crate) struct ParamsFrame {
    out: Vec<ParamRef>,
    stage: PsStage,
    /// the parameter under construction
    p_lo: Span,
    /// the parameter's name — `None` until the list reads it
    p_name: Option<Name>,
    /// the current parameter's entry transaction
    pub(crate) entry: FrameEntry,
}

#[derive(Clone, Copy)]
enum PsStage {
    List,
    Ty,
    RecoverParam,
    RecoverSelf,
}

impl ParamsFrame {
    pub(crate) fn new() -> Self {
        ParamsFrame {
            out: Vec::new(),
            stage: PsStage::List,
            p_lo: Span::new(0, 0),
            p_name: None,
            entry: FrameEntry {
                pos: 0,
                diag_len: 0,
                opener: Span::new(0, 0),
            },
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        if p.expect(Tok::LParen).is_none() {
            return Step::Pop(Done::Failed);
        }
        self.list_top(p)
    }

    fn finish(&mut self) -> Step {
        Step::Pop(Done::Members(std::mem::take(&mut self.out), Depth::ZERO))
    }

    fn recover(&mut self, p: &mut Parser, stage: PsStage) -> Step {
        self.stage = stage;
        Step::Recover(RecoverReq {
            kind: FenceKind::Member,
            region_lo: self.entry.opener.lo,
            offender: p.span(),
            boundary: Boundary::Comma,
        })
    }

    /// After a recovered parameter (or self annotation), resume the
    /// list at the `,` the recovery consumed or the enclosing `)`.
    fn after_recovery(&mut self, p: &mut Parser) -> Step {
        if p.eat_punct(Tok::RParen) || p.at_eof() {
            return self.finish();
        }
        if p.eat_punct(Tok::Comma) {
            return self.list_top(p);
        }
        self.list_top(p)
    }

    fn list_top(&mut self, p: &mut Parser) -> Step {
        loop {
            if p.eat_punct(Tok::RParen) {
                return self.finish();
            }
            self.entry = FrameEntry::capture(p);
            let lo = p.span();
            if p.at_kw("self") {
                let sp = p.bump();
                let node = SelfParamNode {
                    span: Span::new(lo.lo, sp.hi.max(lo.lo)),
                }
                .allocate(&mut p.ast);
                self.out.push(node);
                if p.eat_punct(Tok::Comma) {
                    continue;
                }
                if p.eat_punct(Tok::RParen) {
                    return self.finish();
                }
                // `self` is the receiver: a type annotation is refused
                // once at `self`; the bogus annotation is skipped to
                // the next `,` / `)` through the one recovery skipper
                p.err(sp, "`self` is the receiver and takes no type annotation");
                return self.recover(p, PsStage::RecoverSelf);
            }
            let Some(name) = p.expect_ident("a parameter name") else {
                // the ladder's param tier: a broken param fences IN the
                // list — the signature survives with its hole
                return self.recover(p, PsStage::RecoverParam);
            };
            self.p_lo = lo;
            self.p_name = Some(name);
            if p.eat_punct(Tok::Colon) {
                self.stage = PsStage::Ty;
                return Step::Push(Frame::Type(TypeFrame::new(p)));
            }
            let node = ParamNode {
                span: Span::new(lo.lo, p.prev_end.max(lo.lo)),
                name,
                ty: None,
            }
            .allocate(&mut p.ast);
            self.out.push(node);
            if !p.eat_punct(Tok::Comma) {
                p.expect(Tok::RParen);
                return self.finish();
            }
        }
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        let d = match d {
            Done::Fenced(f) => {
                // THE FENCE BOUND: after the budget overflowed, the param
                // list whose last slot is already an Error drops the
                // fence in hand — nothing lands, the list resumes as
                // after a pushed fence
                let last_is_error = matches!(self.out.last(), Some(ParamRef::Error(_)));
                if p.fence_dropped(last_is_error) {
                    self.stage = PsStage::List;
                    return self.after_recovery(p);
                }
                p.item_fenced(f)
            }
            other => other,
        };
        match d {
            // a fenced parameter: the typed shallow slot the fenced child
            // would have filled, handled beside the list's other recovery
            // path (a self-annotation refusal appends nothing)
            Done::Members(ps, _) => {
                if matches!(self.stage, PsStage::RecoverParam) {
                    self.out.extend(ps);
                }
                self.stage = PsStage::List;
                self.after_recovery(p)
            }
            Done::Ty(t, _) => {
                debug_assert!(matches!(self.stage, PsStage::Ty));
                self.stage = PsStage::List;
                let lo = self.p_lo;
                let name = self
                    .p_name
                    .expect("the step read the name before the node allocates");
                let node = ParamNode {
                    span: Span::new(lo.lo, p.prev_end.max(lo.lo)),
                    name,
                    ty: Some(t),
                }
                .allocate(&mut p.ast);
                self.out.push(node);
                if !p.eat_punct(Tok::Comma) {
                    p.expect(Tok::RParen);
                    return self.finish();
                }
                self.list_top(p)
            }
            Done::Failed => {
                // the failed param's TYPE: fence in place through the
                // one recovery transaction, continue the list
                self.recover(p, PsStage::RecoverParam)
            }
            _ => unreachable!("params frame receives types"),
        }
    }
}
