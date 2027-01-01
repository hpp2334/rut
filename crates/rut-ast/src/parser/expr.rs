//! Expressions: the embedded Pratt engine — an operator
//! stack plus an operand stack of expr SLOTS, reductions popping two
//! operands and pushing one node, bottom-up. Binding powers follow
//! the §4 table. Atoms (primary plus postfix chains) are built by
//! `AtomFrame`; closures are keyword-headed and value generic arguments
//! are turbofish-marked (`::<...>`) — no balancing scan exists.
//!
//! v2: operands are `ExprRef` slots; a failed operand under a pending
//! operator becomes an `Error` SLOT — the binary completes with its
//! recovery fence (the recovery ladder's part tier).

use crate::lexer::span::{Span, MAX_DEPTH};
use crate::lexer::token::{FPart, FloatSuffix, FormattedStringTok, InterpolationTok, Tok, Token};
use crate::{
    ArrayLitNode, ArrayRepeatNode, AssertNode, AssignNode, AsyncBlockNode, AwaitNode, BinOp,
    BinaryNode, CallNode, CastNode, ExprRef, FPartAst, FStrNode, FieldInit, FieldNode, IfExprNode,
    IndexNode, InterpolationExpr, InterpolationRef, LambdaNode, Lit, LitNode, MethodNode, ParamRef,
    PathNode, PathSeg, RecordLitNode, SelfNode, TupleNode, TyRef, TypeidNode, UnOp, UnaryNode,
    WhenExprNode,
};

use crate::parser::frame::{Boundary, Depth, Done, FenceKind, Fenced, Frame, RecoverReq, Step};
use crate::parser::item::ParamsFrame;
use crate::parser::stmt::{BlockFrame, IfFrame, WhenFrame, STANDALONE_BLOCK_MSG};
use crate::parser::ty::TypeFrame;
use crate::parser::{is_name_reserved, is_reserved_kw, Name, Parser};

/// The interpolation-reference grammar's rows.
const INTERP_NEEDS_REF: &str = "an interpolation needs a reference";
const INTERP_HOLDS_ONE: &str = "an interpolation holds one reference — write {name}";
const INTERP_MISSING_CLOSE: &str = "expected '}' to close interpolation";

/// Can this token begin a type? The `__builtin_typeof` operand's gate —
/// the anchored malformed-operand error fires when it cannot.
fn tok_starts_type(t: &Tok) -> bool {
    matches!(t, Tok::Ident | Tok::Question | Tok::LBracket | Tok::LParen)
}

/// Format a tuple-field digit index into the stack buffer without a
/// per-occurrence heap allocation; the slice is ASCII digits.
fn decimal_u64(mut v: u64, buf: &mut [u8; 20]) -> &str {
    let mut at = buf.len();
    loop {
        at -= 1;
        buf[at] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    std::str::from_utf8(&buf[at..]).expect("decimal digits are ASCII")
}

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
            operand_pos: p.pos,
            operand_mark: p.mark(),
            prefix_fence: None,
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

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        debug_assert!(matches!(self.stage, ExprStage::Start));
        if self.mode == ExprMode::Full {
            // closure: `function (params) -> T { .. }`
            if p.at_kw("function") && matches!(p.peek(1).tok, Tok::LParen) {
                p.bump(); // function
                self.stage = ExprStage::Operand;
                return Step::Push(Frame::Lambda(LambdaFrame::new(self.lo)));
            }
        }
        self.fetch_operand(p)
    }

    /// sweep prefix operators, then fetch an atom. The atom's lo is
    /// the OPERAND's own first token (post the prefix sweep) — an
    /// operand's nodes span the operand, never the whole expression
    /// they sit in.
    fn fetch_operand(&mut self, p: &mut Parser) -> Step {
        self.stage = ExprStage::Operand;
        self.operand_pos = p.pos;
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
            let total = p
                .depth
                .saturating_add(self.prefixes.len() as u32)
                .saturating_add(1);
            if Parser::over_depth(total) {
                let sp = p.span();
                if self.prefix_fence.is_none() {
                    let mark = p.mark();
                    self.prefix_fence = Some((sp, mark));
                }
                p.report_depth(sp);
                p.bump();
                continue;
            }
            self.prefixes.push((pfx, p.span()));
            p.bump();
        }
        None
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
            Done::Expr(e) => {
                let cd = p.child_depth;
                match self.stage {
                    ExprStage::Operand => self.operand_done(p, e, cd),
                    ExprStage::AssignRhs => self.assign_rhs_done(p, e, cd),
                    _ => unreachable!("expr frame received an operand at the wrong stage"),
                }
            }
            Done::Ty(t) => {
                // the only type the expr frame ever asks for is the
                // `as` cast's right-hand side
                debug_assert!(matches!(self.stage, ExprStage::AsTy));
                self.cast_done(p, t)
            }
            Done::Fenced(f) => match self.stage {
                ExprStage::Operand => {
                    let pd = Depth::poison(p.span());
                    self.operand_done(p, ExprRef::Error(f.error), pd)
                }
                ExprStage::AssignRhs => {
                    let pd = Depth::poison(p.span());
                    self.assign_rhs_done(p, ExprRef::Error(f.error), pd)
                }
                ExprStage::AsTy => {
                    p.child_depth = Depth::poison(p.span());
                    self.cast_done(p, TyRef::Error(f.error))
                }
                ExprStage::Start => unreachable!("expr frame absorbs after start"),
            },
            Done::Failed => {
                // a failed operand: under a PENDING operator it becomes
                // an Error SLOT (the binary completes with its fence);
                // otherwise the failure propagates to the parent's fence
                if self.ops.is_empty() && self.stage == ExprStage::Operand {
                    return Step::Pop(Done::Failed);
                }
                let (pos, mark) = (self.operand_pos, self.operand_mark);
                let hole = ExprRef::Error(p.fence(pos, mark));
                let zero = Depth::new(0, p.span());
                if self.stage == ExprStage::AssignRhs {
                    return self.assign_rhs_done(p, hole, zero);
                }
                self.operand_done(p, hole, zero)
            }
            _ => unreachable!("expr frame receives expressions or types"),
        }
    }

    fn operand_done(&mut self, p: &mut Parser, e: ExprRef, child_depth: Depth) -> Step {
        let mut e = e;
        let mut d = child_depth;
        let n = self.prefixes.len() as u32;
        if let Some((off, mark)) = self.prefix_fence.take() {
            let full = Span::new(self.lo.lo, e.span(&p.ast).hi.max(self.lo.lo));
            let h = p.fence_span(full, mark);
            e = ExprRef::Error(h);
            d = Depth::poison(off);
            self.prefixes.clear();
        } else if p.expr_depth_over_for(self.cost, d.n) {
            // the operand itself already outran the budget (a child frame
            // fenced it): fence this occurrence too, keeping one row.
            let mark = p.mark();
            let full = e.span(&p.ast);
            p.report_depth(if d.n > 0 { d.at } else { full });
            let h = p.fence_span(full, mark);
            e = ExprRef::Error(h);
            d = Depth::poison(if d.n > 0 { d.at } else { full });
            self.prefixes.clear();
        } else if n > 0 && p.expr_depth_over_for(self.cost, d.n.saturating_add(n)) {
            // wrapping prefixes adds one AST parent per operator: find the
            // innermost-to-outermost prefix that crosses the budget
            let allowed = MAX_DEPTH.saturating_sub(p.depth).saturating_sub(d.n).min(n);
            let idx = (n - allowed - 1) as usize;
            let offending = self.prefixes.get(idx).map_or_else(
                || self.prefixes.first().map(|x| x.1).unwrap_or(p.span()),
                |x| x.1,
            );
            let full = self
                .prefixes
                .first()
                .map(|x| x.1.to(e.span(&p.ast)))
                .unwrap_or_else(|| e.span(&p.ast));
            let mark = p.mark();
            p.report_depth(offending);
            let h = p.fence_span(full, mark);
            e = ExprRef::Error(h);
            d = Depth::poison(offending);
            self.prefixes.clear();
        } else {
            while let Some((pfx, sp)) = self.prefixes.pop() {
                e = match pfx {
                    Pfx::Un(op) => UnaryNode {
                        span: Span::new(sp.lo, e.span(&p.ast).hi.max(sp.lo)),
                        op,
                        expr: e,
                    }
                    .allocate(&mut p.ast),
                    Pfx::Await => AwaitNode {
                        span: Span::new(sp.lo, e.span(&p.ast).hi.max(sp.lo)),
                        expr: e,
                    }
                    .allocate(&mut p.ast),
                };
                d = Depth::wrap(d, sp);
            }
        }
        if self.mode == ExprMode::UnaryOnly {
            p.child_depth = d;
            return Step::Pop(Done::Expr(e));
        }
        self.operands.push(e);
        self.depths.push(d);
        self.oploop(p)
    }

    fn assign_rhs_done(&mut self, p: &mut Parser, value: ExprRef, value_depth: Depth) -> Step {
        let target = self.operands.pop().expect("assignment without a target");
        let target_depth = self.depths.pop().unwrap_or(Depth::ZERO);
        let sp = target.span(&p.ast);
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
            let mark = p.mark();
            p.report_depth(new_depth.at);
            let full = sp.to(value.span(&p.ast));
            let h = p.fence_span(full, mark);
            self.operands.push(ExprRef::Error(h));
            self.depths.push(Depth::poison(new_depth.at));
            return self.oploop(p);
        }
        let node = AssignNode {
            span: Span::new(sp.lo, p.prev_end.max(sp.lo)),
            op: self.pending_assign,
            target,
            value,
        }
        .allocate(&mut p.ast);
        self.operands.push(node);
        self.depths.push(new_depth);
        self.oploop(p)
    }

    fn cast_done(&mut self, p: &mut Parser, ty: TyRef) -> Step {
        let lhs = self.operands.pop().expect("`as` without a left-hand side");
        let lhs_depth = self.depths.pop().unwrap_or(Depth::ZERO);
        let ty_depth = p.child_depth;
        let sp = lhs.span(&p.ast);
        let op_span = self.pending_cast_span.take().unwrap_or(sp);
        let new_depth = Depth::wrap(lhs_depth.max(ty_depth), op_span);
        if p.expr_depth_over_for(self.cost, new_depth.n) {
            let mark = p.mark();
            p.report_depth(new_depth.at);
            let full = Span::new(sp.lo, p.prev_end.max(sp.lo));
            let h = p.fence_span(full, mark);
            self.operands.push(ExprRef::Error(h));
            self.depths.push(Depth::poison(new_depth.at));
            return self.oploop(p);
        }
        let node = CastNode {
            span: Span::new(sp.lo, p.prev_end.max(sp.lo)),
            expr: lhs,
            ty,
        }
        .allocate(&mut p.ast);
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
        p.child_depth = d;
        Step::Pop(Done::Expr(e))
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
            let mark = p.mark();
            p.report_depth(new_depth.at);
            let span = lhs.span(&p.ast).to(rhs.span(&p.ast));
            let h = p.fence_span(span, mark);
            self.operands.push(ExprRef::Error(h));
            self.depths.push(Depth::poison(new_depth.at));
            return;
        }
        let lo = lhs.span(&p.ast).lo;
        let node = BinaryNode {
            span: Span::new(lo, p.prev_end.max(lo)),
            op: top.op,
            lhs,
            rhs,
        }
        .allocate(&mut p.ast);
        self.operands.push(node);
        self.depths.push(new_depth);
    }
}

// ---- atoms: primary + postfix (prec 12–13) ----

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AtomMode {
    /// primary + the postfix loop (parse_unary's operand)
    Postfix,
    /// one primary, nothing else (pattern literals use parse_primary)
    Bare,
}

pub(crate) struct AtomFrame {
    lo: Span,
    mode: AtomMode,
    stage: AtomStage,
    /// the one local AST-depth record of the expression built so far
    /// (leaf 0; every node wraps the deepest child and keeps its at).
    depth: Depth,
    /// the deepest child expression depth seen while building the
    /// current container/call/index node.
    sub_depth: Depth,
    /// the most recent postfix link / generic `<` token span (the
    /// offending operator/link for a wrap refusal).
    wrap_span: Span,
    /// deep type-argument depth in the current path/call/record head
    generic_depth: Depth,
    has_generic: bool,
    generic_open: Span,
    /// the record-literal entry's key expression, held while its value
    /// is being parsed (`None` = the next completed expression is the
    /// key)
    cur_key: Option<ExprRef>,
    /// the record entry's start token — the error entry's fence extent
    field_before: usize,
    /// the enclosing expression frame's active cost (0 for assignment RHS)
    expr_cost: u32,
}

enum AtomStage {
    Primary,
    Paren {
        open: Span,
        first: bool,
        e: Option<ExprRef>,
        elems: Vec<ExprRef>,
    },
    Array {
        elems: Vec<ExprRef>,
    },
    /// `[v; n]` — the value was parsed, the count is being fetched
    Repeat {
        value: ExprRef,
    },
    Record {
        ty: crate::TyRef,
        fields: Vec<crate::FieldInit>,
    },
    /// a `::`-chain path: segments collected so far
    PathColons {
        segs: Vec<PathSeg>,
    },
    /// `__builtin_typeof` — waiting for its one TYPE operand
    TypeidTy {
        /// the keyword's own span — the anchored parse error's extent
        lo: Span,
    },
    /// generic args on the HEAD segment (`Vec::<uint32>::from(..)`)
    PathGen {
        segs: Vec<PathSeg>,
        args: Vec<crate::TyRef>,
    },
    /// generic args on a later `::` segment (`Option::<T>::Some(x)`)
    PathSegGen {
        segs: Vec<PathSeg>,
        name: Name,
        args: Vec<crate::TyRef>,
    },
    Postfix {
        e: ExprRef,
    },
    PostDotGen {
        recv: ExprRef,
        name: crate::Name,
        args: Vec<crate::TyRef>,
    },
    PostDotCall {
        recv: ExprRef,
        name: crate::Name,
        generics: Vec<crate::TyRef>,
        args: Vec<ExprRef>,
        rparen: Option<Span>,
    },
    PostCall {
        callee: ExprRef,
        args: Vec<ExprRef>,
        rparen: Option<Span>,
    },
    PostIndex {
        recv: ExprRef,
    },
    /// `async { .. }` — the block body is being fetched
    AsyncBody {
        lo: u32,
    },
}

impl AtomFrame {
    pub(crate) fn new(lo: Span, mode: AtomMode) -> Self {
        AtomFrame {
            lo,
            mode,
            stage: AtomStage::Primary,
            depth: Depth::ZERO,
            sub_depth: Depth::ZERO,
            wrap_span: lo,
            generic_depth: Depth::ZERO,
            has_generic: false,
            generic_open: lo,
            cur_key: None,
            field_before: 0,
            expr_cost: 1,
        }
    }

    pub(crate) fn with_expr_cost(mut self, cost: u32) -> Self {
        self.expr_cost = cost;
        self
    }

    pub(crate) fn opener(&self) -> Span {
        self.lo
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        debug_assert!(matches!(self.stage, AtomStage::Primary));
        let sp = p.span();
        if matches!(p.tok(), Tok::Ident) {
            return self.ident_atom(p, sp);
        }
        match p.tok() {
            Tok::Int(v, sfx) => {
                let (v, sfx) = (*v, *sfx);
                p.bump();
                let e = LitNode {
                    span: sp,
                    lit: Lit::Int(v, sfx),
                }
                .allocate(&mut p.ast);
                self.finish(p, e)
            }
            Tok::Float(bits, sfx) => {
                let (bits, sfx) = (*bits, *sfx);
                p.bump();
                let e = LitNode {
                    span: sp,
                    lit: Lit::Float(bits, sfx),
                }
                .allocate(&mut p.ast);
                self.finish(p, e)
            }
            Tok::Str(s) => {
                // the literal payload is the one owned capture
                let s = s.clone();
                p.bump();
                let e = LitNode {
                    span: sp,
                    lit: Lit::Str(s),
                }
                .allocate(&mut p.ast);
                self.finish(p, e)
            }
            Tok::RawStr(s) => {
                let s = s.clone();
                p.bump();
                let e = LitNode {
                    span: sp,
                    lit: Lit::RawStr(s),
                }
                .allocate(&mut p.ast);
                self.finish(p, e)
            }
            Tok::Bool(b) => {
                let b = *b;
                p.bump();
                let e = LitNode {
                    span: sp,
                    lit: Lit::Bool(b),
                }
                .allocate(&mut p.ast);
                self.finish(p, e)
            }
            Tok::FormattedString(f) => {
                let f = f.clone();
                p.bump();
                Step::Push(Frame::FStr(FStrFrame::new(f, sp)))
            }
            Tok::LParen => {
                p.bump();
                self.stage = AtomStage::Paren {
                    open: sp,
                    first: true,
                    e: None,
                    elems: Vec::new(),
                };
                self.paren_top(p)
            }
            Tok::LBracket => {
                p.bump();
                self.stage = AtomStage::Array { elems: Vec::new() };
                self.array_top(p)
            }
            Tok::LBrace => {
                p.err(sp, STANDALONE_BLOCK_MSG);
                Step::Recover(RecoverReq {
                    kind: FenceKind::Expr,
                    region_lo: sp.lo,
                    offender: sp,
                    boundary: Boundary::BalancedBrace,
                })
            }
            _ => {
                let found = p.describe_here();
                p.err_here(format!("expected an expression, found {found}"));
                Step::Pop(Done::Failed)
            }
        }
    }

    /// Identifier-headed atoms and the keyword folds. Every keyword test
    /// is a borrowed match; adopted identifier spellings are interned
    /// straight from their source slice.
    fn ident_atom(&mut self, p: &mut Parser, sp: Span) -> Step {
        if p.at_kw("when") && matches!(p.peek(1).tok, Tok::LParen) {
            return Step::Push(Frame::When(WhenFrame::new(p)));
        }
        // `if (cond) { .. }` — the if ATOM (the expression form)
        if p.at_kw("if") && matches!(p.peek(1).tok, Tok::LParen) {
            return Step::Push(Frame::If(IfFrame::new(p)));
        }
        // `nil` — the empty value
        if p.at_kw("nil") {
            p.bump();
            let e = LitNode {
                span: sp,
                lit: Lit::Nil,
            }
            .allocate(&mut p.ast);
            return self.finish(p, e);
        }
        // `inf` — the infinity float literal (the ident fold, the
        // `true`/`false` precedent — no lexer keyword; the family is f64
        // END-TO-END, so the row carries the f64 suffix and no
        // f32-default question ever opens). `-inf` is unary negation on
        // this literal, folded at the const lowering. `inf` as a NAME
        // stays a plain ident — only expression position folds.
        if p.at_kw("inf") {
            p.bump();
            let e = LitNode {
                span: sp,
                lit: Lit::Float(f64::INFINITY.to_bits(), Some(FloatSuffix::F64)),
            }
            .allocate(&mut p.ast);
            return self.finish(p, e);
        }
        // `nan` — the NaN float literal (the `inf` twin), f64 END-TO-END
        // like every non-finite spelling. `-nan` is ordinary unary
        // negation; the sign bit is not surface.
        if p.at_kw("nan") {
            p.bump();
            let e = LitNode {
                span: sp,
                lit: Lit::Float(f64::NAN.to_bits(), Some(FloatSuffix::F64)),
            }
            .allocate(&mut p.ast);
            return self.finish(p, e);
        }
        // anonymous closure: handled at the expression start
        if p.at_kw("function") && matches!(p.peek(1).tok, Tok::LParen) {
            p.err_here("closures are expressions — `function (..) { .. }` cannot appear here");
        }
        if p.at_kw("self") {
            p.bump();
            let e = SelfNode { span: sp }.allocate(&mut p.ast);
            return self.finish(p, e);
        }
        // `Self { .. }` — the struct-private literal; value-position
        // `Self` falls through to the one name gate as a reserved word
        if p.at_kw("Self") && matches!(p.peek(1).tok, Tok::LBrace) {
            p.bump();
            return self.record_enter_self(p, sp);
        }
        // struct literal: `Ident {` (struct only)
        if matches!(p.peek(1).tok, Tok::LBrace) && !is_reserved_kw(p.tok_text()) {
            debug_assert!(
                matches!(p.tok(), Tok::Ident),
                "an ident atom enters with an identifier token"
            );
            let name = p.tok_text();
            let ident = p.names.intern(name);
            p.bump(); // the type ident
            return self.record_enter(p, crate::Name { ident, span: sp });
        }
        // `async { .. }` — the async block primitive
        if p.at_kw("async") && matches!(p.peek(1).tok, Tok::LBrace) {
            let lo = sp.lo;
            p.bump();
            self.stage = AtomStage::AsyncBody { lo };
            return Step::Push(Frame::Block(BlockFrame::strict(p)));
        }
        // `__builtin_typeof T` — the raw type-id value (a `u32`, folded at
        // compile time; the `__builtin_*` namespace law gates the spelling
        // to core/core_host): one TYPE operand (no call form; the operand
        // is the type grammar itself)
        if p.at_kw("__builtin_typeof") {
            p.bump();
            if !tok_starts_type(p.tok()) {
                let found = p.describe_here();
                p.err(
                    sp,
                    format!("`__builtin_typeof` needs a type operand — found {found}"),
                );
                return Step::Pop(Done::Failed);
            }
            self.stage = AtomStage::TypeidTy { lo: sp };
            return Step::Push(Frame::Type(TypeFrame::new(p)));
        }
        // every remaining ident is a path head — read it through the one
        // name gate (keyword-headed forms returned above)
        let Some(head) = p.expect_ident("a path segment") else {
            return Step::Pop(Done::Failed);
        };
        let first = PathSeg {
            name: head,
            generics: Vec::new(),
        };
        let segs = vec![first];
        // turbofish generic args on the head segment: `Vec::<float32>(1024)`
        if let Some(lt) = p.eat_turbofish() {
            self.generic_open = lt;
            self.generic_depth = Depth::ZERO;
            self.has_generic = true;
            self.stage = AtomStage::PathGen {
                segs,
                args: Vec::new(),
            };
            return self.genarg_top(p);
        }
        self.stage = AtomStage::PathColons { segs };
        self.pathcolons_top(p)
    }

    /// a completed atom: check its depth, then into the postfix loop or
    /// straight out (Bare)
    fn finish(&mut self, p: &mut Parser, e: ExprRef) -> Step {
        if p.expr_depth_over_for(self.expr_cost, self.depth.n) {
            return self.fence_over(p, self.wrap_span);
        }
        if self.mode == AtomMode::Bare {
            p.child_depth = self.depth;
            return Step::Pop(Done::Expr(e));
        }
        self.stage = AtomStage::Postfix { e };
        self.postfix_top(p)
    }

    /// The shallow fence for an over-depth expression: one verdict at
    /// the offending link/opener, consume the rest of the postfix chain
    /// balanced, and hand back a poisoned Error slot.
    fn fence_over(&mut self, p: &mut Parser, offend: Span) -> Step {
        let mark = p.mark();
        p.report_depth(offend);
        p.skim_postfix_chain();
        let full = Span::new(self.lo.lo, p.prev_end.max(self.lo.lo));
        let h = p.fence_span(full, mark);
        p.child_depth = Depth::poison(offend);
        Step::Pop(Done::Expr(ExprRef::Error(h)))
    }

    /// Check one postfix link before consuming it: it would wrap the
    /// current expression in one more AST parent.
    fn over_link(&mut self, p: &mut Parser, span: Span) -> Option<Step> {
        self.wrap_span = span;
        let new_depth = Depth::wrap(self.depth, span);
        if p.expr_depth_over_for(self.expr_cost, new_depth.n) {
            return Some(self.fence_over(p, span));
        }
        None
    }

    /// Build check for a node whose actual depth includes child depths
    /// (call args, index expression, container elements): refuse/fence
    /// if the wrapped node exceeds the budget.
    fn check_node(&mut self, p: &mut Parser, new_depth: Depth) -> Option<Step> {
        if p.expr_depth_over_for(self.expr_cost, new_depth.n) {
            let offend = self.wrap_span;
            return Some(self.fence_over(p, offend));
        }
        None
    }

    // -- postfix loop: `.name` `.name::<..>(..)` `(..)` `[..]` --

    fn postfix_top(&mut self, p: &mut Parser) -> Step {
        let mut e = match &self.stage {
            AtomStage::Postfix { e } => *e,
            _ => unreachable!("postfix loop outside the postfix stage"),
        };
        loop {
            match p.tok() {
                Tok::Dot => {
                    if let Some(step) = self.over_link(p, p.span()) {
                        return step;
                    }
                    let dot = p.bump();
                    // THE MEMBER LAW: a member name is a non-reserved
                    // identifier on its dot's OWN line. The name gate
                    // owns the reserved refusal (outranking the line
                    // rule, at the keyword's own token); the line rule
                    // owns the later-line mid-typing edge — the rung
                    // below keeps a real node at the cursor, one honest
                    // diag reports the gap, and the next statement
                    // parses whole (the trailing dot at end-of-line is
                    // the editor's shape by construction)
                    let on_line = p.member_on_line(dot.hi, p.span().lo);
                    let member = if !on_line && !p.at_reserved_kw() {
                        p.err(dot, "a member name must stay on its '.''s line");
                        None
                    } else {
                        // `.0`/`.1` — tuple field access (the int
                        // token's span IS the member's recorded span);
                        // the same line predicate gates it — a
                        // later-line index is the same mid-typing shape
                        if let Tok::Int(v, None) = p.tok() {
                            let v = *v;
                            let sp = p.bump();
                            let mut digits = [0u8; 20];
                            let ident = p.names.intern(decimal_u64(v, &mut digits));
                            Some(crate::Name { ident, span: sp })
                        } else {
                            p.expect_ident("a member name")
                        }
                    };
                    let Some(member) = member else {
                        // A reserved word refused on the dot's own line
                        // is consumed here so no statement-level
                        // `expected \`;\`` cascade follows; the
                        // later-line (trailing-dot) shape leaves its
                        // token for the follower statement.
                        if on_line && p.at_reserved_kw() {
                            p.bump();
                        }
                        let new_depth = Depth::wrap(self.depth, self.wrap_span);
                        if let Some(step) = self.check_node(p, new_depth) {
                            return step;
                        }
                        let node = MethodNode {
                            span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                            recv: e,
                            member: None,
                            generics: Vec::new(),
                            args: Vec::new(),
                            rparen: None,
                        }
                        .allocate(&mut p.ast);
                        self.depth = new_depth;
                        e = node;
                        continue;
                    };
                    if let Some(lt) = p.eat_turbofish() {
                        self.generic_open = lt;
                        self.generic_depth = Depth::ZERO;
                        self.has_generic = true;
                        self.stage = AtomStage::PostDotGen {
                            recv: e,
                            name: member,
                            args: Vec::new(),
                        };
                        return self.genarg_top(p);
                    }
                    if matches!(p.tok(), Tok::LParen) {
                        if let Some(step) = self.over_link(p, p.span()) {
                            return step;
                        }
                        p.bump();
                        self.sub_depth = Depth::ZERO;
                        self.stage = AtomStage::PostDotCall {
                            recv: e,
                            name: member,
                            generics: Vec::new(),
                            args: Vec::new(),
                            rparen: None,
                        };
                        return self.call_top(p);
                    }
                    let new_depth = Depth::wrap(self.depth, self.wrap_span);
                    if let Some(step) = self.check_node(p, new_depth) {
                        return step;
                    }
                    e = FieldNode {
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                        recv: e,
                        name: member,
                    }
                    .allocate(&mut p.ast);
                    self.depth = new_depth;
                }
                Tok::LParen => {
                    if let Some(step) = self.over_link(p, p.span()) {
                        return step;
                    }
                    p.bump();
                    self.sub_depth = Depth::ZERO;
                    self.stage = AtomStage::PostCall {
                        callee: e,
                        args: Vec::new(),
                        rparen: None,
                    };
                    return self.call_top(p);
                }
                Tok::LBracket => {
                    if let Some(step) = self.over_link(p, p.span()) {
                        return step;
                    }
                    p.bump();
                    self.sub_depth = Depth::ZERO;
                    self.stage = AtomStage::PostIndex { recv: e };
                    let open = self.wrap_span;
                    return Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, open)));
                }
                Tok::Bang => {
                    if let Some(step) = self.over_link(p, p.span()) {
                        return step;
                    }
                    // the postfix non-null assert `e!` — tightest
                    // binding, one `?` layer per `!`. Wrap the
                    // accumulated expr and CONTINUE the loop, so
                    // `f!.x()` chains (`!` rides beside `.`, `(`, `[`;
                    // `!=` maximal-munches separately in the lexer)
                    p.bump();
                    let new_depth = Depth::wrap(self.depth, self.wrap_span);
                    if let Some(step) = self.check_node(p, new_depth) {
                        return step;
                    }
                    e = AssertNode {
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                        expr: e,
                    }
                    .allocate(&mut p.ast);
                    self.depth = new_depth;
                }
                _ => {
                    p.child_depth = self.depth;
                    return Step::Pop(Done::Expr(e));
                }
            }
        }
    }

    // -- parenthesized expression: `( expr )` — no tuples --

    fn paren_top(&mut self, p: &mut Parser) -> Step {
        loop {
            if p.eat_punct(Tok::RParen) {
                let (e, elems) = match &mut self.stage {
                    AtomStage::Paren { e, elems, .. } => (e.take(), std::mem::take(elems)),
                    _ => unreachable!(),
                };
                // `(a)` groups; `(a, b)` are tuples; `()` is no value —
                // the ordinary expression error
                if elems.is_empty() {
                    let Some(v) = e else {
                        let span = Span::new(self.lo.lo, p.prev_end.max(self.lo.lo));
                        let mark = p.mark();
                        p.err(span, "expected an expression");
                        let h = p.fence_span(span, mark);
                        p.child_depth = Depth::ZERO;
                        return Step::Pop(Done::Expr(ExprRef::Error(h)));
                    };
                    self.depth = self.sub_depth;
                    self.sub_depth = Depth::ZERO;
                    return self.finish(p, v);
                }
                let mut elems = elems;
                if let Some(v) = e {
                    elems.push(v);
                }
                let new_depth = Depth::wrap(self.sub_depth, self.lo);
                if let Some(step) = self.check_node(p, new_depth) {
                    return step;
                }
                let node = TupleNode {
                    span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                    elems,
                }
                .allocate(&mut p.ast);
                self.depth = new_depth;
                self.sub_depth = Depth::ZERO;
                p.child_depth = self.depth;
                return self.finish(p, node);
            }
            let (open, first, has_e) = match &self.stage {
                AtomStage::Paren { open, first, e, .. } => (*open, *first, e.is_some()),
                _ => unreachable!(),
            };
            if !first && matches!(p.tok(), Tok::Comma) {
                // tuple element separator: fold the element, parse the next
                if has_e {
                    if let AtomStage::Paren { e, elems, .. } = &mut self.stage {
                        elems.push(e.take().unwrap());
                    }
                }
                p.bump();
                return Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, open)));
            }
            if first && matches!(p.tok(), Tok::Comma) {
                p.err_here("expected an expression");
                p.bump();
                continue;
            }
            return Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, open)));
        }
    }

    // -- array literals: `[ e1, .., en ]` and the repeat `[ v; n ]` --

    fn array_top(&mut self, p: &mut Parser) -> Step {
        if p.eat_punct(Tok::RBracket) {
            let elems = match &mut self.stage {
                AtomStage::Array { elems } => std::mem::take(elems),
                _ => unreachable!(),
            };
            let new_depth = Depth::wrap(self.sub_depth, self.lo);
            if let Some(step) = self.check_node(p, new_depth) {
                return step;
            }
            let node = ArrayLitNode {
                span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                elems,
            }
            .allocate(&mut p.ast);
            self.depth = new_depth;
            self.sub_depth = Depth::ZERO;
            p.child_depth = self.depth;
            return self.finish(p, node);
        }
        let open = self.lo;
        Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, open)))
    }

    // -- struct literal: `Name { field: expr, .. }` / `Name::<Ty> { .. }` --

    fn record_enter(&mut self, p: &mut Parser, head: crate::Name) -> Step {
        self.record_enter_gen(p, head, Vec::new())
    }

    /// `Self { .. }` — the literal's head is the `Self` TYPE node, not
    /// a path spelling
    fn record_enter_self(&mut self, p: &mut Parser, name_span: Span) -> Step {
        p.bump(); // {
        self.sub_depth = Depth::ZERO;
        self.generic_depth = Depth::ZERO;
        self.has_generic = false;
        let ty = crate::SelfTyNode { span: name_span }.allocate(&mut p.ast);
        self.stage = AtomStage::Record {
            ty,
            fields: Vec::new(),
        };
        self.record_top(p)
    }

    fn record_enter_gen(
        &mut self,
        p: &mut Parser,
        head: crate::Name,
        generics: Vec<crate::TyRef>,
    ) -> Step {
        // the type ident is consumed at every call site; its OWN token
        // span rides in as the head's `Name` — the literal's head type
        // node spans the operand's own first token
        let span = self.lo;
        self.record_enter_path(
            p,
            span,
            vec![PathSeg {
                name: head,
                generics,
            }],
        )
    }

    /// `a::b::C { .. }` / `a::Box::<T> { .. }` — the record literal's
    /// head is the multi-segment `::` path type node (written span).
    fn record_enter_path(&mut self, p: &mut Parser, span: Span, segs: Vec<PathSeg>) -> Step {
        p.bump(); // {
        self.sub_depth = Depth::ZERO;
        self.generic_depth = Depth::ZERO;
        self.has_generic = false;
        let ty = crate::TyPathNode { span, segs }.allocate(&mut p.ast);
        self.stage = AtomStage::Record {
            ty,
            fields: Vec::new(),
        };
        self.record_top(p)
    }

    /// the record-literal entry: parse the KEY expression first — a
    /// data field label and a map key are the same grammar (the head
    /// type decides which meaning the entry has)
    fn record_top(&mut self, p: &mut Parser) -> Step {
        if p.eat_punct(Tok::RBrace) {
            return self.record_pop(p);
        }
        // the literal closed at EOF: the frame still pops a real node
        // (the recovery loop must make progress — an entry cannot start
        // past the last token)
        if p.at_eof() {
            p.expect(Tok::RBrace);
            return self.record_pop(p);
        }
        self.field_before = p.pos;
        Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
    }

    /// the key (or the shorthand's own value) completed
    fn struct_key_done(&mut self, p: &mut Parser, key: ExprRef) -> Step {
        if p.eat_punct(Tok::Colon) {
            self.cur_key = Some(key);
            return Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)));
        }
        // `Head { x }` — the data shorthand: the value IS the key path
        // (a map entry always spells `key: value`)
        self.record_field_done(p, key, false, key)
    }

    fn record_field_done(
        &mut self,
        p: &mut Parser,
        key: ExprRef,
        colon: bool,
        value: ExprRef,
    ) -> Step {
        let field = field_of_key(&p.ast, key);
        match &mut self.stage {
            AtomStage::Record { fields, .. } => fields.push(FieldInit {
                key,
                field,
                colon,
                value,
            }),
            _ => unreachable!("struct field at the wrong stage"),
        }
        if p.eat_punct(Tok::Comma) {
            self.record_top(p)
        } else {
            p.expect(Tok::RBrace);
            self.record_pop(p)
        }
    }

    /// a failed entry: the one recovery transaction fences the bad
    /// entry region once (up to the `,` / enclosing `}`), and the
    /// returned Error expression rides the entry as its hole.
    fn struct_failed(&mut self, p: &mut Parser) -> Step {
        let region_lo = p
            .toks
            .get(self.field_before)
            .map(|t| t.span.lo)
            .unwrap_or_else(|| p.span().lo);
        Step::Recover(RecoverReq {
            kind: FenceKind::Expr,
            region_lo,
            offender: p.span(),
            boundary: Boundary::Comma,
        })
    }

    fn record_pop(&mut self, p: &mut Parser) -> Step {
        let (ty, fields) = match &mut self.stage {
            AtomStage::Record { ty, fields } => (*ty, std::mem::take(fields)),
            _ => unreachable!(),
        };
        let new_depth = Depth::wrap(self.depth.max(self.sub_depth), self.lo);
        if let Some(step) = self.check_node(p, new_depth) {
            return step;
        }
        let node = RecordLitNode {
            span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
            ty,
            fields,
        }
        .allocate(&mut p.ast);
        self.depth = new_depth;
        self.sub_depth = Depth::ZERO;
        p.child_depth = self.depth;
        self.finish(p, node)
    }

    // -- path building: `a::b::c` --

    fn pathcolons_top(&mut self, p: &mut Parser) -> Step {
        loop {
            if !p.eat_punct(Tok::Colon2) {
                let segs = match &mut self.stage {
                    AtomStage::PathColons { segs } => std::mem::take(segs),
                    _ => unreachable!(),
                };
                let path_span = Span::new(self.lo.lo, p.prev_end.max(self.lo.lo));
                let generic = self.has_generic;
                let path_depth = if generic {
                    Depth::wrap(self.generic_depth, self.generic_open)
                } else {
                    Depth::ZERO
                };
                self.depth = self.depth.max(path_depth);
                self.wrap_span = if generic { self.generic_open } else { self.lo };
                self.generic_depth = Depth::ZERO;
                self.has_generic = false;
                // any path head followed by `{` enters the one record
                // literal (data/map/variant construction)
                if matches!(p.tok(), Tok::LBrace) {
                    return self.record_enter_path(p, path_span, segs);
                }
                let node = PathNode {
                    span: path_span,
                    segs,
                }
                .allocate(&mut p.ast);
                return self.finish(p, node);
            }
            let Some(name) = p.expect_ident("a path segment") else {
                // a reserved word refused as the segment is consumed
                // so no statement-level `;` cascade follows at the same
                // token; the empty typing edge (`Color::`) leaves its
                // token for the cursor's completion walk
                if p.at_reserved_kw() {
                    p.bump();
                }
                // the incomplete rung: the path continues (`Color::`
                // at the typing edge) — the partial path keeps a real
                // node at the cursor instead of fencing
                let segs = match &mut self.stage {
                    AtomStage::PathColons { segs } => std::mem::take(segs),
                    _ => Vec::new(),
                };
                let node = PathNode {
                    span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                    segs,
                }
                .allocate(&mut p.ast);
                let generic = self.has_generic;
                let path_depth = if generic {
                    Depth::wrap(self.generic_depth, self.generic_open)
                } else {
                    Depth::ZERO
                };
                self.depth = self.depth.max(path_depth);
                self.wrap_span = if generic { self.generic_open } else { self.lo };
                self.generic_depth = Depth::ZERO;
                self.has_generic = false;
                return self.finish(p, node);
            };
            if let Some(lt) = p.eat_turbofish() {
                self.generic_open = lt;
                self.has_generic = true;
                let segs = match &mut self.stage {
                    AtomStage::PathColons { segs } => std::mem::take(segs),
                    _ => unreachable!(),
                };
                self.stage = AtomStage::PathSegGen {
                    segs,
                    name,
                    args: Vec::new(),
                };
                return self.genarg_top(p);
            }
            if let AtomStage::PathColons { segs } = &mut self.stage {
                segs.push(PathSeg {
                    name,
                    generics: Vec::new(),
                });
            }
        }
    }

    /// generic-argument list top: `>` finishes, otherwise fetch an arg
    fn genarg_top(&mut self, p: &mut Parser) -> Step {
        if p.eat_punct(Tok::Gt) {
            return self.genarg_done(p);
        }
        if self.generic_missing_close(p) {
            return Step::Pop(Done::Failed);
        }
        let open = self.generic_open;
        Step::Push(Frame::Type(TypeFrame::at(p, open)))
    }

    /// A generic-argument list that reaches a statement boundary
    /// (`;` / enclosing `}`) without its closing `>` is one located
    /// refusal at the `<` opener, never a binary-comparison fallback.
    fn generic_missing_close(&mut self, p: &mut Parser) -> bool {
        if matches!(p.tok(), Tok::Semi | Tok::RBrace | Tok::LBrace) {
            let lt = self.generic_open;
            p.err(lt, "expected '>' to close type arguments");
            true
        } else {
            false
        }
    }

    fn genarg_after_arg(&mut self, p: &mut Parser) -> Step {
        if p.eat_punct(Tok::Comma) {
            self.genarg_top(p)
        } else if self.generic_missing_close(p) {
            Step::Pop(Done::Failed)
        } else {
            p.expect_gt();
            self.genarg_done(p)
        }
    }

    fn genarg_done(&mut self, p: &mut Parser) -> Step {
        match &mut self.stage {
            AtomStage::PathGen { segs, args } => {
                let args = std::mem::take(args);
                let mut segs = std::mem::take(segs);
                segs[0].generics = args;
                // `Name::<Ty> { .. }` and `a::Name::<Ty> { .. }` both
                // leave through the path-colon exit's `{` check
                self.stage = AtomStage::PathColons { segs };
                self.pathcolons_top(p)
            }
            AtomStage::PathSegGen { segs, name, args } => {
                let args = std::mem::take(args);
                let name = *name;
                let mut segs = std::mem::take(segs);
                segs.push(PathSeg {
                    name,
                    generics: args,
                });
                self.stage = AtomStage::PathColons { segs };
                self.pathcolons_top(p)
            }
            AtomStage::PostDotGen { recv, name, args } => {
                let recv = *recv;
                let name = *name;
                let generics = std::mem::take(args);
                if matches!(p.tok(), Tok::LParen) {
                    if let Some(step) = self.over_link(p, p.span()) {
                        return step;
                    }
                    p.bump();
                    self.sub_depth = Depth::ZERO;
                    if self.has_generic {
                        self.wrap_span = self.generic_open;
                    }
                    self.stage = AtomStage::PostDotCall {
                        recv,
                        name,
                        generics,
                        args: Vec::new(),
                        rparen: None,
                    };
                    self.call_top(p)
                } else {
                    if self.has_generic {
                        self.wrap_span = self.generic_open;
                    }
                    let new_depth = Depth::wrap(self.depth.max(self.generic_depth), self.wrap_span);
                    if let Some(step) = self.check_node(p, new_depth) {
                        return step;
                    }
                    let node = FieldNode {
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                        recv,
                        name,
                    }
                    .allocate(&mut p.ast);
                    self.depth = new_depth;
                    self.generic_depth = Depth::ZERO;
                    self.has_generic = false;
                    self.stage = AtomStage::Postfix { e: node };
                    self.postfix_top(p)
                }
            }
            _ => unreachable!("generic args at the wrong stage"),
        }
    }

    /// call-argument list top: `)` finishes, otherwise an expression
    fn call_top(&mut self, p: &mut Parser) -> Step {
        if matches!(p.tok(), Tok::RParen) {
            self.record_rparen(p.expect(Tok::RParen));
            return self.call_done(p);
        }
        let open = self.wrap_span;
        Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, open)))
    }

    fn call_after_arg(&mut self, p: &mut Parser) -> Step {
        if p.eat_punct(Tok::Comma) {
            self.call_top(p)
        } else {
            self.record_rparen(p.expect(Tok::RParen));
            self.call_done(p)
        }
    }

    /// the closer lands — `Some` (complete) or `None` (the incomplete
    /// shape rides on)
    fn record_rparen(&mut self, rp: Option<Span>) {
        match &mut self.stage {
            AtomStage::PostCall { rparen, .. } | AtomStage::PostDotCall { rparen, .. } => {
                *rparen = rp;
            }
            _ => unreachable!("call closer at the wrong stage"),
        }
    }

    /// a failed operand inside a free call — the partial call node
    /// (args so far, `rparen: None`) keeps the tree real at the cursor
    fn call_failed_partial(&mut self, p: &mut Parser) -> Step {
        let stage = std::mem::replace(&mut self.stage, AtomStage::Primary);
        let AtomStage::PostCall {
            callee,
            args,
            rparen,
        } = stage
        else {
            unreachable!("call failure at the wrong stage")
        };
        if self.has_generic {
            self.wrap_span = self.generic_open;
        }
        let new_depth = Depth::wrap(
            self.depth.max(self.sub_depth).max(self.generic_depth),
            self.wrap_span,
        );
        if let Some(step) = self.check_node(p, new_depth) {
            return step;
        }
        self.generic_depth = Depth::ZERO;
        self.has_generic = false;
        let node = CallNode {
            span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
            callee,
            args,
            rparen,
        }
        .allocate(&mut p.ast);
        self.depth = new_depth;
        self.sub_depth = Depth::ZERO;
        self.stage = AtomStage::Postfix { e: node };
        self.postfix_top(p)
    }

    /// a failed operand inside a member call (or its generic args) —
    /// the partial method shape, member present when it parsed
    fn dotcall_failed_partial(&mut self, p: &mut Parser) -> Step {
        let stage = std::mem::replace(&mut self.stage, AtomStage::Primary);
        let (recv, member, generics, args, rparen) = match stage {
            AtomStage::PostDotCall {
                recv,
                name,
                generics,
                args,
                rparen,
            } => (recv, Some(name), generics, args, rparen),
            AtomStage::PostDotGen { recv, name, args } => {
                (recv, Some(name), args, Vec::new(), None)
            }
            _ => unreachable!("member-call failure at the wrong stage"),
        };
        if self.has_generic {
            self.wrap_span = self.generic_open;
        }
        let new_depth = Depth::wrap(
            self.depth.max(self.sub_depth).max(self.generic_depth),
            self.wrap_span,
        );
        if let Some(step) = self.check_node(p, new_depth) {
            return step;
        }
        self.generic_depth = Depth::ZERO;
        self.has_generic = false;
        let node = MethodNode {
            span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
            recv,
            member,
            generics,
            args,
            rparen,
        }
        .allocate(&mut p.ast);
        self.depth = new_depth;
        self.sub_depth = Depth::ZERO;
        self.stage = AtomStage::Postfix { e: node };
        self.postfix_top(p)
    }

    fn call_done(&mut self, p: &mut Parser) -> Step {
        match &mut self.stage {
            AtomStage::PostCall {
                callee,
                args,
                rparen,
            } => {
                let callee = *callee;
                let args = std::mem::take(args);
                let rparen = *rparen;
                if self.has_generic {
                    self.wrap_span = self.generic_open;
                }
                let new_depth = Depth::wrap(
                    self.depth.max(self.sub_depth).max(self.generic_depth),
                    self.wrap_span,
                );
                if let Some(step) = self.check_node(p, new_depth) {
                    return step;
                }
                self.generic_depth = Depth::ZERO;
                self.has_generic = false;
                let node = CallNode {
                    span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                    callee,
                    args,
                    rparen,
                }
                .allocate(&mut p.ast);
                self.depth = new_depth;
                self.sub_depth = Depth::ZERO;
                self.stage = AtomStage::Postfix { e: node };
                self.postfix_top(p)
            }
            AtomStage::PostDotCall {
                recv,
                name,
                generics,
                args,
                rparen,
            } => {
                let recv = *recv;
                let name = *name;
                let generics = std::mem::take(generics);
                let args = std::mem::take(args);
                let rparen = *rparen;
                if self.has_generic {
                    self.wrap_span = self.generic_open;
                }
                let new_depth = Depth::wrap(
                    self.depth.max(self.sub_depth).max(self.generic_depth),
                    self.wrap_span,
                );
                if let Some(step) = self.check_node(p, new_depth) {
                    return step;
                }
                self.generic_depth = Depth::ZERO;
                self.has_generic = false;
                let node = MethodNode {
                    span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                    recv,
                    member: Some(name),
                    generics,
                    args,
                    rparen,
                }
                .allocate(&mut p.ast);
                self.depth = new_depth;
                self.sub_depth = Depth::ZERO;
                self.stage = AtomStage::Postfix { e: node };
                self.postfix_top(p)
            }
            _ => unreachable!("call args at the wrong stage"),
        }
    }

    /// A depth-fenced child is terminal for its container: close with a
    /// partial/error node (or hand the error up) instead of re-pushing
    /// another child at the same token.
    fn absorb_fenced(&mut self, p: &mut Parser, f: Fenced) -> Step {
        if !f.depth_fenced {
            // an ordinary grammar-recovery fence is a leaf error, not a
            // depth refusal: never poison the depth account
            p.child_depth = Depth::ZERO;
            return match self.stage {
                AtomStage::AsyncBody { .. } => {
                    let b = p.shallow_block(f.error);
                    self.absorb(p, Done::Block(b))
                }
                AtomStage::TypeidTy { .. }
                | AtomStage::PathGen { .. }
                | AtomStage::PathSegGen { .. }
                | AtomStage::PostDotGen { .. } => self.absorb(p, Done::Ty(TyRef::Error(f.error))),
                _ => self.absorb(p, Done::Expr(ExprRef::Error(f.error))),
            };
        }
        match self.stage {
            AtomStage::AsyncBody { .. } => {
                let b = p.shallow_block(f.error);
                self.absorb(p, Done::Block(b))
            }
            AtomStage::TypeidTy { .. }
            | AtomStage::PathGen { .. }
            | AtomStage::PathSegGen { .. }
            | AtomStage::PostDotGen { .. } => self.absorb_terminal_ty(p, TyRef::Error(f.error)),
            _ => self.absorb_terminal_expr(p, ExprRef::Error(f.error)),
        }
    }

    /// Leave a container with a poison depth and no further child push.
    fn leave_terminal(&mut self, p: &mut Parser, node: ExprRef, poison: Depth) -> Step {
        self.depth = poison;
        p.child_depth = poison;
        Step::Pop(Done::Expr(node))
    }

    /// Consume the remainder of a terminal container up to its own
    /// closer (or the enclosing statement boundary) without parsing or
    /// pushing another child. Never consumes an enclosing closer.
    fn consume_terminal_tail(p: &mut Parser, close: Tok) {
        loop {
            if *p.tok() == close {
                p.bump();
                return;
            }
            match p.tok() {
                Tok::Comma => {
                    p.bump();
                }
                Tok::Eof | Tok::Semi | Tok::RParen | Tok::RBracket | Tok::RBrace => return,
                _ => p.skim_expr_rest(),
            }
        }
    }

    fn absorb_terminal_ty(&mut self, p: &mut Parser, t: TyRef) -> Step {
        let poison = Depth::poison(p.span());
        p.child_depth = poison;
        let span = Span::new(self.lo.lo, p.prev_end.max(self.lo.lo));
        let node = match &mut self.stage {
            AtomStage::TypeidTy { lo } => TypeidNode {
                span: Span::new(lo.lo, p.prev_end.max(lo.lo)),
                ty: t,
            }
            .allocate(&mut p.ast),
            AtomStage::PathGen { segs, args } => {
                let mut segs = std::mem::take(segs);
                let mut generics = std::mem::take(args);
                generics.push(t);
                segs[0].generics = generics;
                PathNode { span, segs }.allocate(&mut p.ast)
            }
            AtomStage::PathSegGen { segs, name, args } => {
                let mut segs = std::mem::take(segs);
                let mut generics = std::mem::take(args);
                generics.push(t);
                segs.push(PathSeg {
                    name: *name,
                    generics,
                });
                PathNode { span, segs }.allocate(&mut p.ast)
            }
            AtomStage::PostDotGen { recv, name, args } => {
                let mut generics = std::mem::take(args);
                generics.push(t);
                MethodNode {
                    span,
                    recv: *recv,
                    member: Some(*name),
                    generics,
                    args: Vec::new(),
                    rparen: None,
                }
                .allocate(&mut p.ast)
            }
            _ => unreachable!("terminal type at a non-type atom stage"),
        };
        self.leave_terminal(p, node, poison)
    }

    fn absorb_terminal_expr(&mut self, p: &mut Parser, e: ExprRef) -> Step {
        let poison = Depth::poison(p.span());
        p.child_depth = poison;
        let span = Span::new(self.lo.lo, p.prev_end.max(self.lo.lo));
        match &mut self.stage {
            AtomStage::Primary | AtomStage::Postfix { .. } | AtomStage::PathColons { .. } => {
                self.leave_terminal(p, e, poison)
            }
            AtomStage::AsyncBody { .. } | AtomStage::TypeidTy { .. } => {
                unreachable!("terminal expression at a non-expression atom stage")
            }
            AtomStage::Paren {
                first,
                e: slot,
                elems,
                ..
            } => {
                let first = *first;
                let slot = slot.take();
                let mut all = std::mem::take(elems);
                let result = if first && slot.is_none() && all.is_empty() {
                    e
                } else {
                    if let Some(v) = slot {
                        all.push(v);
                    }
                    all.push(e);
                    TupleNode { span, elems: all }.allocate(&mut p.ast)
                };
                Self::consume_terminal_tail(p, Tok::RParen);
                self.leave_terminal(p, result, poison)
            }
            AtomStage::Array { elems } => {
                let mut elems = std::mem::take(elems);
                elems.push(e);
                Self::consume_terminal_tail(p, Tok::RBracket);
                let node = ArrayLitNode { span, elems }.allocate(&mut p.ast);
                self.leave_terminal(p, node, poison)
            }
            AtomStage::Repeat { value } => {
                let value = *value;
                Self::consume_terminal_tail(p, Tok::RBracket);
                let node = ArrayRepeatNode {
                    span,
                    value,
                    count: e,
                }
                .allocate(&mut p.ast);
                self.leave_terminal(p, node, poison)
            }
            AtomStage::Record { ty, fields } => {
                let ty = *ty;
                let mut fields = std::mem::take(fields);
                let cur_key = self.cur_key.take();
                if let Some(key) = cur_key {
                    let field = field_of_key(&p.ast, key);
                    fields.push(FieldInit {
                        key,
                        field,
                        colon: true,
                        value: e,
                    });
                } else if fields.is_empty() {
                    Self::consume_terminal_tail(p, Tok::RBrace);
                    return self.leave_terminal(p, e, poison);
                }
                Self::consume_terminal_tail(p, Tok::RBrace);
                let node = RecordLitNode { span, ty, fields }.allocate(&mut p.ast);
                self.leave_terminal(p, node, poison)
            }
            AtomStage::PostCall { callee, args, .. } => {
                let callee = *callee;
                let mut args = std::mem::take(args);
                args.push(e);
                let rparen = matches!(p.tok(), Tok::RParen).then(|| p.span());
                Self::consume_terminal_tail(p, Tok::RParen);
                let node = CallNode {
                    span,
                    callee,
                    args,
                    rparen,
                }
                .allocate(&mut p.ast);
                self.leave_terminal(p, node, poison)
            }
            AtomStage::PostDotCall {
                recv,
                name,
                generics,
                args,
                ..
            } => {
                let recv = *recv;
                let name = *name;
                let generics = std::mem::take(generics);
                let mut args = std::mem::take(args);
                args.push(e);
                let rparen = matches!(p.tok(), Tok::RParen).then(|| p.span());
                Self::consume_terminal_tail(p, Tok::RParen);
                let node = MethodNode {
                    span,
                    recv,
                    member: Some(name),
                    generics,
                    args,
                    rparen,
                }
                .allocate(&mut p.ast);
                self.leave_terminal(p, node, poison)
            }
            AtomStage::PostDotGen { .. }
            | AtomStage::PathGen { .. }
            | AtomStage::PathSegGen { .. } => {
                let ExprRef::Error(h) = e else {
                    unreachable!("terminal expression at a type-arg stage is an error fence")
                };
                self.absorb_terminal_ty(p, TyRef::Error(h))
            }
            AtomStage::PostIndex { recv } => {
                let recv = *recv;
                Self::consume_terminal_tail(p, Tok::RBracket);
                let node = IndexNode { span, recv, idx: e }.allocate(&mut p.ast);
                self.leave_terminal(p, node, poison)
            }
        }
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
            // the async block's body landed: the block IS the expression
            Done::Block(b) => match self.stage {
                AtomStage::AsyncBody { lo } => {
                    let e = AsyncBlockNode {
                        span: Span::new(lo, p.prev_end.max(lo)),
                        body: b,
                    }
                    .allocate(&mut p.ast);
                    self.depth = Depth::wrap(p.child_depth, self.lo);
                    self.finish(p, e)
                }
                _ => unreachable!("atom frame received a block outside the async body"),
            },
            Done::Expr(e) => {
                let cd = p.child_depth;
                if cd.is_poisoned() {
                    return self.absorb_terminal_expr(p, e);
                }
                match &mut self.stage {
                    AtomStage::Primary => {
                        self.depth = self.depth.max(cd);
                        self.finish(p, e)
                    }
                    AtomStage::AsyncBody { .. } => {
                        unreachable!("atom frame received an expr inside the async body")
                    }
                    AtomStage::TypeidTy { .. } => {
                        unreachable!("atom frame received an expr inside the type operand")
                    }
                    AtomStage::Paren {
                        first,
                        e: slot,
                        elems,
                        ..
                    } => {
                        self.sub_depth = self.sub_depth.max(cd);
                        if *first {
                            *slot = Some(e);
                            *first = false;
                        } else {
                            elems.push(e);
                        }
                        self.paren_top(p)
                    }
                    AtomStage::Array { elems } => {
                        self.sub_depth = self.sub_depth.max(cd);
                        elems.push(e);
                        // `;` switches to the repeat form `[ v; n ]`
                        if matches!(p.tok(), Tok::Semi) {
                            let semi = p.bump();
                            let value = elems.pop().expect("repeat value");
                            self.stage = AtomStage::Repeat { value };
                            return Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, semi)));
                        }
                        if p.eat_punct(Tok::Comma) {
                            self.array_top(p)
                        } else {
                            p.expect(Tok::RBracket);
                            let elems = std::mem::take(elems);
                            let new_depth = Depth::wrap(self.sub_depth, self.lo);
                            if let Some(step) = self.check_node(p, new_depth) {
                                return step;
                            }
                            let node = ArrayLitNode {
                                span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                                elems,
                            }
                            .allocate(&mut p.ast);
                            self.depth = new_depth;
                            self.sub_depth = Depth::ZERO;
                            p.child_depth = self.depth;
                            self.finish(p, node)
                        }
                    }
                    AtomStage::Repeat { value } => {
                        self.sub_depth = self.sub_depth.max(cd);
                        let value = *value;
                        p.expect(Tok::RBracket);
                        let new_depth = Depth::wrap(self.sub_depth, self.lo);
                        if let Some(step) = self.check_node(p, new_depth) {
                            return step;
                        }
                        let node = ArrayRepeatNode {
                            span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                            value,
                            count: e,
                        }
                        .allocate(&mut p.ast);
                        self.depth = new_depth;
                        self.sub_depth = Depth::ZERO;
                        p.child_depth = self.depth;
                        self.finish(p, node)
                    }
                    AtomStage::Record { .. } => {
                        self.sub_depth = self.sub_depth.max(cd);
                        match self.cur_key.take() {
                            Some(key) => self.record_field_done(p, key, true, e),
                            None => self.struct_key_done(p, e),
                        }
                    }
                    AtomStage::PostCall { args, .. } | AtomStage::PostDotCall { args, .. } => {
                        self.sub_depth = self.sub_depth.max(cd);
                        args.push(e);
                        self.call_after_arg(p)
                    }
                    AtomStage::PostIndex { recv } => {
                        self.sub_depth = cd;
                        let recv = *recv;
                        p.expect(Tok::RBracket);
                        let new_depth = Depth::wrap(self.depth.max(self.sub_depth), self.wrap_span);
                        if let Some(step) = self.check_node(p, new_depth) {
                            return step;
                        }
                        let node = IndexNode {
                            span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                            recv,
                            idx: e,
                        }
                        .allocate(&mut p.ast);
                        self.depth = new_depth;
                        self.sub_depth = Depth::ZERO;
                        self.stage = AtomStage::Postfix { e: node };
                        self.postfix_top(p)
                    }
                    AtomStage::PathGen { .. }
                    | AtomStage::PathSegGen { .. }
                    | AtomStage::PostDotGen { .. }
                    | AtomStage::Postfix { .. }
                    | AtomStage::PathColons { .. } => {
                        unreachable!("atom frame received an operand at the wrong stage")
                    }
                }
            }
            Done::Ty(t) => {
                if p.child_depth.is_poisoned() {
                    return self.absorb_terminal_ty(p, t);
                }
                match &mut self.stage {
                    AtomStage::TypeidTy { lo } => {
                        let lo = *lo;
                        let node = TypeidNode {
                            span: Span::new(lo.lo, p.prev_end.max(lo.lo)),
                            ty: t,
                        }
                        .allocate(&mut p.ast);
                        let ty_depth = p.child_depth;
                        self.depth = self.depth.max(Depth::wrap(ty_depth, self.lo));
                        return self.finish(p, node);
                    }
                    AtomStage::PathGen { args, .. }
                    | AtomStage::PathSegGen { args, .. }
                    | AtomStage::PostDotGen { args, .. } => {
                        self.has_generic = true;
                        self.generic_depth = self.generic_depth.max(p.child_depth);
                        args.push(t);
                    }
                    _ => unreachable!("atom frame received a type at the wrong stage"),
                }
                self.genarg_after_arg(p)
            }
            Done::WhenParts { scrut, arms } => {
                debug_assert!(matches!(self.stage, AtomStage::Primary));
                self.depth = p.child_depth;
                let node = WhenExprNode {
                    span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                    scrut,
                    arms,
                }
                .allocate(&mut p.ast);
                self.finish(p, node)
            }
            Done::If(h) => {
                debug_assert!(matches!(self.stage, AtomStage::Primary));
                self.depth = p.child_depth;
                // the if frame minted the statement node; its field set
                // IS the expression's — re-mint as an expression. An
                // `else if` chain stays `ElseBranch::If` — statement
                // handles all the way down.
                let n = h.get(&p.ast);
                let node = IfExprNode {
                    span: n.span,
                    cond: n.cond,
                    then: n.then,
                    els: n.els,
                }
                .allocate(&mut p.ast);
                self.finish(p, node)
            }
            Done::Fenced(f) => self.absorb_fenced(p, f),
            Done::Failed => match self.stage {
                AtomStage::Paren { first, .. } => {
                    // v1: a failed first element re-enters the loop top;
                    // a failed later element ends the parenthesized form
                    if first {
                        if let AtomStage::Paren { first, .. } = &mut self.stage {
                            *first = false;
                        }
                        self.paren_top(p)
                    } else {
                        let e = match &mut self.stage {
                            AtomStage::Paren { e, .. } => e.take(),
                            _ => unreachable!(),
                        };
                        match e {
                            Some(v) => self.finish(p, v),
                            None => Step::Pop(Done::Failed),
                        }
                    }
                }
                // the incomplete rung: a failed operand INSIDE a call
                // still yields the partial call shape (the args so
                // far, `rparen: None`) — the tree keeps a real node at
                // the typing edge instead of a block-level fence
                AtomStage::PostCall { .. } => self.call_failed_partial(p),
                AtomStage::PostDotCall { .. } | AtomStage::PostDotGen { .. } => {
                    self.dotcall_failed_partial(p)
                }
                AtomStage::Record { .. } => self.struct_failed(p),
                // a `__builtin_typeof` whose type operand failed
                // mid-parse: the child frame already diagnosed — the
                // failure propagates
                AtomStage::TypeidTy { .. } => Step::Pop(Done::Failed),
                _ => Step::Pop(Done::Failed),
            },
            _ => unreachable!("atom frame receives expressions, types, or when/if parts"),
        }
    }
}

/// A record entry's key as a data field name: a bare single-segment
/// path with no generic arguments. Every other key expression (a map
/// alias head, a literal, a call, …) is not a field label.
fn field_of_key(ast: &crate::Ast, key: ExprRef) -> Option<crate::Name> {
    let ExprRef::Path(h) = key else {
        return None;
    };
    let segs = &h.get(ast).segs;
    if segs.len() == 1 && segs[0].generics.is_empty() {
        Some(segs[0].name)
    } else {
        None
    }
}

// ---- lambdas: `function ( params ) (-> Type)? { ... }` ----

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
            Done::Members(ps) => {
                self.params = Some(ps);
                self.after_params(p)
            }
            Done::Ty(t) => {
                self.ret = Some(t);
                self.body(p)
            }
            Done::Expr(e) => {
                self.body = p.child_depth;
                Step::Pop(Done::Expr(self.mk(p, e)))
            }
            Done::Block(b) => {
                self.body = p.child_depth;
                Step::Pop(Done::Expr(self.mk(p, ExprRef::Block(b))))
            }
            Done::Fenced(f) => match f.kind {
                FenceKind::Ty => {
                    self.ret = Some(TyRef::Error(f.error));
                    self.body(p)
                }
                FenceKind::Block => {
                    let b = p.shallow_block(f.error);
                    self.body = p.child_depth;
                    Step::Pop(Done::Expr(self.mk(p, ExprRef::Block(b))))
                }
                _ => {
                    self.body = Depth::ZERO;
                    Step::Pop(Done::Expr(self.mk(p, ExprRef::Error(f.error))))
                }
            },
            Done::Failed => Step::Pop(Done::Failed),
            _ => unreachable!("lambda frame receives params/types/exprs"),
        }
    }

    fn mk(&mut self, p: &mut Parser, body: ExprRef) -> ExprRef {
        let params = self.params.take().expect("lambda without params");
        let params_depth = params
            .iter()
            .filter_map(|pr| match pr {
                crate::ParamRef::Param(h) => h.get(&p.ast).ty,
                _ => None,
            })
            .fold(Depth::ZERO, |m, t| {
                m.max(crate::parser::ty::ty_ref_depth(&p.ast, t))
            });
        let ret = self.ret.take();
        let ret_depth = ret
            .map(|t| crate::parser::ty::ty_ref_depth(&p.ast, t))
            .unwrap_or(Depth::ZERO);
        let child = self.body.max(params_depth).max(ret_depth);
        let depth = Depth::wrap(child, self.sp);
        let node = LambdaNode {
            span: Span::new(self.sp.lo, p.prev_end.max(self.sp.lo)),
            params,
            ret,
            body,
        }
        .allocate(&mut p.ast);
        p.child_depth = depth;
        node
    }
}

// ---- f-strings: one scoped cursor over each interpolation's tokens ----

pub(crate) struct FStrFrame {
    sp: Span,
    parts_in: Vec<FPart>,
    parts: Vec<FPartAst>,
}

impl FStrFrame {
    pub(crate) fn new(f: FormattedStringTok, sp: Span) -> Self {
        FStrFrame {
            sp,
            parts_in: f.parts,
            parts: Vec::new(),
        }
    }

    pub(crate) fn opener(&self) -> Span {
        self.sp
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        // the owned parts move out once — no per-part token clone
        for part in std::mem::take(&mut self.parts_in) {
            match part {
                FPart::Lit(s) => self.parts.push(FPartAst::Lit(s)),
                FPart::Interpolation(tok) => {
                    let interp = parse_interpolation(p, tok);
                    self.parts.push(FPartAst::Interpolation(interp));
                }
            }
        }
        // The structural FStrNode is the one AST parent; interpolation
        // references are its Path/Self leaf children (no expression
        // frame is pushed for them).
        p.child_depth = Depth::new(1, self.sp);
        Step::Pop(Done::Expr(
            FStrNode {
                span: self.sp,
                parts: std::mem::take(&mut self.parts),
            }
            .allocate(&mut p.ast),
        ))
    }

    pub(crate) fn absorb(&mut self, _p: &mut Parser, d: Done) -> Step {
        unreachable!("f-string frame parses its interpolation references directly: {d:?}")
    }
}

/// The interpolation-reference production `Reference := 'self' | Path`
/// over one `InterpolationTok`'s ordinary token window — a scoped typed
/// cursor local to this call; the outer `Parser` token stream/cursor is
/// untouched. One diagnostic at the offending token/opener, an
/// `InterpolationRef::Error` target, never `Lit("")`.
fn parse_interpolation(p: &mut Parser, tok: InterpolationTok) -> crate::Handle<InterpolationExpr> {
    let span = tok.span;
    let body = &tok.tokens[..];
    // a closed interpolation's span includes its `}` byte (the lexer
    // leaves the closing brace out of the token list); an unterminated
    // one's span stops at its last token's end.
    let last_end = body.last().map(|t| t.span.hi).unwrap_or(span.lo + 1);
    let closed = span.hi > last_end;

    let mut fail: Option<(Span, String)> = None;
    let mut target: Option<InterpolationRef> = None;
    if !closed {
        fail = Some((
            Span::new(span.lo, span.lo + 1),
            INTERP_MISSING_CLOSE.to_string(),
        ));
    } else if body.is_empty() {
        fail = Some((span, INTERP_NEEDS_REF.to_string()));
    } else {
        let first = &body[0];
        let first_text = p.text(first.span);
        match &first.tok {
            Tok::Ident if first_text == "self" => {
                if body.len() > 1 {
                    fail = Some((body[1].span, INTERP_HOLDS_ONE.to_string()));
                } else {
                    let node = p.ast.alloc(SelfNode { span: first.span });
                    target = Some(InterpolationRef::Self_(node));
                }
            }
            Tok::Ident if !is_name_reserved(first_text) => {
                let mut seg_tokens: Vec<&Token> = vec![first];
                let mut i = 1usize;
                let mut bad: Option<(Span, String)> = None;
                while i < body.len() && body[i].tok == Tok::Colon2 {
                    if i + 1 >= body.len() {
                        bad = Some((body[i].span, INTERP_HOLDS_ONE.to_string()));
                        break;
                    }
                    match &body[i + 1].tok {
                        Tok::Ident => {
                            let seg = p.text(body[i + 1].span);
                            if is_name_reserved(seg) || seg == "self" {
                                bad = Some((body[i + 1].span, INTERP_HOLDS_ONE.to_string()));
                                break;
                            }
                            seg_tokens.push(&body[i + 1]);
                            i += 2;
                        }
                        _ => {
                            bad = Some((body[i + 1].span, INTERP_HOLDS_ONE.to_string()));
                            break;
                        }
                    }
                }
                if bad.is_none() && i < body.len() {
                    bad = Some((body[i].span, INTERP_HOLDS_ONE.to_string()));
                }
                if let Some(b) = bad {
                    fail = Some(b);
                } else {
                    let segs: Vec<PathSeg> = seg_tokens
                        .iter()
                        .map(|t| {
                            debug_assert!(
                                matches!(t.tok, Tok::Ident),
                                "path segments are identifier tokens"
                            );
                            let name = p.text(t.span);
                            PathSeg {
                                name: Name {
                                    ident: p.names.intern(name),
                                    span: t.span,
                                },
                                generics: Vec::new(),
                            }
                        })
                        .collect();
                    let pspan = Span::new(
                        seg_tokens[0].span.lo,
                        seg_tokens.last().expect("a path has a head").span.hi,
                    );
                    let node = p.ast.alloc(PathNode { span: pspan, segs });
                    target = Some(InterpolationRef::Path(node));
                }
            }
            _ => {
                fail = Some((first.span, INTERP_HOLDS_ONE.to_string()));
            }
        }
    }

    let target = if let Some((err_span, msg)) = fail {
        let mark = p.mark();
        p.err(err_span, msg);
        let h = p.fence_span(span, mark);
        InterpolationRef::Error(h)
    } else {
        target.expect("a valid interpolation has a reference target")
    };
    InterpolationExpr { span, target }.alloc_plain(&mut p.ast)
}
