//! Declared conformance and bounds: a type implements an interface only
//! by naming it on its own head. This module reads that declaration
//! (local `DataDecl.impls`, used types' mirrored rows), the inline-bound
//! admission, and the union-bound capability probe.

use super::*;

/// Where a concrete type's inherent member was found: a local decl
/// (its AST node, FILED, resolves under the struct substitution) or a
/// used struct's export row (its types arrive carried, substituted per
/// instantiation).
pub(crate) enum MemberSrc {
    Local {
        node: InFile<Handle<MethodDeclNode>>,
        env: Vec<(rut_ir::Name, TypeId)>,
        /// the decl name the member's Inst keys under (`Box` for a
        /// `Box<i64>` member)
        data: rut_ir::Name,
    },
    Extern {
        subst: Vec<(rut_ir::Name, TypeId)>,
        data: rut_ir::Name,
    },
}

impl<'a> Ctx<'a> {
    // ---- the declared-conformance reader ----

    /// The declared interface ids a concrete type carries, in declaration
    /// order. `None` = no declaration is visible here (a requester-carried
    /// mirror row: the requester's own boundary proved it); `Some([])` =
    /// visible declaration with no impls; `Some(ids)` = declared interface
    /// ids.
    pub(crate) fn declared_impls(&mut self, concrete: TypeId) -> Option<Vec<u32>> {
        if let Some(v) = self.decl_impls_cache.get(&concrete) {
            return v.clone();
        }
        let ans = self.compute_declared_impls(concrete);
        if let Some(ids) = &ans {
            for &id in ids {
                self.record_type_impl(concrete, id);
            }
        }
        self.decl_impls_cache.insert(concrete, ans.clone());
        ans
    }

    /// Does `concrete`'s declaration name `iface_id`? A requester-carried
    /// row answers `true`: its own boundary already proved the pair.
    pub(crate) fn declares_impl(&mut self, concrete: TypeId, iface_id: u32) -> bool {
        let ans = self.declared_impls(concrete);
        match ans {
            // a requester-carried row has no declaration in THIS unit:
            // admitting it here would demand a fill this unit cannot
            // build. The requester must box the value where its
            // declaration is visible.
            None => false,
            Some(ids) => ids.contains(&iface_id),
        }
    }

    /// The requester-carried rows' proof, keyed by the row's canonical
    /// structure (the seed block crosses rows verbatim). `None` = the
    /// requester declared nothing for this carried row.
    fn carried_impl_ids(&self, concrete: TypeId) -> Option<Vec<u32>> {
        self.carried_impls
            .get(&canon(&self.types, concrete))
            .cloned()
    }

    /// A carried/used generic instantiation whose base template arrived
    /// with the used module's exports: substitute the template's impl
    /// rows by the instantiation's structural args.
    fn template_impls(&mut self, concrete: TypeId) -> Option<Vec<u32>> {
        let row = self.types.try_type_at(concrete)?;
        let inst = row.inst.clone()?;
        let base = self
            .types
            .try_type_at(inst.base)
            .map(|b| b.name.id)
            .unwrap_or(row.name.id);
        let params = self.extern_generic_impl_params.get(&base)?.clone();
        let rows = self.extern_generic_impls.get(&base)?.clone();
        if inst.args.len() != params.len() {
            return None;
        }
        let env = self.placeholder_env(&params, &inst.args);
        Some(self.subst_impl_rows(&rows, &env))
    }

    /// The one declaration reader behind [`Ctx::declared_impls`].
    fn compute_declared_impls(&mut self, concrete: TypeId) -> Option<Vec<u32>> {
        match self.types.kind(concrete).clone() {
            TyKind::IfaceObj { .. } => return Some(Vec::new()),
            // a frame carries no declared impl rows — its Future
            // yield-slot fill is the extra_vtable_fills lane, never a
            // declaration
            TyKind::AsyncFrame { .. } => return Some(Vec::new()),
            TyKind::Struct { .. } => {}
            TyKind::Nil
            | TyKind::Prim(_)
            | TyKind::Str
            | TyKind::Bytes
            | TyKind::Opaque
            | TyKind::Enum { .. }
            | TyKind::Array { .. }
            | TyKind::Map { .. }
            | TyKind::Opt { .. }
            | TyKind::Fn { .. }
            | TyKind::Param { .. }
            | TyKind::Err => return Some(Vec::new()),
        }
        // a requester-carried seed row has no declaration here — the
        // requester's own boundary proved the pair
        if self.row_is_seed(concrete) {
            return self.carried_impl_ids(concrete);
        }
        // a local decl's instantiation (generic rows substitute per args)
        if let Some((dname, args)) = self.inst_data.get(&concrete).cloned() {
            if let Some(d) = self.find_data(dname).cloned() {
                let env = self.impl_env(&d.generics, &args);
                let out = self.subst_impl_rows(&d.impls, &env);
                return Some(out);
            }
            if let Some(g) = self.extern_generics.get(&dname).cloned() {
                let rows = self
                    .extern_generic_impls
                    .get(&dname)
                    .cloned()
                    .unwrap_or_default();
                let env = self.impl_env(&g.params, &args);
                return Some(self.subst_impl_rows(&rows, &env));
            }
        }
        // a local decl's own row (non-generic)
        if let Some((_, d)) = self.datas.iter().find(|(_, d)| d.ty == concrete).cloned() {
            return Some(self.iface_ids_of(&d.impls));
        }
        // a used type: its declaration arrived with the used module's exports
        // has no inherent members (a methodless struct with `impl Mark`)
        if self.extern_types.values().any(|&t| t == concrete)
            || self.extern_inherents.iter().any(|ih| ih.target == concrete)
            || self
                .extern_generics
                .values()
                .any(|g| g.template == concrete)
        {
            return Some(
                self.extern_type_impls
                    .get(&concrete)
                    .cloned()
                    .unwrap_or_default(),
            );
        }
        // a carried/used generic instantiation: its base template's rows
        // arrived with the used module's exports even when the consumer never spelled the
        // generic name (a factory return type)
        if let Some(ids) = self.template_impls(concrete) {
            return Some(ids);
        }
        // a requester-carried row carries the requester's declared rows
        // with the seed block; no row = no proof visible here
        if self.type_is_carried(concrete) {
            return self.carried_impl_ids(concrete);
        }
        Some(Vec::new())
    }

    pub(crate) fn impl_env(
        &mut self,
        generics: &[rut_ir::Name],
        args: &[TypeId],
    ) -> std::collections::HashMap<TypeId, TypeId> {
        self.placeholder_env(generics, args)
    }

    fn iface_ids_of(&self, rows: &[TypeId]) -> Vec<u32> {
        let mut out = Vec::new();
        for &r in rows {
            if let TyKind::IfaceObj { iface_id, .. } = *self.types.kind(r) {
                if !out.contains(&iface_id) {
                    out.push(iface_id);
                }
            }
        }
        out
    }

    pub(crate) fn subst_impl_rows(
        &mut self,
        rows: &[TypeId],
        env: &std::collections::HashMap<TypeId, TypeId>,
    ) -> Vec<u32> {
        let mut out = Vec::new();
        for &r in rows {
            let TyKind::IfaceObj { iface_id, .. } = *self.types.kind(r) else {
                continue;
            };
            let id = match self.subst_iface_obj_row(iface_id, env) {
                Some(t) => match *self.types.kind(t) {
                    TyKind::IfaceObj { iface_id, .. } => iface_id,
                    _ => iface_id,
                },
                None => iface_id,
            };
            if !out.contains(&id) {
                out.push(id);
            }
        }
        out
    }

    /// Record a used type's crossable declared impls (the exports binder's
    /// one door) and emit the eager pairs.
    pub(crate) fn add_extern_impls(&mut self, ty: TypeId, rows: &[TypeId]) {
        let ids = self.iface_ids_of(rows);
        for &id in &ids {
            self.record_type_impl(ty, id);
        }
        self.extern_type_impls.insert(ty, ids.clone());
        self.decl_impls_cache.insert(ty, Some(ids));
    }

    /// Record a used generic template's declared impl rows (resolved per
    /// instantiation later).
    pub(crate) fn add_extern_generic_impls(&mut self, name: IdentId, rows: &[TypeId]) {
        self.extern_generic_impls.insert(name, rows.to_vec());
    }

    /// The same rows with the template's parameter names — registered for
    /// EVERY exported generic (even one this file never names), so a
    /// carried instantiation can substitute them structurally by its
    /// instantiation arguments.
    pub(crate) fn add_extern_impl_template(
        &mut self,
        name: IdentId,
        params: &[rut_ir::Name],
        rows: &[TypeId],
    ) {
        self.extern_generic_impls.insert(name, rows.to_vec());
        self.extern_generic_impl_params
            .insert(name, params.to_vec());
    }

    /// The refusal text a boundary site emits when a type's
    /// declaration does not name the interface.
    pub(crate) fn impl_refusal(&self, concrete: TypeId, iface_id: u32) -> String {
        let tname = self.type_name(concrete).to_string();
        let iname = self.iface_display(iface_id);
        if matches!(self.types.kind(concrete), TyKind::IfaceObj { .. }) {
            return format!(
                "an interface-typed value does not implement `{iname}` — pass a concrete value"
            );
        }
        let head_id = self.types.type_at(concrete).name.id;
        if self.find_data(head_id).is_some() {
            return format!(
                "`{tname}` does not implement `{iname}` — add `impl {iname}` to `{tname}`'s head"
            );
        }
        if self.extern_generics.contains_key(&head_id) || self.extern_origins.contains_key(&head_id)
        {
            let owner = self
                .decl_owner
                .get(&head_id)
                .or_else(|| self.extern_origins.get(&head_id))
                .map(Spec::to_string)
                .unwrap_or_else(|| "unknown".to_string());
            return format!(
                "`{tname}` does not implement `{iname}` — its declaring package (`{owner}`) does not name `{iname}` on the type's head"
            );
        }
        if let Some((dname, _)) = self.inst_data.get(&concrete).cloned() {
            if self.find_data(dname).is_none() {
                let owner = self
                    .decl_owner
                    .get(&dname)
                    .map(Spec::to_string)
                    .unwrap_or_else(|| "unknown".to_string());
                return format!(
                    "`{tname}` does not implement `{iname}` — its declaring package (`{owner}`) does not name `{iname}` on the type's head"
                );
            }
        }
        if self.extern_type_impls.contains_key(&concrete)
            || self.extern_types.values().any(|&t| t == concrete)
        {
            let owner = self
                .extern_origins
                .get(&head_id)
                .map(Spec::to_string)
                .unwrap_or_else(|| "unknown".to_string());
            return format!(
                "`{tname}` does not implement `{iname}` — its declaring package (`{owner}`) does not name `{iname}` on the type's head"
            );
        }
        format!("`{tname}` cannot carry an `impl` list — implement `{iname}` on a wrapper struct")
    }

    /// Record one declared `(type × interface)` pair — the row seed the
    /// declared-fill table carries. Idempotent per pair: every
    /// collection point (the head's own clause, an instantiation's
    /// substituted rows, a used type's surface rows, a boundary read)
    /// may run twice for one pair, and the table keeps exactly one row.
    /// Two rows never record: a placeholder-arg instantiation is the
    /// TEMPLATE row (the template window's fns drop at link, so its
    /// pair would outlive its fill), and a requester-carried seed row
    /// is the mirror world's scaffolding (its proof rides the seed
    /// block for the boundary checks; the OWNER's declaration —
    /// recorded in the owner's unit — is the one truth the fill table
    /// carries).
    pub(crate) fn record_type_impl(&mut self, ty: TypeId, iface_id: u32) {
        let template_row = self
            .inst_data
            .get(&ty)
            .is_some_and(|(_, args)| args.iter().any(|&a| self.ty_is_placeholder(a)));
        let carried_row = self.row_is_seed(ty);
        if template_row || carried_row {
            return;
        }
        if !self
            .type_impls
            .iter()
            .any(|&(t, id)| t == ty && id == iface_id)
        {
            self.type_impls.push((ty, iface_id));
        }
    }

    /// The concrete type's own inherent member named `name` — the
    /// declaring decl's methods (a generic instantiation reads its
    /// struct's decl under the instantiation substitution) or a used
    /// struct's surface rows.
    pub(crate) fn find_inherent_member(
        &self,
        concrete: TypeId,
        name: IdentId,
    ) -> Option<MemberSrc> {
        // the struct substitution (a generic instantiation) and its decl
        let inst = self.inst_data.get(&concrete).cloned();
        if let Some((dname, cargs)) = &inst {
            if let Some(d) = self.find_data(*dname) {
                if let Some((_, node)) = d.methods.iter().find(|(n, _)| n.id == name) {
                    let env = d
                        .generics
                        .iter()
                        .cloned()
                        .zip(cargs.iter().cloned())
                        .collect();
                    return Some(MemberSrc::Local {
                        node: *node,
                        env,
                        data: d.name.clone(),
                    });
                }
                return None;
            }
            // a used generic struct: the surface rows carry the
            // placeholder-spelled signatures
            if let Some(g) = self.extern_generics.get(dname) {
                let data = self.types.type_at(g.template).name.clone();
                if let Some(ih) = self
                    .extern_inherents
                    .iter()
                    .find(|ih| ih.target == g.template)
                {
                    if ih.methods.iter().any(|m| m.name.id == name) {
                        let subst = g
                            .params
                            .iter()
                            .cloned()
                            .zip(cargs.iter().cloned())
                            .collect();
                        return Some(MemberSrc::Extern { subst, data });
                    }
                }
                return None;
            }
            // an unbound generic template: the factory-carried row's
            // base name still names the exported template
            if let Some(&tmpl) = self.extern_generic_templates.get(dname) {
                if let Some(ih) = self.extern_inherents.iter().find(|ih| ih.target == tmpl) {
                    let data = self
                        .types
                        .try_type_at(tmpl)
                        .map(|r| r.name.clone())
                        .unwrap_or_else(|| rut_ir::Name::new(*dname, ""));
                    if ih.methods.iter().any(|m| m.name.id == name) {
                        let params = self
                            .extern_generic_impl_params
                            .get(dname)
                            .cloned()
                            .unwrap_or_default();
                        let subst = params.iter().cloned().zip(cargs.iter().cloned()).collect();
                        return Some(MemberSrc::Extern { subst, data });
                    }
                }
                return None;
            }
        }
        if let Some((_, d)) = self.datas.iter().find(|(_, d)| d.ty == concrete).cloned() {
            if let Some((_, node)) = d.methods.iter().find(|(n, _)| n.id == name) {
                return Some(MemberSrc::Local {
                    node: *node,
                    env: vec![],
                    data: d.name.clone(),
                });
            }
            return None;
        }
        // a used plain struct: its carried rows are the surface. The
        // mirror's ledger key spells the TYPE's name (the owner's own
        // row claims under it) — never a placeholder
        if let Some(ih) = self
            .extern_inherents
            .iter()
            .find(|ih| ih.target == concrete)
        {
            if ih.methods.iter().any(|m| m.name.id == name) {
                let data = self.types.type_at(ih.target).name.clone();
                return Some(MemberSrc::Extern {
                    subst: vec![],
                    data,
                });
            }
        }
        None
    }

    /// The descriptor-derived sig type vs the member's concrete sig type:
    /// the interface's declared `Self` (this interface's object type,
    /// nested in the shape — `(?Self, ?E)`) accepts the APPLIED head
    /// (`self_ty`) or the same interface object at the leaf; everything
    /// else matches structurally (same kind, same members), recursing
    /// through `?`, arrays, records, and fn types.
    pub(crate) fn sig_leaf_matches(
        &self,
        a: TypeId,
        b: TypeId,
        iface_id: u32,
        self_ty: TypeId,
    ) -> bool {
        if a == b {
            return true;
        }
        // the interface's declared Self (this interface's object type)
        // accepts the APPLIED head (`self_ty`) or the same interface
        // object at the leaf — bridged by the row's BASE name, the same
        // carried-descriptor bridge the dispatch law uses: a carried
        // descriptor's object leaf may name a FOREIGN table's row (the
        // exporter's own base), whose id differs from this unit's
        // registered descriptor for the same interface
        let self_obj = |t: TypeId| -> bool {
            matches!(self.types.kind(t), TyKind::IfaceObj { iface_id: tid, .. }
                if *tid == iface_id || self.iface_base(*tid) == self.iface_base(iface_id))
        };
        if self_obj(a) {
            return b == self_ty || self_obj(b);
        }
        match (self.types.kind(a).clone(), self.types.kind(b).clone()) {
            (TyKind::Opt { elem: ae }, TyKind::Opt { elem: be }) => {
                self.sig_leaf_matches(ae, be, iface_id, self_ty)
            }
            (TyKind::Array { elem: ae }, TyKind::Array { elem: be }) => {
                self.sig_leaf_matches(ae, be, iface_id, self_ty)
            }
            (TyKind::Map { key: ak, val: av }, TyKind::Map { key: bk, val: bv }) => {
                self.sig_leaf_matches(ak, bk, iface_id, self_ty)
                    && self.sig_leaf_matches(av, bv, iface_id, self_ty)
            }
            (TyKind::Struct { fields: fa }, TyKind::Struct { fields: fb }) => {
                fa.len() == fb.len()
                    && fa.iter().zip(fb.iter()).all(|(x, y)| {
                        x.ty == y.ty || self.sig_leaf_matches(x.ty, y.ty, iface_id, self_ty)
                    })
            }
            (
                TyKind::Fn {
                    params: pa,
                    ret: ra,
                },
                TyKind::Fn {
                    params: pb,
                    ret: rb,
                },
            ) => {
                pa.len() == pb.len()
                    && pa
                        .iter()
                        .zip(pb.iter())
                        .all(|(x, y)| self.sig_leaf_matches(*x, *y, iface_id, self_ty))
                    && self.sig_leaf_matches(ra, rb, iface_id, self_ty)
            }
            _ => false,
        }
    }

    /// Is `concrete` a REQUESTER-CARRIED row (no member surface here)?
    pub(crate) fn type_is_carried(&self, concrete: TypeId) -> bool {
        if let Some((dname, _)) = self.inst_data.get(&concrete) {
            if self.find_data(*dname).is_some() || self.extern_generics.contains_key(dname) {
                return false;
            }
        }
        if self.datas.iter().any(|(_, d)| d.ty == concrete)
            || self.enums.iter().any(|(_, e)| e.ty == concrete)
        {
            return false;
        }
        if self.extern_inherents.iter().any(|ih| ih.target == concrete) {
            return false;
        }
        if self
            .extern_generics
            .iter()
            .any(|(_, g)| g.template == concrete)
        {
            return false;
        }
        if self.extern_types.values().any(|&t| t == concrete) {
            return false;
        }
        if matches!(self.types.kind(concrete), TyKind::IfaceObj { .. }) {
            return false;
        }
        let head_id = self.types.type_at(concrete).name.id;
        !(self.find_data(head_id).is_some()
            || self.find_enum(head_id).is_some()
            || sym::primitive_ty(head_id).is_some()
            || head_id == sym::MAP)
    }

    /// The carried type's HOME unit spec (the mirror ledger's owner
    /// anchor): recorded per carried row canonical key at the seed attach.
    pub(crate) fn carried_home(&self, concrete: TypeId) -> Option<Spec> {
        self.carried_names
            .get(&canon(&self.types, concrete))
            .cloned()
    }

    // ---- inline generic bounds (admission-only) ----

    /// Resolve one bound member — a `TyUnion` fans out; an alias expands
    /// (validated in pass 1b) before interface-vs-concrete detection.
    /// The bound node is FILED (a stored requires row's node).
    pub(crate) fn resolve_bound_members(
        &mut self,
        node: InFile<TyRef>,
        subst: &[(rut_ir::Name, TypeId)],
    ) -> Vec<BoundMember> {
        self.resolve_bound_members_in(node, subst, false)
    }

    /// The bound node's closed concrete member list — `Some([f32, f64])`
    /// for `f32 | f64` (deduped, declaration order), `None` when any
    /// member is an interface (infinitely many satisfiers). The
    /// closed-union export enumeration's question (the driver's pack
    /// pass): which instantiations of this generic fn exist?
    pub(crate) fn bound_concrete_members(&mut self, node: InFile<TyRef>) -> Option<Vec<TypeId>> {
        let mut out: Vec<TypeId> = Vec::new();
        for m in self.resolve_bound_members(node, &[]) {
            match m {
                BoundMember::Concrete(t) => {
                    if !out.contains(&t) {
                        out.push(t);
                    }
                }
                BoundMember::Trait(_) => return None,
            }
        }
        Some(out)
    }

    /// The recursive resolver. `in_union` marks members resolved THROUGH a
    /// union spelling — a `TyUnion` bound node, or a union alias in bound
    /// position. Type-union bounds:
    /// a union bound takes type NAMES only — an interface member
    /// diagnoses and drops out. An interface bound must stand alone
    /// (`K requires Enc`), where conformance is the declared fact;
    /// inside a union it would quietly turn capability
    /// resolution ("every named member has the method") into an
    /// any-member-suffices fact.
    ///
    /// ENTRY CONTRACT (law 5): the walk stands in `node`'s own file's
    /// scope when this is called — every caller enters the filed
    /// bound's file first (`admit_bounds`' callers, the closed-union
    /// enumeration). The alias arm enters the TARGET's file itself for
    /// its recursion and restores, so the contract holds through it.
    fn resolve_bound_members_in(
        &mut self,
        node: InFile<TyRef>,
        subst: &[(rut_ir::Name, TypeId)],
        in_union: bool,
    ) -> Vec<BoundMember> {
        let alias_head = match node.value {
            TyRef::Path(h) => {
                let segs = &h.get(self.ast()).segs;
                if segs.len() == 1 && segs[0].generics.is_empty() {
                    Some(segs[0].name.ident)
                } else {
                    None
                }
            }
            _ => None,
        };
        match node.value {
            TyRef::Union(h) => {
                let mut out = Vec::new();
                for e in h.get(self.ast()).elems.clone() {
                    // the union's elements are the bound's own nodes —
                    // the same file as the bound
                    out.extend(self.resolve_bound_members_in(
                        InFile::new(node.file, e),
                        subst,
                        true,
                    ));
                }
                out
            }
            TyRef::Path(_) if alias_head.is_some_and(|n| self.find_alias(n).is_some()) => {
                let name = alias_head.expect("checked");
                self.validate_alias(name);
                let idx = self.aliases.iter().position(|a| a.name.id == name).unwrap();
                match self.aliases[idx].resolved {
                    Some(AliasTarget::Union) => {
                        let target = self.aliases[idx].target;
                        // the alias's target is the ALIAS's file's node —
                        // the recursion reads it in that file's scope
                        // (validate_alias above entered and restored; the
                        // walk is back in the requiring decl's file here)
                        let saved_mod = self.cur_mod;
                        self.enter(target.file);
                        let members = self.resolve_bound_members_in(target, subst, true);
                        self.cur_mod = saved_mod;
                        members
                    }
                    _ => self.one_bound_member(node, subst, in_union),
                }
            }
            _ => self.one_bound_member(node, subst, in_union),
        }
    }

    /// One bound member at a leaf type node. An interface member is
    /// legal inside a union: `T requires JsonSerialize |
    /// JsonDeserialize` admits either capability (any-member-suffices,
    /// the union law), and each member call binds through the
    /// descriptor that declares it.
    fn one_bound_member(
        &mut self,
        node: InFile<TyRef>,
        subst: &[(rut_ir::Name, TypeId)],
        _in_union: bool,
    ) -> Vec<BoundMember> {
        let t = self.resolve_type(node.value, subst);
        vec![self.bound_member_of(t)]
    }

    fn bound_member_of(&self, t: TypeId) -> BoundMember {
        match self.types.kind(t) {
            TyKind::IfaceObj { iface_id, .. } => BoundMember::Trait(*iface_id),
            _ => BoundMember::Concrete(t),
        }
    }

    /// Does the bound node SPELL a union — a `TyUnion`, or an alias
    /// resolving to a union target? pure shape question; alias
    /// validation is the admission path's business.
    pub(crate) fn bound_is_union(&self, node: TyRef) -> bool {
        match node {
            TyRef::Union(_) => true,
            TyRef::Path(h) => {
                let segs = &h.get(self.ast()).segs;
                if segs.len() == 1 && segs[0].generics.is_empty() {
                    self.find_alias(segs[0].name.ident)
                        .is_some_and(|a| matches!(a.resolved, Some(AliasTarget::Union)))
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    /// The capability probe behind union bounds (native-fastpath
    /// phase 1): does `ty` provide `name` as a method?
    /// Surfaces scanned: the str/bytes members, primitive impls,
    /// the declaring decls' inherent methods, and used structs' carried
    /// rows. Arity/signature stay the
    /// call's business: this answers "a member can be called this way".
    pub(crate) fn member_has_method(&self, ty: TypeId, name: IdentId) -> bool {
        match self.types.kind(ty) {
            TyKind::Str => {
                matches!(
                    name,
                    sym::LEN | sym::SLICE | sym::CODE_AT | sym::STARTS_WITH
                )
            }
            TyKind::Bytes => matches!(name, sym::LEN | sym::SLICE),
            TyKind::Prim(_) => self.builtin_impl(name, ty).is_some(),
            TyKind::Struct { .. } => {
                // inherent: the declaring struct's methods — or a
                // used struct's export rows (the linkable-structs phase)
                let inherent = match self.inst_data.get(&ty).cloned() {
                    Some((dname, _)) => self
                        .find_data(dname)
                        .is_some_and(|d| d.methods.iter().any(|(n, _)| n.id == name)),
                    None => self
                        .datas
                        .iter()
                        .find(|(_, d)| {
                            matches!(self.types.kind(d.ty), TyKind::Struct { .. }) && d.ty == ty
                        })
                        .is_some_and(|(_, d)| d.methods.iter().any(|(n, _)| n.id == name)),
                };
                inherent || self.has_extern_method(ty, name)
            }
            TyKind::Enum { .. } => false,
            _ => false,
        }
    }

    /// Gate a completed substitution against the item's inline bounds:
    /// the concrete type must match ANY union member — a concrete member
    /// by `TypeId` equality, an interface member by its DECLARED
    /// conformance. Interface-typed instantiations match nothing.
    /// Admission-only: no IR, no dispatch change.
    pub(crate) fn admit_bounds(
        &mut self,
        bounds: &[(rut_ir::Name, InFile<TyRef>)],
        subst: &[(rut_ir::Name, TypeId)],
        sp: ModuleFileSpan,
    ) {
        if bounds.is_empty() {
            return;
        }
        for (g, bnode) in bounds {
            let Some(&concrete) = subst.iter().find(|(n, _)| n.id == g.id).map(|(_, t)| t) else {
                continue; // the generic was never substituted — earlier errors
            };
            // the TEMPLATE law: a `#<param>` placeholder instantiation
            // (a generic wrapper's own field laying out its struct
            // template) defers admission — the real argument's check
            // fires at the CONSUMER's instantiation, where the
            // placeholder is spelled
            if self.ty_is_placeholder(concrete) {
                continue;
            }
            // the quiet-audit law: a poison binder carries no member
            // set — admission defers forever (its cause is already on
            // the diag list). Today the poison row's surface answers
            // Carried and the check early-outs; this guard makes the
            // quietness the LAW, not an emergent surface shape — a
            // `member_surface` change must never resurrect a false
            // "`<err>` does not satisfy the bound".
            if self.ty_is_err(concrete) {
                continue;
            }
            let members = self.resolve_bound_members(*bnode, subst);
            if members.is_empty() {
                continue; // unresolvable bound — already diagnosed
            }
            let satisfiable = !matches!(self.types.kind(concrete), TyKind::IfaceObj { .. });
            let ok = satisfiable
                && members.iter().any(|m| match *m {
                    BoundMember::Trait(tid) => self.declares_impl(concrete, tid),
                    BoundMember::Concrete(t) => t == concrete,
                });
            if !ok {
                // the single-interface bound names the declaration fix;
                // unions keep the bound-matching wording
                let msg = match members.as_slice() {
                    [BoundMember::Trait(tid)] => {
                        let tname = self.iface_display(*tid);
                        let ty = self.type_name(concrete).to_string();
                        format!("`{ty}` does not implement `{tname}`")
                    }
                    _ => format!(
                        "`{}` does not satisfy `{}` requires `{}` — no matching type in the bound",
                        self.type_name(concrete),
                        g.text,
                        bound_ty_str(self, bnode.value),
                    ),
                };
                self.err(sp, msg);
            }
        }
    }
}
