//! Body-method calls: an inherent method call on a concrete receiver.

use crate::pkg::body::*;
use crate::pkg::state::TcResult;

use crate::filed::InFile;
use crate::keyed::{
    BodyKey, BoundRow, BoundTarget, CallTarget, GenericParamKey, MemberKey, MemberSig, NodeKey,
    TypeKey,
};
impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Instance-method call on a concrete receiver. The method may be
    /// GENERIC in its own right (`store.get::<T>(a)`, the two-pkg store's
    /// whole surface): its type arguments — spelled at the site or
    /// inferred from the arguments through the same unification the
    /// free-function path runs (`self.get(items$)` binds `T` through the
    /// `Readable<T>` template) — join the CLASS instantiation to form the
    /// completed substitution. That full substitution resolves the
    /// callee's signature AND keys the BodySpec, so a method's parameter
    /// registers are typed per instantiation in the monomorphized frame —
    /// v1's struct-instantiation-only typing is what left a generic
    /// method's `Readable<T>` parameter unresolved (the stale-wrong-value
    /// frames the spike0 e-cluster died of).
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn compile_inherent_call(
        &mut self,
        dname: IdentId,
        struct_args: Vec<TypeId>,
        self_ty: TypeId,
        mnode: InFile<Handle<MethodDeclNode>>,
        _rreg: u16,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        _expected: Option<TypeId>,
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
                        .zip(struct_args.iter().cloned())
                        .collect(),
                    _ => vec![],
                },
                None => vec![],
            };
        let md = mnode.get(self.compile.scope.files()).clone();
        let member_is_async = md.is_async();
        let is_disposal = md.marker().is_some_and(|m| m.ident == sym::DISPOSAL_MARKER);
        let (params, ret) = (md.params, md.ret);
        let dtext = self.type_label_text(dname);
        // the method's name spells against ITS file's text (the member
        // may live in another module than this call)
        let mtext = self
            .compile
            .scope
            .files()
            .text(InFile::new(mnode.file, md.name.span))
            .to_string();
        self.refuse_disposal_call(is_disposal, &mtext, sp)?;
        // a receiver call resolves a SELF-BEARING method: a self-less
        // method is a static — addressed by its owner, never through a
        // receiver. `params.len() - 1` below is safe only under this
        // gate (a zero-param method would underflow it).
        if !params
            .first()
            .is_some_and(|p| self.compile.scope.is_self_param(*p))
        {
            self.compile.build.err(
                sp,
                format!(
                    "`{mtext}` takes no `self` — call it as `{dtext}::{mtext}`, \
                     or spell `self` as its first parameter"
                ),
            );
            return Err(());
        }
        // the method's own generics: the site's explicit list gates
        // first (the arity + resolution law — the helper), then the
        // resolved args join the struct's substitution
        // the checker's env keys by id; the tree's spans die here
        let decl_generics: Vec<crate::vocab::Name> = md
            .generics
            .iter()
            .map(|g| self.compile.scope.ir_name(mnode.file, *g))
            .collect();
        let mbounds: Vec<(crate::vocab::Name, InFile<TyRef>)> = md
            .bounds
            .iter()
            .map(|(g, t)| {
                (
                    self.compile.scope.ir_name(mnode.file, *g),
                    InFile::new(mnode.file, *t),
                )
            })
            .collect();
        let site_args = self.check_method_generics(&mtext, decl_generics.len(), &generics)?;
        let mut subst = struct_subst.clone();
        for (g, t) in decl_generics.iter().cloned().zip(site_args) {
            subst.push((g, t));
        }
        // SAFE BY CONSTRUCTION: the gate above proved a self-bearing
        // method, so its first parameter is the receiver (params.len() ≥ 1).
        if args.len() != params.len() - 1 {
            self.compile.build.err(
                sp,
                format!(
                    "call arity: {} args for {} params",
                    args.len(),
                    params.len() - 1
                ),
            );
            return Err(());
        }
        // the callee's signature may spell `Self`/`T` — resolve under the
        // CALLEE's instantiation (the caller's context is irrelevant)
        let saved = self.env.see_as(subst.clone(), Some(self_ty));
        // the callee's param annotations are ITS file's nodes — read
        // under that file's scope (this runs before the type's window
        // opens below); the shape walks below ride the bound tree
        let callee_ast = self.compile.scope.files().ast(mnode.file);
        let param_nodes: Vec<Option<TyRef>> = self.in_module(mnode.file, |this| {
            params.iter().skip(1).map(|p| this.param_ty(*p)).collect()
        });
        // the unannotated-lambda diagnosis (v1): a lambda whose
        // parameters spell no types cannot drive the method's inference
        // — its body types never reach unification (the shape hint's
        // placeholders would leak into the result). Diagnose with the
        // fix instead of cascading mismatch errors. The callee's
        // annotation walks through ITS file's tree; the lambda
        // arguments are the caller's nodes and read through the walk's.
        for (i, a) in args.iter().enumerate() {
            let Some(tn) = param_nodes[i] else { continue };
            let free = self.free_generics_in(callee_ast, mnode.file, tn, &decl_generics, &subst);
            if free.is_empty() {
                continue;
            }
            if let ExprRef::Lambda(lh) = *a {
                let ln = lh.get(self.ast());
                let (lps, lret) = (ln.params.clone(), ln.ret);
                // FULLY unannotated: no parameter types and no return
                // type — nothing in the lambda's shape can bind the
                // generic (a partially annotated one — the store's
                // `lift(fn (c) -> i64 ..)` — still binds through the
                // annotated half)
                let fully_unannotated =
                    lps.iter().all(|p| self.param_ty(*p).is_none()) && lret.is_none();
                if fully_unannotated {
                    let free_names = free
                        .iter()
                        .map(|g| g.text.to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    self.compile.build.err(sp, format!(
                        "cannot infer `{}` of `{}::{}` from an unannotated lambda — annotate its parameters (`function(x: T) ..`) or spell the type argument (`{}::<{}>(..)`)",
                        free_names,
                        dtext,
                        mtext,
                        mtext,
                        free_names,
                    ));
                    return Err(());
                }
            }
        }
        // the ARGUMENTS' expected types (best-effort): a parameter node
        // still spelling an unbound generic (`a: Readable<T>`) gets no
        // hint — unification binds the generic from the argument;
        // otherwise the hint resolves under the CALLEE's instantiation
        // (the swap above) — and the shape hint (the phase-2 placeholder
        // env) rides fresh placeholder types for the unbound rest.
        // The annotations resolve in the TYPE's module (phase 3).
        let callee_slot = mnode.map(|h| h.any());
        let hints: Vec<Option<TypeId>> = self.in_module(mnode.file, |this| {
            param_nodes
                .iter()
                .map(|tn| match tn {
                    Some(t) if this.free_generics(*t, &decl_generics, &subst).is_empty() => {
                        Some(this.resolve_type_now(*t))
                    }
                    Some(t) => {
                        Some(this.hint_with_placeholders(callee_slot, *t, &decl_generics, &subst))
                    }
                    None => None,
                })
                .collect()
        });
        // the arguments compile under the CALLER's substitution — a
        // lambda argument may spell the CALLER's generics
        // (`ArrFlow::from_flow`'s `fn (x: T) ..` inside the sink's own
        // generic `T`), and the swap above must not leak into their
        // annotation resolution. The hints are type ids (callee-space);
        // no env rides them.
        self.env.set_subst(saved.0.clone());
        let mut arg_tys: Vec<TypeId> = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let expected = hints[i];
            let t = self.compile_expr(*a, expected)?;
            arg_tys.push(t);
        }
        // re-arm the callee's instantiation for the unification and the
        // signature resolution below
        self.env.set_subst(subst.clone());
        // structural unification binds the method's remaining generics —
        // the annotations read in the TYPE's module (phase 3). The
        // arguments' origin sets are PRE-READ in the caller's file's
        // scope (the args are its nodes — law 5)
        let arg_origins: Vec<Vec<TypeId>> = args.iter().map(|a| self.origins_of_expr(*a)).collect();
        self.in_module(mnode.file, |this| {
            for (i, tn) in param_nodes.iter().enumerate() {
                if let Some(tn) = tn {
                    let r = this.unify_generic_val(
                        *tn,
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
                self.compile.build.err(sp, format!(
                    "cannot infer generic parameter `{}` of `{}::{}` — annotate the call: `{}::<..>(..)`",
                    g.text, dtext, mtext, mtext
                ));
                return Err(());
            }
        }
        // inline bounds gate the completed substitution. The callee
        // method's bounds (FILED — each node carries its file) and
        // signature resolve in the TYPE's module (the member-home law
        // puts it there).
        let (ptys, ret_ty) = self.in_module(mnode.file, |this| {
            this.compile.admit_bounds(&mbounds, &subst, sp);
            // final param/ret types under the completed substitution —
            // through the FnCompiler resolver, so `Self` in the method's
            // own signature binds to the receiver (the `new`/`bump` law)
            this.env.set_subst(subst.clone());
            let mut ptys = Vec::new();
            for tn in param_nodes.iter() {
                match tn {
                    Some(t) => ptys.push(this.resolve_type_now(*t)),
                    None => ptys.push(TY_I32),
                }
            }
            let ret_ty = ret.map(|r| this.resolve_type_now(r)).unwrap_or(TY_NIL);
            let ret_ty = this.future_ret(member_is_async, ret_ty);
            this.env.unsee(saved);
            (ptys, ret_ty)
        });
        for (i, _) in args.iter().enumerate() {
            // the argument verdict rides its PRE-READ origin set (the
            // args are the caller's nodes — law 5); the walk is back in
            // the caller's file here, so the refusal files under it
            if !self.widens_val_origins(arg_tys[i], ptys[i], arg_origins[i].clone()) {
                self.compile.build.err(
                    self.at_any(args[i].any()),
                    format!(
                        "argument {} is `{}`, `{}` expected",
                        i + 1,
                        self.ty_name(arg_tys[i]),
                        self.ty_name(ptys[i])
                    ),
                );
            }
        }
        self.note_inherent(dname, mnode, self_ty, &subst, &ptys, ret_ty);
        Ok(ret_ty)
    }

    /// Law 3: `[disposal]` designates the engine's cell-death hook — the
    /// engine alone calls it at refcount zero. No source call target
    /// exists; every method-call lane asks this gate before it
    /// materializes a target.
    pub(crate) fn refuse_disposal_call(
        &mut self,
        is_disposal: bool,
        name: &str,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        if is_disposal {
            self.compile.build.err(
                sp,
                format!(
                    "`{name}` is the engine's cell-death hook — a `[disposal]` member runs at refcount zero and cannot be called"
                ),
            );
            return Err(());
        }
        Ok(())
    }

    fn key_of_node<T: rut_ast::NodeKind>(&self, at: InFile<Handle<T>>) -> NodeKey {
        self.compile.scope.node_key(at.file, at.value.any())
    }

    fn bound_rows(
        &mut self,
        file: ModuleId,
        bounds: &[(rut_ast::Name, TyRef)],
        subst: &[(crate::vocab::Name, TypeId)],
        member: &NodeKey,
    ) -> Vec<BoundRow> {
        let mut out = Vec::new();
        for (g, t) in bounds {
            let param = GenericParamKey {
                owner: member.clone(),
                param: self.ir_name(*g),
            };
            let bound = self.bound_target(file, *t, subst);
            out.push(BoundRow { param, bound });
        }
        out
    }

    fn bound_target(
        &mut self,
        file: ModuleId,
        t: TyRef,
        subst: &[(crate::vocab::Name, TypeId)],
    ) -> BoundTarget {
        if let TyRef::Union(h) = t {
            let elems = h.get(self.compile.scope.ast(file)).elems.clone();
            return BoundTarget::Union(
                elems
                    .into_iter()
                    .map(|e| self.bound_ty_key(file, e, subst))
                    .collect(),
            );
        }
        let ty = self.resolve_bound_ast(file, t, subst);
        if let TyKind::IfaceObj { iface_id, .. } = *self.compile.types.table().kind(ty) {
            if let Some(key) = self.compile.types.iface_key(iface_id).cloned() {
                return BoundTarget::Iface(key);
            }
        }
        BoundTarget::Type(self.compile.types.key_of(ty))
    }

    fn bound_ty_key(
        &mut self,
        file: ModuleId,
        t: TyRef,
        subst: &[(crate::vocab::Name, TypeId)],
    ) -> TypeKey {
        let ty = self.resolve_bound_ast(file, t, subst);
        self.compile.types.key_of(ty)
    }

    fn resolve_bound_ast(
        &mut self,
        file: ModuleId,
        t: TyRef,
        subst: &[(crate::vocab::Name, TypeId)],
    ) -> TypeId {
        self.in_module(file, |this| {
            Some(this.compile.resolve_type(file, t, subst, None))
        })
        .unwrap_or(TY_ERR)
    }

    pub(crate) fn local_member_key(
        &mut self,
        owner: &crate::keyed::DeclEntry,
        mnode: InFile<Handle<MethodDeclNode>>,
        receiver: TypeId,
        subst: &[(crate::vocab::Name, TypeId)],
        ptys: &[TypeId],
        ret: TypeId,
    ) -> MemberKey {
        let md = mnode.get(self.compile.scope.files()).clone();
        let owner_key = owner.key.clone();
        let member_key = self.key_of_node(mnode);
        let type_args: Vec<TypeKey> = subst
            .iter()
            .map(|(_, t)| self.compile.types.key_of(*t))
            .collect();
        let requires = self.bound_rows(mnode.file, &md.bounds, subst, &member_key);
        let sig = MemberSig {
            generics: md
                .generics
                .iter()
                .map(|g| self.compile.scope.ir_name(mnode.file, *g))
                .collect(),
            takes_self: md
                .params
                .first()
                .is_some_and(|p| self.compile.scope.is_self_param(*p)),
            params: ptys.iter().map(|t| self.compile.types.key_of(*t)).collect(),
            ret: self.compile.types.key_of(ret),
            marker: md
                .marker()
                .map(|m| self.compile.scope.ir_name(mnode.file, m)),
            requires,
            vis: match md.vis() {
                Some(Vis::Pub) => FieldVis::Pub,
                Some(Vis::Pkg) => FieldVis::Pkg,
                _ => FieldVis::Private,
            },
        };
        MemberKey {
            owner: owner_key,
            member: member_key.clone(),
            receiver: self.compile.types.key_of(receiver),
            type_args: type_args.clone(),
            sig,
            body: Some(BodyKey::Node {
                node: member_key,
                type_args,
            }),
        }
    }

    #[allow(clippy::too_many_arguments)] // the resolved call facts — plumbing
    pub(crate) fn record_local_method_target(
        &mut self,
        dname: IdentId,
        mnode: InFile<Handle<MethodDeclNode>>,
        receiver: TypeId,
        subst: &[(crate::vocab::Name, TypeId)],
        ptys: &[TypeId],
        ret: TypeId,
    ) {
        if let Some(d) = self
            .compile
            .build
            .find_data(&self.compile.scope, dname)
            .cloned()
        {
            let mk = self.local_member_key(&d, mnode, receiver, subst, ptys, ret);
            self.recorder.note_target(CallTarget::Method(mk));
        }
    }

    #[allow(clippy::too_many_arguments)] // the resolved call facts — plumbing
    pub(crate) fn note_inherent(
        &mut self,
        dname: IdentId,
        mnode: InFile<Handle<MethodDeclNode>>,
        receiver: TypeId,
        subst: &[(crate::vocab::Name, TypeId)],
        params: &[TypeId],
        ret: TypeId,
    ) {
        let mut ptys = vec![receiver];
        ptys.extend_from_slice(params);
        self.record_local_method_target(dname, mnode, receiver, subst, &ptys, ret);
    }
}
