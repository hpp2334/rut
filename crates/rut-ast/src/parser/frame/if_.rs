//! The if frame — condition, then-block, and the `else if` chain
//! (statement handles all the way down).

use super::block::BlockFrame;
use super::expr::{ExprFrame, ExprMode};
use super::{Depth, Done, Frame, Inbox, Step};
use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::parser::Parser;
use crate::{BlockNode, ElseBranch, ExprRef, Handle, IfNode};

// ---- if / else-if chains ----

pub(crate) struct IfFrame {
    lo: u32,
    /// the `if` keyword span captured before consumption
    opener: Span,
    stage: IfStage,
    cond: Option<ExprRef>,
    then: Option<Handle<BlockNode>>,
    /// deepest child (condition / then / else) AST depth
    depth: Depth,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
}

enum IfStage {
    Cond,
    Then,
    Else,
}

impl IfFrame {
    pub(crate) fn new(p: &Parser) -> Self {
        let opener = p.span();
        IfFrame {
            lo: opener.lo,
            opener,
            stage: IfStage::Cond,
            cond: None,
            then: None,
            depth: Depth::ZERO,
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
                // first entry: `if (`
                let _ = p.bump(); // if
                self.lo = self.opener.lo;
                let lp = p.expect(Tok::LParen).unwrap_or(self.opener);
                Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, lp)))
            }
            Some(d) => {
                // resumption: by the stage that yielded
                let d = match d {
                    Done::Fenced(f) => match self.stage {
                        IfStage::Cond => {
                            let h = p.alloc(f.error);
                            Done::Expr(ExprRef::Error(h), f.depth)
                        }
                        IfStage::Then | IfStage::Else => {
                            let h = p.alloc(f.error);
                            let (b, d) = p.shallow_block(h, f.depth);
                            Done::Block(b, d)
                        }
                    },
                    other => other,
                };
                match self.stage {
                    IfStage::Cond => match d {
                        Done::Expr(cond, d) => {
                            self.depth = self.depth.max(d);
                            p.expect(Tok::RParen);
                            self.cond = Some(cond);
                            self.stage = IfStage::Then;
                            Step::Push(Frame::Block(BlockFrame::body(p)))
                        }
                        Done::Failed => Step::Pop(Done::Failed),
                        _ => unreachable!("if condition is an expression"),
                    },
                    IfStage::Then => match d {
                        Done::Block(then, d) => {
                            self.depth = self.depth.max(d);
                            self.then = Some(then);
                            self.stage = IfStage::Else;
                            self.else_branch(p)
                        }
                        Done::Failed => Step::Pop(Done::Failed),
                        _ => unreachable!("if then-branch is a block"),
                    },
                    IfStage::Else => match d {
                        Done::Block(els, d) => {
                            self.depth = self.depth.max(d);
                            self.finish(p, Some(ElseBranch::Block(els)))
                        }
                        Done::If(els, d) => {
                            self.depth = self.depth.max(d);
                            self.finish(p, Some(ElseBranch::If(els)))
                        }
                        Done::Failed => Step::Pop(Done::Failed),
                        _ => unreachable!("if else-branch is a block or a nested if"),
                    },
                }
            }
        }
    }

    fn else_branch(&mut self, p: &mut Parser) -> Step {
        if p.at_kw("else") {
            p.bump();
            if p.at_kw("if") {
                Step::Push(Frame::If(IfFrame::new(p)))
            } else {
                Step::Push(Frame::Block(BlockFrame::strict(p)))
            }
        } else {
            self.finish(p, None)
        }
    }

    fn finish(&mut self, p: &mut Parser, els: Option<ElseBranch>) -> Step {
        let cond = self.cond.take().expect("if without a condition");
        let then = self.then.take().expect("if without a then-block");
        let node = p.alloc(IfNode {
            span: p.span_from(self.lo),
            cond,
            then,
            els,
        });
        Step::Pop(Done::If(node, Depth::wrap(self.depth, self.opener)))
    }
}
