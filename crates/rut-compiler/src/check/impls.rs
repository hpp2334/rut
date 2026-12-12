//! Declared conformance and bounds: a type implements an interface only
//! by naming it on its own head. This module reads that declaration
//! (local `DataDecl.impls`, used types' mirrored rows), the inline-bound
//! admission, and the union-bound capability probe.

use super::*;

/// What this unit can see of a type's member surface (the
/// member-visibility law's three answers).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SurfaceKind {
    /// the declaring decl or a used struct's carried rows
    Visible,
    /// a bare carried row (a requester's seed-block type in an
    /// owner-anchored mirror body) — no surface; the requester's own
    /// boundary proved conformance
    Carried,
    /// this unit's own (or a boot) type with no surface — a real miss
    Own,
}

/// Where a concrete type's inherent member was found: a local decl
/// (its AST node resolves under the struct substitution) or a used
/// struct's export row (its types arrive carried, substituted per
/// instantiation).
pub(crate) enum MemberSrc {
    Local {
        node: Handle<MethodDeclNode>,
        env: Vec<(IdentId, TypeId)>,
        /// the decl name the member's Inst keys under (`Box` for a
        /// `Box<i64>` member)
        data: IdentId,
    },
    Extern {
        subst: Vec<(IdentId, TypeId)>,
        data: IdentId,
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

    /// The requester-carried rows' proof, keyed by the type's name text
    /// (the seed block crosses names, not local ids). `None` = the
    /// requester declared nothing for this carried row.
    fn carried_impl_ids(&self, concrete: TypeId) -> Option<Vec<u32>> {
        let name = self.types.type_at(concrete).name;
        self.carried_impls.get(self.interner.name(name)).cloned()
    }

    /// A carried/used generic instantiation whose base template arrived
    /// with the used module's exports: substitute the template's impl
    /// rows by the name text
    /// (`Holder<i32>` → `Holder` + `i32`). This is the path a factory
    /// return type takes when the consumer never spells the generic name.
    fn template_impls_by_text(&mut self, concrete: TypeId) -> Option<Vec<u32>> {
        let text = self.type_name(concrete).to_string();
        let (base_text, rest) = text.split_once('<')?;
        let rest = rest.strip_suffix('>')?;
        let base = self.interner.lookup(base_text)?;
        let params = self.extern_generic_impl_params.get(&base)?.clone();
        let rows = self.extern_generic_impls.get(&base)?.clone();
        let arg_texts = crate::check::collect::split_top_commas(rest);
        if arg_texts.len() != params.len() {
            return None;
        }
        let args: Vec<TypeId> = arg_texts
            .iter()
            .map(|t| self.type_from_text(t))
            .collect::<Option<Vec<_>>>()?;
        let env: std::collections::HashMap<String, TypeId> = params
            .iter()
            .zip(args.iter())
            .map(|(p, a)| (format!("#{}", self.name(*p)), *a))
            .collect();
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
            | TyKind::Err => return Some(Vec::new()),
        }
        // a requester-carried seed row has no declaration here — the
        // requester's own boundary proved the pair
        let dense = self.types.dense(concrete);
        if self
            .carried_dense
            .iter()
            .any(|(start, len)| dense >= *start && dense < start + len)
        {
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
                let env: std::collections::HashMap<String, TypeId> = g
                    .params
                    .iter()
                    .zip(args.iter())
                    .map(|(p, a)| (format!("#{}", self.name(*p)), *a))
                    .collect();
                return Some(self.subst_impl_rows(&rows, &env));
            }
            // a mirrored instantiation row may name the declaration by a
            // DIFFERENT interner id (a seed/request row): match by text
            let dtext = self.name(dname).to_string();
            if let Some(d) = self
                .datas
                .iter()
                .find(|(n, _)| self.name(*n) == dtext)
                .map(|(_, d)| d.clone())
            {
                let env = self.impl_env(&d.generics, &args);
                return Some(self.subst_impl_rows(&d.impls, &env));
            }
            let ext = self
                .extern_generics
                .iter()
                .find(|(n, _)| self.name(**n) == dtext)
                .map(|(n, g)| {
                    (
                        g.clone(),
                        self.extern_generic_impls
                            .get(n)
                            .cloned()
                            .unwrap_or_default(),
                    )
                });
            if let Some((g, rows)) = ext {
                let env: std::collections::HashMap<String, TypeId> = g
                    .params
                    .iter()
                    .zip(args.iter())
                    .map(|(p, a)| (format!("#{}", self.name(*p)), *a))
                    .collect();
                return Some(self.subst_impl_rows(&rows, &env));
            }
        }
        // a local decl's own row (non-generic)
        if let Some((_, d)) = self
            .datas
            .iter()
            .find(|(_, d)| self.types.dense(d.ty) == self.types.dense(concrete))
            .cloned()
        {
            return Some(self.iface_ids_of(&d.impls));
        }
        // a used type: its declaration arrived with the used module's exports
        // has no inherent members (a methodless struct with `impl Mark`)
        if self
            .extern_types
            .values()
            .any(|&t| self.types.dense(t) == self.types.dense(concrete))
            || self
                .extern_inherents
                .iter()
                .any(|ih| self.types.dense(ih.target) == self.types.dense(concrete))
            || self
                .extern_generics
                .values()
                .any(|g| self.types.dense(g.template) == self.types.dense(concrete))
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
        if let Some(ids) = self.template_impls_by_text(concrete) {
            return Some(ids);
        }
        // a requester-carried row carries the requester's declared rows
        // with the seed block; no row = no proof visible here
        if self.member_surface(concrete) == SurfaceKind::Carried {
            return self.carried_impl_ids(concrete);
        }
        Some(Vec::new())
    }

    pub(crate) fn impl_env(
        &self,
        generics: &[IdentId],
        args: &[TypeId],
    ) -> std::collections::HashMap<String, TypeId> {
        generics
            .iter()
            .zip(args.iter())
            .map(|(p, a)| (format!("#{}", self.name(*p)), *a))
            .collect()
    }

    fn iface_ids_of(&self, rows: &[TypeId]) -> Vec<u32> {
        let mut out = Vec::new();
        for &r in rows {
            if let TyKind::IfaceObj { iface_id } = *self.types.kind(r) {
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
        env: &std::collections::HashMap<String, TypeId>,
    ) -> Vec<u32> {
        let mut out = Vec::new();
        for &r in rows {
            let TyKind::IfaceObj { iface_id } = *self.types.kind(r) else {
                continue;
            };
            let text = self
                .interner
                .name(self.ifaces[iface_id as usize].name)
                .to_string();
            let id = match self.subst_iface_obj_row(iface_id, &text, env) {
                Some(t) => match *self.types.kind(t) {
                    TyKind::IfaceObj { iface_id } => iface_id,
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
    pub fn add_extern_impls(&mut self, ty: TypeId, rows: &[TypeId]) {
        let ids = self.iface_ids_of(rows);
        for &id in &ids {
            self.record_type_impl(ty, id);
        }
        self.extern_type_impls.insert(ty, ids.clone());
        self.decl_impls_cache.insert(ty, Some(ids));
    }

    /// Record a used generic template's declared impl rows (resolved per
    /// instantiation later).
    pub fn add_extern_generic_impls(&mut self, name: IdentId, rows: &[TypeId]) {
        self.extern_generic_impls.insert(name, rows.to_vec());
    }

    /// The same rows with the template's parameter names — registered for
    /// EVERY exported generic (even one this file never names), so a
    /// carried instantiation can substitute them by its name text.
    pub fn add_extern_impl_template(&mut self, name: IdentId, params: &[IdentId], rows: &[TypeId]) {
        self.extern_generic_impls.insert(name, rows.to_vec());
        self.extern_generic_impl_params
            .insert(name, params.to_vec());
    }

    /// The refusal text a boundary site emits when a type's
    /// declaration does not name the interface.
    pub(crate) fn impl_refusal(&self, concrete: TypeId, iface_id: u32) -> String {
        let tname = self.type_name(concrete).to_string();
        let iname = self.iface_base_name(iface_id);
        if matches!(self.types.kind(concrete), TyKind::IfaceObj { .. }) {
            return format!(
                "an interface-typed value does not implement `{iname}` — pass a concrete value"
            );
        }
        let name = self.types.type_at(concrete).name;
        let text = self.interner.name(name).to_string();
        let head = text.split('<').next().unwrap_or(&text);
        if let Some(hid) = self.interner.lookup(head) {
            if self.find_data(hid).is_some() {
                return format!(
                    "`{tname}` does not implement `{iname}` — add `impl {iname}` to `{tname}`'s head"
                );
            }
            if self.extern_generics.contains_key(&hid) || self.extern_origins.contains_key(&hid) {
                let owner = self
                    .decl_owner
                    .get(&hid)
                    .cloned()
                    .or_else(|| self.extern_origins.get(&hid).cloned())
                    .unwrap_or_else(|| "unknown".to_string());
                return format!(
                    "`{tname}` does not implement `{iname}` — its declaring package (`{owner}`) does not name `{iname}` on the type's head"
                );
            }
        }
        if let Some((dname, _)) = self.inst_data.get(&concrete).cloned() {
            if self.find_data(dname).is_none() {
                let owner = self
                    .decl_owner
                    .get(&dname)
                    .cloned()
                    .unwrap_or_else(|| "unknown".to_string());
                return format!(
                    "`{tname}` does not implement `{iname}` — its declaring package (`{owner}`) does not name `{iname}` on the type's head"
                );
            }
        }
        if self.extern_type_impls.contains_key(&concrete)
            || self
                .extern_types
                .values()
                .any(|&t| self.types.dense(t) == self.types.dense(concrete))
        {
            let name = self.types.type_at(concrete).name;
            let text = self.interner.name(name).to_string();
            let head = text.split('<').next().unwrap_or(&text);
            let owner = self
                .interner
                .lookup(head)
                .and_then(|hid| self.extern_origins.get(&hid).cloned())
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
        let dense = self.types.dense(ty);
        let carried_row = self
            .carried_dense
            .iter()
            .any(|(start, len)| dense >= *start && dense < start + len);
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

    /// What this unit can SEE of `concrete`'s member surface: the
    /// declaring decl or a used struct's rows (`Visible`), a type this
    /// unit carries as a bare row with no surface at all (`Carried` —
    /// a requester's seed-block row in an owner-anchored mirror body).
    pub(crate) fn member_surface(&self, concrete: TypeId) -> SurfaceKind {
        if let Some((dname, _)) = self.inst_data.get(&concrete).cloned() {
            if self.find_data(dname).is_some() || self.extern_generics.contains_key(&dname) {
                return SurfaceKind::Visible;
            }
        }
        if self
            .datas
            .iter()
            .any(|(_, d)| self.types.dense(d.ty) == self.types.dense(concrete))
            || self
                .enums
                .iter()
                .any(|(_, e)| self.types.dense(e.ty) == self.types.dense(concrete))
        {
            return SurfaceKind::Visible;
        }
        if self.extern_inherents.iter().any(|ih| ih.target == concrete) {
            return SurfaceKind::Visible;
        }
        if self
            .extern_generics
            .iter()
            .any(|(_, g)| g.template == concrete)
        {
            return SurfaceKind::Visible;
        }
        // a used type is a visible declaration even when its inherent
        // surface is empty (a methodless struct with `impl Mark` must not
        // read as a requester-carried row)
        if self
            .extern_types
            .values()
            .any(|&t| self.types.dense(t) == self.types.dense(concrete))
        {
            return SurfaceKind::Visible;
        }
        // a head-local instantiation whose LOCAL mint carries the members:
        // the local decl's own methods answer (the inst_data entry may sit
        // on the locally minted twin of this carried row)
        {
            let name = self.types.type_at(concrete).name;
            let text = self.interner.name(name);
            if let Some((head, args_text)) = text.split_once('<') {
                if let Some(hid) = self.interner.lookup(head) {
                    if let Some(d) = self.find_data(hid) {
                        if !d.generics.is_empty() && args_text.ends_with('>') {
                            return SurfaceKind::Visible;
                        }
                    }
                }
            }
        }
        // an interface OBJECT row is never Carried: the box is not a
        // requester's seed row, it is this unit's own spelling of an
        // interface-typed value, and an interface object declares no
        // impls of its own. The origin-aware widening re-binds through
        // the value's carried origin where a declaration exists.
        if matches!(self.types.kind(concrete), TyKind::IfaceObj { .. }) {
            return SurfaceKind::Own;
        }
        // no surface here. The HEAD law decides: a row whose head names
        // a type this unit declares is the unit's OWN instantiation —
        // the real body compiles here (owner-anchored;
        // `ensure_local_inst_row` registers the row on the call path).
        // A foreign-headed row (a requester's type in an owner-anchored
        // mirror body) is CARRIED — its member set was proved at the
        // requester's own boundary.
        let name = self.types.type_at(concrete).name;
        let text = self.interner.name(name);
        let head = text.split('<').next().unwrap_or(text);
        if let Some(hid) = self.interner.lookup(head) {
            if self.find_data(hid).is_some()
                || self.find_enum(hid).is_some()
                || sym::primitive_ty(hid).is_some()
                || hid == sym::MAP
            {
                return SurfaceKind::Own;
            }
        }
        SurfaceKind::Carried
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
                if let Some((_, node)) = d.methods.iter().find(|(n, _)| *n == name) {
                    let env = d
                        .generics
                        .iter()
                        .cloned()
                        .zip(cargs.iter().cloned())
                        .collect();
                    return Some(MemberSrc::Local {
                        node: *node,
                        env,
                        data: *dname,
                    });
                }
                return None;
            }
            // a used generic struct: the surface rows carry the
            // placeholder-spelled signatures
            if let Some(g) = self.extern_generics.get(dname) {
                if let Some(ih) = self
                    .extern_inherents
                    .iter()
                    .find(|ih| ih.target == g.template)
                {
                    if ih.methods.iter().any(|m| m.name == name) {
                        let subst = g
                            .params
                            .iter()
                            .cloned()
                            .zip(cargs.iter().cloned())
                            .collect();
                        return Some(MemberSrc::Extern {
                            subst,
                            data: *dname,
                        });
                    }
                }
                return None;
            }
            // an unbound generic template: the factory-carried row's
            // base name still names the exported template
            if let Some(&tmpl) = self.extern_generic_templates.get(dname) {
                if let Some(ih) = self.extern_inherents.iter().find(|ih| ih.target == tmpl) {
                    if ih.methods.iter().any(|m| m.name == name) {
                        let params = self
                            .extern_generic_impl_params
                            .get(dname)
                            .cloned()
                            .unwrap_or_default();
                        let subst = params.iter().cloned().zip(cargs.iter().cloned()).collect();
                        return Some(MemberSrc::Extern {
                            subst,
                            data: *dname,
                        });
                    }
                }
                return None;
            }
        }
        if let Some((dname, d)) = self
            .datas
            .iter()
            .find(|(_, d)| self.types.dense(d.ty) == self.types.dense(concrete))
            .cloned()
        {
            if let Some((_, node)) = d.methods.iter().find(|(n, _)| *n == name) {
                return Some(MemberSrc::Local {
                    node: *node,
                    env: vec![],
                    data: dname,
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
            if ih.methods.iter().any(|m| m.name == name) {
                let data = self.types.type_at(ih.target).name;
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
            matches!(self.types.kind(t), TyKind::IfaceObj { iface_id: tid }
                if *tid == iface_id || self.iface_base_name(*tid) == self.iface_base_name(iface_id))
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
        self.member_surface(concrete) == SurfaceKind::Carried
    }

    /// The carried type's HOME unit spec (the mirror ledger's owner
    /// anchor): recorded per carried row name at the seed attach.
    pub(crate) fn carried_home(&self, concrete: TypeId) -> Option<String> {
        let name = self.types.type_at(concrete).name;
        self.carried_names.get(self.interner.name(name)).cloned()
    }

    /// The interface row's BASE name text: the row itself for a
    /// declaration, the spelled instantiation's head (`Readable<#T>` →
    /// `Readable`) for a per-argument-list descriptor row.
    pub fn iface_base_name(&self, iface_id: u32) -> String {
        let row = self.iface_by_id(iface_id);
        let text = self.interner.name(row.name);
        text.split('<').next().unwrap_or(text).to_string()
    }

    // ---- inline generic bounds (admission-only) ----

    /// Resolve one bound member — a `TyUnion` fans out; an alias expands
    /// (validated in pass 1b) before interface-vs-concrete detection.
    pub(crate) fn resolve_bound_members(
        &mut self,
        node: TyRef,
        subst: &[(IdentId, TypeId)],
    ) -> Vec<BoundMember> {
        self.resolve_bound_members_in(node, subst, false)
    }

    /// The bound node's closed concrete member list — `Some([f32, f64])`
    /// for `f32 | f64` (deduped, declaration order), `None` when any
    /// member is an interface (infinitely many satisfiers). The
    /// closed-union export enumeration's question (the driver's pack
    /// pass): which instantiations of this generic fn exist?
    pub fn bound_concrete_members(&mut self, node: TyRef) -> Option<Vec<TypeId>> {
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
    fn resolve_bound_members_in(
        &mut self,
        node: TyRef,
        subst: &[(IdentId, TypeId)],
        in_union: bool,
    ) -> Vec<BoundMember> {
        let alias_head = match node {
            TyRef::Path(h) => {
                let segs = &h.get(self.ast).segs;
                if segs.len() == 1 && segs[0].generics.is_empty() {
                    Some(segs[0].name.ident)
                } else {
                    None
                }
            }
            _ => None,
        };
        match node {
            TyRef::Union(h) => {
                let mut out = Vec::new();
                for e in h.get(self.ast).elems.clone() {
                    out.extend(self.resolve_bound_members_in(e, subst, true));
                }
                out
            }
            TyRef::Path(_) if alias_head.is_some_and(|n| self.find_alias(n).is_some()) => {
                let name = alias_head.expect("checked");
                self.validate_alias(name);
                let idx = self.aliases.iter().position(|a| a.name == name).unwrap();
                match self.aliases[idx].resolved {
                    Some(AliasTarget::Union) => {
                        let target = self.aliases[idx].target;
                        self.resolve_bound_members_in(target, subst, true)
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
        node: TyRef,
        subst: &[(IdentId, TypeId)],
        _in_union: bool,
    ) -> Vec<BoundMember> {
        let t = self.resolve_type(node, subst);
        vec![self.bound_member_of(t)]
    }

    fn bound_member_of(&self, t: TypeId) -> BoundMember {
        match self.types.kind(t) {
            TyKind::IfaceObj { iface_id } => BoundMember::Trait(*iface_id),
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
                let segs = &h.get(self.ast).segs;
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
                        .is_some_and(|d| d.methods.iter().any(|(n, _)| *n == name)),
                    None => self
                        .datas
                        .iter()
                        .find(|(_, d)| {
                            matches!(self.types.kind(d.ty), TyKind::Struct { .. })
                                && self.types.dense(d.ty) == self.types.dense(ty)
                        })
                        .is_some_and(|(_, d)| d.methods.iter().any(|(n, _)| *n == name)),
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
        bounds: &[(IdentId, TyRef)],
        subst: &[(IdentId, TypeId)],
        sp: Span,
    ) {
        if bounds.is_empty() {
            return;
        }
        for (g, bnode) in bounds {
            let Some(&concrete) = subst.iter().find(|(n, _)| n == g).map(|(_, t)| t) else {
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
                        let tname = self.iface_base_name(*tid);
                        let ty = self.type_name(concrete).to_string();
                        format!("`{ty}` does not implement `{tname}`")
                    }
                    _ => format!(
                        "`{}` does not satisfy `{}` requires `{}` — no matching type in the bound",
                        self.type_name(concrete),
                        self.name(*g),
                        bound_ty_str(self, *bnode),
                    ),
                };
                self.err(sp, msg);
            }
        }
    }
}
