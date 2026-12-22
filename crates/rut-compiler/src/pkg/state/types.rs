//! The type table: rows, ifaces, placeholders, structural constructors, the sig memo.

use super::*;

/// A signature-resolution memo key: the annotation node FILED under its
/// module file (two files can mint the same arena index), its
/// substitution env, the `Self` binding, and the module it resolves
/// in. An annotation that names none of the env's idents is
/// ENV-INDEPENDENT — its key carries the EMPTY env, so a read under a
/// partial substitution and a read under the completed one are ONE
/// question. See [`Ctx::resolve_sig_ty`].
pub(crate) type SigKey = (
    InFile<AnyHandle>,
    Vec<(rut_ir::Name, TypeId)>,
    Option<TypeId>,
    ModuleId,
);

impl<'a> Ctx<'a> {
    /// Use another module's type blocks so `(scope, local)` ids
    /// resolve for typechecking and layout. The rows mount with their
    /// ids — one session interner interned every unit, so the same
    /// spelling IS the same id on both sides and nothing re-interns.
    /// `tmap` maps the exporter's interface-table indices to THIS module's
    /// interface ids: interface-typed descriptors (`[interface] Shape`) carried
    /// across must name the interface here.
    pub(crate) fn use_types(
        &mut self,
        type_blocks: Vec<(rut_ir::ScopeId, Vec<RutType>)>,
        tmap: &std::collections::HashMap<u32, u32>,
    ) {
        let blocks = type_blocks
            .into_iter()
            .map(|(scope, rows)| {
                let rows = rows
                    .into_iter()
                    .map(|mut d| {
                        if let TyKind::IfaceObj { iface_id, .. } = &mut d.kind {
                            if let Some(&g) = tmap.get(iface_id) {
                                *iface_id = g;
                            }
                        }
                        d
                    })
                    .collect();
                (scope, rows)
            })
            .collect();
        self.types.use_block(blocks);
    }

    /// [`Self::use_staged_seed_rows`] for rows already in this unit's
    /// id space (the session's one table mounts them verbatim):
    /// mount + register, no re-mapping pass.
    pub(crate) fn use_staged_seed_rows(&mut self, blocks: Vec<(rut_ir::ScopeId, Vec<RutType>)>) {
        self.types.use_seed_rows(blocks);
    }

    /// True when `t`'s row sits in a seed block — the requester-staged
    /// rows this unit carries as bare data (an owner-anchored mirror
    /// body sees the consumer's types, never its impls, and a carried
    /// `#<param>` spelling is never this unit's placeholder). The
    /// block's own `seed` marker is the one truth; there is no range
    /// bookkeeping beside it.
    pub(crate) fn row_is_seed(&self, t: TypeId) -> bool {
        self.types
            .blocks
            .get(t.scope_id() as usize)
            .and_then(|b| b.as_ref())
            .is_some_and(|b| b.seed)
    }

    /// A type's display name — the row's own label (the span×src join
    /// is the unit's; synthesized rows carry their rendered text).
    pub(crate) fn type_name(&self, id: TypeId) -> &str {
        &self.types.type_at(id).name.text
    }

    /// The first non-seed `Param` row for parameter `p` — the
    /// placeholder row the template env keys on.
    pub(crate) fn find_param_row(&self, p: IdentId) -> Option<TypeId> {
        for (s, block) in self.types.blocks.iter().enumerate() {
            let Some(b) = block else { continue };
            if b.seed {
                continue;
            }
            for (l, row) in b.rows.iter().enumerate() {
                if matches!(&row.kind, TyKind::Param { name } if name.id == p) {
                    return Some(TypeId::pack(s as rut_ir::ScopeId, l as u32));
                }
            }
        }
        None
    }

    /// Build the placeholder environment keyed by the `Param` row's
    /// `TypeId`: parameter ident → its placeholder row → the concrete
    /// argument. Missing placeholder rows mint through
    /// [`Ctx::param_placeholder`].
    pub(crate) fn placeholder_env(
        &mut self,
        params: &[rut_ir::Name],
        args: &[TypeId],
    ) -> std::collections::HashMap<TypeId, TypeId> {
        params
            .iter()
            .cloned()
            .zip(args.iter().copied())
            .map(|(p, a)| (self.param_placeholder(p), a))
            .collect()
    }
    /// A template-level placeholder type for a generic target's parameter
    /// (the `impl Readable<T> for Source<T>` form): a synthetic interned
    /// type named `#<param>`. `#` is no identifier character, so the name
    /// cannot collide with a user-spelled type, and structural interning
    /// (`TypeTable::intern` dedups on `(name, kind)`) gives one stable id
    /// per parameter name — which is what lands exact template duplicates
    /// on the same (trait, type) pair. The placeholder exists so trait-ref
    /// resolution and the coverage check can proceed; it is a
    /// template-level type, never a runtime one — the phase-2 dispatch
    /// half substitutes the struct's concrete argument per instantiation.
    pub(crate) fn param_placeholder(&mut self, p: rut_ir::Name) -> TypeId {
        let spelling: Box<str> = format!("#{}", p.text).into();
        let name = rut_ir::Name::new(p.id, spelling);
        // reuse before mint: an existing Param row for this parameter is
        // THE placeholder (the exports build mints the struct templates'
        // leaves pre-attribution; a later mint — the template window's,
        // a hint's — must land on the SAME row or the struct template
        // splits from its own bodies). Seed-staged rows are never reused:
        // a carried placeholder belongs to the requester's world, never
        // this unit's placeholders.
        if let Some(existing) = self.find_param_row(p.id) {
            return existing;
        }
        let kind_name = p;
        self.types.intern_own(RutType {
            name,
            inst: None,
            kind: TyKind::Param { name: kind_name },
        })
    }
    /// [`Self::placeholder_env`] from a substitution row (the LIR's
    /// `Inst::subst` shape).
    pub(crate) fn subst_env(
        &mut self,
        subst: &[(rut_ir::Name, TypeId)],
    ) -> std::collections::HashMap<TypeId, TypeId> {
        subst
            .iter()
            .cloned()
            .map(|(p, a)| (self.param_placeholder(p), a))
            .collect()
    }

    /// Look up a parameter ident in a `Param`-row-keyed environment
    /// (matches the key by the row's `TyKind::Param` name id).
    pub(crate) fn env_arg(
        &self,
        env: &std::collections::HashMap<TypeId, TypeId>,
        p: IdentId,
    ) -> Option<TypeId> {
        env.iter().find_map(
            |(&k, &v)| match self.types.try_type_at(k).map(|r| &r.kind) {
                Some(TyKind::Param { name }) if name.id == p => Some(v),
                _ => None,
            },
        )
    }

    /// Substitute a type id that may be a `Param` row against `env`
    /// (exact row id first, then a same-parameter fallback across
    /// duplicate placeholder rows).
    pub(crate) fn subst_env_get(
        &self,
        env: &std::collections::HashMap<TypeId, TypeId>,
        t: TypeId,
    ) -> Option<TypeId> {
        if let Some(&v) = env.get(&t) {
            return Some(v);
        }
        let row = self.types.try_type_at(t)?;
        let TyKind::Param { name } = &row.kind else {
            return None;
        };
        env.iter().find_map(
            |(&k, &v)| match self.types.try_type_at(k).map(|r| &r.kind) {
                Some(TyKind::Param { name: kn }) if kn.id == name.id => Some(v),
                _ => None,
            },
        )
    }

    /// The interface descriptor's base trait id.
    pub(crate) fn iface_base(&self, iface_id: u32) -> IdentId {
        self.iface_by_id(iface_id).base
    }

    /// The interface's base display spelling (diagnostics).
    pub(crate) fn iface_display(&self, iface_id: u32) -> String {
        let base = self.iface_base(iface_id);
        self.iface_base_label(base).unwrap_or_else(|| {
            self.ifaces
                .get(iface_id as usize)
                .map(|f| f.name.text.to_string())
                .unwrap_or_default()
        })
    }

    /// The base spelling of a trait row, from its declared or carried
    /// label (never a reverse interner read).
    pub(crate) fn iface_base_label(&self, base: IdentId) -> Option<String> {
        if let Some((_, info)) = self.iface_decls.iter().find(|(n, _)| *n == base) {
            return Some(info.name.text.to_string());
        }
        self.ifaces
            .iter()
            .find(|f| f.base == base && f.args.is_empty())
            .map(|f| f.name.text.to_string())
    }

    /// Is `t` an anonymous tuple row (the `sym::TUPLE` family)?
    pub(crate) fn is_tuple_ty(&self, t: TypeId) -> bool {
        matches!(self.types.try_type_at(t), Some(r)
            if r.name.id == sym::TUPLE && matches!(r.kind, TyKind::Struct { .. }))
    }

    /// Is this type the poison row (`TyKind::Err`)? A failing type
    /// resolution answers `TY_ERR` beside its diagnostic, so the cause
    /// is ALWAYS already on the diag list when this answers true — the
    /// quiet-audit law: every later lane that consults the type stays
    /// SILENT (a second diagnostic touching an Err would read as a
    /// false error, the poisoned-names law mirrored for types).
    pub(crate) fn ty_is_err(&self, t: TypeId) -> bool {
        matches!(self.types.kind(t), TyKind::Err)
    }

    /// Is this type a generic parameter's placeholder row?
    pub(crate) fn ty_is_placeholder(&self, t: TypeId) -> bool {
        let Some(row) = self.types.try_type_at(t) else {
            return false;
        };
        matches!(&row.kind, TyKind::Param { .. })
    }

    /// Do `a` and `b` spell the SAME type structurally? Identity by id,
    /// else by the row's `(name.id, inst, kind)` — recursive through
    /// every nested type leaf, bounded on recursive records.
    pub(crate) fn spells_same(&self, a: TypeId, b: TypeId) -> bool {
        self.spells_same_depth(a, b, 32)
    }

    fn spells_same_depth(&self, a: TypeId, b: TypeId, depth: u32) -> bool {
        if a == b {
            return true;
        }
        if depth == 0 {
            return false;
        }
        let (Some(ra), Some(rb)) = (self.types.try_type_at(a), self.types.try_type_at(b)) else {
            return false;
        };
        if ra.name.id != rb.name.id {
            return false;
        }
        match (&ra.inst, &rb.inst) {
            (None, None) => {}
            (Some(x), Some(y)) => {
                if x.args.len() != y.args.len()
                    || (ra.name.id != sym::FUTURE
                        && !self.spells_same_depth(x.base, y.base, depth - 1))
                    || !x
                        .args
                        .iter()
                        .zip(y.args.iter())
                        .all(|(&p, &q)| self.spells_same_depth(p, q, depth - 1))
                {
                    return false;
                }
            }
            _ => return false,
        }
        match (&ra.kind, &rb.kind) {
            (TyKind::Nil, TyKind::Nil)
            | (TyKind::Str, TyKind::Str)
            | (TyKind::Bytes, TyKind::Bytes)
            | (TyKind::Opaque, TyKind::Opaque)
            | (TyKind::Err, TyKind::Err) => true,
            (TyKind::Prim(x), TyKind::Prim(y)) => x == y,
            (TyKind::Array { elem: x }, TyKind::Array { elem: y })
            | (TyKind::Opt { elem: x }, TyKind::Opt { elem: y }) => {
                self.spells_same_depth(*x, *y, depth - 1)
            }
            (TyKind::Map { key: kx, val: vx }, TyKind::Map { key: ky, val: vy }) => {
                self.spells_same_depth(*kx, *ky, depth - 1)
                    && self.spells_same_depth(*vx, *vy, depth - 1)
            }
            (
                TyKind::Fn {
                    params: px,
                    ret: rx,
                },
                TyKind::Fn {
                    params: py,
                    ret: ry,
                },
            ) => {
                px.len() == py.len()
                    && px
                        .iter()
                        .zip(py.iter())
                        .all(|(&p, &q)| self.spells_same_depth(p, q, depth - 1))
                    && self.spells_same_depth(*rx, *ry, depth - 1)
            }
            (TyKind::Enum { members: mx }, TyKind::Enum { members: my }) => {
                mx.len() == my.len()
                    && mx
                        .iter()
                        .zip(my.iter())
                        .all(|((n, v), (m, w))| n.id == m.id && v == w)
            }
            (TyKind::Struct { fields: fx }, TyKind::Struct { fields: fy }) => {
                fx.len() == fy.len()
                    && fx.iter().zip(fy.iter()).all(|(x, y)| {
                        x.name.id == y.name.id && self.spells_same_depth(x.ty, y.ty, depth - 1)
                    })
            }
            (
                TyKind::AsyncFrame {
                    fields: fx,
                    host: hx,
                },
                TyKind::AsyncFrame {
                    fields: fy,
                    host: hy,
                },
            ) => {
                hx == hy
                    && fx.len() == fy.len()
                    && fx.iter().zip(fy.iter()).all(|(x, y)| {
                        x.name.id == y.name.id && self.spells_same_depth(x.ty, y.ty, depth - 1)
                    })
            }
            (
                TyKind::IfaceObj {
                    base: bx, args: ax, ..
                },
                TyKind::IfaceObj {
                    base: by, args: ay, ..
                },
            ) => {
                bx == by
                    && ax.len() == ay.len()
                    && ax
                        .iter()
                        .zip(ay.iter())
                        .all(|(&p, &q)| self.spells_same_depth(p, q, depth - 1))
            }
            (TyKind::Param { name: nx }, TyKind::Param { name: ny }) => nx.id == ny.id,
            _ => false,
        }
    }

    /// A name-only carried row's match against another row: the row's
    /// structural head `(name.id, inst)` agrees and one side carries no
    /// field list.
    pub(crate) fn name_only_same(&self, a: TypeId, b: TypeId) -> bool {
        let (Some(ra), Some(rb)) = (self.types.try_type_at(a), self.types.try_type_at(b)) else {
            return false;
        };
        let name_only = |r: &RutType| {
            matches!(&r.kind, TyKind::Struct { fields } if fields.is_empty())
                || matches!(&r.kind, TyKind::Param { .. })
        };
        if !(name_only(ra) || name_only(rb)) || ra.name.id != rb.name.id {
            return false;
        }
        if ra.name.id == sym::TUPLE {
            return false;
        }
        match (&ra.inst, &rb.inst) {
            (None, None) => true,
            (Some(x), Some(y)) => {
                (ra.name.id == sym::FUTURE || self.spells_same(x.base, y.base))
                    && x.args.len() == y.args.len()
                    && x.args
                        .iter()
                        .zip(y.args.iter())
                        .all(|(&p, &q)| self.spells_same(p, q) || self.same_instantiation(p, q))
            }
            _ => false,
        }
    }

    /// Does `t` mention one of `params` as a `Param` row anywhere in its
    /// structure (the hint lane's gate)?
    pub(crate) fn type_mentions_param(&self, t: TypeId, params: &[rut_ir::Name]) -> bool {
        self.type_mentions_param_depth(t, params, 32)
    }

    fn type_mentions_param_depth(&self, t: TypeId, params: &[rut_ir::Name], depth: u32) -> bool {
        if depth == 0 {
            return false;
        }
        let Some(row) = self.types.try_type_at(t) else {
            return false;
        };
        if let Some(inst) = &row.inst {
            if inst
                .args
                .iter()
                .any(|&a| self.type_mentions_param_depth(a, params, depth - 1))
            {
                return true;
            }
        }
        match &row.kind {
            TyKind::Param { name } => params.iter().any(|p| p.id == name.id),
            TyKind::Array { elem } | TyKind::Opt { elem } => {
                self.type_mentions_param_depth(*elem, params, depth - 1)
            }
            TyKind::Map { key, val } => {
                self.type_mentions_param_depth(*key, params, depth - 1)
                    || self.type_mentions_param_depth(*val, params, depth - 1)
            }
            TyKind::Fn { params: pp, ret } => {
                pp.iter()
                    .any(|&p| self.type_mentions_param_depth(p, params, depth - 1))
                    || self.type_mentions_param_depth(*ret, params, depth - 1)
            }
            TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => fields
                .iter()
                .any(|f| self.type_mentions_param_depth(f.ty, params, depth - 1)),
            TyKind::IfaceObj { args, .. } => args
                .iter()
                .any(|&a| self.type_mentions_param_depth(a, params, depth - 1)),
            _ => false,
        }
    }

    /// Does `t` mention any `Param` row (any placeholder) in its
    /// structure?
    pub(crate) fn type_has_placeholder(&self, t: TypeId) -> bool {
        self.type_has_placeholder_depth(t, 32)
    }

    fn type_has_placeholder_depth(&self, t: TypeId, depth: u32) -> bool {
        if depth == 0 {
            return false;
        }
        let Some(row) = self.types.try_type_at(t) else {
            return false;
        };
        if let Some(inst) = &row.inst {
            if inst
                .args
                .iter()
                .any(|&a| self.type_has_placeholder_depth(a, depth - 1))
            {
                return true;
            }
        }
        match &row.kind {
            TyKind::Param { .. } => true,
            TyKind::Array { elem } | TyKind::Opt { elem } => {
                self.type_has_placeholder_depth(*elem, depth - 1)
            }
            TyKind::Map { key, val } => {
                self.type_has_placeholder_depth(*key, depth - 1)
                    || self.type_has_placeholder_depth(*val, depth - 1)
            }
            TyKind::Fn { params: pp, ret } => {
                pp.iter()
                    .any(|&p| self.type_has_placeholder_depth(p, depth - 1))
                    || self.type_has_placeholder_depth(*ret, depth - 1)
            }
            TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => fields
                .iter()
                .any(|f| self.type_has_placeholder_depth(f.ty, depth - 1)),
            TyKind::IfaceObj { args, .. } => args
                .iter()
                .any(|&a| self.type_has_placeholder_depth(a, depth - 1)),
            _ => false,
        }
    }

    /// Register `concrete` in `inst_data` when its row carries a LOCAL
    /// generic struct's instantiation (`JsonArr<Row>`) that arrived
    /// carried and no value use has minted the inst row yet. A no-op for
    /// every other shape.
    pub(crate) fn ensure_local_inst_row(&mut self, concrete: TypeId) {
        if self.inst_data.contains_key(&concrete) {
            return;
        }
        let Some(row) = self.types.try_type_at(concrete) else {
            return;
        };
        let Some(inst) = row.inst.clone() else {
            return;
        };
        let base_id = self
            .types
            .try_type_at(inst.base)
            .map(|b| b.name.id)
            .unwrap_or(row.name.id);
        let Some(d) = self.find_data(base_id) else {
            return;
        };
        if d.generics.is_empty() || inst.args.len() != d.generics.len() {
            return;
        }
        self.inst_data
            .entry(concrete)
            .or_insert((base_id, inst.args));
    }

    pub(crate) fn iface_id_of(&self, name: IdentId) -> Option<u32> {
        // a generic trait has no uninstantiated id (`u32::MAX` sentinel)
        if let Some(t) = self.find_iface(name) {
            return (t.id != u32::MAX).then_some(t.id);
        }
        // a used module's exported trait — the name is
        // bound only when the module used it (the gate)
        self.foreign_iface_decls.get(&name).map(|t| t.id)
    }

    pub(crate) fn iface_by_id(&self, id: u32) -> &IfaceDesc {
        &self.ifaces[id as usize]
    }

    /// Resolve a signature type under `env`, with `self_ty` spelling the
    /// method's `Self` (the declaring type inside a type body). Bare
    /// `Self` outside a type body is the caller's diagnostic. The driver's
    /// exports build resolves exported methods' template signatures
    /// through this (the `#<param>` placeholder env).
    ///
    /// A signature resolves once per fn: the same annotation node under
    /// the same substitution, `Self`, and module is the same question,
    /// so the answer is remembered and every consumer (the dead-roots
    /// box question, the body compile, a call site's expected types)
    /// reads it. A failed spelling then diagnoses once at its
    /// declaration, never once per lane.
    ///
    /// An annotation that names no env ident is ENV-INDEPENDENT: the
    /// substitution cannot rebind any name it spells, so it resolves
    /// identically under every env — its key carries the EMPTY env and
    /// the partial-env read and the completed-env read are one question.
    pub(crate) fn resolve_sig_ty(
        &mut self,
        node: TyRef,
        env: &[(rut_ir::Name, TypeId)],
        self_ty: Option<TypeId>,
    ) -> TypeId {
        // an annotation that names no env ident is ENV-INDEPENDENT: keyed
        // once, answered once — the partial-env read and the completed-env
        // read are one question
        let key_env: Vec<(rut_ir::Name, TypeId)> = if self.mentions_any(node, env) {
            env.to_vec()
        } else {
            Vec::new()
        };
        // the memo key files the annotation node under the walk's file
        // (two files can mint the same arena index — the key carries
        // the file, like every stored shape)
        let key = (
            InFile::new(self.cur_file(), node).map(|t| t.any()),
            key_env,
            self_ty,
            self.cur_mod,
        );
        if let Some(&t) = self.sig_memo.get(&key) {
            return t;
        }
        let t = self.resolve_sig_ty_deep(node, env, self_ty);
        self.sig_memo.insert(key, t);
        t
    }

    /// Does the annotation subtree name any of the env's idents? The
    /// env's idents are exactly the names the substitution could
    /// rebind; a leaf that spells none of them resolves identically
    /// under any env. The walk covers the annotation's own names only
    /// (annotation nodes are tiny): path segments, their generic
    /// arguments, and the structural containers.
    fn mentions_any(&self, node: TyRef, env: &[(rut_ir::Name, TypeId)]) -> bool {
        match node {
            TyRef::Path(h) => h.get(self.ast()).segs.iter().any(|seg| {
                env.iter().any(|(g, _)| g.id == seg.name.ident)
                    || seg.generics.iter().any(|g| self.mentions_any(*g, env))
            }),
            TyRef::Self_(_) | TyRef::Error(_) => false,
            TyRef::Fn(h) => {
                let n = h.get(self.ast());
                n.params.iter().any(|p| self.mentions_any(*p, env))
                    || n.ret.is_some_and(|r| self.mentions_any(r, env))
            }
            TyRef::Opt(h) => self.mentions_any(h.get(self.ast()).inner, env),
            TyRef::Array(h) => self.mentions_any(h.get(self.ast()).elem, env),
            TyRef::Tuple(h) => h
                .get(self.ast())
                .elems
                .iter()
                .any(|e| self.mentions_any(*e, env)),
            TyRef::Union(h) => h
                .get(self.ast())
                .elems
                .iter()
                .any(|e| self.mentions_any(*e, env)),
        }
    }

    /// Signature resolution with `Self` handled at ANY structural depth —
    /// `fn decode(r) -> (?Self, ?E)` spells Self inside a PAIR (the
    /// rut-json batch phase 1, gap 2's signature half). Bare `Self`
    /// binds `self_ty`; structure (`?`, tuples, arrays) recurses; leaves
    /// fall through to the ordinary resolver.
    pub(crate) fn resolve_sig_ty_deep(
        &mut self,
        node: TyRef,
        env: &[(rut_ir::Name, TypeId)],
        self_ty: Option<TypeId>,
    ) -> TypeId {
        let is_self = |segs: &[rut_ast::PathSeg]| {
            segs.len() == 1 && segs[0].generics.is_empty() && segs[0].name.ident == sym::SELF_TY
        };
        match node {
            TyRef::Self_(_) => {
                if let Some(t) = self_ty {
                    return t;
                }
            }
            TyRef::Path(h) if is_self(&h.get(self.ast()).segs) => {
                if let Some(t) = self_ty {
                    return t;
                }
            }
            TyRef::Opt(h) => {
                let inner = h.get(self.ast()).inner;
                let inner_self = match inner {
                    TyRef::Self_(_) => true,
                    TyRef::Path(ih) => is_self(&ih.get(self.ast()).segs),
                    _ => false,
                };
                if inner_self {
                    if let Some(t) = self_ty {
                        return self.mk_opt(t);
                    }
                }
                let elem = self.resolve_sig_ty_deep(inner, env, self_ty);
                return self.mk_opt(elem);
            }
            TyRef::Tuple(h) => {
                let mut etys = Vec::new();
                for e in h.get(self.ast()).elems.clone() {
                    etys.push(self.resolve_sig_ty_deep(e, env, self_ty));
                }
                return self.mk_tuple(etys);
            }
            TyRef::Array(h) => {
                let et = self.resolve_sig_ty_deep(h.get(self.ast()).elem, env, self_ty);
                return self.mk_array(et);
            }
            _ => {}
        }
        self.resolve_type(node, env)
    }

    /// global trait-method slot id (assigned per trait
    /// instantiation; v1 non-generic ifaces only)
    pub(crate) fn iface_slot(&self, iface_id: u32, method: u32) -> Option<u32> {
        let mut slot = 0;
        for (i, t) in self.ifaces.iter().enumerate() {
            for m in 0..t.methods.len() {
                if i as u32 == iface_id && m as u32 == method {
                    return Some(slot);
                }
                slot += 1;
            }
        }
        None
    }

    // ---- type construction ----
    // synthesized type names intern into the Ctx's interner — structural
    // dedup keys on (name id, kind), and equal shapes always intern equal
    // name text, so the id compare in `TypeTable::intern` stays sound

    pub(crate) fn mk_array(&mut self, elem: TypeId) -> TypeId {
        let name = rut_ir::Name::new(sym::ARRAY, format!("Array<{}>", self.type_name(elem)));
        self.types.intern(RutType {
            name,
            inst: None,
            kind: TyKind::Array { elem },
        })
    }

    /// `map<K, V>` — the keyed table. The map type lane owns key
    /// admission; this is the plain row mint.
    pub(crate) fn mk_map(&mut self, key: TypeId, val: TypeId) -> TypeId {
        let name = rut_ir::Name::new(
            sym::MAP,
            format!("map<{}, {}>", self.type_name(key), self.type_name(val)),
        );
        self.types.intern(RutType {
            name,
            inst: None,
            kind: TyKind::Map { key, val },
        })
    }

    /// The map's one key-admission predicate: the integer primitives,
    /// `bool`, `str`, and `bytes` have a stable equality contract; a
    /// float, record, or any other kind does not. The poison type and a
    /// template placeholder pass silently (their own lane already
    /// diagnosed / has not yet substituted) — the placeholder rides the
    /// one kind-law door `ty_is_placeholder`, whose doc carries the
    /// frame-row rationale this arm once re-spelled inline.
    pub(crate) fn map_key_ok(&self, key: TypeId) -> bool {
        if self.ty_is_err(key) || self.is_template_param(key) {
            return true;
        }
        if self.ty_is_placeholder(key) {
            return true;
        }
        matches!(
            key,
            TY_I8
                | TY_I16
                | TY_I32
                | TY_I64
                | TY_U8
                | TY_U16
                | TY_U32
                | TY_U64
                | TY_BOOL
                | TY_STR
                | TY_BYTES
        )
    }

    /// The key-admission diagnostic's one spelling.
    pub(crate) fn map_key_err(&self, key: TypeId) -> String {
        format!(
            "map keys are the integer primitives, `bool`, `str`, and `bytes` — `{}` has no stable equality contract; encode a custom key canonically to `bytes`.",
            self.type_name(key)
        )
    }

    /// A trait-typed value (`i: I`) — the trait object type: a cell handle whose cell's own
    /// type reaches the vtable
    pub(crate) fn mk_iface_obj(&mut self, iface_id: u32) -> TypeId {
        let desc = self.ifaces[iface_id as usize].clone();
        let tname = desc.name.text.to_string();
        let name = rut_ir::Name::new(sym::IFACE_OBJ, format!("[interface] {tname}"));
        self.types.intern(RutType {
            name,
            inst: None,
            kind: TyKind::IfaceObj {
                iface_id,
                base: desc.base,
                args: desc.args,
            },
        })
    }

    /// `?T` — a nil-able cell (the `mk_array`
    /// shape). A crossing elem answers its BOOT row through
    /// `rut_ir::types::opt_row` (the one-lane table): a source- or
    /// host-spelled `?T` over a crossing elem is ONE type — the boot
    /// id — so a wrapper fn returning a host row's optional widens by
    /// identity, never by shape (the nominal law). The boot rows ARE
    /// `Opt { elem }` of exactly the crossing elems, and every
    /// program's table carries them (boot_len). Anything else interns
    /// into the own block.
    pub(crate) fn mk_opt(&mut self, elem: TypeId) -> TypeId {
        if let Some(row) = rut_ir::types::opt_row(elem) {
            return row;
        }
        let name = rut_ir::Name::new(sym::OPT, format!("?{}", self.type_name(elem)));
        self.types.intern(RutType {
            name,
            inst: None,
            kind: TyKind::Opt { elem },
        })
    }

    /// `(A, B, ..)` — a record with numeric field names
    pub(crate) fn mk_tuple(&mut self, elems: Vec<TypeId>) -> TypeId {
        let name = format!(
            "({})",
            elems
                .iter()
                .map(|&t| self.type_name(t))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let fields = elems
            .into_iter()
            .enumerate()
            .map(|(i, ty)| FieldInfo {
                name: self.mint(&i.to_string()),
                ty,
                vis: FieldVis::Pub,
                is_const: false,
            })
            .collect();
        let row_name = rut_ir::Name::new(sym::TUPLE, name);
        self.types.intern(RutType {
            name: row_name,
            inst: None,
            kind: TyKind::Struct { fields },
        })
    }
    /// A host row's SHAPES → the type ids the program carries (L5c):
    /// the compile lane resolves each row's shape ONCE through here —
    /// `Elem(ty)` is its boot id, `Opt` the elem's row through
    /// `mk_opt` (the one-lane table), `Tuple(n)` the next *n* nodes
    /// through `mk_tuple`. The row lowering already refused every
    /// non-crossing shape, so a walk that cannot read its node is a
    /// miscompile, never a diagnostic.
    pub(crate) fn shape_ty(&mut self, s: &Shape) -> TypeId {
        self.shape_at(s, &mut 0)
    }
    /// The recursive half of [`Ctx::shape_ty`] — `i` walks the prefix
    /// array.
    fn shape_at(&mut self, s: &Shape, i: &mut usize) -> TypeId {
        let node = *s.nodes().get(*i).unwrap_or_else(|| {
            unreachable!("a host row shape ends mid-node (the lowering refused malformed shapes)")
        });
        *i += 1;
        match node {
            Node::Elem(ty) => ty,
            Node::Opt => {
                let child = self.shape_at(s, i);
                self.mk_opt(child)
            }
            Node::Tuple(n) => {
                let mut elems = Vec::with_capacity(n as usize);
                for _ in 0..n {
                    elems.push(self.shape_at(s, i));
                }
                self.mk_tuple(elems)
            }
        }
    }

    pub(crate) fn mk_fn_ty(&mut self, params: Vec<TypeId>, ret: TypeId) -> TypeId {
        let ps: Vec<String> = params
            .iter()
            .map(|&p| self.type_name(p).to_string())
            .collect();
        let name = rut_ir::Name::new(
            sym::FN,
            format!("fn({}) -> {}", ps.join(", "), self.type_name(ret)),
        );
        self.types.intern(RutType {
            name,
            inst: None,
            kind: TyKind::Fn { params, ret },
        })
    }
}

// int suffix → type id
pub(crate) fn int_suffix_ty(s: IntSuffix) -> TypeId {
    match s {
        IntSuffix::U8 => TY_U8,
        IntSuffix::U16 => TY_U16,
        IntSuffix::U32 => TY_U32,
        IntSuffix::U64 => TY_U64,
        IntSuffix::I8 => TY_I8,
        IntSuffix::I16 => TY_I16,
        IntSuffix::I32 => TY_I32,
        IntSuffix::I64 => TY_I64,
    }
}

/// The ten numeric primitives — the only `as` cast source/target kinds
/// (`Bool` is excluded).
pub(crate) fn numeric_prim(p: PrimTy) -> bool {
    matches!(
        p,
        PrimTy::U8
            | PrimTy::U16
            | PrimTy::U32
            | PrimTy::U64
            | PrimTy::I8
            | PrimTy::I16
            | PrimTy::I32
            | PrimTy::I64
            | PrimTy::F32
            | PrimTy::F64
    )
}

pub(crate) fn float_suffix_ty(s: FloatSuffix) -> TypeId {
    match s {
        FloatSuffix::F32 => TY_F32,
        FloatSuffix::F64 => TY_F64,
    }
}
