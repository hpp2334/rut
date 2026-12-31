//! `when`: statement/expression lowering, compiled-arm type inference,
//! resolved-pattern coverage/unreachable analysis, pattern tests, and
//! generic-template pattern recheck.

use super::*;
use crate::pkg::templates::{lit_key, PatternKey, ResolvedPat};

/// A pattern resolved independently of the scrutinee type: literals keep
/// their raw source value (the target type is chosen against the concrete
/// scrutinee), enum paths carry their resolved enum and member. The
/// template body defers only the scrutinee-kind verdict.
struct PatternShape {
    span: ModuleFileSpan,
    text: String,
    kind: ShapeKind,
}

enum ShapeKind {
    Always,
    Lit { lit: rut_ast::Lit, negated: bool },
    Enum { enum_ty: TypeId, member: u32 },
}

fn raw_lit_val(lit: &rut_ast::Lit, negated: bool) -> crate::typed::LitVal {
    use crate::typed::LitVal as L;
    match lit {
        rut_ast::Lit::Int(v, sfx) => {
            let signed = if negated { -(*v as i128) } else { *v as i128 };
            L::Int(signed as i64 as u64, *sfx)
        }
        rut_ast::Lit::Float(bits, sfx) => {
            let val = f64::from_bits(*bits);
            let val = if negated { -val } else { val };
            L::Float(val.to_bits(), *sfx)
        }
        rut_ast::Lit::Str(s) => L::Str(s.clone().into()),
        rut_ast::Lit::RawStr(s) => L::RawStr(s.clone().into()),
        rut_ast::Lit::Bool(b) => L::Bool(*b),
        rut_ast::Lit::Nil => L::Nil,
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
        let (ty, deferred_flat) = match self.compile_when_inner(scrut, arms, expected, sp, as_stmt)
        {
            Ok(v) => v,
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
            let arm_deferred = if !deferred_flat.is_empty() && pi + count <= deferred_flat.len() {
                deferred_flat[pi..pi + count].to_vec()
            } else {
                Vec::new()
            };
            pi += count;
            let body = ch.get(idx + 1).copied().unwrap_or(ch[0]);
            arms_ir.push(crate::typed::WhenArmIr {
                pats: arm_pats,
                deferred: arm_deferred,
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
    ) -> TcResult<(TypeId, Vec<crate::typed::DeferredPattern>)> {
        if !self.descend() {
            self.ascend();
            return Err(());
        }
        let r = (|| -> TcResult<(TypeId, Vec<crate::typed::DeferredPattern>)> {
            if arms.is_empty() {
                self.compile
                    .build
                    .err(sp, "a `when` needs at least one arm");
                return Err(());
            }
            let st = self.compile_expr(scrut, None)?;
            // the quiet-audit law: a poison scrutinee already diagnosed at
            // its own failure — every verdict below consults its shape, so
            // stop without a second diagnostic.
            if self.compile.types.is_err(st) {
                return Err(());
            }
            // the generic-body placeholder world: the scrutinee's concrete
            // kind is unknown until the instantiating compile; retain the
            // pattern source facts and defer coverage/unreachable/duplicate
            // checks plus the concrete plan binding to specialization.
            let deferred = self.placeholder_mentions(st);
            let mut resolved: Vec<ResolvedPat> = Vec::new();
            let mut deferred_pats: Vec<crate::typed::DeferredPattern> = Vec::new();
            let mut had_error = false;
            for arm in arms {
                let pats = arm.get(self.ast()).pats.clone();
                for p in pats {
                    if matches!(p, PatRef::Error(_)) {
                        had_error = true;
                        continue;
                    }
                    let shape = match self.resolve_pattern_shape(p) {
                        Ok(s) => s,
                        Err(()) => {
                            had_error = true;
                            continue;
                        }
                    };
                    if deferred {
                        let PatternShape { span, text, kind } = shape;
                        let plan = match kind {
                            ShapeKind::Always => crate::typed::PatternPlan::Always,
                            ShapeKind::Enum { enum_ty, member } => {
                                crate::typed::PatternPlan::Enum {
                                    enum_ty: self.compile.types.key_of(enum_ty),
                                    member,
                                }
                            }
                            ShapeKind::Lit { lit, negated } => {
                                let key = self.compile.types.key_of(st);
                                let lit_val = raw_lit_val(&lit, negated);
                                deferred_pats.push(crate::typed::DeferredPattern {
                                    span,
                                    text: text.into(),
                                    lit: Some(crate::typed::DeferredLit { lit, negated }),
                                });
                                self.recorder.note_pattern(crate::typed::PatternPlan::Lit {
                                    lit: lit_val,
                                    ty: key.clone(),
                                    scrut_ty: key,
                                });
                                continue;
                            }
                        };
                        deferred_pats.push(crate::typed::DeferredPattern {
                            span,
                            text: text.into(),
                            lit: None,
                        });
                        self.recorder.note_pattern(plan);
                        continue;
                    }
                    match self.bind_pattern_shape(shape, st) {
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
                self.compile.check_pattern_order(&resolved, st)?;
                self.compile.check_pattern_coverage(&resolved, st, sp)?;
            }
            let ty = self.compile_when_arms(arms, expected, as_stmt)?;
            Ok((ty, deferred_pats))
        })();
        self.ascend();
        r
    }

    fn pattern_span_text(&self, p: PatRef) -> (ModuleFileSpan, String) {
        let sp = self.at_any(p.any());
        let text = self.compile.scope.text(sp).trim().to_string();
        (sp, text)
    }

    fn resolve_pattern_shape(&mut self, p: PatRef) -> TcResult<PatternShape> {
        if !self.descend() {
            self.ascend();
            return Err(());
        }
        let r = (|| -> TcResult<PatternShape> {
            let (span, text) = self.pattern_span_text(p);
            match p {
                PatRef::Else(_) | PatRef::Wild(_) => Ok(PatternShape {
                    span,
                    text,
                    kind: ShapeKind::Always,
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
                        self.compile.build.err(span, "pattern literal expected");
                        return Err(());
                    };
                    Ok(PatternShape {
                        span,
                        text,
                        kind: ShapeKind::Lit { lit, negated },
                    })
                }
                PatRef::Path(ph) => {
                    let segs = ph.get(self.ast()).segs.clone();
                    self.resolve_path_shape(&segs, span, &text)
                }
                PatRef::Error(_) => Err(()),
            }
        })();
        self.ascend();
        r
    }

    fn resolve_path_shape(
        &mut self,
        segs: &[rut_ast::PathSeg],
        sp: ModuleFileSpan,
        text: &str,
    ) -> TcResult<PatternShape> {
        match segs.len() {
            1 => self.resolve_one_seg_pattern(segs, sp, text),
            2 => self.resolve_two_seg_pattern(segs, sp, text),
            _ => self.resolve_dep_pattern(segs, sp, text),
        }
    }

    fn resolve_one_seg_pattern(
        &mut self,
        segs: &[rut_ast::PathSeg],
        sp: ModuleFileSpan,
        _text: &str,
    ) -> TcResult<PatternShape> {
        let name_sp = segs[0].name;
        if name_sp.ident == sym::NIL {
            self.compile.build.err(
                sp,
                "`nil` is not a pattern — match `when (v != nil)` / `when (v == nil)`",
            );
            return Err(());
        }
        self.compile
            .build
            .err(sp, format!("unknown pattern `{}`", self.spelling(name_sp)));
        Err(())
    }

    fn resolve_two_seg_pattern(
        &mut self,
        segs: &[rut_ast::PathSeg],
        sp: ModuleFileSpan,
        text: &str,
    ) -> TcResult<PatternShape> {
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
        Ok(PatternShape {
            span: sp,
            text: text.to_string(),
            kind: ShapeKind::Enum {
                enum_ty: ety,
                member: i as u32,
            },
        })
    }

    /// A dep-namespace enum member pattern (`reflect::Kind::Struct`):
    /// the head is a foreign namespace binding, interior segments walk
    /// namespace children, the penultimate segment names an enum in that
    /// surface and the leaf its member.
    fn resolve_dep_pattern(
        &mut self,
        segs: &[rut_ast::PathSeg],
        sp: ModuleFileSpan,
        text: &str,
    ) -> TcResult<PatternShape> {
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
        Ok(PatternShape {
            span: sp,
            text: text.to_string(),
            kind: ShapeKind::Enum {
                enum_ty: ety,
                member: i as u32,
            },
        })
    }

    fn bind_pattern_shape(&mut self, shape: PatternShape, st: TypeId) -> TcResult<ResolvedPat> {
        let PatternShape { span, text, kind } = shape;
        match kind {
            ShapeKind::Always => Ok(ResolvedPat {
                plan: crate::typed::PatternPlan::Always,
                key: PatternKey::Wild,
                span,
                text,
            }),
            ShapeKind::Lit { lit, negated } => {
                let (lty, value) =
                    self.compile
                        .resolve_pattern_lit(lit, negated, Some(st), span)?;
                if lty != st {
                    self.compile.build.err(
                        span,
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
                    span,
                    text,
                })
            }
            ShapeKind::Enum { enum_ty, member } => {
                if enum_ty != st {
                    self.compile.build.err(
                        span,
                        format!(
                            "`when` pattern `{text}` does not match the scrutinee type `{}`",
                            self.ty_name(st)
                        ),
                    );
                    return Err(());
                }
                let enum_key = self.compile.types.key_of(enum_ty);
                let plan = crate::typed::PatternPlan::Enum {
                    enum_ty: enum_key.clone(),
                    member,
                };
                Ok(ResolvedPat {
                    plan,
                    key: PatternKey::Enum {
                        enum_ty: enum_key,
                        member,
                    },
                    span,
                    text,
                })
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
        let saved = self.recorder.terminated();
        let mut result_ty = if as_stmt { None } else { expected };
        let mut all_terminate = !arms.is_empty();
        for arm in arms {
            let body = arm.get(self.ast()).body;
            let body_sp = self.at_any(body.any());
            let hint = if as_stmt {
                None
            } else if let Some(exp) = expected {
                Some(exp)
            } else {
                result_ty.filter(|t| *t != TY_NIL)
            };
            self.recorder.set_terminated(false);
            let bt = match self.with_scope(|this| this.compile_expr(body, hint)) {
                Ok(t) => t,
                Err(e) => {
                    self.recorder.set_terminated(saved);
                    return Err(e);
                }
            };
            let arm_term = self.recorder.terminated();
            if as_stmt {
                self.reject_discarded_future(bt, body_sp);
            } else if !arm_term {
                if let Some(exp) = expected {
                    if bt != exp
                        && !self.compile.types.is_err(bt)
                        && !self.compile.types.is_err(exp)
                        && !self.placeholder_mentions(bt)
                        && !self.placeholder_mentions(exp)
                    {
                        let base = format!(
                            "`when` arm is `{}`, `{}` expected",
                            self.ty_name(bt),
                            self.ty_name(exp)
                        );
                        let msg = match self.future_value_hint(bt, exp) {
                            Some(hint) => format!("{base} — {hint}"),
                            None => base,
                        };
                        self.compile.build.err(body_sp, msg);
                    }
                } else {
                    match result_ty {
                        None => result_ty = Some(bt),
                        Some(rt) => {
                            if bt != rt
                                && !self.compile.types.is_err(bt)
                                && !self.compile.types.is_err(rt)
                                && !self.placeholder_mentions(bt)
                                && !self.placeholder_mentions(rt)
                            {
                                self.compile.build.err(
                                    body_sp,
                                    format!(
                                        "`when` arms must agree: `{}` vs `{}`",
                                        self.ty_name(rt),
                                        self.ty_name(bt)
                                    ),
                                );
                            }
                        }
                    }
                }
            }
            all_terminate &= arm_term;
        }
        self.recorder.set_terminated(saved || all_terminate);
        if as_stmt {
            Ok(TY_NIL)
        } else if let Some(exp) = expected {
            Ok(exp)
        } else {
            Ok(result_ty.unwrap_or(TY_NIL))
        }
    }
}
