//! Instantiation: a declaration's AST mints the concrete generic
//! record and interface-object rows.

use super::*;
use crate::session::files::ModuleFileId;

impl<'a> Ctx<'a> {
    /// Instantiate a generic trait for concrete type arguments:
    /// one `IfaceDesc` (and trait id) per type-argument list, cached.
    /// An IMPORTED generic interface routes to the carried-descriptor
    /// mint (`mint_foreign_iface_inst`) at this choke point — a local
    /// `mk_iface_inst` run against an imported name would find no local
    /// decl, allocate, and CACHE AN EMPTY DESCRIPTOR under the same
    /// `(name, args)` key every later legit mint (an annotation, a
    /// signature substitution) fetches — the emptiness then leaks into
    /// the link's cross-module member check.
    pub(crate) fn mk_iface_inst(&mut self, name: IdentId, args: Vec<TypeId>) -> u32 {
        if self.foreign_trait(name).is_some() {
            return self.mint_foreign_iface_inst(name, args);
        }
        if let Some(&id) = self.iface_inst.get(&(name, args.clone())) {
            return id;
        }
        let base_label = self
            .iface_decls
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, i)| i.name.text.to_string())
            .unwrap_or_default();
        let tname = if args.is_empty() {
            base_label.clone()
        } else {
            format!(
                "{}<{}>",
                base_label,
                args.iter()
                    .map(|a| self.type_name(*a).to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let id = self.ifaces.len() as u32;
        let row_name = rut_ir::Name::new(name, tname.clone());
        self.ifaces.push(IfaceDesc {
            name: row_name.clone(),
            base: name,
            args: args.clone(),
            generics: 0,
            methods: vec![],
        });
        self.iface_inst.insert((name, args.clone()), id);
        let Some(info) = self.find_iface(name).cloned() else {
            return id;
        };
        let subst: Vec<(rut_ir::Name, TypeId)> = info
            .generics
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        let methods: Vec<MethodRef> = match info.node.value {
            ItemRef::Interface(h) => h.get(self.ast()).methods.clone(),
            _ => Vec::new(),
        };
        let mut desc = IfaceDesc {
            name: row_name,
            base: name,
            args: args.clone(),
            generics: 0,
            methods: vec![],
        };
        for m in &methods {
            let MethodRef::Method(mh) = *m else {
                continue;
            };
            let md = mh.get(self.ast());
            let mut ptys = Vec::new();
            for (i, p) in md.params.iter().enumerate() {
                match *p {
                    ParamRef::SelfParam(_) if i == 0 => {
                        ptys.push(self.mk_iface_obj(id));
                    }
                    ParamRef::SelfParam(_) => {}
                    ParamRef::Param(ph) => {
                        if let Some(t) = ph.get(self.ast()).ty {
                            ptys.push(self.resolve_iface_sig_ty(t, id, &subst));
                        }
                    }
                    _ => {}
                }
            }
            let rty = md.ret.map(|r| self.resolve_iface_sig_ty(r, id, &subst));
            desc.methods.push(rut_ir::program::IfaceMethod {
                name: rut_ir::Name::new(md.name.ident, self.spelling(md.name)),
                params: ptys,
                ret: rty.unwrap_or(TY_NIL),
                is_async: md.is_async(),
            });
        }
        self.ifaces[id as usize] = desc;
        id
    }

    /// Instantiate a generic record for concrete type arguments (monomorphization). The id is interned and cached before fields resolve
    /// so recursive shapes (`Node<T> { next: Option<Node<T>> }`) terminate.
    /// The struct's inline bounds gate the substitution here (admission-only) — once per concrete argument list, at the spelling
    /// that created it.
    pub(crate) fn mk_data_inst(
        &mut self,
        data: IdentId,
        args: Vec<TypeId>,
        sp: ModuleFileSpan,
    ) -> TypeId {
        if let Some(&t) = self.type_inst.get(&(data, args.clone())) {
            return t;
        }
        // a generic bound from a used module's exports: the DECLARING
        // package owns the instantiation. The consumer lays the concrete
        // row out of the template's placeholder fields and routes the
        // bodies request to the owner — it never compiles them itself.
        if self.find_data(data).is_none() {
            if let Some(g) = self.foreign_generics.get(&data).cloned() {
                let t = self.mk_foreign_data_inst(data, &g, args);
                // key admission rides the instantiation: a template
                // field substituted to `map<f64, ..>` diagnoses here
                let fields = match self.types.kind(t) {
                    TyKind::Struct { fields } => fields.clone(),
                    _ => Vec::new(),
                };
                self.check_map_field_keys(&fields, sp);
                return t;
            }
            return TY_ERR;
        }
        let Some(decl) = self.find_data(data).cloned() else {
            return TY_ERR;
        };
        let base_name = self.types.type_at(decl.ty).name.clone();
        let name = format!(
            "{}<{}>",
            decl.name.text,
            args.iter()
                .map(|a| self.type_name(*a).to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let row_name = rut_ir::Name::new(base_name.id, name);
        let ty = self.types.intern(RutType {
            name: row_name,
            inst: Some(rut_ir::types::Inst {
                base: decl.ty,
                args: args.clone(),
            }),
            kind: TyKind::Struct { fields: vec![] },
        });
        self.type_inst.insert((data, args.clone()), ty);
        self.inst_data.insert(ty, (data, args.clone()));
        // the declaration's impl rows substitute per instantiation — the
        // same eager record `mk_foreign_data_inst` lays. The declared-fill
        // walk reads this table wholesale, so the pair must exist even
        // when no site ever crosses the boundary. (A TEMPLATE mint — the
        // decl's own validation instantiating under the placeholders —
        // arrives with `decl.impls` still empty, and `record_type_impl`
        // excludes the template row anyway.)
        let env = self.impl_env(&decl.generics, &args);
        for id in self.subst_impl_rows(&decl.impls, &env) {
            self.record_type_impl(ty, id);
        }
        let env: Vec<(rut_ir::Name, TypeId)> = decl
            .generics
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        // inline bounds gate the completed substitution —
        // the cache insert above keeps a bound-triggering instantiation of
        // the same record from recursing. The decl's fields and bounds
        // resolve in the DECL's module (phase 3) — a call site in any
        // other module substitutes into the declaration's own scope.
        let saved_mod = self.cur_mod;
        self.enter(decl.node.file);
        self.admit_bounds(&decl.requires, &env, sp);
        let field_nodes: Vec<FieldRef> = match decl.node.value {
            ItemRef::Struct(h) => h.get(self.ast()).fields.clone(),
            _ => Vec::new(),
        };

        let mut resolved: Vec<FieldInfo> = Vec::new();
        // the key-admission deferral: a concrete `map<bad-key, V>` field
        // resolves now without diagnosing; the one report is at `sp`
        // (this instantiation), never at the field declaration
        let saved_map_key = self.map_key_instantiation.replace(sp);
        for f in &field_nodes {
            let FieldRef::Field(fh) = *f else {
                continue;
            };
            let fd = fh.get(self.ast());
            if fd.is_static() {
                self.err(
                    self.at(fh),
                    "`static` fields do not exist — there is no mutable module state; thread state explicitly or hold it in an `opaque` container the host passes back",
                );
            }
            let fty = self.resolve_sig_ty(fd.ty, &env, Some(ty));
            resolved.push(FieldInfo {
                name: rut_ir::Name::new(fd.name.ident, self.spelling(fd.name)),
                ty: fty,
                vis: Self::field_vis_of(fd.vis()),
                is_const: fd.is_const(),
            });
        }
        if decl.linkage == Linkage::Intrinsic {
            resolved.push(self.intrinsic_hidden_field());
        }
        self.map_key_instantiation = saved_map_key;
        self.cur_mod = saved_mod;
        self.types.row_mut(ty).kind = TyKind::Struct { fields: resolved };
        // key admission at the instantiation (the template laid the
        // placeholder rows; a concrete `Bag<f64>` names the site here)
        let resolved_fields = match self.types.kind(ty) {
            TyKind::Struct { fields } => fields.clone(),
            _ => Vec::new(),
        };
        self.check_map_field_keys(&resolved_fields, sp);
        // the owner-anchored ledger row: wherever this unit's copy of the
        // instantiation travels, the key says whose it is — link unifies
        // rows sharing it into ONE program-wide instantiation
        let owner: Box<str> = self.owner_of_data(data).to_string().into();
        let decl_name = base_name;
        self.ledger_types.push(rut_ir::program::InstTy {
            owner,
            decl: decl_name,
            args: args.clone(),
            ty,
        });
        ty
    }

    /// The foreign-generic instantiation path: substitute the template's
    /// placeholder fields with the concrete arguments, intern the mirror
    /// row, and route the request. `Placeholder` leaves match by their
    /// `#<param>` name text; structural wrappers (`[?T]`, `?T`, `Weak<T>`,
    /// `fn(..)`) rebuild through the structural interning, so equal shapes
    /// land on the rows the unit already uses. A row-kinded field
    /// (`Node<#T>` spelled inside the template) keeps the template's row —
    /// the mirror law covers the direct-argument shapes.
    pub(crate) fn mk_foreign_data_inst(
        &mut self,
        data: IdentId,
        g: &ForeignGeneric,
        args: Vec<TypeId>,
    ) -> TypeId {
        if let Some(&t) = self.type_inst.get(&(data, args.clone())) {
            return t;
        }
        let base_name = self.types.type_at(g.template).name.clone();
        let name = format!(
            "{}<{}>",
            base_name.text,
            args.iter()
                .map(|a| self.type_name(*a).to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let env = self.placeholder_env(&g.params, &args);
        let TyKind::Struct { fields: template } = self.types.kind(g.template) else {
            return TY_ERR;
        };
        let template = template.clone();
        let fields: Vec<FieldInfo> = template
            .into_iter()
            .map(|mut f| {
                f.ty = self.subst_template_ty(f.ty, &env);
                f
            })
            .collect();
        let row_name = rut_ir::Name::new(base_name.id, name);
        let ty = self.types.intern(RutType {
            name: row_name,
            inst: Some(rut_ir::types::Inst {
                base: g.template,
                args: args.clone(),
            }),
            kind: TyKind::Struct { fields },
        });
        self.type_inst.insert((data, args.clone()), ty);
        self.inst_data.insert(ty, (data, args.clone()));
        if self.intrinsic_types.contains(&g.template) {
            self.intrinsic_types.insert(ty);
        }
        // the template's declared impls substitute per instantiation —
        // the mirror row records the concrete ids and the emitted pairs
        if let Some(rows) = self.foreign_generic_impls.get(&data).cloned() {
            let ids = self.subst_impl_rows(&rows, &env);
            for &id in &ids {
                self.record_type_impl(ty, id);
            }
            self.foreign_type_impls.insert(ty, ids);
        }
        // a `class` has no outside literal — the gate names the mirror row

        let owner: Box<str> = g.owner.to_string().into();
        self.ledger_types.push(rut_ir::program::InstTy {
            owner,
            decl: base_name,
            args: args.clone(),
            ty,
        });
        self.request_inst(g.owner.clone(), data, args);
        ty
    }

    /// Run the key-admission predicate over a laid-out record's map
    /// fields (at any structural depth) at the instantiation's span.
    /// The template-substitution lane has no per-field span, so a
    /// concrete `Bag<f64>` reports at the spelling that created it. A
    /// placeholder key passes [`Ctx::map_key_ok`] silently.
    fn check_map_field_keys(&mut self, fields: &[FieldInfo], sp: ModuleFileSpan) {
        let mut seen = std::collections::HashSet::new();
        for f in fields {
            self.check_map_key_in(f.ty, sp, 0, &mut seen);
        }
    }

    /// The recursive half: walk `Opt`/`Array`/`Map`/`Fn`/`Data` looking
    /// for a concrete `map` row whose key the admission law refuses.
    /// `seen` keeps one report per row and bounds a cyclic record.
    fn check_map_key_in(
        &mut self,
        t: TypeId,
        sp: ModuleFileSpan,
        depth: u32,
        seen: &mut std::collections::HashSet<TypeId>,
    ) {
        if depth > 32 || !seen.insert(t) {
            return;
        }
        let Some(kind) = self.types.try_type_at(t).map(|r| r.kind.clone()) else {
            return;
        };
        match kind {
            TyKind::Map { key, val } => {
                if !self.map_key_ok(key) {
                    let msg = self.map_key_err(key);
                    self.err(sp, msg);
                }
                self.check_map_key_in(key, sp, depth + 1, seen);
                self.check_map_key_in(val, sp, depth + 1, seen);
            }
            TyKind::Opt { elem } | TyKind::Array { elem } => {
                self.check_map_key_in(elem, sp, depth + 1, seen)
            }
            TyKind::Fn { params, ret } => {
                for p in params {
                    self.check_map_key_in(p, sp, depth + 1, seen);
                }
                self.check_map_key_in(ret, sp, depth + 1, seen);
            }
            TyKind::Struct { fields } => {
                for f in fields {
                    self.check_map_key_in(f.ty, sp, depth + 1, seen);
                }
            }
            _ => {}
        }
    }

    /// The interface-object row's substitution half: substitute the
    /// descriptor's applied arguments structurally under `env`; if any
    /// argument changes, mint (or reuse) the descriptor for the
    /// substituted arguments and answer its object row. `None` — the
    /// pass-through — when nothing changes.
    pub(crate) fn subst_iface_obj_row(
        &mut self,
        iface_id: u32,
        env: &std::collections::HashMap<TypeId, TypeId>,
    ) -> Option<TypeId> {
        let desc = self.ifaces.get(iface_id as usize)?.clone();
        if desc.args.is_empty() {
            return None;
        }
        let new_args: Vec<TypeId> = desc
            .args
            .iter()
            .map(|&a| self.subst_template_ty(a, env))
            .collect();
        if new_args == desc.args {
            return None;
        }
        let base = desc.base;
        if let Some(&existing) = self.iface_inst.get(&(base, new_args.clone())) {
            return Some(self.mk_iface_obj(existing));
        }
        let id = self.ifaces.len() as u32;
        let base_label = self
            .iface_decls
            .iter()
            .find(|(n, _)| *n == base)
            .map(|(_, i)| i.name.text.to_string())
            .or_else(|| {
                self.ifaces
                    .iter()
                    .find(|f| f.base == base && f.args.is_empty())
                    .map(|f| f.name.text.to_string())
            })
            .unwrap_or_default();
        let tname = format!(
            "{}<{}>",
            base_label,
            new_args
                .iter()
                .map(|a| self.type_name(*a).to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let row_name = rut_ir::Name::new(base, tname);
        self.ifaces.push(IfaceDesc {
            name: row_name,
            base,
            args: new_args.clone(),
            generics: 0,
            methods: vec![],
        });
        self.iface_inst.insert((base, new_args), id);
        let mut methods = Vec::with_capacity(desc.methods.len());
        for tm in &desc.methods {
            let params = tm
                .params
                .iter()
                .map(|&p| self.subst_carried_sig(p, base, id, env))
                .collect();
            let ret = self.subst_carried_sig(tm.ret, base, id, env);
            methods.push(rut_ir::program::IfaceMethod {
                name: tm.name.clone(),
                params,
                ret,
                is_async: tm.is_async,
            });
        }
        self.ifaces[id as usize].methods = methods;
        Some(self.mk_iface_obj(id))
    }

    pub(crate) fn subst_carried_sig(
        &mut self,
        t: TypeId,
        base: IdentId,
        minted: u32,
        env: &std::collections::HashMap<TypeId, TypeId>,
    ) -> TypeId {
        let s = self.subst_template_ty(t, env);
        if let TyKind::IfaceObj { iface_id, .. } = self.types.kind(s).clone() {
            if self.iface_base(iface_id) == base {
                return self.mk_iface_obj(minted);
            }
        }
        s
    }

    pub(crate) fn subst_template_ty(
        &mut self,
        id: TypeId,
        env: &std::collections::HashMap<TypeId, TypeId>,
    ) -> TypeId {
        if let Some(arg) = self.subst_env_get(env, id) {
            return arg;
        }
        let Some(row) = self.types.try_type_at(id).cloned() else {
            return id;
        };
        if row.name.id == sym::FUTURE {
            if let Some(inst) = &row.inst {
                if inst.args.len() == 1 {
                    let a = self.subst_template_ty(inst.args[0], env);
                    return if a == inst.args[0] {
                        id
                    } else {
                        self.mk_future(a)
                    };
                }
            }
        }
        if let Some(inst) = row.inst.clone() {
            let new_args: Vec<TypeId> = inst
                .args
                .iter()
                .map(|&a| self.subst_template_ty(a, env))
                .collect();
            if new_args != inst.args {
                let base_id = self
                    .types
                    .try_type_at(inst.base)
                    .map(|b| b.name.id)
                    .unwrap_or(row.name.id);
                if base_id == sym::FUTURE && new_args.len() == 1 {
                    return self.mk_future(new_args[0]);
                }
                if let Some(g) = self.foreign_generics.get(&base_id).cloned() {
                    if g.params.len() == new_args.len() {
                        return self.mk_foreign_data_inst(base_id, &g, new_args);
                    }
                }
                if let Some(d) = self.find_data(base_id).cloned() {
                    if !d.generics.is_empty() && d.generics.len() == new_args.len() {
                        let sp = self.files.module_file_span(ModuleFileId(0));
                        return self.mk_data_inst(base_id, new_args, sp);
                    }
                }
            }
        }
        let rebuilt = match &row.kind {
            TyKind::Array { elem } => {
                let e = self.subst_template_ty(*elem, env);
                (e != *elem).then(|| self.mk_array(e))
            }
            TyKind::Opt { elem } => {
                let e = self.subst_template_ty(*elem, env);
                (e != *elem).then(|| self.mk_opt(e))
            }
            TyKind::Map { key, val } => {
                let k = self.subst_template_ty(*key, env);
                let v = self.subst_template_ty(*val, env);
                (k != *key || v != *val).then(|| self.mk_map(k, v))
            }
            TyKind::Fn { params, ret } => {
                let ps: Vec<TypeId> = params
                    .iter()
                    .map(|&p| self.subst_template_ty(p, env))
                    .collect();
                let r = self.subst_template_ty(*ret, env);
                (ps != *params || r != *ret).then(|| self.mk_fn_ty(ps, r))
            }
            TyKind::IfaceObj { iface_id, .. } => self.subst_iface_obj_row(*iface_id, env),
            TyKind::Struct { fields } if row.name.id == sym::TUPLE && !fields.is_empty() => {
                let fs: Vec<FieldInfo> = fields
                    .iter()
                    .map(|f| FieldInfo {
                        name: f.name.clone(),
                        ty: self.subst_template_ty(f.ty, env),
                        vis: f.vis,
                        is_const: f.is_const,
                    })
                    .collect();
                let changed = fs.iter().zip(fields.iter()).any(|(n, o)| n.ty != o.ty);
                changed.then(|| self.mk_tuple(fs.into_iter().map(|f| f.ty).collect()))
            }
            _ => None,
        };
        rebuilt.unwrap_or(id)
    }
}
