//! Instantiation: a declaration's AST mints the concrete generic
//! record and interface-object rows.

use super::*;
use crate::keyed::{DeclSpec, IfaceKey, TypeKey};
use crate::pkg::state::{field_vis_of, TcResult, TypeComposing, Types};
use crate::pkg::Compile;

impl Types {
    /// Run the key-admission predicate over a laid-out record's map
    /// fields (at any structural depth) at the instantiation's span.
    /// The template-substitution lane has no per-field span, so a
    /// concrete `Bag<f64>` reports at the spelling that created it. A
    /// placeholder key passes [`Types::map_key_ok`] silently.
    fn check_map_field_keys(
        &mut self,
        build: &mut Build,
        fields: &[FieldInfo],
        sp: ModuleFileSpan,
    ) {
        let mut seen = std::collections::HashSet::new();
        for f in fields {
            self.check_map_key_in(build, f.ty, sp, 0, &mut seen);
        }
    }

    /// The recursive half: walk `Opt`/`Array`/`Map`/`Fn`/`Data` looking
    /// for a concrete `map` row whose key the admission law refuses.
    /// `seen` keeps one report per row and bounds a cyclic record.
    fn check_map_key_in(
        &mut self,
        build: &mut Build,
        t: TypeId,
        sp: ModuleFileSpan,
        depth: u32,
        seen: &mut std::collections::HashSet<TypeId>,
    ) {
        if depth > 32 || !seen.insert(t) {
            return;
        }
        let Some(kind) = self.table().try_type_at(t).map(|r| r.kind.clone()) else {
            return;
        };
        match kind {
            TyKind::Map { key, val } => {
                if !self.map_key_ok(key) {
                    let msg = self.map_key_err(key);
                    build.err(sp, msg);
                }
                self.check_map_key_in(build, key, sp, depth + 1, seen);
                self.check_map_key_in(build, val, sp, depth + 1, seen);
            }
            TyKind::Opt { elem } | TyKind::Array { elem } => {
                self.check_map_key_in(build, elem, sp, depth + 1, seen)
            }
            TyKind::Fn { params, ret } => {
                for p in params {
                    self.check_map_key_in(build, p, sp, depth + 1, seen);
                }
                self.check_map_key_in(build, ret, sp, depth + 1, seen);
            }
            TyKind::Struct { fields } => {
                for f in fields {
                    self.check_map_key_in(build, f.ty, sp, depth + 1, seen);
                }
            }
            _ => {}
        }
    }
}

impl Compile<'_> {
    pub(crate) fn subst_template_ty(
        &mut self,
        id: TypeId,
        env: &std::collections::HashMap<TypeId, TypeId>,
    ) -> TypeId {
        if let Some(arg) = self.types.subst_get(env, id) {
            return arg;
        }
        let Some(row) = self.types.table().try_type_at(id).cloned() else {
            return id;
        };
        let row_key = self.types.key_of(id);
        if let TypeKey::Decl { decl, type_args } = &row_key {
            let old_args: Vec<TypeId> = type_args
                .iter()
                .filter_map(|k| self.types.lookup_key(k))
                .collect();
            if old_args.len() == type_args.len() && !old_args.is_empty() {
                let new_args: Vec<TypeId> = old_args
                    .iter()
                    .map(|&a| self.subst_template_ty(a, env))
                    .collect();
                if new_args != old_args {
                    let base_id = row.name.id;
                    if let Some(g) = self.scope.foreign_generics_of().get(&base_id).cloned() {
                        if g.params.len() == new_args.len() {
                            let sp = self.scope.files().module_file_span(ModuleId(0));
                            return self.instantiate(base_id, new_args, sp);
                        }
                    }
                    if let Some(d) = self.build.find_data(&self.scope, base_id).cloned() {
                        if let DeclSpec::Struct { generics, .. } = &d.kind {
                            if !generics.is_empty() && generics.len() == new_args.len() {
                                let sp = self.scope.files().module_file_span(ModuleId(0));
                                return self.instantiate(base_id, new_args, sp);
                            }
                        }
                    }
                    // A generic record reached through a generic's
                    // carried signature but not itself imported (the
                    // transitive closure): substitute the carried
                    // fields here under the same env and key the row by
                    // its declaration and concrete arguments.
                    if matches!(&row.kind, TyKind::Struct { .. }) {
                        let new_keys: Vec<TypeKey> =
                            new_args.iter().map(|&a| self.types.key_of(a)).collect();
                        let new_key = TypeKey::Decl {
                            decl: decl.clone(),
                            type_args: new_keys,
                        };
                        if let Some(found) = self.types.lookup_key(&new_key) {
                            return found;
                        }
                        let base_text = match row.name.text.find('<') {
                            Some(at) => &row.name.text[..at],
                            None => &row.name.text,
                        };
                        let label = format!(
                            "{}<{}>",
                            base_text,
                            new_args
                                .iter()
                                .map(|&a| self.types.table().type_at(a).name.text.to_string())
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                        let row_name = crate::vocab::Name::new(row.name.id, label);
                        let TyKind::Struct { fields } = &row.kind else {
                            unreachable!()
                        };
                        let fields: Vec<FieldInfo> = fields
                            .iter()
                            .map(|f| {
                                let mut f = f.clone();
                                f.ty = self.subst_template_ty(f.ty, env);
                                f
                            })
                            .collect();
                        return self
                            .types
                            .intern_row(TyKind::Struct { fields }, new_key, row_name);
                    }
                }
            }
        }
        let rebuilt = match &row.kind {
            TyKind::Array { elem } => {
                let e = self.subst_template_ty(*elem, env);
                (e != *elem)
                    .then(|| TypeComposing::array(e).intern(&mut self.types, &mut self.names))
            }
            TyKind::Future { elem } => {
                let e = self.subst_template_ty(*elem, env);
                (e != *elem)
                    .then(|| TypeComposing::future(e).intern(&mut self.types, &mut self.names))
            }
            TyKind::Opt { elem } => {
                let e = self.subst_template_ty(*elem, env);
                (e != *elem).then(|| TypeComposing::opt(e).intern(&mut self.types, &mut self.names))
            }
            TyKind::Map { key, val } => {
                let k = self.subst_template_ty(*key, env);
                let v = self.subst_template_ty(*val, env);
                (k != *key || v != *val)
                    .then(|| TypeComposing::map(k, v).intern(&mut self.types, &mut self.names))
            }
            TyKind::Fn { params, ret } => {
                let ps: Vec<TypeId> = params
                    .iter()
                    .map(|&p| self.subst_template_ty(p, env))
                    .collect();
                let r = self.subst_template_ty(*ret, env);
                (ps != *params || r != *ret)
                    .then(|| TypeComposing::fn_(ps, r).intern(&mut self.types, &mut self.names))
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
                changed.then(|| {
                    TypeComposing::tuple(fs.into_iter().map(|f| f.ty))
                        .intern(&mut self.types, &mut self.names)
                })
            }
            _ => None,
        };
        rebuilt.unwrap_or(id)
    }
    pub(crate) fn subst_carried_sig(
        &mut self,
        t: TypeId,
        base: &crate::vocab::Name,
        minted: u32,
        env: &std::collections::HashMap<TypeId, TypeId>,
    ) -> TypeId {
        let s = self.subst_template_ty(t, env);
        if let TyKind::IfaceObj { iface_id, .. } = self.types.table().kind(s).clone() {
            if self.types.iface_base(iface_id).id == base.id {
                return TypeComposing::iface_obj(minted).intern(&mut self.types, &mut self.names);
            }
        }
        s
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
        let desc = self.types.ifaces().get(iface_id as usize)?.clone();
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
        // the substitution's base descriptor id — the key the
        // descriptor itself was minted under (the reverse read; L7)
        let (base, _) = self.types.iface_inst_key_of(iface_id)?;
        if let Some(existing) = self.types.find_iface_inst(base, &new_args) {
            return Some(
                TypeComposing::iface_obj(existing).intern(&mut self.types, &mut self.names),
            );
        }
        // the base trait's own name — the label and the signature
        // substitution read it off the descriptor
        let base_ident = &desc.base;
        let id = self.types.ifaces().len() as u32;
        let base_label = base_ident.text.to_string();
        let tname = format!(
            "{}<{}>",
            base_label,
            new_args
                .iter()
                .map(|a| self.types.table().type_at(*a).name.text.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let row_name = crate::vocab::Name::new(base_ident.id, tname);
        self.types.push_iface(IfaceDesc {
            name: row_name,
            base: base_ident.clone(),
            args: new_args.clone(),
            generics: 0,
            methods: vec![],
        });
        self.types.record_iface_inst(base, new_args.clone(), id);
        if self.types.iface_key(id).is_none() {
            if let Some(IfaceKey::Decl { decl, .. }) = self.types.iface_key(iface_id).cloned() {
                let type_args: Vec<TypeKey> =
                    new_args.iter().map(|&a| self.types.key_of(a)).collect();
                self.types
                    .record_iface_key(id, IfaceKey::Decl { decl, type_args });
            }
        }
        let mut methods = Vec::with_capacity(desc.methods.len());
        for tm in &desc.methods {
            let params = tm
                .params
                .iter()
                .map(|&p| self.subst_carried_sig(p, base_ident, id, env))
                .collect();
            let ret = self.subst_carried_sig(tm.ret, base_ident, id, env);
            methods.push(crate::keyed::IfaceMethod {
                name: tm.name.clone(),
                params,
                ret,
            });
        }
        self.types.set_iface_methods(id, methods);
        Some(TypeComposing::iface_obj(id).intern(&mut self.types, &mut self.names))
    }

    /// The owner-side local generic instantiation: lay the concrete row in
    /// THIS table. `admit` runs the key-admission diagnostic at `at` —
    /// the cold compile's own spelling admits; a unit emits the owner's
    /// row and the consumer's ask admits it at its own spelling.
    pub(crate) fn instantiate_local(
        &mut self,
        data: IdentId,
        args: Vec<TypeId>,
        at: ModuleFileSpan,
        admit: bool,
    ) -> TypeId {
        let Some(decl) = self.build.find_data(&self.scope, data).cloned() else {
            return TY_ERR;
        };
        let DeclSpec::Struct {
            generics,
            linkage,
            impls,
            ..
        } = &decl.kind
        else {
            return TY_ERR;
        };
        let slot = self.scope.pkg_filed_key(&decl.key);
        if let Some(t) = self.types.find_inst(&slot, &args) {
            return t;
        };
        // the declaration's fields and bounds resolve in the DECL's
        // module — the filed node's own file; a call site in any other
        // module substitutes into the declaration's own scope
        let m = decl.key.module;
        let base_name = decl.name.clone();
        let bare_name = decl.name.text.split('<').next().unwrap_or(&decl.name.text);
        let name = format!(
            "{}<{}>",
            bare_name,
            args.iter()
                .map(|a| self.types.table().type_at(*a).name.text.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let row_name = crate::vocab::Name::new(base_name.id, name);
        let decl_key = decl.key.clone();
        let type_args: Vec<TypeKey> = args.iter().map(|&a| self.types.key_of(a)).collect();
        let key = TypeKey::Decl {
            decl: decl_key,
            type_args,
        };
        let ty = self
            .types
            .intern_row(TyKind::Struct { fields: vec![] }, key, row_name);
        self.types.record_inst(slot.clone(), args.clone(), ty);
        self.types.record_inst_data(ty, data, args.clone());
        // the declaration's impl rows substitute per instantiation. The
        // declared-fill walk reads this table wholesale, so the pair must
        // exist even when no site ever crosses the boundary.
        let env = self.types.impl_env(slot, generics, &args);
        for ik in impls {
            let concrete = self.types.subst_iface_key_env(ik, &env);
            if let Some(id) = self.resolve_iface_key_id(&concrete) {
                if !self.types.mentions_placeholder(ty) {
                    self.types.record_impl(ty, id);
                }
            }
        }
        let env: Vec<(crate::vocab::Name, TypeId)> =
            generics.iter().cloned().zip(args.iter().cloned()).collect();
        let struct_node = {
            let any = rut_ast::AnyHandle {
                kind: decl.key.node.kind,
                idx: decl.key.node.idx,
            };
            any.downcast::<rut_ast::StructNode>()
                .map(|h| h.get(self.scope.ast(m)).clone())
        };
        if let Some(node) = &struct_node {
            let bounds: Vec<(crate::vocab::Name, crate::filed::InFile<TyRef>)> = node
                .requires
                .iter()
                .map(|(g, t)| (self.scope.ir_name(m, *g), crate::filed::InFile::new(m, *t)))
                .collect();
            self.admit_bounds(&bounds, &env, at);
        }
        let field_nodes: Vec<FieldRef> = struct_node.map(|node| node.fields).unwrap_or_default();

        let mut resolved: Vec<FieldInfo> = Vec::new();
        // the key-admission deferral: a concrete `map<bad-key, V>` field
        // resolves now without diagnosing; the one report is at `at`
        // (this instantiation), never at the field declaration
        let saved_map_key = self.types.replace_map_key_instantiation(at);
        for f in &field_nodes {
            let FieldRef::Field(fh) = *f else {
                continue;
            };
            let fd = fh.get(self.scope.ast(m));
            if fd.is_static() {
                self.build.err(
                    self.scope.at(m, fh),
                    "`static` fields do not exist — there is no mutable module state; thread state explicitly or hold it in an `opaque` container the host passes back",
                );
            }
            let fty = self.resolve_type(m, fd.ty, &env, Some(ty));
            resolved.push(FieldInfo {
                name: crate::vocab::Name::new(fd.name.ident, self.scope.spelling(m, fd.name)),
                ty: fty,
                vis: field_vis_of(fd.vis()),
                is_const: fd.is_const(),
            });
        }
        if *linkage == crate::vocab::Linkage::Intrinsic {
            resolved.push(self.types.intrinsic_hidden_field(&mut self.names));
        }
        self.types.restore_map_key_instantiation(saved_map_key);
        self.types.row_mut(ty).kind = TyKind::Struct { fields: resolved };
        // key admission at the instantiation (the template laid the
        // placeholder rows; a concrete `Bag<f64>` names the site here)
        if admit {
            let resolved_fields = match self.types.table().kind(ty) {
                TyKind::Struct { fields } => fields.clone(),
                _ => Vec::new(),
            };
            self.types
                .check_map_field_keys(&mut self.build, &resolved_fields, at);
        }
        ty
    }

    /// The generic-body check's scratch instantiation: substitute the
    /// foreign template's fields in THIS table under placeholder
    /// arguments — no ledger row, no graph ask. The scratch row's memo
    /// rides the check's own sink (`Build::scratch_insts`, keyed by the
    /// foreign generic's name — a name that is only ever asked inside
    /// one check), never `Types`.
    fn scratch_foreign_inst(
        &mut self,
        data: IdentId,
        g: &crate::pkg::scope::ForeignGeneric,
        args: Vec<TypeId>,
        at: ModuleFileSpan,
    ) -> TypeId {
        let ty = if let Some(t) = self.build.scratch_inst_of(data, &args) {
            t
        } else {
            let base_name = self.types.table().type_at(g.template).name.clone();
            let bare = base_name.text.split('<').next().unwrap_or(&base_name.text);
            let name = format!(
                "{}<{}>",
                bare,
                args.iter()
                    .map(|a| self.types.table().type_at(*a).name.text.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            let TyKind::Struct { fields: template } = self.types.table().kind(g.template) else {
                return TY_ERR;
            };
            let template = template.clone();
            let subst: Vec<(crate::vocab::Name, TypeId)> =
                g.params.iter().cloned().zip(args.iter().copied()).collect();
            let field_tys: Vec<TypeId> = template.iter().map(|f| f.ty).collect();
            let env = self.types.carried_subst_env(&field_tys, &subst, None);
            let fields: Vec<FieldInfo> = template
                .into_iter()
                .map(|mut f| {
                    f.ty = self.subst_template_ty(f.ty, &env);
                    f
                })
                .collect();
            let row_name = crate::vocab::Name::new(base_name.id, name);
            let decl = match self.types.key_of(g.template) {
                TypeKey::Decl { decl, .. } => decl,
                _ => unreachable!("a carried generic template row is keyed by its declaration"),
            };
            let type_args: Vec<TypeKey> = args.iter().map(|&a| self.types.key_of(a)).collect();
            let key = TypeKey::Decl { decl, type_args };
            let ty = self
                .types
                .intern_row(TyKind::Struct { fields }, key, row_name);
            self.build.record_scratch_inst(data, args.clone(), ty);
            self.types.record_inst_data(ty, data, args.clone());
            if self.types.is_intrinsic_row(g.template) {
                self.types.record_intrinsic(ty);
            }
            if let Some(rows) = self.scope.foreign_generic_impls_of(data) {
                let ids = self.subst_impl_rows(&rows, &env);
                if !self.types.mentions_placeholder(ty) {
                    for &id in &ids {
                        self.types.record_impl(ty, id);
                    }
                }
                self.types.record_foreign_type_impls(ty, ids);
            }
            ty
        };
        let fields = match self.types.table().kind(ty) {
            TyKind::Struct { fields } => fields.clone(),
            _ => Vec::new(),
        };
        self.types
            .check_map_field_keys(&mut self.build, &fields, at);
        ty
    }

    /// The foreign-template instantiation with the template IN HAND —
    /// the namespace-member lane (`ns::Box<i32>`; the tree carries the
    /// row, no unit-global name record exists). The ledger keys by the
    /// leaf's spelling — the leaf's spelling crosses, the compile's
    /// table re-mints it — so it IS the declaring row's name id, exactly
    /// the flat lane's key.
    pub(crate) fn instantiate_foreign_template(
        &mut self,
        g: &crate::pkg::scope::ForeignGeneric,
        data: IdentId,
        args: Vec<TypeId>,
        at: ModuleFileSpan,
    ) -> TypeId {
        if args.iter().any(|&a| self.types.mentions_placeholder(a)) {
            // a placeholder argument is the generic-body check's
            // scratch row — nothing is asked of the graph
            return self.scratch_foreign_inst(data, g, args, at);
        }
        let t = match self.request_type(&g.owner, data, args) {
            Ok(t) => t,
            Err(()) => return TY_ERR,
        };
        if !self.types.routed(t) {
            if self.types.is_intrinsic_row(g.template) {
                self.types.record_intrinsic(t);
            }
            let fields = match self.types.table().kind(t) {
                TyKind::Struct { fields } => fields.clone(),
                _ => Vec::new(),
            };
            self.types
                .check_map_field_keys(&mut self.build, &fields, at);
        }
        t
    }

    /// Instantiate a generic record for concrete type arguments
    /// (monomorphization). A local generic lays its concrete row in this
    /// table; a generic bound from an imported module asks the placement door
    /// for the owner's row and takes its rows in through the crossing
    /// door (Law 5). `at` is the position key admission reports at.
    pub(crate) fn instantiate(
        &mut self,
        data: IdentId,
        args: Vec<TypeId>,
        at: ModuleFileSpan,
    ) -> TypeId {
        if let Some(decl) = self.build.find_data(&self.scope, data).cloned() {
            let slot = self.scope.pkg_filed_key(&decl.key);
            if let Some(t) = self.types.find_inst(&slot, &args) {
                return t;
            }
            return self.instantiate_local(data, args, at, true);
        }
        // a generic bound from a used module's exports: the DECLARING
        // package owns the instantiation. Ask the graph for its one row —
        // the row is laid in the ONE table, its id final at its mint,
        // and nothing translates (L3).
        if let Some(g) = self.scope.foreign_generics_of().get(&data).cloned() {
            if args.iter().any(|&a| self.types.mentions_placeholder(a)) {
                // a placeholder argument is the generic-body check's
                // scratch row — nothing is asked of the graph
                let t = self.scratch_foreign_inst(data, &g, args, at);
                return t;
            }
            let t = match self.request_type(&g.owner, data, args) {
                Ok(t) => t,
                Err(()) => return TY_ERR,
            };
            // a row the table already routed answers the memo's work
            // once — the ask's record (the routing, the intrinsic mark,
            // the key-admission report) ran at its first arrival, the
            // second spelling reads it (the memo-hit shape)
            if !self.types.routed(t) {
                // the row inherits its template's intrinsic mark: the
                // consumer's `type_is_intrinsic` cannot see the foreign
                // declaration's linkage through a delivered row otherwise
                if self.types.is_intrinsic_row(g.template) {
                    self.types.record_intrinsic(t);
                }
                let fields = match self.types.table().kind(t) {
                    TyKind::Struct { fields } => fields.clone(),
                    _ => Vec::new(),
                };
                self.types
                    .check_map_field_keys(&mut self.build, &fields, at);
            }
            return t;
        }
        TY_ERR
    }

    /// The mint, keyed under `base_key`: reserve the descriptor, cache
    /// it under `(base_key, args)`, then resolve the trait's methods
    /// from ITS file under the substitution (the filed decl's own — a
    /// re-export row lands on the DECLARING module).
    fn mint_iface_under(
        &mut self,
        name: &crate::vocab::Name,
        base_key: u32,
        args: Vec<TypeId>,
    ) -> u32 {
        let base_label = self
            .build
            .find_iface(&self.scope, name.id)
            .map(|i| i.name.text.to_string())
            .unwrap_or_default();
        let tname = if args.is_empty() {
            base_label.clone()
        } else {
            format!(
                "{}<{}>",
                base_label,
                args.iter()
                    .map(|a| self.types.table().type_at(*a).name.text.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let id = self.types.ifaces().len() as u32;
        let row_name = crate::vocab::Name::new(name.id, tname.clone());
        self.types.push_iface(IfaceDesc {
            name: row_name.clone(),
            base: name.clone(),
            args: args.clone(),
            generics: 0,
            methods: vec![],
        });
        self.types.record_iface_inst(base_key, args.clone(), id);
        let Some(info) = self.build.find_iface(&self.scope, name.id).cloned() else {
            return id;
        };
        if self.types.iface_key(id).is_none() {
            let type_args: Vec<TypeKey> = args.iter().map(|&a| self.types.key_of(a)).collect();
            self.types.record_iface_key(
                id,
                IfaceKey::Decl {
                    decl: info.key.clone(),
                    type_args,
                },
            );
        }
        // the trait's signatures resolve in ITS file — the filed
        // decl's own (a re-export row lands on the DECLARING module)
        let m = info.key.module;
        let DeclSpec::Interface { generics, .. } = &info.kind else {
            return id;
        };
        let subst: Vec<(crate::vocab::Name, TypeId)> =
            generics.iter().cloned().zip(args.iter().cloned()).collect();
        let methods: Vec<MethodRef> = {
            let any = rut_ast::AnyHandle {
                kind: info.key.node.kind,
                idx: info.key.node.idx,
            };
            any.downcast::<rut_ast::InterfaceNode>()
                .map(|h| h.get(self.scope.ast(m)).methods.clone())
                .unwrap_or_default()
        };
        let mut desc = IfaceDesc {
            name: row_name,
            base: name.clone(),
            args: args.clone(),
            generics: 0,
            methods: vec![],
        };
        for mth in &methods {
            let MethodRef::Method(mh) = *mth else {
                continue;
            };
            let md = mh.get(self.scope.ast(m));
            let mut ptys = Vec::new();
            for (i, p) in md.params.iter().enumerate() {
                match *p {
                    ParamRef::SelfParam(_) if i == 0 => {
                        ptys.push(
                            TypeComposing::iface_obj(id).intern(&mut self.types, &mut self.names),
                        );
                    }
                    ParamRef::SelfParam(_) => {}
                    ParamRef::Param(ph) => {
                        if let Some(t) = ph.get(self.scope.ast(m)).ty {
                            ptys.push(self.resolve_iface_sig_ty(m, t, id, &subst));
                        }
                    }
                    _ => {}
                }
            }
            let rty = md
                .ret
                .map(|r| self.resolve_iface_sig_ty(m, r, id, &subst))
                .unwrap_or(TY_NIL);
            let rty = if md.is_async() {
                TypeComposing::future(rty).intern(&mut self.types, &mut self.names)
            } else {
                rty
            };
            desc.methods.push(crate::keyed::IfaceMethod {
                name: crate::vocab::Name::new(md.name.ident, self.scope.spelling(m, md.name)),
                params: ptys,
                ret: rty,
            });
        }
        self.types.set_iface(id, desc);
        id
    }

    /// Instantiate a generic trait for concrete type arguments:
    /// one `IfaceDesc` (and trait id) per type-argument list, cached
    /// under the BASE DESCRIPTOR's id (L7 — a key names its
    /// declaration, never a spelling; two packages' same-named traits
    /// stay two descriptors). An IMPORTED generic interface routes to
    /// the carried-descriptor mint (`mint_foreign_iface_inst`) at this
    /// choke point — a local `mk_iface_inst` run against an imported
    /// name would find no local decl, allocate, and CACHE AN EMPTY
    /// DESCRIPTOR under the same key every later legit mint (an
    /// annotation, a signature substitution) fetches — the emptiness
    /// then leaks into every signature mentioning it.
    pub(crate) fn mk_iface_inst(&mut self, name: &crate::vocab::Name, args: Vec<TypeId>) -> u32 {
        if self.scope.find_foreign_trait(name.id).is_some() {
            return self.mint_foreign_iface_inst(name, args);
        }
        let Some(info) = self.build.find_iface(&self.scope, name.id).cloned() else {
            return u32::MAX;
        };
        let DeclSpec::Interface { generics, .. } = &info.kind else {
            return u32::MAX;
        };
        let info_id = self.types.decl_iface_id(&info);
        if info_id != u32::MAX {
            // a NON-generic local trait: the declaration descriptor IS
            // the base — minted at declare, its id final
            if let Some(id) = self.types.find_iface_inst(info_id, &args) {
                return id;
            }
            return self.mint_iface_under(name, info_id, args);
        }
        // a GENERIC local trait: the DECLARATION descriptor — the
        // placeholder instantiation (`lay_generic_traits`'s row) — is
        // the base. Its reserved base key no descriptor row can carry;
        // the descriptor is minted here when a body names the trait
        // before the seam (idempotent with the seam's own mint).
        let ph_args: Vec<TypeId> = generics
            .iter()
            .cloned()
            .map(|g| {
                self.types
                    .param_placeholder(self.scope.pkg_filed_key(&info.key), g)
            })
            .collect();
        let base_id = match self
            .types
            .find_iface_inst(crate::pkg::state::IFACE_DECL_BASE, &ph_args)
        {
            Some(id) => id,
            None => {
                self.mint_iface_under(name, crate::pkg::state::IFACE_DECL_BASE, ph_args.clone())
            }
        };
        if args == ph_args {
            // the ask IS the declaration descriptor (the seam's own
            // placeholder mint)
            return base_id;
        }
        if let Some(id) = self.types.find_iface_inst(base_id, &args) {
            return id;
        }
        self.mint_iface_under(name, base_id, args)
    }
}

impl Compile<'_> {
    /// Ask the owner's declaration key for a foreign generic instantiation
    /// and place its concrete row here — the graph asks its owner once.
    pub(crate) fn request_type(
        &mut self,
        owner: &crate::identity::Spec,
        decl: IdentId,
        args: Vec<TypeId>,
    ) -> TcResult<TypeId> {
        let node = self
            .scope
            .foreign_generic_decl(decl)
            .or_else(|| {
                self.inputs.data(owner).and_then(|d| {
                    d.decls.iter().find_map(|e| {
                        (e.name.id == decl
                            && matches!(e.kind, DeclSpec::Struct { .. } | DeclSpec::Enum { .. }))
                        .then(|| e.key.clone())
                    })
                })
            })
            .ok_or(())?;
        let type_args: Vec<TypeKey> = args.iter().map(|&t| self.types.key_of(t)).collect();
        let key = TypeKey::Decl {
            decl: node,
            type_args,
        };
        self.in_owner(owner.clone(), ModuleId(0), None, |this| {
            match this.place(&key, ModuleFileSpan::NONE) {
                Ok(t) => Ok(t),
                Err(e) => {
                    let _ = e.record(this, ModuleFileSpan::NONE);
                    Err(())
                }
            }
        })
    }
}
