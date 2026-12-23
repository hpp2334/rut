//! The declared-conformance tables and their reader — the type rows'
//! conformance half ([`Types`]).

use super::*;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::TyEmitter;
use rut_ir::Interner;

impl<'a> Types<'a> {
    // ---- the declared-conformance reader ----

    /// The declared interface ids a concrete type carries, in declaration
    /// order. `None` = no declaration is visible here (a carried row:
    /// the declaring package's boundary proved it); `Some([])` =
    /// visible declaration with no impls; `Some(ids)` = declared interface
    /// ids.
    pub(crate) fn impls_of(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        concrete: TypeId,
    ) -> Option<Vec<u32>> {
        if let Some(v) = self.decl_impls_cache.get(&concrete) {
            return v.clone();
        }
        let ans = self.compute_declared_impls(build, scope, names, ask, concrete);
        if let Some(ids) = &ans {
            for &id in ids {
                self.record_impl(concrete, id);
            }
        }
        self.decl_impls_cache.insert(concrete, ans.clone());
        ans
    }

    /// Does `concrete`'s declaration name `iface_id`? A carried row's
    /// own boundary proved the pair.
    pub(crate) fn declares_impl(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        concrete: TypeId,
        iface_id: u32,
    ) -> bool {
        let ans = self.impls_of(build, scope, names, ask, concrete);
        match ans {
            // a carried row has no declaration in THIS unit: admitting
            // it here would demand a fill this unit cannot build. The
            // declaring unit must box the value where its declaration
            // is visible.
            None => false,
            Some(ids) => ids.contains(&iface_id),
        }
    }

    /// The carried rows' proof, keyed by the row's canonical structure
    /// (the carried block crosses rows verbatim). `None` = nothing was
    /// declared for this carried row.
    fn carried_impl_ids(&self, concrete: TypeId) -> Option<Vec<u32>> {
        self.carried_impls
            .get(&canon(&self.types, concrete))
            .cloned()
    }

    /// A carried/used generic instantiation whose base template arrived
    /// with the used module's exports: substitute the template's impl
    /// rows by the instantiation's structural args.
    fn template_impls(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        concrete: TypeId,
    ) -> Option<Vec<u32>> {
        let row = self.types.try_type_at(concrete)?;
        let inst = row.inst.clone()?;
        let base = self
            .types
            .try_type_at(inst.base)
            .map(|b| b.name.id)
            .unwrap_or(row.name.id);
        let params = scope.foreign_generic_impl_params_of(base)?;
        let rows = scope.foreign_generic_impls_of(base)?;
        if inst.args.len() != params.len() {
            return None;
        }
        // the env keys are the carried spellings' own Param rows (Law
        // 5): the impl rows spell them
        let subst: Vec<(rut_ir::Name, TypeId)> = params
            .iter()
            .cloned()
            .zip(inst.args.iter().copied())
            .collect();
        let env = self.carried_subst_env(&rows, &subst, None);
        Some(self.subst_impl_rows(build, scope, names, ask, &rows, &env))
    }

    /// The one declaration reader behind [`Types::impls_of`].
    fn compute_declared_impls(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        concrete: TypeId,
    ) -> Option<Vec<u32>> {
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
        // a local decl's instantiation (generic rows substitute per args)
        if let Some((dname, args)) = self.inst_data.get(&concrete).cloned() {
            if let Some(d) = scope.find_data(dname).cloned() {
                let env = self.impl_env(d.node.map(|r| r.any()), &d.generics, &args);
                let out = self.subst_impl_rows(build, scope, names, ask, &d.impls, &env);
                return Some(out);
            }
            if let Some(g) = scope.foreign_generics_of().get(&dname).cloned() {
                let rows = scope.foreign_generic_impls_of(dname).unwrap_or_default();
                let subst: Vec<(rut_ir::Name, TypeId)> =
                    g.params.iter().cloned().zip(args.iter().copied()).collect();
                let env = self.carried_subst_env(&rows, &subst, None);
                return Some(self.subst_impl_rows(build, scope, names, ask, &rows, &env));
            }
        }
        // a local decl's own row (non-generic)
        if let Some((_, d)) = scope
            .datas_of()
            .iter()
            .find(|(_, d)| d.ty == concrete)
            .cloned()
        {
            return Some(self.iface_ids_of(&d.impls));
        }
        // a used type: its declaration arrived with the used module's exports
        // has no inherent members (a methodless struct with `impl Mark`)
        if scope.foreign_types_of().values().any(|&t| t == concrete)
            || self
                .foreign_inherents()
                .iter()
                .any(|ih| ih.target == concrete)
            || scope
                .foreign_generics_of()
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
        if let Some(ids) = self.template_impls(build, scope, names, ask, concrete) {
            return Some(ids);
        }
        // a carried row carries the declaring unit's declared rows
        // with the carried block; no row = no proof visible here
        if self.type_is_carried(scope, concrete) {
            return self.carried_impl_ids(concrete);
        }
        Some(Vec::new())
    }

    pub(crate) fn impl_env(
        &mut self,
        decl: InFile<AnyHandle>,
        generics: &[rut_ir::Name],
        args: &[TypeId],
    ) -> std::collections::HashMap<TypeId, TypeId> {
        self.placeholder_env(decl, generics, args)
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
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        rows: &[TypeId],
        env: &std::collections::HashMap<TypeId, TypeId>,
    ) -> Vec<u32> {
        let mut out = Vec::new();
        for &r in rows {
            let TyKind::IfaceObj { iface_id, .. } = *self.types.kind(r) else {
                continue;
            };
            let id = match self.subst_iface_obj_row(build, scope, names, ask, iface_id, env) {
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
    pub(crate) fn record_foreign_impls(&mut self, ty: TypeId, rows: &[TypeId]) {
        let ids = self.iface_ids_of(rows);
        for &id in &ids {
            self.record_impl(ty, id);
        }
        self.foreign_type_impls.insert(ty, ids.clone());
        self.decl_impls_cache.insert(ty, Some(ids));
    }

    /// The refusal text a boundary site emits when a type's
    /// declaration does not name the interface.
    pub(crate) fn impl_refusal(&self, scope: &PkgScope, concrete: TypeId, iface_id: u32) -> String {
        let tname = self.name(concrete).to_string();
        let iname = self.iface_display(scope, iface_id);
        if matches!(self.types.kind(concrete), TyKind::IfaceObj { .. }) {
            return format!(
                "an interface-typed value does not implement `{iname}` — pass a concrete value"
            );
        }
        let head_id = self.types.type_at(concrete).name.id;
        if scope.find_data(head_id).is_some() {
            return format!(
                "`{tname}` does not implement `{iname}` — add `impl {iname}` to `{tname}`'s head"
            );
        }
        if scope.foreign_generics_of().contains_key(&head_id)
            || scope.foreign_origins_of().contains_key(&head_id)
        {
            let owner = scope
                .declared_owner_of(head_id)
                .or_else(|| scope.foreign_origins_of().get(&head_id))
                .map(Spec::to_string)
                .unwrap_or_else(|| "unknown".to_string());
            return format!(
                "`{tname}` does not implement `{iname}` — its declaring package (`{owner}`) does not name `{iname}` on the type's head"
            );
        }
        if let Some((dname, _)) = self.inst_data.get(&concrete).cloned() {
            if scope.find_data(dname).is_none() {
                let owner = scope
                    .declared_owner_of(dname)
                    .map(Spec::to_string)
                    .unwrap_or_else(|| "unknown".to_string());
                return format!(
                    "`{tname}` does not implement `{iname}` — its declaring package (`{owner}`) does not name `{iname}` on the type's head"
                );
            }
        }
        if self.foreign_type_impls.contains_key(&concrete)
            || scope.foreign_types_of().values().any(|&t| t == concrete)
        {
            let owner = scope
                .foreign_origins_of()
                .get(&head_id)
                .map(Spec::to_string)
                .unwrap_or_else(|| "unknown".to_string());
            return format!(
                "`{tname}` does not implement `{iname}` — its declaring package (`{owner}`) does not name `{iname}` on the type's head"
            );
        }
        format!("`{tname}` cannot carry an `impl` list — implement `{iname}` on a wrapper struct")
    }

    /// Is `concrete` a carried row (no member surface here)?
    pub(crate) fn type_is_carried(&self, scope: &PkgScope, concrete: TypeId) -> bool {
        if let Some((dname, _)) = self.inst_data.get(&concrete) {
            if scope.find_data(*dname).is_some() || scope.foreign_generics_of().contains_key(dname)
            {
                return false;
            }
        }
        if scope.datas_of().iter().any(|(_, d)| d.ty == concrete)
            || scope.enums_of().iter().any(|(_, e)| e.ty == concrete)
        {
            return false;
        }
        if self
            .foreign_inherents()
            .iter()
            .any(|ih| ih.target == concrete)
        {
            return false;
        }
        if scope
            .foreign_generics_of()
            .values()
            .any(|g| g.template == concrete)
        {
            return false;
        }
        if scope.foreign_types_of().values().any(|&t| t == concrete) {
            return false;
        }
        if matches!(self.types.kind(concrete), TyKind::IfaceObj { .. }) {
            return false;
        }
        let head_id = self.types.type_at(concrete).name.id;
        !(scope.find_data(head_id).is_some()
            || scope.find_enum(head_id).is_some()
            || sym::primitive_ty(head_id).is_some()
            || head_id == sym::MAP)
    }
}
