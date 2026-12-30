//! Inlay hints — the inference display, inline (the lsp-features survey
//! §4.3). A DOCUMENT PASS, not a position query: one walk over the
//! document's lets and calls produces every hint; the viewport filter
//! at the ABI edge is presentation. The client renders; the server
//! supplies position + label + the colon. Two kinds:
//!
//! * **TYPE** (`InlayHintKind::TYPE`) — the bindings pass's
//!   unannotated rows (`LetStmtNode { ty: None }` — a normal absent
//!   slot, the trigger) and loop variables, plus the module consts whose
//!   annotation is absent: the resolver's declared-or-inferred type
//!   rendered at the binding's end (`let c⌊: Circle⌋ =
//!   Circle::new(..)`). An explicit annotation is never restated.
//! * **PARAMETER** (`InlayHintKind::PARAMETER`) — the callee's
//!   parameter names before the args at call sites, only on the
//!   exact-arity match (mismatch → no hints, never wrong hints). The
//!   callee resolves through the resolver family's doors —
//!   `expr_ty` (literals → primitives, paths → the bindings
//!   read internally and module consts, calls → the callee's written
//!   ret, member chains → the member lanes) for receivers and
//!   `member_callee` for the method rule — a member declared in the
//!   type's own body answers with ITS param names, final over the
//!   member sweep (never a same-named method's names).
//!
//! The consistency law: a type hint's text is the SAME string hover
//! shows for the binding — one source (the declared annotation's span
//! join, else the resolver's answer), literal defaults included — and
//! the tooltip IS the binding's hover markdown. Divergence would be a
//! bug. Inlay text is the sanctioned source-less rendering (inferred);
//! tooltips render the written decl verbatim via the views.
//!
//! The LIFECYCLE: [`compute`] runs the whole-document pass once per
//! document version — the SESSION caches the rows beside the version
//! (the shell's old per-version lazy view, lifted out so this layer
//! no longer hangs off the doc artifact); [`inlay_hints`] filters the
//! rows to the asked range (presentation) and renders them.

use ls_types::{
    InlayHint, InlayHintKind, InlayHintLabel, InlayHintTooltip, MarkupContent, MarkupKind, Position,
};

use rut_ast::lexer::MAX_DEPTH;
use rut_ast::{ElseBranch, ExprRef, ItemRef, StmtRef};

use crate::resolve::ty_infer::QualHit;
use crate::world::{FileId, World};

/// one hint before position/label conversion — byte-based so the range
/// filter runs in the spans' currency. The PER-VERSION cached row: the
/// session holds `Arc<[InlayRow]>` beside the document version that
/// produced it.
pub(crate) struct InlayRow {
    pub byte: u32,
    pub label: String,
    pub kind: InlayHintKind,
    pub tooltip: Option<String>,
}

/// `textDocument/inlayHint` for `[lo, hi]` (byte offsets into the
/// normalized source — the full document when the face passes 0..len).
/// THE PASS rides the session's per-version cache ([`compute`] at the
/// caller's hand when the version moved); the range filter over the
/// rows is presentation. Sorted by position.
pub fn inlay_hints(w: &World, file: FileId, lo: u32, hi: u32, rows: &[InlayRow]) -> Vec<InlayHint> {
    let doc = w.file(file);
    rows.iter()
        .filter(|h| h.byte >= lo && h.byte <= hi)
        .map(|h| {
            let (line, character) = doc.doc.position(h.byte);
            InlayHint {
                position: Position { line, character },
                label: InlayHintLabel::String(h.label.clone()),
                kind: Some(h.kind),
                tooltip: h.tooltip.clone().map(|value| {
                    InlayHintTooltip::MarkupContent(MarkupContent {
                        kind: MarkupKind::Markdown,
                        value,
                    })
                }),
                text_edits: None,
                padding_left: None,
                padding_right: None,
                data: None,
            }
        })
        .collect()
}

/// the whole-document pass — TYPE hints on the unannotated bindings
/// and module consts, PARAMETER hints at the exact-arity call sites —
/// sorted by position. Run once per document version; the session
/// caches the answer.
pub(crate) fn compute(w: &World, file: FileId) -> Vec<InlayRow> {
    let mut raw: Vec<InlayRow> = Vec::new();
    type_hints(w, file, &mut raw);
    call_hints(w, file, &mut raw);
    let doc = w.file(file);
    raw.sort_by_key(|h| doc.doc.position(h.byte));
    raw
}

/// TYPE hints — the bindings pass's unannotated rows (the doc's own
/// lazy pass read internally) and the decl layer's module consts whose
/// annotation is absent. Position: the end of the binding's declaring
/// ident (VS Code's dotted-decoration spot). Label: `: Type` — the
/// server supplies the colon. Tooltip: the hover markdown.
fn type_hints(w: &World, file: FileId, out: &mut Vec<InlayRow>) {
    let doc = w.file(file);
    let ast = doc.doc.ast();
    for b in doc.doc.bindings() {
        // an unannotated row IS the trigger (`ty_span` absent — a
        // normal absent slot); the label only lands when the resolver
        // derives something (a miss never guesses)
        if b.ty_span.is_some() {
            continue;
        }
        if !matches!(b.kind, rut_ast::BindKind::Let | rut_ast::BindKind::IterVar) {
            continue;
        }
        let Some(ty) = crate::resolve::binding_ty(w, file, b).filter(|t| !t.text.trim().is_empty())
        else {
            continue;
        };
        let name = doc.doc.text(b.name.span);
        let tooltip = crate::feature::hover::binding_markdown(b, name, Some(ty.clone()));
        out.push(InlayRow {
            byte: b.name.span.hi,
            label: format!(": {ty}"),
            kind: InlayHintKind::TYPE,
            tooltip: Some(tooltip),
        });
    }
    // module consts — the AST's `ty: None` is the unannotated law; the
    // view's annotation-or-inferred type text (the hover render's own
    // source) supplies the label
    for l in doc.consts() {
        if l.h
            .downcast::<rut_ast::ModuleConstNode>()
            .map(|n| n.get(ast).ty.is_some())
            == Some(true)
        {
            continue;
        }
        let Some(text) =
            crate::resolve::module_const_ty(w, file, &l).filter(|t| !t.text.trim().is_empty())
        else {
            continue;
        };
        let Some(name) = l.name_span() else { continue };
        out.push(InlayRow {
            byte: name.hi,
            label: format!(": {text}"),
            kind: InlayHintKind::TYPE,
            tooltip: Some(crate::feature::hover::render_const(w, &l)),
        });
    }
}

/// PARAMETER hints — one walk over every body (fns, methods, lambdas,
/// module-const initializers), a hint per arg where the callee's recorded
/// params match the arity exactly.
fn call_hints(w: &World, file: FileId, out: &mut Vec<InlayRow>) {
    let mut cx = CallCx {
        w,
        file,
        out,
        depth: 0,
    };
    let ast = w.file(file).doc.ast();
    for item in ast.root().items(ast) {
        match item {
            // a bodiless signature (a `host function` row — the embedder's
            // surface) carries no call sites
            ItemRef::Fn(h) => {
                if let Some(b) = h.get(ast).body {
                    cx.walk_block(b);
                }
            }
            ItemRef::Struct(h) => cx.walk_methods(&h.get(ast).methods),
            ItemRef::Interface(h) => cx.walk_methods(&h.get(ast).methods),
            ItemRef::ModuleConst(h) => cx.walk_expr(h.get(ast).init),
            _ => {}
        }
    }
}

struct CallCx<'a> {
    w: &'a World,
    file: FileId,
    out: &'a mut Vec<InlayRow>,
    depth: u32,
}

impl<'a> CallCx<'a> {
    fn walk_methods(&mut self, methods: &[rut_ast::MethodRef]) {
        let ast = self.w.file(self.file).doc.ast();
        for m in methods {
            let rut_ast::MethodRef::Method(h) = m else {
                continue;
            };
            if let Some(body) = h.get(ast).body {
                self.walk_block(body);
            }
        }
    }

    fn walk_block(&mut self, block: rut_ast::Handle<rut_ast::BlockNode>) {
        if self.depth >= MAX_DEPTH {
            return;
        }
        self.depth += 1;
        let d = block.get(self.w.file(self.file).doc.ast());
        for s in d.stmts.iter().copied() {
            self.walk_stmt(s);
        }
        // the block's tail value is in the same scope
        if let Some(t) = d.tail {
            self.walk_expr(t);
        }
        self.depth -= 1;
    }

    fn walk_stmt(&mut self, s: StmtRef) {
        if self.depth >= MAX_DEPTH {
            return;
        }
        self.depth += 1;
        let ast = self.w.file(self.file).doc.ast();
        match s {
            StmtRef::Let(h) => self.walk_expr(h.get(ast).init),
            StmtRef::ForOf(h) => {
                let d = h.get(ast);
                self.walk_expr(d.iter);
                self.walk_block(d.body);
            }
            StmtRef::ForC(h) => {
                let d = h.get(ast);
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
                    Some(ElseBranch::If(ih)) => self.walk_stmt(StmtRef::If(ih)),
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
        self.depth -= 1;
    }

    fn walk_expr(&mut self, e: ExprRef) {
        if self.depth >= MAX_DEPTH {
            return;
        }
        self.depth += 1;
        let ast = self.w.file(self.file).doc.ast();
        match e {
            ExprRef::Call(h) => {
                let (callee, args) = {
                    let d = h.get(ast);
                    (d.callee, d.args.clone())
                };
                self.free_call(callee, &args);
                self.walk_expr(callee);
                for a in args {
                    self.walk_expr(a);
                }
            }
            ExprRef::Method(h) => {
                let (member, recv, args) = {
                    let d = h.get(ast);
                    (d.member, d.recv, d.args.clone())
                };
                if let Some(n) = member {
                    self.method_call(e, recv, n, &args);
                }
                self.walk_expr(recv);
                for a in args {
                    self.walk_expr(a);
                }
            }
            ExprRef::Block(bh) => self.walk_block(bh),
            ExprRef::Lambda(h) => self.walk_expr(h.get(ast).body),
            _ => {
                for c in rut_ast::expr_children(ast, e) {
                    self.walk_expr(c);
                }
            }
        }
        self.depth -= 1;
    }

    /// `f(..)` — a free fn's params, asked through the SAME homes in
    /// the SAME order the type lane asks them (`ty_infer`'s `call_ty`):
    /// the queried FILE SCOPE first — its own decl, a use leaf, the
    /// ambient rows — the chain-wide unique sweep only as the
    /// hook-less fallback (ambiguity is a miss, never a wrong name)
    fn free_call(&mut self, callee: ExprRef, args: &[ExprRef]) {
        let ExprRef::Path(h) = callee else {
            return;
        };
        let d = self.w.file(self.file);
        let ast = d.doc.ast();
        let segs = &h.get(ast).segs;
        // `T::m(recv, args…)` — the receiver slot is argument 1 and
        // takes no hint; the declared names label the rest
        if segs.len() == 2 {
            if let Some(names) = self.member_params_unbound(segs[0].name.ident, segs[1].name.ident)
            {
                // only a self-bearing member's value has a receiver slot
                let skip = usize::from(names.first().is_some_and(|n| n == "self"));
                self.arg_hints_skipping(&names, args, skip);
            }
            return;
        }
        if segs.len() != 1 {
            return;
        }
        // the ONE home first — the type lane's own `qual`
        // (`member::expr_ty`'s construction), so a file-scope answer
        // prices both hints alike
        let qual = |segs: &[rut_ast::IdentId], is_ty: bool| -> Option<QualHit<'a>> {
            if !is_ty && segs.len() == 1 {
                return crate::resolve::functions(self.w, self.file, segs[0])
                    .into_iter()
                    .find(|f| f.owner().is_none())
                    .map(QualHit::Fn);
            }
            let scope = crate::resolve::qualified_scope(self.w, self.file, segs, is_ty)?;
            let t = scope.types.first()?;
            Some(if is_ty {
                QualHit::Ty(crate::world::ty::Ty::named(t.ident(), t.name().to_string()))
            } else {
                QualHit::Fn(scope.fns.into_iter().next()?)
            })
        };
        let one = match qual(&[segs[0].name.ident], false) {
            Some(QualHit::Fn(f)) => f,
            _ => {
                // the chain-wide sweep — the hook-less callers'
                // fallback only
                let Some(one) =
                    crate::resolve::unique_free_fn(self.w, self.file, segs[0].name.ident)
                else {
                    return;
                };
                let Some(crate::resolve::View::Fn(f)) = one.view(self.w) else {
                    return;
                };
                f
            }
        };
        let params = one.params();
        self.arg_hints(&params, args);
    }

    /// `recv.m(..)` — the receiver's type head, then the method's
    /// recorded params. A named receiver resolves through the
    /// resolver family (self, capitalized, primitive, the bindings —
    /// read internally — module const); anything else (chained calls,
    /// field paths) through the expression door
    fn method_call(
        &mut self,
        call: ExprRef,
        recv: ExprRef,
        member: rut_ast::Name,
        args: &[ExprRef],
    ) {
        let d = self.w.file(self.file);
        let ast = d.doc.ast();
        let pos = call.span(ast).lo;
        let head = match recv {
            ExprRef::Path(ph) if ph.get(ast).segs.len() == 1 => {
                let n = ph.get(ast).segs[0].name;
                crate::resolve::named_recv(self.w, self.file, pos, n)
            }
            _ => crate::resolve::expr_ty(self.w, self.file, recv).and_then(|t| t.head_ident()),
        };
        let Some(ty_name) = head else { return };
        let Some(params) = self.method_params(ty_name, member.ident) else {
            return;
        };
        self.arg_hints(&params, args);
    }

    /// the callee's parameter names, `self` excluded — the shared
    /// callee door answers the verdict and every callee arm prices
    /// from its own view (a member declared in the type's own body
    /// answers with ITS params — final over the member sweep, never a
    /// same-named method's names)
    fn method_params(
        &self,
        ty_id: rut_ast::IdentId,
        member: rut_ast::IdentId,
    ) -> Option<Vec<String>> {
        let t = crate::resolve::member_callee(self.w, self.file, ty_id, member)?;
        Some(crate::resolve::callee_fn_view(t)?.params())
    }

    /// the unbound member's parameter names, `self` in place — the
    /// receiver is argument 1 of `T::m(recv, ..)`
    fn member_params_unbound(
        &self,
        ty_id: rut_ast::IdentId,
        member: rut_ast::IdentId,
    ) -> Option<Vec<String>> {
        let t = crate::resolve::member_callee(self.w, self.file, ty_id, member)?;
        let fv = crate::resolve::callee_fn_view(t)?;
        Some(fv.params_unbound())
    }

    /// one PARAMETER hint per arg, at the arg's first byte — only on
    /// the exact-arity match (the survey's "mismatch → no hints, never
    /// wrong hints" law)
    fn arg_hints(&mut self, params: &[String], args: &[ExprRef]) {
        self.arg_hints_skipping(params, args, 0);
    }

    /// [`arg_hints`](Self::arg_hints) with the leading `skip` slots
    /// unpriced — the unbound member call's receiver carries no label
    fn arg_hints_skipping(&mut self, params: &[String], args: &[ExprRef], skip: usize) {
        if params.len() != args.len() || args.is_empty() {
            return;
        }
        for (p, a) in params.iter().zip(args).skip(skip) {
            self.out.push(InlayRow {
                byte: a.span(self.w.file(self.file).doc.ast()).lo,
                label: format!("{p}:"),
                kind: InlayHintKind::PARAMETER,
                tooltip: None,
            });
        }
    }
}
