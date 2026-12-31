//! Blocks and their values: scoped statements under the tail law, the if
//! forms, tuple-field binding, the fn-body tail check and the type-level
//! fold query.

use super::*;
use crate::keyed::CallTarget;
use crate::typed::{BinKind, IrNode, Kind};

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// The block's VALUE (Rust-style tail law): statements compile in
    /// scope, then the tail — the explicit tail expression, else a
    /// tail-position `if` statement — with the caller's `expected` hint.
    /// `None`: the block produces no value (no tail, or a tail-position
    /// `if` whose arms all terminate).
    pub(crate) fn compile_block_value(
        &mut self,
        h: Handle<BlockNode>,
        expected: Option<TypeId>,
    ) -> TcResult<Option<TypeId>> {
        if !self.descend() {
            self.ascend();
            return Err(());
        }
        let r = (|| -> TcResult<Option<TypeId>> {
            let m = self.recorder.mark();
            let res = match self.compile_block_value_inner(h, expected) {
                Ok(v) => v,
                Err(e) => {
                    self.recorder.abort(m);
                    return Err(e);
                }
            };
            let ch = self.recorder.peek_children(m);
            let (stmts_ast, tail_ast) = {
                let n = h.get(self.ast());
                (n.stmts.clone(), n.tail)
            };
            let if_tail = tail_ast.is_none()
                && stmts_ast.last().is_some_and(
                    |s| matches!(s, StmtRef::If(ih) if ih.get(self.ast()).els.is_some()),
                );
            let split = if if_tail {
                stmts_ast.len() - 1
            } else {
                stmts_ast.len()
            };
            let stmts = ch[..split].to_vec();
            let (tail, tail_if) = if tail_ast.is_some() {
                (ch.get(split).copied(), None)
            } else if if_tail {
                (None, ch.get(split).copied())
            } else {
                (None, None)
            };
            let ty = self.compile.types.key_of(res.unwrap_or(TY_NIL));
            let kind = crate::typed::Kind::Block {
                value: true,
                stmts,
                tail,
                tail_if,
            };
            self.recorder.node(kind, ty, m, self.at(h));
            Ok(res)
        })();
        self.ascend();
        r
    }

    fn compile_block_value_inner(
        &mut self,
        h: Handle<BlockNode>,
        expected: Option<TypeId>,
    ) -> TcResult<Option<TypeId>> {
        self.flow.set_span(self.at(h));
        let (stmts, tail) = {
            let n = h.get(self.ast());
            (n.stmts.clone(), n.tail)
        };
        let if_tail = tail.is_none()
            && stmts
                .last()
                .is_some_and(|s| matches!(s, StmtRef::If(ih) if ih.get(self.ast()).els.is_some()));
        let split = if if_tail {
            stmts.len() - 1
        } else {
            stmts.len()
        };
        self.with_scope(|this| {
            let mut stmt_failed = false;
            for s in &stmts[..split] {
                let saved_term = this.recorder.terminated();
                if this.compile_stmt(*s).is_err() {
                    stmt_failed = true;
                    this.recorder.set_terminated(saved_term);
                    this.poison_failed_let(*s);
                }
            }
            if stmt_failed {
                return Err(());
            }
            let produced = if let Some(e) = tail {
                let t = this.compile_expr(e, expected)?;
                Some(t)
            } else if if_tail {
                let StmtRef::If(ih) = stmts[stmts.len() - 1] else {
                    unreachable!("the tail-if shape was checked")
                };
                let n = ih.get(this.ast());
                this.compile_if_value(StmtRef::If(ih), n.cond, n.then, n.els, expected)?
            } else {
                None
            };
            match produced {
                None => Ok(None),
                Some(t) => Ok(Some(t)),
            }
        })
    }

    /// The folded condition of a recorded condition node (typeid equality
    /// or the static `is_same_type` call) — `None` when the runtime
    /// compare stays.
    fn folded_cond_of(&self, cond: IrNode) -> Option<u64> {
        match self.recorder.node_kind(cond) {
            Kind::Call { call } => match &call.target {
                CallTarget::Builtin(op) if op.symbol == rut_ast::sym::IS_SAME_TYPE => {
                    call.facts.folded_bool.map(|b| b as u64)
                }
                _ => None,
            },
            Kind::Binary { op, lhs, rhs } if matches!(op, BinKind::Eq | BinKind::Ne) => {
                let (Kind::Typeid { ty: a }, Kind::Typeid { ty: b }) =
                    (self.recorder.node_kind(*lhs), self.recorder.node_kind(*rhs))
                else {
                    return None;
                };
                let ai = self.compile.types.lookup_key(a)?;
                let bi = self.compile.types.lookup_key(b)?;
                if self.compile.types.is_own_placeholder(ai)
                    || self.compile.types.is_own_placeholder(bi)
                {
                    return None;
                }
                Some(((ai == bi) == (*op == BinKind::Eq)) as u64)
            }
            _ => None,
        }
    }

    fn compile_if_value(
        &mut self,
        node: StmtRef,
        cond: ExprRef,
        then: Handle<BlockNode>,
        els: Option<ElseBranch>,
        expected: Option<TypeId>,
    ) -> TcResult<Option<TypeId>> {
        let m = self.recorder.mark();
        let has_else = els.is_some();
        let res = match self.compile_if_value_inner(node, cond, then, els, expected) {
            Ok(v) => v,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let ch = self.recorder.peek_children(m);
        let cond_node = ch[0];
        let rest = ch[1..].to_vec();
        let kind = crate::typed::Kind::IfStmt {
            cond: cond_node,
            rest,
            has_else,
            value_mode: true,
        };
        let ty = self.compile.types.key_of(res.unwrap_or(TY_NIL));
        self.recorder.node(kind, ty, m, self.at_any(node.any()));
        Ok(res)
    }

    fn compile_if_value_inner(
        &mut self,
        node: StmtRef,
        cond: ExprRef,
        then: Handle<BlockNode>,
        els: Option<ElseBranch>,
        expected: Option<TypeId>,
    ) -> TcResult<Option<TypeId>> {
        let Some(els) = els else {
            self.compile_stmt(node)?;
            return Ok(None);
        };
        if !self.descend() {
            self.ascend();
            return Err(());
        }
        let r = (|| -> TcResult<Option<TypeId>> {
            let _sp = self.at_any(node.any());
            let saved = self.recorder.terminated();
            self.recorder.set_terminated(false);
            let cond_sp = self.at_any(cond.any());
            self.compile_condition(cond, cond_sp)?;
            if let Some(cond_node) = self.recorder.last_child() {
                if let Some(bits) = self.folded_cond_of(cond_node) {
                    let (value, term) = if bits != 0 {
                        let t = self.compile_block_value(then, expected)?;
                        (t, self.recorder.terminated())
                    } else {
                        match els {
                            ElseBranch::Block(b) => {
                                let t = self.compile_block_value(b, expected)?;
                                (t, self.recorder.terminated())
                            }
                            ElseBranch::If(h) => {
                                let n = h.get(self.ast());
                                let t = self.compile_if_value(
                                    StmtRef::If(h),
                                    n.cond,
                                    n.then,
                                    n.els,
                                    expected,
                                )?;
                                (t, self.recorder.terminated())
                            }
                        }
                    };
                    self.recorder.set_terminated(saved || term);
                    return Ok(value);
                }
            }
            self.recorder.set_terminated(false);
            let t1 = self.compile_block_value(then, expected)?;
            let then_term = self.recorder.terminated();
            self.recorder.set_terminated(false);
            let t2 = match els {
                ElseBranch::Block(b) => self.compile_block_value(b, expected)?,
                ElseBranch::If(h) => {
                    let n = h.get(self.ast());
                    self.compile_if_value(StmtRef::If(h), n.cond, n.then, n.els, expected)?
                }
            };
            let else_term = self.recorder.terminated();
            self.recorder
                .set_terminated(saved || (then_term && else_term));
            let mut value: Option<TypeId> = None;
            match (t1, t2) {
                (Some(a), Some(b)) => {
                    if a != b
                        && !self.compile.types.is_err(a)
                        && !self.compile.types.is_err(b)
                        && !self.placeholder_mentions(a)
                        && !self.placeholder_mentions(b)
                    {
                        let esp = match els {
                            ElseBranch::Block(b) => self.at(b),
                            ElseBranch::If(h) => self.at(h),
                        };
                        self.compile.build.err(
                            esp,
                            format!(
                                "`if` arms must agree: `{}` vs `{}`",
                                self.ty_name(a),
                                self.ty_name(b)
                            ),
                        );
                    }
                    value = Some(a);
                }
                (Some(a), None) => {
                    value = Some(a);
                }
                (None, Some(b)) => {
                    value = Some(b);
                }
                (None, None) => {}
            }
            Ok(value)
        })();
        self.ascend();
        r
    }

    pub(crate) fn compile_if_expr(
        &mut self,
        cond: ExprRef,
        then: Handle<BlockNode>,
        els: Option<ElseBranch>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if !self.descend() {
            self.ascend();
            return Err(());
        }
        let r = (|| -> TcResult<Option<TypeId>> {
            let m = self.recorder.mark();
            let has_else = els.is_some();
            let res = match self.compile_if_expr_inner(cond, then, els, expected, sp) {
                Ok(v) => v,
                Err(e) => {
                    self.recorder.abort(m);
                    return Err(e);
                }
            };
            let ch = self.recorder.peek_children(m);
            let kind = crate::typed::Kind::IfExpr {
                cond: ch[0],
                rest: ch[1..].to_vec(),
                has_else,
            };
            let ty = self.compile.types.key_of(res.unwrap_or(TY_NIL));
            self.recorder.node(kind, ty, m, sp);
            Ok(res)
        })();
        self.ascend();
        r
    }

    fn compile_if_expr_inner(
        &mut self,
        cond: ExprRef,
        then: Handle<BlockNode>,
        els: Option<ElseBranch>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        let cond_sp = self.at_any(cond.any());
        self.compile_condition(cond, cond_sp)?;
        if let Some(cond_node) = self.recorder.last_child() {
            if let Some(bits) = self.folded_cond_of(cond_node) {
                let saved = self.recorder.terminated();
                self.recorder.set_terminated(false);
                let value = if bits != 0 {
                    let raw = self.compile_expr(ExprRef::Block(then), expected)?;
                    if self.recorder.terminated() {
                        None
                    } else {
                        Some(raw)
                    }
                } else {
                    match els {
                        Some(ElseBranch::Block(b)) => {
                            let raw = self.compile_expr(ExprRef::Block(b), expected)?;
                            if self.recorder.terminated() {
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
                self.recorder.set_terminated(saved);
                return Ok(value);
            }
        }
        let saved = self.recorder.terminated();
        self.recorder.set_terminated(false);
        let raw1 = self.compile_expr(ExprRef::Block(then), expected)?;
        let then_term = self.recorder.terminated();
        self.recorder.set_terminated(false);
        let t1 = if then_term { None } else { Some(raw1) };
        let t2 = match els {
            Some(ElseBranch::Block(b)) => {
                let t = self.compile_expr(ExprRef::Block(b), expected)?;
                let term = self.recorder.terminated();
                if term {
                    None
                } else {
                    Some(t)
                }
            }
            Some(ElseBranch::If(h)) => {
                let sp2 = self.at(h);
                let n = h.get(self.ast());
                self.compile_if_expr(n.cond, n.then, n.els, expected, sp2)?
            }
            None => Some(TY_NIL),
        };
        self.recorder.set_terminated(saved);
        let value: Option<TypeId> = match (t1, t2) {
            (Some(a), Some(b)) => {
                if a != b
                    && !self.compile.types.is_err(a)
                    && !self.compile.types.is_err(b)
                    && !self.placeholder_mentions(a)
                    && !self.placeholder_mentions(b)
                {
                    let esp = match els {
                        Some(ElseBranch::Block(b)) => self.at(b),
                        Some(ElseBranch::If(h)) => self.at(h),
                        None => sp,
                    };
                    self.compile.build.err(
                        esp,
                        format!(
                            "`if` arms must agree: `{}` vs `{}`",
                            self.ty_name(a),
                            self.ty_name(b)
                        ),
                    );
                }
                Some(a)
            }
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        Ok(value)
    }

    pub(crate) fn compile_block(&mut self, h: Handle<BlockNode>) -> TcResult<()> {
        if !self.descend() {
            self.ascend();
            return Err(());
        }
        let r = (|| -> TcResult<()> {
            let m = self.recorder.mark();
            if let Err(e) = self.compile_block_inner(h) {
                self.recorder.abort(m);
                return Err(e);
            }
            let ch = self.recorder.peek_children(m);
            let (stmts_ast, tail_ast) = {
                let n = h.get(self.ast());
                (n.stmts.clone(), n.tail)
            };
            let n = stmts_ast.len();
            let tail = if tail_ast.is_some() {
                ch.get(n).copied()
            } else {
                None
            };
            let kind = crate::typed::Kind::Block {
                value: false,
                stmts: ch[..n].to_vec(),
                tail,
                tail_if: None,
            };
            let ty = self.compile.types.key_of(TY_NIL);
            self.recorder.node(kind, ty, m, self.at(h));
            Ok(())
        })();
        self.ascend();
        r
    }

    fn compile_block_inner(&mut self, h: Handle<BlockNode>) -> TcResult<()> {
        let (stmts, tail) = {
            let n = h.get(self.ast());
            (n.stmts.clone(), n.tail)
        };
        self.with_scope(|this| {
            let mut stmt_failed = false;
            for s in &stmts {
                let saved_term = this.recorder.terminated();
                if this.compile_stmt(*s).is_err() {
                    stmt_failed = true;
                    this.recorder.set_terminated(saved_term);
                    this.poison_failed_let(*s);
                }
            }
            if stmt_failed {
                return Err(());
            }
            if let Some(e) = tail {
                let t = this.compile_expr(e, None)?;
                this.reject_discarded_future(t, this.at_any(e.any()));
            }
            Ok(())
        })
    }

    /// Poison the declared names of a failed `let` statement in the
    /// current block scope; other statements poison nothing.
    fn poison_failed_let(&mut self, s: StmtRef) {
        let (name, destructure) = match s {
            StmtRef::Let(h) => {
                let n = h.get(self.ast());
                (n.name.ident, n.destructure.clone())
            }
            _ => return,
        };
        if destructure.is_none() {
            self.fn_scope.poison(name);
        }
        for n in destructure.into_iter().flatten() {
            self.fn_scope.poison(n.ident);
        }
    }

    /// The tuple-destructure binder shared by `let (a, b) = ..` and the
    /// for-of header's `for (const (a, b) of ..)`: answers the
    /// `(binding, type)` rows it bound so the caller builds its IR rows.
    pub(crate) fn bind_tuple_fields(
        &mut self,
        fields: &[FieldInfo],
        names: &[rut_ast::Name],
        is_const: bool,
    ) -> Vec<(crate::keyed::BindingId, TypeId)> {
        let mut rows = Vec::with_capacity(names.len());
        for (i, n) in names.iter().enumerate() {
            let fty = fields[i].ty;
            let binding = self.bind_local(self.ir_name(*n), fty, is_const, Vec::new());
            self.env.set_union_sym(n.ident, None);
            rows.push((binding, fty));
        }
        rows
    }

    /// The fn-body (or lambda-body) tail as the IMPLICIT RETURN: the
    /// tail's type is checked against the frame's return type with the
    /// return statement's own widening law; sets `terminated`: the tail
    /// counts as the return for the definite-return law.
    pub(crate) fn check_body_tail(
        &mut self,
        body: Handle<BlockNode>,
        tail_ty: TypeId,
        ret_ty: TypeId,
    ) {
        let n = body.get(self.ast());
        let (value, sp_lo) = match n.tail {
            Some(e) => (Some(e), self.at_any(e.any())),
            None => match n.stmts.last() {
                Some(s) => (None, self.at_any(s.any())),
                None => (None, self.at(body)),
            },
        };
        if tail_ty == TY_NIL {
            if ret_ty != TY_NIL && !self.compile.types.is_err(ret_ty) {
                self.compile.build.err(
                    sp_lo.range(sp_lo.value.lo, sp_lo.value.lo),
                    format!(
                        "tail type mismatch: `{}` expected, `nil` is the body's tail",
                        self.ty_name(ret_ty)
                    ),
                );
            }
            self.recorder.set_terminated(true);
            return;
        }
        let ok = match value {
            Some(v) => self.widens_val(v, tail_ty, ret_ty),
            None => self.widens(tail_ty, ret_ty),
        };
        if !ok {
            let base = format!(
                "tail type mismatch: `{}` expected, `{}` is the body's tail",
                self.ty_name(ret_ty),
                self.ty_name(tail_ty)
            );
            let msg = match self.future_value_hint(tail_ty, ret_ty) {
                Some(hint) => format!("{base} — {hint}"),
                None => base,
            };
            self.compile
                .build
                .err(sp_lo.range(sp_lo.value.lo, sp_lo.value.lo), msg);
        }
        self.recorder.set_terminated(true);
    }
}
