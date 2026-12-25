//! Inline generic bounds: the `requires` members' admission-only resolution.

use super::*;
use crate::filed::InFile;
use crate::pkg::scope::AliasTarget;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::{TyEmitter, Types};
use rut_ir::Interner;

/// Where a concrete type's inherent member was found: a local decl
/// (its AST node, FILED, resolves under the struct substitution) or a
/// imported struct's export row (its types arrive carried, substituted per
/// instantiation).
pub(crate) enum MemberSrc {
    Local {
        node: InFile<Handle<MethodDeclNode>>,
        env: Vec<(rut_ir::Name, TypeId)>,
        /// the decl name the member's Inst keys under (`Box` for a
        /// `Box<i64>` member)
        data: rut_ir::Name,
    },
    Foreign {
        subst: Vec<(rut_ir::Name, TypeId)>,
        data: rut_ir::Name,
    },
}

/// One `requires` member: a concrete type (exact `TypeId`
/// equality) or an interface (its declared conformance).
#[derive(Clone, Copy, Debug)]
pub(crate) enum BoundMember {
    Concrete(TypeId),
    Trait(u32),
}

impl Types {
    /// The concrete type's own inherent member named `name` — the
    /// declaring decl's methods (a generic instantiation reads its
    /// struct's decl under the instantiation substitution) or a used
    /// struct's surface rows.
    pub(crate) fn find_inherent_member(
        &self,
        scope: &PkgScope,
        concrete: TypeId,
        name: IdentId,
    ) -> Option<MemberSrc> {
        // the struct substitution (a generic instantiation) and its decl
        let inst = self.inst_data().get(&concrete).cloned();
        if let Some((dname, cargs)) = &inst {
            if let Some(d) = scope.find_data(*dname) {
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
            // an imported generic struct: the surface rows carry the
            // placeholder-spelled signatures
            if let Some(g) = scope.foreign_generics_of().get(dname) {
                let data = self.table().type_at(g.template).name.clone();
                if let Some(ih) = scope
                    .foreign_inherents()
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
                        return Some(MemberSrc::Foreign { subst, data });
                    }
                }
                return None;
            }
            // an unbound generic template: the factory-carried row's
            // base name still names the exported template
            if let Some(tmpl) = scope.foreign_generic_template(*dname) {
                if let Some(ih) = scope
                    .foreign_inherents()
                    .iter()
                    .find(|ih| ih.target == tmpl)
                {
                    let data = self
                        .table()
                        .try_type_at(tmpl)
                        .map(|r| r.name.clone())
                        .unwrap_or_else(|| rut_ir::Name::new(*dname, ""));
                    if ih.methods.iter().any(|m| m.name.id == name) {
                        let params = scope
                            .foreign_generic_impl_params_of(*dname)
                            .unwrap_or_default();
                        let subst = params.iter().cloned().zip(cargs.iter().cloned()).collect();
                        return Some(MemberSrc::Foreign { subst, data });
                    }
                }
                return None;
            }
        }
        if let Some((_, d)) = scope
            .datas_of()
            .iter()
            .find(|(_, d)| d.ty == concrete)
            .cloned()
        {
            if let Some((_, node)) = d.methods.iter().find(|(n, _)| n.id == name) {
                return Some(MemberSrc::Local {
                    node: *node,
                    env: vec![],
                    data: d.name.clone(),
                });
            }
            return None;
        }
        // an imported plain struct: its carried rows are the surface. The
        // mirror's ledger key spells the TYPE's name (the owner's own
        // row claims under it) — never a placeholder
        if let Some(ih) = scope
            .foreign_inherents()
            .iter()
            .find(|ih| ih.target == concrete)
        {
            if ih.methods.iter().any(|m| m.name.id == name) {
                let data = self.table().type_at(ih.target).name.clone();
                return Some(MemberSrc::Foreign {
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
            matches!(self.table().kind(t), TyKind::IfaceObj { iface_id: tid, .. }
                if *tid == iface_id || self.iface_base(*tid) == self.iface_base(iface_id))
        };
        if self_obj(a) {
            return b == self_ty || self_obj(b);
        }
        match (self.table().kind(a).clone(), self.table().kind(b).clone()) {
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

    // ---- inline generic bounds (admission-only) ----

    /// Resolve one bound member — a `TyUnion` fans out; an alias expands
    /// (validated in pass 1b) before interface-vs-concrete detection.
    /// The bound node is FILED (a stored requires row's node) — the file
    /// is a parameter the node itself carries.
    pub(crate) fn resolve_bound_members(
        &mut self,
        scope: &PkgScope,
        build: &mut Build,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        node: InFile<TyRef>,
        subst: &[(rut_ir::Name, TypeId)],
    ) -> Vec<BoundMember> {
        self.resolve_bound_members_in(scope, build, names, ask, node, subst, false)
    }

    /// The bound node's closed concrete member list — `Some([f32, f64])`
    /// for `f32 | f64` (deduped, declaration order), `None` when any
    /// member is an interface (infinitely many satisfiers). The
    /// closed-union export enumeration's question (the driver's pack
    /// pass): which instantiations of this generic function exist?
    pub(crate) fn bound_concrete_members(
        &mut self,
        scope: &PkgScope,
        build: &mut Build,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        node: InFile<TyRef>,
    ) -> Option<Vec<TypeId>> {
        let mut out: Vec<TypeId> = Vec::new();
        for m in self.resolve_bound_members(scope, build, names, ask, node, &[]) {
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

    /// ENTRY CONTRACT: the bound node is FILED — its own file is the
    /// module the recursion resolves in (`node.file`); no caller
    /// enters anything. The alias arm recurses into the TARGET's file
    /// (the alias's filed target carries its own).
    #[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
    fn resolve_bound_members_in(
        &mut self,
        scope: &PkgScope,
        build: &mut Build,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        node: InFile<TyRef>,
        subst: &[(rut_ir::Name, TypeId)],
        in_union: bool,
    ) -> Vec<BoundMember> {
        let alias_head = match node.value {
            TyRef::Path(h) => {
                let segs = &h.get(scope.ast(node.file)).segs;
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
                for e in h.get(scope.ast(node.file)).elems.clone() {
                    // the union's elements are the bound's own nodes —
                    // the same file as the bound
                    out.extend(self.resolve_bound_members_in(
                        scope,
                        build,
                        names,
                        ask,
                        InFile::new(node.file, e),
                        subst,
                        true,
                    ));
                }
                out
            }
            TyRef::Path(_) if alias_head.is_some_and(|n| scope.find_alias(n).is_some()) => {
                let name = alias_head.expect("checked");
                self.validate_alias(build, scope, names, ask, name);
                let idx = scope
                    .aliases_of()
                    .iter()
                    .position(|a| a.name.id == name)
                    .unwrap();
                match scope.alias_verdict(name) {
                    Some(AliasTarget::Union) => {
                        let target = scope.aliases_of()[idx].target;
                        // the alias's target is the ALIAS's file's node —
                        // the recursion reads it in that file
                        self.resolve_bound_members_in(scope, build, names, ask, target, subst, true)
                    }
                    _ => self.one_bound_member(scope, build, names, ask, node, subst, in_union),
                }
            }
            _ => self.one_bound_member(scope, build, names, ask, node, subst, in_union),
        }
    }

    /// One bound member at a leaf type node. An interface member is
    /// legal inside a union: `T requires JsonSerialize |
    /// JsonDeserialize` admits either capability (any-member-suffices,
    /// the union law), and each member call binds through the
    /// descriptor that declares it.
    #[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
    fn one_bound_member(
        &mut self,
        scope: &PkgScope,
        build: &mut Build,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        node: InFile<TyRef>,
        subst: &[(rut_ir::Name, TypeId)],
        _in_union: bool,
    ) -> Vec<BoundMember> {
        let t =
            self.resolve_sig_ty_deep(build, scope, names, ask, node.file, node.value, subst, None);
        vec![self.bound_member_of(t)]
    }

    fn bound_member_of(&self, t: TypeId) -> BoundMember {
        match self.table().kind(t) {
            TyKind::IfaceObj { iface_id, .. } => BoundMember::Trait(*iface_id),
            _ => BoundMember::Concrete(t),
        }
    }

    /// Does the bound node SPELL a union — a `TyUnion`, or an alias
    /// resolving to a union target? pure shape question; alias
    /// validation is the admission path's business.
    pub(crate) fn bound_is_union(&self, scope: &PkgScope, m: ModuleId, node: TyRef) -> bool {
        match node {
            TyRef::Union(_) => true,
            TyRef::Path(h) => {
                let segs = &h.get(scope.ast(m)).segs;
                if segs.len() == 1 && segs[0].generics.is_empty() {
                    scope.find_alias(segs[0].name.ident).is_some_and(|a| {
                        matches!(scope.alias_verdict(a.name.id), Some(AliasTarget::Union))
                    })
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
    /// the declaring decls' inherent methods, and imported structs' carried
    /// rows. Arity/signature stay the
    /// call's business: this answers "a member can be called this way".
    pub(crate) fn member_has_method(&self, scope: &PkgScope, ty: TypeId, name: IdentId) -> bool {
        match self.table().kind(ty) {
            TyKind::Str => {
                matches!(
                    name,
                    sym::LEN | sym::SLICE | sym::CODE_AT | sym::STARTS_WITH
                )
            }
            TyKind::Bytes => matches!(name, sym::LEN | sym::SLICE),
            TyKind::Prim(_) => scope.builtin_impl(name, ty).is_some(),
            TyKind::Struct { .. } => {
                // inherent: the declaring struct's methods — or a
                // imported struct's export rows
                let inherent = match self.inst_data().get(&ty).cloned() {
                    Some((dname, _)) => scope
                        .find_data(dname)
                        .is_some_and(|d| d.methods.iter().any(|(n, _)| n.id == name)),
                    None => scope
                        .datas_of()
                        .iter()
                        .find(|(_, d)| {
                            matches!(self.table().kind(d.ty), TyKind::Struct { .. }) && d.ty == ty
                        })
                        .is_some_and(|(_, d)| d.methods.iter().any(|(n, _)| n.id == name)),
                };
                inherent || self.has_foreign_method(scope, ty, name)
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
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn admit_bounds(
        &mut self,
        scope: &PkgScope,
        build: &mut Build,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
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
            if self.is_placeholder(concrete) {
                continue;
            }
            // the quiet-audit law: a poison binder carries no member
            // set — admission defers forever (its cause is already on
            // the diag list). Today the poison row's surface answers
            // Carried and the check early-outs; this guard makes the
            // quietness the LAW, not an emergent surface shape — a
            // `member_surface` change must never resurrect a false
            // "`<err>` does not satisfy the bound".
            if self.is_err(concrete) {
                continue;
            }
            let members = self.resolve_bound_members(scope, build, names, ask, *bnode, subst);
            if members.is_empty() {
                continue; // unresolvable bound — already diagnosed
            }
            let satisfiable = !matches!(self.table().kind(concrete), TyKind::IfaceObj { .. });
            let ok = satisfiable
                && members.iter().any(|m| match *m {
                    BoundMember::Trait(tid) => {
                        self.declares_impl(build, scope, names, ask, concrete, tid)
                    }
                    BoundMember::Concrete(t) => t == concrete,
                });
            if !ok {
                // the single-interface bound names the declaration fix;
                // unions keep the bound-matching wording
                let msg = match members.as_slice() {
                    [BoundMember::Trait(tid)] => {
                        let tname = self.iface_display(scope, *tid);
                        let ty = self.name(concrete).to_string();
                        format!("`{ty}` does not implement `{tname}`")
                    }
                    _ => format!(
                        "`{}` does not satisfy `{}` requires `{}` — no matching type in the bound",
                        self.name(concrete),
                        g.text,
                        bound_ty_str(scope, bnode.file, bnode.value),
                    ),
                };
                build.err(sp, msg);
            }
        }
    }
}

/// Display text of a bound/target type node — `A`, `A | B`, `Array<T>`
/// (diagnostics name the bound). `m` is the file the names were
/// written in.
pub(crate) fn bound_ty_str(scope: &PkgScope, m: ModuleId, node: TyRef) -> String {
    match node {
        TyRef::Path(h) => {
            let segs = &h.get(scope.ast(m)).segs;
            let mut s = segs
                .iter()
                .map(|sg| scope.spelling(m, sg.name).to_string())
                .collect::<Vec<_>>()
                .join("::");
            let last = segs.last().expect("path has a segment");
            if !last.generics.is_empty() {
                s.push_str(&format!(
                    "<{}>",
                    last.generics
                        .iter()
                        .map(|&g| bound_ty_str(scope, m, g))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            s
        }
        TyRef::Union(h) => h
            .get(scope.ast(m))
            .elems
            .iter()
            .map(|&e| bound_ty_str(scope, m, e))
            .collect::<Vec<_>>()
            .join(" | "),
        _ => String::new(),
    }
}
