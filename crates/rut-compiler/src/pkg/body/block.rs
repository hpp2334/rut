//! Blocks and their values: scoped statements under the tail law, the if forms, tuple-field binding, and the fn-body tail as the implicit return.

use super::*;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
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
        self.flow.set_span(self.at(h));
        let (stmts, tail) = {
            let n = h.get(self.ast());
            (n.stmts.clone(), n.tail)
        };
        // a trailing `if` STATEMENT with an else is tail position too
        let if_tail = tail.is_none()
            && stmts
                .last()
                .is_some_and(|s| matches!(s, StmtRef::If(ih) if ih.get(self.ast()).els.is_some()));
        let split = if if_tail {
            stmts.len() - 1
        } else {
            stmts.len()
        };
        let base = self.fn_scope.mark();
        // sibling recovery: a failing statement reports its site(s), its
        // partial scope rolls back, and the walk continues — the NEXT
        // statement is an independent site and reports too. Each site
        // prints exactly once and the block still fails (Err below), so
        // the unit is rejected as before. A failed `let`'s names poison
        // for the block's remainder: uses of them fail silently — the
        // real cause is already on the diag list, never a misleading
        // unknown.
        let mut stmt_failed = false;
        let mut poisoned_here: Vec<rut_ir::IdentId> = Vec::new();
        for s in &stmts[..split] {
            let mark = self.fn_scope.mark();
            let saved_term = self.flow.terminated();
            if self.compile_stmt(*s).is_err() {
                stmt_failed = true;
                self.fn_scope.unwind(mark);
                self.flow.set_terminated(saved_term);
                self.poison_let_names(*s, &mut poisoned_here);
            }
        }
        if stmt_failed {
            self.fn_scope.unwind(base);
            self.unpoison(&poisoned_here);
            return Err(());
        }
        for name in &poisoned_here {
            self.fn_scope.unpoison(*name);
        }
        let produced = if let Some(e) = tail {
            let t = self.compile_expr(e, expected)?;
            Some((Some(t), self.code.last_reg()))
        } else if if_tail {
            let StmtRef::If(ih) = stmts[stmts.len() - 1] else {
                unreachable!("the tail-if shape was checked")
            };
            let n = ih.get(self.ast());
            let t = self.compile_if_value(StmtRef::If(ih), n.cond, n.then, n.els, expected)?;
            Some((t, self.code.last_reg()))
        } else {
            None
        };
        self.fn_scope.unwind(base);
        match produced {
            None | Some((None, _)) => Ok(None),
            Some((Some(TY_NIL), _)) => Ok(Some(TY_NIL)),
            Some((Some(t), src)) => {
                // the value moves to a fresh register so the "value in
                // last_reg" convention survives the scope pop (the tail
                // may have read a binding whose slot this block owns)
                let out = self.new_reg(t);
                self.mov_slot(out, src, t, self.flow.span());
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
        let sp = self.at_any(node.any());
        // definite-return: the if terminates iff BOTH arms do (the
        // statement form's law, per-arm snapshot/clear)
        let saved = self.flow.terminated();
        self.flow.set_terminated(false);
        self.compile_expr(cond, Some(TY_BOOL))?;
        let cond_reg = self.code.last_reg();
        // the folded law (see compile_stmt's if): a constant condition
        // selects its arm at compile time — the live arm is the value
        // and the verdict, no branch emitted
        if let Some(bits) = self.folded_cond(cond_reg) {
            let (value, term) = if bits != 0 {
                let t = self.compile_block_value(then, expected)?;
                (t, self.flow.terminated())
            } else {
                match els {
                    ElseBranch::Block(b) => {
                        let t = self.compile_block_value(b, expected)?;
                        (t, self.flow.terminated())
                    }
                    ElseBranch::If(h) => {
                        let n = h.get(self.ast());
                        let t =
                            self.compile_if_value(StmtRef::If(h), n.cond, n.then, n.els, expected)?;
                        (t, self.flow.terminated())
                    }
                }
            };
            self.flow.set_terminated(saved || term);
            return Ok(value);
        }
        let l_then = self.new_label();
        let l_else = self.new_label();
        let l_end = self.new_label();
        self.br(cond_reg, l_then, l_else);
        self.bind(l_then);
        self.flow.set_terminated(false);
        let t1 = self.compile_block_value(then, expected)?;
        let r1 = self.code.last_reg();
        let then_term = self.flow.terminated();
        self.flow.set_terminated(false);
        // spill the then-value into the shared out slot before the
        // jump (only a COMPLETING arm leaves a value to merge)
        let out = match t1 {
            Some(t) if t != TY_NIL => {
                let o = self.new_reg(t);
                self.mov_slot(o, r1, t, sp);
                Some(o)
            }
            _ => None,
        };
        self.jmp(l_end);
        self.bind(l_else);
        let (t2, r2) = match els {
            ElseBranch::Block(b) => (self.compile_block_value(b, expected)?, self.code.last_reg()),
            // an else-if chain: the nested if STATEMENT is the value
            ElseBranch::If(h) => {
                let n = h.get(self.ast());
                let t = self.compile_if_value(StmtRef::If(h), n.cond, n.then, n.els, expected)?;
                (t, self.code.last_reg())
            }
        };
        let else_term = self.flow.terminated();
        self.flow.set_terminated(saved || (then_term && else_term));
        // the merged value: producing arms agree on the type (nil arms
        // produce the nil value); a terminating arm contributes nothing
        let mut value: Option<TypeId> = None;
        match (t1, t2) {
            (Some(a), Some(b)) => {
                // the quiet-audit law: a poison arm type already
                // diagnosed at its own failure — the agreement verdict
                // against `<err>` would read as a false second error; a
                // placeholder side defers to the instantiating compile
                if a != b
                    && !self.types.is_err(a)
                    && !self.types.is_err(b)
                    && !self.placeholder_mentions(a)
                    && !self.placeholder_mentions(b)
                {
                    let sp = match els {
                        ElseBranch::Block(b) => self.at(b),
                        ElseBranch::If(h) => self.at(h),
                    };
                    self.build.err(
                        sp,
                        format!(
                            "`if` arms must agree: `{}` vs `{}`",
                            self.types.name(a),
                            self.types.name(b)
                        ),
                    );
                }
                if a != TY_NIL {
                    if let Some(o) = out {
                        if a == b {
                            self.mov_slot(o, r2, b, sp);
                        }
                        // the if's value is the shared out slot
                        // (compile_when's "value in last_reg" convention)
                        self.code.set_last_reg(o);
                    }
                }
                value = Some(a);
            }
            (Some(a), None) => {
                // the else arm diverges — the then-value is the merge's
                // value (its spill already happened before the jump)
                if a != TY_NIL {
                    if let Some(o) = out {
                        self.code.set_last_reg(o);
                    }
                }
                value = Some(a);
            }
            (None, Some(b)) => {
                // the then arm diverges — the else-value is the merge's
                if b != TY_NIL {
                    let o = self.new_reg(b);
                    self.mov_slot(o, r2, b, sp);
                    self.code.set_last_reg(o);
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
    /// `self.flow.terminated()` is never WRITTEN (the expression form is not a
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
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        self.compile_expr(cond, Some(TY_BOOL))?;
        let cond_reg = self.code.last_reg();
        // the folded law (see compile_stmt's if): a constant condition
        // selects its arm at compile time. The expression form never
        // writes the definite-return flag — the entry value restores
        // after the live arm's compile.
        if let Some(bits) = self.folded_cond(cond_reg) {
            let saved = self.flow.terminated();
            self.flow.set_terminated(false);
            let value = if bits != 0 {
                let raw = self.compile_expr(ExprRef::Block(then), expected)?;
                if self.flow.terminated() {
                    None
                } else {
                    Some(raw)
                }
            } else {
                match els {
                    Some(ElseBranch::Block(b)) => {
                        let raw = self.compile_expr(ExprRef::Block(b), expected)?;
                        if self.flow.terminated() {
                            None
                        } else {
                            Some(raw)
                        }
                    }
                    Some(ElseBranch::If(h)) => {
                        let n = h.get(self.ast());
                        self.compile_if_expr(n.cond, n.then, n.els, expected, sp)?
                    }
                    None => None,
                }
            };
            self.flow.set_terminated(saved);
            return Ok(value);
        }
        let l_then = self.new_label();
        let l_else = self.new_label();
        let l_end = self.new_label();
        self.br(cond_reg, l_then, l_else);
        self.bind(l_then);
        // per-arm snapshot/clear: the arm's `return` verdict is its own
        let saved = self.flow.terminated();
        self.flow.set_terminated(false);
        let raw1 = self.compile_expr(ExprRef::Block(then), expected)?;
        let r1 = self.code.last_reg();
        let then_term = self.flow.terminated();
        self.flow.set_terminated(false);
        // the then arm: a terminating arm contributes nothing (the `!`
        // coercion); a completing one spills its value into the shared
        // out slot before the jump
        let t1 = if then_term { None } else { Some(raw1) };
        let out = match t1 {
            Some(t) if t != TY_NIL => {
                let o = self.new_reg(t);
                self.mov_slot(o, r1, t, sp);
                Some(o)
            }
            _ => None,
        };
        self.jmp(l_end);
        self.bind(l_else);
        let t2 = match els {
            Some(ElseBranch::Block(b)) => {
                let t = self.compile_expr(ExprRef::Block(b), expected)?;
                let term = self.flow.terminated();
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
                let sp2 = self.at(h);
                let n = h.get(self.ast());
                self.compile_if_expr(n.cond, n.then, n.els, expected, sp2)?
            }
            // no `else`: the implicit else arm is the nil value
            None => Some(TY_NIL),
        };
        self.flow.set_terminated(saved);
        // the else arm's value register (producing cases; the merge only
        // reads it when a value was actually produced)
        let r2 = self.code.last_reg();
        // the merged value: producing arms agree on the type (nil arms
        // produce the nil value); a terminating arm contributes nothing
        let value: Option<TypeId> = match (t1, t2) {
            (Some(a), Some(b)) => {
                // the quiet-audit law (see the statement form): a poison
                // arm type skips the agreement verdict; a placeholder
                // side defers to the instantiating compile
                if a != b
                    && !self.types.is_err(a)
                    && !self.types.is_err(b)
                    && !self.placeholder_mentions(a)
                    && !self.placeholder_mentions(b)
                {
                    let esp = match els {
                        Some(ElseBranch::Block(b)) => self.at(b),
                        Some(ElseBranch::If(h)) => self.at(h),
                        None => sp,
                    };
                    self.build.err(
                        esp,
                        format!(
                            "`if` arms must agree: `{}` vs `{}`",
                            self.types.name(a),
                            self.types.name(b)
                        ),
                    );
                }
                if a != TY_NIL {
                    if let Some(o) = out {
                        if a == b {
                            self.mov_slot(o, r2, b, sp);
                        }
                        // the if's value is the shared out slot
                        // (compile_when's "value in last_reg" convention)
                        self.code.set_last_reg(o);
                    }
                }
                Some(a)
            }
            (Some(a), None) => {
                // the else arm diverges — the then-value is the merge's
                // value (its spill already happened before the jump)
                if a != TY_NIL {
                    if let Some(o) = out {
                        self.code.set_last_reg(o);
                    }
                }
                Some(a)
            }
            (None, Some(b)) => {
                // the then arm diverges — the else-value is the merge's
                if b != TY_NIL {
                    let o = self.new_reg(b);
                    self.mov_slot(o, r2, b, sp);
                    self.code.set_last_reg(o);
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
                let rr = self.code.last_reg();
                let fresh = self.new_reg(t);
                self.mov_slot(fresh, rr, t, sp);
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
            let n = h.get(self.ast());
            (n.stmts.clone(), n.tail)
        };
        let base = self.fn_scope.mark();
        // sibling recovery (see compile_block_value): a failing
        // statement reports and the walk continues with its siblings;
        // a failed `let`'s names poison for the block's remainder
        let mut stmt_failed = false;
        let mut poisoned_here: Vec<rut_ir::IdentId> = Vec::new();
        for s in &stmts {
            let mark = self.fn_scope.mark();
            let saved_term = self.flow.terminated();
            if self.compile_stmt(*s).is_err() {
                stmt_failed = true;
                self.fn_scope.unwind(mark);
                self.flow.set_terminated(saved_term);
                self.poison_let_names(*s, &mut poisoned_here);
            }
        }
        if stmt_failed {
            self.fn_scope.unwind(base);
            self.unpoison(&poisoned_here);
            return Err(());
        }
        for name in &poisoned_here {
            self.fn_scope.unpoison(*name);
        }
        if let Some(e) = tail {
            self.compile_expr(e, None)?;
        }
        self.fn_scope.unwind(base);
        Ok(())
    }

    /// A failed statement's `let` bindings poison for the block's
    /// remainder: the binding never happened, so a later use must not
    /// read as a mysterious unknown — the cause is already on the
    /// diag list. Records every name the statement would have bound.
    fn poison_let_names(&mut self, s: StmtRef, out: &mut Vec<rut_ir::IdentId>) {
        let (name, destructure) = match s {
            StmtRef::Let(h) => {
                let n = h.get(self.ast());
                (n.name.ident, n.destructure.clone())
            }
            _ => return,
        };
        if destructure.is_none() && self.fn_scope.poison(name) {
            out.push(name);
        }
        for n in destructure.into_iter().flatten() {
            if self.fn_scope.poison(n.ident) {
                out.push(n.ident);
            }
        }
    }

    /// Drop this block's poison additions (block scope exits).
    fn unpoison(&mut self, names: &[rut_ir::IdentId]) {
        for name in names {
            self.fn_scope.unpoison(*name);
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
        sp_lo: ModuleFileSpan,
    ) {
        for (i, n) in names.iter().enumerate() {
            let fty = fields[i].ty;
            let reg = self.new_reg(fty);
            self.emit(
                Op::GetF {
                    dst: reg,
                    obj: tuple_reg,
                    field: i as u32,
                    repr: self.types.table().repr_of(fty),
                },
                sp_lo,
            );
            self.bind_local(self.ir_name(*n), reg, fty, is_const, Vec::new(), sp_lo);
            // a fresh binding from a tuple field carries no union
            // provenance
            self.env.set_union_sym(n.ident, None);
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
        let n = body.get(self.ast());
        let (value, sp_lo) = match n.tail {
            Some(e) => (Some(e), self.at_any(e.any())),
            None => match n.stmts.last() {
                Some(s) => (None, self.at_any(s.any())),
                None => (None, self.at(body)),
            },
        };
        if tail_ty == TY_NIL {
            if ret_ty != TY_NIL && !self.types.is_err(ret_ty) {
                // the quiet-audit law: a poison return type already
                // diagnosed at its resolution — the nil-tail verdict
                // against `<err>` would read as a false second error
                self.build.err(
                    sp_lo.range(sp_lo.value.lo, sp_lo.value.lo),
                    format!(
                        "tail type mismatch: `{}` expected, `nil` is the body's tail",
                        self.types.name(ret_ty)
                    ),
                );
            }
            self.flow.set_terminated(true);
            return;
        }
        let ok = match value {
            Some(v) => self.widens_val(v, tail_ty, ret_ty),
            None => self.widens(tail_ty, ret_ty),
        };
        if !ok {
            self.build.err(
                sp_lo.range(sp_lo.value.lo, sp_lo.value.lo),
                format!(
                    "tail type mismatch: `{}` expected, `{}` is the body's tail",
                    self.types.name(ret_ty),
                    self.types.name(tail_ty)
                ),
            );
        }
        self.emit(
            Op::Ret {
                val: Some(self.code.last_reg()),
            },
            sp_lo,
        );
        self.flow.set_terminated(true);
    }
}
