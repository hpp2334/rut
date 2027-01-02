//! The atom frame — primary plus the postfix chain (prec 12–13):
//! literals, paths and turbofish generic arguments, calls and member
//! calls with their partial/incomplete rungs, records, tuples, arrays
//! and the repeat, `async`, `__builtin_typeof`, and the terminal
//! absorptions a depth-fenced child leaves behind.

use super::block::BlockFrame;
use super::expr::{ExprFrame, ExprMode};
use super::fstring::FStrFrame;
use super::if_::IfFrame;
use super::stmt::STANDALONE_BLOCK_MSG;
use super::type_::TypeFrame;
use super::when::WhenFrame;
use super::{Boundary, Depth, Done, FenceKind, Fenced, Frame, RecoverReq, Step};
use crate::lexer::span::Span;
use crate::lexer::token::{FloatSuffix, Tok};
use crate::parser::{is_reserved_kw, Name, Parser};
use crate::{
    ArrayLitNode, ArrayRepeatNode, AssertNode, AsyncBlockNode, CallNode, ExprRef, FieldInit,
    FieldNode, IfExprNode, IndexNode, Lit, LitNode, MethodNode, PathNode, PathSeg, RecordLitNode,
    SelfNode, TupleNode, TyRef, TypeidNode, WhenExprNode,
};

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
                p.err_with(p.span(), |p| {
                    format!("expected an expression, found {}", p.describe_here())
                });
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
        if p.at_closure_head() {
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
                p.err_with(sp, |p| {
                    format!(
                        "`__builtin_typeof` needs a type operand — found {}",
                        p.describe_here()
                    )
                });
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
            return Step::Pop(Done::Expr(e, self.depth));
        }
        self.stage = AtomStage::Postfix { e };
        self.postfix_top(p)
    }

    /// The shallow fence for an over-depth expression: one verdict at
    /// the offending link/opener, consume the rest of the postfix chain
    /// balanced, and hand back a poisoned Error slot.
    fn fence_over(&mut self, p: &mut Parser, offend: Span) -> Step {
        let mark = p.report_depth(offend);
        p.skim_postfix_chain();
        let full = Span::new(self.lo.lo, p.prev_end.max(self.lo.lo));
        let h = p.fence_span(full, mark).alloc_plain(&mut p.ast);
        Step::Pop(Done::Expr(ExprRef::Error(h), Depth::poison(offend)))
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
                    return Step::Pop(Done::Expr(e, self.depth));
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
                        let h = p.fence_span(span, mark).alloc_plain(&mut p.ast);
                        return Step::Pop(Done::Expr(ExprRef::Error(h), Depth::ZERO));
                    };
                    self.depth = self.sub_depth;
                    self.sub_depth = Depth::ZERO;
                    return self.finish(p, v);
                }
                let mut elems = elems;
                if let Some(v) = e {
                    // THE FENCE BOUND: the tuple's entry list behind an
                    // Error drops the fence in hand
                    let last_is_error = matches!(elems.last(), Some(ExprRef::Error(_)));
                    if !matches!(v, ExprRef::Error(_)) || !p.fence_dropped(last_is_error) {
                        elems.push(v);
                    }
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
            AtomStage::Record { fields, .. } => {
                // THE FENCE BOUND: the field list behind an Error value
                // drops the fenced value in hand
                let last_is_error = fields
                    .last()
                    .is_some_and(|f| matches!(f.value, ExprRef::Error(_)));
                if !matches!(value, ExprRef::Error(_)) || !p.fence_dropped(last_is_error) {
                    fields.push(FieldInit {
                        key,
                        field,
                        colon,
                        value,
                    });
                }
            }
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
        // `field_before` is a captured cursor position and the stream
        // always ends in `Eof` — the audited index is in bounds
        let region_lo = p.toks[self.field_before].span.lo;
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
        // the atom frame's one landing: the fence value lands here, once,
        // and the typed slot it answers carries the handle
        let error = f.error.alloc_plain(&mut p.ast);
        if !f.depth.is_poisoned() {
            // an ordinary grammar-recovery fence is a leaf error, not a
            // depth refusal: never poison the depth account
            return match self.stage {
                AtomStage::AsyncBody { .. } => {
                    let (b, d) = p.shallow_block(error, f.depth);
                    self.absorb(p, Done::Block(b, d))
                }
                AtomStage::TypeidTy { .. }
                | AtomStage::PathGen { .. }
                | AtomStage::PathSegGen { .. }
                | AtomStage::PostDotGen { .. } => {
                    self.absorb(p, Done::Ty(TyRef::Error(error), Depth::ZERO))
                }
                _ => self.absorb(p, Done::Expr(ExprRef::Error(error), Depth::ZERO)),
            };
        }
        match self.stage {
            AtomStage::AsyncBody { .. } => {
                let (b, d) = p.shallow_block(error, f.depth);
                self.absorb(p, Done::Block(b, d))
            }
            AtomStage::TypeidTy { .. }
            | AtomStage::PathGen { .. }
            | AtomStage::PathSegGen { .. }
            | AtomStage::PostDotGen { .. } => {
                self.absorb_terminal_ty(p, TyRef::Error(error), f.depth)
            }
            _ => self.absorb_terminal_expr(p, ExprRef::Error(error), f.depth),
        }
    }

    /// Leave a container with a poison depth and no further child push.
    fn leave_terminal(&mut self, node: ExprRef, poison: Depth) -> Step {
        self.depth = poison;
        Step::Pop(Done::Expr(node, poison))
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

    fn absorb_terminal_ty(&mut self, p: &mut Parser, t: TyRef, poison: Depth) -> Step {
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
        self.leave_terminal(node, poison)
    }

    fn absorb_terminal_expr(&mut self, p: &mut Parser, e: ExprRef, poison: Depth) -> Step {
        let span = Span::new(self.lo.lo, p.prev_end.max(self.lo.lo));
        match &mut self.stage {
            AtomStage::Primary | AtomStage::Postfix { .. } | AtomStage::PathColons { .. } => {
                self.leave_terminal(e, poison)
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
                    // THE FENCE BOUND: the tuple's entry list behind an
                    // Error drops the fence in hand
                    let last_is_error = match all.last() {
                        Some(x) => matches!(x, ExprRef::Error(_)),
                        None => slot
                            .as_ref()
                            .is_some_and(|x| matches!(x, ExprRef::Error(_))),
                    };
                    if let Some(v) = slot {
                        all.push(v);
                    }
                    if !matches!(e, ExprRef::Error(_)) || !p.fence_dropped(last_is_error) {
                        all.push(e);
                    }
                    TupleNode { span, elems: all }.allocate(&mut p.ast)
                };
                Self::consume_terminal_tail(p, Tok::RParen);
                self.leave_terminal(result, poison)
            }
            AtomStage::Array { elems } => {
                let mut elems = std::mem::take(elems);
                // THE FENCE BOUND: the entry list behind an Error drops
                // the fence in hand
                let last_is_error = matches!(elems.last(), Some(ExprRef::Error(_)));
                if !matches!(e, ExprRef::Error(_)) || !p.fence_dropped(last_is_error) {
                    elems.push(e);
                }
                Self::consume_terminal_tail(p, Tok::RBracket);
                let node = ArrayLitNode { span, elems }.allocate(&mut p.ast);
                self.leave_terminal(node, poison)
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
                self.leave_terminal(node, poison)
            }
            AtomStage::Record { ty, fields } => {
                let ty = *ty;
                let mut fields = std::mem::take(fields);
                let cur_key = self.cur_key.take();
                if let Some(key) = cur_key {
                    let field = field_of_key(&p.ast, key);
                    // THE FENCE BOUND: the field list behind an Error
                    // value drops the fenced value in hand
                    let last_is_error = fields
                        .last()
                        .is_some_and(|f| matches!(f.value, ExprRef::Error(_)));
                    if !matches!(e, ExprRef::Error(_)) || !p.fence_dropped(last_is_error) {
                        fields.push(FieldInit {
                            key,
                            field,
                            colon: true,
                            value: e,
                        });
                    }
                } else if fields.is_empty() {
                    Self::consume_terminal_tail(p, Tok::RBrace);
                    return self.leave_terminal(e, poison);
                }
                Self::consume_terminal_tail(p, Tok::RBrace);
                let node = RecordLitNode { span, ty, fields }.allocate(&mut p.ast);
                self.leave_terminal(node, poison)
            }
            AtomStage::PostCall { callee, args, .. } => {
                let callee = *callee;
                let mut args = std::mem::take(args);
                // THE FENCE BOUND: the arg list behind an Error drops
                // the fence in hand
                let last_is_error = matches!(args.last(), Some(ExprRef::Error(_)));
                if !matches!(e, ExprRef::Error(_)) || !p.fence_dropped(last_is_error) {
                    args.push(e);
                }
                let rparen = matches!(p.tok(), Tok::RParen).then(|| p.span());
                Self::consume_terminal_tail(p, Tok::RParen);
                let node = CallNode {
                    span,
                    callee,
                    args,
                    rparen,
                }
                .allocate(&mut p.ast);
                self.leave_terminal(node, poison)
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
                // THE FENCE BOUND: the arg list behind an Error drops
                // the fence in hand
                let last_is_error = matches!(args.last(), Some(ExprRef::Error(_)));
                if !matches!(e, ExprRef::Error(_)) || !p.fence_dropped(last_is_error) {
                    args.push(e);
                }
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
                self.leave_terminal(node, poison)
            }
            AtomStage::PostDotGen { .. }
            | AtomStage::PathGen { .. }
            | AtomStage::PathSegGen { .. } => {
                let ExprRef::Error(h) = e else {
                    unreachable!("terminal expression at a type-arg stage is an error fence")
                };
                self.absorb_terminal_ty(p, TyRef::Error(h), poison)
            }
            AtomStage::PostIndex { recv } => {
                let recv = *recv;
                Self::consume_terminal_tail(p, Tok::RBracket);
                let node = IndexNode { span, recv, idx: e }.allocate(&mut p.ast);
                self.leave_terminal(node, poison)
            }
        }
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
            // the async block's body landed: the block IS the expression
            Done::Block(b, d) => match self.stage {
                AtomStage::AsyncBody { lo } => {
                    let e = AsyncBlockNode {
                        span: Span::new(lo, p.prev_end.max(lo)),
                        body: b,
                    }
                    .allocate(&mut p.ast);
                    self.depth = Depth::wrap(d, self.lo);
                    self.finish(p, e)
                }
                _ => unreachable!("atom frame received a block outside the async body"),
            },
            Done::Expr(e, cd) => {
                if cd.is_poisoned() {
                    return self.absorb_terminal_expr(p, e, cd);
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
                            // THE FENCE BOUND: the tuple's entry list
                            // behind an Error drops the fence in hand
                            let slot_is_error = slot
                                .as_ref()
                                .is_some_and(|x| matches!(x, ExprRef::Error(_)));
                            let last_is_error = match elems.last() {
                                Some(x) => matches!(x, ExprRef::Error(_)),
                                None => slot_is_error,
                            };
                            if !matches!(e, ExprRef::Error(_)) || !p.fence_dropped(last_is_error) {
                                elems.push(e);
                            }
                        }
                        self.paren_top(p)
                    }
                    AtomStage::Array { elems } => {
                        self.sub_depth = self.sub_depth.max(cd);
                        // THE FENCE BOUND: the entry list behind an Error
                        // drops the fence in hand
                        let last_is_error = matches!(elems.last(), Some(ExprRef::Error(_)));
                        if !matches!(e, ExprRef::Error(_)) || !p.fence_dropped(last_is_error) {
                            elems.push(e);
                        }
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
                        // THE FENCE BOUND: the arg list behind an Error
                        // drops the fence in hand
                        let last_is_error = matches!(args.last(), Some(ExprRef::Error(_)));
                        if !matches!(e, ExprRef::Error(_)) || !p.fence_dropped(last_is_error) {
                            args.push(e);
                        }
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
            Done::Ty(t, ty_depth) => {
                if ty_depth.is_poisoned() {
                    return self.absorb_terminal_ty(p, t, ty_depth);
                }
                match &mut self.stage {
                    AtomStage::TypeidTy { lo } => {
                        let lo = *lo;
                        let node = TypeidNode {
                            span: Span::new(lo.lo, p.prev_end.max(lo.lo)),
                            ty: t,
                        }
                        .allocate(&mut p.ast);
                        self.depth = self.depth.max(Depth::wrap(ty_depth, self.lo));
                        return self.finish(p, node);
                    }
                    AtomStage::PathGen { args, .. }
                    | AtomStage::PathSegGen { args, .. }
                    | AtomStage::PostDotGen { args, .. } => {
                        self.has_generic = true;
                        self.generic_depth = self.generic_depth.max(ty_depth);
                        args.push(t);
                    }
                    _ => unreachable!("atom frame received a type at the wrong stage"),
                }
                self.genarg_after_arg(p)
            }
            Done::WhenParts { scrut, arms, depth } => {
                debug_assert!(matches!(self.stage, AtomStage::Primary));
                self.depth = depth;
                let node = WhenExprNode {
                    span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                    scrut,
                    arms,
                }
                .allocate(&mut p.ast);
                self.finish(p, node)
            }
            Done::If(h, depth) => {
                debug_assert!(matches!(self.stage, AtomStage::Primary));
                self.depth = depth;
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
