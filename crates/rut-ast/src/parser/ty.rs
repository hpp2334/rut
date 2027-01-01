//! Types: paths, generics, tuples, fn types, nullable, arrays, and
//! union bounds. Type position takes `<...>` directly — no scan.

use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::{
    PathSeg, TyArrayNode, TyFnNode, TyOptNode, TyPathNode, TyRef, TyTupleNode, TyUnionNode,
};

use crate::parser::frame::{Depth, Done, Frame, Step};
use crate::parser::{Name, Parser};

pub(crate) struct TypeFrame {
    /// the type node's own span start (the current token when the frame
    /// is entered — the inner type for a consumed prefix opener)
    lo: Span,
    /// the opener span for the one depth diagnostic (a consumed `?`/
    /// `[`/`(`/`<` when the caller built this frame after the opener)
    opener: Span,
    /// the `<` opener of the current generic-argument list
    generic_open: Span,
    /// A completed type continues on `|` as a union bound —
    /// only where unions are legal (the alias target and `requires`
    /// bounds); elsewhere `|` stays the binary operator
    allow_union: bool,
    stage: TyStage,
    /// the deepest child type / generic argument depth seen while
    /// building this type node
    children: Depth,
    /// the current path carried at least one `<..>` generic argument
    has_generics: bool,
}

enum TyStage {
    Init,
    /// `?T` — the nullable
    Opt,
    /// `[T]` — the array type
    Bracket,
    /// `(A, B)` / `(T)` — tuple, grouping
    Tuple {
        open: Span,
        elems: Vec<TyRef>,
    },
    /// `fn(...)`: collecting parameter types
    FnParams {
        open: Span,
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
}

impl TypeFrame {
    pub(crate) fn new(p: &Parser) -> Self {
        Self::at(p, p.span())
    }

    /// A type frame built after its caller consumed the opener (`?`,
    /// `[`, `(`, `<`): the opener span anchors the depth diagnostic; the
    /// node's own span still starts at the current inner token.
    pub(crate) fn at(p: &Parser, opener: Span) -> Self {
        TypeFrame {
            lo: p.span(),
            opener,
            generic_open: opener,
            allow_union: false,
            stage: TyStage::Init,
            children: Depth::ZERO,
            has_generics: false,
        }
    }

    /// A position where a union is legal: the alias target
    /// (`type U = A | B;`) and a `requires` bound (`T requires A | B`).
    pub(crate) fn new_bound(p: &Parser) -> Self {
        let mut f = Self::at(p, p.span());
        f.allow_union = true;
        f
    }

    pub(crate) fn opener(&self) -> Span {
        self.opener
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        match self.stage {
            TyStage::Init => {
                // `?T` — the nullable type: prefix, binds tightest
                if matches!(p.tok(), Tok::Question) {
                    let q = p.bump();
                    self.stage = TyStage::Opt;
                    return Step::Push(Frame::Type(TypeFrame::at(p, q)));
                }
                // `[T]` — the array type
                if matches!(p.tok(), Tok::LBracket) {
                    let lb = p.bump();
                    self.stage = TyStage::Bracket;
                    return Step::Push(Frame::Type(TypeFrame::at(p, lb)));
                }
                // tuple type `(A, B)` / grouping `(T)`
                if matches!(p.tok(), Tok::LParen) {
                    let lp = p.bump();
                    self.stage = TyStage::Tuple {
                        open: lp,
                        elems: Vec::new(),
                    };
                    return self.tuple_top(p, lp);
                }
                // function type: `function(Store, P) -> R`
                if p.at_kw("function") && matches!(p.peek(1).tok, Tok::LParen) {
                    p.bump();
                    let lp = p.expect(Tok::LParen).unwrap_or(self.lo);
                    self.stage = TyStage::FnParams {
                        open: lp,
                        params: Vec::new(),
                    };
                    return self.fnparams_top(p, lp);
                }
                // `__builtin_typeof` in type position — the misplacement
                // the vocabulary law diagnoses (it is a value spelling)
                if p.at_kw("__builtin_typeof") {
                    let lo = p.span();
                    p.err(lo, "`__builtin_typeof` is a value, not a type");
                    p.bump();
                    return Step::Pop(Done::Failed);
                }
                // `nil` — the empty type's keyword spelling. It is a
                // reserved word (never a name), so the type grammar
                // owns it here instead of reading it as a path head.
                if p.at_kw("nil") {
                    let sp = p.span();
                    p.bump();
                    let t = TyPathNode {
                        span: sp,
                        segs: vec![PathSeg {
                            name: Name {
                                ident: p.names.intern("nil"),
                                span: sp,
                            },
                            generics: Vec::new(),
                        }],
                    }
                    .allocate(&mut p.ast);
                    return self.pop_or_union(p, t, Depth::ZERO);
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
            let name = if p.at_kw("Self") {
                // `Self` is a non-name outside its type positions: a
                // single-segment spelling is the tree's own kind
                // (`Self::A` / `Self<T>` stay ordinary paths).
                let sp = p.span();
                let single = matches!(&self.stage, TyStage::Path { segs } if segs.is_empty());
                p.bump();
                if single && !matches!(p.tok(), Tok::Colon2 | Tok::Lt) {
                    let t = crate::SelfTyNode {
                        span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                    }
                    .allocate(&mut p.ast);
                    return self.pop_or_union(p, t, Depth::ZERO);
                }
                Name {
                    ident: p.names.intern("Self"),
                    span: sp,
                }
            } else {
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
                    let depth = if self.has_generics {
                        Depth::wrap(self.children, self.generic_open)
                    } else {
                        Depth::ZERO
                    };
                    return self.pop_or_union(p, t, depth);
                };
                name
            };
            if matches!(p.tok(), Tok::Lt) {
                // type position: `<` is always generic args
                let lt = p.bump();
                self.generic_open = lt;
                let segs = match &mut self.stage {
                    TyStage::Path { segs } => std::mem::take(segs),
                    _ => unreachable!(),
                };
                self.stage = TyStage::GenArgs {
                    segs,
                    seg_name: name,
                    args: Vec::new(),
                };
                return self.genargs_top(p, lt);
            }
            if let TyStage::Path { segs, .. } = &mut self.stage {
                segs.push(PathSeg {
                    name,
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
        let depth = if self.has_generics {
            Depth::wrap(self.children, self.generic_open)
        } else {
            Depth::ZERO
        };
        self.pop_or_union(p, t, depth)
    }

    /// A completed type either pops — or a `|` follows and it continues
    /// as a union bound.
    fn pop_or_union(&mut self, p: &mut Parser, t: TyRef, depth: Depth) -> Step {
        if self.allow_union && matches!(p.tok(), Tok::Pipe) {
            let op = p.bump();
            self.children = depth;
            self.stage = TyStage::Union { elems: vec![t] };
            return Step::Push(Frame::Type(TypeFrame::at(p, op)));
        }
        p.child_depth = depth;
        Step::Pop(Done::Ty(t))
    }

    /// a union member completed: continue on `|`, else build the node
    fn union_absorb(&mut self, p: &mut Parser, t: TyRef, child_depth: Depth) -> Step {
        self.children = self.children.max(child_depth);
        let elems = match &mut self.stage {
            TyStage::Union { elems } => elems,
            _ => unreachable!("union absorb at the wrong stage"),
        };
        elems.push(t);
        if matches!(p.tok(), Tok::Pipe) {
            let op = p.bump();
            return Step::Push(Frame::Type(TypeFrame::at(p, op)));
        }
        let elems = std::mem::take(elems);
        let node = TyUnionNode {
            span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
            elems,
        }
        .allocate(&mut p.ast);
        let depth = Depth::wrap(self.children, self.lo);
        self.pop_or_union(p, node, depth)
    }

    fn genargs_top(&mut self, p: &mut Parser, opener: Span) -> Step {
        if p.eat_punct(Tok::Gt) {
            return self.genargs_done(p);
        }
        Step::Push(Frame::Type(TypeFrame::at(p, opener)))
    }

    fn genargs_done(&mut self, p: &mut Parser) -> Step {
        self.has_generics = true;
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
                name: seg_name,
                generics: args,
            });
        }
        self.path_resume(p)
    }

    fn fnparams_top(&mut self, p: &mut Parser, opener: Span) -> Step {
        if p.eat_punct(Tok::RParen) {
            return self.step_fn_ret(p);
        }
        Step::Push(Frame::Type(TypeFrame::at(p, opener)))
    }

    /// tuple type element list — at least one element; `()` is the
    /// ordinary "expected a type name" error (the empty type is `nil`)
    fn tuple_top(&mut self, p: &mut Parser, opener: Span) -> Step {
        Step::Push(Frame::Type(TypeFrame::at(p, opener)))
    }

    /// the parameter list closed (or failed): optional `->` then the
    /// return type — an omitted return is STRUCTURE (`ret: None`; the
    /// implicit nil is not a name, and no synthesized path is minted)
    fn step_fn_ret(&mut self, p: &mut Parser) -> Step {
        let params = match &mut self.stage {
            TyStage::FnParams { params, .. } => std::mem::take(params),
            _ => unreachable!(),
        };
        if !matches!(p.tok(), Tok::Arrow) {
            self.stage = TyStage::Init;
            let t = TyFnNode {
                span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                params,
                ret: None,
            }
            .allocate(&mut p.ast);
            let depth = Depth::wrap(self.children, self.lo);
            return self.pop_or_union(p, t, depth);
        }
        let arrow = p.bump();
        self.stage = TyStage::FnRet { params };
        Step::Push(Frame::Type(TypeFrame::at(p, arrow)))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
            Done::Ty(t) => {
                let cd = p.child_depth;
                match &mut self.stage {
                    TyStage::Union { .. } => self.union_absorb(p, t, cd),
                    TyStage::Opt => {
                        let node = TyOptNode {
                            span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                            inner: t,
                        }
                        .allocate(&mut p.ast);
                        let depth = Depth::wrap(cd, self.lo);
                        self.pop_or_union(p, node, depth)
                    }
                    TyStage::Bracket => {
                        p.expect(Tok::RBracket);
                        let node = TyArrayNode {
                            span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                            elem: t,
                        }
                        .allocate(&mut p.ast);
                        let depth = Depth::wrap(cd, self.lo);
                        self.pop_or_union(p, node, depth)
                    }
                    TyStage::Tuple { open, elems } => {
                        let open = *open;
                        self.children = self.children.max(cd);
                        elems.push(t);
                        if p.eat_punct(Tok::Comma) {
                            return self.tuple_top(p, open);
                        }
                        p.expect(Tok::RParen);
                        let elems = std::mem::take(elems);
                        if elems.len() == 1 {
                            // `(T)` is a grouping — the type itself
                            let t = elems.into_iter().next().unwrap();
                            return self.pop_or_union(p, t, self.children);
                        }
                        let node = TyTupleNode {
                            span: Span::new(self.lo.lo, p.prev_end.max(self.lo.lo)),
                            elems,
                        }
                        .allocate(&mut p.ast);
                        let depth = Depth::wrap(self.children, self.lo);
                        self.pop_or_union(p, node, depth)
                    }
                    TyStage::FnParams { open, params } => {
                        let open = *open;
                        self.children = self.children.max(cd);
                        params.push(t);
                        if p.eat_punct(Tok::Comma) {
                            self.fnparams_top(p, open)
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
                            ret: Some(t),
                        }
                        .allocate(&mut p.ast);
                        let depth = Depth::wrap(self.children.max(cd), self.lo);
                        self.pop_or_union(p, node, depth)
                    }
                    TyStage::GenArgs { args, .. } => {
                        self.children = self.children.max(cd);
                        args.push(t);
                        if p.eat_punct(Tok::Comma) {
                            let open = self.generic_open;
                            self.genargs_top(p, open)
                        } else {
                            p.expect_gt();
                            self.genargs_done(p)
                        }
                    }
                    _ => unreachable!("type frame received a type at the wrong stage"),
                }
            }
            Done::Fenced(f) => {
                p.child_depth = Depth::poison(p.span());
                self.absorb(p, Done::Ty(TyRef::Error(f.error)))
            }
            Done::Failed => {
                p.child_depth = Depth::ZERO;
                match self.stage {
                    // v1: a failed parameter type breaks to the arrow
                    TyStage::FnParams { .. } => self.step_fn_ret(p),
                    _ => Step::Pop(Done::Failed),
                }
            }
            _ => unreachable!("type frame receives types"),
        }
    }
}

/// The AST depth of a concrete type node (leaf paths 0, every `?`,
/// `[T]`, tuple, fn, union, or generic-argument wrapper +1), with the
/// crossing opener/operator of the deepest node. Used by lambda frames
/// that consume a type child after the TypeFrame popped.
pub(crate) fn ty_ref_depth(ast: &crate::Ast, ty: TyRef) -> Depth {
    match ty {
        TyRef::Self_(_) | TyRef::Error(_) => Depth::ZERO,
        TyRef::Path(h) => {
            let n = h.get(ast);
            let mut max = Depth::ZERO;
            let mut any = false;
            for seg in &n.segs {
                for g in &seg.generics {
                    any = true;
                    max = max.max(ty_ref_depth(ast, *g));
                }
            }
            if any {
                Depth::wrap(max, n.span)
            } else {
                Depth::ZERO
            }
        }
        TyRef::Opt(h) => {
            let n = h.get(ast);
            Depth::wrap(ty_ref_depth(ast, n.inner), n.span)
        }
        TyRef::Array(h) => {
            let n = h.get(ast);
            Depth::wrap(ty_ref_depth(ast, n.elem), n.span)
        }
        TyRef::Tuple(h) => {
            let n = h.get(ast);
            let max = n
                .elems
                .iter()
                .fold(Depth::ZERO, |m, t| m.max(ty_ref_depth(ast, *t)));
            Depth::wrap(max, n.span)
        }
        TyRef::Union(h) => {
            let n = h.get(ast);
            let max = n
                .elems
                .iter()
                .fold(Depth::ZERO, |m, t| m.max(ty_ref_depth(ast, *t)));
            Depth::wrap(max, n.span)
        }
        TyRef::Fn(h) => {
            let n = h.get(ast);
            let mut max = n
                .params
                .iter()
                .fold(Depth::ZERO, |m, t| m.max(ty_ref_depth(ast, *t)));
            if let Some(r) = n.ret {
                max = max.max(ty_ref_depth(ast, r));
            }
            Depth::wrap(max, n.span)
        }
    }
}
