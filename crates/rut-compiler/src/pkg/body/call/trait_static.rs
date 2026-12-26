//! Interface statics: the bound-parameter static (a monomorphized
//! body's `T.decode(r)` — the member lives on the concrete type's own
//! inherent surface) and the itable-slot call finisher.

use crate::pkg::body::*;
use crate::pkg::resolve::MemberSrc;
use crate::pkg::state::TcResult;
use crate::pkg::state::TypeComposing;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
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
        // the carried-member law first: a carried concrete
        // type binds through the bound's descriptor — the body ask
        // goes to the graph, the owner's (or its unit's) compiled body
        // answers, and the answered fid maps into this build's
        // numbering. The generic-body check (Law 4) rides the same
        // shape: the concrete is the body's own `#<param>` placeholder
        // row, whose member the descriptor names and the resolution
        // MINTS A STUB for — into the check's scratch sink, for its
        // own type-checking; it dies with the scratch.
        // an owner's OWN instantiation may dedup onto a carried
        // row (the attach's structural dedup) before any value use
        // registered it — force the inst row first, so the carried test
        // never misfires on the unit's own struct
        let is_template_row = self.types.is_own_placeholder(concrete) && self.env.binds(concrete);
        if is_template_row || self.types.type_is_carried(self.pkg_scope, concrete) {
            let Some(ifaces) = iface_id else {
                self.build.err(
                    sp,
                    format!(
                        "`{}` is carried from another unit and names no interface bound here",
                        self.types.name(concrete)
                    ),
                );
                return Err(());
            };
            let (ptys, ret_ty, iface_id) =
                self.iface_member_shape(concrete, &ifaces, name, name_sp, sp)?;
            // the receiver IS params[0] (the one-signature law) — and
            // the static spelling passes it as the FIRST argument
            if args.len() != ptys.len() {
                self.build.err(
                    sp,
                    format!("call arity: {} args for {} params", args.len(), ptys.len()),
                );
                return Err(());
            }
            let mut aregs = Vec::new();
            for (i, a) in args.iter().enumerate() {
                let t = self.compile_expr(*a, Some(ptys[i]))?;
                if !self.widens_val(*a, t, ptys[i]) {
                    self.build.err(
                        self.at_any(a.any()),
                        format!(
                            "argument {} is `{}`, `{}` expected",
                            i + 1,
                            self.types.name(t),
                            self.types.name(ptys[i])
                        ),
                    );
                }
                aregs.push(self.code.last_reg());
            }
            let fid = if is_template_row {
                self.build.mint_member_stub(
                    self.types,
                    concrete,
                    rut_ir::Name::new(name, self.spelling(name_sp)),
                    ptys,
                    ret_ty,
                )
            } else {
                self.mirror_carried(concrete, iface_id, name)
            };
            // the parked-stack law's call shape: an async member mints
            // a cold future over its body (the pooled span IS the
            // member's parameter list — the descriptor's argv is
            // receiver-free here, matching the mirror's params)
            let member_is_async = self
                .types
                .ifaces()
                .get(iface_id as usize)
                .is_some_and(|d| d.methods.iter().any(|m| m.name.id == name && m.is_async));
            if member_is_async {
                return Ok(crate::pkg::body::asyncfn::call::make_future(
                    self, fid, &aregs, ret_ty, sp,
                ));
            }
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
        let Some(member) = self
            .types
            .find_inherent_member(self.pkg_scope, concrete, name)
        else {
            self.build.err(
                sp,
                format!(
                    "`{}` has no static member `{}`",
                    self.types.name(concrete),
                    self.spelling(name_sp)
                ),
            );
            return Err(());
        };
        match member {
            crate::pkg::resolve::MemberSrc::Local { node, env, .. } => {
                let md = node.get(self.pkg_scope.files()).clone();
                // the method's signature resolves in ITS own file (the
                // impl's decl scope — this lane may reach a member of
                // another module); the window names it
                let (ptys, ret_ty) = self.in_module(node.file, |this| {
                    let mut ptys = Vec::new();
                    for p in md.params.iter() {
                        match this.param_ty(*p) {
                            Some(t) => ptys.push(this.types.resolve(
                                this.build,
                                this.pkg_scope,
                                this.names,
                                this.emit,
                                node.file,
                                t,
                                &env,
                                Some(concrete),
                            )),
                            _ => ptys.push(TY_I32),
                        }
                    }
                    let ret_ty = md
                        .ret
                        .map(|r| {
                            this.types.resolve(
                                this.build,
                                this.pkg_scope,
                                this.names,
                                this.emit,
                                node.file,
                                r,
                                &env,
                                Some(concrete),
                            )
                        })
                        .unwrap_or(TY_NIL);
                    (ptys, ret_ty)
                });
                if args.len() != ptys.len() {
                    self.build.err(
                        sp,
                        format!("call arity: {} args for {} params", args.len(), ptys.len()),
                    );
                    return Err(());
                }
                let mut aregs = Vec::new();
                for (i, a) in args.iter().enumerate() {
                    let t = self.compile_expr(*a, Some(ptys[i]))?;
                    if !self.widens_val(*a, t, ptys[i]) {
                        self.build.err(
                            self.at_any(a.any()),
                            format!(
                                "argument {} is `{}`, `{}` expected",
                                i + 1,
                                self.types.name(t),
                                self.types.name(ptys[i])
                            ),
                        );
                    }
                    aregs.push(self.code.last_reg());
                }
                let inst = crate::pkg::state::Inst {
                    key: crate::pkg::state::FnKey::Method(self.pkg_scope.in_pkg(node)),
                    subst: env,
                    iface_origins: vec![],
                };
                let fid =
                    crate::pkg::mono::ensure_inst(self.pkg_scope, self.types, self.build, inst);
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
                let owner = self
                    .pkg_scope
                    .foreign_generics_of()
                    .get(&data.id)
                    .map(|g| g.owner.clone())
                    .unwrap_or_else(|| self.pkg_scope.owner_of_data(data.id));
                let fid = self.foreign_static_fid(data.clone(), name, subst, owner)?;
                let md_sig = self
                    .pkg_scope
                    .foreign_inherents()
                    .iter()
                    .find_map(|ih| ih.methods.iter().find(|m| m.name.id == name))
                    .cloned();
                let (ptys, ret_ty) = match md_sig {
                    Some(m) => (m.params, m.ret),
                    None => (vec![], TY_NIL),
                };
                if args.len() != ptys.len() {
                    self.build.err(
                        sp,
                        format!("call arity: {} args for {} params", args.len(), ptys.len()),
                    );
                    return Err(());
                }
                let mut aregs = Vec::new();
                for (i, a) in args.iter().enumerate() {
                    let t = self.compile_expr(*a, Some(ptys[i]))?;
                    if !self.widens_val(*a, t, ptys[i]) {
                        self.build.err(
                            self.at_any(a.any()),
                            format!(
                                "argument {} is `{}`, `{}` expected",
                                i + 1,
                                self.types.name(t),
                                self.types.name(ptys[i])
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
            let desc = self.types.iface(*tid).clone();
            if let Some(tm) = desc.methods.iter().find(|m| m.name.id == name).cloned() {
                found = Some((tm, *tid));
                break;
            }
        }
        let Some((tm, iface_id)) = found else {
            let names: Vec<String> = ifaces
                .iter()
                .map(|t| self.types.iface_display(self.pkg_scope, *t))
                .collect();
            self.build.err(
                sp,
                format!(
                    "`{}` is not a member of the bound's interfaces ({})",
                    self.spelling(name_sp),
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
    /// FOREIGN table's row (an imported interface's descriptor rides its
    /// exporter's ids), so the match bridges by the row's base name —
    /// the same bridge the dispatch law uses for carried descriptors.
    fn respell_self(&mut self, t: TypeId, iface_id: u32, concrete: TypeId) -> TypeId {
        match self.types.table().kind(t).clone() {
            TyKind::IfaceObj { iface_id: tid, .. } => {
                if tid == iface_id || self.types.iface_base(tid) == self.types.iface_base(iface_id)
                {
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
                    TypeComposing::opt(e).intern(self.types, self.names)
                }
            }
            TyKind::Array { elem } => {
                let e = self.respell_self(elem, iface_id, concrete);
                if e == elem {
                    t
                } else {
                    TypeComposing::array(e).intern(self.types, self.names)
                }
            }
            TyKind::Map { key, val } => {
                let k = self.respell_self(key, iface_id, concrete);
                let v = self.respell_self(val, iface_id, concrete);
                if k == key && v == val {
                    t
                } else {
                    TypeComposing::map(k, v).intern(self.types, self.names)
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
                    let row = self.types.table().type_at(t);
                    (row.name.clone(), row.inst.clone())
                };
                self.types.intern_row(rut_ir::types::RutType {
                    name: row_name,
                    inst,
                    kind: TyKind::Struct { fields },
                })
            }
            _ => t,
        }
    }

    /// The call target of a carried type's member. A plain used
    /// struct's member answers from the bound export row's own id (the
    /// exporter's eager body — the fid the link's claim would redirect
    /// any copy onto, mapped at bind). A generic instantiation's member
    /// asks the graph: the body emits beside its owner, that copy is
    /// the claim winner, and the answered fid maps into this build's
    /// numbering the way any unit's fn does. (The old lane reserved a
    /// bodyless mirror stub keyed by the carried type's HOME package
    /// and let link redirect it; both lanes land on the same fn.)
    pub(crate) fn mirror_carried(&mut self, concrete: TypeId, iface_id: u32, name: IdentId) -> u32 {
        let _ = iface_id;
        // the eager half first: a plain used struct's bound row carries
        // the exporter's fn id
        let eager = self
            .types
            .find_foreign_method(self.pkg_scope, concrete, name)
            .and_then(|(ih, midx, _)| {
                self.pkg_scope
                    .foreign_inherents()
                    .get(ih)
                    .and_then(|row| row.methods.get(midx))
            })
            .map(|m| m.fid)
            .filter(|&f| f != 0);
        if let Some(fid) = eager {
            return fid;
        }
        // the ask's shape: the declaring package owns the instantiation —
        // the decl and its arguments come off the carried row's own
        // routing record (`inst_data`), or off the row's base name for a
        // plain struct (no type arguments)
        let (decl, args) = match self.types.inst_data().get(&concrete).cloned() {
            Some((d, args)) => (d, args),
            None => (self.types.table().type_at(concrete).name.id, Vec::new()),
        };
        let owner = self
            .pkg_scope
            .foreign_generics_of()
            .get(&decl)
            .map(|g| g.owner.clone())
            .unwrap_or_else(|| self.pkg_scope.owner_of_data(decl));
        let inst = crate::graph::Instantiation {
            owner,
            decl,
            module: Vec::new(),
            args,
            methods: vec![name],
            is_fn: false,
        };
        self.emit
            .emit(self.names, self.types, self.build, &inst)
            .unwrap_or(u32::MAX)
    }

    /// The call target of a foreign static member: a plain struct's
    /// exporter fn, a template row's placeholder mint, or an emitted body
    /// beside its owner.
    fn foreign_static_fid(
        &mut self,
        data: rut_ir::Name,
        name: IdentId,
        subst: Vec<(rut_ir::Name, TypeId)>,
        owner: crate::identity::Spec,
    ) -> TcResult<u32> {
        if subst.is_empty() {
            // a plain foreign struct's method: the exporter's compiled
            // body is already in its program
            if let Some(local) = self
                .pkg_scope
                .foreign_inherents()
                .iter()
                .find(|ih| ih.methods.iter().any(|m| m.name.id == name))
                .and_then(|ih| ih.methods.iter().find(|m| m.name.id == name).map(|m| m.fid))
                .filter(|&f| f != 0)
            {
                return Ok(local);
            }
        }
        let inst_args: Vec<TypeId> = subst.iter().map(|(_, t)| *t).collect();
        if inst_args
            .iter()
            .any(|&t| self.types.mentions_placeholder(t))
        {
            // a placeholder argument: the generic-body check's scratch
            // world. The call needs a fid to aim at; the check never
            // runs this body and the scratch sink dies with it — a
            // bodyless slot with no key at all.
            let label = format!(
                "{}${}",
                self.pkg_scope.any_text(self.types, data.id),
                self.pkg_scope.any_text(self.types, name)
            );
            return Ok(self.build.reserve_scratch(&label));
        }
        let inst = crate::graph::Instantiation {
            owner,
            decl: data.id,
            module: Vec::new(),
            args: inst_args,
            methods: vec![name],
            is_fn: false,
        };
        let target = self.emit.emit(self.names, self.types, self.build, &inst)?;
        Ok(target)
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
    /// member's dispatch is ONE `Op::MakeFutureI` (the VM reads the
    /// member's body from `vtables[recv_ty][slot]` — the row's
    /// `is_async` rides the descriptor, `IfaceMethod::is_async`).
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
        let mut aregs = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let want = param_tys[i + skip];
            let t = self.compile_expr(*a, Some(want))?;
            if !self.widens_val(*a, t, want) {
                self.build.err(
                    self.at_any(a.any()),
                    format!(
                        "argument {} is `{}`, `{}` expected",
                        i + 1,
                        self.types.name(t),
                        self.types.name(want)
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
            if is_async {
                // the parked-stack law's call shape: the future's body
                // is the vtable row's, read by the VM's receiver law
                return Ok(crate::pkg::body::asyncfn::call::make_future_i(
                    self, rreg, slot, &aregs, ret_ty, sp,
                ));
            }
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
        if let TyKind::IfaceObj { iface_id, .. } = self.types.table().kind(rt).clone() {
            // interface-typed receiver: ONLY that interface's methods.
            // Single concrete origin ⇒ static bind to the origin's OWN
            // inherent member (the slot holds that origin's cell, the
            // register crosses raw); a merged/loaded/unknown origin
            // consults the itable — the vtable row keyed by the value's
            // concrete type (the fill was proved at the boxing site)
            let tdesc = self.types.iface(iface_id).clone();
            if let Some(midx) = tdesc.methods.iter().position(|m| m.name.id == name) {
                if let ExprRef::Path(ph) = recv {
                    let segs = &ph.get(self.ast()).segs;
                    if segs.len() == 1 {
                        let origins = self.fn_scope.origins_of(segs[0].name.ident);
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
                                    matches!(self.types.table().kind(p), TyKind::IfaceObj { iface_id: t, .. }
                                        if self.types.iface_base(*t) == self.types.iface_base(iface_id))
                                });
                            let self_param = tdesc.methods[midx]
                                .params
                                .iter()
                                .skip(if recv { 1 } else { 0 })
                                .any(|&p| {
                                    matches!(
                                        self.types.table().kind(p),
                                        TyKind::IfaceObj { iface_id: t, .. } if *t == iface_id
                                    )
                                });
                            if !self_param {
                                if let Some(member) =
                                    self.types
                                        .find_inherent_member(self.pkg_scope, origin, name)
                                {
                                    match member {
                                        MemberSrc::Local { node, data, .. } => {
                                            // the single-origin static bind IS
                                            // a member call — the visibility
                                            // law rides it
                                            let mvis = node.get(self.pkg_scope.files()).vis();
                                            if let Some(msg) = self.pkg_scope.member_vis_err(
                                                self.module(),
                                                &self.pkg_scope.type_text(data.id, self.types),
                                                node.span(self.pkg_scope.files()),
                                                name_text,
                                                mvis,
                                            ) {
                                                self.build.err(sp, msg);
                                                return Err(());
                                            }
                                            let cargs = self
                                                .types
                                                .inst_data()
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
                let slot = self.types.iface_slot(iface_id, midx as u32).unwrap();
                let is_async = tdesc.methods[midx].is_async;
                return self
                    .finish_iface_call(
                        slot,
                        tdesc.methods[midx].params.clone(),
                        tdesc.methods[midx].ret,
                        rreg,
                        args,
                        expected,
                        sp,
                        is_async,
                    )
                    .map(Some);
            }
            self.build.err(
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
