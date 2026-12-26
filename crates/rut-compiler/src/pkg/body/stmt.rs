//! The statement dispatch: `compile_stmt` — its arms lower
//! each statement form in place (`block`, `loop` and `when`
//! own the forms they name).

use super::*;
use crate::pkg::state::TcResult;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    // ---- statements ----

    pub(crate) fn compile_stmt(&mut self, node: StmtRef) -> TcResult<()> {
        let sp = self.at_any(node.any());
        self.flow.set_span(sp);
        match node {
            StmtRef::Let(h) => self.compile_let(h, sp),
            StmtRef::If(h) => self.compile_if_stmt(h),
            StmtRef::While(h) => self.compile_while(h, sp),
            StmtRef::ForOf(h) => {
                let ForOfNode {
                    var,
                    is_const,
                    destructure,
                    iter,
                    body,
                    ..
                } = h.get(self.ast()).clone();
                let var_sp = var;
                // loops never terminate (see `While`)
                let saved = self.flow.terminated();
                self.flow.set_terminated(false);
                let r = self.compile_for_of(var_sp, is_const, destructure, iter, body, sp);
                self.flow.set_terminated(saved);
                r
            }
            StmtRef::ForC(h) => self.compile_for_c(h, sp),
            StmtRef::Return(h) => self.compile_return(h, sp),
            StmtRef::When(h) => {
                let (scrut, arms) = {
                    let n = h.get(self.ast());
                    (n.scrut, n.arms.clone())
                };
                // definite-return: an exhaustive `when` (exhaustiveness
                // was enforced inside compile_when before the arms ran)
                // terminates iff every arm does. compile_when writes the
                // all-arms verdict into the flag on the statement form;
                // the entry flag ORs back in for dead code.
                let saved = self.flow.terminated();
                self.flow.set_terminated(false);
                self.compile_when(scrut, &arms, None, sp, true)?;
                self.flow.or_terminated(saved);
                Ok(())
            }
            StmtRef::Break(_) => {
                let Some((_, brk)) = self.flow.loop_labels() else {
                    self.build.err(sp, "`break` outside a loop");
                    return Ok(());
                };
                self.jmp(brk);
                // REAL loop control: the jump leaves this statement —
                // control re-enters at the loop's break label, never here
                self.flow.set_terminated(true);
                Ok(())
            }
            StmtRef::Continue(_) => {
                let Some((cont, _)) = self.flow.loop_labels() else {
                    self.build.err(sp, "`continue` outside a loop");
                    return Ok(());
                };
                self.jmp(cont);
                self.flow.set_terminated(true);
                Ok(())
            }
            StmtRef::Expr(e) => {
                self.compile_expr(e, None)?;
                Ok(())
            }
            StmtRef::Error(_) => {
                // a broken tree never lowers — the compile lanes refuse
                // on !ast.is_clean() first; unreachable in practice
                self.build.err(sp, "malformed statement");
                Err(())
            }
        }
    }

    /// The `let` binding: the initializer's origins, and the one-name /
    /// tuple-destructure split under the sharing law.
    fn compile_let(&mut self, h: Handle<LetStmtNode>, sp: ModuleFileSpan) -> TcResult<()> {
        let LetStmtNode {
            is_const,
            name,
            destructure,
            ty,
            init,
            ..
        } = h.get(self.ast()).clone();
        let name_sp = name;
        let name = name.ident;
        let ty_node = ty; // the annotation node (shadowed below)
        let expected = ty.map(|t| self.resolve_type_now(t));
        let t = self.compile_expr(init, expected)?;
        if let Some(e) = expected {
            if !self.widens_val(init, t, e) {
                self.build.err(
                    sp,
                    format!(
                        "let `{}` is `{}` but the initializer is `{}`",
                        self.spelling(name_sp),
                        self.types.name(e),
                        self.types.name(t)
                    ),
                );
            }
        }
        let mut ty = expected.unwrap_or(t);
        // origin counting: a trait-typed binding
        // remembers its concrete origins — a widening let names
        // the origin; a copy of another trait-typed binding takes
        // its origins; anything else stays unknown (vtable)
        let mut origins: Vec<TypeId> = Vec::new();
        if matches!(self.types.table().kind(ty), TyKind::IfaceObj { .. }) {
            origins = if t != ty && !matches!(self.types.table().kind(t), TyKind::IfaceObj { .. }) {
                // a widening let: the initializer's concrete type
                // is the single origin
                vec![t]
            } else if let ExprRef::Path(ph) = init {
                let segs = &ph.get(self.ast()).segs;
                if segs.len() == 1 {
                    self.fn_scope.origins_of(segs[0].name.ident)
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
                let reg = self.code.last_reg();
                self.bind_local(self.ir_name(name_sp), reg, ty, is_const, origins, sp);
                // union provenance (native-fastpath
                // phase 1): an annotation spelling a union-bounded
                // generic carries it; a copy takes its
                // initializer's; anything else clears
                if let Some(tn) = ty_node {
                    self.env
                        .note_union_binding(self.pkg_scope, self.module(), name, Some(tn));
                } else {
                    let copied = match init {
                        ExprRef::Path(ph) if ph.get(self.ast()).segs.len() == 1 => {
                            self.env.union_sym(ph.get(self.ast()).segs[0].name.ident)
                        }
                        _ => self.union_provenance(init).map(|(g, _)| g),
                    };
                    match copied {
                        Some(g) => {
                            self.env.set_union_sym(name, Some(g));
                        }
                        None => {
                            self.env.set_union_sym(name, None);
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
                if self.types.is_err(ty) {
                    ty = t;
                }
                let TyKind::Struct { fields } = self.types.table().kind(ty).clone() else {
                    self.build.err(
                        sp,
                        format!(
                            "destructuring needs a tuple — got `{}`",
                            self.types.name(ty)
                        ),
                    );
                    return Err(());
                };
                if fields.len() != names.len() {
                    self.build.err(
                        sp,
                        format!(
                            "the pattern binds {} names but the tuple has {} fields",
                            names.len(),
                            fields.len()
                        ),
                    );
                    return Err(());
                }
                let tuple_reg = self.code.last_reg();
                self.bind_tuple_fields(tuple_reg, &fields, &names, is_const, sp);
            }
        }
        Ok(())
    }

    /// The `if` statement: the folded-constant shortcut, then both
    /// branches under the definite-return law.
    fn compile_if_stmt(&mut self, h: Handle<IfNode>) -> TcResult<()> {
        let IfNode {
            cond, then, els, ..
        } = h.get(self.ast()).clone();
        // definite-return: the if terminates iff BOTH arms do —
        // a missing `else` leaves the condition-false path open.
        // Per-arm snapshot/clear: each arm's verdict is read off
        // its own compile, then combined; the entry flag (dead
        // code after a previous terminator) ORs back in.
        let saved = self.flow.terminated();
        self.flow.set_terminated(false);
        self.compile_expr(cond, Some(TY_BOOL))?;
        let cond_reg = self.code.last_reg();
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
                term = self.flow.terminated();
            } else if let Some(e) = els {
                match e {
                    ElseBranch::If(ih) => self.compile_stmt(StmtRef::If(ih))?,
                    ElseBranch::Block(b) => self.compile_block(b)?,
                }
                term = self.flow.terminated();
            }
            self.flow.set_terminated(saved || term);
            return Ok(());
        }
        let l_then = self.new_label();
        let l_end = self.new_label();
        let has_else = els.is_some();
        let else_label = if has_else { self.new_label() } else { l_end };
        self.br(cond_reg, l_then, else_label);
        self.bind(l_then);
        self.compile_block(then)?;
        let then_term = self.flow.terminated();
        self.flow.set_terminated(false);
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
            else_term = self.flow.terminated();
        }
        self.flow.set_terminated(saved || (then_term && else_term));
        self.bind(l_end);
        Ok(())
    }

    /// The `return` statement: the inliner's jump, or the plain ABI ret
    /// (the parked-stack law: an async body's return is the plain ret —
    /// its answer IS the function's, the future settles on it).
    fn compile_return(&mut self, h: Handle<ReturnNode>, sp: ModuleFileSpan) -> TcResult<()> {
        let value = h.get(self.ast()).value;
        // every return shape below ends this statement — the
        // inlined-method jump, the plain ABI ret
        self.flow.set_terminated(true);
        // inlined method body: `return` targets the inliner's result
        if let Some((dst, l_end)) = self.splice.ret_target() {
            if let Some(v) = value {
                let t = self.compile_expr(v, Some(self.env.ret_ty()))?;
                if !self.widens_val(v, t, self.env.ret_ty()) {
                    self.build.err(
                        sp,
                        format!(
                            "return type mismatch: `{}` ({:?}) expected, `{}` ({:?}) returned",
                            self.types.name(self.env.ret_ty()),
                            self.env.ret_ty(),
                            self.types.name(t),
                            t
                        ),
                    );
                }
                let src = self.code.last_reg();
                if self.types.table().is_ref(self.env.ret_ty()) {
                    self.emit(Op::MovRef { dst, src }, sp);
                } else {
                    self.emit(Op::Mov { dst, src }, sp);
                }
            }
            self.jmp(l_end);
            return Ok(());
        }
        match value {
            Some(v) => {
                let t = self.compile_expr(v, Some(self.env.ret_ty()))?;
                if self.env.block_infer() {
                    // the async block's infer pass (v20): the
                    // found type is RECORDED (the call site
                    // unifies it into the answer and re-compiles);
                    // the final pass checks as usual
                    self.env.note_block_founded(t);
                } else if !self.widens_val(v, t, self.env.ret_ty()) {
                    self.build.err(
                        sp,
                        format!(
                            "return type mismatch: `{}` ({:?}) expected, `{}` ({:?}) returned",
                            self.types.name(self.env.ret_ty()),
                            self.env.ret_ty(),
                            self.types.name(t),
                            t
                        ),
                    );
                }
                self.emit(
                    Op::Ret {
                        val: Some(self.code.last_reg()),
                    },
                    sp,
                );
            }
            None => {
                // the quiet-audit law: a poison return type
                // already diagnosed at its resolution — the
                // missing-value verdict against `<err>` stays
                // silent
                if self.env.ret_ty() != TY_NIL && !self.types.is_err(self.env.ret_ty()) {
                    self.build.err(sp, "missing return value");
                }
                self.emit(Op::Ret { val: None }, sp);
            }
        }
        Ok(())
    }
}
