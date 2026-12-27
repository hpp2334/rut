//! The statement dispatch: `compile_stmt` typechecks each statement form
//! in place (`block`, `loop` and `when` own the forms they name).

use super::*;
use crate::pkg::state::TcResult;
use crate::typed::{BinKind, IrNode, Kind};

impl<'a, 'b> FnCompiler<'a, 'b> {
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
                let saved = self.recorder.terminated();
                self.recorder.set_terminated(false);
                let r = self.compile_for_of(var_sp, is_const, destructure, iter, body, sp);
                self.recorder.set_terminated(saved);
                r
            }
            StmtRef::ForC(h) => self.compile_for_c(h, sp),
            StmtRef::Return(h) => self.compile_return(h, sp),
            StmtRef::When(h) => {
                let (scrut, arms) = {
                    let n = h.get(self.ast());
                    (n.scrut, n.arms.clone())
                };
                let saved = self.recorder.terminated();
                self.recorder.set_terminated(false);
                self.compile_when(scrut, &arms, None, sp, true)?;
                self.recorder.or_terminated(saved);
                Ok(())
            }
            StmtRef::Break(_) => {
                if !self.recorder.in_loop() {
                    self.compile.build.err(sp, "`break` outside a loop");
                    return Ok(());
                }
                self.recorder.set_terminated(true);
                let m = self.recorder.mark();
                let key = self.compile.types.key_of(TY_NIL);
                self.recorder.node(Kind::Break, key, m, sp);
                Ok(())
            }
            StmtRef::Continue(_) => {
                if !self.recorder.in_loop() {
                    self.compile.build.err(sp, "`continue` outside a loop");
                    return Ok(());
                }
                self.recorder.set_terminated(true);
                let m = self.recorder.mark();
                let key = self.compile.types.key_of(TY_NIL);
                self.recorder.node(Kind::Continue, key, m, sp);
                Ok(())
            }
            StmtRef::Expr(e) => self.compile_expr_stmt(e, sp),
            StmtRef::Error(_) => {
                let m = self.recorder.mark();
                let key = self.compile.types.key_of(TY_NIL);
                self.recorder.node(Kind::ErrorStmt, key, m, sp);
                self.compile.build.err(sp, "malformed statement");
                Err(())
            }
        }
    }

    fn compile_expr_stmt(&mut self, e: ExprRef, sp: ModuleFileSpan) -> TcResult<()> {
        let m = self.recorder.mark();
        if let Err(err) = self.compile_expr(e, None) {
            self.recorder.abort(m);
            return Err(err);
        }
        let ch = self.recorder.peek_children(m);
        let kind = Kind::ExprStmt { expr: ch[0] };
        let key = self.compile.types.key_of(TY_NIL);
        self.recorder.node(kind, key, m, sp);
        Ok(())
    }

    fn compile_let(&mut self, h: Handle<LetStmtNode>, sp: ModuleFileSpan) -> TcResult<()> {
        let start_locals = self.fn_scope.mark();
        let m = self.recorder.mark();
        let destructure_flag = h.get(self.ast()).destructure.is_some();
        if let Err(e) = self.compile_let_inner(h, sp) {
            self.recorder.abort(m);
            return Err(e);
        }
        let ch = self.recorder.peek_children(m);
        let locals = self.fn_scope.locals_since(start_locals);
        let bindings: Vec<(crate::keyed::BindingId, crate::keyed::TypeKey)> = locals
            .iter()
            .map(|(b, _, t)| (*b, self.compile.types.key_of(*t)))
            .collect();
        let ty = if destructure_flag {
            ch.first()
                .copied()
                .map(|c| self.recorder.node_ty(c))
                .unwrap_or_else(|| self.compile.types.key_of(TY_NIL))
        } else {
            locals
                .first()
                .map(|(_, _, t)| self.compile.types.key_of(*t))
                .unwrap_or_else(|| self.compile.types.key_of(TY_NIL))
        };
        let kind = Kind::Let {
            init: ch[0],
            ty,
            bindings,
            destructure: destructure_flag,
        };
        let key = self.compile.types.key_of(TY_NIL);
        self.recorder.node(kind, key, m, sp);
        Ok(())
    }

    fn compile_let_inner(&mut self, h: Handle<LetStmtNode>, sp: ModuleFileSpan) -> TcResult<()> {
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
        let ty_node = ty;
        let expected = ty.map(|t| self.resolve_type_now(t));
        let t = self.compile_expr(init, expected)?;
        if let Some(e) = expected {
            if !self.widens_val(init, t, e) {
                self.compile.build.err(
                    sp,
                    format!(
                        "let `{}` is `{}` but the initializer is `{}`",
                        self.spelling(name_sp),
                        self.ty_name(e),
                        self.ty_name(t)
                    ),
                );
            }
        }
        let mut ty = expected.unwrap_or(t);
        let mut origins: Vec<TypeId> = Vec::new();
        if matches!(self.compile.types.table().kind(ty), TyKind::IfaceObj { .. }) {
            origins = if t != ty
                && !matches!(self.compile.types.table().kind(t), TyKind::IfaceObj { .. })
            {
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
                self.bind_local(self.ir_name(name_sp), ty, is_const, origins);
                if let Some(tn) = ty_node {
                    self.env
                        .note_union_binding(&self.compile.scope, self.module(), name, Some(tn));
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
                if self.compile.types.is_err(ty) {
                    ty = t;
                }
                let TyKind::Struct { fields } = self.compile.types.table().kind(ty).clone() else {
                    self.compile.build.err(
                        sp,
                        format!("destructuring needs a tuple — got `{}`", self.ty_name(ty)),
                    );
                    return Err(());
                };
                if fields.len() != names.len() {
                    self.compile.build.err(
                        sp,
                        format!(
                            "the pattern binds {} names but the tuple has {} fields",
                            names.len(),
                            fields.len()
                        ),
                    );
                    return Err(());
                }
                self.bind_tuple_fields(&fields, &names, is_const);
            }
        }
        Ok(())
    }

    fn compile_if_stmt(&mut self, h: Handle<IfNode>) -> TcResult<()> {
        let m = self.recorder.mark();
        let sp = self.at(h);
        let has_else = h.get(self.ast()).els.is_some();
        if let Err(e) = self.compile_if_stmt_inner(h) {
            self.recorder.abort(m);
            return Err(e);
        }
        let ch = self.recorder.peek_children(m);
        let kind = Kind::IfStmt {
            cond: ch[0],
            rest: ch[1..].to_vec(),
            has_else,
            value_mode: false,
        };
        let key = self.compile.types.key_of(TY_NIL);
        self.recorder.node(kind, key, m, sp);
        Ok(())
    }

    fn compile_if_stmt_inner(&mut self, h: Handle<IfNode>) -> TcResult<()> {
        let IfNode {
            cond, then, els, ..
        } = h.get(self.ast()).clone();
        let saved = self.recorder.terminated();
        self.recorder.set_terminated(false);
        self.compile_expr(cond, Some(TY_BOOL))?;
        if let Some(cond_node) = self.recorder.last_child() {
            if let Some(bits) = self.folded_cond_now(cond_node) {
                let mut term = false;
                if bits != 0 {
                    self.compile_block(then)?;
                    term = self.recorder.terminated();
                } else if let Some(e) = els {
                    match e {
                        ElseBranch::If(ih) => self.compile_stmt(StmtRef::If(ih))?,
                        ElseBranch::Block(b) => self.compile_block(b)?,
                    }
                    term = self.recorder.terminated();
                }
                self.recorder.set_terminated(saved || term);
                return Ok(());
            }
        }
        self.compile_block(then)?;
        let then_term = self.recorder.terminated();
        self.recorder.set_terminated(false);
        let mut else_term = false;
        if let Some(e) = els {
            match e {
                ElseBranch::If(ih) => self.compile_stmt(StmtRef::If(ih))?,
                ElseBranch::Block(b) => {
                    self.compile_block(b)?;
                }
            }
            else_term = self.recorder.terminated();
        }
        self.recorder
            .set_terminated(saved || (then_term && else_term));
        Ok(())
    }

    fn folded_cond_now(&self, cond: IrNode) -> Option<u64> {
        match self.recorder.node_kind(cond) {
            Kind::Call { call } => match &call.target {
                crate::keyed::CallTarget::Builtin(op) if op.symbol == rut_ir::sym::IS_SAME_TYPE => {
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

    fn compile_return(&mut self, h: Handle<ReturnNode>, sp: ModuleFileSpan) -> TcResult<()> {
        let m = self.recorder.mark();
        if let Err(e) = self.compile_return_inner(h, sp) {
            self.recorder.abort(m);
            return Err(e);
        }
        let ch = self.recorder.peek_children(m);
        let kind = Kind::Return {
            value: ch.first().copied(),
        };
        let key = self.compile.types.key_of(TY_NIL);
        self.recorder.node(kind, key, m, sp);
        Ok(())
    }

    fn compile_return_inner(&mut self, h: Handle<ReturnNode>, sp: ModuleFileSpan) -> TcResult<()> {
        let value = h.get(self.ast()).value;
        self.recorder.set_terminated(true);
        match value {
            Some(v) => {
                let t = self.compile_expr(v, Some(self.env.ret_ty()))?;
                if self.env.block_infer() {
                    self.env.note_block_founded(t);
                } else if !self.widens_val(v, t, self.env.ret_ty()) {
                    self.compile.build.err(
                        sp,
                        format!(
                            "return type mismatch: `{}` ({:?}) expected, `{}` ({:?}) returned",
                            self.ty_name(self.env.ret_ty()),
                            self.env.ret_ty(),
                            self.ty_name(t),
                            t
                        ),
                    );
                }
            }
            None => {
                if self.env.ret_ty() != TY_NIL && !self.compile.types.is_err(self.env.ret_ty()) {
                    self.compile.build.err(sp, "missing return value");
                }
            }
        }
        Ok(())
    }
}
