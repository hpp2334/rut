//! Generic instantiation by structural unification:
//! explicit call-site arguments first, then inference from argument
//! types through builtin containers ([T]/Option/Result) and fn
//! types. The completed substitution keys the BodySpec in the
//! monomorphization queue.

use super::*;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// generic params in a type node that are not yet bound — the node
    /// is a LOCAL of the walk in progress (read through the walk's
    /// tree); a node of another file's decl reads through that file's
    /// tree ([`Self::free_generics_in`])
    pub(crate) fn free_generics(
        &self,
        node: TyRef,
        decl_generics: &[rut_ir::Name],
        subst: &[(rut_ir::Name, TypeId)],
    ) -> Vec<rut_ir::Name> {
        let file = self.module();
        self.free_generics_in(self.ast(), file, node, decl_generics, subst)
    }

    /// [`Self::free_generics`] against an EXPLICIT tree — the read door
    /// for a node of a file the walk has not entered (a callee's
    /// annotation read before its window opens). `ast`/`file` name the
    /// node's own file: the name spellings join THAT file's text.
    pub(crate) fn free_generics_in(
        &self,
        ast: &Ast,
        file: crate::module_tree::ModuleId,
        node: TyRef,
        decl_generics: &[rut_ir::Name],
        subst: &[(rut_ir::Name, TypeId)],
    ) -> Vec<rut_ir::Name> {
        let mut out = Vec::new();
        self.collect_free(ast, file, node, decl_generics, subst, &mut out);
        out
    }

    pub(crate) fn collect_free(
        &self,
        ast: &Ast,
        file: crate::module_tree::ModuleId,
        node: TyRef,
        decl_generics: &[rut_ir::Name],
        subst: &[(rut_ir::Name, TypeId)],
        out: &mut Vec<rut_ir::Name>,
    ) {
        match node {
            TyRef::Path(h) => {
                let segs = h.get(ast).segs.clone();
                for seg in &segs {
                    // the name spells against ITS file's text (the
                    // annotation's own file — not the walk's)
                    let n = rut_ir::Name::new(
                        seg.name.ident,
                        self.pkg_scope
                            .files()
                            .text(InFile::new(file, seg.name.span)),
                    );
                    if decl_generics.iter().any(|g| g.id == n.id)
                        && !subst.iter().any(|(x, _)| x.id == n.id)
                        && !out.iter().any(|x| x.id == n.id)
                    {
                        out.push(n);
                    }
                    for g in &seg.generics {
                        self.collect_free(ast, file, *g, decl_generics, subst, out);
                    }
                }
            }
            TyRef::Fn(h) => {
                let n = h.get(ast);
                let (params, ret) = (n.params.clone(), n.ret);
                for p in params {
                    self.collect_free(ast, file, p, decl_generics, subst, out);
                }
                if let Some(r) = ret {
                    self.collect_free(ast, file, r, decl_generics, subst, out);
                }
            }
            TyRef::Array(h) => {
                self.collect_free(ast, file, h.get(ast).elem, decl_generics, subst, out);
            }
            _ => {}
        }
    }

    /// The best-effort EXPECTED type for an argument whose parameter node
    /// still mentions unbound generics (`f: fn(DeriveCtx) -> T` at a
    /// call that has not inferred `T` yet): the free generics bind to
    /// fresh placeholder types for the hint only, so a spelled lambda
    /// (`fn (scope, types) -> str { .. }`) takes its parameter annotations from
    /// the BOUND part of the shape — unification then binds the real
    /// values from the completed argument.
    pub(crate) fn hint_with_placeholders(
        &mut self,
        decl: InFile<AnyHandle>,
        node: TyRef,
        decl_generics: &[rut_ir::Name],
        subst: &[(rut_ir::Name, TypeId)],
    ) -> TypeId {
        let free = self.free_generics(node, decl_generics, subst);
        if free.is_empty() {
            return self.resolve_type_now(node);
        }
        let mut hinted = subst.to_vec();
        for g in &free {
            // the callee's OWN declaration names the placeholder row
            // (Law 5's parameter clause)
            let ph = self
                .types
                .param_placeholder(self.pkg_scope.in_pkg(decl), g.clone());
            hinted.retain(|(n, _)| n.id != g.id);
            hinted.push((g.clone(), ph));
        }
        let saved = self.env.see_as(hinted, self.env.self_ty());
        let t = self.resolve_type_now(node);
        self.env.unsee(saved);
        t
    }

    /// structural unification: bind generic params from an argument's type
    pub(crate) fn unify_generic(
        &mut self,
        param_node: TyRef,
        arg_ty: TypeId,
        decl_generics: &[rut_ir::Name],
        subst: &mut Vec<(rut_ir::Name, TypeId)>,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        self.unify_generic_val(param_node, None, arg_ty, decl_generics, subst, sp)
    }

    /// [`Self::unify_generic`] with the value position's verdict: the
    /// boxed passes read the argument's tracked origins. The origins are
    /// PRE-READ — `Some(set)` in the value position (computed in the
    /// ARGUMENT's own file's scope at the call site: a unify window may
    /// run under the callee's file, and a caller node never rides the
    /// walk's tree there — law 5), `None` for the type-only verdict.
    pub(crate) fn unify_generic_val(
        &mut self,
        param_node: TyRef,
        arg_origins: Option<Vec<TypeId>>,
        arg_ty: TypeId,
        decl_generics: &[rut_ir::Name],
        subst: &mut Vec<(rut_ir::Name, TypeId)>,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        let bind = |name: rut_ir::Name, ty: TypeId, subst: &mut Vec<(rut_ir::Name, TypeId)>| {
            if let Some(e) = subst.iter_mut().rev().find(|(n, _)| n.id == name.id) {
                e.1 = ty;
            } else {
                subst.push((name, ty));
            }
        };
        // the TyPath arms' guard inputs, pre-read once (the slot match
        // cannot re-borrow the node in its guards)
        let path_segs: Option<Vec<PathSeg>> = match param_node {
            TyRef::Path(h) => Some(h.get(self.ast()).segs.clone()),
            _ => None,
        };
        match param_node {
            TyRef::Path(_)
                if path_segs
                    .as_ref()
                    .is_some_and(|s| s.len() == 1 && s[0].generics.is_empty()) =>
            {
                let segs = path_segs.expect("guard checked");
                let name = segs[0].name.ident;
                let gname = self.ir_name(segs[0].name);
                if decl_generics.iter().any(|g| g.id == name) {
                    if let Some(&(_, prev)) = subst.iter().rev().find(|(n, _)| n.id == name) {
                        // the quiet-audit law: a poison argument carries
                        // no identity — binding it never conflicts
                        // (`prev != arg_ty` against `<err>` would read
                        // as a false contradiction), and the poison
                        // binder keeps every later check quiet through
                        // the widens door
                        if prev != arg_ty && !self.types.is_err(prev) && !self.types.is_err(arg_ty)
                        {
                            self.build.err(
                                sp,
                                format!(
                                    "generic parameter `{}` binds to both `{}` and `{}`",
                                    self.spelling(segs[0].name),
                                    self.ty_name(prev),
                                    self.ty_name(arg_ty)
                                ),
                            );
                            return Err(());
                        }
                    }
                    bind(gname, arg_ty, subst);
                    return Ok(());
                }
                // non-generic: resolve and compare — a registered impl
                // (nominal widening) counts as a match
                let want_module = self.module();
                let want_self = self.env.self_ty();
                let want = self.types.resolve(
                    self.build,
                    self.pkg_scope,
                    self.names,
                    &mut AskCtx::new(self.inputs, self.pkg_scope, self.hosts),
                    want_module,
                    param_node,
                    subst,
                    want_self,
                );
                let ok = match arg_origins.clone() {
                    Some(origins) => self.widens_val_origins(arg_ty, want, origins),
                    None => self.widens(arg_ty, want),
                };
                if !ok {
                    self.build.err(
                        sp,
                        format!(
                            "argument is `{}`, `{}` expected",
                            self.ty_name(arg_ty),
                            self.ty_name(want)
                        ),
                    );
                    return Err(());
                }
                Ok(())
            }
            // the structural verdicts of `unify_array_param`: `[T]`
            // element-wise, the closed `Future<T>`, the generic iface
            // instantiation, the free-generics defer. `Ok(None)` — none
            // of the four arms guard the node; what followed answers
            // (the plain path, the fn type, the fallback).
            _ => {
                if let Some(()) =
                    self.unify_array_param(param_node, path_segs, arg_ty, decl_generics, subst, sp)?
                {
                    return Ok(());
                }
                match param_node {
                    TyRef::Path(_) => {
                        // builtin containers (`opaque`): resolve and compare — the
                        // core names, gated on the import like everywhere
                        // else (an unused name falls through to the leaf resolver,
                        // which reports it as not in scope)
                        let want_module = self.module();
                        let want_self = self.env.self_ty();
                        let want = self.types.resolve(
                            self.build,
                            self.pkg_scope,
                            self.names,
                            &mut AskCtx::new(self.inputs, self.pkg_scope, self.hosts),
                            want_module,
                            param_node,
                            subst,
                            want_self,
                        );
                        if !self.widens(arg_ty, want) {
                            self.build.err(
                                sp,
                                format!(
                                    "argument is `{}`, `{}` expected",
                                    self.ty_name(arg_ty),
                                    self.ty_name(want)
                                ),
                            );
                            Err(())
                        } else {
                            Ok(())
                        }
                    }
                    TyRef::Fn(fh) => {
                        // fn(P1, P2) -> R against the arg's fn type. The
                        // quiet-audit law: a poison argument spells no shape —
                        // the fn-type verdict stays silent
                        let (params, ret) = {
                            let n = fh.get(self.ast());
                            (n.params.clone(), n.ret)
                        };
                        if self.types.is_err(arg_ty) {
                            return Err(());
                        }
                        let arg_kind = self.types.table().kind(arg_ty).clone();
                        if let TyKind::Fn {
                            params: aps,
                            ret: ar,
                        } = arg_kind
                        {
                            if params.len() != aps.len() {
                                self.build.err(sp, "function type arity mismatch");
                                return Err(());
                            }
                            for (p, a) in params.iter().zip(aps.iter()) {
                                self.unify_generic(*p, *a, decl_generics, subst, sp)?;
                            }
                            match ret {
                                Some(r) => self.unify_generic(r, ar, decl_generics, subst, sp),
                                // an omitted return is STRUCTURE (`None`): the
                                // nil row against the arg's — the same verdict
                                // the parse's synthesized path produced
                                None if self.widens(ar, TY_NIL) => Ok(()),
                                None => {
                                    self.build.err(
                                        sp,
                                        format!(
                                            "argument is `{}`, `nil` expected",
                                            self.ty_name(ar)
                                        ),
                                    );
                                    Err(())
                                }
                            }
                        } else {
                            self.build.err(
                                sp,
                                format!(
                                    "expected a function type, found `{}`",
                                    self.ty_name(arg_ty)
                                ),
                            );
                            Err(())
                        }
                    }
                    _ => {
                        let want_module = self.module();
                        let want_self = self.env.self_ty();
                        let want = self.types.resolve(
                            self.build,
                            self.pkg_scope,
                            self.names,
                            &mut AskCtx::new(self.inputs, self.pkg_scope, self.hosts),
                            want_module,
                            param_node,
                            subst,
                            want_self,
                        );
                        // the quiet-audit law: a poison argument skips the
                        // equality verdict
                        if want != arg_ty && !self.types.is_err(arg_ty) && !self.types.is_err(want)
                        {
                            self.build.err(
                                sp,
                                format!(
                                    "argument is `{}`, `{}` expected",
                                    self.ty_name(arg_ty),
                                    self.ty_name(want)
                                ),
                            );
                            Err(())
                        } else {
                            Ok(())
                        }
                    }
                }
            }
        }
    }

    /// The structural verdicts of the unify walk: `[T]` against an array
    /// argument element-wise, the closed `Future<T>` handle, the generic
    /// iface instantiation, and the free-generics defer. `Ok(None)` — none
    /// of the four arms guard the node; the caller's remaining arms answer.
    fn unify_array_param(
        &mut self,
        param_node: TyRef,
        path_segs: Option<Vec<PathSeg>>,
        arg_ty: TypeId,
        decl_generics: &[rut_ir::Name],
        subst: &mut Vec<(rut_ir::Name, TypeId)>,
        sp: ModuleFileSpan,
    ) -> TcResult<Option<()>> {
        match param_node {
            TyRef::Array(ah) => {
                // `[T]` against an array argument — unify element-wise
                //: `fn f<T>(xs: [T])`. The quiet-audit law: a poison
                // argument spells no shape — the array verdict stays
                // silent (the call fails, the failure propagates
                // quietly)
                let elem = ah.get(self.ast()).elem;
                if self.types.is_err(arg_ty) {
                    return Err(());
                }
                let arg_kind = self.types.table().kind(arg_ty).clone();
                if let TyKind::Array { elem: arg_elem } = arg_kind {
                    self.unify_generic(elem, arg_elem, decl_generics, subst, sp)
                        .map(Some)
                } else {
                    self.build.err(
                        sp,
                        format!(
                            "argument is `{}`, an array `[..]` expected",
                            self.ty_name(arg_ty)
                        ),
                    );
                    Err(())
                }
            }
            TyRef::Path(_)
                if path_segs.as_ref().is_some_and(|s| {
                    s.len() == 1
                        && !s[0].generics.is_empty()
                        && s[0].name.ident == rut_ir::sym::FUTURE
                }) && !self
                    .free_generics(param_node, decl_generics, subst)
                    .is_empty() =>
            {
                let segs = path_segs.expect("guard checked");
                // the closed `Future<T>` handle (v20): a generic handle
                // parameter against a future argument unifies through
                // the element — `fn launch<T>(f: Future<T>)` over
                // `Future<nil>` binds `T := nil` structurally, no trait
                // machinery anywhere
                let arg_nodes = segs[0].generics.clone();
                // the quiet-audit law: a poison argument spells no
                // shape — the Future verdict stays silent
                if self.types.is_err(arg_ty) {
                    return Err(());
                }
                let Some(elem) = self.types.future_elem(arg_ty) else {
                    self.build.err(
                        sp,
                        format!(
                            "argument is `{}`, a `Future<..>` expected",
                            self.ty_name(arg_ty)
                        ),
                    );
                    return Err(());
                };
                let concrete = [elem];
                if concrete.len() != arg_nodes.len() {
                    self.build.err(
                        sp,
                        format!(
                            "`{}` takes {} type argument(s), {} given",
                            self.spelling(segs[0].name),
                            concrete.len(),
                            arg_nodes.len()
                        ),
                    );
                    return Err(());
                }
                for (node, c) in arg_nodes.iter().zip(concrete) {
                    self.unify_generic(*node, c, decl_generics, subst, sp)?;
                }
                Ok(Some(()))
            }
            TyRef::Path(_)
                if path_segs.as_ref().is_some_and(|s| {
                    s.len() == 1
                        && !s[0].generics.is_empty()
                        && self
                            .build
                            .find_iface(self.pkg_scope, s[0].name.ident)
                            .map(|t| matches!(&t.kind, crate::keyed::DeclSpec::Interface { generics, .. } if !generics.is_empty()))
                            .unwrap_or(false)
                }) && !self
                    .free_generics(param_node, decl_generics, subst)
                    .is_empty() =>
            {
                let segs = path_segs.expect("guard checked");
                // a generic trait's instantiation against a concrete
                // argument (`fn read_id<T>(a: Readable<T>)` over
                // `Source<str>`): the widening's trait args come from the
                // target's registered parameterized trait impl, re-resolved
                // under the target's own substitution (`Readable<T>` →
                // `Readable<str>`, the phase-2 unification) — then the
                // param's argument slots unify against them element-wise,
                // binding `T := str`. A trait-object argument unifies
                // through its own instantiation's args.
                let tname = segs[0].name.ident;
                let arg_nodes = segs[0].generics.clone();
                // the quiet-audit law: a poison argument spells no
                // shape — both inference verdicts below stay silent
                if self.types.is_err(arg_ty) {
                    return Err(());
                }
                let concrete: Vec<TypeId> = match self.types.table().kind(arg_ty).clone() {
                    TyKind::IfaceObj { iface_id, .. } => {
                        // the descriptor's own record names its base and
                        // its arguments — no reverse read
                        let desc = self.types.iface(iface_id);
                        match (desc.base.id == tname).then(|| desc.args.clone()) {
                            Some(args) => args,
                            None => {
                                self.build.err(
                                    sp,
                                    format!(
                                        "argument is `{}`, `{}` expected",
                                        self.ty_name(arg_ty),
                                        self.spelling(segs[0].name)
                                    ),
                                );
                                return Err(());
                            }
                        }
                    }
                    _ => {
                        // the declaration now carries the args, but this
                        // cut's inference lane is not wired to them: the
                        // call must pass an interface-typed value or
                        // annotate (a later inference lane reads the
                        // declaration's applied rows).
                        self.build.err(sp, format!(
                            "cannot infer `{}`'s type arguments from `{}` — annotate the binding or pass an interface-typed value",
                            self.spelling(segs[0].name),
                            self.ty_name(arg_ty)
                        ));
                        return Err(());
                    }
                };
                if concrete.len() != arg_nodes.len() {
                    self.build.err(
                        sp,
                        format!(
                            "`{}` takes {} type argument(s), {} given",
                            self.spelling(segs[0].name),
                            concrete.len(),
                            arg_nodes.len()
                        ),
                    );
                    return Err(());
                }
                for (node, c) in arg_nodes.iter().zip(concrete) {
                    self.unify_generic(*node, c, decl_generics, subst, sp)?;
                }
                Ok(Some(()))
            }
            TyRef::Path(_)
                if !self
                    .free_generics(param_node, decl_generics, subst)
                    .is_empty() =>
            {
                // a param naming free generics cannot resolve under the
                // env this lane holds — the compare DEFERS to the
                // completed-substitution ptys pass (free.rs / inline.rs),
                // the lane that owns the proof; the completeness check
                // there owns the unbindable case
                Ok(Some(()))
            }
            _ => Ok(None),
        }
    }
}
