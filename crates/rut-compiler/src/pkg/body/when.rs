//! `when`: statement/expression lowering, compiled-arm type inference,
//! resolved-pattern coverage/unreachable analysis, and pattern tests.

use super::*;
use crate::keyed::TypeKey;

/// A literal pattern's canonical, comparable value key.
#[derive(Clone, PartialEq, Eq)]
enum LitKey {
    Int(u64),
    Float(u64),
    Str(Box<str>),
    Bool(bool),
    Nil,
}

/// A resolved pattern's canonical key for duplicate/unreachable/coverage.
#[derive(Clone, PartialEq, Eq)]
enum PatternKey {
    Wild,
    Lit { ty: TypeKey, value: LitKey },
    Enum { enum_ty: TypeKey, member: u32 },
}

/// One resolved pattern: its recorded plan, canonical key, source span and
/// source text (for diagnostics).
struct ResolvedPat {
    plan: crate::typed::PatternPlan,
    key: PatternKey,
    span: ModuleFileSpan,
    text: String,
}

fn lit_key(v: &crate::typed::LitVal) -> LitKey {
    use crate::typed::LitVal as L;
    match v {
        L::Int(bits, _) => LitKey::Int(*bits),
        L::Float(bits, _) => LitKey::Float(*bits),
        L::Str(s) | L::RawStr(s) => LitKey::Str(s.clone()),
        L::Bool(b) => LitKey::Bool(*b),
        L::Nil => LitKey::Nil,
    }
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_when(
        &mut self,
        scrut: ExprRef,
        arms: &[Handle<WhenArmNode>],
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
        // the statement form: the all-arms-terminate verdict is written
        // into the definite-return flag when this call returns (the
        // expression form never touches the flag)
        as_stmt: bool,
    ) -> TcResult<TypeId> {
        let m = self.recorder.mark();
        let pat_from = self.recorder.patterns_len();
        let ty = match self.compile_when_inner(scrut, arms, expected, sp, as_stmt) {
            Ok(t) => t,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let ch = self.recorder.peek_children(m);
        let pats = self.recorder.take_patterns(pat_from);
        let mut arms_ir = Vec::new();
        let mut pi = 0usize;
        for (idx, arm) in arms.iter().enumerate() {
            let count = arm.get(self.ast()).pats.len();
            let arm_pats = if pi + count <= pats.len() {
                pats[pi..pi + count].to_vec()
            } else {
                std::iter::repeat_n(crate::typed::PatternPlan::Always, count).collect()
            };
            pi += count;
            let body = ch.get(idx + 1).copied().unwrap_or(ch[0]);
            arms_ir.push(crate::typed::WhenArmIr {
                pats: arm_pats,
                body,
            });
        }
        let result_ty = (ty != TY_NIL).then(|| self.compile.types.key_of(ty));
        let kind = if as_stmt {
            crate::typed::Kind::When {
                scrut: ch[0],
                result_ty,
                arms: arms_ir,
            }
        } else {
            crate::typed::Kind::WhenExpr {
                scrut: ch[0],
                result_ty,
                arms: arms_ir,
            }
        };
        self.recorder
            .node(kind, self.compile.types.key_of(ty), m, sp);
        Ok(ty)
    }

    fn compile_when_inner(
        &mut self,
        scrut: ExprRef,
        arms: &[Handle<WhenArmNode>],
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
        as_stmt: bool,
    ) -> TcResult<TypeId> {
        if !self.descend() {
            self.ascend();
            return Err(());
        }
        let r = (|| -> TcResult<TypeId> {
            let st = self.compile_expr(scrut, None)?;
            // the quiet-audit law: a poison scrutinee already diagnosed at
            // its own failure — every verdict below consults its shape, so
            // stop without a second diagnostic.
            if self.compile.types.is_err(st) {
                return Err(());
            }
            // the generic-body placeholder world: the scrutinee's concrete
            // kind is unknown until the instantiating compile; record plans
            // quietly and defer coverage/unreachable/duplicate checks.
            let deferred = self.placeholder_mentions(st);
            let mut resolved: Vec<ResolvedPat> = Vec::new();
            let mut had_error = false;
            for arm in arms {
                let pats = arm.get(self.ast()).pats.clone();
                for p in pats {
                    if deferred {
                        let (pspan, text) = self.pattern_span_text(p);
                        let plan = match p {
                            PatRef::Else(_) | PatRef::Wild(_) => crate::typed::PatternPlan::Always,
                            PatRef::Error(_) => {
                                had_error = true;
                                continue;
                            }
                            _ => crate::typed::PatternPlan::Never,
                        };
                        self.recorder.note_pattern(plan.clone());
                        resolved.push(ResolvedPat {
                            plan,
                            key: PatternKey::Wild,
                            span: pspan,
                            text,
                        });
                        continue;
                    }
                    match self.resolve_pattern(p, st) {
                        Ok(rp) => {
                            self.recorder.note_pattern(rp.plan.clone());
                            resolved.push(rp);
                        }
                        Err(()) => had_error = true,
                    }
                }
            }
            if had_error {
                return Err(());
            }
            if !deferred {
                self.check_pattern_order(&resolved, st)?;
                self.check_pattern_coverage(&resolved, st, sp)?;
            }
            self.compile_when_arms(arms, expected, as_stmt)
        })();
        self.ascend();
        r
    }

    fn pattern_span_text(&self, p: PatRef) -> (ModuleFileSpan, String) {
        let sp = self.at_any(p.any());
        let text = self.compile.scope.text(sp).trim().to_string();
        (sp, text)
    }

    fn resolve_pattern(&mut self, p: PatRef, st: TypeId) -> TcResult<ResolvedPat> {
        if !self.descend() {
            self.ascend();
            return Err(());
        }
        let r = (|| -> TcResult<ResolvedPat> {
            let (pspan, text) = self.pattern_span_text(p);
            match p {
                PatRef::Else(_) | PatRef::Wild(_) => Ok(ResolvedPat {
                    plan: crate::typed::PatternPlan::Always,
                    key: PatternKey::Wild,
                    span: pspan,
                    text,
                }),
                PatRef::Lit(lh) => {
                    let expr = lh.get(self.ast()).expr;
                    let parsed = match expr {
                        ExprRef::Lit(eh) => Some((eh.get(self.ast()).lit.clone(), false)),
                        ExprRef::Unary(uh) => {
                            let (op, inner) = {
                                let u = uh.get(self.ast());
                                (u.op, u.expr)
                            };
                            if op == rut_ast::UnOp::Neg {
                                match inner {
                                    ExprRef::Lit(eh) => {
                                        Some((eh.get(self.ast()).lit.clone(), true))
                                    }
                                    _ => None,
                                }
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    let Some((lit, negated)) = parsed else {
                        self.compile.build.err(pspan, "pattern literal expected");
                        return Err(());
                    };
                    let (lty, value) = match self.resolve_literal(lit, negated, Some(st), pspan) {
                        Ok(v) => v,
                        Err(()) => return Err(()),
                    };
                    if lty != st {
                        self.compile.build.err(
                            pspan,
                            format!(
                                "`when` pattern `{text}` does not match the scrutinee type `{}`",
                                self.ty_name(st)
                            ),
                        );
                        return Err(());
                    }
                    let ty = self.compile.types.key_of(lty);
                    let key = PatternKey::Lit {
                        ty: ty.clone(),
                        value: lit_key(&value),
                    };
                    let plan = crate::typed::PatternPlan::Lit {
                        lit: value,
                        ty,
                        scrut_ty: self.compile.types.key_of(st),
                    };
                    Ok(ResolvedPat {
                        plan,
                        key,
                        span: pspan,
                        text,
                    })
                }
                PatRef::Path(ph) => {
                    let segs = ph.get(self.ast()).segs.clone();
                    self.resolve_path_pattern(&segs, st, pspan, &text)
                }
                PatRef::Error(_) => Err(()),
            }
        })();
        self.ascend();
        r
    }

    fn resolve_path_pattern(
        &mut self,
        segs: &[rut_ast::PathSeg],
        st: TypeId,
        sp: ModuleFileSpan,
        text: &str,
    ) -> TcResult<ResolvedPat> {
        match segs.len() {
            1 => self.resolve_one_seg_pattern(segs, st, sp, text),
            2 => self.resolve_two_seg_pattern(segs, st, sp, text),
            _ => self.resolve_dep_pattern(segs, st, sp, text),
        }
    }

    fn resolve_one_seg_pattern(
        &mut self,
        segs: &[rut_ast::PathSeg],
        st: TypeId,
        sp: ModuleFileSpan,
        text: &str,
    ) -> TcResult<ResolvedPat> {
        let name_sp = segs[0].name;
        if name_sp.ident == sym::NIL {
            self.compile.build.err(
                sp,
                "`nil` is not a pattern — match `when (v != nil)` / `when (v == nil)`",
            );
            return Err(());
        }
        if let TyKind::Enum { members } = self.compile.types.table().kind(st).clone() {
            if let Some(i) = members.iter().position(|(m, _)| m.id == name_sp.ident) {
                let enum_ty = self.compile.types.key_of(st);
                let member = i as u32;
                let plan = crate::typed::PatternPlan::Enum {
                    enum_ty: enum_ty.clone(),
                    member,
                };
                return Ok(ResolvedPat {
                    plan,
                    key: PatternKey::Enum { enum_ty, member },
                    span: sp,
                    text: text.to_string(),
                });
            }
        }
        self.compile
            .build
            .err(sp, format!("unknown pattern `{}`", self.spelling(name_sp)));
        Err(())
    }

    fn resolve_two_seg_pattern(
        &mut self,
        segs: &[rut_ast::PathSeg],
        st: TypeId,
        sp: ModuleFileSpan,
        text: &str,
    ) -> TcResult<ResolvedPat> {
        let ename_sp = segs[0].name;
        let mname_sp = segs[1].name;
        let ename = ename_sp.ident;
        let mname = mname_sp.ident;
        let enum_hit: Option<(TypeId, Vec<IdentId>)> = if let Some(e) = self
            .compile
            .build
            .enum_in(&self.compile.scope, self.module(), ename)
            .cloned()
        {
            let ety = self.compile.types.decl_ty(&e);
            let members = match self.compile.types.table().kind(ety) {
                TyKind::Enum { members } => members.iter().map(|(m, _)| m.id).collect(),
                _ => Vec::new(),
            };
            Some((ety, members))
        } else {
            match self.compile.scope.own_binding(self.module(), ename) {
                Some(crate::pkg::scope::OwnBinding::Decl { module, node }) => {
                    match self.compile.build.decl_at(module, node).cloned() {
                        Some(e) if matches!(&e.kind, crate::keyed::DeclSpec::Enum { .. }) => {
                            let from = self.module();
                            if !self.compile.scope.vis_crosses(from, module, e.vis) {
                                self.compile.build.err(
                                    sp,
                                    format!(
                                        "`{}::{}` — {}",
                                        self.compile.scope.modules().name(module),
                                        self.spelling(ename_sp),
                                        self.compile.scope.vis_hint(
                                            self.spelling(ename_sp),
                                            from,
                                            module,
                                            e.vis
                                        )
                                    ),
                                );
                                return Err(());
                            }
                            let ety = self.compile.types.decl_ty(&e);
                            let members = match self.compile.types.table().kind(ety) {
                                TyKind::Enum { members } => {
                                    members.iter().map(|(m, _)| m.id).collect()
                                }
                                _ => Vec::new(),
                            };
                            Some((ety, members))
                        }
                        _ => None,
                    }
                }
                Some(crate::pkg::scope::OwnBinding::Module(_)) => None,
                None => self
                    .compile
                    .scope
                    .find_foreign_enum(self.module(), ename)
                    .map(|(ety, ms)| (ety, ms.into_iter().map(|(id, _)| id).collect())),
            }
        };
        let Some((ety, members)) = enum_hit else {
            self.compile
                .build
                .err(sp, format!("unknown pattern `{text}`"));
            return Err(());
        };
        if ety != st {
            self.compile.build.err(
                sp,
                format!(
                    "`when` pattern `{}` does not match the scrutinee type `{}`",
                    self.spelling(ename_sp),
                    self.ty_name(st)
                ),
            );
            return Err(());
        }
        let Some(i) = members.iter().position(|id| *id == mname) else {
            self.compile.build.err(
                sp,
                format!(
                    "`{}` is not a member of {}",
                    self.spelling(mname_sp),
                    self.spelling(ename_sp)
                ),
            );
            return Err(());
        };
        let enum_ty = self.compile.types.key_of(ety);
        let member = i as u32;
        let plan = crate::typed::PatternPlan::Enum {
            enum_ty: enum_ty.clone(),
            member,
        };
        Ok(ResolvedPat {
            plan,
            key: PatternKey::Enum { enum_ty, member },
            span: sp,
            text: text.to_string(),
        })
    }

    /// A dep-namespace enum member pattern (`reflect::Kind::Struct`):
    /// the head is a foreign namespace binding, interior segments walk
    /// namespace children, the penultimate segment names an enum in that
    /// surface and the leaf its member.
    fn resolve_dep_pattern(
        &mut self,
        segs: &[rut_ast::PathSeg],
        st: TypeId,
        sp: ModuleFileSpan,
        text: &str,
    ) -> TcResult<ResolvedPat> {
        let Some(mut dm) = self
            .compile
            .scope
            .find_foreign_mod(self.module(), segs[0].name.ident)
        else {
            self.compile
                .build
                .err(sp, format!("unknown pattern `{text}`"));
            return Err(());
        };
        if let Some(key) = &dm.gated {
            self.compile
                .build
                .err(sp, crate::pkg::scope::gate_msg(&key.0));
            return Err(());
        }
        for seg in &segs[1..segs.len() - 2] {
            match dm.children.get(&seg.name.ident).cloned() {
                Some(child) => {
                    if let Some(key) = &child.gated {
                        self.compile
                            .build
                            .err(sp, crate::pkg::scope::gate_msg(&key.0));
                        return Err(());
                    }
                    dm = child;
                }
                None => {
                    self.compile.build.err(
                        sp,
                        format!(
                            "`{}` is not a namespace of `{}` — only namespace re-exports extend a namespace path",
                            self.spelling(seg.name),
                            self.spelling(segs[0].name)
                        ),
                    );
                    return Err(());
                }
            }
        }
        let ename_sp = segs[segs.len() - 2].name;
        let mname_sp = segs[segs.len() - 1].name;
        let Some(&ety) = dm.types.get(&ename_sp.ident) else {
            self.compile
                .build
                .err(sp, format!("unknown pattern `{text}`"));
            return Err(());
        };
        let TyKind::Enum { members } = self.compile.types.table().kind(ety).clone() else {
            self.compile
                .build
                .err(sp, format!("unknown pattern `{text}`"));
            return Err(());
        };
        if ety != st {
            self.compile.build.err(
                sp,
                format!(
                    "`when` pattern `{}` does not match the scrutinee type `{}`",
                    self.spelling(ename_sp),
                    self.ty_name(st)
                ),
            );
            return Err(());
        }
        let Some((i, _)) = members
            .iter()
            .enumerate()
            .find(|(_, (m, _))| m.id == mname_sp.ident)
        else {
            self.compile.build.err(
                sp,
                format!(
                    "`{}` is not a member of {}",
                    self.spelling(mname_sp),
                    self.spelling(ename_sp)
                ),
            );
            return Err(());
        };
        let enum_ty = self.compile.types.key_of(ety);
        let member = i as u32;
        let plan = crate::typed::PatternPlan::Enum {
            enum_ty: enum_ty.clone(),
            member,
        };
        Ok(ResolvedPat {
            plan,
            key: PatternKey::Enum { enum_ty, member },
            span: sp,
            text: text.to_string(),
        })
    }

    /// Duplicate and reachability analysis over flattened patterns in
    /// source order. Exact duplicates win over unreachable diagnostics.
    fn check_pattern_order(&mut self, resolved: &[ResolvedPat], st: TypeId) -> TcResult<()> {
        let enum_len = match self.compile.types.table().kind(st) {
            TyKind::Enum { members } => Some(members.len()),
            _ => None,
        };
        let is_bool = st == TY_BOOL;
        let mut seen: Vec<PatternKey> = Vec::new();
        let mut prior_complete = false;
        let mut had_diag = false;
        for pat in resolved {
            if seen.contains(&pat.key) {
                self.compile
                    .build
                    .err(pat.span, format!("duplicate pattern `{}`", pat.text));
                had_diag = true;
                continue;
            }
            if prior_complete {
                self.compile.build.err(
                    pat.span,
                    format!(
                        "unreachable pattern `{}` — an earlier pattern already matches it",
                        pat.text
                    ),
                );
                had_diag = true;
                continue;
            }
            seen.push(pat.key.clone());
            match &pat.key {
                PatternKey::Wild => prior_complete = true,
                PatternKey::Enum { enum_ty, .. } if enum_len.is_some() => {
                    let covered = seen
                        .iter()
                        .filter(
                            |k| matches!(k, PatternKey::Enum { enum_ty: et, .. } if et == enum_ty),
                        )
                        .count();
                    if covered >= enum_len.unwrap_or(usize::MAX) {
                        prior_complete = true;
                    }
                }
                PatternKey::Lit {
                    ty,
                    value: LitKey::Bool(_),
                } if is_bool => {
                    let has = |want: bool| {
                        seen.iter().any(|k| {
                            matches!(
                                k,
                                PatternKey::Lit { ty: t, value: LitKey::Bool(b) }
                                    if t == ty && *b == want
                            )
                        })
                    };
                    if has(true) && has(false) {
                        prior_complete = true;
                    }
                }
                _ => {}
            }
        }
        if had_diag {
            Err(())
        } else {
            Ok(())
        }
    }

    /// Exhaustiveness over resolved canonical keys (only when no wildcard
    /// is present and every pattern resolved cleanly).
    fn check_pattern_coverage(
        &mut self,
        resolved: &[ResolvedPat],
        st: TypeId,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        if resolved.iter().any(|p| p.key == PatternKey::Wild) {
            return Ok(());
        }
        let scrut_key = self.compile.types.key_of(st);
        match self.compile.types.table().kind(st).clone() {
            TyKind::Enum { members } => {
                let missing: Vec<String> = members
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| {
                        !resolved.iter().any(|p| {
                            matches!(
                                &p.key,
                                PatternKey::Enum { enum_ty, member }
                                    if *enum_ty == scrut_key && *member == *i as u32
                            )
                        })
                    })
                    .map(|(_, (m, _))| format!("`{}`", m.text))
                    .collect();
                if missing.is_empty() {
                    return Ok(());
                }
                let verb = if missing.len() == 1 { "is" } else { "are" };
                self.compile.build.err(
                    sp,
                    format!(
                        "`when` over an enum must be exhaustive — {} {verb} not covered and there is no `else` arm",
                        missing.join(" and ")
                    ),
                );
                Err(())
            }
            _ if st == TY_BOOL => {
                let has = |want: bool| {
                    resolved.iter().any(|p| {
                        matches!(
                            &p.key,
                            PatternKey::Lit { ty, value: LitKey::Bool(b) }
                                if *ty == scrut_key && *b == want
                        )
                    })
                };
                let missing: Vec<&str> = [("true", true), ("false", false)]
                    .into_iter()
                    .filter_map(|(name, bit)| (!has(bit)).then_some(name))
                    .collect();
                if missing.is_empty() {
                    return Ok(());
                }
                let names = missing
                    .iter()
                    .map(|n| format!("`{n}`"))
                    .collect::<Vec<_>>()
                    .join(" and ");
                let verb = if missing.len() == 1 { "is" } else { "are" };
                self.compile.build.err(
                    sp,
                    format!(
                        "`when` over `bool` must cover `true` and `false` — {names} {verb} not covered"
                    ),
                );
                Err(())
            }
            _ => {
                self.compile.build.err(
                    sp,
                    format!(
                        "`when` over `{}` needs an `else` arm — only enums and `bool` are enumerable",
                        self.ty_name(st)
                    ),
                );
                Err(())
            }
        }
    }

    /// Compile every arm body and infer/agree the expression's type.
    fn compile_when_arms(
        &mut self,
        arms: &[Handle<WhenArmNode>],
        expected: Option<TypeId>,
        as_stmt: bool,
    ) -> TcResult<TypeId> {
        let mut result_ty = expected.unwrap_or(TY_NIL);
        let mut have_ty = !as_stmt && expected.is_some();
        let mut all_terminate = !arms.is_empty();
        for arm in arms {
            let body = arm.get(self.ast()).body;
            let arm_saved = self.recorder.terminated();
            self.recorder.set_terminated(false);
            let hint = if as_stmt || !have_ty {
                None
            } else {
                (result_ty != TY_NIL).then_some(result_ty)
            };
            let bt = self.with_scope(|this| this.compile_expr(body, hint))?;
            if as_stmt {
                self.reject_discarded_future(bt, self.at_any(body.any()));
            }
            if !as_stmt {
                if !have_ty {
                    result_ty = bt;
                    have_ty = true;
                }
                if bt != result_ty
                    && !self.compile.types.is_err(bt)
                    && !self.compile.types.is_err(result_ty)
                    && !self.placeholder_mentions(bt)
                    && !self.placeholder_mentions(result_ty)
                {
                    self.compile.build.err(
                        self.at_any(body.any()),
                        format!(
                            "`when` arms must agree: `{}` vs `{}`",
                            self.ty_name(result_ty),
                            self.ty_name(bt)
                        ),
                    );
                }
            }
            all_terminate &= self.recorder.terminated();
            self.recorder.set_terminated(arm_saved);
        }
        if as_stmt {
            self.recorder.set_terminated(all_terminate);
            Ok(TY_NIL)
        } else {
            Ok(result_ty)
        }
    }
}
