//! The used-generic-function lane: placeholder inference against the template row, the mirror instantiation, and the used-struct member projection.

use crate::pkg::body::member::MemberProj;
use crate::pkg::body::*;
use crate::pkg::state::TcResult;
use std::collections::HashMap;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    /// An imported GENERIC function (`decode_json<i64>(s)`): the type arguments
    /// resolve from the site's explicit list, else unify structurally
    /// against the placeholder signature (`#T` leaves bind; wrappers
    /// recurse); the mirror instantiation's ledger row names the owner,
    /// so link binds the call to the owner's monomorphized body.
    pub(crate) fn compile_foreign_generic_fn_call(
        &mut self,
        name: IdentId,
        gf: &crate::pkg::scope::ForeignGenericFn,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // the generic intrinsic intercept (the launcher's `completer`):
        // the row lowers from the compiler's one-home table, never a
        // mirror instantiation (no body exists)
        if gf.is_intrinsic {
            if let Some(r) = self.lower_intrinsic_free(name, &generics, &args, sp) {
                return r;
            }
            self.build
                .err(sp, format!("`{}` has no intrinsic lowering", gf.name.text));
            return Err(());
        }
        if generics.len() > gf.params.len() {
            self.build.err(
                sp,
                format!(
                    "`{}` takes {} type argument(s), {} given",
                    gf.name.text,
                    gf.params.len(),
                    generics.len()
                ),
            );
            return Err(());
        }
        // the env keys are the function row's OWN carried Param rows (Law 5's
        // carried half); a parameter no spelling references binds its
        // EXPLICIT site argument by name only (nothing substitutes it)
        let rows = self.types.carried_param_rows_named(
            &gf.args
                .iter()
                .copied()
                .chain(Some(gf.ret))
                .collect::<Vec<_>>(),
            &gf.params,
        );
        let mut env: HashMap<TypeId, TypeId> = HashMap::new();
        let mut spelled: HashMap<IdentId, TypeId> = HashMap::new();
        for (p, g) in gf.params.iter().zip(generics.iter()) {
            let t = self.resolve_type_now(*g);
            spelled.insert(p.id, t);
            if let Some((_, row)) = rows.iter().find(|(n, _)| *n == p.id) {
                env.insert(*row, t);
            }
        }
        // argument types under the (partial) substitution: bare
        // placeholder leaves take any concrete argument (the owner's
        // monomorphization re-checks the bounds); wrapper shapes
        // rebuild per element
        let ptys: Vec<TypeId> = gf
            .args
            .iter()
            .map(|&a| {
                self.types.subst_template_ty(
                    self.build,
                    self.pkg_scope,
                    self.names,
                    self.emit,
                    a,
                    &env,
                )
            })
            .collect();
        if args.len() != ptys.len() {
            self.build.err(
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
            // template-level type, never a runtime one), and the mirror
            // ask would then spell the template's own placeholders
            // for a body no compile ever materializes (the
            // launched-async pin). The old gate checked the top-level
            // name only and lied for every wrapper shape.
            let hinted = self.types.subst_template_ty(
                self.build,
                self.pkg_scope,
                self.names,
                self.emit,
                gf.args[i],
                &env,
            );
            let hint = if self.mentions_template_row(hinted, &gf.params) {
                None
            } else {
                Some(hinted)
            };
            let t = self.compile_expr(*a, hint)?;
            aregs.push(self.code.last_reg());
            arg_tys.push(t);
        }
        // structural inference binds the parameters: a bare `#X`
        // parameter binds its argument; a wrapper-shaped parameter
        // (`?T`, `[T]`) matches the argument's shape element-wise
        for (i, &param) in gf.args.iter().enumerate() {
            self.infer_placeholders(param, arg_tys[i], gf, &mut env, sp)?;
        }
        for p in &gf.params {
            // bound when the env carries the parameter's carried row OR
            // the site spelled its argument explicitly (a parameter no
            // spelling references has no row to key — Law 5's carried
            // half)
            if self.types.env_arg(&env, p.id).is_none() && !spelled.contains_key(&p.id) {
                self.build.err(
                    sp,
                    format!(
                    "cannot infer type parameter `{}` of `{}` — annotate the call: `{}<..>(..)`",
                    p.text,
                    self.pkg_scope.fn_text(name),
                    self.pkg_scope.fn_text(name)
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
            .map(|&a| {
                self.types.subst_template_ty(
                    self.build,
                    self.pkg_scope,
                    self.names,
                    self.emit,
                    a,
                    env2,
                )
            })
            .collect();
        for (i, a) in args.iter().enumerate() {
            if !self.widens(arg_tys[i], ptys[i]) {
                self.build.err(
                    self.at_any(a.any()),
                    format!(
                        "argument {} is `{}`, `{}` expected",
                        i + 1,
                        self.types.name(arg_tys[i]),
                        self.types.name(ptys[i])
                    ),
                );
            }
        }
        let ret = self.types.subst_template_ty(
            self.build,
            self.pkg_scope,
            self.names,
            self.emit,
            gf.ret,
            &env,
        );
        let _ = expected;
        let subst: Vec<(rut_ir::Name, TypeId)> = gf
            .params
            .iter()
            .map(|p| {
                (
                    p.clone(),
                    self.types
                        .env_arg(&env, p.id)
                        .or_else(|| spelled.get(&p.id).copied())
                        .expect("bound above"),
                )
            })
            .collect();
        let inst_args: Vec<TypeId> = subst.iter().map(|(_, t)| *t).collect();
        let fid = if inst_args
            .iter()
            .any(|&t| self.types.mentions_placeholder(t))
        {
            // a placeholder argument: the generic-body check's scratch
            // world — a bodyless slot with no key at all; the check
            // never runs this body and the scratch dies with it
            self.build.reserve_scratch(gf.name.text.as_ref())
        } else {
            let inst = crate::graph::Instantiation {
                owner: gf.owner.clone(),
                decl: gf.name.id,
                module: gf.decl_module.clone(),
                args: inst_args,
                methods: Vec::new(),
                is_fn: true,
            };
            self.emit.emit(self.names, self.types, self.build, &inst)?
        };
        // the parked-stack law's call shape: an async generic foreign
        // fn mints a cold future over the mirror instantiation — the
        // ordinary lane above resolved the substitution
        if gf.is_async {
            return Ok(crate::pkg::body::asyncfn::call::make_future(
                self, fid, &aregs, ret, sp,
            ));
        }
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
                sp,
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
        gf: &crate::pkg::scope::ForeignGenericFn,
        env: &mut HashMap<TypeId, TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        let names: Vec<rut_ir::Name> = gf.params.clone();
        self.infer_named_placeholders(param, arg, &names, env, sp)
    }

    /// Does this type mention one of the target's placeholder rows — at
    /// its top or nested inside any wrapper (`?T`, `[T]`, `Weak<T>`,
    /// `Future<T>`, a function shape, a record's fields)? The hint lane's
    /// gate: a param type that still carries an unbound placeholder
    /// anywhere must not reach the argument's compile as a hint.
    pub(crate) fn mentions_template_row(&mut self, t: TypeId, params: &[rut_ir::Name]) -> bool {
        self.types.mentions(t, params)
    }

    /// [`Self::infer_placeholders`] against a method's OWN generic
    /// parameter names (the foreign method rows carry no
    /// [`crate::pkg::scope::ForeignGenericFn`]). `#X` binds `X` to the
    /// argument; matching wrappers recurse; ground types require
    /// equality (checked at the widening above). An explicit binding
    /// already in `env` wins: inference only fills what the site left
    /// open.
    pub(crate) fn infer_named_placeholders(
        &mut self,
        param: TypeId,
        arg: TypeId,
        names: &[rut_ir::Name],
        env: &mut HashMap<TypeId, TypeId>,
        _sp: ModuleFileSpan,
    ) -> TcResult<()> {
        if let TyKind::Param { name } = self.types.table().kind(param).clone() {
            if names.iter().any(|n| n.id == name.id) {
                env.entry(param).or_insert(arg);
                return Ok(());
            }
        }
        if let (Some(pe), Some(ae)) = (self.types.future_elem(param), self.types.future_elem(arg)) {
            return self.infer_named_placeholders(pe, ae, names, env, _sp);
        }
        match (
            self.types.table().kind(param).clone(),
            self.types.table().kind(arg).clone(),
        ) {
            (TyKind::Opt { elem: pe }, TyKind::Opt { elem: ae }) => {
                self.infer_named_placeholders(pe, ae, names, env, _sp)
            }
            (TyKind::Array { elem: pe }, TyKind::Array { elem: ae }) => {
                self.infer_named_placeholders(pe, ae, names, env, _sp)
            }
            (TyKind::Map { key: pk, val: pv }, TyKind::Map { key: ak, val: av }) => {
                self.infer_named_placeholders(pk, ak, names, env, _sp)?;
                self.infer_named_placeholders(pv, av, names, env, _sp)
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
            _ => Ok(()),
        }
    }

    /// The used-struct face of the projection: an export row's
    /// (params, ret, local, generics) plus the struct's substitution.
    /// `params` IS the full signature — a receiver member's `params[0]`
    /// IS the receiver (the one-signature law).
    #[allow(clippy::too_many_arguments)] // the projection's face — row, struct, site
    pub(crate) fn project_foreign_member(
        &mut self,
        ih: usize,
        midx: usize,
        dname: Option<IdentId>,
        struct_args: &[TypeId],
        self_ty: TypeId,
        member_generics: &[TyRef],
        member_span: ModuleFileSpan,
        as_value: bool,
    ) -> TcResult<MemberProj> {
        let m = self.pkg_scope.foreign_inherents()[ih].methods[midx].clone();
        let (name, func, mgen) = (m.name, m.fid, m.generics);
        // the method's own binder ids (the subst vec's key half)
        // the method's own binders: spelled, or the law's fix
        let site_args = self.check_method_generics(&name.text, mgen.len(), member_generics)?;
        if site_args.len() != mgen.len() {
            let owner = dname
                .map(|d| self.pkg_scope.type_text(d, self.types))
                .unwrap_or_else(|| name.text.to_string());
            let msg = if as_value {
                // the value grammar cannot spell member generics, so the
                // fix is the CALL form — the one spelling that parses.
                let binders = mgen
                    .iter()
                    .map(|g| g.text.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "`{}::{}` is generic — a generic member has no value; call it with its type arguments (`{}::{}<{}>(..)`)",
                    owner,
                    name.text,
                    owner,
                    name.text,
                    binders
                )
            } else {
                format!(
                    "`{}::{}` is generic — spell the type arguments (`{}::{}<..>`)",
                    owner, name.text, owner, name.text
                )
            };
            self.build.err(member_span, msg);
            return Err(());
        }
        let subst = self.foreign_struct_subst(dname, struct_args);
        let mut full = subst;
        full.extend(mgen.iter().cloned().zip(site_args));
        // the row's own signature resolution (`foreign_sig`) — the full
        // signature, receiver included
        let (ptys, ret) = self.foreign_sig(ih, midx, &full, Some(self_ty));
        // a plain imported struct calls the exporter's fn; a generic struct or
        // a generic method mints the mirror instantiation (the local mint
        // is `fixed: None`, `mirror: false`)
        let plain = dname.is_none_or(|d| !self.pkg_scope.foreign_generics_of().contains_key(&d))
            && mgen.is_empty();
        let fixed = if plain { Some(func) } else { None };
        Ok(MemberProj {
            dname: dname.unwrap_or(name.id),
            mname: name.id,
            mnode: None,
            subst: full,
            ptys,
            ret,
            fixed,
            mirror: !plain,
        })
    }
}
