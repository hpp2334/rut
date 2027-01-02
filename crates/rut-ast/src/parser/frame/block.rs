//! The block frame — statements, the Rust-style tail expression, the
//! `closed` completeness bit, and the declaration-head boundary that
//! hands an unclosed body back to the module frame.

use super::stmt::StmtFrame;
use super::{Depth, Done, Frame, Inbox, Step};
use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::parser::{Parser, UNCLOSED_BRACE_MSG};
use crate::{BlockNode, ExprRef, StmtRef};

// ---- blocks ----

pub(crate) struct BlockFrame {
    lo: u32,
    /// the block's `{` opener captured before consumption (depth anchor)
    opener: Span,
    /// a strict block bails when `{` is missing; a lax one diagnoses
    /// and continues (v1's fn/method bodies had already expected the
    /// brace themselves)
    lax: bool,
    /// the frame has eaten its own `{`. THE ENVELOPE LAW: an unbraced
    /// block owns no `{` — it spans its statements when it holds any,
    /// nothing when it holds none
    braced: bool,
    stmts: Vec<StmtRef>,
    /// the tail expression: the last statement closed by the block's
    /// `}` (no `;`) — the block's implicit value, Rust-style
    tail: Option<ExprRef>,
    /// the deepest statement/expression child Depth folded into this block
    depth: Depth,
    /// 1 for an ordinary BlockNode; 0 for a body block already charged by
    /// its enclosing `if`/`while`/`for` construct
    cost: u32,
    before: usize,
    dmark: usize,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
}

impl BlockFrame {
    pub(crate) fn strict(p: &Parser) -> Self {
        Self::with_cost(p, p.span().lo, 1)
    }

    /// A body block whose BlockNode is precharged by its enclosing
    /// construct (`if`/`while`/`for`): its opener still anchors depth,
    /// its cost is 0 so the construct pair costs 2 in one charge.
    pub(crate) fn body(p: &Parser) -> Self {
        Self::with_cost(p, p.span().lo, 0)
    }

    fn with_cost(p: &Parser, lo: u32, cost: u32) -> Self {
        BlockFrame {
            lo,
            opener: p.span(),
            lax: false,
            braced: true,
            stmts: Vec::new(),
            tail: None,
            depth: Depth::ZERO,
            cost,
            before: p.pos(),
            dmark: p.mark(),
            inbox: Inbox::EMPTY,
        }
    }

    /// a lax block expects its own `{` but keeps the caller's `lo` for
    /// the span
    pub(crate) fn lax(p: &Parser, lo: u32) -> Self {
        BlockFrame {
            lo,
            opener: p.span(),
            lax: true,
            braced: false,
            stmts: Vec::new(),
            tail: None,
            depth: Depth::ZERO,
            cost: 1,
            before: p.pos(),
            dmark: p.mark(),
            inbox: Inbox::EMPTY,
        }
    }

    pub(crate) fn opener(&self) -> Span {
        self.opener
    }

    pub(crate) fn depth_cost(&self) -> u32 {
        self.cost
    }
    /// the span of a CLOSING block. THE ENVELOPE LAW: a braced block
    /// spans from its `{` through its own last token (`span_from`); an
    /// unbraced block owns no `{` — it spans its statements when it
    /// holds any, nothing when it holds none (the empty slot at the
    /// cursor)
    fn closed_span(&self, p: &Parser) -> Span {
        if self.braced {
            p.span_from(self.lo)
        } else {
            let first = self
                .stmts
                .iter()
                .map(|s| p.stmt_span(*s).lo)
                .chain(self.tail.map(|t| p.expr_span(t).lo))
                .min();
            match first {
                Some(lo) => p.span_from(lo),
                None => p.empty_span(),
            }
        }
    }

    /// The driver's one write into this frame (`Frame::deliver`).
    pub(super) fn deliver(&mut self, d: Done) {
        self.inbox.deliver(d)
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        match self.inbox.take() {
            None => {
                if self.lax {
                    if let Some(sp) = p.expect(Tok::LBrace) {
                        self.lo = sp.lo;
                        self.opener = sp;
                        self.braced = true;
                    }
                } else if p.expect(Tok::LBrace).is_none() {
                    return Step::Pop(Done::Failed);
                }
            }
            Some(d) => match d {
                Done::Stmt(s, d) => {
                    self.depth = self.depth.max(d);
                    // a fenced statement forwarded as a typed Error slot:
                    // THE FENCE BOUND applies at the list the same way —
                    // real statements always push
                    let last_is_error = matches!(self.stmts.last(), Some(StmtRef::Error(_)));
                    if !matches!(s, StmtRef::Error(_)) || !p.fence_dropped(last_is_error) {
                        self.stmts.push(s);
                    }
                }
                Done::If(h, d) => {
                    self.depth = self.depth.max(d);
                    self.stmts.push(StmtRef::If(h));
                }
                Done::TailExpr(e, d) => {
                    self.depth = self.depth.max(d);
                    self.tail = Some(e);
                }
                Done::Fenced(f) => {
                    // THE FENCE BOUND: after the budget overflowed, the
                    // statement list whose last slot is already an Error
                    // keeps that one and drops the fence in hand — nothing
                    // lands
                    self.depth = self.depth.max(f.depth);
                    let last_is_error = matches!(self.stmts.last(), Some(StmtRef::Error(_)));
                    if !p.fence_dropped(last_is_error) {
                        let h = p.alloc(f.error);
                        self.stmts.push(StmtRef::Error(h));
                    }
                }
                Done::Failed => {
                    // THE INITIALIZER LAW's frame contract: a statement frame
                    // fails only with its region behind the cursor — its
                    // first token is consumed, the fence covers
                    // [before .. last consumed], and the token ahead of the
                    // cursor belongs to the next statement.
                    debug_assert!(
                        p.pos() > self.before,
                        "a failed statement leaves its first token behind the \
                         cursor (before {}, at {})",
                        self.before,
                        p.pos()
                    );
                    // THE FENCE BOUND: the predicate before the fence — a
                    // dropped fence lands nothing
                    let last_is_error = matches!(self.stmts.last(), Some(StmtRef::Error(_)));
                    if !p.fence_dropped(last_is_error) {
                        let (before, mark) = (self.before, self.dmark);
                        let e = p.fence(before, mark);
                        let h = p.alloc(e);
                        self.stmts.push(StmtRef::Error(h));
                    }
                }
                _ => unreachable!("block frame receives statements"),
            },
        }
        self.next_stmt(p)
    }

    fn next_stmt(&mut self, p: &mut Parser) -> Step {
        let closed = p.eat_punct(Tok::RBrace);
        // A named declaration head at a statement boundary closes an
        // open (unclosed) block and returns to the module frame — the
        // one boundary predicate `at_decl_head` (the closure head
        // answers `None`; an unnamed head is a broken declaration kept
        // for the statement frame's refusal lane). A balanced body
        // whose own `}` is still ahead keeps the declaration in the
        // statement frame's refusal lane so the block survives.
        let decl_head = !closed
            && !p.at_eof()
            && p.at_decl_head()
            && (!self.braced || !p.closes_at_own_level_ahead());
        if closed || p.at_eof() || decl_head {
            if !closed && self.braced {
                p.err(Span::new(self.lo, self.lo + 1), UNCLOSED_BRACE_MSG);
            }
            let node = p.alloc(BlockNode {
                span: self.closed_span(p),
                // the `}` closed the block; EOF did not
                closed,
                stmts: std::mem::take(&mut self.stmts),
                tail: self.tail.take(),
            });
            return Step::Pop(Done::Block(node, Depth::wrap(self.depth, self.opener)));
        }
        self.before = p.pos();
        self.dmark = p.mark();
        Step::Push(Frame::Stmt(StmtFrame::new(p)))
    }
}
