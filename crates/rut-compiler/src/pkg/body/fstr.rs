//! F-strings: the typecheck of the concat desugaring, the accumulator form,
//! and `check_formattable`'s verdict.

use super::*;

/// The `ExprRef` a valid interpolation target compiles as; a fenced
/// `Error` target has none (the parser already diagnosed it).
fn interpolation_target(ast: &rut_ast::Ast, ih: Handle<InterpolationExpr>) -> Option<ExprRef> {
    match &ih.get(ast).target {
        InterpolationRef::Path(h) => Some(ExprRef::Path(*h)),
        InterpolationRef::Self_(h) => Some(ExprRef::Self_(*h)),
        InterpolationRef::Error(_) => None,
    }
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_fstr(
        &mut self,
        parts: Vec<FPartAst>,
        _expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let m = self.recorder.mark();
        let ty = match self.compile_fstr_inner(parts.clone(), _expected, sp) {
            Ok(t) => t,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let ch = self.recorder.peek_children(m);
        let mut ci = 0usize;
        let mut ir_parts = Vec::new();
        for p in &parts {
            match p {
                FPartAst::Lit(s) => ir_parts.push(crate::typed::FStrPart::Lit(s.clone().into())),
                FPartAst::Interpolation(ih) => {
                    if interpolation_target(self.ast(), *ih).is_none() {
                        continue;
                    }
                    let n = ch.get(ci).copied().unwrap_or(ch[0]);
                    ci += 1;
                    ir_parts.push(crate::typed::FStrPart::Interpolation(n));
                }
            }
        }
        let kind = crate::typed::Kind::FStr { parts: ir_parts };
        self.recorder
            .node(kind, self.compile.types.key_of(ty), m, sp);
        Ok(ty)
    }

    fn compile_fstr_inner(
        &mut self,
        parts: Vec<FPartAst>,
        _expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        self.compile_fstr_parts(&parts, sp)?;
        let _ = parts.len();
        Ok(TY_STR)
    }

    /// The accumulator form `s = f"{s}{..}"`: build the concat with `acc`
    /// (the assignment's own binding) as the first operand.
    pub(crate) fn try_accumulate_fstr(
        &mut self,
        value: ExprRef,
        name: IdentId,
        sp: ModuleFileSpan,
    ) -> TcResult<bool> {
        let ExprRef::FStr(fsh) = value else {
            return Ok(false);
        };
        let parts = fsh.get(self.ast()).parts.clone();
        if parts.len() < 2 {
            return Ok(false);
        }
        let FPartAst::Interpolation(ih0) = &parts[0] else {
            return Ok(false);
        };
        let ph0 = match &ih0.get(self.ast()).target {
            InterpolationRef::Path(h) => *h,
            _ => return Ok(false),
        };
        let segs = ph0.get(self.ast()).segs.clone();
        if segs.len() != 1 || segs[0].name.ident != name || !segs[0].generics.is_empty() {
            return Ok(false);
        }
        for p in &parts[1..] {
            if let FPartAst::Interpolation(ih) = p {
                let Some(e) = interpolation_target(self.ast(), *ih) else {
                    continue;
                };
                if self.expr_mentions(e, name) {
                    return Ok(false);
                }
            }
        }
        self.compile_fstr_parts(&parts[1..], sp)?;
        self.recorder.note_assign_accum(true);
        Ok(true)
    }

    /// Typecheck f-string parts: a literal is already `string`; an
    /// interpolation's target reference is compiled and checked (must be
    /// formattable; the pop demand applies at the target span). A
    /// fenced `Error` target was already diagnosed by the parser and is
    /// skipped clean.
    fn compile_fstr_parts(&mut self, parts: &[FPartAst], sp: ModuleFileSpan) -> TcResult<()> {
        let _ = sp;
        for p in parts {
            match p {
                FPartAst::Lit(_) => {}
                FPartAst::Interpolation(ih) => {
                    let Some(e) = interpolation_target(self.ast(), *ih) else {
                        continue;
                    };
                    let t = self.compile_expr(e, None)?;
                    self.demand_assert(t, self.at_any(e.any()))?;
                    self.check_formattable(t, self.at_any(e.any()))?;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn check_formattable(&mut self, ty: TypeId, sp: ModuleFileSpan) -> TcResult<()> {
        if self.compile.types.is_err(ty) {
            return Ok(());
        }
        if self.placeholder_mentions(ty) {
            return Ok(());
        }
        if let Some(hint) = self.future_value_hint(ty, TY_STR) {
            self.compile.build.err(sp, hint);
            return Err(());
        }
        match self.compile.types.table().kind(ty) {
            TyKind::Prim(_) | TyKind::Str | TyKind::Enum { .. } => Ok(()),
            _ => {
                self.compile.build.err(sp, format!(
                    "`{}` is not formattable inside f\"...\" — write a `to_string() -> string` method on the type and call it in the interpolation, or bind a `string` first",
                    self.ty_name(ty)
                ));
                Err(())
            }
        }
    }

    /// Does the AST expression mention `name` as a value? A purely
    /// syntactic scan over the expression's tree (no capture law, no IR).
    fn expr_mentions(&mut self, node: ExprRef, name: IdentId) -> bool {
        match node {
            ExprRef::Block(bh) => self.block_mentions(bh, name),
            ExprRef::Lit(_) | ExprRef::Error(_) | ExprRef::Typeid(_) => false,
            ExprRef::Path(ph) => ph
                .get(self.ast())
                .segs
                .first()
                .is_some_and(|s| s.name.ident == name),
            ExprRef::Self_(_) => sym::SELF == name,
            ExprRef::Call(h) => {
                let (callee, args) = {
                    let n = h.get(self.ast());
                    (n.callee, n.args.clone())
                };
                self.expr_mentions(callee, name)
                    || args.iter().any(|a| self.expr_mentions(*a, name))
            }
            ExprRef::Method(h) => {
                let (recv, args) = {
                    let n = h.get(self.ast());
                    (n.recv, n.args.clone())
                };
                self.expr_mentions(recv, name) || args.iter().any(|a| self.expr_mentions(*a, name))
            }
            ExprRef::Field(h) => {
                let recv = h.get(self.ast()).recv;
                self.expr_mentions(recv, name)
            }
            ExprRef::Index(h) => {
                let (recv, idx) = {
                    let n = h.get(self.ast());
                    (n.recv, n.idx)
                };
                self.expr_mentions(recv, name) || self.expr_mentions(idx, name)
            }
            ExprRef::Assert(h) => {
                let expr = h.get(self.ast()).expr;
                self.expr_mentions(expr, name)
            }
            ExprRef::Unary(h) => {
                let expr = h.get(self.ast()).expr;
                self.expr_mentions(expr, name)
            }
            ExprRef::Cast(h) => {
                let expr = h.get(self.ast()).expr;
                self.expr_mentions(expr, name)
            }
            ExprRef::Binary(h) => {
                let (lhs, rhs) = {
                    let n = h.get(self.ast());
                    (n.lhs, n.rhs)
                };
                self.expr_mentions(lhs, name) || self.expr_mentions(rhs, name)
            }
            ExprRef::Assign(h) => {
                let (target, value) = {
                    let n = h.get(self.ast());
                    (n.target, n.value)
                };
                self.expr_mentions(target, name) || self.expr_mentions(value, name)
            }
            ExprRef::Lambda(h) => {
                let body = h.get(self.ast()).body;
                self.expr_mentions(body, name)
            }
            ExprRef::Await(h) => {
                let expr = h.get(self.ast()).expr;
                self.expr_mentions(expr, name)
            }
            ExprRef::FStr(h) => {
                let targets: Vec<ExprRef> = h
                    .get(self.ast())
                    .parts
                    .iter()
                    .filter_map(|p| match p {
                        FPartAst::Interpolation(ih) => interpolation_target(self.ast(), *ih),
                        FPartAst::Lit(_) => None,
                    })
                    .collect();
                targets.iter().any(|e| self.expr_mentions(*e, name))
            }
            ExprRef::Record(h) => {
                let (ty, fields) = {
                    let n = h.get(self.ast());
                    (n.ty, n.fields.clone())
                };
                let m = self.module();
                let subst = self.env.subst().to_vec();
                let key_is_value = self.compile.record_lit_key_is_value(m, &subst, ty);
                fields.iter().any(|fi| {
                    ((key_is_value || fi.field.is_none()) && self.expr_mentions(fi.key, name))
                        || self.expr_mentions(fi.value, name)
                })
            }
            ExprRef::ArrayLit(h) => {
                let elems = h.get(self.ast()).elems.clone();
                elems.iter().any(|e| self.expr_mentions(*e, name))
            }
            ExprRef::ArrayRepeat(h) => {
                let (value, count) = {
                    let n = h.get(self.ast());
                    (n.value, n.count)
                };
                self.expr_mentions(value, name) || self.expr_mentions(count, name)
            }
            ExprRef::Tuple(h) => {
                let elems = h.get(self.ast()).elems.clone();
                elems.iter().any(|e| self.expr_mentions(*e, name))
            }
            ExprRef::WhenExpr(h) => {
                let (scrut, arms) = {
                    let n = h.get(self.ast());
                    (n.scrut, n.arms.clone())
                };
                self.expr_mentions(scrut, name) || arms.iter().any(|a| self.arm_mentions(*a, name))
            }
            ExprRef::If(h) => {
                let (cond, then, els) = {
                    let n = h.get(self.ast());
                    (n.cond, n.then, n.els)
                };
                if self.expr_mentions(cond, name) || self.block_mentions(then, name) {
                    return true;
                }
                match els {
                    Some(ElseBranch::If(ih)) => self.stmt_mentions(StmtRef::If(ih), name),
                    Some(ElseBranch::Block(bh)) => self.block_mentions(bh, name),
                    None => false,
                }
            }
            ExprRef::AsyncBlock(h) => {
                let body = h.get(self.ast()).body;
                self.block_mentions(body, name)
            }
        }
    }

    fn block_mentions(&mut self, bh: Handle<BlockNode>, name: IdentId) -> bool {
        let (stmts, tail) = {
            let n = bh.get(self.ast());
            (n.stmts.clone(), n.tail)
        };
        if stmts.iter().any(|s| self.stmt_mentions(*s, name)) {
            return true;
        }
        tail.is_some_and(|t| self.expr_mentions(t, name))
    }

    fn arm_mentions(&mut self, ah: Handle<WhenArmNode>, name: IdentId) -> bool {
        let body = ah.get(self.ast()).body;
        self.expr_mentions(body, name)
    }

    fn stmt_mentions(&mut self, s: StmtRef, name: IdentId) -> bool {
        match s {
            StmtRef::Let(h) => {
                let init = h.get(self.ast()).init;
                self.expr_mentions(init, name)
            }
            StmtRef::If(h) => {
                let (cond, then, els) = {
                    let n = h.get(self.ast());
                    (n.cond, n.then, n.els)
                };
                if self.expr_mentions(cond, name) || self.block_mentions(then, name) {
                    return true;
                }
                match els {
                    Some(ElseBranch::If(ih)) => self.stmt_mentions(StmtRef::If(ih), name),
                    Some(ElseBranch::Block(bh)) => self.block_mentions(bh, name),
                    None => false,
                }
            }
            StmtRef::While(h) => {
                let (cond, body) = {
                    let n = h.get(self.ast());
                    (n.cond, n.body)
                };
                self.expr_mentions(cond, name) || self.block_mentions(body, name)
            }
            StmtRef::ForOf(h) => {
                let (iter, body) = {
                    let n = h.get(self.ast());
                    (n.iter, n.body)
                };
                self.expr_mentions(iter, name) || self.block_mentions(body, name)
            }
            StmtRef::ForC(h) => {
                let (init, cond, update, body) = {
                    let n = h.get(self.ast());
                    (n.init, n.cond, n.update, n.body)
                };
                self.expr_mentions(init, name)
                    || self.expr_mentions(cond, name)
                    || self.expr_mentions(update, name)
                    || self.block_mentions(body, name)
            }
            StmtRef::Return(h) => h
                .get(self.ast())
                .value
                .is_some_and(|v| self.expr_mentions(v, name)),
            StmtRef::When(h) => {
                let (scrut, arms) = {
                    let n = h.get(self.ast());
                    (n.scrut, n.arms.clone())
                };
                self.expr_mentions(scrut, name) || arms.iter().any(|a| self.arm_mentions(*a, name))
            }
            StmtRef::Expr(e) => self.expr_mentions(e, name),
            StmtRef::Break(_) | StmtRef::Continue(_) | StmtRef::Error(_) => false,
        }
    }
}
