//! Statements, blocks, `when` heads, and patterns: frames
//! for the statement grammar — keyword-led dispatch (peek 1), shared
//! when-heads for statement and expression positions, and the pattern
//! grammar. Blocks fence broken statements as `StmtRef::Error` slots
//! beside the survivors.

use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::{
    BlockNode, BreakNode, ContinueNode, ElseBranch, ExprRef, ForCNode, ForOfNode, Handle, IfNode,
    PatElseNode, PatLitNode, PatPathNode, PatRef, PatWildNode, PathSeg, ReturnNode, StmtRef, TyRef,
    WhenArmNode, WhenExprNode, WhenStmtNode, WhileNode,
};

use crate::parser::expr::{AtomFrame, AtomMode, ExprFrame, ExprMode};
use crate::parser::frame::{Boundary, Depth, Done, FenceKind, Fenced, Frame, RecoverReq, Step};
use crate::parser::item::{item_head, refuse_scope_head, ItemHead, UNCLOSED_BRACE_MSG};
use crate::parser::ty::TypeFrame;
use crate::parser::{Name, Parser};

pub(crate) const STANDALONE_BLOCK_MSG: &str =
    "a standalone block is not a statement — blocks belong to if/while/for/function/when";

/// Does a malformed `let`'s fault token begin the next statement /
/// expression (or close the enclosing construct / EOF)? Such a token
/// stays for the parent; a tail token is consumed by recovery.
fn let_fault_keeps_cursor(t: &Tok) -> bool {
    matches!(
        t,
        Tok::RBrace
            | Tok::RParen
            | Tok::RBracket
            | Tok::Eof
            | Tok::Ident
            | Tok::Int(..)
            | Tok::Float(..)
            | Tok::Str(_)
            | Tok::RawStr(_)
            | Tok::FormattedString(_)
            | Tok::Bool(_)
            | Tok::LParen
            | Tok::LBracket
            | Tok::LBrace
            | Tok::Bang
            | Tok::Minus
    )
}

/// The optional `(a, b, ..)` destructuring list shared by `let` and
/// `for` headers. `Some(None)` = a plain single binding; `None` = the
/// list itself failed to parse.
fn destructure_list(p: &mut Parser) -> Option<Option<Vec<crate::Name>>> {
    if !matches!(p.tok(), Tok::LParen) {
        return Some(None);
    }
    p.bump();
    let mut names: Vec<crate::Name> = Vec::new();
    loop {
        let n = p.expect_ident("a binding name")?;
        names.push(n);
        if !p.eat_punct(Tok::Comma) {
            break;
        }
        if matches!(p.tok(), Tok::RParen) {
            break; // trailing comma
        }
    }
    p.expect(Tok::RParen);
    Some(Some(names))
}

// ---- blocks ----

/// Does a `}` at the current block's own nesting level still lie ahead?
/// Used by the module-item recovery guard: a balanced body keeps its
/// in-block recovery, an actually unclosed body hands the next item back
/// to the module frame. O(1): reads the window's one-pass close-ahead
/// table built once at [`crate::parser::parse_item_window`].
fn closes_at_own_level_ahead(p: &Parser) -> bool {
    p.close_ahead_at(p.pos)
}

pub(crate) struct BlockFrame {
    lo: u32,
    /// the block's `{` opener captured before consumption (depth anchor)
    opener: Span,
    /// a strict block bails when `{` is missing; a lax one diagnoses
    /// and continues (v1's fn/method bodies had already expected the
    /// brace themselves)
    lax: bool,
    /// the frame has eaten its own `{` — a block that closes without
    /// one owns no token and spans nothing (the span law: a node with
    /// no token of its own is zero-width where the brace was expected)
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
            before: p.pos,
            dmark: p.mark(),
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
            before: p.pos,
            dmark: p.mark(),
        }
    }

    pub(crate) fn opener(&self) -> Span {
        self.opener
    }

    pub(crate) fn depth_cost(&self) -> u32 {
        self.cost
    }
    /// the span of a CLOSING block: ends at its own last token — the
    /// `}` when the frame ate one, nothing when it never did
    fn closed_span(&self, p: &Parser) -> Span {
        if self.braced {
            p.span_from(self.lo)
        } else {
            Span::new(p.prev_end, p.prev_end)
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        if self.lax {
            if let Some(sp) = p.expect(Tok::LBrace) {
                self.lo = sp.lo;
                self.opener = sp;
                self.braced = true;
            }
        } else if p.expect(Tok::LBrace).is_none() {
            return Step::Pop(Done::Failed);
        }
        self.next_stmt(p)
    }

    fn next_stmt(&mut self, p: &mut Parser) -> Step {
        let closed = p.eat_punct(Tok::RBrace);
        // A declaration head at a statement boundary closes an open
        // (unclosed) block and returns to the module frame. A balanced
        // body whose own `}` is still ahead keeps the declaration in
        // the statement frame's refusal lane so the block survives.
        let item_head = !closed
            && !p.at_eof()
            && matches!(
                item_head(p),
                ItemHead::Declaration { kind, .. } if kind.is_block_boundary()
            )
            && (!self.braced || !closes_at_own_level_ahead(p));
        if closed || p.at_eof() || item_head {
            if !closed && self.braced {
                p.err(Span::new(self.lo, self.lo + 1), UNCLOSED_BRACE_MSG);
            }
            let node = BlockNode {
                span: self.closed_span(p),
                // the `}` closed the block; EOF did not
                closed,
                stmts: std::mem::take(&mut self.stmts),
                tail: self.tail.take(),
            }
            .alloc_plain(&mut p.ast);
            p.child_depth = Depth::wrap(self.depth, self.opener);
            return Step::Pop(Done::Block(node));
        }
        self.before = p.pos;
        self.dmark = p.mark();
        p.child_depth = Depth::ZERO;
        Step::Push(Frame::Stmt(StmtFrame::new(p)))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
            Done::Stmt(s) => {
                self.depth = self.depth.max(p.child_depth);
                self.stmts.push(s);
            }
            Done::If(h) => {
                self.depth = self.depth.max(p.child_depth);
                self.stmts.push(StmtRef::If(h));
            }
            Done::TailExpr(e) => {
                self.depth = self.depth.max(p.child_depth);
                self.tail = Some(e);
            }
            Done::Fenced(f) => self.stmts.push(StmtRef::Error(f.error)),
            Done::Failed => {
                // the child's failure is already at the next boundary;
                // fence its region as one ErrorNode IN the block
                if p.pos == self.before {
                    p.bump();
                }
                let (before, mark) = (self.before, self.dmark);
                self.stmts.push(StmtRef::Error(p.fence(before, mark)));
            }
            _ => unreachable!("block frame receives statements"),
        }
        self.next_stmt(p)
    }
}

// ---- statements ----

pub(crate) struct StmtFrame {
    /// the statement's first token, stored before consumption
    opener: Span,
    stage: StmtStage,
    /// the `while` condition, held between its expression and its body
    while_cond: Option<ExprRef>,
    /// the statement's active depth charge: 2 for `while`/`for` (the
    /// statement node plus its precharged body block), 0 otherwise
    cost: u32,
    /// child AST depths accumulated for this statement node
    depth_init: Depth,
    depth_cond: Depth,
    depth_iter: Depth,
    depth_update: Depth,
    depth_ty: Depth,
    /// the diagnostic watermark when the statement began (the preserved
    /// incomplete `let`'s Error slot rides the rows emitted since here)
    diag_mark: usize,
}

enum StmtStage {
    Dispatch,
    /// `let`/`const` — waiting for the optional type
    LetTy {
        is_const: bool,
        name: Name,
        destructure: Option<Vec<crate::Name>>,
    },
    /// `let`/`const` — waiting for the initializer
    LetInit {
        is_const: bool,
        name: Name,
        destructure: Option<Vec<crate::Name>>,
        ty: Option<TyRef>,
    },
    /// `let`/`const` — the recovered initializer fence, finishing the
    /// statement as a real `LetStmt` with an Error init slot
    LetRecover {
        is_const: bool,
        name: Name,
        destructure: Option<Vec<crate::Name>>,
        ty: Option<TyRef>,
    },
    WhileCond,
    WhileBody,
    ForIter {
        var: Name,
        destructure: Option<Vec<crate::Name>>,
        is_const: bool,
    },
    ForInit {
        var: Name,
    },
    ForCond {
        var: Name,
        init: ExprRef,
    },
    ForUpdate {
        var: Name,
        init: ExprRef,
        cond: ExprRef,
    },
    ForBodyOf {
        var: Name,
        destructure: Option<Vec<crate::Name>>,
        is_const: bool,
        iter: ExprRef,
    },
    ForBodyC {
        var: Name,
        init: ExprRef,
        cond: ExprRef,
        update: ExprRef,
    },
    RetVal,
    Expr,
    When,
}

impl StmtFrame {
    pub(crate) fn new(p: &Parser) -> Self {
        let opener = p.span();
        let cost = if p.at_kw("while") || p.at_kw("for") {
            2
        } else {
            0
        };
        StmtFrame {
            opener,
            stage: StmtStage::Dispatch,
            while_cond: None,
            cost,
            depth_init: Depth::ZERO,
            depth_cond: Depth::ZERO,
            depth_iter: Depth::ZERO,
            depth_update: Depth::ZERO,
            depth_ty: Depth::ZERO,
            diag_mark: 0,
        }
    }

    pub(crate) fn opener(&self) -> Span {
        self.opener
    }

    pub(crate) fn depth_cost(&self) -> u32 {
        self.cost
    }

    pub(crate) fn is_loop(&self) -> bool {
        self.cost == 2
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        self.diag_mark = p.mark();
        self.depth_init = Depth::ZERO;
        self.depth_cond = Depth::ZERO;
        self.depth_iter = Depth::ZERO;
        self.depth_update = Depth::ZERO;
        self.depth_ty = Depth::ZERO;
        // `let` (always mutable) or `const` (the shallow opt-out) — same
        // frame, a flag; the span starts at the head keyword
        if p.at_kw("let") || p.at_kw("const") {
            let is_const = p.at_kw("const");
            p.bump();
            // `let (a, b) = ..` / `const (a, b) = ..` — tuple
            // destructuring; the row's binding name is the FIRST list
            // member (no extra token is consumed — v1's shape)
            let Some(destructure) = destructure_list(p) else {
                return Step::Recover(RecoverReq {
                    kind: FenceKind::Stmt,
                    region_lo: self.opener.lo,
                    offender: p.span(),
                    boundary: Boundary::Semicolon,
                });
            };
            let name = match destructure.as_ref().and_then(|ns| ns.first().copied()) {
                Some(n) => n,
                None => {
                    let Some(name) = p.expect_ident("a binding name") else {
                        return Step::Recover(RecoverReq {
                            kind: FenceKind::Stmt,
                            region_lo: self.opener.lo,
                            offender: p.span(),
                            boundary: Boundary::Semicolon,
                        });
                    };
                    name
                }
            };
            if p.eat_punct(Tok::Colon) {
                self.stage = StmtStage::LetTy {
                    is_const,
                    name,
                    destructure,
                };
                return Step::Push(Frame::Type(TypeFrame::new(p)));
            }
            return self.let_eq(p, is_const, name, destructure, None);
        }
        if p.at_kw("if") {
            return Step::Push(Frame::If(IfFrame::new(p)));
        }
        if p.at_kw("while") {
            p.bump();
            let lp = p.expect(Tok::LParen).unwrap_or(self.opener);
            self.stage = StmtStage::WhileCond;
            return Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, lp)));
        }
        if p.at_kw("for") {
            return self.for_header(p);
        }
        if p.at_kw("return") {
            p.bump();
            if matches!(p.tok(), Tok::Semi) {
                p.expect(Tok::Semi);
                let depth = Depth::new(1, self.opener);
                if let Some(step) = self.over_stmt_depth(p, depth) {
                    return step;
                }
                return Step::Pop(Done::Stmt(
                    ReturnNode {
                        span: Span::new(self.opener.lo, p.prev_end.max(self.opener.lo)),
                        value: None,
                    }
                    .allocate(&mut p.ast),
                ));
            }
            self.stage = StmtStage::RetVal;
            return Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)));
        }
        if p.at_kw("when") {
            self.stage = StmtStage::When;
            return Step::Push(Frame::When(WhenFrame::new(p)));
        }
        if p.at_kw("break") {
            p.bump();
            p.expect(Tok::Semi);
            let depth = Depth::new(1, self.opener);
            if let Some(step) = self.over_stmt_depth(p, depth) {
                return step;
            }
            return Step::Pop(Done::Stmt(
                BreakNode {
                    span: Span::new(self.opener.lo, p.prev_end.max(self.opener.lo)),
                }
                .allocate(&mut p.ast),
            ));
        }
        if p.at_kw("continue") {
            p.bump();
            p.expect(Tok::Semi);
            let depth = Depth::new(1, self.opener);
            if let Some(step) = self.over_stmt_depth(p, depth) {
                return step;
            }
            return Step::Pop(Done::Stmt(
                ContinueNode {
                    span: Span::new(self.opener.lo, p.prev_end.max(self.opener.lo)),
                }
                .allocate(&mut p.ast),
            ));
        }
        // the top-level law: `import` (and its `export … from`
        // re-export) declares at module scope, `public` is a member
        // modifier. One refusal row at the head, one explicit recovery
        // transaction through the statement terminator.
        if p.at_kw("import") || p.at_kw("export") || p.at_kw("public") {
            let head = p.span();
            let kw = if p.at_kw("import") {
                "import"
            } else if p.at_kw("export") {
                "export"
            } else {
                "public"
            };
            refuse_scope_head(p, kw);
            return Step::Recover(RecoverReq {
                kind: FenceKind::Stmt,
                region_lo: self.opener.lo,
                offender: head,
                boundary: Boundary::Semicolon,
            });
        }
        if matches!(p.tok(), Tok::LBrace) {
            let span = p.span();
            p.err(span, STANDALONE_BLOCK_MSG);
            return Step::Recover(RecoverReq {
                kind: FenceKind::Stmt,
                region_lo: self.opener.lo,
                offender: span,
                boundary: Boundary::BalancedBrace,
            });
        }
        if let Some(step) = self.refuse_declaration(p) {
            return step;
        }
        self.expr_stmt(p)
    }

    /// A declaration head at statement position is one located row at
    /// the head; the one recovery transaction consumes the balanced
    /// declaration body (or its `;`) once so later statements survive.
    fn refuse_declaration(&mut self, p: &mut Parser) -> Option<Step> {
        match item_head(p) {
            ItemHead::Declaration { kind, .. } if kind.is_block_boundary() => {
                let head = p.span();
                p.err(head, kind.decl_message());
                Some(Step::Recover(RecoverReq {
                    kind: FenceKind::Stmt,
                    region_lo: self.opener.lo,
                    offender: head,
                    boundary: Boundary::BalancedBrace,
                }))
            }
            _ => None,
        }
    }

    /// Count a statement node's AST parent level against the one budget;
    /// past MAX_DEPTH emit the once-only verdict at the deepest crossing
    /// child's opener/operator (`depth.at`) and return a shallow Error
    /// statement fence.
    fn over_stmt_depth(&mut self, p: &mut Parser, depth: Depth) -> Option<Step> {
        let total = p.depth.saturating_sub(self.cost).saturating_add(depth.n);
        if Parser::over_depth(total) {
            let at = if depth.n > 0 { depth.at } else { self.opener };
            let mark = p.mark();
            p.report_depth(at);
            let full = Span::new(self.opener.lo, p.prev_end.max(self.opener.lo));
            let h = p.fence_span(full, mark);
            p.child_depth = Depth::poison(at);
            Some(Step::Pop(Done::Stmt(StmtRef::Error(h))))
        } else {
            p.child_depth = depth;
            None
        }
    }

    fn expr_stmt(&mut self, p: &mut Parser) -> Step {
        self.stage = StmtStage::Expr;
        Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
    }

    fn let_eq(
        &mut self,
        p: &mut Parser,
        is_const: bool,
        name: Name,
        destructure: Option<Vec<crate::Name>>,
        ty: Option<TyRef>,
    ) -> Step {
        if matches!(p.tok(), Tok::Eq) {
            let eq = p.bump();
            self.stage = StmtStage::LetInit {
                is_const,
                name,
                destructure,
                ty,
            };
            return Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, eq)));
        }
        // missing `=`: one located row; a typed let keeps its LetStmt
        // with the annotation and an Error init slot
        let _ = p.expect(Tok::Eq);
        if ty.is_some() {
            return self.preserve_let(p, is_const, name, destructure, ty);
        }
        self.stage = StmtStage::LetInit {
            is_const,
            name,
            destructure,
            ty,
        };
        Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, self.opener)))
    }

    /// Keep the statement a real `LetStmt` with an Error init slot:
    /// a parsed annotation or the incomplete typing rung is what the
    /// LSP's definition/annotation completion walks. The fault token
    /// either begins the next statement / is a closer (leave it for
    /// the parent) or is the current statement's tail (the one
    /// recovery transaction consumes it once).
    fn preserve_let(
        &mut self,
        p: &mut Parser,
        is_const: bool,
        name: Name,
        destructure: Option<Vec<crate::Name>>,
        ty: Option<TyRef>,
    ) -> Step {
        self.depth_init = Depth::ZERO;
        if let_fault_keeps_cursor(p.tok()) {
            self.finish_let_fenced(p, is_const, name, destructure, ty)
        } else {
            self.stage = StmtStage::LetRecover {
                is_const,
                name,
                destructure,
                ty,
            };
            Step::Recover(RecoverReq {
                kind: FenceKind::Expr,
                region_lo: self.opener.lo,
                offender: p.span(),
                boundary: Boundary::Semicolon,
            })
        }
    }

    fn finish_let_fenced(
        &mut self,
        p: &mut Parser,
        is_const: bool,
        name: Name,
        destructure: Option<Vec<crate::Name>>,
        ty: Option<TyRef>,
    ) -> Step {
        let span = Span::new(self.opener.lo, p.prev_end.max(self.opener.lo));
        let mark = self.diag_mark;
        let h = p.fence_span(span, mark);
        self.finish_let(p, is_const, name, destructure, ty, ExprRef::Error(h))
    }

    #[allow(clippy::too_many_arguments)]
    fn let_done(
        &mut self,
        p: &mut Parser,
        is_const: bool,
        name: Name,
        destructure: Option<Vec<crate::Name>>,
        ty: Option<TyRef>,
        init: ExprRef,
    ) -> Step {
        p.expect(Tok::Semi);
        self.finish_let(p, is_const, name, destructure, ty, init)
    }

    /// The `let`/`const` node's depth gate + allocation, with no
    /// `;` expectation — the normal completion (`let_done`) supplies
    /// the `;`, and recovered statements use the same node shape.
    #[allow(clippy::too_many_arguments)]
    fn finish_let(
        &mut self,
        p: &mut Parser,
        is_const: bool,
        name: Name,
        destructure: Option<Vec<crate::Name>>,
        ty: Option<TyRef>,
        init: ExprRef,
    ) -> Step {
        let child = self.depth_init.max(self.depth_ty);
        let depth = Depth::wrap(child, self.opener);
        if let Some(step) = self.over_stmt_depth(p, depth) {
            return step;
        }
        let node = crate::LetStmtNode {
            span: Span::new(self.opener.lo, p.prev_end.max(self.opener.lo)),
            is_const,
            name,
            destructure,
            ty,
            init,
        }
        .allocate(&mut p.ast);
        Step::Pop(Done::Stmt(node))
    }

    fn let_hole(&mut self, p: &mut Parser) -> Step {
        // the failed initializer/annotation: one recovery transaction
        // consumes the balanced statement tail (through `;`) and the
        // block absorbs the typed ErrorStmt — no second `;` expectation
        Step::Recover(RecoverReq {
            kind: FenceKind::Stmt,
            region_lo: self.opener.lo,
            offender: p.span(),
            boundary: Boundary::Semicolon,
        })
    }

    fn for_header(&mut self, p: &mut Parser) -> Step {
        p.bump(); // for
        if !matches!(p.tok(), Tok::LParen) {
            p.expect(Tok::LParen);
            let offender = p.span();
            p.err(offender, "expected `let` in a for header");
            return Step::Recover(RecoverReq {
                kind: FenceKind::Stmt,
                region_lo: self.opener.lo,
                offender,
                boundary: Boundary::BalancedBrace,
            });
        }
        // the header head: `const` (the shallow opt-out — for-of's
        // per-iteration binding) or the plain `let`; the `(` stays for
        // the one recovery skipper when the head is missing
        if !matches!(p.peek_ident(1), Some("let" | "const")) {
            let offender = p.peek(1).span;
            p.err(offender, "expected `let` in a for header");
            return Step::Recover(RecoverReq {
                kind: FenceKind::Stmt,
                region_lo: self.opener.lo,
                offender,
                boundary: Boundary::BalancedBrace,
            });
        }
        p.bump(); // (
        let is_const = if p.at_kw("const") {
            p.bump();
            true
        } else {
            p.bump(); // let
            false
        };
        let Some(destructure) = destructure_list(p) else {
            return Step::Pop(Done::Failed);
        };
        let var = match destructure.as_ref().and_then(|ns| ns.first().copied()) {
            Some(n) => n,
            None => {
                let Some(var) = p.expect_ident("a binding name") else {
                    return Step::Pop(Done::Failed);
                };
                var
            }
        };
        // for-of vs for-c: peek `of` vs `=`
        if p.at_kw("of") {
            let of = p.bump();
            self.stage = StmtStage::ForIter {
                var,
                destructure,
                is_const,
            };
            return Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, of)));
        }
        // the induction variable is genuinely reassigned by the loop —
        // `const` is refused here (the one dedicated diag)
        if is_const {
            p.err_here("a `const` induction variable is reassigned by the loop — spell `let`");
        }
        if destructure.is_some() {
            p.err_here("a for-c induction variable takes no destructuring pattern");
        }
        let eq = p.expect(Tok::Eq).unwrap_or(self.opener);
        self.stage = StmtStage::ForInit { var };
        Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, eq)))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        if let Done::Fenced(f) = &d {
            if f.kind == FenceKind::Stmt {
                return Step::Pop(Done::Stmt(StmtRef::Error(f.error)));
            }
        }
        match (std::mem::replace(&mut self.stage, StmtStage::Dispatch), d) {
            (
                StmtStage::LetTy {
                    is_const,
                    name,
                    destructure,
                },
                Done::Ty(t),
            ) => {
                self.depth_ty = p.child_depth;
                if p.mark() > self.diag_mark {
                    // the type frame already emitted its located row
                    // (e.g. partial `layout::` at the typing edge):
                    // keep the parsed type without a second `=` row
                    self.preserve_let(p, is_const, name, destructure, Some(t))
                } else {
                    self.let_eq(p, is_const, name, destructure, Some(t))
                }
            }
            // the incomplete rung: the annotation is being typed — the
            // let survives with no type and an Error-slot init; a bare
            // `;` stays the Wave-2 ErrorStmt fence
            (
                StmtStage::LetTy {
                    is_const,
                    name,
                    destructure,
                },
                Done::Failed,
            ) => {
                if matches!(p.tok(), Tok::Semi) {
                    self.let_hole(p)
                } else {
                    self.preserve_let(p, is_const, name, destructure, None)
                }
            }
            (
                StmtStage::LetInit {
                    is_const,
                    name,
                    destructure,
                    ty,
                },
                Done::Expr(e),
            ) => {
                self.depth_init = p.child_depth;
                self.let_done(p, is_const, name, destructure, ty, e)
            }
            // the failed init: a typed let preserves its annotation and
            // an Error init slot; an untyped failed init stays the
            // one-row ErrorStmt fence
            (
                StmtStage::LetInit {
                    is_const,
                    name,
                    destructure,
                    ty: Some(ty),
                },
                Done::Failed,
            ) => self.preserve_let(p, is_const, name, destructure, Some(ty)),
            (
                StmtStage::LetInit {
                    is_const: _,
                    name: _,
                    destructure: _,
                    ty: None,
                },
                Done::Failed,
            ) => self.let_hole(p),
            (
                StmtStage::LetRecover {
                    is_const,
                    name,
                    destructure,
                    ty,
                },
                Done::Fenced(Fenced { error: h, .. }),
            ) => {
                self.depth_init = Depth::ZERO;
                self.finish_let(p, is_const, name, destructure, ty, ExprRef::Error(h))
            }
            (StmtStage::WhileCond, Done::Expr(cond)) => {
                self.depth_cond = p.child_depth;
                p.expect(Tok::RParen);
                self.while_cond = Some(cond);
                self.stage = StmtStage::WhileBody;
                Step::Push(Frame::Block(BlockFrame::body(p)))
            }
            (StmtStage::WhileBody, Done::Block(body)) => {
                let child = self.depth_cond.max(p.child_depth);
                let depth = Depth::wrap(child, self.opener);
                if let Some(step) = self.over_stmt_depth(p, depth) {
                    return step;
                }
                let cond = self.while_cond.take().expect("while without a condition");
                Step::Pop(Done::Stmt(
                    WhileNode {
                        span: Span::new(self.opener.lo, p.prev_end.max(self.opener.lo)),
                        cond,
                        body,
                    }
                    .allocate(&mut p.ast),
                ))
            }
            (
                StmtStage::ForIter {
                    var,
                    destructure,
                    is_const,
                },
                Done::Expr(iter),
            ) => {
                self.depth_iter = p.child_depth;
                p.expect(Tok::RParen);
                self.stage = StmtStage::ForBodyOf {
                    var,
                    destructure,
                    is_const,
                    iter,
                };
                Step::Push(Frame::Block(BlockFrame::body(p)))
            }
            (StmtStage::ForInit { var }, Done::Expr(init)) => {
                self.depth_init = p.child_depth;
                let semi = p.expect(Tok::Semi).unwrap_or(self.opener);
                self.stage = StmtStage::ForCond { var, init };
                Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, semi)))
            }
            (StmtStage::ForCond { var, init }, Done::Expr(cond)) => {
                self.depth_cond = p.child_depth;
                let semi = p.expect(Tok::Semi).unwrap_or(self.opener);
                self.stage = StmtStage::ForUpdate { var, init, cond };
                Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, semi)))
            }
            (StmtStage::ForUpdate { var, init, cond }, Done::Expr(update)) => {
                self.depth_update = p.child_depth;
                p.expect(Tok::RParen);
                self.stage = StmtStage::ForBodyC {
                    var,
                    init,
                    cond,
                    update,
                };
                Step::Push(Frame::Block(BlockFrame::body(p)))
            }
            (
                StmtStage::ForBodyOf {
                    var,
                    destructure,
                    is_const,
                    iter,
                },
                Done::Block(body),
            ) => {
                let child = self.depth_iter.max(p.child_depth);
                let depth = Depth::wrap(child, self.opener);
                if let Some(step) = self.over_stmt_depth(p, depth) {
                    return step;
                }
                Step::Pop(Done::Stmt(
                    ForOfNode {
                        span: Span::new(self.opener.lo, p.prev_end.max(self.opener.lo)),
                        var,
                        destructure,
                        is_const,
                        iter,
                        body,
                    }
                    .allocate(&mut p.ast),
                ))
            }
            (
                StmtStage::ForBodyC {
                    var,
                    init,
                    cond,
                    update,
                },
                Done::Block(body),
            ) => {
                let child = self
                    .depth_init
                    .max(self.depth_cond)
                    .max(self.depth_update)
                    .max(p.child_depth);
                let depth = Depth::wrap(child, self.opener);
                if let Some(step) = self.over_stmt_depth(p, depth) {
                    return step;
                }
                Step::Pop(Done::Stmt(
                    ForCNode {
                        span: Span::new(self.opener.lo, p.prev_end.max(self.opener.lo)),
                        var,
                        init,
                        cond,
                        update,
                        body,
                    }
                    .allocate(&mut p.ast),
                ))
            }
            (StmtStage::RetVal, Done::Expr(v)) => {
                let depth = Depth::wrap(p.child_depth, self.opener);
                p.expect(Tok::Semi);
                if let Some(step) = self.over_stmt_depth(p, depth) {
                    return step;
                }
                Step::Pop(Done::Stmt(
                    ReturnNode {
                        span: Span::new(self.opener.lo, p.prev_end.max(self.opener.lo)),
                        value: Some(v),
                    }
                    .allocate(&mut p.ast),
                ))
            }
            (StmtStage::Expr, Done::Expr(e)) => {
                // the tail law: the `;` decides. A `}` IMMEDIATELY after
                // the expression makes it the block's tail (no `;` — the
                // implicit value, Rust-style); anything else still
                // demands the `;`
                if matches!(p.tok(), Tok::RBrace) {
                    return Step::Pop(Done::TailExpr(e));
                }
                p.expect(Tok::Semi);
                Step::Pop(Done::Stmt(StmtRef::Expr(e)))
            }
            (StmtStage::When, Done::WhenParts { scrut, arms }) => {
                // the tail law: a `when` IMMEDIATELY before the enclosing
                // block's `}` is its tail expression (no `;`); anything
                // else stays the statement form
                if matches!(p.tok(), Tok::RBrace) {
                    let node = WhenExprNode {
                        span: Span::new(self.opener.lo, p.prev_end.max(self.opener.lo)),
                        scrut,
                        arms,
                    }
                    .allocate(&mut p.ast);
                    return Step::Pop(Done::TailExpr(node));
                }
                p.eat_punct(Tok::Semi);
                Step::Pop(Done::Stmt(
                    WhenStmtNode {
                        span: Span::new(self.opener.lo, p.prev_end.max(self.opener.lo)),
                        scrut,
                        arms,
                    }
                    .allocate(&mut p.ast),
                ))
            }
            // the `if` child (pushed from Dispatch) completes the statement.
            // The `;` decides (the expression law): a trailing `;` after
            // the statement form only ever DISCARDS
            (StmtStage::Dispatch, Done::If(h)) => {
                p.eat_punct(Tok::Semi);
                Step::Pop(Done::Stmt(StmtRef::If(h)))
            }
            (
                StmtStage::LetTy {
                    is_const,
                    name,
                    destructure,
                },
                Done::Fenced(Fenced { error: h, .. }),
            ) => {
                self.depth_ty = Depth::poison(p.span());
                self.let_eq(p, is_const, name, destructure, Some(TyRef::Error(h)))
            }
            (
                StmtStage::LetInit {
                    is_const,
                    name,
                    destructure,
                    ty,
                },
                Done::Fenced(Fenced { error: h, .. }),
            ) => {
                self.depth_init = Depth::poison(p.span());
                self.let_done(p, is_const, name, destructure, ty, ExprRef::Error(h))
            }
            (StmtStage::WhileCond, Done::Fenced(Fenced { error: h, .. })) => {
                self.depth_cond = Depth::poison(p.span());
                p.expect(Tok::RParen);
                self.while_cond = Some(ExprRef::Error(h));
                self.stage = StmtStage::WhileBody;
                Step::Push(Frame::Block(BlockFrame::body(p)))
            }
            (StmtStage::WhileBody, Done::Fenced(Fenced { error: h, .. })) => {
                let body = p.shallow_block(h);
                let child = self.depth_cond.max(p.child_depth);
                let depth = Depth::wrap(child, self.opener);
                if let Some(step) = self.over_stmt_depth(p, depth) {
                    return step;
                }
                let cond = self.while_cond.take().expect("while without a condition");
                Step::Pop(Done::Stmt(
                    WhileNode {
                        span: Span::new(self.opener.lo, p.prev_end.max(self.opener.lo)),
                        cond,
                        body,
                    }
                    .allocate(&mut p.ast),
                ))
            }
            (
                StmtStage::ForIter {
                    var,
                    destructure,
                    is_const,
                },
                Done::Fenced(Fenced { error: h, .. }),
            ) => {
                self.depth_iter = Depth::poison(p.span());
                p.expect(Tok::RParen);
                self.stage = StmtStage::ForBodyOf {
                    var,
                    destructure,
                    is_const,
                    iter: ExprRef::Error(h),
                };
                Step::Push(Frame::Block(BlockFrame::body(p)))
            }
            (StmtStage::ForInit { var }, Done::Fenced(Fenced { error: h, .. })) => {
                self.depth_init = Depth::poison(p.span());
                let semi = p.expect(Tok::Semi).unwrap_or(self.opener);
                self.stage = StmtStage::ForCond {
                    var,
                    init: ExprRef::Error(h),
                };
                Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, semi)))
            }
            (StmtStage::ForCond { var, init }, Done::Fenced(Fenced { error: h, .. })) => {
                self.depth_cond = Depth::poison(p.span());
                let semi = p.expect(Tok::Semi).unwrap_or(self.opener);
                self.stage = StmtStage::ForUpdate {
                    var,
                    init,
                    cond: ExprRef::Error(h),
                };
                Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, semi)))
            }
            (StmtStage::ForUpdate { var, init, cond }, Done::Fenced(Fenced { error: h, .. })) => {
                self.depth_update = Depth::poison(p.span());
                p.expect(Tok::RParen);
                self.stage = StmtStage::ForBodyC {
                    var,
                    init,
                    cond,
                    update: ExprRef::Error(h),
                };
                Step::Push(Frame::Block(BlockFrame::body(p)))
            }
            (
                StmtStage::ForBodyOf {
                    var,
                    destructure,
                    is_const,
                    iter,
                },
                Done::Fenced(Fenced { error: h, .. }),
            ) => {
                let body = p.shallow_block(h);
                let child = self.depth_iter.max(p.child_depth);
                let depth = Depth::wrap(child, self.opener);
                if let Some(step) = self.over_stmt_depth(p, depth) {
                    return step;
                }
                Step::Pop(Done::Stmt(
                    ForOfNode {
                        span: Span::new(self.opener.lo, p.prev_end.max(self.opener.lo)),
                        var,
                        destructure,
                        is_const,
                        iter,
                        body,
                    }
                    .allocate(&mut p.ast),
                ))
            }
            (
                StmtStage::ForBodyC {
                    var,
                    init,
                    cond,
                    update,
                },
                Done::Fenced(Fenced { error: h, .. }),
            ) => {
                let body = p.shallow_block(h);
                let child = self
                    .depth_init
                    .max(self.depth_cond)
                    .max(self.depth_update)
                    .max(p.child_depth);
                let depth = Depth::wrap(child, self.opener);
                if let Some(step) = self.over_stmt_depth(p, depth) {
                    return step;
                }
                Step::Pop(Done::Stmt(
                    ForCNode {
                        span: Span::new(self.opener.lo, p.prev_end.max(self.opener.lo)),
                        var,
                        init,
                        cond,
                        update,
                        body,
                    }
                    .allocate(&mut p.ast),
                ))
            }
            (StmtStage::RetVal, Done::Fenced(Fenced { error: h, .. })) => {
                let depth = Depth::wrap(Depth::poison(p.span()), self.opener);
                p.expect(Tok::Semi);
                if let Some(step) = self.over_stmt_depth(p, depth) {
                    return step;
                }
                Step::Pop(Done::Stmt(
                    ReturnNode {
                        span: Span::new(self.opener.lo, p.prev_end.max(self.opener.lo)),
                        value: Some(ExprRef::Error(h)),
                    }
                    .allocate(&mut p.ast),
                ))
            }
            (StmtStage::Expr, Done::Fenced(Fenced { error: h, .. })) => {
                let e = ExprRef::Error(h);
                if matches!(p.tok(), Tok::RBrace) {
                    return Step::Pop(Done::TailExpr(e));
                }
                p.expect(Tok::Semi);
                Step::Pop(Done::Stmt(StmtRef::Expr(e)))
            }
            (StmtStage::When, Done::Fenced(Fenced { error: h, .. })) => {
                p.eat_punct(Tok::Semi);
                Step::Pop(Done::Stmt(StmtRef::Error(h)))
            }
            (StmtStage::Dispatch, Done::Fenced(Fenced { error: h, .. })) => {
                p.eat_punct(Tok::Semi);
                Step::Pop(Done::Stmt(StmtRef::Error(h)))
            }
            (stage, Done::Failed) => {
                let boundary = match stage {
                    StmtStage::ForIter { .. }
                    | StmtStage::ForInit { .. }
                    | StmtStage::ForCond { .. }
                    | StmtStage::ForUpdate { .. }
                    | StmtStage::ForBodyOf { .. }
                    | StmtStage::ForBodyC { .. } => Boundary::BalancedBrace,
                    _ => Boundary::Semicolon,
                };
                Step::Recover(RecoverReq {
                    kind: FenceKind::Stmt,
                    region_lo: self.opener.lo,
                    offender: p.span(),
                    boundary,
                })
            }
            (_, d) => unreachable!("statement frame received the wrong child: {:?}", d),
        }
    }
}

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
        }
    }

    pub(crate) fn opener(&self) -> Span {
        self.opener
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        let _ = p.bump(); // if
        self.lo = self.opener.lo;
        let lp = p.expect(Tok::LParen).unwrap_or(self.opener);
        Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, lp)))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        let d = match d {
            Done::Fenced(Fenced { error: h, .. }) => match self.stage {
                IfStage::Cond => Done::Expr(ExprRef::Error(h)),
                IfStage::Then => Done::Block(p.shallow_block(h)),
                IfStage::Else => Done::Block(p.shallow_block(h)),
            },
            other => other,
        };
        match self.stage {
            IfStage::Cond => match d {
                Done::Expr(cond) => {
                    self.depth = self.depth.max(p.child_depth);
                    p.expect(Tok::RParen);
                    self.cond = Some(cond);
                    self.stage = IfStage::Then;
                    Step::Push(Frame::Block(BlockFrame::body(p)))
                }
                Done::Failed => Step::Pop(Done::Failed),
                _ => unreachable!("if condition is an expression"),
            },
            IfStage::Then => match d {
                Done::Block(then) => {
                    self.depth = self.depth.max(p.child_depth);
                    self.then = Some(then);
                    self.stage = IfStage::Else;
                    self.else_branch(p)
                }
                Done::Failed => Step::Pop(Done::Failed),
                _ => unreachable!("if then-branch is a block"),
            },
            IfStage::Else => match d {
                Done::Block(els) => {
                    self.depth = self.depth.max(p.child_depth);
                    self.finish(p, Some(ElseBranch::Block(els)))
                }
                Done::If(els) => {
                    self.depth = self.depth.max(p.child_depth);
                    self.finish(p, Some(ElseBranch::If(els)))
                }
                Done::Failed => Step::Pop(Done::Failed),
                _ => unreachable!("if else-branch is a block or a nested if"),
            },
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
        let node = IfNode {
            span: Span::new(self.lo, p.prev_end.max(self.lo)),
            cond,
            then,
            els,
        }
        .alloc_plain(&mut p.ast);
        p.child_depth = Depth::wrap(self.depth, self.opener);
        Step::Pop(Done::If(node))
    }
}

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
        }
    }

    pub(crate) fn opener(&self) -> Span {
        self.opener
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        let _ = p.bump(); // when
        let lp = p.expect(Tok::LParen).unwrap_or(self.opener);
        Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, lp)))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        if !matches!(&d, Done::Fenced(_)) && p.child_depth.is_poisoned() {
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
                            ExprRef::Block(p.shallow_block(f.error))
                        } else {
                            ExprRef::Error(f.error)
                        };
                        p.child_depth = Depth::poison(p.span());
                        return self.arm_body(p, Done::Expr(body));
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
                Done::Expr(scrut) => {
                    self.depth = self.depth.max(p.child_depth);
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
                Done::Pat(pat) => {
                    self.depth = self.depth.max(p.child_depth);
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
                    let (before, mark) = (self.before, self.dmark);
                    self.arm_pats.push(PatRef::Error(p.fence(before, mark)));
                    self.step_body(p)
                }
                _ => unreachable!("when-arm patterns are patterns"),
            },
            WhenStage::Body => self.arm_body(p, d),
            WhenStage::Arms => unreachable!("when arms stage has no pending child"),
        }
    }

    fn finish_when(&mut self, p: &mut Parser, poisoned: bool) -> Step {
        let scrut = self.scrut.take().expect("when without a scrutinee");
        let arms = std::mem::take(&mut self.arms);
        p.child_depth = if poisoned {
            Depth::poison(p.span())
        } else {
            Depth::wrap(self.depth, self.opener)
        };
        Step::Pop(Done::WhenParts { scrut, arms })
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
        self.before = p.pos;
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

    fn arm_body(&mut self, p: &mut Parser, d: Done) -> Step {
        self.depth = self.depth.max(p.child_depth);
        let body = match d {
            Done::Expr(e) => e,
            Done::Block(b) => ExprRef::Block(b),
            Done::Failed => return Step::Pop(Done::Failed),
            _ => unreachable!("when arm body is an expression or block"),
        };
        // comma required between expression arms, optional after block
        // arms (the corpus uses `,` after both)
        let had_comma = p.eat_punct(Tok::Comma);
        if !self.fenced && !self.arm_is_block && !had_comma && !matches!(p.tok(), Tok::RBrace) {
            p.err_here("expression arms must be comma-separated");
        }
        let node = WhenArmNode {
            // the arm ends at its OWN last token — the comma when one
            // is written, else the body's closer (`span_from` ends at
            // `prev_end`); the bare current token was the NEXT arm's
            // opener
            span: p.span_from(self.arm_sp.lo),
            pats: std::mem::take(&mut self.arm_pats),
            body,
        }
        .alloc_plain(&mut p.ast);
        self.arms.push(node);
        if p.pos == self.before && !p.at_eof() && !self.fenced {
            p.bump(); // guarantee progress (a token exists)
        }
        self.stage = WhenStage::Arms;
        self.arms_top(p)
    }
}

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
        p.child_depth = Depth::ZERO;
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
            ));
        }
        if p.at_kw("_") {
            p.bump();
            return Step::Pop(Done::Pat(
                PatWildNode { span: self.sp }.allocate(&mut p.ast),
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
            ));
        }
        if matches!(p.tok(), Tok::Ident) {
            // path, possibly with generic args, possibly a constructor
            self.stage = PatStage::Path;
            return self.path_run(p);
        }
        let found = p.describe_here();
        p.err_here(format!("expected a pattern, found {found}"));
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
        p.child_depth = if self.ty_depth.n > 0 {
            Depth::wrap(self.ty_depth, self.gen_open)
        } else {
            Depth::ZERO
        };
        Step::Pop(Done::Pat(
            PatPathNode {
                span: self.sp,
                segs,
            }
            .allocate(&mut p.ast),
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
            Done::Expr(e) => match self.stage {
                PatStage::Lit | PatStage::NegLit => {
                    p.child_depth = Depth::wrap(p.child_depth, self.opener);
                    Step::Pop(Done::Pat(
                        PatLitNode {
                            span: self.sp,
                            expr: e,
                        }
                        .allocate(&mut p.ast),
                    ))
                }
                _ => unreachable!("pattern frame received a stray expression"),
            },
            Done::Ty(t) => {
                debug_assert!(matches!(self.stage, PatStage::GenArgs { .. }));
                self.ty_depth = self.ty_depth.max(p.child_depth);
                self.genargs.push(t);
                if p.eat_punct(Tok::Comma) {
                    self.genargs_top(p)
                } else {
                    p.expect_gt();
                    self.genargs_done(p)
                }
            }
            Done::Fenced(Fenced { error: h, .. }) => match self.stage {
                PatStage::GenArgs { .. } => {
                    p.child_depth = Depth::poison(p.span());
                    self.absorb(p, Done::Ty(TyRef::Error(h)))
                }
                _ => {
                    p.child_depth = Depth::poison(p.span());
                    self.absorb(p, Done::Expr(ExprRef::Error(h)))
                }
            },
            Done::Failed => Step::Pop(Done::Failed),
            _ => unreachable!("pattern frame receives expressions or types"),
        }
    }
}
