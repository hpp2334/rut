//! Free-function calls and direct method emission.

use crate::pkg::body::*;
use crate::pkg::state::TcResult;

impl<'a, 'b> FnCompiler<'a, 'b> {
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
        let Some(fnode) = self.build.fn_in(self.pkg_scope, module, nid) else {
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
                            &mut AskCtx::new(this.inputs, this.pkg_scope, this.hosts),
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
                &mut AskCtx::new(this.inputs, this.pkg_scope, this.hosts),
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
                        &mut AskCtx::new(this.inputs, this.pkg_scope, this.hosts),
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
                        self.ty_name(arg_tys[i]),
                        self.ty_name(ptys[i])
                    ),
                );
            }
        }
        let ret_ty = ret
            .map(|r| {
                self.types.resolve(
                    self.build,
                    self.pkg_scope,
                    self.names,
                    &mut AskCtx::new(self.inputs, self.pkg_scope, self.hosts),
                    callee_file,
                    r,
                    &subst,
                    None,
                )
            })
            .unwrap_or(TY_NIL);
        let type_args: Vec<crate::keyed::TypeKey> =
            subst.iter().map(|(_, t)| self.types.key_of(*t)).collect();
        self.recorder.note_async(callee_is_async);
        self.recorder.note_target(crate::keyed::CallTarget::Free {
            decl: self.pkg_scope.node_key(fnode.file, fnode.value.any()),
            type_args,
        });
        // the parked-stack law's call shape: an async callee mints a
        // cold future over the instantiation — the ordinary generic
        // lane above resolved it (generics included); the call's value
        // is the `Future<ret>` cell
        if callee_is_async {
            return Ok(crate::pkg::body::asyncfn::call::make_future(self, ret_ty));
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
        let struct_subst: Vec<(rut_ir::Name, TypeId)> =
            match self.build.find_data(self.pkg_scope, dname) {
                Some(d) => match &d.kind {
                    crate::keyed::DeclSpec::Struct { generics, .. } => generics
                        .iter()
                        .cloned()
                        .zip(struct_args.iter().copied())
                        .collect(),
                    _ => vec![],
                },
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
        let _takes_self = mnode
            .get(self.pkg_scope.files())
            .params
            .first()
            .is_some_and(|p| self.pkg_scope.is_self_param(*p));
        for (i, a) in args.iter().enumerate() {
            let t = self.compile_expr(*a, Some(proj.ptys[i]))?;
            if !self.widens_val(*a, t, proj.ptys[i]) {
                self.build.err(
                    self.at_any(a.any()),
                    format!(
                        "argument {} is `{}`, `{}` expected",
                        i + 1,
                        self.ty_name(t),
                        self.ty_name(proj.ptys[i])
                    ),
                );
            }
        }
        let _fid = proj.mint();
        let method_async = mnode.get(self.pkg_scope.files()).is_async();
        self.record_local_method_target(
            dname,
            mnode,
            self_ty,
            &proj.subst,
            &proj.ptys,
            proj.ret,
            method_async,
        );
        // the parked-stack law's call shape: an async method mints a
        // cold future over its instantiation (the receiver is the
        // pooled span's first register, the callee's parameter order)
        if method_async {
            return Ok(crate::pkg::body::asyncfn::call::make_future(self, proj.ret));
        }
        // the pool span is the callee's whole parameter list: a
        // receiver-bearing member's first argument IS the receiver
        Ok(proj.ret)
    }
}
