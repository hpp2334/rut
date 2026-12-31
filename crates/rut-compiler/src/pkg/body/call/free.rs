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
        let Some(fnode) = self.compile.build.fn_in(&self.compile.scope, module, nid) else {
            self.compile
                .build
                .err(sp, format!("unknown function `{}`", self.spelling(name)));
            return Err(());
        };
        self.compile_resolved_fn_call(fnode, name, generics, args, expected, sp)
    }

    /// A free-function call whose declaration node is already resolved (the
    /// own-import binding's typed target): identity rides the decl node, the
    /// call-site `name` supplies labels.
    pub(crate) fn compile_resolved_fn_call(
        &mut self,
        fnode: InFile<Handle<FnNode>>,
        name: rut_ast::Name,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let fd = fnode.get(self.compile.scope.files()).clone();
        let decl_nid = fd.name.ident;
        let callee_is_async = fd.is_async();
        if fd.linkage() == rut_ast::Linkage::Intrinsic {
            if let Some(r) = self.lower_intrinsic_free(decl_nid, &generics, &args, sp) {
                return r;
            }
            self.compile.build.err(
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
        // The route rides BEFORE the async landing — a host async row
        // is ordinary here (its ret IS `Future<T>`).
        if fd.linkage() == rut_ast::Linkage::Host {
            let ef = self.local_host_as_foreign(decl_nid, fnode, sp)?;
            return self.compile_foreign_call(decl_nid, &ef, generics, args, expected, sp);
        }
        // the checker's env keys by id; the tree's spans die at this
        // boundary (Phase 7 carries the Name through)
        let decl_generics: Vec<crate::vocab::Name> = fd
            .generics
            .iter()
            .map(|g| self.compile.scope.ir_name(fnode.file, *g))
            .collect();
        let bounds: Vec<(crate::vocab::Name, InFile<TyRef>)> = fd
            .bounds
            .iter()
            .map(|(g, t)| {
                (
                    self.compile.scope.ir_name(fnode.file, *g),
                    InFile::new(fnode.file, *t),
                )
            })
            .collect();
        let (params, ret) = (fd.params, fd.ret);
        if generics.len() > decl_generics.len() {
            self.compile.build.err(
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
        let mut subst: Vec<(crate::vocab::Name, TypeId)> = Vec::new();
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
        let callee_ast = self.compile.scope.files().ast(callee_file);
        let param_nodes: Vec<Option<TyRef>> = params
            .iter()
            .map(|p| self.compile.scope.param_ty_in(callee_ast, *p))
            .collect();
        if args.len() != params.len() {
            self.compile.build.err(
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
                        Some(this.compile.resolve_type(callee_file, tn, &subst, None))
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
        // the concrete parameter heads: a `Future<T>` head refuses a
        // non-Future argument as an argument mismatch (the receipt law),
        // never as a generic cannot-infer
        let mut head_mismatch = false;
        for (i, _) in args.iter().enumerate() {
            let head = param_nodes[i].map(|tn| {
                let free =
                    self.free_generics_in(callee_ast, callee_file, tn, &decl_generics, &subst);
                self.in_module(callee_file, |this| {
                    if free.is_empty() {
                        this.compile.resolve_type(callee_file, tn, &subst, None)
                    } else {
                        this.hint_with_placeholders(
                            fnode.map(|h| h.any()),
                            tn,
                            &decl_generics,
                            &subst,
                        )
                    }
                })
            });
            if let Some(param) = head {
                let sp = InFile::new(caller_file, args[i].span(outer_ast));
                if self.reject_non_future_arg(i, param, arg_tys[i], sp) {
                    head_mismatch = true;
                }
            }
        }
        if head_mismatch {
            return Err(());
        }
        for g in &decl_generics {
            if !subst.iter().any(|(n, _)| n == g) {
                self.compile.build.err(
                    sp,
                    format!(
                        "cannot infer generic parameter `{}` — annotate the call: `{}::<..>(..)`",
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
            this.compile.admit_bounds(&bounds, &subst, sp);
            // final param types under the completed substitution
            params
                .iter()
                .map(|p| match this.compile.scope.param_ty(callee_file, *p) {
                    Some(t) => this.compile.resolve_type(callee_file, t, &subst, None),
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
                let base = format!(
                    "argument {} is `{}`, `{}` expected",
                    i + 1,
                    self.ty_name(arg_tys[i]),
                    self.ty_name(ptys[i])
                );
                let msg = match self.future_value_hint(arg_tys[i], ptys[i]) {
                    Some(hint) => format!("{base} — {hint}"),
                    None => base,
                };
                self.compile
                    .build
                    .err(InFile::new(caller_file, a.span(outer_ast)), msg);
            }
        }
        let ret_ty = ret
            .map(|r| self.compile.resolve_type(callee_file, r, &subst, None))
            .unwrap_or(TY_NIL);
        let ret_ty = self.future_ret(callee_is_async, ret_ty);
        let type_args: Vec<crate::keyed::TypeKey> = subst
            .iter()
            .map(|(_, t)| self.compile.types.key_of(*t))
            .collect();
        self.recorder.note_target(crate::keyed::CallTarget::Free {
            decl: self.compile.scope.node_key(fnode.file, fnode.value.any()),
            type_args,
        });
        Ok(ret_ty)
    }

    /// A member call through the type name (`Circle.new(..)`,
    /// `Tally::plus(t, 2)`): project the member once, then emit the
    /// direct call — the pool span is the callee's whole parameter list
    /// (a receiver-bearing member's first argument is the receiver).
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn compile_direct_method(
        &mut self,
        dtext: &str,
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
        let struct_subst: Vec<(crate::vocab::Name, TypeId)> =
            match self.compile.build.find_data(&self.compile.scope, dname) {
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
            dtext,
            dname,
            &struct_subst,
            self_ty,
            mnode,
            member_generics,
            sp,
            mnode.span(self.compile.scope.files()),
            false,
        )?;
        if args.len() != proj.ptys.len() {
            self.compile.build.err(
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
            .get(self.compile.scope.files())
            .params
            .first()
            .is_some_and(|p| self.compile.scope.is_self_param(*p));
        for (i, a) in args.iter().enumerate() {
            let t = self.compile_expr(*a, Some(proj.ptys[i]))?;
            if !self.widens_val(*a, t, proj.ptys[i]) {
                self.compile.build.err(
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
        self.record_local_method_target(dname, mnode, self_ty, &proj.subst, &proj.ptys, proj.ret);
        // the pool span is the callee's whole parameter list: a
        // receiver-bearing member's first argument IS the receiver
        Ok(proj.ret)
    }
}
