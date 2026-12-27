//! `when`: the statement and expression lowering, the arm-unification hints, exhaustiveness, and the pattern tests.

use super::*;
use crate::pkg::state::{float_suffix_ty, int_suffix_ty};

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
        let st = self.compile_expr(scrut, None)?;
        // arm type unification (statement-when: nil). The hint scans
        // for the first arm that SPELLS a value (a literal, a block
        // tail): an unhintable first arm (a call, a path) no longer
        // demotes the whole when to nil.
        let result_ty = if let Some(e) = expected {
            e
        } else {
            let mut t = TY_NIL;
            for a in arms {
                t = self.expr_type_hint(a.get(self.ast()).body);
                if t != TY_NIL {
                    break;
                }
            }
            t
        };
        // exhaustiveness + duplicates — enforced BEFORE the arms run, so
        // the verdict below may assume every path enters some arm
        self.check_when_exhaustive(st, arms, sp)?;
        // definite-return: conservative AND over the arms — one
        // fall-through arm leaves the when's end reachable
        let mut all_terminate = !arms.is_empty();
        for arm in arms {
            let arm = *arm;
            let (pats, body) = {
                let n = arm.get(self.ast());
                (n.pats.clone(), n.body)
            };
            for p in pats.iter() {
                self.compile_pattern_test(*p, st, sp)?;
            }
            // per-arm snapshot/clear: the body's verdict is its own
            let arm_saved = self.recorder.terminated();
            self.recorder.set_terminated(false);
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
            all_terminate &= self.recorder.terminated();
            self.recorder.set_terminated(arm_saved);
            if result_ty != TY_NIL {
                // the quiet-audit law: a poison arm or result type
                // already diagnosed at its own failure — the agreement
                // verdict against `<err>` stays silent; a placeholder
                // side defers to the instantiating compile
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
        }
        if as_stmt {
            self.recorder.set_terminated(all_terminate);
        }
        if result_ty != TY_NIL {
            Ok(result_ty)
        } else {
            Ok(TY_NIL)
        }
    }

    pub(crate) fn expr_type_hint(&mut self, node: ExprRef) -> TypeId {
        // best-effort type for when-arm unification without full inference:
        // literals only; otherwise first arm decides later via compile
        match node {
            ExprRef::Lit(lh) => match &lh.get(self.ast()).lit {
                Lit::Int(_, s) => s.map(int_suffix_ty).unwrap_or(TY_I32),
                Lit::Float(_, s) => s.map(float_suffix_ty).unwrap_or(TY_F32),
                Lit::Str(_) | Lit::RawStr(_) => TY_STR,
                Lit::Bool(_) => TY_BOOL,
                Lit::Nil => TY_NIL,
            },
            // a block hints at its tail (the block value law)
            ExprRef::Block(bh) => bh
                .get(self.ast())
                .tail
                .map_or(TY_NIL, |t| self.expr_type_hint(t)),
            // an if ATOM hints at its then arm's tail (the completing-arm
            // law; the compile-time agreement check does the rest)
            ExprRef::If(ih) => ih
                .get(self.ast())
                .then
                .get(self.ast())
                .tail
                .map_or(TY_NIL, |t| self.expr_type_hint(t)),
            ExprRef::Record(sh) => self.resolve_type_now(sh.get(self.ast()).ty),
            _ => TY_NIL,
        }
    }

    pub(crate) fn check_when_exhaustive(
        &mut self,
        scrut_ty: TypeId,
        arms: &[Handle<WhenArmNode>],
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        #[derive(PartialEq)]
        enum PatKey {
            Else,
            Lit(String),
            Path(Vec<rut_ast::Name>),
            Wild,
        }
        let mut has_else = false;
        let mut seen: Vec<PatKey> = Vec::new();
        for a in arms {
            for p in a.get(self.ast()).pats.clone() {
                let key = match p {
                    PatRef::Else(_) => {
                        has_else = true;
                        PatKey::Else
                    }
                    PatRef::Lit(lh) => PatKey::Lit(format!("{:?}", lh.get(self.ast()).expr)),
                    PatRef::Path(ph) => {
                        PatKey::Path(ph.get(self.ast()).segs.iter().map(|s| s.name).collect())
                    }
                    PatRef::Wild(_) => PatKey::Wild,
                    PatRef::Error(_) => continue,
                };
                if seen.contains(&key) && !matches!(key, PatKey::Else) {
                    let key_text = match &key {
                        PatKey::Else => "else".to_string(),
                        PatKey::Lit(s) => s.clone(),
                        PatKey::Path(ids) => ids
                            .iter()
                            .map(|id| self.spelling(*id))
                            .collect::<Vec<_>>()
                            .join("::"),
                        PatKey::Wild => "_".to_string(),
                    };
                    self.compile.build.err(
                        self.at_any(p.any()),
                        format!("duplicate pattern `{key_text}`"),
                    );
                }
                seen.push(key);
            }
        }
        if !has_else {
            // the quiet-audit law: a poison scrutinee already diagnosed
            // at its own failure — every verdict below consults the
            // scrutinee's shape, and all of them stay silent on `<err>`
            if self.compile.types.is_err(scrut_ty) {
                return Ok(());
            }
            // the check's placeholder world: exhaustiveness depends on
            // the scrutinee's concrete kind — defer to the instantiating
            // compile
            if self.placeholder_mentions(scrut_ty) {
                return Ok(());
            }
            if let TyKind::Enum { members } = self.compile.types.table().kind(scrut_ty).clone() {
                for (m, _v) in &members {
                    if !seen
                        .iter()
                        .any(|k| matches!(k, PatKey::Path(ids) if ids.last().is_some_and(|n| n.ident == m.id)))
                    {
                        let mtext = m.text.as_ref();
                        self.compile.build.err(
                            sp,
                            format!(
                                "`when` over an enum must be exhaustive — `{mtext}` is not covered and there is no `else` arm"
                            ),
                        );
                        return Err(());
                    }
                }
            } else if scrut_ty != TY_BOOL {
                self.compile.build.err(
                    sp,
                    format!(
                        "`when` over `{}` needs an `else` arm — only enums are enumerable",
                        self.ty_name(scrut_ty)
                    ),
                );
                return Err(());
            } else {
                // bool: covered iff true and false appear
                if !seen
                    .iter()
                    .any(|k| matches!(k, PatKey::Lit(s) if s == "Bool(true)"))
                    || !seen
                        .iter()
                        .any(|k| matches!(k, PatKey::Lit(s) if s == "Bool(false)"))
                {
                    self.compile
                        .build
                        .err(sp, "`when` over `bool` must cover `true` and `false`");
                    return Err(());
                }
            }
        }
        Ok(())
    }

    /// A dep-namespace enum member pattern (`reflect::Kind::Struct`):
    /// the head is a foreign namespace binding, interior segments walk
    /// namespace children, the penultimate segment names an enum in that
    /// surface and the leaf its member. `None` = the head binds no dep
    /// namespace (the caller's fall-through stays).
    fn dep_enum_pattern(
        &mut self,
        segs: &[rut_ast::PathSeg],
        scrut_ty: TypeId,
        sp: ModuleFileSpan,
    ) -> Option<TcResult<()>> {
        if segs.len() < 3 {
            return None;
        }
        let mut dm = self
            .compile
            .scope
            .find_foreign_mod(self.module(), segs[0].name.ident)?;
        if let Some(key) = dm.gated {
            self.compile.build.err(sp, crate::pkg::scope::gate_msg(key));
            return Some(Err(()));
        }
        for seg in &segs[1..segs.len() - 2] {
            match dm.children.get(&seg.name.ident).cloned() {
                Some(child) => {
                    if let Some(key) = child.gated {
                        self.compile.build.err(sp, crate::pkg::scope::gate_msg(key));
                        return Some(Err(()));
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
                    return Some(Err(()));
                }
            }
        }
        let ename_sp = segs[segs.len() - 2].name;
        let mname_sp = segs[segs.len() - 1].name;
        let &ety = dm.types.get(&ename_sp.ident)?;
        let TyKind::Enum { members } = self.compile.types.table().kind(ety).clone() else {
            return None;
        };
        if ety != scrut_ty {
            self.compile.build.err(
                sp,
                format!(
                    "`when` pattern `{}` does not match the scrutinee type `{}`",
                    self.spelling(ename_sp),
                    self.ty_name(scrut_ty)
                ),
            );
            return Some(Err(()));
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
            return Some(Err(()));
        };
        self.recorder.note_pattern(crate::typed::PatternPlan::Enum {
            enum_ty: self.compile.types.key_of(scrut_ty),
            member: i as u32,
        });
        Some(Ok(()))
    }

    /// Emit the match test for one pattern; returns the bool reg.
    pub(crate) fn compile_pattern_test(
        &mut self,
        p: PatRef,
        scrut_ty: TypeId,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        // the quiet-audit law: a poison scrutinee already diagnosed at
        // its own failure — every pattern arm below consults the
        // scrutinee's shape, and all of them stay silent on `<err>`
        // (the test cannot lower; the arm's body never compiles)
        if self.compile.types.is_err(scrut_ty) {
            return Err(());
        }
        // the check's placeholder world: a pattern test against a
        // `#<param>` scrutinee defers to the instantiating compile
        if self.placeholder_mentions(scrut_ty) {
            self.recorder.note_pattern(crate::typed::PatternPlan::Never);
            return Ok(());
        }
        match p {
            PatRef::Else(_) | PatRef::Wild(_) => {
                self.recorder
                    .note_pattern(crate::typed::PatternPlan::Always);
                Ok(())
            }
            PatRef::Lit(lh) => {
                // the pattern holds a literal expression node
                let lit = match lh.get(self.ast()).expr {
                    ExprRef::Lit(eh) => eh.get(self.ast()).lit.clone(),
                    _ => {
                        self.compile.build.err(sp, "pattern literal expected");
                        return Err(());
                    }
                };
                let lty = self.load_lit(lit.clone(), Some(scrut_ty), sp)?;
                self.recorder.note_pattern(crate::typed::PatternPlan::Lit {
                    lit: crate::typed::LitVal::from(lit),
                    ty: self.compile.types.key_of(lty),
                    scrut_ty: self.compile.types.key_of(scrut_ty),
                });
                match self.compile.types.table().kind(scrut_ty).clone() {
                    TyKind::Prim(_) | TyKind::Str => {}
                    _ => {
                        self.compile
                            .build
                            .err(sp, "this literal pattern cannot match the scrutinee type");
                    }
                }
                Ok(())
            }
            PatRef::Path(ph) => {
                let segs = &ph.get(self.ast()).segs;
                // enum member
                if segs.len() == 2 {
                    let ename_sp = segs[0].name;
                    let mname_sp = segs[1].name;
                    let ename = ename_sp.ident;
                    let mname = mname_sp.ident;
                    // a LOCAL enum's decl or a USED enum's binding — the
                    // same members the member-path expression reads; the
                    // local half resolves in the CURRENT module (phase 3),
                    // the own-package import lane between (the target
                    // module's enum, the crossing predicate gating)
                    let enum_hit: Option<(TypeId, Vec<(IdentId, i64)>)> = if let Some(e) = self
                        .compile
                        .build
                        .enum_in(&self.compile.scope, self.module(), ename)
                        .cloned()
                    {
                        let ety = self.compile.types.decl_ty(&e);
                        let members: Vec<(IdentId, i64)> =
                            match self.compile.types.table().kind(ety) {
                                TyKind::Enum { members } => {
                                    members.iter().map(|(m, v)| (m.id, *v)).collect()
                                }
                                _ => vec![],
                            };
                        Some((ety, members))
                    } else if let Some(target) =
                        self.compile.scope.own_import_target(self.module(), ename)
                    {
                        match self
                            .compile
                            .build
                            .enum_in(&self.compile.scope, target, ename)
                        {
                            Some(e) => {
                                let ety = self.compile.types.decl_ty(e);
                                let from = self.module();
                                if !self.compile.scope.vis_crosses(from, target, e.vis) {
                                    self.compile.build.err(
                                        sp,
                                        format!(
                                            "`{}::{}` — {}",
                                            self.compile.scope.modules().name(target),
                                            self.spelling(ename_sp),
                                            self.compile.scope.vis_hint(
                                                self.spelling(ename_sp),
                                                from,
                                                target,
                                                e.vis
                                            )
                                        ),
                                    );
                                    return Err(());
                                }
                                let members: Vec<(IdentId, i64)> =
                                    match self.compile.types.table().kind(ety) {
                                        TyKind::Enum { members } => {
                                            members.iter().map(|(m, v)| (m.id, *v)).collect()
                                        }
                                        _ => vec![],
                                    };
                                Some((ety, members))
                            }
                            None => None,
                        }
                    } else {
                        // the per-file key IS the gate
                        self.compile.scope.find_foreign_enum(self.module(), ename)
                    };
                    if let Some((ety, members)) = enum_hit {
                        if ety == scrut_ty {
                            let midx = members.iter().position(|&(m, _)| m == mname);
                            match midx {
                                Some(i) => {
                                    self.recorder.note_pattern(crate::typed::PatternPlan::Enum {
                                        enum_ty: self.compile.types.key_of(scrut_ty),
                                        member: i as u32,
                                    });
                                    return Ok(());
                                }
                                None => {
                                    self.compile.build.err(
                                        sp,
                                        format!(
                                            "`{}` is not a member of {}",
                                            self.spelling(mname_sp),
                                            self.spelling(ename_sp)
                                        ),
                                    );
                                }
                            }
                        } else {
                            self.compile.build.err(
                                sp,
                                format!(
                                    "`when` pattern `{}` does not match the scrutinee type `{}`",
                                    self.spelling(ename_sp),
                                    self.ty_name(scrut_ty)
                                ),
                            );
                        }
                    }
                }
                if segs.len() == 1 {
                    // bare member of the scrutinee's own enum
                    if let TyKind::Enum { members } =
                        self.compile.types.table().kind(scrut_ty).clone()
                    {
                        let mname = segs[0].name.ident;
                        if let Some(i) = members.iter().position(|(m, _)| m.id == mname) {
                            self.recorder.note_pattern(crate::typed::PatternPlan::Enum {
                                enum_ty: self.compile.types.key_of(scrut_ty),
                                member: i as u32,
                            });
                            return Ok(());
                        }
                    }
                    self.compile.build.err(sp, "unknown pattern");
                }
                // a dep-namespace enum member path (`reflect::Kind::Struct`)
                if let Some(r) = self.dep_enum_pattern(segs, scrut_ty, sp) {
                    return r;
                }
                self.compile.build.err(
                    sp,
                    "patterns in this build: enum members, literals, and `else`",
                );
                Err(())
            }
            PatRef::Error(_) => {
                // a broken tree never lowers — the compile lanes refuse
                // on !ast.is_clean() first; unreachable in practice
                self.compile.build.err(sp, "malformed pattern");
                Err(())
            }
        }
    }
}
