//! The expression frame — the embedded Pratt engine: an operator
//! stack plus an operand stack of expr SLOTS, reductions popping two
//! operands and pushing one node, bottom-up (the §4 binding table).
//! v2: operands are `ExprRef` slots; a failed operand under a pending
//! operator becomes an `Error` SLOT — the binary completes with its
//! recovery fence (the recovery ladder's part tier).

use super::atom::{AtomFrame, AtomMode};
use super::lambda::LambdaFrame;
use super::type_::TypeFrame;
use super::{Depth, Done, Frame, Inbox, Step};
use crate::lexer::span::{Span, MAX_DEPTH};
use crate::lexer::token::Tok;
use crate::parser::Parser;
use crate::{AssignNode, AwaitNode, BinOp, BinaryNode, CastNode, ExprRef, TyRef, UnOp, UnaryNode};

/// how the frame was entered — `parse_expr` vs `parse_unary` in v1
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExprMode {
    /// full expression: lambdas, assignment, binary operators
    Full,
    /// one unary-level operand: prefix sweep + postfix atom only
    UnaryOnly,
}

#[derive(Clone, Copy)]
enum Pfx {
    Un(UnOp),
    Await,
}

struct OpEntry {
    op: BinOp,
    bp: u8,
    span: Span,
}

pub(crate) struct ExprFrame {
    pub(crate) mode: ExprMode,
    /// the expression node's own span start
    lo: Span,
    /// the opener span for the one depth diagnostic (a consumed `(`/`[`
    /// or assignment operator when the caller built this frame after it)
    opener: Span,
    /// active depth charge: 1 for an ordinary expression frame, 0 for an
    /// assignment RHS (the assignment node is counted by its parent frame)
    cost: u32,
    stage: ExprStage,
    ops: Vec<OpEntry>,
    operands: Vec<ExprRef>,
    /// operand depths parallel to `operands` (Pratt reductions track
    /// `1 + max(lhs, rhs)`)
    depths: Vec<Depth>,
    /// prefix operators swept for the operand being fetched
    prefixes: Vec<(Pfx, Span)>,
    /// the binding level of the last <=6-level operator shifted — the
    /// non-associativity scope for the relational operators
    last_level: u8,
    pending_assign: Option<BinOp>,
    pending_assign_span: Option<Span>,
    pending_cast_span: Option<Span>,
    /// the operand fetch's start + diag watermark (the Error slot's
    /// extent when the fetch fails under a pending operator)
    operand_pos: usize,
    operand_mark: usize,
    /// a prefix sweep already dropped excess operators: (offend span,
    /// diag mark) — the completed operand becomes one shallow fence
    prefix_fence: Option<(Span, usize)>,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExprStage {
    Start,
    /// waiting for an atom — the operand
    Operand,
    /// waiting for the cast's right-hand type
    AsTy,
    /// waiting for the right-hand side of an assignment
    AssignRhs,
}

impl ExprFrame {
    pub(crate) fn new(p: &Parser, mode: ExprMode) -> Self {
        Self::at(p, mode, p.span())
    }

    /// An expression frame built after its caller consumed the opener
    /// (paren/array/assignment operator): the consumed token anchors the
    /// depth diagnostic while the node span still starts at the inner
    /// token.
    pub(crate) fn at(p: &Parser, mode: ExprMode, opener: Span) -> Self {
        ExprFrame {
            mode,
            lo: p.span(),
            opener,
            cost: 1,
            stage: ExprStage::Start,
            ops: Vec::new(),
            operands: Vec::new(),
            depths: Vec::new(),
            prefixes: Vec::new(),
            last_level: 0,
            pending_assign: None,
            pending_assign_span: None,
            pending_cast_span: None,
            operand_pos: p.pos(),
            operand_mark: p.mark(),
            prefix_fence: None,
            inbox: Inbox::EMPTY,
        }
    }

    /// An assignment's RHS expression: its parent expression frame
    /// already counts the assignment node, so this frame charges 0.
    pub(crate) fn rhs(p: &Parser, opener: Span) -> Self {
        let mut f = Self::at(p, ExprMode::Full, opener);
        f.cost = 0;
        f
    }

    pub(crate) fn opener(&self) -> Span {
        self.opener
    }

    pub(crate) fn depth_cost(&self) -> u32 {
        self.cost
    }

    /// The driver's one write into this frame (`Frame::deliver`).
    pub(super) fn deliver(&mut self, d: Done) {
        self.inbox.deliver(d)
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        match self.inbox.take() {
            None => {
                debug_assert!(matches!(self.stage, ExprStage::Start));
                if self.mode == ExprMode::Full {
                    // closure: `function (params) -> T { .. }`
                    if p.at_closure_head() {
                        p.bump(); // function
                        self.stage = ExprStage::Operand;
                        return Step::Push(Frame::Lambda(LambdaFrame::new(self.lo)));
                    }
                }
                self.fetch_operand(p)
            }
            Some(d) => match d {
                Done::Expr(e, cd) => match self.stage {
                    ExprStage::Operand => self.operand_done(p, e, cd),
                    ExprStage::AssignRhs => self.assign_rhs_done(p, e, cd),
                    _ => unreachable!("expr frame received an operand at the wrong stage"),
                },
                Done::Ty(t, ty_depth) => {
                    // the only type the expr frame ever asks for is the
                    // `as` cast's right-hand side
                    debug_assert!(matches!(self.stage, ExprStage::AsTy));
                    self.cast_done(p, t, ty_depth)
                }
                Done::Fenced(f) => {
                    let h = p.alloc(f.error);
                    match self.stage {
                        ExprStage::Operand => {
                            let pd = Depth::poison(p.span());
                            self.operand_done(p, ExprRef::Error(h), pd)
                        }
                        ExprStage::AssignRhs => {
                            let pd = Depth::poison(p.span());
                            self.assign_rhs_done(p, ExprRef::Error(h), pd)
                        }
                        ExprStage::AsTy => {
                            self.cast_done(p, TyRef::Error(h), Depth::poison(p.span()))
                        }
                        ExprStage::Start => {
                            unreachable!("an expr frame is never resumed from its start stage")
                        }
                    }
                }
                Done::Failed => {
                    // a failed operand: under a PENDING operator it becomes
                    // an Error SLOT (the binary completes with its fence);
                    // otherwise the failure propagates to the parent's fence
                    if self.ops.is_empty() && self.stage == ExprStage::Operand {
                        return Step::Pop(Done::Failed);
                    }
                    let (pos, mark) = (self.operand_pos, self.operand_mark);
                    let e = p.fence(pos, mark);
                    let hole = ExprRef::Error(p.alloc(e));
                    let zero = Depth::new(0, p.span());
                    if self.stage == ExprStage::AssignRhs {
                        return self.assign_rhs_done(p, hole, zero);
                    }
                    self.operand_done(p, hole, zero)
                }
                _ => unreachable!("expr frame receives expressions or types"),
            },
        }
    }

    /// sweep prefix operators, then fetch an atom. The atom's lo is
    /// the OPERAND's own first token (post the prefix sweep) — an
    /// operand's nodes span the operand, never the whole expression
    /// they sit in.
    fn fetch_operand(&mut self, p: &mut Parser) -> Step {
        self.stage = ExprStage::Operand;
        self.operand_pos = p.pos();
        self.operand_mark = p.mark();
        self.prefix_fence = None;
        if let Some(f) = self.sweep(p) {
            return Step::Push(f);
        }
        let expr_cost = self.cost;
        Step::Push(Frame::Atom(
            AtomFrame::new(p.span(), AtomMode::Postfix).with_expr_cost(expr_cost),
        ))
    }

    fn sweep(&mut self, p: &mut Parser) -> Option<Frame> {
        loop {
            let pfx = match p.tok() {
                Tok::Minus => Some(Pfx::Un(UnOp::Neg)),
                Tok::Bang => Some(Pfx::Un(UnOp::Not)),
                _ if p.at_kw("await") => Some(Pfx::Await),
                _ => None,
            };
            let Some(pfx) = pfx else { break };
            // the unary chain's operators are AST parents too: past
            // MAX_DEPTH the once-only verdict fires and the excess ops
            // are consumed iteratively (no recursive descent, no cascade)
            let pushed = u32::try_from(self.prefixes.len())
                .expect("a prefix sweep holds at most MAX_DEPTH operators");
            if p.expr_depth_over_for(1, pushed + 2) {
                let sp = p.span();
                let mark = p.report_depth(sp);
                if self.prefix_fence.is_none() {
                    self.prefix_fence = Some((sp, mark));
                }
                p.bump();
                continue;
            }
            self.prefixes.push((pfx, p.span()));
            p.bump();
        }
        None
    }

    fn operand_done(&mut self, p: &mut Parser, e: ExprRef, handoff: Depth) -> Step {
        let mut e = e;
        let mut d = handoff;
        let n = u32::try_from(self.prefixes.len())
            .expect("a prefix sweep holds at most MAX_DEPTH operators");
        if let Some((off, mark)) = self.prefix_fence.take() {
            let full = Span::new(self.lo.lo, p.expr_span(e).hi.max(self.lo.lo));
            let fence = p.fence_span(full, mark);
            let h = p.alloc(fence);
            e = ExprRef::Error(h);
            d = Depth::poison(off);
            self.prefixes.clear();
        } else if p.expr_depth_over_for(self.cost, d.n) {
            // the operand itself already outran the budget (a child frame
            // fenced it): fence this occurrence too, keeping one row —
            // built at the verdict's own mark, the fence carries it.
            let full = p.expr_span(e);
            let mark = p.report_depth(if d.n > 0 { d.at } else { full });
            let fence = p.fence_span(full, mark);
            let h = p.alloc(fence);
            e = ExprRef::Error(h);
            d = Depth::poison(if d.n > 0 { d.at } else { full });
            self.prefixes.clear();
        } else if n > 0 && p.expr_depth_over_for(self.cost, d.n + n) {
            // wrapping prefixes adds one AST parent per operator: find the
            // innermost-to-outermost prefix that crosses the budget
            // (`d.n + n` cannot overflow: this branch holds `d.n <=
            // MAX_DEPTH`, and the room below is >= 0 by that same check;
            // the branch's `n > 0` guard bounds both indexes — `allowed`
            // stays below `n` because the branch's own comparison holds
            // the room strictly under `n`, so `idx` is in bounds)
            let allowed = (MAX_DEPTH - p.depth_total(self.cost, d.n)).min(n);
            let idx = (n - allowed - 1) as usize;
            let offending = self.prefixes[idx].1;
            let full = self.prefixes[0].1.to(p.expr_span(e));
            let mark = p.report_depth(offending);
            let fence = p.fence_span(full, mark);
            let h = p.alloc(fence);
            e = ExprRef::Error(h);
            d = Depth::poison(offending);
            self.prefixes.clear();
        } else {
            while let Some((pfx, sp)) = self.prefixes.pop() {
                e = match pfx {
                    Pfx::Un(op) => p.alloc(UnaryNode {
                        span: Span::new(sp.lo, p.expr_span(e).hi.max(sp.lo)),
                        op,
                        expr: e,
                    }),
                    Pfx::Await => p.alloc(AwaitNode {
                        span: Span::new(sp.lo, p.expr_span(e).hi.max(sp.lo)),
                        expr: e,
                    }),
                };
                d = Depth::wrap(d, sp);
            }
        }
        if self.mode == ExprMode::UnaryOnly {
            return Step::Pop(Done::Expr(e, d));
        }
        self.operands.push(e);
        self.depths.push(d);
        self.oploop(p)
    }

    fn assign_rhs_done(&mut self, p: &mut Parser, value: ExprRef, value_depth: Depth) -> Step {
        let target = self.operands.pop().expect("assignment without a target");
        let target_depth = self.depths.pop().unwrap_or(Depth::ZERO);
        let sp = p.expr_span(target);
        match target {
            ExprRef::Path(_) | ExprRef::Field(_) | ExprRef::Index(_) => {}
            _ => {
                p.err(
                    sp,
                    "invalid assignment target — expected a path, field, or index",
                );
            }
        }
        let op_span = self.pending_assign_span.take().unwrap_or(sp);
        let new_depth = Depth::wrap(target_depth.max(value_depth), op_span);
        if p.expr_depth_over_for(self.cost, new_depth.n) {
            let mark = p.report_depth(new_depth.at);
            let full = sp.to(p.expr_span(value));
            let e = p.fence_span(full, mark);
            let h = p.alloc(e);
            self.operands.push(ExprRef::Error(h));
            self.depths.push(Depth::poison(new_depth.at));
            return self.oploop(p);
        }
        let node = p.alloc(AssignNode {
            span: p.span_from(sp.lo),
            op: self.pending_assign,
            target,
            value,
        });
        self.operands.push(node);
        self.depths.push(new_depth);
        self.oploop(p)
    }

    fn cast_done(&mut self, p: &mut Parser, ty: TyRef, ty_depth: Depth) -> Step {
        let lhs = self.operands.pop().expect("`as` without a left-hand side");
        let lhs_depth = self.depths.pop().unwrap_or(Depth::ZERO);
        let sp = p.expr_span(lhs);
        let op_span = self.pending_cast_span.take().unwrap_or(sp);
        let new_depth = Depth::wrap(lhs_depth.max(ty_depth), op_span);
        if p.expr_depth_over_for(self.cost, new_depth.n) {
            let mark = p.report_depth(new_depth.at);
            let full = p.span_from(sp.lo);
            let e = p.fence_span(full, mark);
            let h = p.alloc(e);
            self.operands.push(ExprRef::Error(h));
            self.depths.push(Depth::poison(new_depth.at));
            return self.oploop(p);
        }
        let node = p.alloc(CastNode {
            span: p.span_from(sp.lo),
            expr: lhs,
            ty,
        });
        self.operands.push(node);
        self.depths.push(new_depth);
        self.oploop(p)
    }

    /// the operator step: shift one binary/assign operator with
    /// precedence-driven reduction, or finish by reducing everything
    fn oploop(&mut self, p: &mut Parser) -> Step {
        let (op, bp, level) = match p.tok() {
            Tok::PipePipe => (BinOp::Or, 3u8, 3u8),
            Tok::AmpAmp => (BinOp::And, 4, 4),
            Tok::EqEq => (BinOp::Eq, 5, 5),
            Tok::NotEq => (BinOp::Ne, 5, 5),
            Tok::Lt => (BinOp::Lt, 6, 6),
            Tok::Gt => (BinOp::Gt, 6, 6),
            Tok::LtEq => (BinOp::Le, 6, 6),
            Tok::GtEq => (BinOp::Ge, 6, 6),
            Tok::Pipe => (BinOp::BitOr, 7, 7),
            Tok::Caret => (BinOp::BitXor, 7, 7),
            Tok::Amp => (BinOp::BitAnd, 8, 8),
            Tok::Shl => (BinOp::Shl, 9, 9),
            Tok::Shr => (BinOp::Shr, 9, 9),
            Tok::Plus => (BinOp::Add, 10, 10),
            Tok::Minus => (BinOp::Sub, 10, 10),
            Tok::Star => (BinOp::Mul, 11, 11),
            Tok::Slash => (BinOp::Div, 11, 11),
            Tok::Percent => (BinOp::Mod, 11, 11),
            Tok::Eq => return self.shift_assign(p, None),
            Tok::PlusEq => return self.shift_assign(p, Some(BinOp::Add)),
            Tok::MinusEq => return self.shift_assign(p, Some(BinOp::Sub)),
            Tok::StarEq => return self.shift_assign(p, Some(BinOp::Mul)),
            Tok::SlashEq => return self.shift_assign(p, Some(BinOp::Div)),
            Tok::PercentEq => return self.shift_assign(p, Some(BinOp::Mod)),
            Tok::AmpEq => return self.shift_assign(p, Some(BinOp::BitAnd)),
            Tok::PipeEq => return self.shift_assign(p, Some(BinOp::BitOr)),
            Tok::CaretEq => return self.shift_assign(p, Some(BinOp::BitXor)),
            Tok::ShlEq => return self.shift_assign(p, Some(BinOp::Shl)),
            Tok::ShrEq => return self.shift_assign(p, Some(BinOp::Shr)),
            _ if p.at_kw("as") => {
                // `expr as T` — the cast's right-hand type (any type;
                // the typechecker owns the numeric-only judgement)
                let cast_span = p.span();
                p.bump(); // the `as` keyword
                self.reduce_while(p, 12);
                self.pending_cast_span = Some(cast_span);
                self.stage = ExprStage::AsTy;
                return Step::Push(Frame::Type(TypeFrame::new(p)));
            }
            _ => return self.finish_op(p),
        };
        // non-associativity scope: one relational per context
        if level == 6 && self.last_level == 6 {
            return self.finish_op(p);
        }
        let op_span = p.span();
        p.bump(); // the operator token
        self.reduce_while(p, bp);
        self.ops.push(OpEntry {
            op,
            bp,
            span: op_span,
        });
        if level <= 6 {
            self.last_level = level;
        }
        self.fetch_operand(p)
    }

    /// reduce the pending operator stack and hand the finished expression up
    fn finish_op(&mut self, p: &mut Parser) -> Step {
        while !self.ops.is_empty() {
            self.reduce_one(p);
        }
        let e = self.operands.pop().expect("expr frame without a result");
        let d = self.depths.pop().unwrap_or(Depth::ZERO);
        Step::Pop(Done::Expr(e, d))
    }

    fn shift_assign(&mut self, p: &mut Parser, op: Option<BinOp>) -> Step {
        let op_span = p.span();
        p.bump(); // the assignment operator token
        while let Some(top) = self.ops.last() {
            if top.bp <= 1 {
                break;
            }
            self.reduce_one(p);
        }
        self.last_level = 1;
        self.pending_assign = op;
        self.pending_assign_span = Some(op_span);
        self.stage = ExprStage::AssignRhs;
        Step::Push(Frame::Expr(ExprFrame::rhs(p, op_span)))
    }

    fn reduce_while(&mut self, p: &mut Parser, bp: u8) {
        while self.ops.last().map(|t| t.bp >= bp).unwrap_or(false) {
            self.reduce_one(p);
        }
    }

    fn reduce_one(&mut self, p: &mut Parser) {
        let current_cost = self.cost;
        let top = self
            .ops
            .pop()
            .expect("reduction on an empty operator stack");
        let rhs = self.operands.pop().unwrap();
        let rhs_d = self.depths.pop().unwrap_or(Depth::ZERO);
        let lhs = self.operands.pop().unwrap();
        let lhs_d = self.depths.pop().unwrap_or(Depth::ZERO);
        let new_depth = Depth::wrap(lhs_d.max(rhs_d), top.span);
        if p.expr_depth_over_for(current_cost, new_depth.n) {
            let mark = p.report_depth(new_depth.at);
            let span = p.expr_span(lhs).to(p.expr_span(rhs));
            let e = p.fence_span(span, mark);
            let h = p.alloc(e);
            self.operands.push(ExprRef::Error(h));
            self.depths.push(Depth::poison(new_depth.at));
            return;
        }
        let lo = p.expr_span(lhs).lo;
        let node = p.alloc(BinaryNode {
            span: p.span_from(lo),
            op: top.op,
            lhs,
            rhs,
        });
        self.operands.push(node);
        self.depths.push(new_depth);
    }
}
