//! Used-struct calls: a consumer's `Logger.new(..)` / `b.append(..)` against a struct that compiled in another package — the plain-struct direct binding and the generic struct's mirror instantiation.

use crate::keyed::NativeTable;
use crate::pkg::body::*;
use crate::pkg::state::TcResult;

use crate::keyed::{BodyKey, CallTarget, MemberKey, MemberSig, NativeId, TypeKey};
impl<'a, 'b> FnCompiler<'a, 'b> {
    /// The signature of an foreign inherent method under the receiver's
    /// instantiation: the row's carried types spell the exporter's
    /// table — placeholder leaves (`#<param>`, and `#Self` for a
    /// generic struct's `Self`) substitute through the struct's concrete
    /// arguments (the instantiated self row for `#Self`), everything
    /// else resolves as carried (the `use_types` blocks registered the
    /// exporter's rows here).
    pub(super) fn foreign_sig(
        &mut self,
        ih: usize,
        midx: usize,
        subst: &[(rut_ir::Name, TypeId)],
        self_ty: Option<TypeId>,
    ) -> (Vec<TypeId>, TypeId) {
        let m = self.pkg_scope.foreign_inherents()[ih].methods[midx].clone();
        let (params, ret) = (m.params, m.ret);
        // the env keys are the method row's OWN carried Param rows (Law
        // 5's carried half) — the struct substitution binds them by the
        // row's parameter name, `self_ty` binds the carried `#Self`
        let mut spellings = params.clone();
        spellings.push(ret);
        let env = self.types.carried_subst_env(&spellings, subst, self_ty);
        let ptys = params
            .iter()
            .map(|&p| {
                self.types.subst_template_ty(
                    self.build,
                    self.pkg_scope,
                    self.names,
                    &mut AskCtx::new(self.inputs, self.pkg_scope, self.hosts),
                    p,
                    &env,
                )
            })
            .collect();
        let ret = self.types.subst_template_ty(
            self.build,
            self.pkg_scope,
            self.names,
            &mut AskCtx::new(self.inputs, self.pkg_scope, self.hosts),
            ret,
            &env,
        );
        (ptys, ret)
    }

    /// Instance-method call into an imported struct: the receiver register is
    /// compiled and bare; `subst` pairs the struct's generic parameters
    /// with the receiver's concrete arguments. A plain struct calls the
    /// exporter's fn; a generic struct mints the mirror.
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn compile_foreign_method_call(
        &mut self,
        ih: usize,
        midx: usize,
        subst: &[(rut_ir::Name, TypeId)],
        dname: Option<IdentId>,
        rt: TypeId,
        rreg: u16,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        _expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let m = self.pkg_scope.foreign_inherents()[ih].methods[midx].clone();
        let (name, func, mgen) = (m.name, m.fid, m.generics);
        // the method's own binder ids (the subst vec's key half)
        // a receiver call resolves a SELF-BEARING method: the receiver
        // IS the signature's params[0] (the one-signature law) — spelled
        // as the struct's self row. A self-less method is a static —
        // addressed by its owner, never through a receiver.
        // `find_foreign_inherent` matches by NAME only, so a used
        // struct's struct method reaches this arm; the local lane's
        // gate (inline.rs) spells the same diagnostic.
        let takes_self = self.types.exported_method_takes_self(
            self.pkg_scope.foreign_inherents()[ih].target,
            &self.pkg_scope.foreign_inherents()[ih].methods[midx],
        );
        if !takes_self {
            let owner = dname
                .map(|d| self.type_label_text(d))
                .unwrap_or_else(|| self.ty_name(rt).to_string());
            self.build.err(
                sp,
                format!(
                    "`{}` takes no `self` — call it as `{}::{}`, \
                     or spell `self` as its first parameter",
                    name.text, owner, name.text,
                ),
            );
            return Err(());
        }
        // a generic METHOD's own parameters join the struct's
        // substitution: explicit site arguments first (`source<i64>`),
        // else structural unification against the placeholder signature
        let mut full_subst = subst.to_vec();
        if !mgen.is_empty() && !generics.is_empty() {
            // the lane's law stands: an foreign generic method spells
            // ALL its binders (none spelled rides inference below) —
            // the house text, now at the list's own span
            if generics.len() != mgen.len() {
                let last_sp = self.at_any(generics[generics.len() - 1].any());
                let lo = self.at_any(generics[0].any()).span().lo;
                let hi = last_sp.span().hi;
                self.build.err(
                    last_sp.range(lo, hi),
                    format!(
                        "`{}` takes {} type argument(s), {} given",
                        name.text,
                        mgen.len(),
                        generics.len()
                    ),
                );
                return Err(());
            }
            for (g, node) in mgen.iter().zip(generics.iter()) {
                full_subst.push((g.clone(), self.resolve_type_now(*node)));
            }
        } else if !generics.is_empty() {
            // the closing lane: a non-generic foreign method (the
            // `log.warn<T>("..")` family) declares no binders — the
            // spelled list is the arity error, and each arg still
            // resolves as a type at its own span
            self.check_method_generics(&name.text, mgen.len(), &generics)?;
        }
        // arity is proven BEFORE any positional consumption: the lambda
        // and inference lanes below index the method's parameter list by
        // the call's argument index — the proof has one home, ahead of
        // both (free.rs and inline.rs already sit in this shape). The
        // receiver IS params[0] (the one-signature law): the site's args
        // exclude it.
        let mparams_len = self.pkg_scope.foreign_inherents()[ih].methods[midx]
            .params
            .len();
        if args.len() + 1 != mparams_len {
            self.build.err(
                sp,
                format!(
                    "call arity: {} args for {} params",
                    args.len(),
                    mparams_len - 1
                ),
            );
            return Err(());
        }
        if !mgen.is_empty() && generics.is_empty() {
            // the unannotated-lambda diagnosis (v1): a fully unannotated
            // lambda cannot drive the placeholder signature's unification
            // (its shape hint's `#leaf` placeholders would leak into the
            // checks) — diagnose with the fix, mirroring the local inline
            // path's gate
            let mparams = self.pkg_scope.foreign_inherents()[ih].methods[midx]
                .params
                .clone();
            for (i, a) in args.iter().enumerate() {
                let mentions_leaf = mparams
                    .get(i + 1)
                    .is_some_and(|&p| self.types.mentions_placeholder(p));
                if !mentions_leaf {
                    continue;
                }
                if let ExprRef::Lambda(lh) = *a {
                    let ln = lh.get(self.ast());
                    let (lps, lret) = (ln.params.clone(), ln.ret);
                    let fully_unannotated =
                        lps.iter().all(|p| self.param_ty(*p).is_none()) && lret.is_none();
                    if fully_unannotated {
                        let free_names = mgen
                            .iter()
                            .map(|g| g.text.to_string())
                            .collect::<Vec<_>>()
                            .join(", ");
                        let recv = dname
                            .map(|d| self.type_label_text(d))
                            .unwrap_or_else(|| self.ty_name(rt).to_string());
                        self.build.err(sp, format!(
                            "cannot infer `{}` of `{}::{}` from an unannotated lambda — annotate its parameters (`function(x: T) ..`) or spell the type argument (`::{}<{}>(..)`)",
                            free_names, recv, name.text, name.text, free_names,
                        ));
                        return Err(());
                    }
                }
            }
            // inference: compile args against the placeholder signature
            // (the receiver's own position excluded — the site's args
            // start at params[1]), binding the method's generics from
            // the arguments. The env keys are the method row's own
            // carried Param rows (Law 5).
            self.recorder.note_pre_args(args.len());
            let mparams = self.pkg_scope.foreign_inherents()[ih].methods[midx]
                .params
                .clone();
            let env0 = self.types.carried_subst_env(&mparams, &full_subst, None);
            let ptys0: Vec<TypeId> = mparams
                .iter()
                .skip(1)
                .map(|&p| {
                    self.types.subst_template_ty(
                        self.build,
                        self.pkg_scope,
                        self.names,
                        &mut AskCtx::new(self.inputs, self.pkg_scope, self.hosts),
                        p,
                        &env0,
                    )
                })
                .collect();
            let mut arg_tys: Vec<TypeId> = Vec::new();
            for (i, a) in args.iter().enumerate() {
                let hint = match self.types.table().kind(ptys0[i]) {
                    TyKind::Param { name } if mgen.iter().any(|g| g.id == name.id) => None,
                    _ => Some(ptys0[i]),
                };
                let t = self.compile_expr(*a, hint)?;
                arg_tys.push(t);
            }
            for (i, _a) in args.iter().enumerate() {
                let mut env = self.types.carried_subst_env(&mparams, &full_subst, None);
                self.infer_named_placeholders(ptys0[i], arg_tys[i], &mgen, &mut env, sp)?;
                // the merge walks the METHOD's parameter list, not the
                // env's hash order — the subst vec's argument ORDER is
                // positional downstream (an emitted ask's args read
                // it index-for-index), so it must be deterministic
                for g in &mgen {
                    if let Some(t) = self.types.env_arg(&env, g.id) {
                        if !full_subst.iter().any(|(n, _)| n.id == g.id) {
                            full_subst.push((g.clone(), t));
                        }
                    }
                }
            }
            for g in &mgen {
                if !full_subst.iter().any(|(n, _)| n.id == g.id) {
                    self.build.err(
                        sp,
                        format!(
                            "cannot infer generic parameter `{}` of `{}` — annotate the call",
                            g.text, name.text
                        ),
                    );
                    return Err(());
                }
            }
        }
        // the receiver IS the instantiation: `#Self` substitutes to it;
        // the method's own generics substitute through the same env
        let (ptys, ret_ty) = self.foreign_sig(ih, midx, &full_subst, Some(rt));
        // the method's own generics are in scope for nested calls
        // (`Vec.new()` inside `source<Vec<Todo>>(Vec.new())` sees
        // T → Vec<Todo> through the frame's substitution) — the env
        // swaps in WHOLE, the arguments compile under it (BC5)
        let saved = self.env.see_as(full_subst.clone(), self.env.self_ty());
        for (i, a) in args.iter().enumerate() {
            // the receiver IS params[0]: the site's args start at [1]
            let want = ptys[i + 1];
            let t = self.compile_expr(*a, Some(want))?;
            if !self.widens_val(*a, t, want) {
                self.build.err(
                    self.at_any(a.any()),
                    format!(
                        "argument {} is `{}`, `{}` expected",
                        i + 1,
                        self.ty_name(t),
                        self.ty_name(want)
                    ),
                );
            }
        }
        self.env.unsee(saved);
        // the v36 intrinsic table: an engine-implemented member lowers at
        // the call site from the export row's linkage (no body exists here)
        if let Some(r) = self.foreign_intrinsic_method(
            ih,
            midx,
            dname,
            rt,
            rreg,
            &[],
            &ptys,
            ret_ty,
            &name,
            &full_subst,
            takes_self,
            m.is_async,
            sp,
        )? {
            return Ok(r);
        }
        // the instantiation ask: a generic struct's method OR a generic
        // method on a plain struct — the bodies live in the owner
        let needs_mirror = dname.is_some() || !mgen.is_empty();
        let _fid = self.foreign_method_fid(dname, rt, &name, &full_subst, needs_mirror, func)?;
        self.record_foreign_method_target(
            ih,
            midx,
            rt,
            &full_subst,
            &ptys,
            ret_ty,
            takes_self,
            m.is_async,
            None,
        );
        // the parked-stack law's call shape: an async member mints a
        // cold future over its body (the row's `is_async` rides the
        // export row) — the pooled span IS the callee's parameter list,
        // receiver first
        if m.is_async {
            return Ok(crate::pkg::body::asyncfn::call::make_future(self, ret_ty));
        }
        Ok(ret_ty)
    }

    /// The call target of an imported struct's method: a plain struct's
    /// exporter fn, a template row's placeholder mint, or an emitted body
    /// beside its owner.
    #[allow(clippy::too_many_arguments)]
    fn foreign_method_fid(
        &mut self,
        dname: Option<IdentId>,
        rt: TypeId,
        name: &rut_ir::Name,
        full_subst: &[(rut_ir::Name, TypeId)],
        needs_mirror: bool,
        func: u32,
    ) -> TcResult<u32> {
        let _ = (dname, rt, name, full_subst, needs_mirror);
        Ok(func)
    }

    /// The struct's substitution: an imported generic struct pairs its template
    /// parameters with the site's arguments, in the row's own order.
    pub(super) fn foreign_struct_subst(
        &self,
        dname: Option<IdentId>,
        struct_args: &[TypeId],
    ) -> Vec<(rut_ir::Name, TypeId)> {
        match dname.and_then(|d| self.pkg_scope.foreign_generics_of().get(&d)) {
            Some(g) => g
                .params
                .iter()
                .cloned()
                .zip(struct_args.iter().cloned())
                .collect(),
            None => vec![],
        }
    }

    /// Struct-method call through an imported struct's name
    /// (`Logger.new(..)`, `Box<T>.new()`): project the member once, then
    /// emit the direct call — the pool span is the callee's whole
    /// parameter list (a receiver-bearing member's first argument IS
    /// the receiver). `struct_args` carries the generic struct's
    /// resolved arguments (empty for a plain struct).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn compile_foreign_struct_method_call(
        &mut self,
        ih: usize,
        midx: usize,
        dname: Option<IdentId>,
        struct_args: Vec<TypeId>,
        self_ty: Option<TypeId>,
        member_generics: &[TyRef],
        args: Vec<ExprRef>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let proj = self.project_foreign_member(
            ih,
            midx,
            dname,
            &struct_args,
            self_ty.unwrap_or(TY_NIL),
            member_generics,
            sp,
            false,
        )?;
        if args.len() != proj.ptys.len() {
            self.build.err(
                sp,
                format!(
                    "call arity: {} args for {} params",
                    args.len(),
                    proj.ptys.len()
                ),
            );
            return Err(());
        }
        let mut arg_tys: Vec<TypeId> = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let t = self.compile_expr(*a, Some(proj.ptys[i]))?;
            arg_tys.push(t);
        }
        self.finish_foreign_struct_method_call(
            ih,
            midx,
            dname,
            struct_args,
            self_ty,
            member_generics,
            arg_tys,
            sp,
        )
    }

    /// The call's tail over ALREADY-compiled arguments: the projection,
    /// the widening checks, and the emission. The static generic-struct
    /// arm compiles arguments once — it must infer the struct's type
    /// arguments from them (`Weak::new(5)` binds `T := i32`) before the
    /// projection can name the instantiation.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finish_foreign_struct_method_call(
        &mut self,
        ih: usize,
        midx: usize,
        dname: Option<IdentId>,
        struct_args: Vec<TypeId>,
        self_ty: Option<TypeId>,
        member_generics: &[TyRef],
        arg_tys: Vec<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // the receiver IS params[0] (the one-signature law) — and the
        // static spelling passes it as the first argument
        let takes_self = self.types.exported_method_takes_self(
            self.pkg_scope.foreign_inherents()[ih].target,
            &self.pkg_scope.foreign_inherents()[ih].methods[midx],
        );
        let proj = self.project_foreign_member(
            ih,
            midx,
            dname,
            &struct_args,
            self_ty.unwrap_or(TY_NIL),
            member_generics,
            sp,
            false,
        )?;
        if arg_tys.len() != proj.ptys.len() {
            self.build.err(
                sp,
                format!(
                    "call arity: {} args for {} params",
                    arg_tys.len(),
                    proj.ptys.len()
                ),
            );
            return Err(());
        }
        for (i, t) in arg_tys.iter().enumerate() {
            if !self.widens(*t, proj.ptys[i]) {
                self.build.err(
                    sp,
                    format!(
                        "argument {} is `{}`, `{}` expected",
                        i + 1,
                        self.ty_name(*t),
                        self.ty_name(proj.ptys[i])
                    ),
                );
            }
        }
        // the v36 intrinsic table: the static (type-qualified) member
        // lowers from the export row's linkage; `Weak::new` and
        // `StackTrace::capture` are the members that arrive here.
        if self.pkg_scope.foreign_inherents()[ih].is_intrinsic {
            let mname = self.pkg_scope.foreign_inherents()[ih].methods[midx].name.id;
            let owner = dname.unwrap_or_else(|| {
                self.types
                    .table()
                    .type_at(self_ty.unwrap_or(TY_NIL))
                    .name
                    .id
            });
            let recv = takes_self.then_some(0);
            let cptys = if takes_self {
                &proj.ptys[1..]
            } else {
                proj.ptys.as_slice()
            };
            let native = NativeTable::get().lookup(Some(owner), mname).map(|e| e.id);
            self.record_foreign_method_target(
                ih,
                midx,
                self_ty.unwrap_or(TY_NIL),
                &proj.subst,
                &proj.ptys,
                proj.ret,
                takes_self,
                false,
                native,
            );
            match self.lower_intrinsic_method(owner, mname, recv, &[], cptys, proj.ret, sp) {
                Some(r) => return r,
                None => {
                    self.build.err(
                        sp,
                        format!(
                            "`{}::{}` has no intrinsic lowering",
                            self.type_label_text(owner),
                            self.method_label_text(owner, mname)
                        ),
                    );
                    return Err(());
                }
            }
        }
        let _fid = proj.mint();
        self.record_foreign_method_target(
            ih,
            midx,
            self_ty.unwrap_or(TY_NIL),
            &proj.subst,
            &proj.ptys,
            proj.ret,
            takes_self,
            false,
            None,
        );
        // the pool span is the callee's whole parameter list: a
        // receiver-bearing member's first argument IS the receiver
        Ok(proj.ret)
    }

    #[allow(clippy::too_many_arguments)] // the resolved call facts — plumbing
    pub(crate) fn foreign_member_key(
        &self,
        ih: usize,
        midx: usize,
        receiver: TypeId,
        subst: &[(rut_ir::Name, TypeId)],
        ptys: &[TypeId],
        ret: TypeId,
        takes_self: bool,
        is_async: bool,
        native: Option<NativeId>,
    ) -> Option<MemberKey> {
        let row = self.pkg_scope.foreign_inherents().get(ih)?;
        let m = row.methods.get(midx)?;
        let owner = row.owner.clone()?;
        let member = row.method_keys.get(midx).and_then(|k| k.clone())?;
        let type_args: Vec<TypeKey> = subst.iter().map(|(_, t)| self.types.key_of(*t)).collect();
        let sig = MemberSig {
            generics: m.generics.clone(),
            takes_self,
            params: ptys.iter().map(|t| self.types.key_of(*t)).collect(),
            ret: self.types.key_of(ret),
            is_async,
            marker: if m.marker == rut_ir::program::MARKER_DISPOSAL {
                Some(rut_ir::Name::new(sym::DISPOSAL_MARKER, "disposal"))
            } else {
                None
            },
            requires: Vec::new(),
            vis: FieldVis::Pub,
        };
        let body = match native {
            Some(id) => Some(BodyKey::EngineNative(id)),
            None => Some(BodyKey::Node {
                node: member.clone(),
                type_args: type_args.clone(),
            }),
        };
        Some(MemberKey {
            owner,
            member,
            receiver: self.types.key_of(receiver),
            type_args,
            sig,
            body,
        })
    }

    #[allow(clippy::too_many_arguments)] // the resolved call facts — plumbing
    pub(crate) fn record_foreign_method_target(
        &mut self,
        ih: usize,
        midx: usize,
        receiver: TypeId,
        subst: &[(rut_ir::Name, TypeId)],
        ptys: &[TypeId],
        ret: TypeId,
        takes_self: bool,
        is_async: bool,
        native: Option<NativeId>,
    ) {
        if let Some(mk) = self.foreign_member_key(
            ih, midx, receiver, subst, ptys, ret, takes_self, is_async, native,
        ) {
            self.recorder.note_target(CallTarget::Method(mk));
        }
        self.recorder.note_async(is_async);
    }

    #[allow(clippy::too_many_arguments)] // the resolved call facts — plumbing
    pub(crate) fn foreign_intrinsic_method(
        &mut self,
        ih: usize,
        midx: usize,
        dname: Option<IdentId>,
        rt: TypeId,
        rreg: u16,
        aregs: &[u16],
        ptys: &[TypeId],
        ret_ty: TypeId,
        name: &rut_ir::Name,
        full_subst: &[(rut_ir::Name, TypeId)],
        takes_self: bool,
        is_async: bool,
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if !self.pkg_scope.foreign_inherents()[ih].is_intrinsic {
            return Ok(None);
        }
        let owner = dname.unwrap_or_else(|| self.types.table().type_at(rt).name.id);
        let native = NativeTable::get()
            .lookup(Some(owner), name.id)
            .map(|e| e.id);
        self.record_foreign_method_target(
            ih, midx, rt, full_subst, ptys, ret_ty, takes_self, is_async, native,
        );
        match self.lower_intrinsic_method(owner, name.id, Some(rreg), aregs, &ptys[1..], ret_ty, sp)
        {
            Some(r) => Ok(Some(r?)),
            None => {
                self.build.err(
                    sp,
                    format!(
                        "`{}::{}` has no intrinsic lowering",
                        self.type_label_text(owner),
                        name.text
                    ),
                );
                Err(())
            }
        }
    }
}
