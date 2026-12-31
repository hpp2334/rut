//! Statements, blocks, `when` heads, and patterns: frames
//! for the statement grammar — keyword-led dispatch (peek 1), shared
//! when-heads for statement and expression positions, and the pattern
//! grammar. Blocks fence broken statements as `StmtRef::Error` slots
//! beside the survivors.

use crate::lexer::span::{Span, MAX_DEPTH};
use crate::lexer::token::Tok;
use crate::{
    BlockNode, BreakNode, ContinueNode, ElseBranch, ExprRef, ForCNode, ForOfNode, Handle, IfNode,
    PatElseNode, PatLitNode, PatPathNode, PatRef, PatWildNode, PathSeg, ReturnNode, StmtRef, TyRef,
    WhenArmNode, WhenExprNode, WhenStmtNode, WhileNode,
};

use crate::parser::expr::{AtomFrame, AtomMode, ExprFrame, ExprMode};
use crate::parser::frame::{Done, Frame, Step};
use crate::parser::item::{refuse_scope_head, starts_module_item, UNCLOSED_BRACE_MSG};
use crate::parser::ty::TypeFrame;
use crate::parser::{Name, Parser};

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
/// to the module frame.
fn closes_at_own_level_ahead(p: &Parser) -> bool {
    let mut depth = 0i32;
    for t in &p.toks[p.pos..] {
        match t.tok {
            Tok::LBrace => depth += 1,
            Tok::RBrace => {
                if depth == 0 {
                    return true;
                }
                depth -= 1;
            }
            Tok::Eof => break,
            _ => {}
        }
    }
    false
}

pub(crate) struct BlockFrame {
    lo: u32,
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
    /// the deepest statement expression inside this block
    depth: u32,
    before: usize,
    dmark: usize,
}

impl BlockFrame {
    pub(crate) fn strict(p: &Parser) -> Self {
        BlockFrame {
            lo: p.span().lo,
            lax: false,
            braced: true,
            stmts: Vec::new(),
            tail: None,
            depth: 0,
            before: p.pos,
            dmark: p.mark(),
        }
    }
    /// a lax block expects its own `{` but keeps the caller's `lo` for
    /// the span
    pub(crate) fn lax(p: &Parser, lo: u32) -> Self {
        BlockFrame {
            lo,
            lax: true,
            braced: false,
            stmts: Vec::new(),
            tail: None,
            depth: 0,
            before: p.pos,
            dmark: p.mark(),
        }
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
                self.braced = true;
            }
        } else if p.expect(Tok::LBrace).is_none() {
            return Step::Pop(Done::Failed);
        }
        self.next_stmt(p)
    }

    fn next_stmt(&mut self, p: &mut Parser) -> Step {
        let closed = p.eat_punct(Tok::RBrace);
        // A module-item head at a statement boundary closes the open
        // block and returns to the module frame. The statement grammar
        // owns the in-body `import`/`export` refusal when the block has
        // its own `}` ahead (one diag, body survives); an actually
        // unclosed body still recovers at the module-item head.
        let item_head = !closed
            && !p.at_eof()
            && starts_module_item(p)
            && !((p.at_kw("import") || p.at_kw("export")) && closes_at_own_level_ahead(p));
        if closed || p.at_eof() || item_head {
            if !closed && self.braced {
                p.err(Span::new(self.lo, self.lo + 1), UNCLOSED_BRACE_MSG);
            }
            let node = BlockNode {
                span: self.closed_span(p),
                // the `}` closed the block; EOF did not — the edit
                // lane's survivor rule asks exactly this
                closed,
                stmts: std::mem::take(&mut self.stmts),
                tail: self.tail.take(),
            }
            .alloc_plain(&mut p.ast);
            p.last_block_depth = 1 + self.depth;
            return Step::Pop(Done::Block(node));
        }
        self.before = p.pos;
        self.dmark = p.mark();
        p.last_expr_depth = 0;
        Step::Push(Frame::Stmt(StmtFrame::new()))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
            Done::Stmt(s) => {
                self.depth = self.depth.max(p.last_expr_depth);
                self.stmts.push(s);
            }
            Done::If(h) => {
                self.depth = self.depth.max(p.last_expr_depth);
                self.stmts.push(StmtRef::If(h));
            }
            Done::TailExpr(e) => {
                self.depth = self.depth.max(p.last_expr_depth);
                self.tail = Some(e);
            }
            Done::Fenced(h) => self.stmts.push(StmtRef::Error(h)),
            Done::Failed => {
                // the stmt-level fence: guarantee progress, resync, the
                // region becomes an ErrorNode IN the block
                if p.pos == self.before {
                    p.bump();
                }
                p.sync_stmt();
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
    lo: Span,
    stage: StmtStage,
    /// the `while` condition, held between its expression and its body
    while_cond: Option<ExprRef>,
    /// child AST depths accumulated for this statement node
    depth_init: u32,
    depth_cond: u32,
    depth_iter: u32,
    depth_update: u32,
    depth_ty: u32,
    /// the stmt start + diag watermark (the init-hole fence's extent)
    before: usize,
    dmark: usize,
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
    pub(crate) fn new() -> Self {
        StmtFrame {
            lo: Span::new(0, 0),
            stage: StmtStage::Dispatch,
            while_cond: None,
            depth_init: 0,
            depth_cond: 0,
            depth_iter: 0,
            depth_update: 0,
            depth_ty: 0,
            before: 0,
            dmark: 0,
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        self.lo = p.span();
        self.before = p.pos;
        self.dmark = p.mark();
        self.depth_init = 0;
        self.depth_cond = 0;
        self.depth_iter = 0;
        self.depth_update = 0;
        self.depth_ty = 0;
        match p.tok().clone() {
            Tok::Ident(kw) => match kw.as_str() {
                // `let` (always mutable) or `const` (the shallow
                // opt-out) — same frame, a flag; the span starts at the
                // head keyword
                "let" | "const" => {
                    let is_const = kw.as_str() == "const";
                    p.bump();
                    // `let (a, b) = ..` / `const (a, b) = ..` — tuple
                    // destructuring; the row's binding name is the FIRST
                    // list member (no extra token is consumed — v1's shape)
                    let Some(destructure) = destructure_list(p) else {
                        return Step::Pop(Done::Failed);
                    };
                    let name = match destructure.as_ref().and_then(|ns| ns.first().copied()) {
                        Some(n) => n,
                        None => {
                            let Some(name) = p.expect_ident("a binding name") else {
                                return Step::Pop(Done::Failed);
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
                    self.let_eq(p, is_const, name, destructure, None)
                }
                "if" => Step::Push(Frame::If(IfFrame::new())),
                "while" => {
                    p.bump();
                    p.expect(Tok::LParen);
                    self.stage = StmtStage::WhileCond;
                    Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
                }
                "for" => self.for_header(p),
                "return" => {
                    p.bump();
                    if matches!(p.tok(), Tok::Semi) {
                        p.expect(Tok::Semi);
                        if let Some(step) = self.over_stmt_depth(p, 1) {
                            return step;
                        }
                        return Step::Pop(Done::Stmt(
                            ReturnNode {
                                span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                                value: None,
                            }
                            .allocate(&mut p.ast),
                        ));
                    }
                    self.stage = StmtStage::RetVal;
                    Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
                }
                "when" => {
                    self.stage = StmtStage::When;
                    Step::Push(Frame::When(WhenFrame::new()))
                }
                "break" => {
                    p.bump();
                    p.expect(Tok::Semi);
                    if let Some(step) = self.over_stmt_depth(p, 1) {
                        return step;
                    }
                    Step::Pop(Done::Stmt(
                        BreakNode {
                            span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                        }
                        .allocate(&mut p.ast),
                    ))
                }
                "continue" => {
                    p.bump();
                    p.expect(Tok::Semi);
                    if let Some(step) = self.over_stmt_depth(p, 1) {
                        return step;
                    }
                    Step::Pop(Done::Stmt(
                        ContinueNode {
                            span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                        }
                        .allocate(&mut p.ast),
                    ))
                }
                // the top-level law: `import` (and its `export … from`
                // re-export) declares at module scope, `public` is a
                // member modifier. The head is refused ONCE at its own
                // span, the line resyncs through its `;`, and the frame
                // hands the fence up itself — the block's Failed
                // recovery would sync a second time and swallow the
                // next statement
                "import" | "export" => {
                    refuse_scope_head(p, kw.as_str());
                    // the edge's own `;` ends the line — the refusal is
                    // ONE diag and the line is the fence's whole extent
                    // (a balanced-brace sync would strand the edge's
                    // `from "…" ;` tail as a second, lying diag); a `}`
                    // at the line's own depth is the block's own and stays
                    let mut depth = 0i32;
                    loop {
                        match p.tok() {
                            Tok::Semi | Tok::Eof => break,
                            Tok::LBrace => {
                                depth += 1;
                                p.bump();
                            }
                            Tok::RBrace => {
                                if depth == 0 {
                                    break;
                                }
                                depth -= 1;
                                p.bump();
                            }
                            _ => {
                                p.bump();
                            }
                        }
                    }
                    p.eat_punct(Tok::Semi);
                    let (before, mark) = (self.before, self.dmark);
                    Step::Pop(Done::Stmt(StmtRef::Error(p.fence(before, mark))))
                }
                "public" => {
                    refuse_scope_head(p, kw.as_str());
                    p.sync_stmt();
                    p.eat_punct(Tok::Semi);
                    let (before, mark) = (self.before, self.dmark);
                    Step::Pop(Done::Stmt(StmtRef::Error(p.fence(before, mark))))
                }
                _ => self.expr_stmt(p),
            },
            _ => self.expr_stmt(p),
        }
    }

    /// Count a statement node's AST parent level against the one budget;
    /// past MAX_DEPTH emit the once-only verdict at the statement opener
    /// and return a shallow Error statement fence.
    fn over_stmt_depth(&mut self, p: &mut Parser, depth: u32) -> Option<Step> {
        if p.depth.saturating_add(depth) > MAX_DEPTH {
            let mark = p.mark();
            p.report_depth(self.lo);
            let full = Span::new(self.lo.lo, p.prev_end.max(self.lo.lo));
            let h = p.fence_span(full, mark);
            p.last_expr_depth = p.fenced_expr_depth();
            Some(Step::Pop(Done::Stmt(StmtRef::Error(h))))
        } else {
            p.last_expr_depth = depth;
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
        p.expect(Tok::Eq);
        self.stage = StmtStage::LetInit {
            is_const,
            name,
            destructure,
            ty,
        };
        Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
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
        let depth = 1 + self.depth_init.max(self.depth_ty);
        if let Some(step) = self.over_stmt_depth(p, depth) {
            return step;
        }
        let node = crate::LetStmtNode {
            span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
            is_const,
            name,
            destructure,
            ty,
            init,
        }
        .allocate(&mut p.ast);
        Step::Pop(Done::Stmt(node))
    }

    fn let_hole(
        &mut self,
        p: &mut Parser,
        is_const: bool,
        name: Name,
        destructure: Option<Vec<crate::Name>>,
        ty: Option<TyRef>,
    ) -> Step {
        // the ladder's part tier: the init failed — the LET survives
        // with an Error slot
        p.sync_stmt();
        let (before, mark) = (self.before, self.dmark);
        let hole = ExprRef::Error(p.fence(before, mark));
        self.let_done(p, is_const, name, destructure, ty, hole)
    }

    fn for_header(&mut self, p: &mut Parser) -> Step {
        p.bump(); // for
        p.expect(Tok::LParen);
        // the header head: `const` (the shallow opt-out — for-of's
        // per-iteration binding) or the plain `let`
        let is_const = if p.at_kw("const") {
            p.bump();
            true
        } else {
            if !p.at_kw("let") {
                p.err_here("expected `let` in a for header");
                p.sync_stmt();
                return Step::Pop(Done::Failed);
            }
            p.bump();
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
            p.bump();
            self.stage = StmtStage::ForIter {
                var,
                destructure,
                is_const,
            };
            return Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)));
        }
        // the induction variable is genuinely reassigned by the loop —
        // `const` is refused here (the one dedicated diag)
        if is_const {
            p.err_here("a `const` induction variable is reassigned by the loop — spell `let`");
        }
        if destructure.is_some() {
            p.err_here("a for-c induction variable takes no destructuring pattern");
        }
        p.expect(Tok::Eq);
        self.stage = StmtStage::ForInit { var };
        Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match (std::mem::replace(&mut self.stage, StmtStage::Dispatch), d) {
            (
                StmtStage::LetTy {
                    is_const,
                    name,
                    destructure,
                },
                Done::Ty(t),
            ) => {
                self.depth_ty = p.last_ty_depth;
                self.let_eq(p, is_const, name, destructure, Some(t))
            }
            // the incomplete rung: the annotation is being typed — the
            // let survives (absent annotation, Error-slot init), the
            // same shape the failed-init lane produces
            (
                StmtStage::LetTy {
                    is_const,
                    name,
                    destructure,
                },
                Done::Failed,
            ) => self.let_hole(p, is_const, name, destructure, None),
            (
                StmtStage::LetInit {
                    is_const,
                    name,
                    destructure,
                    ty,
                },
                Done::Expr(e),
            ) => {
                self.depth_init = p.last_expr_depth;
                self.let_done(p, is_const, name, destructure, ty, e)
            }
            // the failed init: the let survives with an Error slot
            (
                StmtStage::LetInit {
                    is_const,
                    name,
                    destructure,
                    ty,
                },
                Done::Failed,
            ) => self.let_hole(p, is_const, name, destructure, ty),
            (StmtStage::WhileCond, Done::Expr(cond)) => {
                self.depth_cond = p.last_expr_depth;
                p.expect(Tok::RParen);
                self.while_cond = Some(cond);
                self.stage = StmtStage::WhileBody;
                Step::Push(Frame::Block(BlockFrame::strict(p)))
            }
            (StmtStage::WhileBody, Done::Block(body)) => {
                let depth = 1 + self.depth_cond.max(p.last_block_depth);
                if let Some(step) = self.over_stmt_depth(p, depth) {
                    return step;
                }
                let cond = self.while_cond.take().expect("while without a condition");
                Step::Pop(Done::Stmt(
                    WhileNode {
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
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
                self.depth_iter = p.last_expr_depth;
                p.expect(Tok::RParen);
                self.stage = StmtStage::ForBodyOf {
                    var,
                    destructure,
                    is_const,
                    iter,
                };
                Step::Push(Frame::Block(BlockFrame::strict(p)))
            }
            (StmtStage::ForInit { var }, Done::Expr(init)) => {
                self.depth_init = p.last_expr_depth;
                p.expect(Tok::Semi);
                self.stage = StmtStage::ForCond { var, init };
                Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
            }
            (StmtStage::ForCond { var, init }, Done::Expr(cond)) => {
                self.depth_cond = p.last_expr_depth;
                p.expect(Tok::Semi);
                self.stage = StmtStage::ForUpdate { var, init, cond };
                Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
            }
            (StmtStage::ForUpdate { var, init, cond }, Done::Expr(update)) => {
                self.depth_update = p.last_expr_depth;
                p.expect(Tok::RParen);
                self.stage = StmtStage::ForBodyC {
                    var,
                    init,
                    cond,
                    update,
                };
                Step::Push(Frame::Block(BlockFrame::strict(p)))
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
                let depth = 1 + self.depth_iter.max(p.last_block_depth);
                if let Some(step) = self.over_stmt_depth(p, depth) {
                    return step;
                }
                Step::Pop(Done::Stmt(
                    ForOfNode {
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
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
                let depth = 1 + self
                    .depth_init
                    .max(self.depth_cond)
                    .max(self.depth_update)
                    .max(p.last_block_depth);
                if let Some(step) = self.over_stmt_depth(p, depth) {
                    return step;
                }
                Step::Pop(Done::Stmt(
                    ForCNode {
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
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
                let depth = 1 + p.last_expr_depth;
                p.expect(Tok::Semi);
                if let Some(step) = self.over_stmt_depth(p, depth) {
                    return step;
                }
                Step::Pop(Done::Stmt(
                    ReturnNode {
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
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
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                        scrut,
                        arms,
                    }
                    .allocate(&mut p.ast);
                    return Step::Pop(Done::TailExpr(node));
                }
                p.eat_punct(Tok::Semi);
                Step::Pop(Done::Stmt(
                    WhenStmtNode {
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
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
                Done::Fenced(h),
            ) => {
                self.depth_ty = p.fenced_expr_depth();
                self.let_eq(p, is_const, name, destructure, Some(TyRef::Error(h)))
            }
            (
                StmtStage::LetInit {
                    is_const,
                    name,
                    destructure,
                    ty,
                },
                Done::Fenced(h),
            ) => {
                self.depth_init = p.fenced_expr_depth();
                self.let_done(p, is_const, name, destructure, ty, ExprRef::Error(h))
            }
            (StmtStage::WhileCond, Done::Fenced(h)) => {
                self.depth_cond = p.fenced_expr_depth();
                p.expect(Tok::RParen);
                self.while_cond = Some(ExprRef::Error(h));
                self.stage = StmtStage::WhileBody;
                Step::Push(Frame::Block(BlockFrame::strict(p)))
            }
            (StmtStage::WhileBody, Done::Fenced(h)) => {
                let body = p.shallow_block(h);
                let depth = 1 + self.depth_cond.max(p.last_block_depth);
                if let Some(step) = self.over_stmt_depth(p, depth) {
                    return step;
                }
                let cond = self.while_cond.take().expect("while without a condition");
                Step::Pop(Done::Stmt(
                    WhileNode {
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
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
                Done::Fenced(h),
            ) => {
                self.depth_iter = p.fenced_expr_depth();
                p.expect(Tok::RParen);
                self.stage = StmtStage::ForBodyOf {
                    var,
                    destructure,
                    is_const,
                    iter: ExprRef::Error(h),
                };
                Step::Push(Frame::Block(BlockFrame::strict(p)))
            }
            (StmtStage::ForInit { var }, Done::Fenced(h)) => {
                self.depth_init = p.fenced_expr_depth();
                p.expect(Tok::Semi);
                self.stage = StmtStage::ForCond {
                    var,
                    init: ExprRef::Error(h),
                };
                Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
            }
            (StmtStage::ForCond { var, init }, Done::Fenced(h)) => {
                self.depth_cond = p.fenced_expr_depth();
                p.expect(Tok::Semi);
                self.stage = StmtStage::ForUpdate {
                    var,
                    init,
                    cond: ExprRef::Error(h),
                };
                Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
            }
            (StmtStage::ForUpdate { var, init, cond }, Done::Fenced(h)) => {
                self.depth_update = p.fenced_expr_depth();
                p.expect(Tok::RParen);
                self.stage = StmtStage::ForBodyC {
                    var,
                    init,
                    cond,
                    update: ExprRef::Error(h),
                };
                Step::Push(Frame::Block(BlockFrame::strict(p)))
            }
            (
                StmtStage::ForBodyOf {
                    var,
                    destructure,
                    is_const,
                    iter,
                },
                Done::Fenced(h),
            ) => {
                let body = p.shallow_block(h);
                let depth = 1 + self.depth_iter.max(p.last_block_depth);
                if let Some(step) = self.over_stmt_depth(p, depth) {
                    return step;
                }
                Step::Pop(Done::Stmt(
                    ForOfNode {
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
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
                Done::Fenced(h),
            ) => {
                let body = p.shallow_block(h);
                let depth = 1 + self
                    .depth_init
                    .max(self.depth_cond)
                    .max(self.depth_update)
                    .max(p.last_block_depth);
                if let Some(step) = self.over_stmt_depth(p, depth) {
                    return step;
                }
                Step::Pop(Done::Stmt(
                    ForCNode {
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                        var,
                        init,
                        cond,
                        update,
                        body,
                    }
                    .allocate(&mut p.ast),
                ))
            }
            (StmtStage::RetVal, Done::Fenced(h)) => {
                let depth = 1 + p.fenced_expr_depth();
                p.expect(Tok::Semi);
                if let Some(step) = self.over_stmt_depth(p, depth) {
                    return step;
                }
                Step::Pop(Done::Stmt(
                    ReturnNode {
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                        value: Some(ExprRef::Error(h)),
                    }
                    .allocate(&mut p.ast),
                ))
            }
            (StmtStage::Expr, Done::Fenced(h)) => {
                let e = ExprRef::Error(h);
                if matches!(p.tok(), Tok::RBrace) {
                    return Step::Pop(Done::TailExpr(e));
                }
                p.expect(Tok::Semi);
                Step::Pop(Done::Stmt(StmtRef::Expr(e)))
            }
            (StmtStage::When, Done::Fenced(h)) => {
                p.eat_punct(Tok::Semi);
                Step::Pop(Done::Stmt(StmtRef::Error(h)))
            }
            (StmtStage::Dispatch, Done::Fenced(h)) => {
                p.eat_punct(Tok::Semi);
                Step::Pop(Done::Stmt(StmtRef::Error(h)))
            }
            (_, Done::Failed) => Step::Pop(Done::Failed),
            (_, d) => unreachable!("statement frame received the wrong child: {:?}", d),
        }
    }
}

// ---- if / else-if chains ----

pub(crate) struct IfFrame {
    lo: u32,
    stage: IfStage,
    cond: Option<ExprRef>,
    then: Option<Handle<BlockNode>>,
    /// deepest child (condition / then / else) AST depth
    depth: u32,
}

enum IfStage {
    Cond,
    Then,
    Else,
}

impl IfFrame {
    pub(crate) fn new() -> Self {
        IfFrame {
            lo: 0,
            stage: IfStage::Cond,
            cond: None,
            then: None,
            depth: 0,
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        self.lo = p.bump().span.lo; // if
        p.expect(Tok::LParen);
        Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        let d = match d {
            Done::Fenced(h) => match self.stage {
                IfStage::Cond => Done::Expr(ExprRef::Error(h)),
                IfStage::Then => Done::Block(p.shallow_block(h)),
                IfStage::Else => Done::Block(p.shallow_block(h)),
            },
            other => other,
        };
        match self.stage {
            IfStage::Cond => match d {
                Done::Expr(cond) => {
                    self.depth = self.depth.max(p.last_expr_depth);
                    p.expect(Tok::RParen);
                    self.cond = Some(cond);
                    self.stage = IfStage::Then;
                    Step::Push(Frame::Block(BlockFrame::strict(p)))
                }
                Done::Failed => Step::Pop(Done::Failed),
                _ => unreachable!("if condition is an expression"),
            },
            IfStage::Then => match d {
                Done::Block(then) => {
                    self.depth = self.depth.max(p.last_block_depth);
                    self.then = Some(then);
                    self.stage = IfStage::Else;
                    self.else_branch(p)
                }
                Done::Failed => Step::Pop(Done::Failed),
                _ => unreachable!("if then-branch is a block"),
            },
            IfStage::Else => match d {
                Done::Block(els) => {
                    self.depth = self.depth.max(p.last_block_depth);
                    self.finish(p, Some(ElseBranch::Block(els)))
                }
                Done::If(els) => {
                    self.depth = self.depth.max(p.last_expr_depth);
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
                Step::Push(Frame::If(IfFrame::new()))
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
        p.last_expr_depth = 1 + self.depth;
        Step::Pop(Done::If(node))
    }
}

// ---- `when ( expr ) { arms }` — shared by stmt and expr positions ----

pub(crate) struct WhenFrame {
    lo: Span,
    stage: WhenStage,
    scrut: Option<ExprRef>,
    arms: Vec<Handle<WhenArmNode>>,
    /// the arm under construction
    arm_sp: Span,
    arm_pats: Vec<PatRef>,
    arm_is_block: bool,
    /// deepest scrutinee / arm body AST depth
    depth: u32,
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
    pub(crate) fn new() -> Self {
        WhenFrame {
            lo: Span::new(0, 0),
            stage: WhenStage::Scrut,
            scrut: None,
            arms: Vec::new(),
            arm_sp: Span::new(0, 0),
            arm_pats: Vec::new(),
            arm_is_block: false,
            depth: 0,
            before: 0,
            dmark: 0,
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        self.lo = p.span();
        p.bump(); // when
        p.expect(Tok::LParen);
        Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        let d = match d {
            Done::Fenced(h) => match self.stage {
                WhenStage::Scrut => Done::Expr(ExprRef::Error(h)),
                WhenStage::Pats => {
                    p.last_pat_depth = p.fenced_expr_depth();
                    Done::Pat(PatRef::Error(h))
                }
                WhenStage::Body => {
                    if p.fence_kind() == crate::parser::frame::FenceKind::Block {
                        Done::Block(p.shallow_block(h))
                    } else {
                        Done::Expr(ExprRef::Error(h))
                    }
                }
                WhenStage::Arms => return Step::Pop(Done::Fenced(h)),
            },
            other => other,
        };
        match self.stage {
            WhenStage::Scrut => match d {
                Done::Expr(scrut) => {
                    self.depth = self.depth.max(p.last_expr_depth);
                    p.expect(Tok::RParen);
                    p.expect(Tok::LBrace);
                    self.scrut = Some(scrut);
                    self.stage = WhenStage::Arms;
                    self.arms_top(p)
                }
                Done::Failed => Step::Pop(Done::Failed),
                _ => unreachable!("when scrutinee is an expression"),
            },
            WhenStage::Pats => match d {
                Done::Pat(pat) => {
                    self.depth = self.depth.max(p.last_pat_depth);
                    self.arm_pats.push(pat);
                    if p.eat_punct(Tok::Comma) {
                        if matches!(p.tok(), Tok::Arrow) {
                            self.step_body(p)
                        } else {
                            Step::Push(Frame::Pattern(PatternFrame::new()))
                        }
                    } else {
                        self.step_body(p)
                    }
                }
                // a failed pattern fences its slot; the arm continues
                Done::Failed => {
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

    fn arms_top(&mut self, p: &mut Parser) -> Step {
        if p.eat_punct(Tok::RBrace) {
            let scrut = self.scrut.take().expect("when without a scrutinee");
            let arms = std::mem::take(&mut self.arms);
            p.last_expr_depth = 1 + self.depth;
            return Step::Pop(Done::WhenParts { scrut, arms });
        }
        self.before = p.pos;
        self.dmark = p.mark();
        self.arm_sp = p.span();
        self.arm_pats = Vec::new();
        self.stage = WhenStage::Pats;
        Step::Push(Frame::Pattern(PatternFrame::new()))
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
        let body_depth = match &d {
            Done::Expr(_) => p.last_expr_depth,
            Done::Block(_) => p.last_block_depth,
            _ => 0,
        };
        self.depth = self.depth.max(body_depth);
        let body = match d {
            Done::Expr(e) => e,
            Done::Block(b) => ExprRef::Block(b),
            Done::Failed => return Step::Pop(Done::Failed),
            _ => unreachable!("when arm body is an expression or block"),
        };
        // comma required between expression arms, optional after block
        // arms (the corpus uses `,` after both)
        let had_comma = p.eat_punct(Tok::Comma);
        if !self.arm_is_block && !had_comma && !matches!(p.tok(), Tok::RBrace) {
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
        if p.pos == self.before {
            p.bump(); // guarantee progress
        }
        self.stage = WhenStage::Arms;
        self.arms_top(p)
    }
}

// ---- patterns ----

pub(crate) struct PatternFrame {
    sp: Span,
    stage: PatStage,
    segs: Vec<PathSeg>,
    genargs: Vec<TyRef>,
    /// deepest generic-argument type depth in the path pattern
    ty_depth: u32,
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
    pub(crate) fn new() -> Self {
        PatternFrame {
            sp: Span::new(0, 0),
            stage: PatStage::Path,
            segs: Vec::new(),
            genargs: Vec::new(),
            ty_depth: 0,
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        self.sp = p.span();
        p.last_pat_depth = 0;
        match p.tok().clone() {
            Tok::Int(..) | Tok::Float(..) | Tok::Bool(_) | Tok::Str(_) | Tok::RawStr(_) => {
                self.stage = PatStage::Lit;
                Step::Push(Frame::Atom(AtomFrame::new(self.sp, AtomMode::Bare)))
            }
            Tok::Minus => {
                // negative literal pattern
                self.stage = PatStage::NegLit;
                Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::UnaryOnly)))
            }
            Tok::Ident(kw) if kw == "else" => {
                p.bump();
                Step::Pop(Done::Pat(
                    PatElseNode { span: self.sp }.allocate(&mut p.ast),
                ))
            }
            Tok::Ident(name) if name == "_" => {
                p.bump();
                Step::Pop(Done::Pat(
                    PatWildNode { span: self.sp }.allocate(&mut p.ast),
                ))
            }
            Tok::Ident(name) if name == "nil" => {
                // `nil` is a reserved word, not a path name — keep it as
                // a one-segment pattern path so the compiler owns the
                // `nil`-is-not-a-pattern diagnostic.
                let sp = p.bump().span;
                let ident = p.names.intern("nil");
                Step::Pop(Done::Pat(
                    PatPathNode {
                        span: self.sp,
                        segs: vec![PathSeg {
                            name: Name { ident, span: sp },
                            generics: Vec::new(),
                        }],
                    }
                    .allocate(&mut p.ast),
                ))
            }
            Tok::Ident(_) => {
                // path, possibly with generic args, possibly a constructor
                self.stage = PatStage::Path;
                self.path_run(p)
            }
            _ => {
                let found = p.peek(0).describe();
                p.err_here(format!("expected a pattern, found {found}"));
                Step::Pop(Done::Failed)
            }
        }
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
                p.bump();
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
        p.last_pat_depth = if self.ty_depth > 0 {
            1 + self.ty_depth
        } else {
            0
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
        Step::Push(Frame::Type(TypeFrame::new(p)))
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
                    p.last_pat_depth = 1 + p.last_expr_depth;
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
                self.ty_depth = self.ty_depth.max(p.last_ty_depth);
                self.genargs.push(t);
                if p.eat_punct(Tok::Comma) {
                    self.genargs_top(p)
                } else {
                    p.expect_gt();
                    self.genargs_done(p)
                }
            }
            Done::Fenced(h) => match self.stage {
                PatStage::GenArgs { .. } => {
                    p.last_ty_depth = p.fenced_expr_depth();
                    self.absorb(p, Done::Ty(TyRef::Error(h)))
                }
                _ => {
                    p.last_expr_depth = p.fenced_expr_depth();
                    self.absorb(p, Done::Expr(ExprRef::Error(h)))
                }
            },
            Done::Failed => Step::Pop(Done::Failed),
            _ => unreachable!("pattern frame receives expressions or types"),
        }
    }
}
