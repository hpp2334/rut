//! Used-struct calls (the linkable-structs phase): a consumer's
//! `Logger.new(..)` / `b.append(..)` against a struct that compiled in
//! another package. A PLAIN struct's method binds the exporter's
//! scope-qualified fn directly (the surface row carries it, link
//! rebases it — the extern-fn law). A GENERIC struct's method mints a
//! MIRROR instantiation (`Ctx::mirror_inst`): the bodyless stub's
//! ledger row names the declaring package as owner, so link redirects
//! the call onto the owner's compiled copy — instantiation is owned by
//! the declaring package, consumers request.

use crate::check::TcResult;
use crate::lir::expr::MemberProj;
use crate::lir::*;
use std::collections::HashMap;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// The signature of an extern inherent method under the receiver's
    /// instantiation: the row's carried types spell the exporter's
    /// table — placeholder leaves (`#<param>`, and `#Self` for a
    /// generic struct's `Self`) substitute through the struct's concrete
    /// arguments (the instantiated self row for `#Self`), everything
    /// else resolves as carried (the `use_types` blocks registered the
    /// exporter's rows here).
    fn extern_sig(
        &mut self,
        ih: usize,
        midx: usize,
        subst: &[(IdentId, TypeId)],
        self_ty: Option<TypeId>,
    ) -> (Vec<TypeId>, TypeId) {
        let mut env: HashMap<String, TypeId> = subst
            .iter()
            .map(|(g, t)| (format!("#{}", self.ctx.name(*g)), *t))
            .collect();
        if let Some(s) = self_ty {
            env.insert("#Self".to_string(), s);
        }
        let m = self.ctx.extern_inherents[ih].methods[midx].clone();
        let (params, ret) = (m.params, m.ret);
        let ptys = params
            .iter()
            .map(|&p| self.ctx.subst_template_ty(p, &env))
            .collect();
        let ret = self.ctx.subst_template_ty(ret, &env);
        (ptys, ret)
    }

    /// Instance-method call into a used struct: the receiver register is
    /// compiled and bare; `subst` pairs the struct's generic parameters
    /// with the receiver's concrete arguments. A plain struct calls the
    /// exporter's fn; a generic struct mints the mirror.
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn compile_extern_method_call(
        &mut self,
        ih: usize,
        midx: usize,
        subst: &[(IdentId, TypeId)],
        dname: Option<IdentId>,
        rt: TypeId,
        rreg: u16,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        _expected: Option<TypeId>,
        sp: rut_lexer::span::Span,
    ) -> TcResult<TypeId> {
        let m = self.ctx.extern_inherents[ih].methods[midx].clone();
        let (name, func, mgen) = (m.name, m.local, m.generics);
        // a receiver call resolves a SELF-BEARING method: the receiver
        // IS the signature's params[0] (the one-signature law) — spelled
        // as the struct's self row. A self-less method is a static —
        // addressed by its owner, never through a receiver.
        // `find_extern_inherent` matches by NAME only, so a used
        // struct's struct method reaches this arm; the local lane's
        // gate (inline.rs) spells the same diagnostic.
        let takes_self = self.ctx.surface_method_takes_self(
            self.ctx.extern_inherents[ih].target,
            &self.ctx.extern_inherents[ih].methods[midx],
        );
        if !takes_self {
            let owner = dname
                .map(|d| self.ctx.name(d).to_string())
                .unwrap_or_else(|| self.ctx.type_name(rt).to_string());
            self.ctx.err(
                sp,
                format!(
                    "`{}` takes no `self` — call it as `{}::{}`, \
                     or spell `self` as its first parameter",
                    self.ctx.name(name),
                    owner,
                    self.ctx.name(name),
                ),
            );
            return Err(());
        }
        // a generic METHOD's own parameters join the struct's
        // substitution: explicit site arguments first (`source<i64>`),
        // else structural unification against the placeholder signature
        let mut full_subst = subst.to_vec();
        if !mgen.is_empty() && !generics.is_empty() {
            // the lane's law stands: an extern generic method spells
            // ALL its binders (none spelled rides inference below) —
            // the house text, now at the list's own span
            if generics.len() != mgen.len() {
                let lo = generics[0].span(self.ctx.ast).lo;
                let hi = generics[generics.len() - 1].span(self.ctx.ast).hi;
                self.ctx.err(
                    rut_lexer::span::Span::new(lo, hi),
                    format!(
                        "`{}` takes {} type argument(s), {} given",
                        self.ctx.name(name),
                        mgen.len(),
                        generics.len()
                    ),
                );
                return Err(());
            }
            for (g, node) in mgen.iter().zip(generics.iter()) {
                full_subst.push((*g, self.resolve_type_now(*node)));
            }
        } else if !generics.is_empty() {
            // the closing lane: a non-generic extern method (the
            // `log.warn<T>("..")` family) declares no binders — the
            // spelled list is the arity error, and each arg still
            // resolves as a type at its own span
            self.check_method_generics(name, mgen.len(), &generics)?;
        }
        // arity is proven BEFORE any positional consumption: the lambda
        // and inference lanes below index the method's parameter list by
        // the call's argument index — the proof has one home, ahead of
        // both (free.rs and inline.rs already sit in this shape). The
        // receiver IS params[0] (the one-signature law): the site's args
        // exclude it.
        let mparams_len = self.ctx.extern_inherents[ih].methods[midx].params.len();
        if args.len() + 1 != mparams_len {
            self.ctx.err(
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
            let mparams = self.ctx.extern_inherents[ih].methods[midx].params.clone();
            for (i, a) in args.iter().enumerate() {
                let mentions_leaf = mparams
                    .get(i + 1)
                    .is_some_and(|&p| self.ctx.type_name(p).to_string().contains('#'));
                if !mentions_leaf {
                    continue;
                }
                if let ExprRef::Lambda(lh) = *a {
                    let ln = lh.get(self.ctx.ast);
                    let (lps, lret) = (ln.params.clone(), ln.ret);
                    let fully_unannotated =
                        lps.iter().all(|p| self.ctx.param_ty(*p).is_none()) && lret.is_none();
                    if fully_unannotated {
                        let free_names = mgen
                            .iter()
                            .map(|g| self.ctx.name(*g).to_string())
                            .collect::<Vec<_>>()
                            .join(", ");
                        let recv = dname
                            .map(|d| self.ctx.name(d).to_string())
                            .unwrap_or_else(|| self.ctx.type_name(rt).to_string());
                        self.ctx.err(sp, format!(
                            "cannot infer `{}` of `{}::{}` from an unannotated lambda — annotate its parameters (`fn(x: T) ..`) or spell the type argument (`::{}<{}>(..)`)",
                            free_names, recv, self.ctx.name(name), self.ctx.name(name), free_names,
                        ));
                        return Err(());
                    }
                }
            }
            // inference: compile args against the placeholder signature
            // (the receiver's own position excluded — the site's args
            // start at params[1]), binding the method's generics from
            // the arguments
            let env0: HashMap<String, TypeId> = full_subst
                .iter()
                .map(|(g, t)| (format!("#{}", self.ctx.name(*g)), *t))
                .collect();
            let mparams = self.ctx.extern_inherents[ih].methods[midx].params.clone();
            let ptys0: Vec<TypeId> = mparams
                .iter()
                .skip(1)
                .map(|&p| self.ctx.subst_template_ty(p, &env0))
                .collect();
            let mut arg_tys = Vec::new();
            for (i, a) in args.iter().enumerate() {
                let hint = if self.ctx.template_leaf(ptys0[i], &mgen) {
                    None
                } else {
                    Some(ptys0[i])
                };
                let t = self.compile_expr(*a, hint)?;
                arg_tys.push(t);
            }
            for (i, _a) in args.iter().enumerate() {
                let mut env: HashMap<String, TypeId> = full_subst
                    .iter()
                    .map(|(g, t)| (format!("#{}", self.ctx.name(*g)), *t))
                    .collect();
                self.infer_named_placeholders(ptys0[i], arg_tys[i], &mgen, &mut env, sp)?;
                // the merge walks the METHOD's parameter list, not the
                // env's hash order — the subst vec's argument ORDER is
                // positional downstream (a mirror request's args read
                // it index-for-index), so it must be deterministic
                for g in &mgen {
                    let key = format!("#{}", self.ctx.name(*g));
                    if let Some(&t) = env.get(&key) {
                        if !full_subst.iter().any(|(n, _)| n == g) {
                            full_subst.push((*g, t));
                        }
                    }
                }
            }
            for g in &mgen {
                if !full_subst.iter().any(|(n, _)| n == g) {
                    self.ctx.err(
                        sp,
                        format!(
                            "cannot infer generic parameter `{}` of `{}` — annotate the call",
                            self.ctx.name(*g),
                            self.ctx.name(name)
                        ),
                    );
                    return Err(());
                }
            }
        }
        // the receiver IS the instantiation: `#Self` substitutes to it;
        // the method's own generics substitute through the same env
        let (ptys, ret_ty) = self.extern_sig(ih, midx, &full_subst, Some(rt));
        // the method's own generics are in scope for nested calls
        // (`Vec.new()` inside `source<Vec<Todo>>(Vec.new())` sees
        // T → Vec<Todo> through self.subst)
        let saved_subst = std::mem::replace(&mut self.subst, full_subst.clone());
        let mut aregs = Vec::new();
        for (i, a) in args.iter().enumerate() {
            // the receiver IS params[0]: the site's args start at [1]
            let want = ptys[i + 1];
            let t = self.compile_expr(*a, Some(want))?;
            if !self.widens_val(*a, t, want) {
                self.ctx.err(
                    a.span(self.ctx.ast),
                    format!(
                        "argument {} is `{}`, `{}` expected",
                        i + 1,
                        self.ctx.type_name(t),
                        self.ctx.type_name(want)
                    ),
                );
            }
            aregs.push(self.last_reg);
        }
        self.subst = saved_subst;
        // the v36 intrinsic table: an engine-implemented member lowers at
        // the call site from the surface linkage (no body exists here)
        if self.ctx.extern_inherents[ih].is_intrinsic {
            let owner = dname.unwrap_or_else(|| self.ctx.types.type_at(rt).name);
            match self.lower_intrinsic_method(owner, name, Some(rreg), &aregs, &ptys, ret_ty, sp) {
                Some(r) => return r,
                None => {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}::{}` has no intrinsic lowering",
                            self.ctx.name(owner),
                            self.ctx.name(name)
                        ),
                    );
                    return Err(());
                }
            }
        }
        let dst = if ret_ty == TY_NIL {
            None
        } else {
            Some(self.new_reg(ret_ty))
        };
        // the mirror request: a generic struct's method OR a generic
        // method on a plain struct — the bodies live in the owner
        let needs_mirror = dname.is_some() || !mgen.is_empty();
        let fid = if needs_mirror {
            let data = dname.unwrap_or_else(|| self.ctx.types.type_at(rt).name);
            let inst = crate::check::Inst {
                key: crate::check::FnKey::Method { data, name },
                subst: full_subst.iter().map(|(g, t)| (*g, *t)).collect(),
                iface_origins: vec![],
            };
            self.ctx.mirror_inst(inst)
        } else {
            func
        };
        {
            let (argv_off, argc) = self.pool_recv_args(rreg, &(aregs));
            self.emit(
                Op::Call {
                    func: fid,
                    argv_off,
                    argc,
                    dst: opt_reg(dst),
                },
                sp.lo,
            );
        }
        Ok(ret_ty)
    }

    /// A used GENERIC fn (`decode_json<i64>(s)`): the type arguments
    /// resolve from the site's explicit list, else unify structurally
    /// against the placeholder signature (`#T` leaves bind; wrappers
    /// recurse); the mirror instantiation's ledger row names the owner,
    /// so link binds the call to the owner's monomorphized body.
    pub(crate) fn compile_extern_generic_fn_call(
        &mut self,
        name: IdentId,
        gf: &crate::check::ExternGenericFn,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: rut_lexer::span::Span,
    ) -> TcResult<TypeId> {
        if generics.len() > gf.params.len() {
            self.ctx.err(
                sp,
                format!(
                    "`{}` takes {} type argument(s), {} given",
                    self.ctx.name(name),
                    gf.params.len(),
                    generics.len()
                ),
            );
            return Err(());
        }
        let mut env: HashMap<String, TypeId> = HashMap::new();
        for (p, g) in gf.params.iter().zip(generics.iter()) {
            env.insert(format!("#{}", self.ctx.name(*p)), self.resolve_type_now(*g));
        }
        // argument types under the (partial) substitution: bare
        // placeholder leaves take any concrete argument (the owner's
        // monomorphization re-checks the bounds); wrapper shapes
        // rebuild per element
        let ptys: Vec<TypeId> = gf
            .args
            .iter()
            .map(|&a| self.ctx.subst_template_ty(a, &env))
            .collect();
        if args.len() != ptys.len() {
            self.ctx.err(
                sp,
                format!("call arity: {} args for {} params", args.len(), ptys.len()),
            );
            return Err(());
        }
        let mut aregs = Vec::new();
        let mut arg_tys = Vec::new();
        for (i, a) in args.iter().enumerate() {
            // the hint respects an EXPLICIT type argument: a placeholder
            // the site already bound is concrete here, so the argument
            // compiles at that type (an integer literal inside `[..]`
            // must not fall back to the i32 default and overwrite the
            // explicit binding at inference). A type that still carries
            // an UNBOUND placeholder anywhere — nested inside a wrapper
            // included — must not hint: an async block hinted
            // `Future<#T>` binds its element at the placeholder row (a
            // template-level type, never a runtime one), the mirror
            // request then spells the template's own placeholders, and
            // the owner materializes that placeholder compile below its
            // template window — the template root's dedup hands the row
            // a fid outside the window the same encode writes, and the
            // decode refuses the toolchain's own artifact (the
            // launched-async pin). The old gate checked the top-level
            // name only and lied for every wrapper shape.
            let hinted = self.ctx.subst_template_ty(gf.args[i], &env);
            let hint = if self.mentions_template_row(hinted, &gf.params) {
                None
            } else {
                Some(hinted)
            };
            let t = self.compile_expr(*a, hint)?;
            aregs.push(self.last_reg);
            arg_tys.push(t);
        }
        // structural inference binds the parameters: a bare `#X`
        // parameter binds its argument; a wrapper-shaped parameter
        // (`?T`, `[T]`) matches the argument's shape element-wise
        for (i, &param) in gf.args.iter().enumerate() {
            self.infer_placeholders(param, arg_tys[i], gf, &mut env, sp)?;
        }
        for p in &gf.params {
            let key = format!("#{}", self.ctx.name(*p));
            if !env.contains_key(&key) {
                self.ctx.err(
                    sp,
                    format!(
                    "cannot infer type parameter `{}` of `{}` — annotate the call: `{}<..>(..)`",
                    self.ctx.name(*p),
                    self.ctx.name(name),
                    self.ctx.name(name)
                ),
                );
                return Err(());
            }
        }
        // final param types under the completed substitution
        let env2 = &env;
        let ptys: Vec<TypeId> = gf
            .args
            .iter()
            .map(|&a| self.ctx.subst_template_ty(a, env2))
            .collect();
        for (i, a) in args.iter().enumerate() {
            if !self.widens(arg_tys[i], ptys[i]) {
                self.ctx.err(
                    a.span(self.ctx.ast),
                    format!(
                        "argument {} is `{}`, `{}` expected",
                        i + 1,
                        self.ctx.type_name(arg_tys[i]),
                        self.ctx.type_name(ptys[i])
                    ),
                );
            }
        }
        let ret = self.ctx.subst_template_ty(gf.ret, &env);
        let _ = expected;
        let subst: Vec<(IdentId, TypeId)> = gf
            .params
            .iter()
            .map(|p| (*p, env[&format!("#{}", self.ctx.name(*p))]))
            .collect();
        let inst = crate::check::Inst {
            key: crate::check::FnKey::Free(name),
            subst,
            iface_origins: vec![],
        };
        let fid = self.ctx.mirror_inst(inst);
        let dst = if ret == TY_NIL {
            None
        } else {
            Some(self.new_reg(ret))
        };
        {
            let (argv_off, argc) = self.pool_args(&(aregs));
            self.emit(
                Op::Call {
                    func: fid,
                    argv_off,
                    argc,
                    dst: opt_reg(dst),
                },
                sp.lo,
            );
        }
        Ok(ret)
    }

    /// One parameter's structural placeholder inference: `#X` binds
    /// `X` to the argument; matching wrappers recurse; ground types
    /// require equality (checked at the widening above).
    fn infer_placeholders(
        &mut self,
        param: TypeId,
        arg: TypeId,
        gf: &crate::check::ExternGenericFn,
        env: &mut HashMap<String, TypeId>,
        sp: rut_lexer::span::Span,
    ) -> TcResult<()> {
        let names: Vec<IdentId> = gf.params.clone();
        self.infer_named_placeholders(param, arg, &names, env, sp)
    }

    /// Does this type mention one of the target's `#<param>` rows — at
    /// its top or nested inside any wrapper (`?T`, `[T]`, `Weak<T>`,
    /// `Future<T>`, a fn shape, a record's fields)? The hint lane's
    /// gate (see the call site): a param type that still carries an
    /// unbound placeholder anywhere must not reach the argument's
    /// compile as a hint.
    pub(crate) fn mentions_template_row(&mut self, t: TypeId, params: &[IdentId]) -> bool {
        let ptext = self.ctx.types.type_at(t).name;
        let ptext = self.ctx.interner.name(ptext).to_string();
        if params
            .iter()
            .any(|g| format!("#{}", self.ctx.name(*g)) == ptext)
        {
            return true;
        }
        // a wrapped placeholder (`Future<#T>` — the erased element has
        // no field to walk) mentions the parameter in its name text
        if params
            .iter()
            .any(|g| ptext.contains(&format!("#{}", self.ctx.name(*g))))
        {
            return true;
        }
        // the async handle: its element rides the closed-vocabulary map
        if let Some(elem) = self.ctx.future_elem(t) {
            return self.mentions_template_row(elem, params);
        }
        match self.ctx.types.kind(t).clone() {
            TyKind::Array { elem } | TyKind::Opt { elem } => {
                self.mentions_template_row(elem, params)
            }
            TyKind::Map { key, val } => {
                self.mentions_template_row(key, params) || self.mentions_template_row(val, params)
            }
            TyKind::Fn {
                params: pp,
                ret: pr,
            } => {
                pp.iter().any(|&p| self.mentions_template_row(p, params))
                    || self.mentions_template_row(pr, params)
            }
            TyKind::Data { fields } => fields
                .iter()
                .any(|f| self.mentions_template_row(f.ty, params)),
            _ => false,
        }
    }

    /// [`Self::infer_placeholders`] against a method's OWN generic
    /// parameter names (the extern method rows carry no
    /// [`crate::check::ExternGenericFn`]). `#X` binds `X` to the
    /// argument; matching wrappers recurse; ground types require
    /// equality (checked at the widening above). An explicit binding
    /// already in `env` wins: inference only fills what the site left
    /// open.
    pub(crate) fn infer_named_placeholders(
        &mut self,
        param: TypeId,
        arg: TypeId,
        names: &[IdentId],
        env: &mut HashMap<String, TypeId>,
        _sp: rut_lexer::span::Span,
    ) -> TcResult<()> {
        let ptext = self.ctx.types.type_at(param).name;
        let ptext = self.ctx.interner.name(ptext).to_string();
        if names
            .iter()
            .any(|p| format!("#{}", self.ctx.name(*p)) == ptext)
        {
            env.entry(ptext).or_insert(arg);
            return Ok(());
        }
        // the async handle: its element is erased from the struct row's
        // fields, so a placeholder-spelled parameter (`Future<#T>`)
        // binds from the name text against the argument's element
        if let Some(ae) = self.ctx.future_elem(arg) {
            let pname = self.ctx.type_name(param).to_string();
            if let Some(inner) = pname
                .strip_prefix("Future<")
                .and_then(|s| s.strip_suffix('>'))
            {
                if names
                    .iter()
                    .any(|g| format!("#{}", self.ctx.name(*g)) == inner)
                {
                    env.entry(inner.to_string()).or_insert(ae);
                    return Ok(());
                }
            }
        }
        if let (Some(pe), Some(ae)) = (self.ctx.future_elem(param), self.ctx.future_elem(arg)) {
            return self.infer_named_placeholders(pe, ae, names, env, _sp);
        }
        match (
            self.ctx.types.kind(param).clone(),
            self.ctx.types.kind(arg).clone(),
        ) {
            (TyKind::Opt { elem: pe }, TyKind::Opt { elem: ae }) => {
                self.infer_named_placeholders(pe, ae, names, env, _sp)
            }
            (TyKind::Array { elem: pe }, TyKind::Array { elem: ae }) => {
                self.infer_named_placeholders(pe, ae, names, env, _sp)
            }

            (
                TyKind::Fn {
                    params: pp,
                    ret: pr,
                },
                TyKind::Fn {
                    params: ap,
                    ret: ar,
                },
            ) => {
                if pp.len() == ap.len() {
                    for (p, a) in pp.iter().zip(ap.iter()) {
                        self.infer_named_placeholders(*p, *a, names, env, _sp)?;
                    }
                    self.infer_named_placeholders(pr, ar, names, env, _sp)
                } else {
                    Ok(())
                }
            }
            (TyKind::IfaceObj { .. }, TyKind::IfaceObj { .. }) => {
                // the Future protocol's element rides the trait-inst
                // name (its only carrier — the kind holds a unit-local
                // trait-table index): decode both sides and recurse
                if let (Some(pe), Some(ae)) =
                    (self.ctx.future_elem(param), self.ctx.future_elem(arg))
                {
                    return self.infer_named_placeholders(pe, ae, names, env, _sp);
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// The used-struct face of the projection: a surface row's
    /// (params, ret, local, generics) plus the struct's substitution.
    /// `params` IS the full signature — a receiver member's `params[0]`
    /// IS the receiver (the one-signature law).
    #[allow(clippy::too_many_arguments)] // the projection's face — row, struct, site
    pub(crate) fn project_extern_member(
        &mut self,
        ih: usize,
        midx: usize,
        dname: Option<IdentId>,
        struct_args: &[TypeId],
        self_ty: TypeId,
        member_generics: &[TyRef],
        member_span: Span,
        as_value: bool,
    ) -> TcResult<MemberProj> {
        let m = self.ctx.extern_inherents[ih].methods[midx].clone();
        let (name, func, mgen) = (m.name, m.local, m.generics);
        // the method's own binders: spelled, or the law's fix
        let site_args = self.check_method_generics(name, mgen.len(), member_generics)?;
        if site_args.len() != mgen.len() {
            let owner = dname
                .map(|d| self.ctx.name(d).to_string())
                .unwrap_or_else(|| self.ctx.name(name).to_string());
            let msg = if as_value {
                // the value grammar cannot spell member generics, so the
                // fix is the CALL form — the one spelling that parses.
                let binders = mgen
                    .iter()
                    .map(|g| self.ctx.name(*g).to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "`{}::{}` is generic — a generic member has no value; call it with its type arguments (`{}::{}<{}>(..)`)",
                    owner,
                    self.ctx.name(name),
                    owner,
                    self.ctx.name(name),
                    binders
                )
            } else {
                format!(
                    "`{}::{}` is generic — spell the type arguments (`{}::{}<..>`)",
                    owner,
                    self.ctx.name(name),
                    owner,
                    self.ctx.name(name)
                )
            };
            self.ctx.err(member_span, msg);
            return Err(());
        }
        let subst = self.extern_struct_subst(dname, struct_args);
        let mut full = subst;
        full.extend(mgen.iter().copied().zip(site_args));
        // the row's own signature resolution (`extern_sig`) — the full
        // signature, receiver included
        let (ptys, ret) = self.extern_sig(ih, midx, &full, Some(self_ty));
        // a plain used struct calls the exporter's fn; a generic struct or
        // a generic method mints the mirror instantiation (the local mint
        // is `fixed: None`, `mirror: false`)
        let plain =
            dname.is_none_or(|d| !self.ctx.extern_generics.contains_key(&d)) && mgen.is_empty();
        let fixed = if plain { Some(func) } else { None };
        Ok(MemberProj {
            dname: dname.unwrap_or(name),
            mname: name,
            subst: full,
            ptys,
            ret,
            fixed,
            mirror: !plain,
        })
    }

    /// The struct's substitution: a used generic struct pairs its template
    /// parameters with the site's arguments, in the row's own order.
    fn extern_struct_subst(
        &self,
        dname: Option<IdentId>,
        struct_args: &[TypeId],
    ) -> Vec<(IdentId, TypeId)> {
        match dname.and_then(|d| self.ctx.extern_generics.get(&d)) {
            Some(g) => g
                .params
                .iter()
                .cloned()
                .zip(struct_args.iter().cloned())
                .collect(),
            None => vec![],
        }
    }

    /// Struct-method call through a used struct's name
    /// (`Logger.new(..)`, `Box<T>.new()`): project the member once, then
    /// emit the direct call — the pool span is the callee's whole
    /// parameter list (a receiver-bearing member's first argument IS
    /// the receiver). `struct_args` carries the generic struct's
    /// resolved arguments (empty for a plain struct).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn compile_extern_struct_method_call(
        &mut self,
        ih: usize,
        midx: usize,
        dname: Option<IdentId>,
        struct_args: Vec<TypeId>,
        self_ty: Option<TypeId>,
        member_generics: &[TyRef],
        args: Vec<ExprRef>,
        sp: rut_lexer::span::Span,
    ) -> TcResult<TypeId> {
        let proj = self.project_extern_member(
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
            self.ctx.err(
                sp,
                format!(
                    "call arity: {} args for {} params",
                    args.len(),
                    proj.ptys.len()
                ),
            );
            return Err(());
        }
        let mut aregs = Vec::new();
        let mut arg_tys = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let t = self.compile_expr(*a, Some(proj.ptys[i]))?;
            arg_tys.push(t);
            aregs.push(self.last_reg);
        }
        self.finish_extern_struct_method_call(
            ih,
            midx,
            dname,
            struct_args,
            self_ty,
            member_generics,
            aregs,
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
    pub(crate) fn finish_extern_struct_method_call(
        &mut self,
        ih: usize,
        midx: usize,
        dname: Option<IdentId>,
        struct_args: Vec<TypeId>,
        self_ty: Option<TypeId>,
        member_generics: &[TyRef],
        aregs: Vec<u16>,
        arg_tys: Vec<TypeId>,
        sp: rut_lexer::span::Span,
    ) -> TcResult<TypeId> {
        // the receiver IS params[0] (the one-signature law) — and the
        // static spelling passes it as the first argument
        let takes_self = self.ctx.surface_method_takes_self(
            self.ctx.extern_inherents[ih].target,
            &self.ctx.extern_inherents[ih].methods[midx],
        );
        let proj = self.project_extern_member(
            ih,
            midx,
            dname,
            &struct_args,
            self_ty.unwrap_or(TY_NIL),
            member_generics,
            sp,
            false,
        )?;
        if aregs.len() != proj.ptys.len() {
            self.ctx.err(
                sp,
                format!(
                    "call arity: {} args for {} params",
                    aregs.len(),
                    proj.ptys.len()
                ),
            );
            return Err(());
        }
        for (i, t) in arg_tys.iter().enumerate() {
            if !self.widens(*t, proj.ptys[i]) {
                self.ctx.err(
                    sp,
                    format!(
                        "argument {} is `{}`, `{}` expected",
                        i + 1,
                        self.ctx.type_name(*t),
                        self.ctx.type_name(proj.ptys[i])
                    ),
                );
            }
        }
        // the v36 intrinsic table: the static (type-qualified) member
        // lowers from the surface linkage; `Weak::new` and
        // `StackTrace::capture` are the members that arrive here.
        if self.ctx.extern_inherents[ih].is_intrinsic {
            let mname = self.ctx.extern_inherents[ih].methods[midx].name;
            let owner =
                dname.unwrap_or_else(|| self.ctx.types.type_at(self_ty.unwrap_or(TY_NIL)).name);
            let (recv, cargs, cptys) = if has_self && aregs.len() == proj.ptys.len() {
                (Some(aregs[0]), &aregs[1..], &proj.ptys[1..])
            } else {
                (None, aregs.as_slice(), proj.ptys.as_slice())
            };
            match self.lower_intrinsic_method(owner, mname, recv, cargs, cptys, proj.ret, sp) {
                Some(r) => return r,
                None => {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}::{}` has no intrinsic lowering",
                            self.ctx.name(owner),
                            self.ctx.name(mname)
                        ),
                    );
                    return Err(());
                }
            }
        }
        // the mirror request carries no interface origins: the owner-side
        // body request never does (`compile_extern_method_call`'s rule),
        // and link keys the ledger on them — minting with origins here
        // would leave the stub unclaimed
        let fid = proj.mint(self.ctx, vec![]);
        let dst = if proj.ret == TY_NIL {
            None
        } else {
            Some(self.new_reg(proj.ret))
        };
        // the pool span is the callee's whole parameter list: a
        // receiver-bearing member's first argument IS the receiver
        let (argv_off, argc) = if takes_self {
            self.pool_recv_args(aregs[0], &aregs[1..])
        } else {
            self.pool_args(&(aregs))
        };
        self.emit(
            Op::Call {
                func: fid,
                argv_off,
                argc,
                dst: opt_reg(dst),
            },
            sp.lo,
        );
        // Only CORE's `Weak::new` consumes its argument: a package
        // may export its own struct named `Weak`, and its `new` is an
        // ordinary call (nulling a primitive argument's register
        // would abort the VM). The declaring package is the identity,
        // never the interned name text.
        let core_weak = dname == Some(sym::WEAK)
            && self
                .ctx
                .extern_origins
                .get(&sym::WEAK)
                .is_some_and(|owner| owner == sym::ENGINE_PKG);
        if core_weak
            && self.ctx.extern_inherents[ih].methods[midx].name == sym::NEW
            && aregs.len() == 1
        {
            let null = self.emit_null(sp.lo);
            self.emit(
                Op::MovRef {
                    dst: aregs[0],
                    src: null,
                },
                sp.lo,
            );
            // the release's null register must not become the
            // expression's value: restore the call's dst
            if let Some(d) = dst {
                self.last_reg = d;
            }
        }
        Ok(proj.ret)
    }
}
