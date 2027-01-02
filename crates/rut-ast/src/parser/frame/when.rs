//! The `when ( expr ) { arms }` frame — shared by statement and
//! expression positions: the scrutinee, the comma-separated pattern
//! lists, and the block-or-expr bodies.

use super::block::BlockFrame;
use super::expr::{ExprFrame, ExprMode};
use super::pattern::PatternFrame;
use super::{Depth, Done, FenceKind, Frame, Inbox, Step};
use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::parser::Parser;
use crate::{ExprRef, Handle, PatRef, WhenArmNode};

// ---- `when ( expr ) { arms }` — shared by stmt and expr positions ----

pub(crate) struct WhenFrame {
    /// the `when` keyword span captured before consumption
    opener: Span,
    stage: WhenStage,
    scrut: Option<ExprRef>,
    arms: Vec<Handle<WhenArmNode>>,
    /// the arm under construction
    arm_sp: Span,
    arm_pats: Vec<PatRef>,
    arm_is_block: bool,
    /// deepest scrutinee / arm body AST depth
    depth: Depth,
    /// a child was depth-fenced: close at EOF without cascade rows
    fenced: bool,
    before: usize,
    dmark: usize,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
}

enum WhenStage {
    Scrut,
    Arms,
    Pats,
    Body,
}

impl WhenFrame {
    pub(crate) fn new(p: &Parser) -> Self {
        WhenFrame {
            opener: p.span(),
            stage: WhenStage::Scrut,
            scrut: None,
            arms: Vec::new(),
            arm_sp: Span::new(0, 0),
            arm_pats: Vec::new(),
            arm_is_block: false,
            depth: Depth::ZERO,
            fenced: false,
            before: 0,
            dmark: 0,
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
            None => {
                let _ = p.bump(); // when
                let lp = p.expect(Tok::LParen).unwrap_or(self.opener);
                Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, lp)))
            }
            Some(d) => {
                if !matches!(&d, Done::Fenced(_)) && d.depth().is_poisoned() {
                    self.fenced = true;
                }
                let d = match d {
                    Done::Fenced(f) => {
                        match self.stage {
                            WhenStage::Scrut => {
                                if matches!(p.tok(), Tok::RParen) {
                                    p.bump();
                                }
                                // skip the dead when tail to the enclosing statement
                                // boundary, leaving its `;` for the parent
                                while !p.at_eof() && !matches!(p.tok(), Tok::Semi) {
                                    p.bump();
                                }
                                self.fenced = true;
                            }
                            WhenStage::Body => {
                                self.fenced = true;
                                let body = if f.kind == FenceKind::Block {
                                    let h = p.alloc(f.error);
                                    let (b, _) = p.shallow_block(h, f.depth);
                                    ExprRef::Block(b)
                                } else {
                                    let h = p.alloc(f.error);
                                    ExprRef::Error(h)
                                };
                                return self.arm_body(p, body, Depth::poison(p.span()));
                            }
                            WhenStage::Pats | WhenStage::Arms => {
                                self.fenced = true;
                            }
                        }
                        // the refused child is terminal: pop the fence up
                        return Step::Pop(Done::Fenced(f));
                    }
                    other => other,
                };
                match self.stage {
                    WhenStage::Scrut => match d {
                        Done::Expr(scrut, d) => {
                            self.depth = self.depth.max(d);
                            if self.fenced {
                                if matches!(p.tok(), Tok::RParen) {
                                    p.bump();
                                }
                                if matches!(p.tok(), Tok::LBrace) {
                                    p.bump();
                                }
                            } else {
                                p.expect(Tok::RParen);
                                p.expect(Tok::LBrace);
                            }
                            self.scrut = Some(scrut);
                            self.stage = WhenStage::Arms;
                            self.arms_top(p)
                        }
                        Done::Failed => Step::Pop(Done::Failed),
                        _ => unreachable!("when scrutinee is an expression"),
                    },
                    WhenStage::Pats => match d {
                        Done::Pat(pat, d) => {
                            self.depth = self.depth.max(d);
                            self.arm_pats.push(pat);
                            if p.eat_punct(Tok::Comma) {
                                if matches!(p.tok(), Tok::Arrow) {
                                    self.step_body(p)
                                } else {
                                    Step::Push(Frame::Pattern(PatternFrame::new(p)))
                                }
                            } else {
                                self.step_body(p)
                            }
                        }
                        // a failed pattern fences its slot; the arm continues
                        Done::Failed => {
                            if p.at_eof() {
                                return Step::Pop(Done::Failed);
                            }
                            // THE FENCE BOUND: the pattern list behind an Error
                            // drops the fence in hand once the budget overflowed
                            let last_is_error =
                                matches!(self.arm_pats.last(), Some(PatRef::Error(_)));
                            if !p.fence_dropped(last_is_error) {
                                let (before, mark) = (self.before, self.dmark);
                                let e = p.fence(before, mark);
                                let h = p.alloc(e);
                                self.arm_pats.push(PatRef::Error(h));
                            }
                            self.step_body(p)
                        }
                        _ => unreachable!("when-arm patterns are patterns"),
                    },
                    WhenStage::Body => match d {
                        Done::Expr(e, dd) => self.arm_body(p, e, dd),
                        Done::Block(b, dd) => self.arm_body(p, ExprRef::Block(b), dd),
                        Done::Failed => Step::Pop(Done::Failed),
                        _ => unreachable!("when arm body is an expression or block"),
                    },
                    WhenStage::Arms => unreachable!("when arms stage has no pending child"),
                }
            }
        }
    }

    fn finish_when(&mut self, p: &mut Parser, poisoned: bool) -> Step {
        let scrut = self.scrut.take().expect("when without a scrutinee");
        let arms = std::mem::take(&mut self.arms);
        let depth = if poisoned {
            Depth::poison(p.span())
        } else {
            Depth::wrap(self.depth, self.opener)
        };
        Step::Pop(Done::WhenParts { scrut, arms, depth })
    }

    fn arms_top(&mut self, p: &mut Parser) -> Step {
        if matches!(p.tok(), Tok::RBrace) {
            let close = p.bump();
            if self.arms.is_empty() && !self.fenced {
                p.err(close, "a `when` needs at least one arm");
            }
            return self.finish_when(p, self.fenced);
        }
        if self.fenced {
            // a depth-fenced when closes at the current boundary without
            // pushing another arm (the parent statement keeps its `;`)
            return self.finish_when(p, true);
        }
        if p.at_eof() {
            // no token can start another arm: diagnose the missing brace
            // and close with the arms so far
            p.expect(Tok::RBrace);
            return self.finish_when(p, false);
        }
        self.before = p.pos();
        self.dmark = p.mark();
        self.arm_sp = p.span();
        self.arm_pats = Vec::new();
        self.stage = WhenStage::Pats;
        Step::Push(Frame::Pattern(PatternFrame::new(p)))
    }

    fn step_body(&mut self, p: &mut Parser) -> Step {
        p.expect(Tok::Arrow);
        // body: `{` ⇒ block arm (peek 1); else expr arm
        self.arm_is_block = matches!(p.tok(), Tok::LBrace);
        self.stage = WhenStage::Body;
        if self.arm_is_block {
            Step::Push(Frame::Block(BlockFrame::strict(p)))
        } else {
            Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
        }
    }

    fn arm_body(&mut self, p: &mut Parser, body: ExprRef, depth: Depth) -> Step {
        self.depth = self.depth.max(depth);
        // comma required between expression arms, optional after block
        // arms (the corpus uses `,` after both)
        let had_comma = p.eat_punct(Tok::Comma);
        if !self.fenced && !self.arm_is_block && !had_comma && !matches!(p.tok(), Tok::RBrace) {
            p.err_here("expression arms must be comma-separated");
        }
        // THE ENVELOPE LAW: the arm starts at its first slot — a
        // pattern that failed at its head is the empty slot before
        // the head token, so the arm's lo folds over the pattern
        // slots and falls back to the head token captured at
        // `arms_top`. The arm ends at its OWN last token — the comma
        // when one is written, else the body's closer (`span_from`
        // ends at `prev_end`); the bare current token was the NEXT
        // arm's opener
        let lo = self
            .arm_pats
            .iter()
            .map(|pat| p.pat_span(*pat).lo)
            .fold(self.arm_sp.lo, u32::min);
        let node = p.alloc(WhenArmNode {
            span: p.span_from(lo),
            pats: std::mem::take(&mut self.arm_pats),
            body,
        });
        self.arms.push(node);
        if p.pos() == self.before && !p.at_eof() && !self.fenced {
            p.bump(); // guarantee progress (a token exists)
        }
        self.stage = WhenStage::Arms;
        self.arms_top(p)
    }
}
