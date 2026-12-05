//! Types and the two far-decision balancing scans (§4.2):
//! scan_is_lambda ( ( ... ) then => ) and scan_is_generic_args
//! ( < ... > then ( or . ). Read-only lookahead; no backtracking.

use crate::{
    PathSeg, TyArrayNode, TyFnNode, TyOptNode, TyPathNode, TyRef, TyTupleNode, TyTypeofNode,
    TyUnionNode,
};
use rut_lexer::span::Span;
use rut_lexer::token::Tok;

use crate::parser::frame::{Done, Frame, Step};
use crate::parser::{Name, Parser};
use rut_core::sym;

pub(crate) struct TypeFrame {
    lo: Span,
    /// A completed type continues on `|` as a union bound —
    /// only where unions are legal (the alias target and `requires`
    /// bounds); elsewhere `|` stays the binary operator
    allow_union: bool,
    stage: TyStage,
}

enum TyStage {
    Init,
    /// `?T` — the nullable
    Opt,
    /// `[T]` — the array type
    Bracket,
    /// `(A, B)` / `(T)` — tuple, grouping
    Tuple {
        elems: Vec<TyRef>,
    },
    /// `fn(...)`: collecting parameter types
    FnParams {
        params: Vec<TyRef>,
    },
    /// `fn(...) ->`: waiting for the return type
    FnRet {
        params: Vec<TyRef>,
    },
    /// a path type, possibly mid-dot-chain
    Path {
        segs: Vec<PathSeg>,
    },
    /// inside a `<..>` after a segment name
    GenArgs {
        segs: Vec<PathSeg>,
        seg_name: Name,
        args: Vec<TyRef>,
    },
    /// `A | B` — a union bound
    Union {
        elems: Vec<TyRef>,
    },
    /// `typeof` — waiting for its one expression operand
    TypeofExpr {
        /// the keyword's own span — the anchored parse error's extent
        lo: Span,
    },
}

impl TypeFrame {
    pub(crate) fn new(p: &Parser) -> Self {
        TypeFrame {
            lo: p.span(),
            allow_union: false,
            stage: TyStage::Init,
        }
    }

    /// A position where a union is legal: the alias target
    /// (`type U = A | B;`) and a `requires` bound (`T requires A | B`).
    pub(crate) fn new_bound(p: &Parser) -> Self {
        TypeFrame {
            lo: p.span(),
            allow_union: true,
            stage: TyStage::Init,
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        match self.stage {
            TyStage::Init => {
                // `?T` — the nullable type: prefix, binds tightest
                if p.eat_punct(Tok::Question) {
                    self.stage = TyStage::Opt;
                    return Step::Push(Frame::Type(TypeFrame::new(p)));
                }
                // `[T]` — the array type
                if p.eat_punct(Tok::LBracket) {
                    self.stage = TyStage::Bracket;
                    return Step::Push(Frame::Type(TypeFrame::new(p)));
                }
                // tuple type `(A, B)` / grouping `(T)`
                if p.eat_punct(Tok::LParen) {
                    self.stage = TyStage::Tuple { elems: Vec::new() };
                    return self.tuple_top(p);
                }
                // fn type: `fn(Store, P) -> R`
                if p.at_kw("fn") && matches!(p.peek(1).tok, Tok::LParen) {
                    p.bump();
                    p.expect(Tok::LParen);
                    self.stage = TyStage::FnParams { params: Vec::new() };
                    return self.fnparams_top(p);
                }
                // `typeof e` — the type-of operator: one expression
                // operand, checked by the checker but never evaluated
                if p.at_kw("typeof") {
                    let lo = p.span();
                    p.bump();
                    if !crate::parser::expr::tok_starts_expr(p.tok()) {
                        let found = p.peek(0).describe();
                        p.err(
                            lo,
                            format!("`typeof` needs an expression operand — found {found}"),
                        );
                        return Step::Pop(Done::Failed);
                    }
                    self.stage = TyStage::TypeofExpr { lo };
                    return Step::Push(Frame::Expr(crate::parser::expr::ExprFrame::new(
                        p,
                        crate::parser::expr::ExprMode::UnaryOnly,
                    )));
                }
                // `typeid` in type position — the misplacement the
                // vocabulary law diagnoses (it is a value spelling)
                if p.at_kw("typeid") {
                    let lo = p.span();
                    p.err(lo, "`typeid` is a value, not a type");
                    p.bump();
                    return Step::Pop(Done::Failed);
                }
                // a trait name in type position is the object type
                self.stage = TyStage::Path { segs: Vec::new() };
                self.path_run(p)
            }
            _ => unreachable!("stepped a suspended type frame"),
        }
    }

    /// `::`-separated path segments; generic args pause at a child frame
    fn path_run(&mut self, p: &mut Parser) -> Step {
        loop {
            let Some(name) = p.expect_ident("a type name") else {
                // the incomplete rung: the path continues (`layout::`
                // at the typing edge) — the partial type path keeps a
                // real slot instead of fencing (a path with no head is
                // identity damage: the fence stands)
                let segs = match &mut self.stage {
                    TyStage::Path { segs } => std::mem::take(segs),
                    _ => Vec::new(),
                };
                if segs.is_empty() {
                    return Step::Pop(Done::Failed);
                }
                let t = TyPathNode {
                    span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                    segs,
                }
                .allocate(&mut p.ast);
                return self.pop_or_union(p, t);
            };
            // `Self` — the enclosing type's own name: a SINGLE-seg
            // spelling is the tree's own kind (`Self::A` stays a path)
            if name.id == sym::SELF_TY
                && matches!(&self.stage, TyStage::Path { segs } if segs.is_empty())
                && !matches!(p.tok(), Tok::Colon2 | Tok::Lt)
            {
                let t = crate::SelfTyNode {
                    span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                }
                .allocate(&mut p.ast);
                return self.pop_or_union(p, t);
            }
            if matches!(p.tok(), Tok::Lt) {
                // type position: `<` is always generic args
                p.bump();
                let segs = match &mut self.stage {
                    TyStage::Path { segs } => std::mem::take(segs),
                    _ => unreachable!(),
                };
                self.stage = TyStage::GenArgs {
                    segs,
                    seg_name: name,
                    args: Vec::new(),
                };
                return self.genargs_top(p);
            }
            if let TyStage::Path { segs, .. } = &mut self.stage {
                segs.push(PathSeg {
                    name: crate::Name {
                        ident: name.id,
                        span: name.span,
                    },
                    generics: Vec::new(),
                });
            }
            if !p.eat_punct(Tok::Colon2) {
                return self.path_pop(p);
            }
        }
    }

    fn path_resume(&mut self, p: &mut Parser) -> Step {
        if p.eat_punct(Tok::Colon2) {
            self.path_run(p)
        } else {
            self.path_pop(p)
        }
    }

    fn path_pop(&mut self, p: &mut Parser) -> Step {
        let segs = match &mut self.stage {
            TyStage::Path { segs } => std::mem::take(segs),
            _ => unreachable!(),
        };
        let t = TyPathNode {
            span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
            segs,
        }
        .allocate(&mut p.ast);
        self.pop_or_union(p, t)
    }

    /// A completed type either pops — or a `|` follows and it continues
    /// as a union bound.
    fn pop_or_union(&mut self, p: &mut Parser, t: TyRef) -> Step {
        if self.allow_union && p.eat_punct(Tok::Pipe) {
            self.stage = TyStage::Union { elems: vec![t] };
            return Step::Push(Frame::Type(TypeFrame::new(p)));
        }
        Step::Pop(Done::Ty(t))
    }

    /// a union member completed: continue on `|`, else build the node
    fn union_absorb(&mut self, p: &mut Parser, t: TyRef) -> Step {
        let elems = match &mut self.stage {
            TyStage::Union { elems } => elems,
            _ => unreachable!("union absorb at the wrong stage"),
        };
        elems.push(t);
        if p.eat_punct(Tok::Pipe) {
            return Step::Push(Frame::Type(TypeFrame::new(p)));
        }
        let elems = std::mem::take(elems);
        let node = TyUnionNode {
            span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
            elems,
        }
        .allocate(&mut p.ast);
        Step::Pop(Done::Ty(node))
    }

    fn genargs_top(&mut self, p: &mut Parser) -> Step {
        if p.eat_punct(Tok::Gt) {
            return self.genargs_done(p);
        }
        Step::Push(Frame::Type(TypeFrame::new(p)))
    }

    fn genargs_done(&mut self, p: &mut Parser) -> Step {
        let (segs, seg_name, args) = match &mut self.stage {
            TyStage::GenArgs {
                segs,
                seg_name,
                args,
            } => (std::mem::take(segs), *seg_name, std::mem::take(args)),
            _ => unreachable!(),
        };
        self.stage = TyStage::Path { segs };
        if let TyStage::Path { segs, .. } = &mut self.stage {
            segs.push(PathSeg {
                name: crate::Name {
                    ident: seg_name.id,
                    span: seg_name.span,
                },
                generics: args,
            });
        }
        self.path_resume(p)
    }

    fn fnparams_top(&mut self, p: &mut Parser) -> Step {
        if p.eat_punct(Tok::RParen) {
            return self.step_fn_ret(p);
        }
        Step::Push(Frame::Type(TypeFrame::new(p)))
    }

    /// tuple type element list — at least one element; `()` is the
    /// ordinary "expected a type name" error (the empty type is `nil`)
    fn tuple_top(&mut self, p: &mut Parser) -> Step {
        Step::Push(Frame::Type(TypeFrame::new(p)))
    }

    fn nil_ty(&mut self, p: &mut Parser) -> TyRef {
        let nil = sym::NIL;
        // SYNTHESIZED — no nil token exists (the empty value is spelled
        // `nil`, the omitted fn ret is implicit); the seg's recorded
        // span degenerates to the node's own extent
        let span = Span::new(self.lo.lo, p.prev_end.max(self.lo.lo));
        TyPathNode {
            span,
            segs: vec![PathSeg {
                name: crate::Name { ident: nil, span },
                generics: Vec::new(),
            }],
        }
        .allocate(&mut p.ast)
    }

    /// the parameter list closed (or failed): optional `->` then the
    /// return type — an omitted return is `nil`
    fn step_fn_ret(&mut self, p: &mut Parser) -> Step {
        let params = match &mut self.stage {
            TyStage::FnParams { params } => std::mem::take(params),
            _ => unreachable!(),
        };
        if !p.eat_punct(Tok::Arrow) {
            let ret = self.nil_ty(p);
            self.stage = TyStage::Init;
            let t = TyFnNode {
                span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                params,
                ret,
            }
            .allocate(&mut p.ast);
            return self.pop_or_union(p, t);
        }
        self.stage = TyStage::FnRet { params };
        Step::Push(Frame::Type(TypeFrame::new(p)))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
            // the `typeof` operand's expression landed: the node IS the
            // type (the operand rode a UnaryOnly expr frame)
            Done::Expr(e) => match &mut self.stage {
                TyStage::TypeofExpr { lo } => {
                    let lo = *lo;
                    let node = TyTypeofNode {
                        span: Span::new(lo.lo, p.prev_end.max(lo.lo)),
                        expr: e,
                    }
                    .allocate(&mut p.ast);
                    self.pop_or_union(p, node)
                }
                _ => unreachable!("type frame received an expr outside the typeof operand"),
            },
            Done::Ty(t) => match &mut self.stage {
                TyStage::Union { .. } => self.union_absorb(p, t),
                TyStage::Opt => {
                    let node = TyOptNode {
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                        inner: t,
                    }
                    .allocate(&mut p.ast);
                    self.pop_or_union(p, node)
                }
                TyStage::Bracket => {
                    p.expect(Tok::RBracket);
                    let node = TyArrayNode {
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                        elem: t,
                    }
                    .allocate(&mut p.ast);
                    self.pop_or_union(p, node)
                }
                TyStage::Tuple { elems } => {
                    elems.push(t);
                    if p.eat_punct(Tok::Comma) {
                        return self.tuple_top(p);
                    }
                    p.expect(Tok::RParen);
                    let elems = std::mem::take(elems);
                    if elems.len() == 1 {
                        // `(T)` is a grouping — the type itself
                        let t = elems.into_iter().next().unwrap();
                        return self.pop_or_union(p, t);
                    }
                    let node = TyTupleNode {
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                        elems,
                    }
                    .allocate(&mut p.ast);
                    self.pop_or_union(p, node)
                }
                TyStage::FnParams { params } => {
                    params.push(t);
                    if p.eat_punct(Tok::Comma) {
                        self.fnparams_top(p)
                    } else {
                        p.expect(Tok::RParen);
                        self.step_fn_ret(p)
                    }
                }
                TyStage::FnRet { params } => {
                    let params = std::mem::take(params);
                    let node = TyFnNode {
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                        params,
                        ret: t,
                    }
                    .allocate(&mut p.ast);
                    self.pop_or_union(p, node)
                }
                TyStage::GenArgs { args, .. } => {
                    args.push(t);
                    if p.eat_punct(Tok::Comma) {
                        self.genargs_top(p)
                    } else {
                        p.expect_gt();
                        self.genargs_done(p)
                    }
                }
                _ => unreachable!("type frame received a type at the wrong stage"),
            },
            Done::Failed => match self.stage {
                // v1: a failed parameter type breaks to the arrow
                TyStage::FnParams { .. } => self.step_fn_ret(p),
                // a `typeof` operand that failed mid-parse: the child
                // frame already diagnosed — the failure propagates
                TyStage::TypeofExpr { .. } => Step::Pop(Done::Failed),
                _ => Step::Pop(Done::Failed),
            },
            _ => unreachable!("type frame receives types"),
        }
    }
}

impl Parser<'_> {
    /// §4.2 scan 1: `(` … `)` then `=>` (a `-> Type` may sit between).
    /// Read-only; never mutates parser state.
    pub(crate) fn scan_is_lambda(&self) -> bool {
        let mut i = self.pos + 1;
        let mut depth = 1i32;
        while i < self.toks.len() {
            match &self.toks[i].tok {
                Tok::LParen | Tok::LBracket => depth += 1,
                Tok::RParen | Tok::RBracket => {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                Tok::Eof => return false,
                _ => {}
            }
            i += 1;
        }
        if i >= self.toks.len() {
            return false;
        }
        // skip `-> Type` — scan until `=>` at angle/paren depth 0
        if matches!(self.toks[i].tok, Tok::FatArrow) {
            return true;
        }
        if !matches!(self.toks[i].tok, Tok::Arrow) {
            return false;
        }
        let mut j = i + 1;
        let mut angle = 0i32;
        let mut paren = 0i32;
        while j < self.toks.len() {
            match &self.toks[j].tok {
                Tok::FatArrow if angle == 0 && paren == 0 => return true,
                Tok::Lt | Tok::Shl => angle += 1,
                Tok::Gt => angle -= 1,
                Tok::Shr => angle -= 2,
                Tok::LParen => paren += 1,
                Tok::RParen => paren -= 1,
                Tok::Semi | Tok::Eof | Tok::RBrace if angle <= 0 && paren <= 0 => return false,
                _ => {}
            }
            j += 1;
        }
        false
    }

    /// §4.2 scan 2: from a `<` (at `self.pos`), is this a generic-argument
    /// list? Commits iff angle depth returns to 0 and the next token
    /// continues a generic use.
    pub(crate) fn scan_is_generic_args(&self) -> bool {
        let mut depth = 1i32; // the `<` at self.pos
        let mut i = self.pos + 1;
        while i < self.toks.len() {
            match &self.toks[i].tok {
                Tok::Lt => depth += 1,
                Tok::Shl => depth += 2,
                Tok::Gt => depth -= 1,
                Tok::Shr => depth -= 2,
                Tok::LBracket => depth += 1,
                Tok::RBracket => {
                    depth -= 1;
                    if depth <= 0 {
                        return false;
                    }
                }
                Tok::LParen => depth += 1,
                Tok::RParen => {
                    depth -= 1;
                    if depth <= 0 {
                        return false;
                    }
                }
                Tok::Semi | Tok::Eof | Tok::RBrace => return false,
                _ => {}
            }
            i += 1;
            if depth == 0 {
                return matches!(
                    self.toks.get(i).map(|t| &t.tok),
                    Some(Tok::LParen) | Some(Tok::Colon2) | Some(Tok::LBrace)
                );
            }
            if depth < 0 {
                return false;
            }
        }
        false
    }
}
