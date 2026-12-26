//! The declared-conformance tables and their reader — the type rows'
//! conformance half ([`Types`]).

use super::*;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::TyEmitter;
use rut_ir::Interner;

impl Types {
    // ---- the declared-conformance reader ----

    /// The declared interface ids a concrete type carries, in declaration
    /// order. `None` = no declaration is visible here (a carried row:
    /// the declaring package's boundary proved it); `Some([])` =
    /// visible declaration with no impls; `Some(ids)` = declared interface
    /// ids.
    ///
    /// No memo: under the ONE table a `TypeId`-keyed memo would hand one
    /// package compile another's verdict — the same row is the owner's
    /// full list to its own compile and the crossable view to a
    /// consumer's — and the ask is substitution-shaped work, cheap at
    /// the sizes the repo compiles.
    pub(crate) fn impls_of(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        concrete: TypeId,
    ) -> Option<Vec<u32>> {
        let ans = self.compute_declared_impls(build, scope, names, ask, concrete);
        if let Some(ids) = &ans {
            for &id in ids {
                self.record_impl(concrete, id);
            }
        }
        ans
    }

    /// Does `concrete`'s declaration name `iface_id`? A row's own
    /// declaration proved the pair — wherever its owner laid it.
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
            // declaration; a `Future<T>` cell is engine machinery, no
            // declared impls either
            TyKind::Future { .. } => return Some(Vec::new()),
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
                let env = self.impl_env(scope.in_pkg(d.node.map(|r| r.any())), &d.generics, &args);
                let out = self.subst_impl_rows(build, scope, names, ask, &d.impls, &env);
                return Some(out);
            }
            // a foreign generic's instantiation: the pairs that cross
            // INTO this consumer — the template's export row crossable
            // rows, substituted per the instantiation's arguments. The
            // owner's own pairs (its full list, recorded when it laid
            // the row) are its own view; `pub(pkg)` members do not
            // cross. `inst_data` names the declaration, and the row's
            // own inst names its base — the factory's return type
            // answers here even when the consumer never spelled the
            // generic's name.
            let base = self
                .types
                .try_type_at(concrete)
                .and_then(|row| row.inst.as_ref())
                .and_then(|inst| self.types.try_type_at(inst.base))
                .map(|b| b.name.id)
                .unwrap_or(dname);
            if let (Some(params), Some(rows)) = (
                scope.foreign_generic_impl_params_of(base),
                scope.foreign_generic_impls_of(base),
            ) {
                if args.len() == params.len() {
                    let subst: Vec<(rut_ir::Name, TypeId)> =
                        params.iter().cloned().zip(args.iter().copied()).collect();
                    let env = self.carried_subst_env(&rows, &subst, None);
                    return Some(self.subst_impl_rows(build, scope, names, ask, &rows, &env));
                }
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
        // a row of another package: the pairs that cross INTO this
        // consumer — the export row's crossable list, recorded at bind
        // as the consumer's own binding (a `pub(pkg)` member's pair
        // never rides it; the owner's full table stays its own)
        let ids: Vec<u32> = scope
            .foreign_impls_of(concrete)
            .cloned()
            .unwrap_or_default();
        Some(ids)
    }

    pub(crate) fn impl_env(
        &mut self,
        decl: InPkg<AnyHandle>,
        generics: &[rut_ir::Name],
        args: &[TypeId],
    ) -> std::collections::HashMap<TypeId, TypeId> {
        self.placeholder_env(decl, generics, args)
    }

    pub(crate) fn iface_ids_of(&self, rows: &[TypeId]) -> Vec<u32> {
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
                "`{tname}` does not implement `{iname}` — add `implement {iname}` to `{tname}`'s head"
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
        // a used type: its export row arrived with the used module's
        // exports (the crossable record rides it, named or not — the
        // factory's return type included)
        if scope.foreign_impls_of(concrete).is_some()
            || self.foreign_type_impls.contains_key(&concrete)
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
        format!(
            "`{tname}` cannot carry an `implement` list — implement `{iname}` on a wrapper struct"
        )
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
        if scope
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
