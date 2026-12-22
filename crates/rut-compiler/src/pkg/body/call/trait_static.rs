//! Interface statics: the bound-parameter static (a monomorphized
//! body's `T.decode(r)` — the member lives on the concrete type's own
//! inherent surface) and the itable-slot call finisher.

use crate::pkg::body::*;
use crate::pkg::resolve::MemberSrc;
use crate::pkg::state::TcResult;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// A STATIC member call on a bound type parameter's concrete type —
    /// `T.decode(r)` inside a monomorphized body (`decode_json<T>`'s
    /// wrapper story): the body compiles per instantiation, so the
    /// parameter names its substituted concrete type here, and the
    /// member is the type's OWN inherent surface (no-self only — a
    /// receiver member is spelled through a value, `t.encode(w)`).
    /// Satisfaction was proved at the instantiation's bound admission;
    /// a miss here is a diagnosed residue.
    #[allow(clippy::too_many_arguments)] // concrete head + source spelling — plumbing, not an API to nest
    pub(crate) fn compile_bound_param_static_call(
        &mut self,
        concrete: TypeId,
        iface_id: Option<Vec<u32>>,
        name: IdentId,
        name_sp: rut_ast::Name,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // the carried-member law first: a REQUESTER-CARRIED concrete
        // type (an owner-anchored mirror body over a consumer's type)
        // binds through the bound's descriptor — the mirror's ledger
        // row names the type's HOME unit, link unifies it with the
        // real body. The TEMPLATE window (v22) rides the same shape:
        // the concrete is a `#<param>` placeholder row, whose member
        // the descriptor names and the resolution MINTS A STUB for —
        // the wire's TemplateRow records it, the link-side
        // materialization resolves it against the concrete argument's
        // own surface.
        // the owner's OWN instantiation may dedup onto a seed-carried
        // row (the attach's structural dedup) before any value use
        // registered it — force the inst row first, so the carried test
        // never misfires on the unit's own struct
        self.ctx.ensure_local_inst_row(concrete);
        let is_template_row = self.ctx.is_template_param(concrete);
        if is_template_row || self.ctx.type_is_carried(concrete) {
            let Some(ifaces) = iface_id else {
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` is carried from another unit and names no interface bound here",
                        self.ctx.type_name(concrete)
                    ),
                );
                return Err(());
            };
            let (ptys, ret_ty, iface_id) =
                self.iface_member_shape(concrete, &ifaces, name, name_sp, sp)?;
            // the receiver IS params[0] (the one-signature law) — and
            // the static spelling passes it as the FIRST argument
            if args.len() != ptys.len() {
                self.ctx.err(
                    sp,
                    format!("call arity: {} args for {} params", args.len(), ptys.len()),
                );
                return Err(());
            }
            let mut aregs = Vec::new();
            for (i, a) in args.iter().enumerate() {
                let t = self.compile_expr(*a, Some(ptys[i]))?;
                if !self.widens_val(*a, t, ptys[i]) {
                    self.ctx.err(
                        self.ctx.at_any(a.any()),
                        format!(
                            "argument {} is `{}`, `{}` expected",
                            i + 1,
                            self.ctx.type_name(t),
                            self.ctx.type_name(ptys[i])
                        ),
                    );
                }
                aregs.push(self.code.last_reg());
            }
            let fid = if is_template_row {
                self.ctx.mint_member_stub(
                    concrete,
                    rut_ir::Name::new(name, self.ctx.spelling(name_sp)),
                    ptys,
                    ret_ty,
                )
            } else {
                self.mirror_carried(concrete, iface_id, name)
            };
            let dst = if ret_ty == TY_NIL {
                None
            } else {
                Some(self.new_reg(ret_ty))
            };
            let _ = expected;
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
            return Ok(ret_ty);
        }
        let Some(member) = self.ctx.find_inherent_member(concrete, name) else {
            self.ctx.err(
                sp,
                format!(
                    "`{}` has no static member `{}`",
                    self.ctx.type_name(concrete),
                    self.ctx.spelling(name_sp)
                ),
            );
            return Err(());
        };
        match member {
            crate::pkg::resolve::MemberSrc::Local { node, env, data } => {
                let md = node.get(self.ctx.files).clone();
                // the method's signature resolves in ITS own file (the
                // impl's decl scope — this lane may reach a member of
                // another module). The env is handed to the `Ctx` door
                // explicitly; nothing swaps (BC5)
                let saved_mod = self.ctx.cur_mod;
                self.ctx.enter(node.file);
                let mut ptys = Vec::new();
                for p in md.params.iter() {
                    match self.ctx.param_ty(*p) {
                        Some(t) => ptys.push(self.ctx.resolve_sig_ty(t, &env, Some(concrete))),
                        _ => ptys.push(TY_I32),
                    }
                }
                let ret_ty = md
                    .ret
                    .map(|r| self.ctx.resolve_sig_ty(r, &env, Some(concrete)))
                    .unwrap_or(TY_NIL);
                self.ctx.cur_mod = saved_mod;
                if args.len() != ptys.len() {
                    self.ctx.err(
                        sp,
                        format!("call arity: {} args for {} params", args.len(), ptys.len()),
                    );
                    return Err(());
                }
                let mut aregs = Vec::new();
                for (i, a) in args.iter().enumerate() {
                    let t = self.compile_expr(*a, Some(ptys[i]))?;
                    if !self.widens_val(*a, t, ptys[i]) {
                        self.ctx.err(
                            self.ctx.at_any(a.any()),
                            format!(
                                "argument {} is `{}`, `{}` expected",
                                i + 1,
                                self.ctx.type_name(t),
                                self.ctx.type_name(ptys[i])
                            ),
                        );
                    }
                    aregs.push(self.code.last_reg());
                }
                let inst = crate::pkg::state::Inst {
                    key: crate::pkg::state::FnKey::Method {
                        data: data.clone(),
                        name: self.ctx.any_label(name),
                    },
                    subst: env,
                    iface_origins: vec![],
                };
                let fid = self.ctx.ensure_inst(inst);
                let dst = if ret_ty == TY_NIL {
                    None
                } else {
                    Some(self.new_reg(ret_ty))
                };
                let _ = expected;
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
            crate::pkg::resolve::MemberSrc::Foreign { subst, data, .. } => {
                // the exporter's compiled fn, mirrored: the stub's ledger
                // row names the declaring package, link redirects it
                let inst = crate::pkg::state::Inst {
                    key: crate::pkg::state::FnKey::Method {
                        data: data.clone(),
                        name: self.ctx.any_label(name),
                    },
                    subst,
                    iface_origins: vec![],
                };
                let fid = self.ctx.mirror_inst(inst);
                let md_sig = self
                    .ctx
                    .foreign_inherents
                    .iter()
                    .find_map(|ih| ih.methods.iter().find(|m| m.name.id == name))
                    .cloned();
                let (ptys, ret_ty) = match md_sig {
                    Some(m) => (m.params, m.ret),
                    None => (vec![], TY_NIL),
                };
                if args.len() != ptys.len() {
                    self.ctx.err(
                        sp,
                        format!("call arity: {} args for {} params", args.len(), ptys.len()),
                    );
                    return Err(());
                }
                let mut aregs = Vec::new();
                for (i, a) in args.iter().enumerate() {
                    let t = self.compile_expr(*a, Some(ptys[i]))?;
                    if !self.widens_val(*a, t, ptys[i]) {
                        self.ctx.err(
                            self.ctx.at_any(a.any()),
                            format!(
                                "argument {} is `{}`, `{}` expected",
                                i + 1,
                                self.ctx.type_name(t),
                                self.ctx.type_name(ptys[i])
                            ),
                        );
                    }
                    aregs.push(self.code.last_reg());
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
        }
    }

    /// The descriptor-typed shape of one interface member, respelled
    /// for the carried concrete (`Self` leaves become the concrete).
    pub(crate) fn iface_member_shape(
        &mut self,
        concrete: TypeId,
        ifaces: &[u32],
        name: IdentId,
        name_sp: rut_ast::Name,
        sp: ModuleFileSpan,
    ) -> TcResult<(Vec<TypeId>, TypeId, u32)> {
        // the bound spells the capabilities; the member picks its own
        // descriptor (spelled, finite — never a search)
        let mut found: Option<(rut_ir::program::IfaceMethod, u32)> = None;
        for tid in ifaces {
            let desc = self.ctx.iface_by_id(*tid).clone();
            if let Some(tm) = desc.methods.iter().find(|m| m.name.id == name).cloned() {
                found = Some((tm, *tid));
                break;
            }
        }
        let Some((tm, iface_id)) = found else {
            let names: Vec<String> = ifaces.iter().map(|t| self.ctx.iface_display(*t)).collect();
            self.ctx.err(
                sp,
                format!(
                    "`{}` is not a member of the bound's interfaces ({})",
                    self.ctx.spelling(name_sp),
                    names.join(", ")
                ),
            );
            return Err(());
        };
        let ptys = tm
            .params
            .iter()
            .map(|&t| self.respell_self(t, iface_id, concrete))
            .collect();
        let ret = self.respell_self(tm.ret, iface_id, concrete);
        Ok((ptys, ret, iface_id))
    }

    /// `Self` leaves (this interface's object type) become the carried
    /// concrete; everything else passes through. The leaf may spell a
    /// FOREIGN table's row (a used interface's descriptor rides its
    /// exporter's ids), so the match bridges by the row's base name —
    /// the same bridge the dispatch law uses for carried descriptors.
    fn respell_self(&mut self, t: TypeId, iface_id: u32, concrete: TypeId) -> TypeId {
        match self.ctx.types.kind(t).clone() {
            TyKind::IfaceObj { iface_id: tid, .. } => {
                if tid == iface_id || self.ctx.iface_base(tid) == self.ctx.iface_base(iface_id) {
                    return concrete;
                }
                t
            }
            // `Self` at any structural depth — `(?Self, ?E)` respells
            // the leaf under the shape
            TyKind::Opt { elem } => {
                let e = self.respell_self(elem, iface_id, concrete);
                if e == elem {
                    t
                } else {
                    self.ctx.mk_opt(e)
                }
            }
            TyKind::Array { elem } => {
                let e = self.respell_self(elem, iface_id, concrete);
                if e == elem {
                    t
                } else {
                    self.ctx.mk_array(e)
                }
            }
            TyKind::Map { key, val } => {
                let k = self.respell_self(key, iface_id, concrete);
                let v = self.respell_self(val, iface_id, concrete);
                if k == key && v == val {
                    t
                } else {
                    self.ctx.mk_map(k, v)
                }
            }
            TyKind::Struct { fields } => {
                let out: Vec<Option<TypeId>> = fields
                    .iter()
                    .map(|f| {
                        let r = self.respell_self(f.ty, iface_id, concrete);
                        if r == f.ty {
                            None
                        } else {
                            Some(r)
                        }
                    })
                    .collect();
                if out.iter().all(|o| o.is_none()) {
                    return t;
                }
                let fields = fields
                    .iter()
                    .zip(out.iter())
                    .map(|(f, o)| rut_ir::types::FieldInfo {
                        name: f.name.clone(),
                        ty: o.unwrap_or(f.ty),
                        vis: f.vis,
                        is_const: f.is_const,
                    })
                    .collect();
                let (row_name, inst) = {
                    let row = self.ctx.types.type_at(t);
                    (row.name.clone(), row.inst.clone())
                };
                self.ctx.types.intern(rut_ir::types::RutType {
                    name: row_name,
                    inst,
                    kind: TyKind::Struct { fields },
                })
            }
            _ => t,
        }
    }

    /// The mirror fn for a carried type's member: the ledger row names
    /// the type's HOME unit (the requester), so link unifies the stub
    /// with the real body.
    pub(crate) fn mirror_carried(&mut self, concrete: TypeId, iface_id: u32, name: IdentId) -> u32 {
        if let Some((d, args)) = self.ctx.inst_data.get(&concrete).cloned() {
            // a carried instantiation mirrors at its substitution
            let inst = crate::pkg::state::Inst {
                key: crate::pkg::state::FnKey::Method {
                    data: self.ctx.any_label(d),
                    name: self.ctx.any_label(name),
                },
                // the mirror never compiles a body — the substitution's
                // ident half is filler; the ledger key spells the TYPES
                subst: args
                    .iter()
                    .map(|&a| {
                        (
                            self.ctx
                                .type_label(d)
                                .unwrap_or_else(|| rut_ir::Name::new(d, "")),
                            a,
                        )
                    })
                    .collect(),
                iface_origins: vec![],
            };
            return self.ctx.mirror_inst(inst);
        }
        let data = self.ctx.types.type_at(concrete).name.id;
        let inst = crate::pkg::state::Inst {
            key: crate::pkg::state::FnKey::Method {
                data: self.ctx.any_label(data),
                name: self.ctx.any_label(name),
            },
            subst: vec![],
            iface_origins: vec![],
        };
        let _ = iface_id;
        // the ledger row names the type's HOME unit — link unifies the
        // stub with the real body there (the claim law runs dep-first,
        // so a bodyless stub must spell the winner's key, never win)
        self.ctx.pending_mirror_owner = self.ctx.carried_home(concrete);
        let fid = self.ctx.mirror_inst(inst);
        self.ctx.pending_mirror_owner = None;
        fid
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
    pub(crate) fn finish_iface_call(
        &mut self,
        slot: u32,
        param_tys: Vec<TypeId>,
        ret_ty: TypeId,
        rreg: u16,
        args: Vec<ExprRef>,
        _expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // the receiver IS params[0] (the one-signature law): an
        // interface member's receiver is its own object type; a static
        // contract member spells a plain parameter there
        let takes_recv = param_tys
            .first()
            .is_some_and(|&t| matches!(self.ctx.types.kind(t), TyKind::IfaceObj { .. }));
        if args.len() + usize::from(takes_recv) != param_tys.len() {
            self.ctx.err(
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
        let mut aregs = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let want = param_tys[i + skip];
            let t = self.compile_expr(*a, Some(want))?;
            if !self.widens_val(*a, t, want) {
                self.ctx.err(
                    self.ctx.at_any(a.any()),
                    format!(
                        "argument {} is `{}`, `{}` expected",
                        i + 1,
                        self.ctx.type_name(t),
                        self.ctx.type_name(want)
                    ),
                );
            }
            aregs.push(self.code.last_reg());
        }
        let dst = if ret_ty == TY_NIL {
            None
        } else {
            Some(self.new_reg(ret_ty))
        };
        {
            let (argv_off, argc) = self.pool_recv_args(rreg, &(aregs));
            self.emit(
                Op::CallI {
                    slot,
                    argv_off,
                    argc,
                    dst: opt_reg(dst),
                },
                sp,
            );
        }
        Ok(ret_ty)
    }

    /// The interface receiver's member: the single-origin static bind or the itable slot.
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    pub(crate) fn compile_iface_member(
        &mut self,
        recv: ExprRef,
        rt: TypeId,
        name: IdentId,
        name_text: &str,
        rreg: u16,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if let TyKind::IfaceObj { iface_id, .. } = self.ctx.types.kind(rt).clone() {
            // interface-typed receiver: ONLY that interface's methods.
            // Single concrete origin ⇒ static bind to the origin's OWN
            // inherent member (the slot holds that origin's cell, the
            // register crosses raw); a merged/loaded/unknown origin
            // consults the itable — the vtable row keyed by the value's
            // concrete type (the fill was proved at the boxing site)
            let tdesc = self.ctx.iface_by_id(iface_id).clone();
            if let Some(midx) = tdesc.methods.iter().position(|m| m.name.id == name) {
                if let ExprRef::Path(ph) = recv {
                    let segs = &ph.get(self.ctx.ast()).segs;
                    if segs.len() == 1 {
                        let origins = self.scope.origins_of(segs[0].name.ident);
                        if origins.len() == 1 {
                            let origin = origins[0];
                            // a `Self`-spelled (or same-interface) PARAMETER
                            // belongs to the INTERFACE signature: the call
                            // site passes the interface object, so the itable
                            // is the safe bind. A static bind would type the
                            // argument against the concrete member's applied
                            // `Self` and reject the boxed value. (The
                            // receiver IS params[0] — the interface's own
                            // object type, bridged by base name like every
                            // carried descriptor leaf — so the scan starts
                            // past it.)
                            let recv = tdesc.methods[midx]
                                .params
                                .first()
                                .is_some_and(|&p| {
                                    matches!(self.ctx.types.kind(p), TyKind::IfaceObj { iface_id: t, .. }
                                        if self.ctx.iface_base(*t) == self.ctx.iface_base(iface_id))
                                });
                            let self_param = tdesc.methods[midx]
                                .params
                                .iter()
                                .skip(if recv { 1 } else { 0 })
                                .any(|&p| {
                                    matches!(
                                        self.ctx.types.kind(p),
                                        TyKind::IfaceObj { iface_id: t, .. } if *t == iface_id
                                    )
                                });
                            if !self_param {
                                if let Some(member) = self.ctx.find_inherent_member(origin, name) {
                                    match member {
                                        MemberSrc::Local { node, data, .. } => {
                                            // the single-origin static bind IS
                                            // a member call — the visibility
                                            // law rides it
                                            let mvis = node.get(self.ctx.files).vis();
                                            if let Some(msg) = self.ctx.member_vis_err(
                                                &self.ctx.type_text(data.id),
                                                node.span(self.ctx.files),
                                                name_text,
                                                mvis,
                                            ) {
                                                self.ctx.err(sp, msg);
                                                return Err(());
                                            }
                                            let cargs = self
                                                .ctx
                                                .inst_data
                                                .get(&origin)
                                                .cloned()
                                                .map(|(_, a)| a)
                                                .unwrap_or_default();
                                            return self
                                                .compile_inherent_call(
                                                    data.id, cargs, origin, node, rreg, generics,
                                                    args, expected, sp,
                                                )
                                                .map(Some);
                                        }
                                        MemberSrc::Foreign { .. } => {
                                            if let Some((ih, emidx, subst, dname)) =
                                                self.find_foreign_inherent(origin, name)
                                            {
                                                return self
                                                    .compile_foreign_method_call(
                                                        ih, emidx, &subst, dname, origin, rreg,
                                                        generics, args, expected, sp,
                                                    )
                                                    .map(Some);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                let slot = self.ctx.iface_slot(iface_id, midx as u32).unwrap();
                return self
                    .finish_iface_call(
                        slot,
                        tdesc.methods[midx].params.clone(),
                        tdesc.methods[midx].ret,
                        rreg,
                        args,
                        expected,
                        sp,
                    )
                    .map(Some);
            }
            self.ctx.err(
                sp,
                format!(
                    "`{}` values reach only `{}`'s methods — `{}` is not one of them",
                    tdesc.name.text, tdesc.name.text, name_text
                ),
            );
            return Err(());
        }
        Ok(None)
    }
}
