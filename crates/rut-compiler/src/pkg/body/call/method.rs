//! Method dispatch on a value receiver: resolution through inherent and registered trait impls, plus the missing-method diagnostic and receiver naming.

use crate::pkg::state::TcResult;

/// `find_foreign_inherent`'s hit row: `(export row, method index,
/// struct substitution args, decl name when the struct is generic)`.
type ForeignInherentHit = (usize, usize, Vec<(rut_ir::Name, TypeId)>, Option<IdentId>);

use crate::pkg::body::*;

impl<'a, 'b> FnCompiler<'a, 'b> {
    #[allow(clippy::too_many_arguments)] // call site + source spelling — plumbing, not an API to nest
    pub(crate) fn compile_method(
        &mut self,
        recv: ExprRef,
        name: rut_ir::Name,
        name_sp: rut_ast::Name,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let m = self.recorder.mark();
        let ty =
            match self.compile_method_inner(recv, name.id, name_sp, generics, args, expected, sp) {
                Ok(t) => t,
                Err(e) => {
                    self.recorder.abort(m);
                    return Err(e);
                }
            };
        let ch = self.recorder.peek_children(m);
        let bypass = match recv {
            ExprRef::Path(ph)
                if ph.get(self.ast()).segs.len() == 1
                    && ph.get(self.ast()).segs[0].generics.is_empty() =>
            {
                let id = ph.get(self.ast()).segs[0].name.ident;
                self.fn_scope
                    .lookup(id)
                    .map(|(lr, l)| (lr, self.types.key_of(l.ty())))
            }
            _ => None,
        };
        let pre = self.recorder.take_pre_args();
        let (recv_plan, recv_ty, pre_nodes, args_nodes) = if let Some((lr, rkey)) = bypass {
            let pre_nodes = ch.get(..pre.min(ch.len())).unwrap_or(&[]).to_vec();
            let args = ch.get(pre..).unwrap_or(&[]).to_vec();
            (crate::typed::RecvIr::Local(lr), rkey, pre_nodes, args)
        } else if let Some(first) = ch.first().copied() {
            let start = 1 + pre.min(ch.len().saturating_sub(1));
            let pre_nodes = ch.get(1..start).unwrap_or(&[]).to_vec();
            let args = ch.get(start..).unwrap_or(&[]).to_vec();
            (
                crate::typed::RecvIr::Expr(first),
                self.recorder.node_ty(first),
                pre_nodes,
                args,
            )
        } else {
            self.recorder.abort(m);
            return Err(());
        };
        let target = self
            .recorder
            .take_target()
            .expect("every resolved method records its keyed target");
        let method_type_args = match &target {
            crate::keyed::CallTarget::Open {
                method_type_args, ..
            } => method_type_args.clone(),
            _ => Vec::new(),
        };
        let facts = self.recorder.take_facts();
        let call = crate::typed::CallIr {
            target,
            facts,
            recv: Some(recv_plan),
            pre_args: pre_nodes,
            args: args_nodes,
        };
        let is_open = self
            .types
            .lookup_key(&recv_ty)
            .is_some_and(|t| self.types.is_placeholder(t));
        let node_key = if is_open {
            crate::keyed::TypeKey::Member {
                receiver: Box::new(recv_ty.clone()),
                name: name.clone(),
                access: crate::keyed::MemberAccess::Method {
                    type_args: method_type_args,
                },
            }
        } else {
            self.types.key_of(ty)
        };
        let kind = crate::typed::Kind::Method { call, name };
        self.recorder.node(kind, node_key, m, sp);
        Ok(ty)
    }

    #[allow(clippy::too_many_arguments)] // call site + source spelling — plumbing
    fn compile_method_inner(
        &mut self,
        recv: ExprRef,
        name: IdentId,
        name_sp: rut_ast::Name,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let name_text = self.spelling(name_sp).to_string();
        // `Method` is VALUE access now: `::` builds name-resolution paths
        // (`bytes::from(..)`, `Color::to_int(c)`, `Circle::new(..)`, namespace
        // heads), and those arrive as `Call { callee: Path[..] }` — the
        // callee-path lane routes them (compile_path_call). A postfix `.`'
        // receiver here is always a value expression: a local (`p.m(..)`),
        // a field chain, a `::`-path VALUE (`Dial::Low.flipped()` — the
        // enum-member value dispatches its own method). The old
        // static-receiver spellings (`Box.from(..)`) stop resolving: the
        // bare type name is not a value, and the miss diagnoses below.
        let (rt, rreg) = self.method_receiver(recv, sp)?;
        // capability resolution through a union bound (native-fastpath
        // phase 1): a method call on a value whose
        // declared type is a union-bounded `K` requires EVERY member of
        // the bound to provide the method — the union admits all of its
        // members at once, so each instantiation must typecheck. Dispatch
        // below stays per-instantiation (the concrete member's impl).
        self.check_union_capability(recv, name_sp, sp);
        // the generic-args gate for the CLOSED contracts: the builtin
        // intrinsics and the str/bytes/trace/weak members declare no
        // binders — a spelled list is surplus (the arity gate) and
        // still resolves as types (the unknown-name family at each
        // arg's span). The user-type lanes validate below against
        // their own decl.
        if !generics.is_empty()
            && matches!(
                self.types.table().kind(rt),
                TyKind::Prim(_) | TyKind::Str | TyKind::Bytes
            )
        {
            self.check_method_generics(&name_text, 0, &generics)?;
        }
        // core's builtin-impl numeric methods:
        // `x.wrapping_add(y)` on an integer receiver — ambient on the
        // primitive (no `import`), lowered inline off the receiver's width.
        // The receiver compiled once above; its register is reused, so a
        // side-effecting receiver still evaluates exactly once.
        if let Some(i) = self.pkg_scope.builtin_impl(name, rt) {
            let [rhs, ..] = &args[..] else {
                self.build.err(
                    sp,
                    format!(
                        "`{}.{}` takes one argument — `x.{}(y)`",
                        self.ty_name(rt),
                        name_text,
                        name_text
                    ),
                );
                return Err(());
            };
            return self.compile_intrinsic_method(i, rt, *rhs, name, sp);
        }
        // primitives have no method syntax beyond their declared
        // member contracts: the `str`/`bytes` conversions are the
        // GATED free functions (`encode_utf8`/`decode_utf8`/
        // `decode_utf8_lossy` — the ambient-vocabulary law), the
        // numeric widths' methods ride the primitive-impl table above.
        if let Some(ty) =
            self.compile_builtin_member(recv, rt, rreg, name, &name_text, &args, sp)?
        {
            return Ok(ty);
        }
        // a generic METHOD call (`store.get<T>(a)`) resolves on a user
        // struct below (the inherent-method path takes the site's type
        // arguments); every other receiver shape has no generic member
        // surface in this build. A `#<param>` placeholder receiver defers
        // to the instantiating compile (its concrete struct-ness is known
        // there).
        if !generics.is_empty()
            && !matches!(self.types.table().kind(rt), TyKind::Struct { .. })
            && !self.placeholder_head(rt)
        {
            self.build.err(sp, "generic method calls are not supported on this receiver — only struct methods take type arguments (the `store.get<T>` family)");
            return Err(());
        }
        if let Some(ty) =
            self.compile_sequence_member(rt, rreg, name, &name_text, &args, &generics, sp)?
        {
            return Ok(ty);
        }
        // builtin members: `opaque` rejects methods — its one member is
        // the engine's downcast static
        if self.types.table().kind(rt).clone() == TyKind::Opaque {
            self.build.err(
                sp,
                "`opaque` has no methods in this build — recover with `opaque::downcast<T>(o)`",
            );
            return Err(());
        }
        if let Some(ty) = self.compile_struct_member(
            rt,
            name,
            name_sp,
            &name_text,
            rreg,
            generics.clone(),
            args.clone(),
            expected,
            sp,
        )? {
            return Ok(ty);
        }
        // the generic-body check (Law 4): the receiver is the body's
        // own `#<param>` placeholder row — the resolution checks
        // against the bound's descriptor (typecheck-only mode mints no
        // call target). A hint window's placeholder row is in no
        // body's substitution, so it never passes the gate.
        if self.types.is_own_placeholder(rt) && self.env.binds(rt) {
            return self.compile_placeholder_member_call(
                rt, name, name_sp, &name_text, rreg, generics, args, expected, sp,
            );
        }
        // primitives take no member surface beyond core's `builtin
        // impl` (checked above): capability on a primitive is
        // manufactured by spelling a wrapper struct
        if matches!(self.types.table().kind(rt), TyKind::Prim(_)) {
            self.no_method_error(rt, &name_text, sp);
            return Err(());
        }
        if let Some(ty) = self.compile_iface_member(
            recv, rt, name, &name_text, rreg, generics, args, expected, sp,
        )? {
            return Ok(ty);
        }
        self.build.err(
            sp,
            format!(
                "`{}` has no method `{}` in this build",
                self.ty_name(rt),
                name_text
            ),
        );
        Err(())
    }

    /// The receiver's type after the bypass, the demand-assert and the
    /// poison silence (the IR records the bypass as a LocalRef).
    fn method_receiver(&mut self, recv: ExprRef, sp: ModuleFileSpan) -> TcResult<(TypeId, u16)> {
        let recv_ty = match recv {
            ExprRef::Path(ph)
                if ph.get(self.ast()).segs.len() == 1
                    && ph.get(self.ast()).segs[0].generics.is_empty() =>
            {
                self.fn_scope
                    .lookup(ph.get(self.ast()).segs[0].name.ident)
                    .map(|(_, l)| l.ty())
            }
            _ => None,
        };
        let rt = match recv_ty {
            Some(ty) => {
                self.demand_assert(ty, sp)?;
                ty
            }
            None => {
                let rt = self.compile_expr(recv, None)?;
                self.demand_assert(rt, sp)?;
                rt
            }
        };
        if self.types.is_err(rt) {
            return Err(());
        }
        Ok((rt, 0))
    }

    /// The struct receiver's members: the inherent method, then the registered trait impls.
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    fn compile_struct_member(
        &mut self,
        rt: TypeId,
        name: IdentId,
        name_sp: rut_ast::Name,
        name_text: &str,
        rreg: u16,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        // user types: inherent methods first (direct), then trait impls
        // — statically bound for this concrete receiver (nominal, RFC
        // 0012 §5: an impl is registered for exactly this (trait, type))
        if let TyKind::Struct { .. } = self.types.table().kind(rt).clone() {
            // the receiver is either an instantiated generic (decl + args in
            // `inst_data`) or a local non-generic record. An
            // owner-anchored body's first touch may race the carried-row
            // dedup (the instantiation arrived as a carried row) — force
            // the inst row so the unit's own struct answers.
            let target = match self.types.inst_data().get(&rt).cloned() {
                Some((dname, cargs)) => Some((dname, cargs)),
                None => self
                    .build
                    .decls()
                    .iter()
                    .find(|d| {
                        matches!(&d.kind, crate::keyed::DeclSpec::Struct { .. })
                            && self.types.decl_ty(d) == rt
                    })
                    .map(|d| (d.name.id, vec![])),
            };
            let found = target.and_then(|(dname, cargs)| {
                let entry = self.build.find_data(self.pkg_scope, dname)?.clone();
                let methods = self.local_struct_methods(&entry);
                methods
                    .iter()
                    .find(|(mn, _)| *mn == name)
                    .map(|(_, mnode)| (dname, cargs.clone(), *mnode))
            });
            if let Some((dname, struct_args, mnode)) = found {
                // the member-visibility law: a plain method is
                // module-private — the call site's module must see the
                // declaring module through the dial
                let mvis = mnode.get(self.pkg_scope.files()).vis();
                if let Some(msg) = self.pkg_scope.member_vis_err(
                    self.module(),
                    &self.type_label_text(dname),
                    mnode.span(self.pkg_scope.files()),
                    name_text,
                    mvis,
                ) {
                    self.build.err(sp, msg);
                    return Err(());
                }
                return self
                    .compile_inherent_call(
                        dname,
                        struct_args,
                        rt,
                        mnode,
                        rreg,
                        generics,
                        args,
                        expected,
                        sp,
                    )
                    .map(Some);
            }
            // an imported struct: the exports'
            // inherent rows answer — a plain struct binds the exporter's
            // fn, a generic struct mints the mirror instantiation the
            // owner's unit compiles
            if let Some((ih, midx, subst, dname)) = self.find_foreign_inherent(rt, name) {
                return self
                    .compile_foreign_method_call(
                        ih, midx, &subst, dname, rt, rreg, generics, args, expected, sp,
                    )
                    .map(Some);
            }
            // the carried-member law: a carried instantiation
            // (an owner-anchored mirror body over a consumer's type)
            // binds through the bound's descriptor — the mirror's
            // ledger row names the type's HOME unit, link unifies it
            // with the real body
            if self.types.type_is_carried(self.pkg_scope, self.build, rt)
                && !self.types.is_placeholder(rt)
            {
                if let Some(ifaces) = self.env.subst().iter().find_map(|(n, t)| {
                    if *t == rt {
                        self.env.ifaces_of(n.id).map(<[u32]>::to_vec)
                    } else {
                        None
                    }
                }) {
                    let (ptys, ret_ty, decl_iface) =
                        self.iface_member_shape(rt, &ifaces, name, name_sp, sp)?;
                    // the bound's member declares no binders — the gate
                    self.check_method_generics(name_text, 0, &generics)?;
                    // the receiver IS params[0] (the one-signature law):
                    // the site's args exclude it, the pool span does not
                    if args.len() + 1 != ptys.len() {
                        self.build.err(
                            sp,
                            format!(
                                "call arity: {} args for {} params",
                                args.len(),
                                ptys.len() - 1
                            ),
                        );
                        return Err(());
                    }
                    for (i, a) in args.iter().enumerate() {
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
                    let _fid = self.mirror_carried(rt, decl_iface, name);
                    // the parked-stack law's call shape: an async member
                    // mints a cold future over its mirror body (the
                    // bound descriptor's member carries the flag)
                    let member_is_async = self
                        .types
                        .ifaces()
                        .get(decl_iface as usize)
                        .is_some_and(|d| d.methods.iter().any(|m| m.name.id == name && m.is_async));
                    if let Some((ih, midx, subst)) =
                        self.types.find_foreign_method(self.pkg_scope, rt, name)
                    {
                        let takes_self = self.types.exported_method_takes_self(
                            self.pkg_scope.foreign_inherents()[ih].target,
                            &self.pkg_scope.foreign_inherents()[ih].methods[midx],
                        );
                        self.record_foreign_method_target(
                            ih,
                            midx,
                            rt,
                            &subst,
                            &ptys,
                            ret_ty,
                            takes_self,
                            member_is_async,
                            None,
                        );
                    } else {
                        self.recorder.note_async(member_is_async);
                    }
                    if member_is_async {
                        return Ok(Some(crate::pkg::body::asyncfn::call::make_future(
                            self, ret_ty,
                        )));
                    }
                    let _ = expected;
                    return Ok(Some(ret_ty));
                }
            }
            self.no_method_error(rt, name_text, sp);
            return Err(());
        }
        Ok(None)
    }

    /// The method-call generic-args gate: the site's explicit list
    /// validates against the RESOLVED method's declared binders — more
    /// args than binders errs with the house text at the list's own
    /// span (first spelled arg through last), and every spelled arg
    /// resolves as a TYPE through the same lanes an `x: T` slot rides
    /// (the unknown-name family reports at the arg's own span). Fewer
    /// args than binders rides inference — the unification lanes bind
    /// the rest, and their `cannot infer` diagnostics stay the honesty
    /// gate. The resolved types come back positionally for the
    /// caller's binder zip (one resolution per site: no double
    /// diagnosis).
    pub(crate) fn check_method_generics(
        &mut self,
        name: &str,
        declared: usize,
        generics: &[TyRef],
    ) -> TcResult<Vec<TypeId>> {
        if generics.len() > declared {
            let last_sp = self.at_any(generics[generics.len() - 1].any());
            let lo = self.at_any(generics[0].any()).span().lo;
            let hi = last_sp.span().hi;
            self.build.err(
                last_sp.range(lo, hi),
                format!(
                    "`{name}` takes {} type argument(s), {} given",
                    declared,
                    generics.len()
                ),
            );
            return Err(());
        }
        Ok(generics.iter().map(|g| self.resolve_type_now(*g)).collect())
    }

    /// The diagnostic for a missing method on a user type. With
    /// conformance declared (the head's implement list), satisfaction
    /// failures speak at their boundary (the instantiation's
    /// `admit_bounds`, the widening site's check) — this is the residue.
    pub(crate) fn no_method_error(&mut self, rt: TypeId, name: &str, sp: ModuleFileSpan) {
        // the quiet-audit law (receiver silence): the poison row never
        // reaches the residue — every caller lane is guarded upstream;
        // this is the belt to the suspenders
        if self.types.is_err(rt) {
            return;
        }
        self.build
            .err(sp, format!("`{}` has no method `{name}`", self.ty_name(rt)));
    }

    /// The imported struct whose inherent surface answers `name` on `rt`:
    /// `(row, method index, struct substitution, decl name when
    /// generic)`. The mirror machinery needs the decl name + argument
    /// types for the owner ask; a plain struct returns `None` for
    /// both (its fn id rides the export row).
    pub(crate) fn find_foreign_inherent(
        &self,
        rt: TypeId,
        name: IdentId,
    ) -> Option<ForeignInherentHit> {
        let (dname, cargs) = match self.types.inst_data().get(&rt) {
            Some((d, args)) => (Some(*d), args.clone()),
            None => (None, vec![]),
        };
        for (i, ih) in self.pkg_scope.foreign_inherents().iter().enumerate() {
            let generic = dname.and_then(|d| self.pkg_scope.foreign_generics_of().get(&d));
            let hit = ih.target == rt || generic.is_some_and(|g| g.template == ih.target);
            if !hit {
                continue;
            }
            let Some(midx) = ih.methods.iter().position(|m| m.name.id == name) else {
                continue;
            };
            let subst = generic
                .map(|g| {
                    g.params
                        .iter()
                        .cloned()
                        .zip(cargs.iter().cloned())
                        .collect()
                })
                .unwrap_or_default();
            return Some((
                i,
                midx,
                subst,
                generic.map(|_g| dname.expect("generic implies decl name")),
            ));
        }
        None
    }
    /// The itable-slot call: the vtable form is final — origins
    /// multiple (or unknown), the call consults the value's concrete
    /// type through the itable (the fill was proved at the boxing
    /// site). The receiver register holds the cell handle (only
    /// ref-repr values satisfy interfaces); the args widen to the
    /// interface's declared signature. The receiver IS the signature's
    /// `params[0]` — the interface's own object type — so the site's
    /// args exclude it and the pool span supplies it.
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    /// The itable-slot call's emit — the receiver law's door. An async
    /// member's dispatch is ONE `MakeFutureI` (the VM reads the
    /// member's body from `vtables[recv_ty][slot]` — the row's
    /// `is_async` rides the descriptor, `IfaceMethod::is_async`).
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn finish_iface_call(
        &mut self,
        iface: crate::keyed::IfaceKey,
        method: u16,
        method_name: rut_ir::Name,
        _slot: u32,
        param_tys: Vec<TypeId>,
        ret_ty: TypeId,
        _rreg: u16,
        args: Vec<ExprRef>,
        _expected: Option<TypeId>,
        sp: ModuleFileSpan,
        is_async: bool,
    ) -> TcResult<TypeId> {
        // the receiver IS params[0] (the one-signature law): an
        // interface member's receiver is its own object type; a static
        // contract member spells a plain parameter there
        let takes_recv = param_tys
            .first()
            .is_some_and(|&t| matches!(self.types.table().kind(t), TyKind::IfaceObj { .. }));
        if args.len() + usize::from(takes_recv) != param_tys.len() {
            self.build.err(
                sp,
                format!(
                    "call arity: {} args for {} params",
                    args.len(),
                    param_tys.len() - usize::from(takes_recv)
                ),
            );
            return Err(());
        }
        let skip = usize::from(takes_recv);
        for (i, a) in args.iter().enumerate() {
            let want = param_tys[i + skip];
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
        self.recorder
            .note_target(crate::keyed::CallTarget::Interface {
                iface,
                method,
                method_name,
            });
        self.recorder.note_async(is_async);
        {
            if is_async {
                // the parked-stack law's call shape: the future's body
                // is the vtable row's, read by the VM's receiver law
                return Ok(crate::pkg::body::asyncfn::call::make_future_i(self, ret_ty));
            }
        }
        Ok(ret_ty)
    }
}

/// The receiver's source name for a diagnostic (`x` for `x.f()`, else
/// `expr`) — used when a primitive method call is rejected.
pub(super) fn recv_name(scope: &PkgScope, m: ModuleId, recv: ExprRef) -> String {
    match recv {
        ExprRef::Path(ph) => ph
            .get(scope.ast(m))
            .segs
            .iter()
            .map(|s| scope.spelling(m, s.name).to_string())
            .collect::<Vec<_>>()
            .join("::"),
        _ => "expr".to_string(),
    }
}

/// The call shape a float-member diagnostic spells — `x.sqrt()`,
/// `x.pow(y)`, `x.fma(y, z)` — the arity carried by the shape (the
/// receiver is always spelled `x`; `recv_name` names the real one).
pub(super) fn member_call_shape(name: &str, want: usize) -> String {
    let n = name;
    match want {
        0 => format!("x.{n}()"),
        1 => format!("x.{n}(y)"),
        _ => format!("x.{n}(y, z)"),
    }
}
