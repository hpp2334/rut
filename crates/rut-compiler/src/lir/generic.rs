//! Generic instantiation by structural unification:
//! explicit call-site arguments first, then inference from argument
//! types through builtin containers ([T]/Option/Result) and fn
//! types. The completed substitution keys the Inst in the
//! monomorphization queue.

use super::*;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// generic params in a type node that are not yet bound
    pub(crate) fn free_generics(
        &self,
        node: TyRef,
        decl_generics: &[rut_ir::Name],
        subst: &[(rut_ir::Name, TypeId)],
    ) -> Vec<rut_ir::Name> {
        let mut out = Vec::new();
        self.collect_free(node, decl_generics, subst, &mut out);
        out
    }

    pub(crate) fn collect_free(
        &self,
        node: TyRef,
        decl_generics: &[rut_ir::Name],
        subst: &[(rut_ir::Name, TypeId)],
        out: &mut Vec<rut_ir::Name>,
    ) {
        match node {
            TyRef::Path(h) => {
                let segs = h.get(self.ctx.ast).segs.clone();
                for seg in &segs {
                    let n = self.ctx.ir_name(seg.name);
                    if decl_generics.iter().any(|g| g.id == n.id)
                        && !subst.iter().any(|(x, _)| x.id == n.id)
                        && !out.iter().any(|x| x.id == n.id)
                    {
                        out.push(n);
                    }
                    for g in &seg.generics {
                        self.collect_free(*g, decl_generics, subst, out);
                    }
                }
            }
            TyRef::Fn(h) => {
                let n = h.get(self.ctx.ast);
                let (params, ret) = (n.params.clone(), n.ret);
                for p in params {
                    self.collect_free(p, decl_generics, subst, out);
                }
                if let Some(r) = ret {
                    self.collect_free(r, decl_generics, subst, out);
                }
            }
            TyRef::Array(h) => {
                self.collect_free(h.get(self.ctx.ast).elem, decl_generics, subst, out);
            }
            _ => {}
        }
    }

    /// The best-effort EXPECTED type for an argument whose parameter node
    /// still mentions unbound generics (`f: fn(DeriveCtx) -> T` at a
    /// call that has not inferred `T` yet): the free generics bind to
    /// fresh placeholder types for the hint only, so a spelled lambda
    /// (`fn (ctx) -> str { .. }`) takes its parameter annotations from
    /// the BOUND part of the shape — unification then binds the real
    /// values from the completed argument.
    pub(crate) fn hint_with_placeholders(
        &mut self,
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
            let ph = self.ctx.param_placeholder(g.clone());
            hinted.retain(|(n, _)| n.id != g.id);
            hinted.push((g.clone(), ph));
        }
        let saved = std::mem::replace(&mut self.subst, hinted);
        let t = self.resolve_type_now(node);
        self.subst = saved;
        t
    }

    /// structural unification: bind generic params from an argument's type
    pub(crate) fn unify_generic(
        &mut self,
        param_node: TyRef,
        arg_ty: TypeId,
        decl_generics: &[rut_ir::Name],
        subst: &mut Vec<(rut_ir::Name, TypeId)>,
        sp: rut_ast::lexer::span::Span,
    ) -> TcResult<()> {
        self.unify_generic_val(param_node, None, arg_ty, decl_generics, subst, sp)
    }

    /// [`Self::unify_generic`] with the argument's expression: the
    /// value position reads the boxed passes (a boxed value whose
    /// tracked origin names the compared concrete type answers there).
    pub(crate) fn unify_generic_val(
        &mut self,
        param_node: TyRef,
        arg_node: Option<ExprRef>,
        arg_ty: TypeId,
        decl_generics: &[rut_ir::Name],
        subst: &mut Vec<(rut_ir::Name, TypeId)>,
        sp: rut_ast::lexer::span::Span,
    ) -> TcResult<()> {
        let bind = |name: rut_ir::Name, ty: TypeId, subst: &mut Vec<(rut_ir::Name, TypeId)>| {
            if let Some(e) = subst.iter_mut().find(|(n, _)| n.id == name.id) {
                e.1 = ty;
            } else {
                subst.push((name, ty));
            }
        };
        // the TyPath arms' guard inputs, pre-read once (the slot match
        // cannot re-borrow the node in its guards)
        let path_segs: Option<Vec<PathSeg>> = match param_node {
            TyRef::Path(h) => Some(h.get(self.ctx.ast).segs.clone()),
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
                let gname = self.ctx.ir_name(segs[0].name);
                if decl_generics.iter().any(|g| g.id == name) {
                    if let Some(&(_, prev)) = subst.iter().find(|(n, _)| n.id == name) {
                        // the quiet-audit law: a poison argument carries
                        // no identity — binding it never conflicts
                        // (`prev != arg_ty` against `<err>` would read
                        // as a false contradiction), and the poison
                        // binder keeps every later check quiet through
                        // the widens door
                        if prev != arg_ty
                            && !self.ctx.ty_is_err(prev)
                            && !self.ctx.ty_is_err(arg_ty)
                        {
                            self.ctx.err(
                                sp,
                                format!(
                                    "generic parameter `{}` binds to both `{}` and `{}`",
                                    self.ctx.spelling(segs[0].name),
                                    self.ctx.type_name(prev),
                                    self.ctx.type_name(arg_ty)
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
                let want = self.ctx.resolve_sig_ty(param_node, subst, self.self_ty);
                let ok = match arg_node {
                    Some(n) => self.widens_val(n, arg_ty, want),
                    None => self.widens(arg_ty, want),
                };
                if !ok {
                    self.ctx.err(
                        sp,
                        format!(
                            "argument is `{}`, `{}` expected",
                            self.ctx.type_name(arg_ty),
                            self.ctx.type_name(want)
                        ),
                    );
                    return Err(());
                }
                Ok(())
            }
            TyRef::Array(ah) => {
                // `[T]` against an array argument — unify element-wise
                //: `fn f<T>(xs: [T])`. The quiet-audit law: a poison
                // argument spells no shape — the array verdict stays
                // silent (the call fails, the failure propagates
                // quietly)
                let elem = ah.get(self.ctx.ast).elem;
                if self.ctx.ty_is_err(arg_ty) {
                    return Err(());
                }
                let arg_kind = self.ctx.types.kind(arg_ty).clone();
                if let TyKind::Array { elem: arg_elem } = arg_kind {
                    self.unify_generic(elem, arg_elem, decl_generics, subst, sp)
                } else {
                    self.ctx.err(
                        sp,
                        format!(
                            "argument is `{}`, an array `[..]` expected",
                            self.ctx.type_name(arg_ty)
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
                if self.ctx.ty_is_err(arg_ty) {
                    return Err(());
                }
                let Some(elem) = self.ctx.future_elem(arg_ty) else {
                    self.ctx.err(
                        sp,
                        format!(
                            "argument is `{}`, a `Future<..>` expected",
                            self.ctx.type_name(arg_ty)
                        ),
                    );
                    return Err(());
                };
                let concrete = [elem];
                if concrete.len() != arg_nodes.len() {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}` takes {} type argument(s), {} given",
                            self.ctx.spelling(segs[0].name),
                            concrete.len(),
                            arg_nodes.len()
                        ),
                    );
                    return Err(());
                }
                for (node, c) in arg_nodes.iter().zip(concrete) {
                    self.unify_generic(*node, c, decl_generics, subst, sp)?;
                }
                Ok(())
            }
            TyRef::Path(_)
                if path_segs.as_ref().is_some_and(|s| {
                    s.len() == 1
                        && !s[0].generics.is_empty()
                        && self
                            .ctx
                            .find_iface(s[0].name.ident)
                            .map(|t| !t.generics.is_empty())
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
                if self.ctx.ty_is_err(arg_ty) {
                    return Err(());
                }
                let concrete: Vec<TypeId> = match self.ctx.types.kind(arg_ty).clone() {
                    TyKind::IfaceObj { iface_id, .. } => {
                        let hit = self
                            .ctx
                            .iface_inst
                            .iter()
                            .find(|(_, &id)| id == iface_id)
                            .map(|(k, _)| k.clone());
                        match hit {
                            Some((n, args)) if n == tname => args,
                            _ => {
                                self.ctx.err(
                                    sp,
                                    format!(
                                        "argument is `{}`, `{}` expected",
                                        self.ctx.type_name(arg_ty),
                                        self.ctx.spelling(segs[0].name)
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
                        self.ctx.err(sp, format!(
                            "cannot infer `{}`'s type arguments from `{}` — annotate the binding or pass an interface-typed value",
                            self.ctx.spelling(segs[0].name),
                            self.ctx.type_name(arg_ty)
                        ));
                        return Err(());
                    }
                };
                if concrete.len() != arg_nodes.len() {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}` takes {} type argument(s), {} given",
                            self.ctx.spelling(segs[0].name),
                            concrete.len(),
                            arg_nodes.len()
                        ),
                    );
                    return Err(());
                }
                for (node, c) in arg_nodes.iter().zip(concrete) {
                    self.unify_generic(*node, c, decl_generics, subst, sp)?;
                }
                Ok(())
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
                Ok(())
            }
            TyRef::Path(_) => {
                // builtin containers (`opaque`): resolve and compare — the
                // core names, gated on the use statement like everywhere
                // else (an unused name falls through to `resolve_type`,
                // which reports it as not in scope)
                let want = self.ctx.resolve_sig_ty(param_node, subst, self.self_ty);
                if !self.widens(arg_ty, want) {
                    self.ctx.err(
                        sp,
                        format!(
                            "argument is `{}`, `{}` expected",
                            self.ctx.type_name(arg_ty),
                            self.ctx.type_name(want)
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
                    let n = fh.get(self.ctx.ast);
                    (n.params.clone(), n.ret)
                };
                if self.ctx.ty_is_err(arg_ty) {
                    return Err(());
                }
                let arg_kind = self.ctx.types.kind(arg_ty).clone();
                if let TyKind::Fn {
                    params: aps,
                    ret: ar,
                } = arg_kind
                {
                    if params.len() != aps.len() {
                        self.ctx.err(sp, "fn type arity mismatch");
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
                            self.ctx.err(
                                sp,
                                format!("argument is `{}`, `nil` expected", self.ctx.type_name(ar)),
                            );
                            Err(())
                        }
                    }
                } else {
                    self.ctx.err(
                        sp,
                        format!(
                            "expected an fn type, found `{}`",
                            self.ctx.type_name(arg_ty)
                        ),
                    );
                    Err(())
                }
            }
            _ => {
                let want = self.ctx.resolve_sig_ty(param_node, subst, self.self_ty);
                // the quiet-audit law: a poison argument skips the
                // equality verdict
                if want != arg_ty && !self.ctx.ty_is_err(arg_ty) && !self.ctx.ty_is_err(want) {
                    self.ctx.err(
                        sp,
                        format!(
                            "argument is `{}`, `{}` expected",
                            self.ctx.type_name(arg_ty),
                            self.ctx.type_name(want)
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
