//! The statement frame — keyword-led dispatch (peek 1): let/const
//! (the let rung keeps a real `LetStmt` with its Error slot), the loop
//! headers, jumps, the when/if dispatch, and the tail law.

use super::block::BlockFrame;
use super::expr::{ExprFrame, ExprMode};
use super::if_::IfFrame;
use super::type_::TypeFrame;
use super::when::WhenFrame;
use super::{Boundary, Depth, Done, FenceKind, Fenced, Frame, Inbox, RecoverReq, Step};
use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::parser::{Name, Parser};
use crate::{
    BreakNode, ContinueNode, ExprRef, ForCNode, ForOfNode, ReturnNode, StmtRef, TyRef,
    WhenExprNode, WhenStmtNode, WhileNode,
};

/// a standalone block is not a statement — blocks belong to
/// if/while/for/function/when
pub(crate) const STANDALONE_BLOCK_MSG: &str =
    "a standalone block is not a statement — blocks belong to if/while/for/function/when";

/// Is the fault token a group closer or `Eof`? THE INITIALIZER LAW's
/// unconditional arms: such a token keeps the cursor whatever the
/// initializer consumed — recovery around it would change a shape the
/// enclosing frame owns.
fn let_fault_closes(t: &Tok) -> bool {
    matches!(t, Tok::RBrace | Tok::RParen | Tok::RBracket | Tok::Eof)
}

/// Does a malformed `let`'s fault token begin the next statement /
/// expression (or close the enclosing construct / EOF)? Such a token
/// stays for the parent; a tail token is consumed by recovery. THE
/// INITIALIZER LAW consults the closer/`Eof` arms unconditionally
/// ([`let_fault_closes`]) and the rest only for an initializer that
/// consumed at least one token (`preserve_let` gates the read).
fn let_fault_keeps_cursor(t: &Tok) -> bool {
    let_fault_closes(t)
        || matches!(
            t,
            Tok::Ident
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

impl Parser<'_> {
    /// The optional `(a, b, ..)` destructuring list shared by `let` and
    /// `for` headers. `Some(None)` = a plain single binding; `None` = the
    /// list itself failed to parse.
    fn destructure_list(&mut self) -> Option<Option<Vec<crate::Name>>> {
        if !matches!(self.tok(), Tok::LParen) {
            return Some(None);
        }
        self.bump();
        let mut names: Vec<crate::Name> = Vec::new();
        loop {
            let n = self.expect_ident("a binding name")?;
            names.push(n);
            if !self.eat_punct(Tok::Comma) {
                break;
            }
            if matches!(self.tok(), Tok::RParen) {
                break; // trailing comma
            }
        }
        self.expect(Tok::RParen);
        Some(Some(names))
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
    /// the token index the initializer's expression frame was pushed at —
    /// THE INITIALIZER LAW's "consumed" read in `preserve_let` (`p.pos()`
    /// past it means the initializer consumed a token). Written at the
    /// push; 0 until then, and `pos > 0` holds for every statement that
    /// reached a binding, so a statement whose initializer frame never
    /// ran reads as consumed and the fault table answers as before.
    init_pos: usize,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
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
            init_pos: 0,
            inbox: Inbox::EMPTY,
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

    /// The driver's one write into this frame (`Frame::deliver`).
    pub(super) fn deliver(&mut self, d: Done) {
        self.inbox.deliver(d)
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        match self.inbox.take() {
            None => self.enter(p),
            Some(d) => {
                let d = match d {
                    // the statement fence stays a value: the keeping block frame
                    // lands it — or drops it behind an Error slot (the fence bound)
                    Done::Fenced(f) if f.kind == FenceKind::Stmt => {
                        return Step::Pop(Done::Fenced(f))
                    }
                    other => other,
                };
                match (std::mem::replace(&mut self.stage, StmtStage::Dispatch), d) {
                    (
                        StmtStage::LetTy {
                            is_const,
                            name,
                            destructure,
                        },
                        Done::Ty(t, d),
                    ) => {
                        self.depth_ty = d;
                        if p.mark() > self.diag_mark {
                            // the type frame already emitted its located row
                            // (e.g. partial `layout::` at the typing edge):
                            // keep the parsed type without a second `=` row
                            self.preserve_let(p, is_const, name, destructure, Some(t))
                        } else {
                            self.let_eq(p, is_const, name, destructure, Some(t))
                        }
                    }
                    // the incomplete rung: the annotation is being typed —
                    // THE let rung: the statement keeps its binding, a real
                    // `LetStmt` with no type and an Error init slot; the
                    // damage is the Error itself, no second fence
                    (
                        StmtStage::LetTy {
                            is_const,
                            name,
                            destructure,
                        },
                        Done::Failed,
                    ) => self.preserve_let(p, is_const, name, destructure, None),
                    (
                        StmtStage::LetInit {
                            is_const,
                            name,
                            destructure,
                            ty,
                        },
                        Done::Expr(e, d),
                    ) => {
                        self.depth_init = d;
                        self.let_done(p, is_const, name, destructure, ty, e)
                    }
                    // the failed init: THE let rung again — the statement
                    // keeps its binding, a real `LetStmt` with the parsed
                    // annotation (when one parsed) and an Error init slot;
                    // the damage is the Error itself, no second fence
                    (
                        StmtStage::LetInit {
                            is_const,
                            name,
                            destructure,
                            ty,
                        },
                        Done::Failed,
                    ) => self.preserve_let(p, is_const, name, destructure, ty),
                    (
                        StmtStage::LetRecover {
                            is_const,
                            name,
                            destructure,
                            ty,
                        },
                        Done::Fenced(Fenced { error, .. }),
                    ) => {
                        let h = p.alloc(error);
                        self.depth_init = Depth::ZERO;
                        self.finish_let(p, is_const, name, destructure, ty, ExprRef::Error(h))
                    }
                    (StmtStage::WhileCond, Done::Expr(cond, d)) => {
                        self.depth_cond = d;
                        p.expect(Tok::RParen);
                        self.while_cond = Some(cond);
                        self.stage = StmtStage::WhileBody;
                        Step::Push(Frame::Block(BlockFrame::body(p)))
                    }
                    (StmtStage::WhileBody, Done::Block(body, d)) => {
                        let child = self.depth_cond.max(d);
                        let depth = Depth::wrap(child, self.opener);
                        if let Some(step) = self.over_stmt_depth(p, depth) {
                            return step;
                        }
                        let cond = self.while_cond.take().expect("while without a condition");
                        Step::Pop(Done::Stmt(
                            p.alloc(WhileNode {
                                span: p.span_from(self.opener.lo),
                                cond,
                                body,
                            }),
                            depth,
                        ))
                    }
                    (
                        StmtStage::ForIter {
                            var,
                            destructure,
                            is_const,
                        },
                        Done::Expr(iter, d),
                    ) => {
                        self.depth_iter = d;
                        p.expect(Tok::RParen);
                        self.stage = StmtStage::ForBodyOf {
                            var,
                            destructure,
                            is_const,
                            iter,
                        };
                        Step::Push(Frame::Block(BlockFrame::body(p)))
                    }
                    (StmtStage::ForInit { var }, Done::Expr(init, d)) => {
                        self.depth_init = d;
                        let semi = p.expect(Tok::Semi).unwrap_or(self.opener);
                        self.stage = StmtStage::ForCond { var, init };
                        Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, semi)))
                    }
                    (StmtStage::ForCond { var, init }, Done::Expr(cond, d)) => {
                        self.depth_cond = d;
                        let semi = p.expect(Tok::Semi).unwrap_or(self.opener);
                        self.stage = StmtStage::ForUpdate { var, init, cond };
                        Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, semi)))
                    }
                    (StmtStage::ForUpdate { var, init, cond }, Done::Expr(update, d)) => {
                        self.depth_update = d;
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
                        Done::Block(body, d),
                    ) => {
                        let child = self.depth_iter.max(d);
                        let depth = Depth::wrap(child, self.opener);
                        if let Some(step) = self.over_stmt_depth(p, depth) {
                            return step;
                        }
                        Step::Pop(Done::Stmt(
                            p.alloc(ForOfNode {
                                span: p.span_from(self.opener.lo),
                                var,
                                destructure,
                                is_const,
                                iter,
                                body,
                            }),
                            depth,
                        ))
                    }
                    (
                        StmtStage::ForBodyC {
                            var,
                            init,
                            cond,
                            update,
                        },
                        Done::Block(body, d),
                    ) => {
                        let child = self
                            .depth_init
                            .max(self.depth_cond)
                            .max(self.depth_update)
                            .max(d);
                        let depth = Depth::wrap(child, self.opener);
                        if let Some(step) = self.over_stmt_depth(p, depth) {
                            return step;
                        }
                        Step::Pop(Done::Stmt(
                            p.alloc(ForCNode {
                                span: p.span_from(self.opener.lo),
                                var,
                                init,
                                cond,
                                update,
                                body,
                            }),
                            depth,
                        ))
                    }
                    (StmtStage::RetVal, Done::Expr(v, d)) => {
                        let depth = Depth::wrap(d, self.opener);
                        p.expect(Tok::Semi);
                        if let Some(step) = self.over_stmt_depth(p, depth) {
                            return step;
                        }
                        Step::Pop(Done::Stmt(
                            p.alloc(ReturnNode {
                                span: p.span_from(self.opener.lo),
                                value: Some(v),
                            }),
                            depth,
                        ))
                    }
                    (StmtStage::Expr, Done::Expr(e, d)) => {
                        // the tail law: the `;` decides. A `}` IMMEDIATELY after
                        // the expression makes it the block's tail (no `;` — the
                        // implicit value, Rust-style); anything else still
                        // demands the `;`
                        if matches!(p.tok(), Tok::RBrace) {
                            return Step::Pop(Done::TailExpr(e, d));
                        }
                        p.expect(Tok::Semi);
                        Step::Pop(Done::Stmt(StmtRef::Expr(e), d))
                    }
                    (StmtStage::When, Done::WhenParts { scrut, arms, depth }) => {
                        // the tail law: a `when` IMMEDIATELY before the enclosing
                        // block's `}` is its tail expression (no `;`); anything
                        // else stays the statement form
                        if matches!(p.tok(), Tok::RBrace) {
                            let node = p.alloc(WhenExprNode {
                                span: p.span_from(self.opener.lo),
                                scrut,
                                arms,
                            });
                            return Step::Pop(Done::TailExpr(node, depth));
                        }
                        p.eat_punct(Tok::Semi);
                        Step::Pop(Done::Stmt(
                            p.alloc(WhenStmtNode {
                                span: p.span_from(self.opener.lo),
                                scrut,
                                arms,
                            }),
                            depth,
                        ))
                    }
                    // the `if` child (pushed from Dispatch) completes the statement.
                    // The `;` decides (the expression law): a trailing `;` after
                    // the statement form only ever DISCARDS
                    (StmtStage::Dispatch, Done::If(h, d)) => {
                        p.eat_punct(Tok::Semi);
                        Step::Pop(Done::Stmt(StmtRef::If(h), d))
                    }
                    (
                        StmtStage::LetTy {
                            is_const,
                            name,
                            destructure,
                        },
                        Done::Fenced(Fenced { error, depth, .. }),
                    ) => {
                        let h = p.alloc(error);
                        self.depth_ty = depth;
                        self.let_eq(p, is_const, name, destructure, Some(TyRef::Error(h)))
                    }
                    (
                        StmtStage::LetInit {
                            is_const,
                            name,
                            destructure,
                            ty,
                        },
                        Done::Fenced(Fenced { error, depth, .. }),
                    ) => {
                        let h = p.alloc(error);
                        self.depth_init = depth;
                        self.let_done(p, is_const, name, destructure, ty, ExprRef::Error(h))
                    }
                    (StmtStage::WhileCond, Done::Fenced(Fenced { error, depth, .. })) => {
                        let h = p.alloc(error);
                        self.depth_cond = depth;
                        p.expect(Tok::RParen);
                        self.while_cond = Some(ExprRef::Error(h));
                        self.stage = StmtStage::WhileBody;
                        Step::Push(Frame::Block(BlockFrame::body(p)))
                    }
                    (StmtStage::WhileBody, Done::Fenced(f)) => {
                        let h = p.alloc(f.error);
                        let (body, d) = p.shallow_block(h, f.depth);
                        let child = self.depth_cond.max(d);
                        let depth = Depth::wrap(child, self.opener);
                        if let Some(step) = self.over_stmt_depth(p, depth) {
                            return step;
                        }
                        let cond = self.while_cond.take().expect("while without a condition");
                        Step::Pop(Done::Stmt(
                            p.alloc(WhileNode {
                                span: p.span_from(self.opener.lo),
                                cond,
                                body,
                            }),
                            depth,
                        ))
                    }
                    (
                        StmtStage::ForIter {
                            var,
                            destructure,
                            is_const,
                        },
                        Done::Fenced(Fenced { error, depth, .. }),
                    ) => {
                        let h = p.alloc(error);
                        self.depth_iter = depth;
                        p.expect(Tok::RParen);
                        self.stage = StmtStage::ForBodyOf {
                            var,
                            destructure,
                            is_const,
                            iter: ExprRef::Error(h),
                        };
                        Step::Push(Frame::Block(BlockFrame::body(p)))
                    }
                    (StmtStage::ForInit { var }, Done::Fenced(Fenced { error, depth, .. })) => {
                        let h = p.alloc(error);
                        self.depth_init = depth;
                        let semi = p.expect(Tok::Semi).unwrap_or(self.opener);
                        self.stage = StmtStage::ForCond {
                            var,
                            init: ExprRef::Error(h),
                        };
                        Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, semi)))
                    }
                    (
                        StmtStage::ForCond { var, init },
                        Done::Fenced(Fenced { error, depth, .. }),
                    ) => {
                        let h = p.alloc(error);
                        self.depth_cond = depth;
                        let semi = p.expect(Tok::Semi).unwrap_or(self.opener);
                        self.stage = StmtStage::ForUpdate {
                            var,
                            init,
                            cond: ExprRef::Error(h),
                        };
                        Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, semi)))
                    }
                    (
                        StmtStage::ForUpdate { var, init, cond },
                        Done::Fenced(Fenced { error, depth, .. }),
                    ) => {
                        let h = p.alloc(error);
                        self.depth_update = depth;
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
                        Done::Fenced(f),
                    ) => {
                        let h = p.alloc(f.error);
                        let (body, d) = p.shallow_block(h, f.depth);
                        let child = self.depth_iter.max(d);
                        let depth = Depth::wrap(child, self.opener);
                        if let Some(step) = self.over_stmt_depth(p, depth) {
                            return step;
                        }
                        Step::Pop(Done::Stmt(
                            p.alloc(ForOfNode {
                                span: p.span_from(self.opener.lo),
                                var,
                                destructure,
                                is_const,
                                iter,
                                body,
                            }),
                            depth,
                        ))
                    }
                    (
                        StmtStage::ForBodyC {
                            var,
                            init,
                            cond,
                            update,
                        },
                        Done::Fenced(f),
                    ) => {
                        let h = p.alloc(f.error);
                        let (body, d) = p.shallow_block(h, f.depth);
                        let child = self
                            .depth_init
                            .max(self.depth_cond)
                            .max(self.depth_update)
                            .max(d);
                        let depth = Depth::wrap(child, self.opener);
                        if let Some(step) = self.over_stmt_depth(p, depth) {
                            return step;
                        }
                        Step::Pop(Done::Stmt(
                            p.alloc(ForCNode {
                                span: p.span_from(self.opener.lo),
                                var,
                                init,
                                cond,
                                update,
                                body,
                            }),
                            depth,
                        ))
                    }
                    (StmtStage::RetVal, Done::Fenced(Fenced { error, depth, .. })) => {
                        let h = p.alloc(error);
                        let depth = Depth::wrap(depth, self.opener);
                        p.expect(Tok::Semi);
                        if let Some(step) = self.over_stmt_depth(p, depth) {
                            return step;
                        }
                        Step::Pop(Done::Stmt(
                            p.alloc(ReturnNode {
                                span: p.span_from(self.opener.lo),
                                value: Some(ExprRef::Error(h)),
                            }),
                            depth,
                        ))
                    }
                    (StmtStage::Expr, Done::Fenced(f)) => {
                        let h = p.alloc(f.error);
                        let e = ExprRef::Error(h);
                        if matches!(p.tok(), Tok::RBrace) {
                            return Step::Pop(Done::TailExpr(e, f.depth));
                        }
                        p.expect(Tok::Semi);
                        Step::Pop(Done::Stmt(StmtRef::Expr(e), f.depth))
                    }
                    (StmtStage::When, Done::Fenced(f)) => {
                        let h = p.alloc(f.error);
                        p.eat_punct(Tok::Semi);
                        Step::Pop(Done::Stmt(StmtRef::Error(h), f.depth))
                    }
                    (StmtStage::Dispatch, Done::Fenced(f)) => {
                        let h = p.alloc(f.error);
                        p.eat_punct(Tok::Semi);
                        Step::Pop(Done::Stmt(StmtRef::Error(h), f.depth))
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
    }

    /// The statement's first entry: keyword-led dispatch (peek 1).
    fn enter(&mut self, p: &mut Parser) -> Step {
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
            let Some(destructure) = p.destructure_list() else {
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
                    p.alloc(ReturnNode {
                        span: p.span_from(self.opener.lo),
                        value: None,
                    }),
                    depth,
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
                p.alloc(BreakNode {
                    span: p.span_from(self.opener.lo),
                }),
                depth,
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
                p.alloc(ContinueNode {
                    span: p.span_from(self.opener.lo),
                }),
                depth,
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
            p.refuse_scope_head(kw);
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
        let kind = p.decl_head_kind()?;
        let head = p.span();
        p.err(head, kind.decl_message());
        Some(Step::Recover(RecoverReq {
            kind: FenceKind::Stmt,
            region_lo: self.opener.lo,
            offender: head,
            boundary: Boundary::BalancedBrace,
        }))
    }

    /// Count a statement node's AST parent level against the one budget;
    /// past MAX_DEPTH emit the once-only verdict at the deepest crossing
    /// child's opener/operator (`depth.at`) and return a shallow Error
    /// statement fence.
    fn over_stmt_depth(&mut self, p: &mut Parser, depth: Depth) -> Option<Step> {
        let total = p.depth_total(self.cost, depth.n);
        if Parser::over_depth(total) {
            let at = if depth.n > 0 { depth.at } else { self.opener };
            let mark = p.report_depth(at);
            let full = p.span_from(self.opener.lo);
            let e = p.fence_span(full, mark);
            let h = p.alloc(e);
            Some(Step::Pop(Done::Stmt(StmtRef::Error(h), Depth::poison(at))))
        } else {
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
            self.init_pos = p.pos();
            return Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, eq)));
        }
        // missing `=`: one located row; THE let rung — the statement
        // keeps its binding with an Error init slot (the untyped shape
        // lands in the same arm once the initializer attempt fails)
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
        self.init_pos = p.pos();
        Step::Push(Frame::Expr(ExprFrame::at(p, ExprMode::Full, self.opener)))
    }

    /// THE let rung: a `let`/`const` whose name parsed is a real
    /// `LetStmt` — the damage is an `Error` in the broken slot
    /// (initializer or annotation), no typed/untyped distinction, no
    /// second fence. The fault token either begins the next statement
    /// / is a closer (leave it for the parent) or is the current
    /// statement's tail (the one recovery transaction consumes it
    /// once).
    fn preserve_let(
        &mut self,
        p: &mut Parser,
        is_const: bool,
        name: Name,
        destructure: Option<Vec<crate::Name>>,
        ty: Option<TyRef>,
    ) -> Step {
        self.depth_init = Depth::ZERO;
        // THE INITIALIZER LAW: an initializer that consumed nothing owns
        // its fault token — the token is the initializer's first, never a
        // statement head — and the statement recovers to its `;`. Only an
        // initializer that consumed a token can leave its fault token to
        // the next statement; a closer or `Eof` keeps the cursor whatever
        // the initializer consumed.
        let consumed = p.pos() > self.init_pos;
        let keeps = let_fault_closes(p.tok()) || (consumed && let_fault_keeps_cursor(p.tok()));
        if keeps {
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
        let span = p.span_from(self.opener.lo);
        let mark = self.diag_mark;
        let e = p.fence_span(span, mark);
        let h = p.alloc(e);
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
        let node = p.alloc(crate::LetStmtNode {
            span: p.span_from(self.opener.lo),
            is_const,
            name,
            destructure,
            ty,
            init,
        });
        Step::Pop(Done::Stmt(node, depth))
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
        let Some(destructure) = p.destructure_list() else {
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
}
