//! Inline generic bounds: the `requires` members' admission-only resolution.

use super::*;
use crate::filed::InFile;
use crate::keyed::DeclSpec;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::Types;
use crate::pkg::Compile;

fn method_node(key: &crate::keyed::NodeKey) -> Option<InFile<Handle<MethodDeclNode>>> {
    let any = rut_ast::AnyHandle {
        kind: key.node.kind,
        idx: key.node.idx,
    };
    any.downcast::<rut_ast::MethodDeclNode>()
        .map(|h| InFile::new(key.module, h))
}

/// Where a concrete type's inherent member was found: a local decl
/// (its AST node, FILED, resolves under the struct substitution) or a
/// imported struct's export row (its types arrive carried, substituted per
/// instantiation).
pub(crate) enum MemberSrc {
    Local {
        node: InFile<Handle<MethodDeclNode>>,
        env: Vec<(crate::vocab::Name, TypeId)>,
        /// the decl name the member's BodySpec keys under (`Box` for a
        /// `Box<int64>` member)
        data: crate::vocab::Name,
    },
    Foreign {
        subst: Vec<(crate::vocab::Name, TypeId)>,
        data: crate::vocab::Name,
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
                if *tid == iface_id
                    || self.iface_base(*tid).id == self.iface_base(iface_id).id)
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
            (TyKind::Future { elem: ae }, TyKind::Future { elem: be }) => {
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

    fn bound_member_of(&self, t: TypeId) -> BoundMember {
        match self.table().kind(t) {
            TyKind::IfaceObj { iface_id, .. } => BoundMember::Trait(*iface_id),
            _ => BoundMember::Concrete(t),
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

impl Compile<'_> {
    /// Gate a completed substitution against the item's inline bounds:
    /// the concrete type must match ANY union member — a concrete member
    /// by `TypeId` equality, an interface member by its DECLARED
    /// conformance. Interface-typed instantiations match nothing.
    /// Admission-only: no IR, no dispatch change.
    pub(crate) fn admit_bounds(
        &mut self,
        bounds: &[(crate::vocab::Name, InFile<TyRef>)],
        subst: &[(crate::vocab::Name, TypeId)],
        sp: ModuleFileSpan,
    ) {
        if bounds.is_empty() {
            return;
        }
        for (g, bnode) in bounds {
            let Some(&concrete) = subst
                .iter()
                .rev()
                .find(|(n, _)| n.id == g.id)
                .map(|(_, t)| t)
            else {
                continue; // the generic was never substituted — earlier errors
            };
            // the TEMPLATE law: a `#<param>` placeholder instantiation
            // (a generic wrapper's own field laying out its struct
            // template) defers admission — the real argument's check
            // fires at the CONSUMER's instantiation, where the
            // placeholder is spelled
            if self.types.is_placeholder(concrete) {
                continue;
            }
            // the quiet-audit law: a poison binder carries no member
            // set — admission defers forever (its cause is already on
            // the diag list). Today the poison row's surface answers
            // Carried and the check early-outs; this guard makes the
            // quietness the LAW, not an emergent surface shape — a
            // `member_surface` change must never resurrect a false
            // "`<err>` does not satisfy the bound".
            if self.types.is_err(concrete) {
                continue;
            }
            let members = self.resolve_bound_members(*bnode, subst);
            if members.is_empty() {
                continue; // unresolvable bound — already diagnosed
            }
            let satisfiable = !matches!(self.types.table().kind(concrete), TyKind::IfaceObj { .. });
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
                        let tname = self.types.iface_display(*tid);
                        let ty = self.ty_name(concrete).text.to_string();
                        format!("`{ty}` does not implement `{tname}`")
                    }
                    _ => format!(
                        "`{}` does not satisfy `{}` requires `{}` — no matching type in the bound",
                        self.ty_name(concrete).text,
                        g.text,
                        bound_ty_str(&self.scope, bnode.file, bnode.value),
                    ),
                };
                self.build.err(sp, msg);
            }
        }
    }

    /// The capability probe behind union bounds (native-fastpath
    /// phase 1): does `ty` provide `name` as a method?
    /// Surfaces scanned: the string/bytes members, primitive impls,
    /// the declaring decls' inherent methods, and imported structs' carried
    /// rows. Arity/signature stay the
    /// call's business: this answers "a member can be called this way".
    pub(crate) fn member_has_method(&self, ty: TypeId, name: IdentId) -> bool {
        match self.types.table().kind(ty) {
            TyKind::Str => {
                matches!(
                    name,
                    sym::LEN | sym::SLICE | sym::CODE_AT | sym::STARTS_WITH
                )
            }
            TyKind::Bytes => matches!(name, sym::LEN | sym::SLICE),
            TyKind::Prim(_) => self.scope.builtin_impl(name, ty).is_some(),
            TyKind::Struct { .. } => {
                // inherent: the declaring struct's methods — or a
                // imported struct's export rows
                let has_method = |entry: &crate::keyed::DeclEntry| match &entry.kind {
                    DeclSpec::Struct { methods, .. } => methods
                        .iter()
                        .any(|mk| self.build.decl(mk).is_some_and(|m| m.name.id == name)),
                    _ => false,
                };
                let inherent = match self.types.inst_data().get(&ty).cloned() {
                    Some((dname, _)) => self
                        .build
                        .find_data(&self.scope, dname)
                        .is_some_and(has_method),
                    None => self
                        .build
                        .decls()
                        .iter()
                        .find(|d| {
                            matches!(&d.kind, DeclSpec::Struct { .. })
                                && self.types.decl_ty(d) == ty
                        })
                        .is_some_and(has_method),
                };
                inherent || self.types.has_foreign_method(&self.scope, ty, name)
            }
            TyKind::Enum { .. } => false,
            _ => false,
        }
    }

    /// Does the bound node SPELL a union — a `TyUnion`, or an alias
    /// resolving to a union target? pure shape question; alias
    /// validation is the admission path's business.
    pub(crate) fn bound_is_union(&self, m: ModuleId, node: TyRef) -> bool {
        match node {
            TyRef::Union(_) => true,
            TyRef::Path(h) => {
                let segs = &h.get(self.scope.ast(m)).segs;
                if segs.len() == 1 && segs[0].generics.is_empty() {
                    self.build
                        .find_alias(&self.scope, segs[0].name.ident)
                        .is_some_and(|a| {
                            matches!(
                                &a.kind,
                                DeclSpec::Alias {
                                    target: crate::keyed::AliasTarget::Union(_),
                                }
                            )
                        })
                } else {
                    false
                }
            }
            _ => false,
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
        subst: &[(crate::vocab::Name, TypeId)],
        _in_union: bool,
    ) -> Vec<BoundMember> {
        let t = self.resolve_sig_ty_deep(node.file, node.value, subst, None);
        vec![self.types.bound_member_of(t)]
    }

    /// ENTRY CONTRACT: the bound node is FILED — its own file is the
    /// module the recursion resolves in (`node.file`); no caller
    /// enters anything. The alias arm recurses into the TARGET's file
    /// (the alias's filed target carries its own).
    fn resolve_bound_members_in(
        &mut self,
        node: InFile<TyRef>,
        subst: &[(crate::vocab::Name, TypeId)],
        in_union: bool,
    ) -> Vec<BoundMember> {
        let alias_head = match node.value {
            TyRef::Path(h) => {
                let segs = &h.get(self.scope.ast(node.file)).segs;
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
                for e in h.get(self.scope.ast(node.file)).elems.clone() {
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
            TyRef::Path(_)
                if alias_head
                    .and_then(|n| self.build.find_alias(&self.scope, n))
                    .is_some() =>
            {
                let name = alias_head.expect("checked");
                let entry = self.build.find_alias(&self.scope, name).cloned().unwrap();
                if let DeclSpec::Alias {
                    target: crate::keyed::AliasTarget::Union(keys),
                } = &entry.kind
                {
                    let mut out = Vec::new();
                    for k in keys {
                        if let Some(t) = self.types.lookup_key(k) {
                            out.push(self.types.bound_member_of(t));
                        }
                    }
                    out
                } else {
                    self.one_bound_member(node, subst, in_union)
                }
            }
            _ => self.one_bound_member(node, subst, in_union),
        }
    }

    /// Resolve one bound member — a `TyUnion` fans out; an alias expands
    /// (validated in pass 1b) before interface-vs-concrete detection.
    /// The bound node is FILED (a stored requires row's node) — the file
    /// is a parameter the node itself carries.
    pub(crate) fn resolve_bound_members(
        &mut self,
        node: InFile<TyRef>,
        subst: &[(crate::vocab::Name, TypeId)],
    ) -> Vec<BoundMember> {
        self.resolve_bound_members_in(node, subst, false)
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
        let inst = self.types.inst_data().get(&concrete).cloned();
        if let Some((dname, cargs)) = &inst {
            if let Some(d) = self.build.find_data(&self.scope, *dname) {
                if let DeclSpec::Struct {
                    generics, methods, ..
                } = &d.kind
                {
                    for mkey in methods {
                        if let Some(m) = self.build.decl(mkey) {
                            if m.name.id == name {
                                let Some(node) = method_node(mkey) else {
                                    continue;
                                };
                                let env = generics
                                    .iter()
                                    .cloned()
                                    .zip(cargs.iter().cloned())
                                    .collect();
                                return Some(MemberSrc::Local {
                                    node,
                                    env,
                                    data: d.name.clone(),
                                });
                            }
                        }
                    }
                    return None;
                }
            }
            // an imported generic struct: the surface rows carry the
            // placeholder-spelled signatures
            if let Some(g) = self.scope.foreign_generics_of().get(dname) {
                let data = self.types.table().type_at(g.template).name.clone();
                if let Some(ih) = self
                    .scope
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
            if let Some(tmpl) = self.scope.foreign_generic_template(*dname) {
                if let Some(ih) = self
                    .scope
                    .foreign_inherents()
                    .iter()
                    .find(|ih| ih.target == tmpl)
                {
                    let data = self
                        .types
                        .table()
                        .try_type_at(tmpl)
                        .map(|r| r.name.clone())
                        .unwrap_or_else(|| crate::vocab::Name::new(*dname, ""));
                    if ih.methods.iter().any(|m| m.name.id == name) {
                        let params = self
                            .scope
                            .foreign_generic_impl_params_of(*dname)
                            .unwrap_or_default();
                        let subst = params.iter().cloned().zip(cargs.iter().cloned()).collect();
                        return Some(MemberSrc::Foreign { subst, data });
                    }
                }
                return None;
            }
        }
        if let Some(d) = self
            .build
            .decls()
            .iter()
            .find(|d| {
                matches!(&d.kind, DeclSpec::Struct { .. }) && self.types.decl_ty(d) == concrete
            })
            .cloned()
        {
            if let DeclSpec::Struct { methods, .. } = &d.kind {
                for mkey in methods {
                    if let Some(m) = self.build.decl(mkey) {
                        if m.name.id == name {
                            let Some(node) = method_node(mkey) else {
                                continue;
                            };
                            return Some(MemberSrc::Local {
                                node,
                                env: vec![],
                                data: d.name.clone(),
                            });
                        }
                    }
                }
                return None;
            }
        }
        // an imported plain struct: its carried rows are the surface. The
        // mirror's ledger key spells the TYPE's name (the owner's own
        // row claims under it) — never a placeholder
        if let Some(ih) = self
            .scope
            .foreign_inherents()
            .iter()
            .find(|ih| ih.target == concrete)
        {
            if ih.methods.iter().any(|m| m.name.id == name) {
                let data = self.types.table().type_at(ih.target).name.clone();
                return Some(MemberSrc::Foreign {
                    subst: vec![],
                    data,
                });
            }
        }
        None
    }
}
