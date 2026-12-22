//! The declared-conformance tables and their reader.

use super::*;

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
        let params = self.foreign_generic_impl_params.get(&base)?.clone();
        let rows = self.foreign_generic_impls.get(&base)?.clone();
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
            if let Some(g) = self.foreign_generics.get(&dname).cloned() {
                let rows = self
                    .foreign_generic_impls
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
        if self.foreign_types.values().any(|&t| t == concrete)
            || self
                .foreign_inherents
                .iter()
                .any(|ih| ih.target == concrete)
            || self
                .foreign_generics
                .values()
                .any(|g| g.template == concrete)
        {
            return Some(
                self.foreign_type_impls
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
    pub(crate) fn add_foreign_impls(&mut self, ty: TypeId, rows: &[TypeId]) {
        let ids = self.iface_ids_of(rows);
        for &id in &ids {
            self.record_type_impl(ty, id);
        }
        self.foreign_type_impls.insert(ty, ids.clone());
        self.decl_impls_cache.insert(ty, Some(ids));
    }

    /// Record a used generic template's declared impl rows (resolved per
    /// instantiation later).
    pub(crate) fn add_foreign_generic_impls(&mut self, name: IdentId, rows: &[TypeId]) {
        self.foreign_generic_impls.insert(name, rows.to_vec());
    }

    /// The same rows with the template's parameter names — registered for
    /// EVERY exported generic (even one this file never names), so a
    /// carried instantiation can substitute them structurally by its
    /// instantiation arguments.
    pub(crate) fn add_foreign_impl_template(
        &mut self,
        name: IdentId,
        params: &[rut_ir::Name],
        rows: &[TypeId],
    ) {
        self.foreign_generic_impls.insert(name, rows.to_vec());
        self.foreign_generic_impl_params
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
        if self.foreign_generics.contains_key(&head_id)
            || self.foreign_origins.contains_key(&head_id)
        {
            let owner = self
                .decl_owner
                .get(&head_id)
                .or_else(|| self.foreign_origins.get(&head_id))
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
        if self.foreign_type_impls.contains_key(&concrete)
            || self.foreign_types.values().any(|&t| t == concrete)
        {
            let owner = self
                .foreign_origins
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

    /// Is `concrete` a REQUESTER-CARRIED row (no member surface here)?
    pub(crate) fn type_is_carried(&self, concrete: TypeId) -> bool {
        if let Some((dname, _)) = self.inst_data.get(&concrete) {
            if self.find_data(*dname).is_some() || self.foreign_generics.contains_key(dname) {
                return false;
            }
        }
        if self.datas.iter().any(|(_, d)| d.ty == concrete)
            || self.enums.iter().any(|(_, e)| e.ty == concrete)
        {
            return false;
        }
        if self
            .foreign_inherents
            .iter()
            .any(|ih| ih.target == concrete)
        {
            return false;
        }
        if self
            .foreign_generics
            .iter()
            .any(|(_, g)| g.template == concrete)
        {
            return false;
        }
        if self.foreign_types.values().any(|&t| t == concrete) {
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
}
