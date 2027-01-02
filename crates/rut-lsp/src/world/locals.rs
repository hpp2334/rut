//! The per-file locals record — [`Locals`], the consumer-side home of
//! the binding pass: every fn-local binding as one [`Binding`] row,
//! built ONCE per file version beside the decl map (the ownership law:
//! a derived pass belongs to the consumer that asks — the tree carries
//! no locals, no cell behind it). One walk over every body and
//! initializer (fn/method bodies, module consts, struct-field
//! initializers, lambdas anywhere):
//!
//! ```text
//! { name, decl_ident_span, scope_span, kind, is_const, ty_span, init }
//! ```
//!
//! TREE+TEXT FACTS ONLY: scopes come from block/loop NODE spans, the
//! declaring idents from the nodes' recorded `name_span`s (the
//! destructured let carries its per-member spans), and `ty_span` is the
//! WRITTEN annotation. Inference is NOT this pass — an un-annotated
//! binding's type consults the resolver (`init` rides along for it);
//! the rows carry declared annotations only. Resolution is the
//! shadow-correct rule ([`Locals::resolve`]): the LATEST declaration
//! at-or-before the cursor among bindings whose scope still contains
//! it.
//!
//! One display corner keeps a token read (through the document's
//! `tokens_in` window): a document that ends inside an incomplete
//! statement leaves its enclosing block unclosed, and the cursor typing
//! at the source end sits ON the block span's hi — which the exclusive
//! containment drops. Such a scope extends one past the source end. A
//! kept `let x = <EOF>` rung records a zero-width scope (the span is
//! its own declaring ident's end) — carried as the parse produced it.

use rut_ast::lexer::span::Span;
use rut_ast::lexer::token::Tok;
use rut_ast::{
    expr_children, BlockNode, ElseBranch, ExprRef, FieldRef, FnNode, Handle, IdentId, ItemRef,
    LetStmtNode, MethodRef, Name, ParamRef, StmtRef, TyRef, TyTupleNode,
};

use crate::doc::Document;

/// the binding's kind — the hover's descriptor line and the
/// completion/inlay lanes' sort
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BindKind {
    Let,
    Param,
    /// `for (let v of xs)` / `for (let i = 0; ..)` loop variables
    IterVar,
}

impl BindKind {
    /// the hover's descriptor line
    pub fn label(self) -> &'static str {
        match self {
            BindKind::Let => "let binding",
            BindKind::Param => "parameter",
            BindKind::IterVar => "loop variable",
        }
    }
}

/// one local binding — the row the pass records
#[derive(Debug, Clone)]
pub(crate) struct Binding {
    /// the declaring name — the id compares, the span (`name.span`) is
    /// the declaring identifier token (the definition target)
    pub name: Name,
    /// where the binding is visible: from the declaring ident to the
    /// end of its introducing block (fn/lambda body, loop, the whole
    /// loop statement for a for-c counter)
    pub scope_span: Span,
    pub kind: BindKind,
    /// the head spelled `const` — the shallow-const law's flag
    pub is_const: bool,
    /// the WRITTEN annotation's own span — `None` when the binding
    /// carries none. Text is the document's `text` join; inference for
    /// the un-annotated rows is the resolver's lane (`init`).
    pub ty_span: Option<Span>,
    /// the initializer expression — the resolver's inference handle
    /// (`None` for params)
    pub init: Option<ExprRef>,
    /// the row's index within a destructured let (`let (a, b) = ..` —
    /// the positional key the resolver splits the init's tuple by: a
    /// literal's element exprs, else the init's inferred tuple type)
    pub destructure_index: Option<usize>,
}

/// one file's fn-local bindings, in declaration order — the per-file
/// record [`crate::world::File`] stores beside its decl map, rebuilt
/// when the file's document is.
pub(crate) struct Locals {
    rows: Vec<Binding>,
}

impl Locals {
    /// the one construction: the walk over the document's tree (pure
    /// tree+text facts — scopes from node spans, annotations from
    /// written spans, names from recorded name spans).
    pub(crate) fn over(doc: &Document) -> Locals {
        let ast = doc.ast();
        let mut cx = Cx {
            doc,
            ast,
            out: Vec::new(),
        };
        for item in ast.root().items(ast) {
            match item {
                ItemRef::Fn(h) => {
                    let d: &FnNode = h.get(ast);
                    // a bodiless signature (the `;` rows / the crossing
                    // rows) binds nothing — no body, no scope
                    if let Some(b) = d.body {
                        let scope = cx.scope_of(b.span(ast));
                        cx.push_params(&d.params, scope);
                        cx.walk_block(b);
                    }
                }
                ItemRef::ModuleConst(h) => cx.walk_expr(h.get(ast).init),
                ItemRef::Struct(h) => {
                    let d = h.get(ast);
                    for f in &d.fields {
                        let FieldRef::Field(fh) = f else {
                            continue; // the recovery slot carries no initializer
                        };
                        if let Some(init) = fh.get(ast).init {
                            cx.walk_expr(init);
                        }
                    }
                    cx.walk_methods(&d.methods);
                }
                ItemRef::Interface(h) => cx.walk_methods(&h.get(ast).methods),
                _ => {}
            }
        }
        Locals { rows: cx.out }
    }

    /// the shadow-correct, scope-exit-correct resolve: the LATEST
    /// declaring ident at-or-before `pos` among bindings whose scope
    /// contains `pos`
    pub(crate) fn resolve(&self, pos: u32, name: IdentId) -> Option<&Binding> {
        self.rows
            .iter()
            .filter(|b| {
                b.name.ident == name && b.name.span.lo <= pos && contains(b.scope_span, pos)
            })
            .max_by_key(|b| b.name.span.lo)
    }

    /// the rows, in declaration order
    pub(crate) fn rows(&self) -> &[Binding] {
        &self.rows
    }
}

/// half-open span containment — the scopes' containment test
fn contains(sp: Span, pos: u32) -> bool {
    sp.lo <= pos && pos < sp.hi
}

struct Cx<'a> {
    doc: &'a Document,
    ast: &'a rut_ast::Ast,
    out: Vec<Binding>,
}

impl Cx<'_> {
    #[allow(clippy::too_many_arguments)] // a binding row IS this many fields
    fn push(
        &mut self,
        name: Name,
        scope: Span,
        kind: BindKind,
        is_const: bool,
        ty_span: Option<Span>,
        init: Option<ExprRef>,
        destructure_index: Option<usize>,
    ) {
        self.out.push(Binding {
            name,
            scope_span: scope,
            kind,
            is_const,
            ty_span,
            init,
            destructure_index,
        });
    }

    /// the visibility span for a binding introduced in `span`'s region —
    /// the span's own hi, EXCEPT when the document ends inside the
    /// region (the source-end hole, see the module docs): such a scope
    /// extends one past the source end, so the EOF position stays
    /// inside; a block that closed keeps its exact span — nothing leaks
    /// past a real `}`.
    fn scope_of(&self, span: Span) -> Span {
        let src_end = self.doc.src().len() as u32;
        let hi = if span.hi >= src_end && self.open_brace_at_end(span) {
            src_end + 1
        } else {
            span.hi
        };
        Span::new(span.lo, hi)
    }

    /// whether `span` ends unclosed: the depth over the tokens inside
    /// the span never returns to zero after the first opener. (The
    /// document's own token window — comments never lex, strings and
    /// f-strings ride as single tokens so their braces stay out, and a
    /// closed block's own `}` IS inside the span.)
    fn open_brace_at_end(&self, span: Span) -> bool {
        let mut depth = 0i32;
        for t in self
            .doc
            .tokens_in(span)
            .iter()
            .filter(|t| t.span.lo >= span.lo && t.span.hi <= span.hi)
        {
            match t.tok {
                Tok::LBrace => depth += 1,
                Tok::RBrace => {
                    depth -= 1;
                    if depth <= 0 {
                        return false; // the block's own closer — closed
                    }
                }
                _ => {}
            }
        }
        depth > 0
    }

    /// params of a fn/method/lambda — visible from the parameter's own
    /// declaring ident through the whole body
    fn push_params(&mut self, params: &[ParamRef], scope: Span) {
        let ast = self.doc.ast();
        for p in params {
            let ParamRef::Param(h) = p else {
                continue; // `self` — a keyword, never a binding
            };
            let d = h.get(ast);
            let ty_span = d.ty.map(|t| t.span(ast));
            let param_scope = Span::new(d.name.span.lo, scope.hi);
            self.push(
                d.name,
                param_scope,
                BindKind::Param,
                false,
                ty_span,
                None,
                None,
            );
        }
    }

    fn walk_methods(&mut self, methods: &[MethodRef]) {
        let ast = self.doc.ast();
        for m in methods {
            let MethodRef::Method(h) = m else {
                continue;
            };
            let d = h.get(ast);
            if let Some(body) = d.body {
                let scope = self.scope_of(body.span(ast));
                self.push_params(&d.params, scope);
                self.walk_block(body);
            }
        }
    }

    fn walk_block(&mut self, block: Handle<BlockNode>) {
        let ast = self.doc.ast();
        let span = self.scope_of(block.span(ast));
        for s in block.get(ast).stmts.iter().copied() {
            self.walk_stmt(s, span);
        }
        // the block's tail value is in the same scope
        if let Some(t) = block.get(ast).tail {
            self.walk_expr(t);
        }
    }

    fn walk_stmt(&mut self, s: StmtRef, block: Span) {
        let ast = self.doc.ast();
        match s {
            StmtRef::Let(h) => self.walk_let(h, block),
            StmtRef::ForOf(h) => {
                let d = h.get(ast);
                let body_span = self.scope_of(d.body.span(ast));
                let names: &[Name] = match &d.destructure {
                    Some(ns) => ns,
                    None => std::slice::from_ref(&d.var),
                };
                for (i, decl) in names.iter().enumerate() {
                    self.push(
                        *decl,
                        Span::new(decl.span.lo, body_span.hi),
                        BindKind::IterVar,
                        d.is_const,
                        None,
                        Some(d.iter),
                        d.destructure.as_ref().map(|_| i),
                    );
                }
                self.walk_expr(d.iter);
                self.walk_block(d.body);
            }
            StmtRef::ForC(h) => {
                let d = h.get(ast);
                // the counter is visible through cond + update too —
                // the scope is the whole loop statement (extended
                // through an end-of-buffer truncation, `scope_of`),
                // starting after its initializer so the RHS finds the
                // outer name
                let scope = self.scope_of(d.span);
                let init_hi = d.init.span(ast).hi;
                self.push(
                    d.var,
                    Span::new(init_hi, scope.hi),
                    BindKind::IterVar,
                    false,
                    None,
                    Some(d.init),
                    None,
                );
                self.walk_expr(d.init);
                self.walk_expr(d.cond);
                self.walk_expr(d.update);
                self.walk_block(d.body);
            }
            StmtRef::If(h) => {
                let d = h.get(ast);
                self.walk_expr(d.cond);
                self.walk_block(d.then);
                match d.els {
                    Some(ElseBranch::If(ih)) => self.walk_stmt(StmtRef::If(ih), block),
                    Some(ElseBranch::Block(b)) => self.walk_block(b),
                    None => {}
                }
            }
            StmtRef::While(h) => {
                let d = h.get(ast);
                self.walk_expr(d.cond);
                self.walk_block(d.body);
            }
            StmtRef::When(h) => {
                let d = h.get(ast);
                self.walk_expr(d.scrut);
                for a in &d.arms {
                    self.walk_expr(a.get(ast).body);
                }
            }
            StmtRef::Return(h) => {
                if let Some(v) = h.get(ast).value {
                    self.walk_expr(v);
                }
            }
            StmtRef::Expr(e) => self.walk_expr(e),
            StmtRef::Break(_) | StmtRef::Continue(_) | StmtRef::Error(_) => {}
        }
    }

    fn walk_let(&mut self, h: Handle<LetStmtNode>, block: Span) {
        let ast = self.doc.ast();
        let d = h.get(ast);
        let n_names = d.destructure.as_ref().map(|ns| ns.len()).unwrap_or(1);
        // per-binding annotation SPAN: a tuple type destructures
        // positionally; a single name takes the annotation whole
        let anns: Vec<Option<Span>> = match (&d.destructure, d.ty) {
            (Some(_), Some(TyRef::Tuple(th))) => {
                let tup: &TyTupleNode = th.get(ast);
                (0..n_names)
                    .map(|i| tup.elems.get(i).map(|&e| e.span(ast)))
                    .collect()
            }
            (_, Some(t)) => vec![Some(t.span(ast)); n_names],
            _ => vec![None; n_names],
        };
        let names: &[Name] = match &d.destructure {
            Some(ns) => ns,
            None => &[d.name],
        };
        // a let is visible after its initializer — the RHS at `init`
        // never resolves to the binding it is defining
        let init_hi = d.init.span(ast).hi;
        for (i, decl) in names.iter().enumerate() {
            self.push(
                *decl,
                Span::new(init_hi, block.hi),
                BindKind::Let,
                d.is_const,
                anns.get(i).copied().flatten(),
                Some(d.init),
                d.destructure.as_ref().map(|_| i),
            );
        }
        self.walk_expr(d.init); // lambdas in the initializer
    }

    fn walk_expr(&mut self, e: ExprRef) {
        let ast = self.ast;
        match e {
            ExprRef::Block(bh) => self.walk_block(bh),
            ExprRef::Lambda(h) => {
                let d = h.get(ast);
                let span = self.scope_of(d.body.span(ast));
                self.push_params(&d.params, span);
                self.walk_expr(d.body);
            }
            _ => {
                expr_children(ast, e, &mut |c| self.walk_expr(c));
            }
        }
    }
}
