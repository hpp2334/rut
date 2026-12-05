//! Statement compilation: blocks with scoped locals, if/while/for-c/for-of,
//! when statements (pattern-test chains), exhaustiveness, and the
//! expression-depth budget.

use super::*;
use crate::check::{float_suffix_ty, int_suffix_ty, TcResult};

/// One decl's member surface: `(decl name, method rows, generic params)`.
type DeclMemberRow = (
    IdentId,
    Vec<(IdentId, Handle<MethodDeclNode>)>,
    Vec<IdentId>,
);

use rut_core::sym;

/// Where a for-of's designated `[iterable]` member binds (v20): the
/// receiver's own struct/enum decl (the method monomorphizes here,
/// keyed as the ordinary inherent method) or another module's
/// inherent-method row (the body mints in its owner — the mirror
/// request the linkable-structs machinery already speaks).
pub(crate) enum IterSource {
    /// `(decl name, marked member name, substitution env)`
    Local {
        data: IdentId,
        method: IdentId,
        env: Vec<(IdentId, TypeId)>,
    },
    /// the mirror: same key shape, the bodies live in the owner —
    /// `(decl name, marked member name, substitution, owner, concrete target)`
    Extern {
        data: IdentId,
        method: IdentId,
        subst: Vec<(IdentId, TypeId)>,
        owner: String,
        concrete: TypeId,
    },
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    // ---- statements ----

    /// The block's VALUE (Rust-style tail law): statements compile in
    /// scope, then the tail — the explicit tail expression, else a
    /// tail-position `if` statement — with the caller's `expected`
    /// hint. The value lands in a fresh register (`last_reg`); the move
    /// happens after the block's locals pop, so a tail that read a
    /// binding of this block leaves with its own storage. `None`: the
    /// block produces no value (no tail, or a tail-position `if` whose
    /// arms all terminate — their `return`s ARE the answers).
    pub(crate) fn compile_block_value(
        &mut self,
        h: Handle<BlockNode>,
        expected: Option<TypeId>,
    ) -> TcResult<Option<TypeId>> {
        self.span = h.span(self.ctx.ast).lo;
        let (stmts, tail) = {
            let n = h.get(self.ctx.ast);
            (n.stmts.clone(), n.tail)
        };
        // a trailing `if` STATEMENT with an else is tail position too
        let if_tail = tail.is_none()
            && stmts.last().is_some_and(
                |s| matches!(s, StmtRef::If(ih) if ih.get(self.ctx.ast).els.is_some()),
            );
        let split = if if_tail {
            stmts.len() - 1
        } else {
            stmts.len()
        };
        let base = self.locals.len();
        // sibling recovery: a failing statement reports its site(s), its
        // partial scope rolls back, and the walk continues — the NEXT
        // statement is an independent site and reports too. Each site
        // prints exactly once and the block still fails (Err below), so
        // the unit is rejected as before. A failed `let`'s names poison
        // for the block's remainder: uses of them fail silently — the
        // real cause is already on the diag list, never a misleading
        // unknown.
        let mut stmt_failed = false;
        let mut poisoned_here: Vec<rut_core::IdentId> = Vec::new();
        for s in &stmts[..split] {
            let mark = self.locals.len();
            let saved_term = self.terminated;
            if self.compile_stmt(*s).is_err() {
                stmt_failed = true;
                self.locals.truncate(mark);
                self.terminated = saved_term;
                self.poison_let_names(*s, &mut poisoned_here);
            }
        }
        if stmt_failed {
            self.locals.truncate(base);
            self.unpoison(&poisoned_here);
            return Err(());
        }
        for name in &poisoned_here {
            self.ctx.poisoned.remove(name);
        }
        let produced = if let Some(e) = tail {
            let t = self.compile_expr(e, expected)?;
            Some((Some(t), self.last_reg))
        } else if if_tail {
            let StmtRef::If(ih) = stmts[stmts.len() - 1] else {
                unreachable!("the tail-if shape was checked")
            };
            let n = ih.get(self.ctx.ast);
            let t = self.compile_if_value(StmtRef::If(ih), n.cond, n.then, n.els, expected)?;
            Some((t, self.last_reg))
        } else {
            None
        };
        self.locals.truncate(base);
        match produced {
            None | Some((None, _)) => Ok(None),
            Some((Some(TY_NIL), _)) => Ok(Some(TY_NIL)),
            Some((Some(t), src)) => {
                // the value moves to a fresh register so the "value in
                // last_reg" convention survives the scope pop (the tail
                // may have read a binding whose slot this block owns)
                let out = self.new_reg(t);
                self.mov_slot(out, src, t, self.span);
                Ok(Some(t))
            }
        }
    }

    /// The tail-position `if` STATEMENT as the block's value — the
    /// statement-if with block tails reads as a value when its arms
    /// produce one (the `fact` shape; the if ATOM in expression
    /// position is compile_if_expr's route). compile_when's arm shape:
    /// producing arms
    /// agree on the type and spill into the shared out-register before
    /// their jump; a TERMINATING arm contributes no type (its `return`
    /// is the answer — the `!` coercion), so `if (c) { return a; }
    /// else { return b; }` produces nothing and terminates the body.
    /// Without `else` the plain statement form answers and the block
    /// stays valueless.
    fn compile_if_value(
        &mut self,
        node: StmtRef,
        cond: ExprRef,
        then: Handle<BlockNode>,
        els: Option<ElseBranch>,
        expected: Option<TypeId>,
    ) -> TcResult<Option<TypeId>> {
        let Some(els) = els else {
            // a value needs both arms: the plain statement form answers
            self.compile_stmt(node)?;
            return Ok(None);
        };
        let sp = node.span(self.ctx.ast);
        // definite-return: the if terminates iff BOTH arms do (the
        // statement form's law, per-arm snapshot/clear)
        let saved = self.terminated;
        self.terminated = false;
        self.compile_expr(cond, Some(TY_BOOL))?;
        let cond_reg = self.last_reg;
        // the folded law (see compile_stmt's if): a constant condition
        // selects its arm at compile time — the live arm is the value
        // and the verdict, no branch emitted
        if let Some(bits) = self.folded_cond(cond_reg) {
            let (value, term) = if bits != 0 {
                let t = self.compile_block_value(then, expected)?;
                (t, self.terminated)
            } else {
                match els {
                    ElseBranch::Block(b) => {
                        let t = self.compile_block_value(b, expected)?;
                        (t, self.terminated)
                    }
                    ElseBranch::If(h) => {
                        let n = h.get(self.ctx.ast);
                        let t =
                            self.compile_if_value(StmtRef::If(h), n.cond, n.then, n.els, expected)?;
                        (t, self.terminated)
                    }
                }
            };
            self.terminated = saved || term;
            return Ok(value);
        }
        let l_then = self.new_label();
        let l_else = self.new_label();
        let l_end = self.new_label();
        self.br(cond_reg, l_then, l_else);
        self.bind(l_then);
        self.terminated = false;
        let t1 = self.compile_block_value(then, expected)?;
        let r1 = self.last_reg;
        let then_term = self.terminated;
        self.terminated = false;
        // spill the then-value into the shared out slot before the
        // jump (only a COMPLETING arm leaves a value to merge)
        let out = match t1 {
            Some(t) if t != TY_NIL => {
                let o = self.new_reg(t);
                self.mov_slot(o, r1, t, sp.lo);
                Some(o)
            }
            _ => None,
        };
        self.jmp(l_end);
        self.bind(l_else);
        let (t2, r2) = match els {
            ElseBranch::Block(b) => (self.compile_block_value(b, expected)?, self.last_reg),
            // an else-if chain: the nested if STATEMENT is the value
            ElseBranch::If(h) => {
                let n = h.get(self.ctx.ast);
                let t = self.compile_if_value(StmtRef::If(h), n.cond, n.then, n.els, expected)?;
                (t, self.last_reg)
            }
        };
        let else_term = self.terminated;
        self.terminated = saved || (then_term && else_term);
        // the merged value: producing arms agree on the type (nil arms
        // produce the nil value); a terminating arm contributes nothing
        let mut value: Option<TypeId> = None;
        match (t1, t2) {
            (Some(a), Some(b)) => {
                // the quiet-audit law: a poison arm type already
                // diagnosed at its own failure — the agreement verdict
                // against `<err>` would read as a false second error
                if a != b && !self.ctx.ty_is_err(a) && !self.ctx.ty_is_err(b) {
                    let sp = match els {
                        ElseBranch::Block(b) => b.span(self.ctx.ast),
                        ElseBranch::If(h) => h.span(self.ctx.ast),
                    };
                    self.ctx.err(
                        sp,
                        format!(
                            "`if` arms must agree: `{}` vs `{}`",
                            self.ctx.type_name(a),
                            self.ctx.type_name(b)
                        ),
                    );
                }
                if a != TY_NIL {
                    if let Some(o) = out {
                        if a == b {
                            self.mov_slot(o, r2, b, sp.lo);
                        }
                        // the if's value is the shared out slot
                        // (compile_when's "value in last_reg" convention)
                        self.last_reg = o;
                    }
                }
                value = Some(a);
            }
            (Some(a), None) => {
                // the else arm diverges — the then-value is the merge's
                // value (its spill already happened before the jump)
                if a != TY_NIL {
                    if let Some(o) = out {
                        self.last_reg = o;
                    }
                }
                value = Some(a);
            }
            (None, Some(b)) => {
                // the then arm diverges — the else-value is the merge's
                if b != TY_NIL {
                    let o = self.new_reg(b);
                    self.mov_slot(o, r2, b, sp.lo);
                    self.last_reg = o;
                }
                value = Some(b);
            }
            (None, None) => {}
        }
        self.bind(l_end);
        Ok(value)
    }

    /// The if ATOM — the EXPRESSION form (`let a = if (c) { x } else { y };`).
    /// compile_when minus the pattern tests: cond (bool hint) → Br, the
    /// arms compile through the expression funnel (blocks are value
    /// blocks; an `else if` chain recurses into the nested if STATEMENT's
    /// field set). Producing arms agree on the type and spill into a
    /// shared out-register before their jump; a TERMINATING arm
    /// contributes nothing (the `!` coercion — its `return` is the
    /// answer, and an all-arms-`return` chain contributes `None`); no
    /// `else` types the whole `nil`. A producing result moves into a
    /// fresh out-register after `l_end` (compile_when's ending — the
    /// "value in last_reg" convention for the ENCLOSING expression).
    /// `self.terminated` is never WRITTEN (the expression form is not a
    /// statement terminator — the statement-tail route is
    /// compile_if_value's law); each arm's verdict is snapshot/read/
    /// restored so an inner `return` neither leaks out nor silences the
    /// sibling arm's own value. `Ok(None)`: the if produces no value on
    /// any path (both arms terminated).
    pub(crate) fn compile_if_expr(
        &mut self,
        cond: ExprRef,
        then: Handle<BlockNode>,
        els: Option<ElseBranch>,
        expected: Option<TypeId>,
        sp: rut_lexer::span::Span,
    ) -> TcResult<Option<TypeId>> {
        self.compile_expr(cond, Some(TY_BOOL))?;
        let cond_reg = self.last_reg;
        // the folded law (see compile_stmt's if): a constant condition
        // selects its arm at compile time. The expression form never
        // writes the definite-return flag — the entry value restores
        // after the live arm's compile.
        if let Some(bits) = self.folded_cond(cond_reg) {
            let saved = self.terminated;
            self.terminated = false;
            let value = if bits != 0 {
                let raw = self.compile_expr(ExprRef::Block(then), expected)?;
                if self.terminated {
                    None
                } else {
                    Some(raw)
                }
            } else {
                match els {
                    Some(ElseBranch::Block(b)) => {
                        let raw = self.compile_expr(ExprRef::Block(b), expected)?;
                        if self.terminated {
                            None
                        } else {
                            Some(raw)
                        }
                    }
                    Some(ElseBranch::If(h)) => {
                        let n = h.get(self.ctx.ast);
                        self.compile_if_expr(n.cond, n.then, n.els, expected, sp)?
                    }
                    None => None,
                }
            };
            self.terminated = saved;
            return Ok(value);
        }
        let l_then = self.new_label();
        let l_else = self.new_label();
        let l_end = self.new_label();
        self.br(cond_reg, l_then, l_else);
        self.bind(l_then);
        // per-arm snapshot/clear: the arm's `return` verdict is its own
        let saved = self.terminated;
        self.terminated = false;
        let raw1 = self.compile_expr(ExprRef::Block(then), expected)?;
        let r1 = self.last_reg;
        let then_term = self.terminated;
        self.terminated = false;
        // the then arm: a terminating arm contributes nothing (the `!`
        // coercion); a completing one spills its value into the shared
        // out slot before the jump
        let t1 = if then_term { None } else { Some(raw1) };
        let out = match t1 {
            Some(t) if t != TY_NIL => {
                let o = self.new_reg(t);
                self.mov_slot(o, r1, t, sp.lo);
                Some(o)
            }
            _ => None,
        };
        self.jmp(l_end);
        self.bind(l_else);
        let t2 = match els {
            Some(ElseBranch::Block(b)) => {
                let t = self.compile_expr(ExprRef::Block(b), expected)?;
                let term = self.terminated;
                if term {
                    None
                } else {
                    Some(t)
                }
            }
            // an else-if chain: the nested if STATEMENT is the else arm;
            // its own all-arms-terminated verdict IS the contribution
            // (None — the chain's `return`s are the answers)
            Some(ElseBranch::If(h)) => {
                let sp2 = h.span(self.ctx.ast);
                let n = h.get(self.ctx.ast);
                self.compile_if_expr(n.cond, n.then, n.els, expected, sp2)?
            }
            // no `else`: the implicit else arm is the nil value
            None => Some(TY_NIL),
        };
        self.terminated = saved;
        // the else arm's value register (producing cases; the merge only
        // reads it when a value was actually produced)
        let r2 = self.last_reg;
        // the merged value: producing arms agree on the type (nil arms
        // produce the nil value); a terminating arm contributes nothing
        let value: Option<TypeId> = match (t1, t2) {
            (Some(a), Some(b)) => {
                // the quiet-audit law (see the statement form): a poison
                // arm type skips the agreement verdict
                if a != b && !self.ctx.ty_is_err(a) && !self.ctx.ty_is_err(b) {
                    let esp = match els {
                        Some(ElseBranch::Block(b)) => b.span(self.ctx.ast),
                        Some(ElseBranch::If(h)) => h.span(self.ctx.ast),
                        None => sp,
                    };
                    self.ctx.err(
                        esp,
                        format!(
                            "`if` arms must agree: `{}` vs `{}`",
                            self.ctx.type_name(a),
                            self.ctx.type_name(b)
                        ),
                    );
                }
                if a != TY_NIL {
                    if let Some(o) = out {
                        if a == b {
                            self.mov_slot(o, r2, b, sp.lo);
                        }
                        // the if's value is the shared out slot
                        // (compile_when's "value in last_reg" convention)
                        self.last_reg = o;
                    }
                }
                Some(a)
            }
            (Some(a), None) => {
                // the else arm diverges — the then-value is the merge's
                // value (its spill already happened before the jump)
                if a != TY_NIL {
                    if let Some(o) = out {
                        self.last_reg = o;
                    }
                }
                Some(a)
            }
            (None, Some(b)) => {
                // the then arm diverges — the else-value is the merge's
                if b != TY_NIL {
                    let o = self.new_reg(b);
                    self.mov_slot(o, r2, b, sp.lo);
                    self.last_reg = o;
                }
                Some(b)
            }
            (None, None) => None,
        };
        self.bind(l_end);
        // fresh out-register so the convention holds for the enclosing
        // expression (the shared slot was minted before the arms ran)
        match value {
            Some(t) if t != TY_NIL => {
                let rr = self.last_reg;
                let fresh = self.new_reg(t);
                self.mov_slot(fresh, rr, t, sp.lo);
                Ok(value)
            }
            _ => Ok(value),
        }
    }

    /// The nil-context wrapper: statements in scope, an explicit tail
    /// computes and DISCARDS (statement position — the tail's own
    /// errors still diagnose). A tail-position `if` statement compiles
    /// as the plain statement form here (its value, if any, is nobody's).
    pub(crate) fn compile_block(&mut self, h: Handle<BlockNode>) -> TcResult<()> {
        let (stmts, tail) = {
            let n = h.get(self.ctx.ast);
            (n.stmts.clone(), n.tail)
        };
        let base = self.locals.len();
        // sibling recovery (see compile_block_value): a failing
        // statement reports and the walk continues with its siblings;
        // a failed `let`'s names poison for the block's remainder
        let mut stmt_failed = false;
        let mut poisoned_here: Vec<rut_core::IdentId> = Vec::new();
        for s in &stmts {
            let mark = self.locals.len();
            let saved_term = self.terminated;
            if self.compile_stmt(*s).is_err() {
                stmt_failed = true;
                self.locals.truncate(mark);
                self.terminated = saved_term;
                self.poison_let_names(*s, &mut poisoned_here);
            }
        }
        if stmt_failed {
            self.locals.truncate(base);
            self.unpoison(&poisoned_here);
            return Err(());
        }
        for name in &poisoned_here {
            self.ctx.poisoned.remove(name);
        }
        if let Some(e) = tail {
            self.compile_expr(e, None)?;
        }
        self.locals.truncate(base);
        Ok(())
    }

    /// A failed statement's `let` bindings poison for the block's
    /// remainder: the binding never happened, so a later use must not
    /// read as a mysterious unknown — the cause is already on the
    /// diag list. Records every name the statement would have bound.
    fn poison_let_names(&mut self, s: StmtRef, out: &mut Vec<rut_core::IdentId>) {
        let (name, destructure) = match s {
            StmtRef::Let(h) => {
                let n = h.get(self.ctx.ast);
                (n.name.ident, n.destructure.clone())
            }
            _ => return,
        };
        if destructure.is_none() && self.ctx.poisoned.insert(name) {
            out.push(name);
        }
        for n in destructure.into_iter().flatten() {
            if self.ctx.poisoned.insert(n.ident) {
                out.push(n.ident);
            }
        }
    }

    /// Drop this block's poison additions (block scope exits).
    fn unpoison(&mut self, names: &[rut_core::IdentId]) {
        for name in names {
            self.ctx.poisoned.remove(name);
        }
    }

    /// The tuple-destructure binder shared by `let (a, b) = ..` and the
    /// for-of header's `for (const (a, b) of ..)`: each name takes the
    /// matching tuple field through one `GetF`, then binds under the
    /// header's `is_const`. The caller owns the shape/arity diagnosis.
    pub(crate) fn bind_tuple_fields(
        &mut self,
        tuple_reg: u16,
        fields: &[FieldInfo],
        names: &[rut_ast::Name],
        is_const: bool,
        sp_lo: u32,
    ) {
        for (i, n) in names.iter().enumerate() {
            let fty = fields[i].ty;
            let reg = self.new_reg(fty);
            self.emit(
                Op::GetF {
                    dst: reg,
                    obj: tuple_reg,
                    field: i as u32,
                    repr: self.ctx.types.repr_of(fty),
                },
                sp_lo,
            );
            self.bind_local(n.ident, reg, fty, is_const, Vec::new(), sp_lo);
            // a fresh binding from a tuple field carries no union
            // provenance
            self.union_syms.remove(&n.ident);
        }
    }

    /// The fn-body (or lambda-body) tail as the IMPLICIT RETURN: the
    /// body's tail value (`compile_block_value`'s `Some(t)`, sitting in
    /// `last_reg`) is checked against the frame's return type with the
    /// return statement's own widening law, then emitted as the frame's
    /// Ret. A `nil` tail needs no op — the frame's fallback
    /// `Ret { val: None }` IS the implicit nil return. Sets
    /// `terminated`: the tail counts as the return for the
    /// definite-return law. (`None` tails — no tail, or a tail-position
    /// `if` whose arms all `return` — never reach here; their
    /// `terminated` verdict rides the compile itself.)
    pub(crate) fn emit_body_tail(
        &mut self,
        body: Handle<BlockNode>,
        tail_ty: TypeId,
        ret_ty: TypeId,
    ) {
        // the tail's spelling (the widening law's origin probe and the
        // diagnostic anchor): the explicit tail expr, else the
        // tail-position `if` statement
        let n = body.get(self.ctx.ast);
        let (value, sp_lo) = match n.tail {
            Some(e) => (Some(e), e.span(self.ctx.ast).lo),
            None => match n.stmts.last() {
                Some(s) => (None, s.span(self.ctx.ast).lo),
                None => (None, body.span(self.ctx.ast).lo),
            },
        };
        if tail_ty == TY_NIL {
            if ret_ty != TY_NIL && !self.ctx.ty_is_err(ret_ty) {
                // the quiet-audit law: a poison return type already
                // diagnosed at its resolution — the nil-tail verdict
                // against `<err>` would read as a false second error
                self.ctx.err(
                    rut_lexer::span::Span::new(sp_lo, sp_lo),
                    format!(
                        "tail type mismatch: `{}` expected, `nil` is the body's tail",
                        self.ctx.type_name(ret_ty)
                    ),
                );
            }
            self.terminated = true;
            return;
        }
        let ok = match value {
            Some(v) => self.widens_val(v, tail_ty, ret_ty),
            None => self.widens(tail_ty, ret_ty),
        };
        if !ok {
            self.ctx.err(
                rut_lexer::span::Span::new(sp_lo, sp_lo),
                format!(
                    "tail type mismatch: `{}` expected, `{}` is the body's tail",
                    self.ctx.type_name(ret_ty),
                    self.ctx.type_name(tail_ty)
                ),
            );
        }
        self.widen_to_slot(tail_ty, ret_ty, sp_lo);
        self.emit(
            Op::Ret {
                val: Some(self.last_reg),
            },
            sp_lo,
        );
        self.terminated = true;
    }

    pub(crate) fn compile_stmt(&mut self, node: StmtRef) -> TcResult<()> {
        let sp = node.span(self.ctx.ast);
        self.span = sp.lo;
        match node {
            StmtRef::Let(h) => {
                let LetStmtNode {
                    is_const,
                    name,
                    destructure,
                    ty,
                    init,
                    ..
                } = h.get(self.ctx.ast).clone();
                let name = name.ident;
                let ty_node = ty; // the annotation node (shadowed below)
                let expected = ty.map(|t| self.resolve_type_now(t));
                let t = self.compile_expr(init, expected)?;
                if let Some(e) = expected {
                    if !self.widens_val(init, t, e) {
                        self.ctx.err(
                            sp,
                            format!(
                                "let `{}` is `{}` but the initializer is `{}`",
                                self.ctx.name(name),
                                self.ctx.type_name(e),
                                self.ctx.type_name(t)
                            ),
                        );
                    }
                    // concrete → slot widening boxes scalars (the slot
                    // ABI): the binding always holds a cell
                    self.widen_to_slot(t, e, sp.lo);
                }
                let mut ty = expected.unwrap_or(t);
                // origin counting: a trait-typed binding
                // remembers its concrete origins — a widening let names
                // the origin; a copy of another trait-typed binding takes
                // its origins; anything else stays unknown (vtable)
                let mut origins: Vec<TypeId> = Vec::new();
                if matches!(self.ctx.types.kind(ty), TyKind::IfaceObj { .. }) {
                    origins =
                        if t != ty && !matches!(self.ctx.types.kind(t), TyKind::IfaceObj { .. }) {
                            // a widening let: the initializer's concrete type
                            // is the single origin
                            vec![t]
                        } else if let ExprRef::Path(ph) = init {
                            let segs = &ph.get(self.ctx.ast).segs;
                            if segs.len() == 1 {
                                self.origins_of(segs[0].name.ident)
                            } else {
                                Vec::new()
                            }
                        } else {
                            Vec::new()
                        };
                }
                match destructure {
                    None => {
                        // the sharing law: the binding takes the
                        // initializer's cell handle — a share, never a copy
                        let reg = self.last_reg;
                        self.bind_local(name, reg, ty, is_const, origins, sp.lo);
                        // union provenance (native-fastpath
                        // phase 1): an annotation spelling a union-bounded
                        // generic carries it; a copy takes its
                        // initializer's; anything else clears
                        if let Some(tn) = ty_node {
                            self.note_union_binding(name, Some(tn));
                        } else {
                            let copied = match init {
                                ExprRef::Path(ph) if ph.get(self.ctx.ast).segs.len() == 1 => self
                                    .union_syms
                                    .get(&ph.get(self.ctx.ast).segs[0].name.ident)
                                    .copied(),
                                _ => self.union_provenance(init).map(|(g, _)| g),
                            };
                            match copied {
                                Some(g) => {
                                    self.union_syms.insert(name, g);
                                }
                                None => {
                                    self.union_syms.remove(&name);
                                }
                            }
                        }
                    }
                    Some(names) => {
                        // `let (a, b) = ..`: each binding takes
                        // the matching tuple field. A poisoned
                        // annotation degrades to the INITIALIZER's own
                        // shape (the quiet-audit law): the resolution
                        // failure already diagnosed, the initializer
                        // resolved — destructuring against the real
                        // tuple keeps every binding honest, so no
                        // "needs a tuple" verdict on `<err>` and no
                        // poison cascade into the bound names.
                        if self.ctx.ty_is_err(ty) {
                            ty = t;
                        }
                        let TyKind::Data { fields } = self.ctx.types.kind(ty).clone() else {
                            self.ctx.err(
                                sp,
                                format!(
                                    "destructuring needs a tuple — got `{}`",
                                    self.ctx.type_name(ty)
                                ),
                            );
                            return Err(());
                        };
                        if fields.len() != names.len() {
                            self.ctx.err(
                                sp,
                                format!(
                                    "the pattern binds {} names but the tuple has {} fields",
                                    names.len(),
                                    fields.len()
                                ),
                            );
                            return Err(());
                        }
                        let tuple_reg = self.last_reg;
                        self.bind_tuple_fields(tuple_reg, &fields, &names, is_const, sp.lo);
                    }
                }
                Ok(())
            }
            StmtRef::If(h) => {
                let IfNode {
                    cond, then, els, ..
                } = h.get(self.ctx.ast).clone();
                // definite-return: the if terminates iff BOTH arms do —
                // a missing `else` leaves the condition-false path open.
                // Per-arm snapshot/clear: each arm's verdict is read off
                // its own compile, then combined; the entry flag (dead
                // code after a previous terminator) ORs back in.
                let saved = self.terminated;
                self.terminated = false;
                self.compile_expr(cond, Some(TY_BOOL))?;
                let cond_reg = self.last_reg;
                // the folded law: a compile-time-constant condition (the
                // typeid comparison's per-member dispatch) selects its arm
                // HERE — the dead arm neither compiles nor typechecks, so
                // the live arm may name members the dead one could not
                // (calc's `sqrt<T>` shape: the f32 member's body calls
                // the f32 row only). No branch is emitted — the live arm
                // is straight-line.
                if let Some(bits) = self.folded_cond(cond_reg) {
                    let mut term = false;
                    if bits != 0 {
                        self.compile_block(then)?;
                        term = self.terminated;
                    } else if let Some(e) = els {
                        match e {
                            ElseBranch::If(ih) => self.compile_stmt(StmtRef::If(ih))?,
                            ElseBranch::Block(b) => self.compile_block(b)?,
                        }
                        term = self.terminated;
                    }
                    self.terminated = saved || term;
                    return Ok(());
                }
                let l_then = self.new_label();
                let l_end = self.new_label();
                let has_else = els.is_some();
                let else_label = if has_else { self.new_label() } else { l_end };
                self.br(cond_reg, l_then, else_label);
                self.bind(l_then);
                self.compile_block(then)?;
                let then_term = self.terminated;
                self.terminated = false;
                self.jmp(l_end);
                let mut else_term = false;
                if let Some(e) = els {
                    self.bind(else_label);
                    match e {
                        ElseBranch::If(ih) => self.compile_stmt(StmtRef::If(ih))?,
                        ElseBranch::Block(b) => {
                            self.compile_block(b)?;
                        }
                    }
                    else_term = self.terminated;
                }
                self.terminated = saved || (then_term && else_term);
                self.bind(l_end);
                Ok(())
            }
            StmtRef::While(h) => {
                let WhileNode { cond, body, .. } = h.get(self.ctx.ast).clone();
                // Loops keep the conservative rule — the condition can
                // be false on the first test, so the body's returns
                // stay inside it — EXCEPT the `while (true)` scan-loop:
                // with the condition spelled literal `true` and no
                // `break` bound to THIS loop, the body's only exits are
                // `return` and `continue`, so control can never reach
                // the loop's end label (the json reader's shape; the
                // same law rustc applies to `loop {}`). Snapshot in,
                // restore-or-terminate out.
                let saved = self.terminated;
                self.terminated = false;
                let l_head = self.new_label();
                let l_body = self.new_label();
                let l_end = self.new_label();
                self.bind(l_head);
                self.emit(Op::LoopHead, sp.lo);
                self.compile_expr(cond, Some(TY_BOOL))?;
                let cond_reg = self.last_reg;
                self.br(cond_reg, l_body, l_end);
                self.bind(l_body);
                self.loops.push((l_head, l_end));
                self.compile_block(body)?;
                self.loops.pop();
                self.jmp(l_head);
                self.bind(l_end);
                self.terminated = saved || self.while_never_falls_through(cond, body);
                Ok(())
            }
            StmtRef::ForOf(h) => {
                let ForOfNode {
                    var,
                    is_const,
                    destructure,
                    iter,
                    body,
                    ..
                } = h.get(self.ctx.ast).clone();
                let var = var.ident;
                // loops never terminate (see `While`)
                let saved = self.terminated;
                self.terminated = false;
                let r = self.compile_for_of(var, is_const, destructure, iter, body, sp);
                self.terminated = saved;
                r
            }
            StmtRef::ForC(h) => {
                let ForCNode {
                    var,
                    init,
                    cond,
                    update,
                    body,
                    ..
                } = h.get(self.ctx.ast).clone();
                let var = var.ident;
                // loops never terminate (see `While`)
                let saved = self.terminated;
                self.terminated = false;
                // induction var is loop-owned; bind directly
                // to the initializer's register. The header's
                // `mut` IS the binding's write law: without it, an
                // update/body assignment to the var is an error
                let t = self.compile_expr(init, None)?;
                let reg = self.last_reg;
                self.bind_local(var, reg, t, false, Vec::new(), sp.lo);
                let l_head = self.new_label();
                let l_body = self.new_label();
                let l_end = self.new_label();
                self.bind(l_head);
                self.emit(Op::LoopHead, sp.lo);
                self.compile_expr(cond, Some(TY_BOOL))?;
                let cond_reg = self.last_reg;
                self.br(cond_reg, l_body, l_end);
                self.bind(l_body);
                let l_cont = self.new_label();
                self.loops.push((l_cont, l_end));
                self.compile_block(body)?;
                self.loops.pop();
                self.bind(l_cont);
                self.compile_expr(update, None)?;
                self.jmp(l_head);
                self.bind(l_end);
                self.terminated = saved;
                Ok(())
            }
            StmtRef::Return(h) => {
                let value = h.get(self.ctx.ast).value;
                // every return shape below ends this statement — the
                // inlined-method jump, the async frame's retire, the
                // plain ABI ret
                self.terminated = true;
                // inlined method body: `return` targets the inliner's result
                if let Some((dst, l_end)) = self.inline_ret {
                    if let Some(v) = value {
                        let t = self.compile_expr(v, Some(self.ret_ty))?;
                        if !self.widens_val(v, t, self.ret_ty) {
                            self.ctx.err(sp, format!(
                                "return type mismatch: `{}` ({:?}) expected, `{}` ({:?}) returned",
                                self.ctx.type_name(self.ret_ty), self.ret_ty, self.ctx.type_name(t), t
                            ));
                        }
                        self.widen_to_slot(t, self.ret_ty, sp.lo);
                        let src = self.last_reg;
                        if self.ctx.types.is_ref(self.ret_ty) {
                            self.emit(Op::MovRef { dst, src }, sp.lo);
                        } else {
                            self.emit(Op::Mov { dst, src }, sp.lo);
                        }
                    }
                    self.jmp(l_end);
                    return Ok(());
                }
                // the async weave: the return value lands in the frame's
                // ANSWER lane (the awaiting frame's resume arm reads it),
                // then the frame retires exactly like the body-end
                // completion — answer BEFORE state, or the woken awaiter
                // reads a null (the value half)
                if let Some(f) = self.async_frame.clone() {
                    let ans_ty = match self.ctx.types.kind(f.frame_ty) {
                        TyKind::Data { fields } => fields
                            .get(rut_core::async_frame::ANSWER_FIELD as usize)
                            .map(|fi| fi.ty)
                            .unwrap_or(TY_NIL),
                        _ => TY_NIL,
                    };
                    match value {
                        Some(v) => {
                            let t = self.compile_expr(v, Some(ans_ty))?;
                            // the async block's infer pass (v20): the
                            // found type is RECORDED (the call site
                            // unifies it into the answer and re-weaves);
                            // the final weave checks as usual
                            if self.async_infer {
                                self.async_founds.push(t);
                            } else if !self.widens_val(v, t, ans_ty) {
                                self.ctx.err(
                                    sp,
                                    format!(
                                        "return type mismatch: `{}` expected, `{}` returned",
                                        self.ctx.type_name(ans_ty),
                                        self.ctx.type_name(t)
                                    ),
                                );
                            }
                            self.widen_to_slot(t, ans_ty, sp.lo);
                            let src = self.last_reg;
                            let repr = self.ctx.types.repr_of(ans_ty);
                            self.emit(
                                Op::SetF {
                                    obj: f.frame_reg,
                                    field: rut_core::async_frame::ANSWER_FIELD,
                                    val: src,
                                    repr,
                                },
                                sp.lo,
                            );
                        }
                        None => {
                            if self.ctx.types.is_ref(ans_ty) {
                                let null = self.emit_null(sp.lo);
                                let repr = self.ctx.types.repr_of(ans_ty);
                                self.emit(
                                    Op::SetF {
                                        obj: f.frame_reg,
                                        field: rut_core::async_frame::ANSWER_FIELD,
                                        val: null,
                                        repr,
                                    },
                                    sp.lo,
                                );
                            }
                        }
                    }
                    let null = self.emit_null(sp.lo);
                    self.emit(
                        Op::SetF {
                            obj: f.frame_reg,
                            field: rut_core::async_frame::STATE_FIELD,
                            val: null,
                            repr: Repr::Ref,
                        },
                        sp.lo,
                    );
                    self.emit(Op::Ret { val: None }, sp.lo);
                    return Ok(());
                }
                match value {
                    Some(v) => {
                        let t = self.compile_expr(v, Some(self.ret_ty))?;
                        // implicit widening at the return:
                        // a concrete value coerces to a trait-typed return
                        if !self.widens_val(v, t, self.ret_ty) {
                            self.ctx.err(sp, format!(
                                "return type mismatch: `{}` ({:?}) expected, `{}` ({:?}) returned",
                                self.ctx.type_name(self.ret_ty), self.ret_ty, self.ctx.type_name(t), t
                            ));
                        }
                        self.widen_to_slot(t, self.ret_ty, sp.lo);
                        self.emit(
                            Op::Ret {
                                val: Some(self.last_reg),
                            },
                            sp.lo,
                        );
                    }
                    None => {
                        // the quiet-audit law: a poison return type
                        // already diagnosed at its resolution — the
                        // missing-value verdict against `<err>` stays
                        // silent
                        if self.ret_ty != TY_NIL && !self.ctx.ty_is_err(self.ret_ty) {
                            self.ctx.err(sp, "missing return value");
                        }
                        self.emit(Op::Ret { val: None }, sp.lo);
                    }
                }
                Ok(())
            }
            StmtRef::When(h) => {
                let (scrut, arms) = {
                    let n = h.get(self.ctx.ast);
                    (n.scrut, n.arms.clone())
                };
                // definite-return: an exhaustive `when` (exhaustiveness
                // was enforced inside compile_when before the arms ran)
                // terminates iff every arm does. compile_when writes the
                // all-arms verdict into the flag on the statement form;
                // the entry flag ORs back in for dead code.
                let saved = self.terminated;
                self.terminated = false;
                self.compile_when(scrut, &arms, None, sp, true)?;
                self.terminated |= saved;
                Ok(())
            }
            StmtRef::Break(_) => {
                // inside a desugared `for..of` emit closure,
                // stopping the iteration IS returning `false`
                // (the desugar's own shape — no definite-return flag:
                // the emit closure is checked by its compiler, not here)
                if self.emit_closure {
                    let f = self.new_reg(TY_BOOL);
                    self.emit(Op::ConstRaw { dst: f, bits: 0 }, sp.lo);
                    self.emit(Op::Ret { val: Some(f) }, sp.lo);
                    return Ok(());
                }
                let Some((_, brk)) = self.loops.last().copied() else {
                    self.ctx.err(sp, "`break` outside a loop");
                    return Ok(());
                };
                self.jmp(brk);
                // REAL loop control: the jump leaves this statement —
                // control re-enters at the loop's break label, never here
                self.terminated = true;
                Ok(())
            }
            StmtRef::Continue(_) => {
                // skipping to the next element IS returning `true`
                // (the emit-closure desugar — see `Break`)
                if self.emit_closure {
                    let t = self.new_reg(TY_BOOL);
                    self.emit(Op::ConstRaw { dst: t, bits: 1 }, sp.lo);
                    self.emit(Op::Ret { val: Some(t) }, sp.lo);
                    return Ok(());
                }
                let Some((cont, _)) = self.loops.last().copied() else {
                    self.ctx.err(sp, "`continue` outside a loop");
                    return Ok(());
                };
                self.jmp(cont);
                self.terminated = true;
                Ok(())
            }
            StmtRef::Expr(e) => {
                self.compile_expr(e, None)?;
                Ok(())
            }
            StmtRef::Error(_) => {
                // a broken tree never lowers — the compile lanes refuse
                // on !ast.is_clean() first; unreachable in practice
                self.ctx.err(sp, "malformed statement");
                Err(())
            }
        }
    }

    /// `while (true)` with no `break` bound to THIS loop never falls
    /// through: every exit from the body region is a `return` (leaves
    /// the fn) or a `continue` (re-enters the head), so the loop's end
    /// label is unreachable — the scan-loop shape the json reader and
    /// much of the corpus is written in. Any other loop keeps the
    /// conservative verdict: a spelled condition can be false on the
    /// first test, a bound `break` can jump past the end. Lambda and
    /// `async {}` bodies are their own fn frames — nothing inside binds
    /// to this loop (their `break`s diagnose there, their `return`s
    /// answer their own fn) — so the walk stops at their edges.
    fn while_never_falls_through(&self, cond: ExprRef, body: Handle<BlockNode>) -> bool {
        let cond_is_true = match cond {
            ExprRef::Lit(lh) => matches!(lh.get(self.ctx.ast).lit, Lit::Bool(true)),
            _ => false,
        };
        if !cond_is_true {
            return false;
        }
        !self.binds_break_in_expr(ExprRef::Block(body), 0)
    }

    /// Does any `break` at relative loop `depth` appear under this
    /// statement subtree? A nested loop deepens the count — a `break`
    /// one level down belongs to the nested loop, never to the loop
    /// being asked about.
    fn binds_break_stmt(&self, s: StmtRef, depth: u32) -> bool {
        match s {
            StmtRef::Break(_) => depth == 0,
            // loops deepen: their breaks bind to them
            StmtRef::While(h) => {
                self.binds_break_in_expr(ExprRef::Block(h.get(self.ctx.ast).body), depth + 1)
            }
            StmtRef::ForOf(h) => {
                self.binds_break_in_expr(ExprRef::Block(h.get(self.ctx.ast).body), depth + 1)
            }
            StmtRef::ForC(h) => {
                self.binds_break_in_expr(ExprRef::Block(h.get(self.ctx.ast).body), depth + 1)
            }
            StmtRef::If(h) => {
                let n = h.get(self.ctx.ast);
                if self.binds_break_in_expr(ExprRef::Block(n.then), depth) {
                    return true;
                }
                match n.els {
                    Some(ElseBranch::If(ih)) => self.binds_break_stmt(StmtRef::If(ih), depth),
                    Some(ElseBranch::Block(b)) => {
                        self.binds_break_in_expr(ExprRef::Block(b), depth)
                    }
                    None => false,
                }
            }
            StmtRef::When(h) => h
                .get(self.ctx.ast)
                .arms
                .iter()
                .any(|a| self.binds_break_in_arm(*a, depth)),
            StmtRef::Let(h) => self.binds_break_in_expr(h.get(self.ctx.ast).init, depth),
            StmtRef::Expr(e) => self.binds_break_in_expr(e, depth),
            _ => false,
        }
    }

    /// The subtree walk over arm bodies and expressions: only
    /// statement-bearing shapes can carry a `break` — block
    /// expressions, `when` arms, and the if ATOM's branch blocks; a
    /// lambda or `async {}` body is its own fn frame and stops the walk.
    /// (v2: the block arms route through the statement walk — a block
    /// IS a statement bearer here, exactly the v1 `Kind` walk's shape.)
    fn binds_break_in_expr(&self, node: ExprRef, depth: u32) -> bool {
        match node {
            ExprRef::Block(bh) => {
                let n = bh.get(self.ctx.ast);
                n.stmts.iter().any(|s| self.binds_break_stmt(*s, depth))
                    || n.tail.is_some_and(|t| self.binds_break_in_expr(t, depth))
            }
            ExprRef::WhenExpr(h) => h
                .get(self.ctx.ast)
                .arms
                .iter()
                .any(|a| self.binds_break_in_arm(*a, depth)),
            // the if ATOM: the branch blocks are statement bearers (the
            // condition cannot be — expressions carry no `break` outside
            // blocks). `else if` links are if STATEMENTS — the statement
            // walk resumes through them
            ExprRef::If(h) => {
                let n = h.get(self.ctx.ast);
                if self.binds_break_in_expr(ExprRef::Block(n.then), depth) {
                    return true;
                }
                match n.els {
                    Some(ElseBranch::If(ih)) => self.binds_break_stmt(StmtRef::If(ih), depth),
                    Some(ElseBranch::Block(b)) => {
                        self.binds_break_in_expr(ExprRef::Block(b), depth)
                    }
                    None => false,
                }
            }
            _ => false,
        }
    }

    fn binds_break_in_arm(&self, arm: Handle<WhenArmNode>, depth: u32) -> bool {
        self.binds_break_in_expr(arm.get(self.ctx.ast).body, depth)
    }

    /// The for-of header's destructure pattern: the element must be a
    /// record (tuple) and the name count must match its fields. The
    /// binding itself is [`FnCompiler::bind_tuple_fields`], shared with
    /// the `let` destructure lane.
    fn check_for_of_destructure(
        &mut self,
        destructure: Option<&[rut_ast::Name]>,
        elem: TypeId,
        sp: rut_lexer::span::Span,
    ) -> TcResult<()> {
        let Some(names) = destructure else {
            return Ok(());
        };
        let TyKind::Data { fields } = self.ctx.types.kind(elem).clone() else {
            self.ctx.err(
                sp,
                format!(
                    "for-of destructuring needs a tuple element — got `{}`",
                    self.ctx.type_name(elem)
                ),
            );
            return Err(());
        };
        if fields.len() != names.len() {
            self.ctx.err(
                sp,
                format!(
                    "the pattern binds {} names but the element tuple has {} fields",
                    names.len(),
                    fields.len()
                ),
            );
            return Err(());
        }
        Ok(())
    }

    pub(crate) fn compile_for_of(
        &mut self,
        var: IdentId,
        is_const: bool,
        destructure: Option<Vec<rut_ast::Name>>,
        iter: ExprRef,
        body: Handle<BlockNode>,
        sp: rut_lexer::span::Span,
    ) -> TcResult<()> {
        let mut it = self.compile_expr(iter, None)?;
        let mut iter_reg = self.last_reg;
        // the law: the iterable never peels — `for (x of opt)` on a
        // `?[T]` demands the assert (`for (x of opt!)`)
        self.demand_assert(it, sp)?;
        // the quiet-audit law: a poison iterable already diagnosed at
        // its own failure — the sequence verdict on `<err>` stays
        // silent (the loop cannot lower; the loop var poisons for the
        // body, its uses read the failed-let silence)
        if self.ctx.ty_is_err(it) {
            return Err(());
        }
        // a map iterable yields the entry pair `(K, V)`: ONE
        // `TableEntries` snapshot into a fresh `[(K, V)]` register, then
        // the ordinary array loop below (puts/removes in the body never
        // touch the snapshot; birth order is the table's).
        if let TyKind::Map { key, val } = *self.ctx.types.kind(it) {
            let elem = self.ctx.mk_tuple(vec![key, val]);
            self.check_for_of_destructure(destructure.as_deref(), elem, sp)?;
            let entries_ty = self.ctx.mk_array(elem);
            let tuple_k = self.konst(ConstVal::TypeId(elem));
            let ty_reg = self.new_reg(TY_U32);
            self.emit(
                Op::Const {
                    dst: ty_reg,
                    k: tuple_k as u32,
                },
                sp.lo,
            );
            let entries = self.new_reg(entries_ty);
            {
                let (argv_off, argc) = self.pool_args(&[ty_reg]);
                self.emit(
                    Op::CallNat {
                        nat: Nat::TableEntries,
                        recv: iter_reg,
                        argv_off,
                        argc,
                        dst: entries,
                    },
                    sp.lo,
                );
            }
            it = entries_ty;
            iter_reg = entries;
        }
        // the builtin sequences (`[T]`, str, bytes) keep their fused
        // loops; a user type iterates through its registered
        // a `[iterable]`-marked member (the designated slot)
        let info = match self.slice_info(it) {
            Some(info) => info,
            None => match self.iterate_impl(it, sp) {
                Some(Ok((src, elem_ty))) => {
                    if std::env::var("RUT_PROBE_BT").is_ok() {
                        eprintln!(
                            "PROBE for-of marked member found, elem={}",
                            self.ctx.type_name(elem_ty)
                        );
                    }
                    self.check_for_of_destructure(destructure.as_deref(), elem_ty, sp)?;
                    return self.compile_for_of_iterate(
                        var,
                        iter_reg,
                        src,
                        elem_ty,
                        is_const,
                        destructure,
                        body,
                        sp,
                    );
                }
                // the marked member exists but refused the crossing —
                // already diagnosed, no "needs a sequence" tail
                Some(Err(())) => return Err(()),
                None => {
                    if std::env::var("RUT_PROBE_BT").is_ok() {
                        eprintln!(
                            "PROBE for-of NO marked member on {}",
                            self.ctx.type_name(it)
                        );
                    }
                    self.ctx.err(sp, format!(
                        "`for (let .. of ..)` needs a sequence — `{}` is not one and marks no `[iterable]` member",
                        self.ctx.type_name(it)
                    ));
                    return Err(());
                }
            },
        };
        let elem_ty = info.elem;
        // the header's tuple pattern binds the element's fields (the
        // same `let` destructuring shape); a plain binder takes the
        // element itself (for a map, the `(K, V)` pair)
        self.check_for_of_destructure(destructure.as_deref(), elem_ty, sp)?;
        let idx = self.new_reg(TY_I32);
        self.emit(Op::ConstRaw { dst: idx, bits: 0 }, sp.lo);
        // the sugar law: the loop var is ONE variable reassigned per
        // iteration. When a closure site captures it, the binding is
        // cell-backed: the hidden cell mints ONCE here (null-seeded —
        // the per-iteration store precedes any read), every iteration
        // stores into it, reads go through the accessor, and captures
        // pool the cell — the fused form behaves exactly like the
        // desugared one. A DESTRUCTURED header binds fresh names per
        // iteration (the `let` shape), so no shared cell applies.
        let mut var_cell: Option<TypeId> = None;
        let mut cell_reg = NOREG;
        if destructure.is_none() && self.captured.contains(&var) {
            let cname = self.ctx.intern(&format!(
                "#cell@{}@{}",
                self.ctx.name(var),
                self.cell_counter
            ));
            self.cell_counter += 1;
            let cty = self.ctx.types.intern(RutType {
                name: cname,
                kind: TyKind::Data {
                    fields: vec![FieldInfo {
                        name: var,
                        ty: elem_ty,
                        vis: FieldVis::Pub,
                    }],
                },
            });
            let crec = self.new_reg(cty);
            let null = self.new_reg(elem_ty);
            self.emit(Op::ConstRaw { dst: null, bits: 0 }, sp.lo);
            {
                let (argv_off, argc) = self.pool_args(&[null]);
                self.emit(
                    Op::MakeRecord {
                        dst: crec,
                        ty: cty,
                        argv_off,
                        argc,
                    },
                    sp.lo,
                );
            }
            var_cell = Some(cty);
            cell_reg = crec;
        }
        // read a source's length once, before the back-edge — the
        // snapshot-iteration law: a growable `[T]`'s body pushes do not
        // extend the walk (`str`/`bytes` are immutable). An `impl Iter`
        // accessor stays inside the loop
        let hoisted_len = if info.snapshot_len() {
            Some(self.emit_slice_len(iter_reg, &info, sp.lo)?)
        } else {
            None
        };
        let l_head = self.new_label();
        let l_body = self.new_label();
        let l_end = self.new_label();
        let l_cont = self.new_label();
        self.bind(l_head);
        self.emit(Op::LoopHead, sp.lo);
        let len_reg = match hoisted_len {
            Some(r) => r,
            None => self.emit_slice_len(iter_reg, &info, sp.lo)?,
        };
        let cond_reg = self.new_reg(TY_BOOL);
        self.emit(cmpop(CmpOp::Lt, PrimTy::I32, cond_reg, idx, len_reg), sp.lo);
        self.br(cond_reg, l_body, l_end);
        self.bind(l_body);
        // var = iter[idx]; the dst register is the loop variable (one reg
        // reused every iteration, overwritten/released by the element op).
        // The shared element yields as-is: a `?T` element
        // (`[?T]` arrays) binds its handle and
        // every use auto-derefs; scalars copy their slot.
        let var_reg = self.emit_slice_get(iter_reg, idx, &info, sp.lo)?;
        let bound = match destructure.as_deref() {
            Some(names) => {
                let TyKind::Data { fields } = self.ctx.types.kind(elem_ty).clone() else {
                    unreachable!("check_for_of_destructure admitted the tuple")
                };
                self.bind_tuple_fields(var_reg, &fields, names, is_const, sp.lo);
                names.len()
            }
            None => {
                match var_cell {
                    Some(cty) => {
                        // the element store: into the shared cell (the
                        // binding's register holds the cell, stable across
                        // iterations). The per-iteration element store is
                        // machinery, never gated by `const`.
                        let repr = self.ctx.types.repr_of(elem_ty);
                        self.emit(
                            Op::SetF {
                                obj: cell_reg,
                                field: 0,
                                val: var_reg,
                                repr,
                            },
                            sp.lo,
                        );
                        self.locals.push(Local {
                            name: var,
                            reg: cell_reg,
                            ty: elem_ty,
                            is_const,
                            origins: Vec::new(),
                            field: NO_FIELD,
                            cell: Some(cty),
                        });
                    }
                    None => {
                        self.locals.push(Local {
                            name: var,
                            reg: var_reg,
                            ty: elem_ty,
                            is_const,
                            origins: Vec::new(),
                            field: NO_FIELD,
                            cell: None,
                        });
                    }
                }
                1
            }
        };
        self.loops.push((l_cont, l_end));
        self.compile_block(body)?;
        self.loops.pop();
        for _ in 0..bound {
            self.locals.pop();
        }
        self.bind(l_cont);
        let one = self.new_reg(TY_I32);
        self.emit(Op::ConstRaw { dst: one, bits: 1 }, sp.lo);
        let next = self.new_reg(TY_I32);
        self.emit(arith(ArithOp::Add, PrimTy::I32, next, idx, one), sp.lo);
        self.emit(
            Op::Mov {
                dst: idx,
                src: next,
            },
            sp.lo,
        );
        self.jmp(l_head);
        self.bind(l_end);
        Ok(())
    }

    /// The receiver's designated `[iterable]` member (v20, the marker's
    /// dispatch): where the weave's `xs.<member>(emit)` binds, and the
    /// element type — read off the MARKED MEMBER's own emit parameter
    /// (`fn(E) -> bool`) under the target substitution. Built-in
    /// sequences never reach here (their fused loops lower first).
    /// LOCAL first — this unit's own struct/enum decls; then the
    /// cross-package inherent rows (the linkable-structs registry):
    /// another module's marked member, a template row whose per-
    /// instantiation bodies live in its owner.
    fn iterate_impl(
        &mut self,
        ty: TypeId,
        sp: rut_lexer::span::Span,
    ) -> Option<Result<(IterSource, TypeId), ()>> {
        if matches!(self.ctx.types.kind(ty), TyKind::IfaceObj { .. }) {
            // trait objects dispatch through their vtable — a concrete
            // iterable is needed at the call site in this build
            return None;
        }
        let iterable_marker = sym::ITERABLE_MARKER;
        // the receiver names the struct: either directly (a plain
        // record) or through its instantiation's decl (`inst_data`)
        let (dname, args): (IdentId, Vec<TypeId>) = match self.ctx.inst_data.get(&ty).cloned() {
            Some((d, a)) => (d, a),
            None => (self.ctx.types.type_at(ty).name, vec![]),
        };
        // LOCAL: the struct's or enum's own marked member (methods attach
        // to the decl — the ordinary inherent machinery)
        let mut locals: Vec<DeclMemberRow> = Vec::new();
        if let Some((n, d)) = self.ctx.datas.iter().find(|(n, _)| *n == dname) {
            locals.push((*n, d.methods.clone(), d.generics.clone()));
        }
        for (n, methods, generics) in locals {
            for (mname, mnode) in &methods {
                let md = mnode.get(self.ctx.ast);
                if md.marker() != Some(iterable_marker) {
                    continue;
                }
                // designated members take the `pub` dial: the weave's
                // `xs.<member>(emit)` binds HERE, at the for-of site —
                // the site's module must see the declaring module
                if let Some(msg) =
                    self.ctx
                        .member_vis_err(n, mnode.span(self.ctx.ast), *mname, md.vis())
                {
                    self.ctx.err(sp, msg);
                    return Some(Err(()));
                }
                let env: Vec<(IdentId, TypeId)> =
                    generics.iter().cloned().zip(args.iter().cloned()).collect();
                let Some(elem) = self.marker_emit_elem(&md.params, &env) else {
                    self.ctx.err(
                        mnode.span(self.ctx.ast),
                        format!(
                            "`[iterable] {}` needs an emit parameter — `fn {}(self, emit: fn(E) -> bool)` (the element type falls out of the marked member's signature)",
                            self.ctx.name(*mname),
                            self.ctx.name(*mname)
                        ),
                    );
                    return None;
                };
                return Some(Ok((
                    IterSource::Local {
                        data: n,
                        method: *mname,
                        env,
                    },
                    elem,
                )));
            }
        }
        self.iterate_impl_extern(ty, dname, args).map(Ok)
    }

    /// The emit parameter's element: the marked member's one non-self
    /// parameter must be `fn(E) -> bool` — `E` resolved under `env`.
    fn marker_emit_elem(
        &mut self,
        params: &[ParamRef],
        env: &[(IdentId, TypeId)],
    ) -> Option<TypeId> {
        for p in params {
            if let Some(t) = self.ctx.param_ty(*p) {
                let ty = self.ctx.resolve_sig_ty(t, env, None);
                if let TyKind::Fn { params: fps, ret } = self.ctx.types.kind(ty).clone() {
                    if fps.len() == 1 && ret == TY_BOOL {
                        return Some(fps[0]);
                    }
                }
                return None;
            }
        }
        None
    }

    /// The cross-package half: another module's marked member on a used
    /// struct — a TEMPLATE inherent row (the receiver instantiates the
    /// row's target), the element read off the placeholder emit
    /// parameter under the struct substitution, the mint owner the row's
    /// exporter. The concrete member body need not exist here at all:
    /// the weave lowers to the mirror request and link binds the
    /// owner's compiled body.
    fn iterate_impl_extern(
        &mut self,
        ty: TypeId,
        dname: IdentId,
        args: Vec<TypeId>,
    ) -> Option<(IterSource, TypeId)> {
        let rows = self.ctx.extern_inherents.clone();
        for row in rows.iter() {
            let hits_template = self
                .ctx
                .extern_generics
                .get(&dname)
                .is_some_and(|g| g.template == row.target);
            if !hits_template && row.target != ty {
                continue;
            }
            for m in row.methods.iter() {
                if m.marker != rut_core::binary::MARKER_ITERABLE {
                    continue;
                }
                let _ = m;
                // the element: the emit parameter's `#leaf` re-spelled
                // under the target substitution (the row's signatures
                // spell the template's `#<param>` placeholders)
                let subst: Vec<(IdentId, TypeId)> = match self.ctx.extern_generics.get(&dname) {
                    Some(g) => g.params.iter().cloned().zip(args.iter().cloned()).collect(),
                    None => vec![],
                };
                let Some(elem) = self.extern_marker_emit_elem(m.params.first().copied(), &subst)
                else {
                    continue;
                };
                let owner = self.ctx.owner_of_data(dname);
                let method = m.name;
                return Some((
                    IterSource::Extern {
                        data: dname,
                        method,
                        subst,
                        owner,
                        concrete: ty,
                    },
                    elem,
                ));
            }
        }
        None
    }

    /// The extern row's emit-parameter element: the placeholder fn row
    /// (`fn(#E) -> bool`) resolves its leaf text through the target
    /// substitution — the leaf spells the parameter, the substitution
    /// keys the bare name.
    fn extern_marker_emit_elem(
        &mut self,
        param: Option<TypeId>,
        subst: &[(IdentId, TypeId)],
    ) -> Option<TypeId> {
        let p = param?;
        let TyKind::Fn { params: fps, ret } = self.ctx.types.kind(p).clone() else {
            return None;
        };
        if fps.len() != 1 || ret != TY_BOOL {
            return None;
        }
        let leaf = self.ctx.type_name(fps[0]).to_string();
        let bare = leaf.trim_start_matches('#');
        let bid = self.ctx.lookup_name(bare);
        if let Some((_, t)) = bid.and_then(|b| subst.iter().find(|(n, _)| *n == b)) {
            return Some(*t);
        }
        // a CONCRETE element (a non-generic row): the leaf is the
        // element's own spelling
        bid.and_then(|b| self.ctx.types.dense_id_of_name(b))
    }

    /// `for (v of xs)` over a user iterable — desugars to
    /// `xs.iterate(emit)` on the registered impl, where `emit` is a
    /// synthetic closure carrying the loop body: `break` returns `false`,
    /// `continue` and the fall-through return `true`.
    ///
    /// The capture law: plain captures copy their slot (ref-headed
    /// handles share the cell, primitives copy); a PROMOTED capture
    /// (captured ∧ reassigned) pools the binding's hidden cell instead,
    /// so both frames stay linked. The loop var itself, when captured,
    /// is ONE variable reassigned per iteration (the sugar law): the
    /// outer frame mints its shared cell, the emit closure binds it
    /// cell-backed and stores the incoming element at frame entry.
    #[allow(clippy::too_many_arguments)] // the header's shape — binder, source, element, const
    fn compile_for_of_iterate(
        &mut self,
        var: IdentId,
        rreg: u16,
        src: IterSource,
        elem_ty: TypeId,
        is_const: bool,
        destructure: Option<Vec<rut_ast::Name>>,
        body: Handle<BlockNode>,
        sp: rut_lexer::span::Span,
    ) -> TcResult<()> {
        // captures: the body's enclosing locals; the capture inherits
        // the binding's const flag (the capture law's bookkeeping)
        let mut referenced = Vec::new();
        self.scan_names_expr(ExprRef::Block(body), &mut referenced);
        // every destructured name is a pattern binding, never a capture:
        // a same-named enclosing local must not shadow the field (the
        // header's first name is also `var`)
        let destructured: Vec<IdentId> = destructure
            .iter()
            .flatten()
            .map(|name| name.ident)
            .collect();
        let mut caps: Vec<Capture> = Vec::new();
        let mut cap_regs: Vec<u16> = Vec::new();
        for n in referenced {
            if n == var || destructured.contains(&n) {
                continue;
            }
            if let Some(l) = self.lookup(n).cloned() {
                if l.cell.is_some() {
                    // promoted: pool the SHARED CELL (not the value) —
                    // reads and writes on either side route through it
                    caps.push(Capture {
                        name: n,
                        ty: l.ty,
                        is_const: l.is_const,
                        cell: l.cell,
                        origins: l.origins.clone(),
                    });
                    cap_regs.push(l.reg);
                } else {
                    // copy the CURRENT value into a capture register
                    // (the immediate-slot copy: primitives copy, ref
                    // handles share their cell)
                    let cap_reg = self.read_local(&l, sp.lo);
                    caps.push(Capture {
                        name: n,
                        ty: l.ty,
                        is_const: l.is_const,
                        cell: None,
                        origins: l.origins.clone(),
                    });
                    cap_regs.push(cap_reg);
                }
            }
        }
        // the loop var captured: mint its shared cell in THIS frame
        // (null-seeded — the emit closure stores the element before the
        // body can ever read it), and pool it as the emit closure's
        // first capture
        let mut var_cell: Option<TypeId> = None;
        let mut var_cell_reg: Option<u16> = None;
        if destructure.is_none() && self.captured.contains(&var) {
            let cname = self.ctx.intern(&format!(
                "#cell@{}@{}",
                self.ctx.name(var),
                self.cell_counter
            ));
            self.cell_counter += 1;
            let cty = self.ctx.types.intern(RutType {
                name: cname,
                kind: TyKind::Data {
                    fields: vec![FieldInfo {
                        name: var,
                        ty: elem_ty,
                        vis: FieldVis::Pub,
                    }],
                },
            });
            let crec = self.new_reg(cty);
            let null = self.new_reg(elem_ty);
            self.emit(Op::ConstRaw { dst: null, bits: 0 }, sp.lo);
            {
                let (argv_off, argc) = self.pool_args(&[null]);
                self.emit(
                    Op::MakeRecord {
                        dst: crec,
                        ty: cty,
                        argv_off,
                        argc,
                    },
                    sp.lo,
                );
            }
            var_cell = Some(cty);
            var_cell_reg = Some(crec);
        }
        let emit = crate::check::Inst {
            key: crate::check::FnKey::ForOfEmit { body, var },
            subst: self.subst.clone(),
            iface_origins: vec![],
        };
        let fid = self.ctx.ensure_inst(emit);
        // the sig keys by the instantiation's fid: one loop body may
        // compile under several enclosing generic substitutions (the
        // reseeded multi-seed shape), each with its own element typing
        self.ctx.for_of_sigs.insert(
            fid,
            (elem_ty, caps.clone(), var_cell, is_const, destructure),
        );
        // the surface fn type spells the element parameter only — the
        // capture tail (and a promoted loop var's cell) is ABI
        let fty = self.ctx.mk_fn_ty(vec![elem_ty], TY_BOOL);
        let clo = self.new_reg(fty);
        {
            let mut argv: Vec<u16> = var_cell_reg.into_iter().collect();
            argv.extend(cap_regs.iter().copied());
            let (argv_off, argc) = self.pool_args(&argv);
            self.emit(
                Op::MakeClosure {
                    dst: clo,
                    func: fid,
                    argv_off,
                    argc,
                },
                sp.lo,
            );
        }
        // `xs.iterate(emit)` — the impl's method, statically bound to
        // this impl (nominal registry); a cross-package row binds the
        // mirror stub instead — the owner mints the template impl at
        // the concrete target and compiles the body (link canonicalizes
        // the ledger keys, the call lands on the owner's fn)
        let mfid = match src {
            // the marked member IS an inherent method: the ordinary
            // struct-method key (the same one a plain `xs.<member>(..)`
            // call binds), monomorphized under the target substitution
            IterSource::Local { data, method, env } => self.ctx.ensure_inst(crate::check::Inst {
                key: crate::check::FnKey::Method { data, name: method },
                subst: env,
                iface_origins: vec![],
            }),
            IterSource::Extern {
                data,
                method,
                subst,
                owner,
                concrete,
            } => {
                // the mirror claims under the struct decl + method +
                // substitution: the OWNER's compiled bodies ledger under
                // that key, so link binds the call to the real body —
                // and `mirror_inst` files the owner-side body request
                // itself (the concrete instantiation is what the owner
                // mints at).
                let _ = (owner, concrete);
                self.ctx.mirror_inst(crate::check::Inst {
                    key: crate::check::FnKey::Method { data, name: method },
                    subst,
                    iface_origins: vec![],
                })
            }
        };
        {
            let (argv_off, argc) = self.pool_recv_args(rreg, &[clo]);
            self.emit(
                Op::CallM {
                    func: mfid,
                    argv_off,
                    argc,
                    dst: NOREG,
                },
                sp.lo,
            );
        }
        if std::env::var("RUT_PROBE_BT").is_ok() {
            eprintln!("PROBE for-of iterate call emitted: mfid={mfid} recv_reg={rreg}");
        }
        Ok(())
    }

    // ---- `when` ----

    pub(crate) fn compile_when(
        &mut self,
        scrut: ExprRef,
        arms: &[Handle<WhenArmNode>],
        expected: Option<TypeId>,
        sp: rut_lexer::span::Span,
        // the statement form: the all-arms-terminate verdict is written
        // into the definite-return flag when this call returns (the
        // expression form never touches the flag)
        as_stmt: bool,
    ) -> TcResult<TypeId> {
        let st = self.compile_expr(scrut, None)?;
        let scrut_reg = self.last_reg;
        // arm type unification (statement-when: nil). The hint scans
        // for the first arm that SPELLS a value (a literal, a block
        // tail): an unhintable first arm (a call, a path) no longer
        // demotes the whole when to nil.
        let result_ty = if let Some(e) = expected {
            e
        } else {
            let mut t = TY_NIL;
            for a in arms {
                t = self.expr_type_hint(a.get(self.ctx.ast).body);
                if t != TY_NIL {
                    break;
                }
            }
            t
        };
        let result_reg = if result_ty != TY_NIL {
            Some(self.new_reg(result_ty))
        } else {
            None
        };
        let l_end = self.new_label();
        // exhaustiveness + duplicates — enforced BEFORE the arms run, so
        // the verdict below may assume every path enters some arm
        self.check_when_exhaustive(st, arms, sp)?;
        // definite-return: conservative AND over the arms — one
        // fall-through arm leaves the when's end reachable
        let mut all_terminate = !arms.is_empty();
        for arm in arms {
            let arm = *arm;
            let (pats, body) = {
                let n = arm.get(self.ctx.ast);
                (n.pats.clone(), n.body)
            };
            let l_arm = self.new_label();
            let l_next_arm = self.new_label();
            // alternatives chain within the arm: `1, 2, 3 -> ..`
            for (pi, p) in pats.iter().enumerate() {
                let matched = self.compile_pattern_test(*p, st, scrut_reg, sp)?;
                let last = pi == pats.len() - 1;
                if last {
                    self.br(matched, l_arm, l_next_arm);
                } else {
                    let l_next_pat = self.new_label();
                    self.br(matched, l_arm, l_next_pat);
                    self.bind(l_next_pat);
                }
            }
            self.bind(l_arm);
            // per-arm snapshot/clear: the body's verdict is its own
            let arm_saved = self.terminated;
            self.terminated = false;
            // arms compile uniformly through the expression funnel —
            // block arms are value blocks now (compile_expr's Block arm
            // → compile_block_value); a nil-context block still compiles
            // as statements
            let bt = self.compile_expr(
                body,
                if result_ty != TY_NIL {
                    Some(result_ty)
                } else {
                    None
                },
            )?;
            all_terminate &= self.terminated;
            self.terminated = arm_saved;
            if result_ty != TY_NIL {
                // the quiet-audit law: a poison arm or result type
                // already diagnosed at its own failure — the agreement
                // verdict against `<err>` stays silent
                if bt != result_ty && !self.ctx.ty_is_err(bt) && !self.ctx.ty_is_err(result_ty) {
                    self.ctx.err(
                        body.span(self.ctx.ast),
                        format!(
                            "`when` arms must agree: `{}` vs `{}`",
                            self.ctx.type_name(result_ty),
                            self.ctx.type_name(bt)
                        ),
                    );
                }
                let rr = result_reg.unwrap();
                if self.ctx.types.is_ref(result_ty) {
                    self.emit(
                        Op::MovRef {
                            dst: rr,
                            src: self.last_reg,
                        },
                        sp.lo,
                    );
                } else {
                    self.emit(
                        Op::Mov {
                            dst: rr,
                            src: self.last_reg,
                        },
                        sp.lo,
                    );
                }
            }
            self.jmp(l_end);
            self.bind(l_next_arm);
        }
        self.bind(l_end);
        if as_stmt {
            // the statement form's verdict: an exhaustive when whose
            // arms all terminate cannot reach its own end
            self.terminated = all_terminate;
        }
        if let Some(rr) = result_reg {
            // the when's value moves into a fresh register so the "value in
            // last_reg" convention holds for the ENCLOSING expression
            let out = self.new_reg(result_ty);
            if self.ctx.types.is_ref(result_ty) {
                self.emit(Op::MovRef { dst: out, src: rr }, sp.lo);
            } else {
                self.emit(Op::Mov { dst: out, src: rr }, sp.lo);
            }
            Ok(result_ty)
        } else {
            Ok(TY_NIL)
        }
    }

    pub(crate) fn expr_type_hint(&mut self, node: ExprRef) -> TypeId {
        // best-effort type for when-arm unification without full inference:
        // literals only; otherwise first arm decides later via compile
        match node {
            ExprRef::Lit(lh) => match &lh.get(self.ctx.ast).lit {
                Lit::Int(_, s) => s.map(int_suffix_ty).unwrap_or(TY_I32),
                Lit::Float(_, s) => s.map(float_suffix_ty).unwrap_or(TY_F32),
                Lit::Str(_) | Lit::RawStr(_) => TY_STR,
                Lit::Bool(_) => TY_BOOL,
                Lit::Nil => TY_NIL,
            },
            // a block hints at its tail (the block value law)
            ExprRef::Block(bh) => bh
                .get(self.ctx.ast)
                .tail
                .map_or(TY_NIL, |t| self.expr_type_hint(t)),
            // an if ATOM hints at its then arm's tail (the completing-arm
            // law; the compile-time agreement check does the rest)
            ExprRef::If(ih) => ih
                .get(self.ctx.ast)
                .then
                .get(self.ctx.ast)
                .tail
                .map_or(TY_NIL, |t| self.expr_type_hint(t)),
            ExprRef::Record(sh) => self.resolve_type_now(sh.get(self.ctx.ast).ty),
            _ => TY_NIL,
        }
    }

    pub(crate) fn check_when_exhaustive(
        &mut self,
        scrut_ty: TypeId,
        arms: &[Handle<WhenArmNode>],
        sp: rut_lexer::span::Span,
    ) -> TcResult<()> {
        let mut has_else = false;
        let mut seen: Vec<String> = Vec::new();
        for a in arms {
            for p in a.get(self.ctx.ast).pats.clone() {
                let key = match p {
                    PatRef::Else(_) => {
                        has_else = true;
                        "else".to_string()
                    }
                    PatRef::Lit(lh) => format!("{:?}", lh.get(self.ctx.ast).expr),
                    PatRef::Path(ph) => ph
                        .get(self.ctx.ast)
                        .segs
                        .iter()
                        .map(|s| self.ctx.name(s.name.ident).to_string())
                        .collect::<Vec<_>>()
                        .join("::"),
                    PatRef::Wild(_) => "_".to_string(),
                    PatRef::Error(_) => continue,
                };
                if seen.contains(&key) && key != "else" {
                    self.ctx
                        .err(p.span(self.ctx.ast), format!("duplicate pattern `{key}`"));
                }
                seen.push(key);
            }
        }
        if !has_else {
            // the quiet-audit law: a poison scrutinee already diagnosed
            // at its own failure — every verdict below consults the
            // scrutinee's shape, and all of them stay silent on `<err>`
            if self.ctx.ty_is_err(scrut_ty) {
                return Ok(());
            }
            if let TyKind::Enum { members } = self.ctx.types.kind(scrut_ty).clone() {
                for (m, _v) in &members {
                    let mtext = self.ctx.name(*m);
                    if !seen
                        .iter()
                        .any(|s| s.ends_with(&format!("::{mtext}")) || s == mtext)
                    {
                        self.ctx.err(
                            sp,
                            format!(
                                "`when` over an enum must be exhaustive — `{mtext}` is not covered and there is no `else` arm"
                            ),
                        );
                        return Err(());
                    }
                }
            } else if scrut_ty != TY_BOOL {
                self.ctx.err(
                    sp,
                    format!(
                        "`when` over `{}` needs an `else` arm — only enums are enumerable",
                        self.ctx.type_name(scrut_ty)
                    ),
                );
                return Err(());
            } else {
                // bool: covered iff true and false appear
                if !(seen.contains(&"Bool(true)".to_string())
                    && seen.contains(&"Bool(false)".to_string()))
                {
                    self.ctx
                        .err(sp, "`when` over `bool` must cover `true` and `false`");
                    return Err(());
                }
            }
        }
        Ok(())
    }

    /// Emit the match test for one pattern; returns the bool reg.
    pub(crate) fn compile_pattern_test(
        &mut self,
        p: PatRef,
        scrut_ty: TypeId,
        scrut_reg: u16,
        sp: rut_lexer::span::Span,
    ) -> TcResult<u16> {
        // the quiet-audit law: a poison scrutinee already diagnosed at
        // its own failure — every pattern arm below consults the
        // scrutinee's shape, and all of them stay silent on `<err>`
        // (the test cannot lower; the arm's body never compiles)
        if self.ctx.ty_is_err(scrut_ty) {
            return Err(());
        }
        match p {
            PatRef::Else(_) | PatRef::Wild(_) => {
                let r = self.new_reg(TY_BOOL);
                self.emit(Op::ConstRaw { dst: r, bits: 1 }, sp.lo);
                Ok(r)
            }
            PatRef::Lit(lh) => {
                // the pattern holds a literal expression node
                let lit = match lh.get(self.ctx.ast).expr {
                    ExprRef::Lit(eh) => eh.get(self.ctx.ast).lit.clone(),
                    _ => {
                        self.ctx.err(sp, "pattern literal expected");
                        return Err(());
                    }
                };
                let (_lty, lreg) = self.load_lit(lit, Some(scrut_ty), sp)?;
                let r = self.new_reg(TY_BOOL);
                match self.ctx.types.kind(scrut_ty).clone() {
                    TyKind::Prim(p) => {
                        self.emit(cmpop(CmpOp::Eq, p, r, scrut_reg, lreg), sp.lo);
                    }
                    TyKind::Str => {
                        self.emit(
                            Op::StrCmp {
                                eq: true,
                                dst: r,
                                a: scrut_reg,
                                b: lreg,
                            },
                            sp.lo,
                        );
                    }
                    _ => {
                        self.ctx
                            .err(sp, "this literal pattern cannot match the scrutinee type");
                    }
                }
                Ok(r)
            }
            PatRef::Path(ph) => {
                let segs = &ph.get(self.ctx.ast).segs;
                // enum member
                if segs.len() == 2 {
                    let ename = segs[0].name.ident;
                    let mname = segs[1].name.ident;
                    // a LOCAL enum's decl or a USED enum's binding — the
                    // same members the member-path expression reads; the
                    // local half resolves in the CURRENT module (phase 3),
                    // the own-package import lane between (the target
                    // module's enum, the crossing predicate gating)
                    let enum_hit: Option<(TypeId, Vec<(IdentId, i64)>)> = if let Some(e) =
                        self.ctx.enum_here(ename)
                    {
                        let members: Vec<(IdentId, i64)> = match self.ctx.types.kind(e.ty) {
                            TyKind::Enum { members } => members.clone(),
                            _ => vec![],
                        };
                        Some((e.ty, members))
                    } else if let Some(target) = self.ctx.own_use_target(ename) {
                        match self.ctx.enum_in(&target, ename) {
                            Some(e) => {
                                let from = self.ctx.cur_mod.clone();
                                if !self.ctx.vis_crosses(&from, &target, e.vis) {
                                    self.ctx.err(
                                        sp,
                                        format!(
                                            "`{}::{}` — {}",
                                            target,
                                            self.ctx.name(ename),
                                            self.ctx.vis_hint(ename, &from, &target, e.vis)
                                        ),
                                    );
                                    return Err(());
                                }
                                let members: Vec<(IdentId, i64)> = match self.ctx.types.kind(e.ty) {
                                    TyKind::Enum { members } => members.clone(),
                                    _ => vec![],
                                };
                                Some((e.ty, members))
                            }
                            None => None,
                        }
                    } else {
                        // the per-file key IS the gate
                        self.ctx.extern_enum(ename)
                    };
                    if let Some((ety, members)) = enum_hit {
                        if ety == scrut_ty {
                            let midx = members.iter().position(|&(m, _)| m == mname);
                            match midx {
                                Some(i) => {
                                    let mreg = self.new_reg(scrut_ty);
                                    self.emit(
                                        Op::EnumNew {
                                            dst: mreg,
                                            ty: scrut_ty,
                                            member: i as u32,
                                        },
                                        sp.lo,
                                    );
                                    let r = self.new_reg(TY_BOOL);
                                    self.emit(
                                        Op::RefEq {
                                            eq: true,
                                            dst: r,
                                            a: scrut_reg,
                                            b: mreg,
                                        },
                                        sp.lo,
                                    );
                                    return Ok(r);
                                }
                                None => {
                                    self.ctx.err(
                                        sp,
                                        format!(
                                            "`{}` is not a member of {}",
                                            self.ctx.name(mname),
                                            self.ctx.name(ename)
                                        ),
                                    );
                                }
                            }
                        } else {
                            self.ctx.err(
                                sp,
                                format!(
                                    "`when` pattern `{}` does not match the scrutinee type `{}`",
                                    self.ctx.name(ename),
                                    self.ctx.type_name(scrut_ty)
                                ),
                            );
                        }
                    }
                }
                if segs.len() == 1 {
                    // bare member of the scrutinee's own enum
                    if let TyKind::Enum { members } = self.ctx.types.kind(scrut_ty).clone() {
                        let mname = segs[0].name.ident;
                        if let Some(i) = members.iter().position(|(m, _)| *m == mname) {
                            let mreg = self.new_reg(scrut_ty);
                            self.emit(
                                Op::EnumNew {
                                    dst: mreg,
                                    ty: scrut_ty,
                                    member: i as u32,
                                },
                                sp.lo,
                            );
                            let r = self.new_reg(TY_BOOL);
                            self.emit(
                                Op::RefEq {
                                    eq: true,
                                    dst: r,
                                    a: scrut_reg,
                                    b: mreg,
                                },
                                sp.lo,
                            );
                            return Ok(r);
                        }
                    }
                    self.ctx.err(sp, "unknown pattern");
                }
                self.ctx.err(
                    sp,
                    "patterns in this build: enum members, literals, and `else`",
                );
                Err(())
            }
            PatRef::Error(_) => {
                // a broken tree never lowers — the compile lanes refuse
                // on !ast.is_clean() first; unreachable in practice
                self.ctx.err(sp, "malformed pattern");
                Err(())
            }
        }
    }
}
