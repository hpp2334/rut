//! Interface statics: the bound-parameter static (a monomorphized
//! body's `T.decode(r)` — the member lives on the concrete type's own
//! inherent surface) and the itable-slot call finisher.

use crate::keyed::{IntrinsicTable, TypeKey};
use crate::pkg::body::*;
use crate::pkg::resolve::MemberSrc;
use crate::pkg::state::TcResult;
use crate::pkg::state::TypeComposing;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// A STATIC member call on a bound type parameter's concrete type —
    /// `T.decode(r)` inside a monomorphized body (`decode_json::<T>`'s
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
        // checks for its own type-checking (typecheck-only mode mints no
        // call target).
        // an owner's OWN instantiation may dedup onto a carried
        // row (the attach's structural dedup) before any value use
        // registered it — force the inst row first, so the carried test
        // never misfires on the unit's own struct
        let is_template_row =
            self.compile.types.is_own_placeholder(concrete) && self.env.binds(concrete);
        if is_template_row || self.compile.type_is_carried(concrete) {
            return self.compile_bound_static_carried(
                concrete,
                iface_id,
                name,
                name_sp,
                args,
                expected,
                sp,
                is_template_row,
            );
        }
        let Some(member) = self.compile.find_inherent_member(concrete, name) else {
            self.compile.build.err(
                sp,
                format!(
                    "`{}` has no static member `{}`",
                    self.ty_name(concrete),
                    self.spelling(name_sp)
                ),
            );
            return Err(());
        };
        match member {
            crate::pkg::resolve::MemberSrc::Local { node, env, data } => {
                let md = node.get(self.compile.scope.files()).clone();
                let mtext = self
                    .compile
                    .scope
                    .files()
                    .text(crate::filed::InFile::new(node.file, md.name.span))
                    .to_string();
                self.refuse_disposal_call(
                    md.marker().is_some_and(|m| m.ident == sym::DISPOSAL_MARKER),
                    &mtext,
                    sp,
                )?;
                // the method's signature resolves in ITS own file (the
                // impl's decl scope — this lane may reach a member of
                // another module); the window names it
                let (ptys, ret_ty) = self.in_module(node.file, |this| {
                    let mut ptys = Vec::new();
                    for p in md.params.iter() {
                        match this.param_ty(*p) {
                            Some(t) => ptys.push(this.compile.resolve_type(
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
                            this.compile
                                .resolve_type(node.file, r, &env, Some(concrete))
                        })
                        .unwrap_or(TY_NIL);
                    let ret_ty = this.future_ret(md.is_async(), ret_ty);
                    (ptys, ret_ty)
                });
                if args.len() != ptys.len() {
                    self.compile.build.err(
                        sp,
                        format!("call arity: {} args for {} params", args.len(), ptys.len()),
                    );
                    return Err(());
                }
                for (i, a) in args.iter().enumerate() {
                    let t = self.compile_expr(*a, Some(ptys[i]))?;
                    if !self.widens_val(*a, t, ptys[i]) {
                        self.compile.build.err(
                            self.at_any(a.any()),
                            format!(
                                "argument {} is `{}`, `{}` expected",
                                i + 1,
                                self.ty_name(t),
                                self.ty_name(ptys[i])
                            ),
                        );
                    }
                }
                self.record_local_method_target(data.id, node, concrete, &env, &ptys, ret_ty);
                let _ = expected;
                Ok(ret_ty)
            }
            crate::pkg::resolve::MemberSrc::Foreign { subst, data, .. } => {
                let owner = self
                    .compile
                    .scope
                    .foreign_generics_of()
                    .get(&data.id)
                    .map(|g| g.owner.clone())
                    .unwrap_or_else(|| self.compile.scope.owner_of_data(data.id));
                let md_sig = self
                    .compile
                    .scope
                    .foreign_inherents()
                    .iter()
                    .find_map(|ih| ih.methods.iter().find(|m| m.name.id == name))
                    .cloned();
                let (ptys, ret_ty) = match md_sig {
                    Some(m) => {
                        self.refuse_disposal_call(
                            m.marker == crate::vocab::MARKER_DISPOSAL,
                            &m.name.text,
                            sp,
                        )?;
                        (m.params, m.ret)
                    }
                    None => (vec![], TY_NIL),
                };
                if let Some((ih, midx)) = self
                    .compile
                    .scope
                    .foreign_inherents()
                    .iter()
                    .enumerate()
                    .find_map(|(ih, row)| {
                        row.methods
                            .iter()
                            .position(|m| m.name.id == name)
                            .map(|midx| (ih, midx))
                    })
                {
                    let takes_self = self.compile.types.exported_method_takes_self(
                        self.compile.scope.foreign_inherents()[ih].target,
                        &self.compile.scope.foreign_inherents()[ih].methods[midx],
                    );
                    self.record_foreign_method_target(
                        ih, midx, concrete, &subst, &ptys, ret_ty, takes_self, None,
                    );
                }
                let _fid = self.foreign_static_fid(data.clone(), name, subst, owner)?;
                if args.len() != ptys.len() {
                    self.compile.build.err(
                        sp,
                        format!("call arity: {} args for {} params", args.len(), ptys.len()),
                    );
                    return Err(());
                }
                for (i, a) in args.iter().enumerate() {
                    let t = self.compile_expr(*a, Some(ptys[i]))?;
                    if !self.widens_val(*a, t, ptys[i]) {
                        self.compile.build.err(
                            self.at_any(a.any()),
                            format!(
                                "argument {} is `{}`, `{}` expected",
                                i + 1,
                                self.ty_name(t),
                                self.ty_name(ptys[i])
                            ),
                        );
                    }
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
        let mut found: Option<(crate::keyed::IfaceMethod, u32)> = None;
        for tid in ifaces {
            let desc = self.compile.types.iface(*tid).clone();
            if let Some(tm) = desc.methods.iter().find(|m| m.name.id == name).cloned() {
                found = Some((tm, *tid));
                break;
            }
        }
        let Some((tm, iface_id)) = found else {
            let names: Vec<String> = ifaces
                .iter()
                .map(|t| self.compile.types.iface_display(*t))
                .collect();
            self.compile.build.err(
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
        match self.compile.types.table().kind(t).clone() {
            TyKind::IfaceObj { iface_id: tid, .. } => {
                if tid == iface_id
                    || self.compile.types.iface_base(tid).id
                        == self.compile.types.iface_base(iface_id).id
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
                    TypeComposing::opt(e).intern(&mut self.compile.types, &mut self.compile.names)
                }
            }
            TyKind::Array { elem } => {
                let e = self.respell_self(elem, iface_id, concrete);
                if e == elem {
                    t
                } else {
                    TypeComposing::array(e).intern(&mut self.compile.types, &mut self.compile.names)
                }
            }
            TyKind::Map { key, val } => {
                let k = self.respell_self(key, iface_id, concrete);
                let v = self.respell_self(val, iface_id, concrete);
                if k == key && v == val {
                    t
                } else {
                    TypeComposing::map(k, v)
                        .intern(&mut self.compile.types, &mut self.compile.names)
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
                    .map(|(f, o)| crate::vocab::types::FieldInfo {
                        name: f.name.clone(),
                        ty: o.unwrap_or(f.ty),
                        vis: f.vis,
                        is_const: f.is_const,
                    })
                    .collect();
                let source_key = self.compile.types.key_of(t);
                let iface_key = self
                    .compile
                    .types
                    .iface_key(iface_id)
                    .expect("every interface descriptor records its key at its mint")
                    .clone();
                let concrete_key = self.compile.types.key_of(concrete);
                let key = TypeKey::Derived {
                    source: Box::new(source_key),
                    iface: iface_key,
                    concrete: Box::new(concrete_key),
                };
                let row_name = self.compile.types.table().type_at(t).name.clone();
                self.compile
                    .types
                    .intern_row(TyKind::Struct { fields }, key, row_name)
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
    pub(crate) fn mirror_carried(
        &mut self,
        _concrete: TypeId,
        _iface_id: u32,
        _name: IdentId,
    ) -> u32 {
        0
    }

    /// The call target of a foreign static member: a plain struct's
    /// exporter fn, a template row's placeholder mint, or an emitted body
    /// beside its owner.
    fn foreign_static_fid(
        &mut self,
        data: crate::vocab::Name,
        name: IdentId,
        subst: Vec<(crate::vocab::Name, TypeId)>,
        owner: crate::key::Spec,
    ) -> TcResult<u32> {
        let _ = (data, name, subst, owner);
        Ok(0)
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
        if let TyKind::IfaceObj { iface_id, .. } = self.compile.types.table().kind(rt).clone() {
            // interface-typed receiver: ONLY that interface's methods.
            // Single concrete origin ⇒ static bind to the origin's OWN
            // inherent member (the slot holds that origin's cell, the
            // register crosses raw); a merged/loaded/unknown origin
            // consults the itable — the vtable row keyed by the value's
            // concrete type (the fill was proved at the boxing site)
            let tdesc = self.compile.types.iface(iface_id).clone();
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
                                    matches!(self.compile.types.table().kind(p), TyKind::IfaceObj { iface_id: t, .. }
                                        if self.compile.types.iface_base(*t).id
                                            == self.compile.types.iface_base(iface_id).id)
                                });
                            let self_param = tdesc.methods[midx]
                                .params
                                .iter()
                                .skip(if recv { 1 } else { 0 })
                                .any(|&p| {
                                    matches!(
                                        self.compile.types.table().kind(p),
                                        TyKind::IfaceObj { iface_id: t, .. } if *t == iface_id
                                    )
                                });
                            if !self_param {
                                if let Some(member) =
                                    self.compile.find_inherent_member(origin, name)
                                {
                                    match member {
                                        MemberSrc::Local { node, data, .. } => {
                                            // the single-origin static bind IS
                                            // a member call — the visibility
                                            // law rides it
                                            let mvis = node.get(self.compile.scope.files()).vis();
                                            if let Some(msg) = self.compile.scope.member_vis_err(
                                                self.module(),
                                                &self.type_label_text(data.id),
                                                node.span(self.compile.scope.files()),
                                                name_text,
                                                mvis,
                                            ) {
                                                self.compile.build.err(sp, msg);
                                                return Err(());
                                            }
                                            let cargs = self
                                                .compile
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
                let slot = self
                    .compile
                    .types
                    .iface_slot(iface_id, midx as u32)
                    .unwrap_or(0);
                let iface_key = self
                    .compile
                    .types
                    .iface_key(iface_id)
                    .cloned()
                    .expect("every interface descriptor records its key");
                let method_name = crate::vocab::Name::new(name, name_text);
                return self
                    .finish_iface_call(
                        iface_key,
                        midx as u16,
                        method_name,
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
            self.compile.build.err(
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

    #[allow(clippy::too_many_arguments)] // the resolved call facts — plumbing
    pub(crate) fn compile_bound_static_carried(
        &mut self,
        concrete: TypeId,
        iface_id: Option<Vec<u32>>,
        name: IdentId,
        name_sp: rut_ast::Name,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
        is_template_row: bool,
    ) -> TcResult<TypeId> {
        let Some(ifaces) = iface_id else {
            self.compile.build.err(
                sp,
                format!(
                    "`{}` is carried from another unit and names no interface bound here",
                    self.ty_name(concrete)
                ),
            );
            return Err(());
        };
        let (ptys, ret_ty, iface_id) =
            self.iface_member_shape(concrete, &ifaces, name, name_sp, sp)?;
        // the receiver IS params[0] (the one-signature law) — and
        // the static spelling passes it as the FIRST argument
        if args.len() != ptys.len() {
            self.compile.build.err(
                sp,
                format!("call arity: {} args for {} params", args.len(), ptys.len()),
            );
            return Err(());
        }
        for (i, a) in args.iter().enumerate() {
            let t = self.compile_expr(*a, Some(ptys[i]))?;
            if !self.widens_val(*a, t, ptys[i]) {
                self.compile.build.err(
                    self.at_any(a.any()),
                    format!(
                        "argument {} is `{}`, `{}` expected",
                        i + 1,
                        self.ty_name(t),
                        self.ty_name(ptys[i])
                    ),
                );
            }
        }
        if !is_template_row {
            let _fid = self.mirror_carried(concrete, iface_id, name);
        }

        if is_template_row {
            let bound = self
                .compile
                .types
                .iface_key(iface_id)
                .cloned()
                .map(crate::keyed::BoundTarget::Iface);
            self.record_open_target(
                bound,
                self.ir_name(name_sp),
                self.compile.types.key_of(concrete),
                Vec::new(),
            );
        } else if let Some((ih, midx, subst)) =
            self.compile
                .types
                .find_foreign_method(&self.compile.scope, concrete, name)
        {
            let (is_disposal, mname) = {
                let m = &self.compile.scope.foreign_inherents()[ih].methods[midx];
                (
                    m.marker == crate::vocab::MARKER_DISPOSAL,
                    m.name.text.to_string(),
                )
            };
            self.refuse_disposal_call(is_disposal, &mname, sp)?;
            let takes_self = self.compile.types.exported_method_takes_self(
                self.compile.scope.foreign_inherents()[ih].target,
                &self.compile.scope.foreign_inherents()[ih].methods[midx],
            );
            let native = {
                let m = &self.compile.scope.foreign_inherents()[ih].methods[midx];
                let owner = self.compile.types.table().type_at(concrete).name.id;
                IntrinsicTable::get()
                    .lookup(Some(owner), m.name.id)
                    .map(|e| e.id)
            };
            self.record_foreign_method_target(
                ih, midx, concrete, &subst, &ptys, ret_ty, takes_self, native,
            );
        }
        let _ = expected;
        Ok(ret_ty)
    }
}
