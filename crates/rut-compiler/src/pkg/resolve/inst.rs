//! Instantiation: a declaration's AST mints the concrete generic
//! record and interface-object rows.

use super::*;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::{field_vis_of, TyEmitter, TypeComposing, Types};
use rut_ir::Interner;

impl Types {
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
    pub(crate) fn mk_iface_inst(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        name: IdentId,
        args: Vec<TypeId>,
    ) -> u32 {
        if scope.find_foreign_trait(name).is_some() {
            return self.mint_foreign_iface_inst(build, scope, names, ask, name, args);
        }
        let Some(info) = scope.find_iface(name).cloned() else {
            return u32::MAX;
        };
        if info.id != u32::MAX {
            // a NON-generic local trait: the declaration descriptor IS
            // the base — minted at declare, its id final
            if let Some(id) = self.find_iface_inst(info.id, &args) {
                return id;
            }
            return self.mint_iface_under(build, scope, names, ask, name, info.id, args);
        }
        // a GENERIC local trait: the DECLARATION descriptor — the
        // placeholder instantiation (`lay_generic_traits`'s row) — is
        // the base. Its reserved base key no descriptor row can carry;
        // the descriptor is minted here when a body names the trait
        // before the seam (idempotent with the seam's own mint).
        let ph_args: Vec<TypeId> = info
            .generics
            .iter()
            .cloned()
            .map(|g| self.param_placeholder(scope.in_pkg(info.node.map(|r| r.any())), g))
            .collect();
        let base_id = match self.find_iface_inst(crate::pkg::state::IFACE_DECL_BASE, &ph_args) {
            Some(id) => id,
            None => self.mint_iface_under(
                build,
                scope,
                names,
                ask,
                name,
                crate::pkg::state::IFACE_DECL_BASE,
                ph_args.clone(),
            ),
        };
        if args == ph_args {
            // the ask IS the declaration descriptor (the seam's own
            // placeholder mint)
            return base_id;
        }
        if let Some(id) = self.find_iface_inst(base_id, &args) {
            return id;
        }
        self.mint_iface_under(build, scope, names, ask, name, base_id, args)
    }

    /// The mint, keyed under `base_key`: reserve the descriptor, cache
    /// it under `(base_key, args)`, then resolve the trait's methods
    /// from ITS file under the substitution (the filed decl's own — a
    /// re-export row lands on the DECLARING module).
    #[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
    fn mint_iface_under(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        name: IdentId,
        base_key: u32,
        args: Vec<TypeId>,
    ) -> u32 {
        let base_label = scope
            .iface_decls_of()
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
                    .map(|a| self.name(*a).to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let id = self.ifaces().len() as u32;
        let row_name = rut_ir::Name::new(name, tname.clone());
        self.push_iface(IfaceDesc {
            name: row_name.clone(),
            base: name,
            args: args.clone(),
            generics: 0,
            methods: vec![],
        });
        self.record_iface_inst(base_key, args.clone(), id);
        let Some(info) = scope.find_iface(name).cloned() else {
            return id;
        };
        // the trait's signatures resolve in ITS file — the filed
        // decl's own (a re-export row lands on the DECLARING module)
        let m = info.node.file;
        let subst: Vec<(rut_ir::Name, TypeId)> = info
            .generics
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        let methods: Vec<MethodRef> = match info.node.value {
            ItemRef::Interface(h) => h.get(scope.ast(m)).methods.clone(),
            _ => Vec::new(),
        };
        let mut desc = IfaceDesc {
            name: row_name,
            base: name,
            args: args.clone(),
            generics: 0,
            methods: vec![],
        };
        for mth in &methods {
            let MethodRef::Method(mh) = *mth else {
                continue;
            };
            let md = mh.get(scope.ast(m));
            let mut ptys = Vec::new();
            for (i, p) in md.params.iter().enumerate() {
                match *p {
                    ParamRef::SelfParam(_) if i == 0 => {
                        ptys.push(TypeComposing::iface_obj(id).intern(self, names));
                    }
                    ParamRef::SelfParam(_) => {}
                    ParamRef::Param(ph) => {
                        if let Some(t) = ph.get(scope.ast(m)).ty {
                            ptys.push(
                                scope.resolve_iface_sig_ty(
                                    self, build, names, ask, m, t, id, &subst,
                                ),
                            );
                        }
                    }
                    _ => {}
                }
            }
            let rty = md
                .ret
                .map(|r| scope.resolve_iface_sig_ty(self, build, names, ask, m, r, id, &subst));
            desc.methods.push(rut_ir::program::IfaceMethod {
                name: rut_ir::Name::new(md.name.ident, scope.spelling(m, md.name)),
                params: ptys,
                ret: rty.unwrap_or(TY_NIL),
                is_async: md.is_async(),
            });
        }
        self.set_iface(id, desc);
        id
    }

    /// Instantiate a generic record for concrete type arguments
    /// (monomorphization). A local generic lays its concrete row in this
    /// table; a generic bound from an imported module asks the graph's emitter
    /// for the owner's row and takes its rows in through the crossing
    /// door (Law 5). `at` is the position key admission reports at.
    #[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
    pub(crate) fn instantiate(
        &mut self,
        scope: &PkgScope,
        build: &mut Build,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        data: IdentId,
        args: Vec<TypeId>,
        at: ModuleFileSpan,
    ) -> TypeId {
        if let Some(decl) = scope.find_data(data).cloned() {
            let slot = scope.in_pkg(decl.node.map(|r| r.any()));
            if let Some(t) = self.find_inst(&slot, &args) {
                return t;
            }
            return self.instantiate_local(scope, build, names, ask, data, args, at, true);
        }
        // a generic bound from a used module's exports: the DECLARING
        // package owns the instantiation. Ask the graph for its one row —
        // the row is laid in the ONE table, its id final at its mint,
        // and nothing translates (L3).
        if let Some(g) = scope.foreign_generics_of().get(&data).cloned() {
            if args.iter().any(|&a| self.mentions_placeholder(a)) {
                // a placeholder argument is the generic-body check's
                // scratch row — nothing is asked of the graph
                let t = self.scratch_foreign_inst(build, scope, names, ask, data, &g, args, at);
                return t;
            }
            let t = match ask.ask_ty(names, self, build, &g.owner, data, args) {
                Ok(t) => t,
                Err(()) => return TY_ERR,
            };
            // a row the table already routed answers the memo's work
            // once — the ask's record (the routing, the intrinsic mark,
            // the key-admission report) ran at its first arrival, the
            // second spelling reads it (the memo-hit shape)
            if !self.routed(t) {
                // the row inherits its template's intrinsic mark: the
                // consumer's `type_is_intrinsic` cannot see the foreign
                // declaration's linkage through a delivered row otherwise
                if self.is_intrinsic_row(g.template) {
                    self.record_intrinsic(t);
                }
                let fields = match self.table().kind(t) {
                    TyKind::Struct { fields } => fields.clone(),
                    _ => Vec::new(),
                };
                self.check_map_field_keys(build, &fields, at);
            }
            return t;
        }
        TY_ERR
    }

    /// The foreign-template instantiation with the template IN HAND —
    /// the namespace-member lane (`ns::Box<i32>`; the tree carries the
    /// row, no unit-global name record exists). The ledger keys by the
    /// leaf's own id — one session interned the spellings, so it IS
    /// the declaring row's name id, exactly the flat lane's key.
    #[allow(clippy::too_many_arguments)] // the arity IS the flat lane's shape plus the template in hand
    pub(crate) fn instantiate_foreign_template(
        &mut self,
        scope: &PkgScope,
        build: &mut Build,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        g: &crate::pkg::scope::ForeignGeneric,
        data: IdentId,
        args: Vec<TypeId>,
        at: ModuleFileSpan,
    ) -> TypeId {
        if args.iter().any(|&a| self.mentions_placeholder(a)) {
            // a placeholder argument is the generic-body check's
            // scratch row — nothing is asked of the graph
            return self.scratch_foreign_inst(build, scope, names, ask, data, g, args, at);
        }
        let t = match ask.ask_ty(names, self, build, &g.owner, data, args) {
            Ok(t) => t,
            Err(()) => return TY_ERR,
        };
        if !self.routed(t) {
            if self.is_intrinsic_row(g.template) {
                self.record_intrinsic(t);
            }
            let fields = match self.table().kind(t) {
                TyKind::Struct { fields } => fields.clone(),
                _ => Vec::new(),
            };
            self.check_map_field_keys(build, &fields, at);
        }
        t
    }

    /// The generic-body check's scratch instantiation: substitute the
    /// foreign template's fields in THIS table under placeholder
    /// arguments — no ledger row, no graph ask. The scratch row's memo
    /// rides the check's own sink (`Build::scratch_insts`, keyed by the
    /// foreign generic's name — a name that is only ever asked inside
    /// one check), never `Types`.
    #[allow(clippy::too_many_arguments)]
    fn scratch_foreign_inst(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        data: IdentId,
        g: &crate::pkg::scope::ForeignGeneric,
        args: Vec<TypeId>,
        at: ModuleFileSpan,
    ) -> TypeId {
        let ty = if let Some(t) = build.scratch_inst_of(data, &args) {
            t
        } else {
            let base_name = self.table().type_at(g.template).name.clone();
            let name = format!(
                "{}<{}>",
                base_name.text,
                args.iter()
                    .map(|a| self.name(*a).to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            let TyKind::Struct { fields: template } = self.table().kind(g.template) else {
                return TY_ERR;
            };
            let template = template.clone();
            let subst: Vec<(rut_ir::Name, TypeId)> =
                g.params.iter().cloned().zip(args.iter().copied()).collect();
            let field_tys: Vec<TypeId> = template.iter().map(|f| f.ty).collect();
            let env = self.carried_subst_env(&field_tys, &subst, None);
            let fields: Vec<FieldInfo> = template
                .into_iter()
                .map(|mut f| {
                    f.ty = self.subst_template_ty(build, scope, names, ask, f.ty, &env);
                    f
                })
                .collect();
            let row_name = rut_ir::Name::new(base_name.id, name);
            let ty = self.intern_row(RutType {
                name: row_name,
                inst: Some(rut_ir::types::Inst {
                    base: g.template,
                    args: args.clone(),
                }),
                kind: TyKind::Struct { fields },
            });
            build.record_scratch_inst(data, args.clone(), ty);
            self.record_inst_data(ty, data, args.clone());
            if self.is_intrinsic_row(g.template) {
                self.record_intrinsic(ty);
            }
            if let Some(rows) = scope.foreign_generic_impls_of(data) {
                let ids = self.subst_impl_rows(build, scope, names, ask, &rows, &env);
                for &id in &ids {
                    self.record_impl(ty, id);
                }
                self.record_foreign_type_impls(ty, ids);
            }
            ty
        };
        let fields = match self.table().kind(ty) {
            TyKind::Struct { fields } => fields.clone(),
            _ => Vec::new(),
        };
        self.check_map_field_keys(build, &fields, at);
        ty
    }

    /// The owner-side local generic instantiation: lay the concrete row in
    /// THIS table. `admit` runs the key-admission diagnostic at `at` —
    /// the cold compile's own spelling admits; a unit emits the owner's
    /// row and the consumer's ask admits it at its own spelling.
    #[allow(clippy::too_many_arguments)] // the asker's context, not an API to nest
    pub(crate) fn instantiate_local(
        &mut self,
        scope: &PkgScope,
        build: &mut Build,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        data: IdentId,
        args: Vec<TypeId>,
        at: ModuleFileSpan,
        admit: bool,
    ) -> TypeId {
        let Some(decl) = scope.find_data(data).cloned() else {
            return TY_ERR;
        };
        let slot = scope.in_pkg(decl.node.map(|r| r.any()));
        if let Some(t) = self.find_inst(&slot, &args) {
            return t;
        };
        // the declaration's fields and bounds resolve in the DECL's
        // module — the filed node's own file; a call site in any other
        // module substitutes into the declaration's own scope
        let m = decl.node.file;
        let base_name = self.table().type_at(decl.ty).name.clone();
        let name = format!(
            "{}<{}>",
            decl.name.text,
            args.iter()
                .map(|a| self.name(*a).to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let row_name = rut_ir::Name::new(base_name.id, name);
        let ty = self.intern_row(RutType {
            name: row_name,
            inst: Some(rut_ir::types::Inst {
                base: decl.ty,
                args: args.clone(),
            }),
            kind: TyKind::Struct { fields: vec![] },
        });
        self.record_inst(slot, args.clone(), ty);
        self.record_inst_data(ty, data, args.clone());
        // the declaration's impl rows substitute per instantiation. The
        // declared-fill walk reads this table wholesale, so the pair must
        // exist even when no site ever crosses the boundary.
        let env = self.impl_env(
            scope.in_pkg(decl.node.map(|r| r.any())),
            &decl.generics,
            &args,
        );
        for id in self.subst_impl_rows(build, scope, names, ask, &decl.impls, &env) {
            self.record_impl(ty, id);
        }
        let env: Vec<(rut_ir::Name, TypeId)> = decl
            .generics
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        // inline bounds gate the completed substitution —
        // the cache insert above keeps a bound-triggering instantiation of
        // the same record from recursing
        self.admit_bounds(scope, build, names, ask, &decl.requires, &env, at);
        let field_nodes: Vec<FieldRef> = match decl.node.value {
            ItemRef::Struct(h) => h.get(scope.ast(m)).fields.clone(),
            _ => Vec::new(),
        };

        let mut resolved: Vec<FieldInfo> = Vec::new();
        // the key-admission deferral: a concrete `map<bad-key, V>` field
        // resolves now without diagnosing; the one report is at `at`
        // (this instantiation), never at the field declaration
        let saved_map_key = self.replace_map_key_instantiation(at);
        for f in &field_nodes {
            let FieldRef::Field(fh) = *f else {
                continue;
            };
            let fd = fh.get(scope.ast(m));
            if fd.is_static() {
                build.err(
                    scope.at(m, fh),
                    "`static` fields do not exist — there is no mutable module state; thread state explicitly or hold it in an `opaque` container the host passes back",
                );
            }
            let fty = self.resolve(build, scope, names, ask, m, fd.ty, &env, Some(ty));
            resolved.push(FieldInfo {
                name: rut_ir::Name::new(fd.name.ident, scope.spelling(m, fd.name)),
                ty: fty,
                vis: field_vis_of(fd.vis()),
                is_const: fd.is_const(),
            });
        }
        if decl.linkage == Linkage::Intrinsic {
            resolved.push(self.intrinsic_hidden_field(names));
        }
        self.restore_map_key_instantiation(saved_map_key);
        self.row_mut(ty).kind = TyKind::Struct { fields: resolved };
        // key admission at the instantiation (the template laid the
        // placeholder rows; a concrete `Bag<f64>` names the site here)
        if admit {
            let resolved_fields = match self.table().kind(ty) {
                TyKind::Struct { fields } => fields.clone(),
                _ => Vec::new(),
            };
            self.check_map_field_keys(build, &resolved_fields, at);
        }
        ty
    }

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

    /// The interface-object row's substitution half: substitute the
    /// descriptor's applied arguments structurally under `env`; if any
    /// argument changes, mint (or reuse) the descriptor for the
    /// substituted arguments and answer its object row. `None` — the
    /// pass-through — when nothing changes.
    pub(crate) fn subst_iface_obj_row(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        iface_id: u32,
        env: &std::collections::HashMap<TypeId, TypeId>,
    ) -> Option<TypeId> {
        let desc = self.ifaces().get(iface_id as usize)?.clone();
        if desc.args.is_empty() {
            return None;
        }
        let new_args: Vec<TypeId> = desc
            .args
            .iter()
            .map(|&a| self.subst_template_ty(build, scope, names, ask, a, env))
            .collect();
        if new_args == desc.args {
            return None;
        }
        // the substitution's base descriptor id — the key the
        // descriptor itself was minted under (the reverse read; L7)
        let (base, _) = self.iface_inst_key_of(iface_id)?;
        if let Some(existing) = self.find_iface_inst(base, &new_args) {
            return Some(TypeComposing::iface_obj(existing).intern(self, names));
        }
        // the base trait's own ident — the label and the signature
        // substitution read it off the descriptor
        let base_ident = desc.base;
        let id = self.ifaces().len() as u32;
        let base_label = scope
            .iface_decls_of()
            .iter()
            .find(|(n, _)| *n == base_ident)
            .map(|(_, i)| i.name.text.to_string())
            .or_else(|| {
                self.ifaces()
                    .iter()
                    .find(|f| f.base == base_ident && f.args.is_empty())
                    .map(|f| f.name.text.to_string())
            })
            .unwrap_or_default();
        let tname = format!(
            "{}<{}>",
            base_label,
            new_args
                .iter()
                .map(|a| self.name(*a).to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let row_name = rut_ir::Name::new(base_ident, tname);
        self.push_iface(IfaceDesc {
            name: row_name,
            base: base_ident,
            args: new_args.clone(),
            generics: 0,
            methods: vec![],
        });
        self.record_iface_inst(base, new_args.clone(), id);
        let mut methods = Vec::with_capacity(desc.methods.len());
        for tm in &desc.methods {
            let params = tm
                .params
                .iter()
                .map(|&p| self.subst_carried_sig(build, scope, names, ask, p, base_ident, id, env))
                .collect();
            let ret = self.subst_carried_sig(build, scope, names, ask, tm.ret, base_ident, id, env);
            methods.push(rut_ir::program::IfaceMethod {
                name: tm.name.clone(),
                params,
                ret,
                is_async: tm.is_async,
            });
        }
        self.set_iface_methods(id, methods);
        Some(TypeComposing::iface_obj(id).intern(self, names))
    }

    #[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
    pub(crate) fn subst_carried_sig(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        t: TypeId,
        base: IdentId,
        minted: u32,
        env: &std::collections::HashMap<TypeId, TypeId>,
    ) -> TypeId {
        let s = self.subst_template_ty(build, scope, names, ask, t, env);
        if let TyKind::IfaceObj { iface_id, .. } = self.table().kind(s).clone() {
            if self.iface_base(iface_id) == base {
                return TypeComposing::iface_obj(minted).intern(self, names);
            }
        }
        s
    }

    pub(crate) fn subst_template_ty(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        id: TypeId,
        env: &std::collections::HashMap<TypeId, TypeId>,
    ) -> TypeId {
        if let Some(arg) = self.subst_get(env, id) {
            return arg;
        }
        let Some(row) = self.table().try_type_at(id).cloned() else {
            return id;
        };
        if row.name.id == sym::FUTURE {
            if let Some(inst) = &row.inst {
                if inst.args.len() == 1 {
                    let a = self.subst_template_ty(build, scope, names, ask, inst.args[0], env);
                    return if a == inst.args[0] {
                        id
                    } else {
                        self.mk_future(build, scope, names, ask, a)
                    };
                }
            }
        }
        if let Some(inst) = row.inst.clone() {
            let new_args: Vec<TypeId> = inst
                .args
                .iter()
                .map(|&a| self.subst_template_ty(build, scope, names, ask, a, env))
                .collect();
            if new_args != inst.args {
                let base_id = self
                    .table()
                    .try_type_at(inst.base)
                    .map(|b| b.name.id)
                    .unwrap_or(row.name.id);
                if base_id == sym::FUTURE && new_args.len() == 1 {
                    return self.mk_future(build, scope, names, ask, new_args[0]);
                }
                if let Some(g) = scope.foreign_generics_of().get(&base_id).cloned() {
                    if g.params.len() == new_args.len() {
                        let sp = scope.files().module_file_span(ModuleId::ROOT);
                        return self.instantiate(scope, build, names, ask, base_id, new_args, sp);
                    }
                }
                if let Some(d) = scope.find_data(base_id).cloned() {
                    if !d.generics.is_empty() && d.generics.len() == new_args.len() {
                        let sp = scope.files().module_file_span(ModuleId::ROOT);
                        return self.instantiate(scope, build, names, ask, base_id, new_args, sp);
                    }
                }
            }
        }
        let rebuilt = match &row.kind {
            TyKind::Array { elem } => {
                let e = self.subst_template_ty(build, scope, names, ask, *elem, env);
                (e != *elem).then(|| TypeComposing::array(e).intern(self, names))
            }
            TyKind::Opt { elem } => {
                let e = self.subst_template_ty(build, scope, names, ask, *elem, env);
                (e != *elem).then(|| TypeComposing::opt(e).intern(self, names))
            }
            TyKind::Map { key, val } => {
                let k = self.subst_template_ty(build, scope, names, ask, *key, env);
                let v = self.subst_template_ty(build, scope, names, ask, *val, env);
                (k != *key || v != *val).then(|| TypeComposing::map(k, v).intern(self, names))
            }
            TyKind::Fn { params, ret } => {
                let ps: Vec<TypeId> = params
                    .iter()
                    .map(|&p| self.subst_template_ty(build, scope, names, ask, p, env))
                    .collect();
                let r = self.subst_template_ty(build, scope, names, ask, *ret, env);
                (ps != *params || r != *ret).then(|| TypeComposing::fn_(ps, r).intern(self, names))
            }
            TyKind::IfaceObj { iface_id, .. } => {
                self.subst_iface_obj_row(build, scope, names, ask, *iface_id, env)
            }
            TyKind::Struct { fields } if row.name.id == sym::TUPLE && !fields.is_empty() => {
                let fs: Vec<FieldInfo> = fields
                    .iter()
                    .map(|f| FieldInfo {
                        name: f.name.clone(),
                        ty: self.subst_template_ty(build, scope, names, ask, f.ty, env),
                        vis: f.vis,
                        is_const: f.is_const,
                    })
                    .collect();
                let changed = fs.iter().zip(fields.iter()).any(|(n, o)| n.ty != o.ty);
                changed
                    .then(|| TypeComposing::tuple(fs.into_iter().map(|f| f.ty)).intern(self, names))
            }
            _ => None,
        };
        rebuilt.unwrap_or(id)
    }
}
