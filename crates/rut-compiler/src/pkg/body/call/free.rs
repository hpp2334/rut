//! Free-function calls and direct method emission.

use crate::pkg::body::*;
use crate::pkg::state::TcResult;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    pub(crate) fn compile_free_fn_call(
        &mut self,
        module: crate::module_tree::ModuleId,
        name: rut_ast::Name,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let nid = name.ident;
        let Some(fnode) = self.pkg_scope.fn_in(module, nid) else {
            self.build
                .err(sp, format!("unknown function `{}`", self.spelling(name)));
            return Err(());
        };
        let fd = fnode.get(self.pkg_scope.files()).clone();
        let callee_is_async = fd.is_async();
        if fd.linkage() == rut_ast::Linkage::Intrinsic {
            if let Some(r) = self.lower_intrinsic_free(fd.name.ident, &generics, &args, sp) {
                return r;
            }
            self.build.err(
                sp,
                format!("`{}` has no intrinsic lowering", self.spelling(name)),
            );
            return Err(());
        }
        // THE ONE CALL LANE (the compile law): a local `host function` row
        // lowers exactly like an imported one — the row's wire signature,
        // the bodyless thunk inst, one call shape. A local host row
        // is ordinary source here: `local_host_as_foreign` lowers it
        // through the one row-lowering, `compile_foreign_call` emits.
        // The route rides BEFORE the async landing — an async host row
        // mints the host future over its `__start` cell, never the
        // ordinary call.
        if fd.linkage() == rut_ast::Linkage::Host {
            let ef = self.local_host_as_foreign(nid, fnode, sp)?;
            return self.compile_foreign_call(nid, &ef, generics, args, expected, sp);
        }
        // the checker's env keys by id; the tree's spans die at this
        // boundary (Phase 7 carries the Name through)
        let decl_generics: Vec<rut_ir::Name> = fd
            .generics
            .iter()
            .map(|g| self.pkg_scope.ir_name(fnode.file, *g))
            .collect();
        let bounds: Vec<(rut_ir::Name, InFile<TyRef>)> = fd
            .bounds
            .iter()
            .map(|(g, t)| {
                (
                    self.pkg_scope.ir_name(fnode.file, *g),
                    InFile::new(fnode.file, *t),
                )
            })
            .collect();
        let (params, ret) = (fd.params, fd.ret);
        if generics.len() > decl_generics.len() {
            self.build.err(
                sp,
                format!(
                    "`{}` takes {} type arguments, {} given",
                    self.spelling(name),
                    decl_generics.len(),
                    generics.len()
                ),
            );
            return Err(());
        }
        // substitution: explicit args first, then inference from arguments
        let mut subst: Vec<(rut_ir::Name, TypeId)> = Vec::new();
        for (g, node) in decl_generics.iter().zip(generics.iter()) {
            let t = self.resolve_type_now(*node);
            subst.push((g.clone(), t));
        }
        // compile args under best-effort expected types; unify generics.
        // The callee's param ANNOTATIONS resolve in the CALLEE's module
        // (phase 3); the argument expressions are the caller's code and
        // stay under the caller's module.
        // the CALLER's file and tree: the args are its nodes — their
        // origin sets and reads are filed/read under this file even
        // inside the callee's windows below (law 5)
        let caller_file = self.module();
        let outer_ast = self.ast();
        let callee_file = fnode.file;
        // the callee's param annotations are ITS file's nodes — read
        // through that file's tree (this runs before the callee's
        // windows open below)
        let callee_ast = self.pkg_scope.files().ast(callee_file);
        let param_nodes: Vec<Option<TyRef>> = params
            .iter()
            .map(|p| self.pkg_scope.param_ty_in(callee_ast, *p))
            .collect();
        if args.len() != params.len() {
            self.build.err(
                sp,
                format!(
                    "call arity: {} args for {} params",
                    args.len(),
                    params.len()
                ),
            );
            return Err(());
        }
        let mut arg_tys: Vec<TypeId> = Vec::new();
        let mut aregs: Vec<u16> = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let expected = match param_nodes[i] {
                Some(tn)
                    if self
                        .free_generics_in(callee_ast, callee_file, tn, &decl_generics, &subst)
                        .is_empty() =>
                {
                    // the annotation resolves in the CALLEE's module —
                    // the window names it, the restore is the door's tail
                    self.in_module(callee_file, |this| {
                        Some(this.types.resolve(
                            this.build,
                            this.pkg_scope,
                            this.names,
                            this.emit,
                            callee_file,
                            tn,
                            &subst,
                            None,
                        ))
                    })
                }
                // the shape hint (the phase-2 placeholder env): a
                // best-effort expected type whose unbound generics ride
                // fresh placeholder types — a spelled lambda argument
                // (`fn (scope, types) -> str { .. }`) takes its parameter
                // annotations from the BOUND part (`ctx: DeriveCtx`);
                // unification below binds the real values
                Some(tn) => self.in_module(callee_file, |this| {
                    Some(this.hint_with_placeholders(
                        fnode.map(|h| h.any()),
                        tn,
                        &decl_generics,
                        &subst,
                    ))
                }),
                _ => None,
            };
            let t = self.compile_expr(*a, expected)?;
            arg_tys.push(t);
            aregs.push(self.code.last_reg());
        }
        // the arguments' tracked origin sets, PRE-READ in the caller's
        // file's scope — the unification's boxed verdicts ride them
        let arg_origins: Vec<Vec<TypeId>> = args.iter().map(|a| self.origins_of_expr(*a)).collect();
        // the unification re-reads the callee's annotations — under the
        // callee's module (phase 3)
        self.in_module(callee_file, |this| {
            for (i, _) in args.iter().enumerate() {
                if let Some(tn) = param_nodes[i] {
                    let r = this.unify_generic_val(
                        tn,
                        Some(arg_origins[i].clone()),
                        arg_tys[i],
                        &decl_generics,
                        &mut subst,
                        sp,
                    );
                    if r.is_err() {
                        return Err(());
                    }
                }
            }
            Ok(())
        })?;
        for g in &decl_generics {
            if !subst.iter().any(|(n, _)| n == g) {
                self.build.err(
                    sp,
                    format!(
                        "cannot infer generic parameter `{}` — annotate the call: `{}<..>(..)`",
                        g.text,
                        self.spelling(name)
                    ),
                );
                return Err(());
            }
        }
        // inline bounds gate the completed substitution (admission-only).
        // The callee's bounds (FILED — the bound node carries its file)
        // and its final signature resolve in the CALLEE's module (the
        // declaration's own scope).
        let ptys: Vec<TypeId> = self.in_module(callee_file, |this| {
            this.types.admit_bounds(
                this.pkg_scope,
                this.build,
                this.names,
                this.emit,
                &bounds,
                &subst,
                sp,
            );
            // final param types under the completed substitution
            params
                .iter()
                .map(|p| match this.pkg_scope.param_ty(callee_file, *p) {
                    Some(t) => this.types.resolve(
                        this.build,
                        this.pkg_scope,
                        this.names,
                        this.emit,
                        callee_file,
                        t,
                        &subst,
                        None,
                    ),
                    None => TY_I32,
                })
                .collect()
        });
        for (i, a) in args.iter().enumerate() {
            // the argument verdict rides its PRE-READ origin set (the
            // args are the CALLER's nodes — read through the caller's
            // tree, filed under the caller's file, even inside this
            // callee's window: law 5)
            if !self.widens_val_origins(arg_tys[i], ptys[i], arg_origins[i].clone()) {
                self.build.err(
                    InFile::new(caller_file, a.span(outer_ast)),
                    format!(
                        "argument {} is `{}`, `{}` expected",
                        i + 1,
                        self.types.name(arg_tys[i]),
                        self.types.name(ptys[i])
                    ),
                );
            }
            // a trait-typed parameter whose expected type was unknown
            // during the argument's compile (it spells a free generic —
            // `a: Readable<T>`) widens HERE, after unification resolved
            // `ptys[i]` (the concrete-ABI scalar boxes, ref values
            // cross as their handles)
            let before = self.code.last_reg();
            if self.code.last_reg() != before {
                aregs[i] = self.code.last_reg();
            }
        }
        // trait-typed parameters specialize per concrete argument (RFC
        // 0012 §5): the Inst carries one origin per trait-obj param. An
        // argument that arrives ALREADY BOXED passes its binding's
        // single tracked origin through — the callee's param binds the
        // same concrete row statically (a merged/multi-origin box stays
        // untracked: the vtable answers there).
        let mut iface_origins = Vec::new();
        for (i, _) in args.iter().enumerate() {
            if matches!(self.types.table().kind(ptys[i]), TyKind::IfaceObj { .. }) {
                if !matches!(self.types.table().kind(arg_tys[i]), TyKind::IfaceObj { .. }) {
                    iface_origins.push(arg_tys[i]);
                } else {
                    // the caller's node, read through the CALLER's tree
                    let origins = match args[i] {
                        ExprRef::Path(ph) if ph.get(outer_ast).segs.len() == 1 => self
                            .fn_scope
                            .origins_of(ph.get(outer_ast).segs[0].name.ident),
                        _ => Vec::new(),
                    };
                    if origins.len() == 1 {
                        iface_origins.push(origins[0]);
                    }
                }
            }
        }
        let ret_ty = ret
            .map(|r| {
                self.types.resolve(
                    self.build,
                    self.pkg_scope,
                    self.names,
                    self.emit,
                    callee_file,
                    r,
                    &subst,
                    None,
                )
            })
            .unwrap_or(TY_NIL);
        // a small, non-recursive body inlines at the call site (P1.3):
        // `mix64`-shaped helpers flatten into the caller, every hash pays
        // no frame. Runs after all checks, so diagnostics stay put.
        // The inline compiles the CALLEE's body — under the callee's
        // module; the restore is the window's own tail, either way out.
        if self.in_module(callee_file, |this| {
            this.try_inline_free_fn(nid, fnode, &subst, &aregs, &ptys, ret_ty, sp)
        }) {
            return Ok(ret_ty);
        }
        let inst = crate::pkg::state::Inst {
            key: crate::pkg::state::FnKey::Free(self.pkg_scope.in_pkg(fnode)),
            subst,
            iface_origins,
        };
        let fid = crate::pkg::mono::ensure_inst(self.pkg_scope, self.types, self.build, inst);
        // the parked-stack law's call shape: an async callee mints a
        // cold future over the instantiation — the ordinary generic
        // lane above resolved it (generics included); the call's value
        // is the `Future<ret>` cell
        if callee_is_async {
            return Ok(crate::pkg::body::asyncfn::call::make_future(
                self, fid, &aregs, ret_ty, sp,
            ));
        }
        let dst = if ret_ty == TY_NIL {
            None
        } else {
            Some(self.new_reg(ret_ty))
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
        Ok(ret_ty)
    }

    /// A member call through the type name (`Circle.new(..)`,
    /// `Tally::plus(t, 2)`): project the member once, then emit the
    /// direct call — the pool span is the callee's whole parameter list
    /// (a receiver-bearing member's first argument is the receiver).
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn compile_direct_method(
        &mut self,
        dname: IdentId,
        struct_args: Vec<TypeId>,
        self_ty: TypeId,
        mnode: InFile<Handle<MethodDeclNode>>,
        member_generics: &[TyRef],
        args: Vec<ExprRef>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // the decl name may be a struct (generics substitute) or an
        // enum (concrete — the empty substitution)
        let struct_subst: Vec<(rut_ir::Name, TypeId)> = match self.pkg_scope.find_data(dname) {
            Some(d) => d
                .generics
                .iter()
                .cloned()
                .zip(struct_args.iter().copied())
                .collect(),
            None => vec![],
        };
        let proj = self.project_member(
            dname,
            &struct_subst,
            self_ty,
            mnode,
            member_generics,
            sp,
            mnode.span(self.pkg_scope.files()),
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
        let takes_self = mnode
            .get(self.pkg_scope.files())
            .params
            .first()
            .is_some_and(|p| self.pkg_scope.is_self_param(*p));
        let mut aregs = Vec::new();
        let mut arg_tys = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let t = self.compile_expr(*a, Some(proj.ptys[i]))?;
            if !self.widens_val(*a, t, proj.ptys[i]) {
                self.build.err(
                    self.at_any(a.any()),
                    format!(
                        "argument {} is `{}`, `{}` expected",
                        i + 1,
                        self.types.name(t),
                        self.types.name(proj.ptys[i])
                    ),
                );
            }
            aregs.push(self.code.last_reg());
            arg_tys.push(t);
        }
        // trait-typed parameters specialize per concrete argument (RFC
        // 0012 §5): the Inst carries one origin per trait-obj param. An
        // already-boxed argument passes its binding's single tracked
        // origin through (see compile_free_call's note).
        let mut iface_origins = Vec::new();
        for (i, _) in args.iter().enumerate() {
            if matches!(
                self.types.table().kind(proj.ptys[i]),
                TyKind::IfaceObj { .. }
            ) {
                if !matches!(self.types.table().kind(arg_tys[i]), TyKind::IfaceObj { .. }) {
                    iface_origins.push(arg_tys[i]);
                } else {
                    let origins = match args[i] {
                        ExprRef::Path(ph) if ph.get(self.ast()).segs.len() == 1 => self
                            .fn_scope
                            .origins_of(ph.get(self.ast()).segs[0].name.ident),
                        _ => Vec::new(),
                    };
                    if origins.len() == 1 {
                        iface_origins.push(origins[0]);
                    }
                }
            }
        }
        let fid = proj.mint(
            self.pkg_scope,
            self.module(),
            self.types,
            self.build,
            self.names,
            self.emit,
            iface_origins,
        );
        // the parked-stack law's call shape: an async method mints a
        // cold future over its instantiation (the receiver is the
        // pooled span's first register, the callee's parameter order)
        if mnode.get(self.pkg_scope.files()).is_async() {
            return Ok(crate::pkg::body::asyncfn::call::make_future(
                self, fid, &aregs, proj.ret, sp,
            ));
        }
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
            sp,
        );
        Ok(proj.ret)
    }
}
