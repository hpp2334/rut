//! The type rows: rows, ifaces, placeholders, the sig memo — the
//! questions and mints the type system answers. A shape is described,
//! then interned ([`TypeComposing`], Law 6); the label and identity
//! questions answer through the table's own doors.

use super::*;
use crate::keyed::{DeclSpec, GenericParamKey, NodeId, NodeKey, TypeKey};
use crate::pkg::scope::PkgScope;
use crate::pkg::state::TypeAsker;
use crate::pkg::state::TypeComposing;

/// A signature-resolution memo key: the annotation node FILED under its
/// module file (two files can mint the same arena index), its
/// substitution env, the `Self` binding, and the module it resolves
/// in. An annotation that names none of the env's idents is
/// ENV-INDEPENDENT — its key carries the EMPTY env, so a read under a
/// partial substitution and a read under the completed one are ONE
/// question. See [`Types::resolve`].
pub(crate) type SigKey = (
    PkgFiled<AnyHandle>,
    Vec<(rut_ir::Name, TypeId)>,
    Option<TypeId>,
    ModuleId,
);

impl Types {
    /// Build the placeholder environment keyed by the `Param` row's
    /// `TypeId`: parameter ident → its placeholder row → the concrete
    /// argument. Missing placeholder rows mint through
    /// [`Types::param_placeholder`] (under `decl` — the generic
    /// declaration that names the parameters).
    pub(crate) fn placeholder_env(
        &mut self,
        decl: PkgFiled<AnyHandle>,
        params: &[rut_ir::Name],
        args: &[TypeId],
    ) -> std::collections::HashMap<TypeId, TypeId> {
        params
            .iter()
            .cloned()
            .zip(args.iter().copied())
            .map(|(p, a)| (self.param_placeholder(decl.clone(), p), a))
            .collect()
    }
    /// A template-level placeholder type for a generic target's parameter
    /// (the head's `implement` row, parameterized): a synthetic interned
    /// type named `#<param>`. `#` is no identifier character, so the name
    /// cannot collide with a user-spelled type, and structural interning
    /// (`TypeTable::intern` dedups on `(name, kind)`) gives one stable id
    /// per parameter — which is what lands exact template duplicates
    /// on the same (trait, type) pair. The placeholder exists so trait-ref
    /// resolution and the coverage check can proceed; it is a
    /// template-level type, never a runtime one — the phase-2 dispatch
    /// half substitutes the struct's concrete argument per instantiation.
    ///
    /// Law 5's parameter clause: the row is asked of the DECLARATION
    /// (`decl` — the generic decl's own AST slot) and laid once for it,
    /// so two generics' `A` are two types; a placeholder's identity is
    /// the declaration that declares it, never its spelling.
    pub(crate) fn param_placeholder(
        &mut self,
        decl: PkgFiled<AnyHandle>,
        p: rut_ir::Name,
    ) -> TypeId {
        // laid once per (declaration, parameter): every later ask of the
        // same declaration reads the same row — the export row's
        // spelling and the body check's substitution are one row
        let owner = NodeKey {
            pkg: decl.pkg.clone(),
            module: decl.at.file,
            node: NodeId {
                kind: decl.at.value.kind,
                idx: decl.at.value.idx,
            },
        };
        let key = GenericParamKey { owner, param: p.id };
        if let Some(&row) = self.param_rows.get(&key) {
            return row;
        }
        let spelling: Box<str> = format!("#{}", p.text).into();
        let name = rut_ir::Name::new(p.id, spelling);
        let kind_name = p;
        let type_key = TypeKey::GenericParam(key.clone());
        let row = self.push_row(TyKind::Param { name: kind_name }, type_key, name);
        self.param_rows.insert(key, row);
        row
    }

    /// Is `t` a placeholder row THIS program laid — a row some
    /// declaration's parameter minted (the `#<param>` rows)? The
    /// generic-body check's `#<param>` world and every real
    /// declaration's parameters answer here.
    pub(crate) fn is_own_placeholder(&self, t: TypeId) -> bool {
        self.param_rows.values().any(|&row| row == t)
    }

    /// The Param rows a FOREIGN declaration's carried spellings
    /// reference — the exporter laid them; the carried block carries
    /// them; a spelling's placeholder leaf IS the row to substitute
    /// (Law 5: the identity is the carried row, never a name scan
    /// over the table).
    pub(crate) fn carried_param_rows(&self, spellings: &[TypeId]) -> Vec<TypeId> {
        let mut found: Vec<TypeId> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for &s in spellings {
            Self::collect_param_rows(self.table(), s, 0, &mut found, &mut seen);
        }
        found
    }

    /// [`Types::carried_param_rows`] paired to a declaration's
    /// parameter names — `(parameter ident, the carried row)`.
    pub(crate) fn carried_param_rows_named(
        &self,
        spellings: &[TypeId],
        params: &[rut_ir::Name],
    ) -> Vec<(IdentId, TypeId)> {
        let found = self.carried_param_rows(spellings);
        params
            .iter()
            .filter_map(|p| {
                found
                    .iter()
                    .copied()
                    .find(|&row| {
                        matches!(self.table().kind(row), TyKind::Param { name } if name.id == p.id)
                    })
                    .map(|row| (p.id, row))
            })
            .collect()
    }

    /// The recursive half of [`Types::carried_param_rows`]: every
    /// distinct `Param` row reachable through the wrappers (opts,
    /// arrays, maps, fn shapes, records, interface objects,
    /// instantiation arguments), bounded like the other structural
    /// walks.
    fn collect_param_rows(
        table: &TypeTable,
        t: TypeId,
        depth: u32,
        out: &mut Vec<TypeId>,
        seen: &mut std::collections::HashSet<TypeId>,
    ) {
        if depth > 32 || !seen.insert(t) {
            return;
        }
        let Some(row) = table.try_type_at(t) else {
            return;
        };
        match &row.kind {
            TyKind::Param { .. } => out.push(t),
            TyKind::Array { elem } | TyKind::Opt { elem } | TyKind::Future { elem } => {
                Self::collect_param_rows(table, *elem, depth + 1, out, seen)
            }
            TyKind::Map { key, val } => {
                Self::collect_param_rows(table, *key, depth + 1, out, seen);
                Self::collect_param_rows(table, *val, depth + 1, out, seen);
            }
            TyKind::Fn { params, ret } => {
                for &p in params {
                    Self::collect_param_rows(table, p, depth + 1, out, seen);
                }
                Self::collect_param_rows(table, *ret, depth + 1, out, seen);
            }
            TyKind::Struct { fields } => {
                for f in fields {
                    Self::collect_param_rows(table, f.ty, depth + 1, out, seen);
                }
            }
            TyKind::IfaceObj { args, .. } => {
                for &a in args {
                    Self::collect_param_rows(table, a, depth + 1, out, seen);
                }
            }
            _ => {}
        }
    }

    /// A FOREIGN declaration's substitution env (the carried half of
    /// [`Types::placeholder_env`]): the keys are the Param rows the
    /// declaration's OWN carried spellings reference — the exporter
    /// laid them, the carried block carries them — paired to `subst` by
    /// the row's parameter name; `self_ty` binds the carried `#Self`.
    /// An argument with no spelling behind it binds nothing (nothing
    /// references it to substitute).
    pub(crate) fn carried_subst_env(
        &self,
        spellings: &[TypeId],
        subst: &[(rut_ir::Name, TypeId)],
        self_ty: Option<TypeId>,
    ) -> std::collections::HashMap<TypeId, TypeId> {
        let rows = self.carried_param_rows(spellings);
        let mut env: std::collections::HashMap<TypeId, TypeId> = std::collections::HashMap::new();
        for row in rows {
            // the row's own parameter name pairs it to the substitution
            if let Some((_, arg)) = subst
                .iter()
                .find(|(n, _)| matches!(self.table().kind(row), TyKind::Param { name } if name.id == n.id))
            {
                env.insert(row, *arg);
            }
            if let Some(s) = self_ty {
                if matches!(self.table().kind(row), TyKind::Param { name } if name.id == sym::SELF_TY)
                {
                    env.insert(row, s);
                }
            }
        }
        env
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
    /// (the exact row id — Law 5: a placeholder's identity is the
    /// declaration that declares it, never its spelling, so there is
    /// no same-spelling fallback across rows).
    pub(crate) fn subst_get(
        &self,
        env: &std::collections::HashMap<TypeId, TypeId>,
        t: TypeId,
    ) -> Option<TypeId> {
        env.get(&t).copied()
    }

    /// The interface descriptor's base trait id.
    pub(crate) fn iface_base(&self, iface_id: u32) -> IdentId {
        self.iface(iface_id).base
    }

    /// The interface's base display spelling (diagnostics).
    pub(crate) fn iface_display(&self, build: &Build, iface_id: u32) -> String {
        let base = self.iface_base(iface_id);
        self.iface_base_label(build, base).unwrap_or_else(|| {
            self.ifaces
                .get(iface_id as usize)
                .map(|f| f.name.text.to_string())
                .unwrap_or_default()
        })
    }

    /// The base spelling of a trait row, from its declared or carried
    /// label (never a reverse interner read).
    pub(crate) fn iface_base_label(&self, build: &Build, base: IdentId) -> Option<String> {
        if let Some(entry) = build.decls().iter().find(|d| {
            d.name.id == base && matches!(d.kind, crate::keyed::DeclSpec::Interface { .. })
        }) {
            return Some(entry.name.text.to_string());
        }
        self.ifaces
            .iter()
            .find(|f| f.base == base && f.args.is_empty())
            .map(|f| f.name.text.to_string())
    }

    /// Is this type the poison row (`TyKind::Err`)? A failing type
    /// resolution answers `TY_ERR` beside its diagnostic, so the cause
    /// is ALWAYS already on the diag list when this answers true — the
    /// quiet-audit law: every later lane that consults the type stays
    /// SILENT (a second diagnostic touching an Err would read as a
    /// false error, the poisoned-names law mirrored for types).
    pub(crate) fn is_err(&self, t: TypeId) -> bool {
        matches!(self.types.kind(t), TyKind::Err)
    }

    /// Is this type a generic parameter's placeholder row?
    pub(crate) fn is_placeholder(&self, t: TypeId) -> bool {
        let Some(row) = self.types.try_type_at(t) else {
            return false;
        };
        matches!(&row.kind, TyKind::Param { .. })
    }

    /// Does `t` mention one of `params` as a `Param` row anywhere in its
    /// structure (the hint lane's gate)?
    pub(crate) fn mentions(&self, t: TypeId, params: &[rut_ir::Name]) -> bool {
        self.mentions_depth(t, params, 32)
    }

    fn mentions_depth(&self, t: TypeId, params: &[rut_ir::Name], depth: u32) -> bool {
        if depth == 0 {
            return false;
        }
        let Some(row) = self.types.try_type_at(t) else {
            return false;
        };
        match &row.kind {
            TyKind::Param { name } => params.iter().any(|p| p.id == name.id),
            TyKind::Array { elem } | TyKind::Opt { elem } | TyKind::Future { elem } => {
                self.mentions_depth(*elem, params, depth - 1)
            }
            TyKind::Map { key, val } => {
                self.mentions_depth(*key, params, depth - 1)
                    || self.mentions_depth(*val, params, depth - 1)
            }
            TyKind::Fn { params: pp, ret } => {
                pp.iter()
                    .any(|&p| self.mentions_depth(p, params, depth - 1))
                    || self.mentions_depth(*ret, params, depth - 1)
            }
            TyKind::Struct { fields } => fields
                .iter()
                .any(|f| self.mentions_depth(f.ty, params, depth - 1)),
            TyKind::IfaceObj { args, .. } => args
                .iter()
                .any(|&a| self.mentions_depth(a, params, depth - 1)),
            _ => false,
        }
    }

    /// Does `t` mention any `Param` row (any placeholder) in its
    /// structure?
    pub(crate) fn mentions_placeholder(&self, t: TypeId) -> bool {
        self.mentions_placeholder_depth(t, 32)
    }

    fn mentions_placeholder_depth(&self, t: TypeId, depth: u32) -> bool {
        if depth == 0 {
            return false;
        }
        let Some(row) = self.types.try_type_at(t) else {
            return false;
        };
        match &row.kind {
            TyKind::Param { .. } => true,
            TyKind::Array { elem } | TyKind::Opt { elem } | TyKind::Future { elem } => {
                self.mentions_placeholder_depth(*elem, depth - 1)
            }
            TyKind::Map { key, val } => {
                self.mentions_placeholder_depth(*key, depth - 1)
                    || self.mentions_placeholder_depth(*val, depth - 1)
            }
            TyKind::Fn { params: pp, ret } => {
                pp.iter()
                    .any(|&p| self.mentions_placeholder_depth(p, depth - 1))
                    || self.mentions_placeholder_depth(*ret, depth - 1)
            }
            TyKind::Struct { fields } => fields
                .iter()
                .any(|f| self.mentions_placeholder_depth(f.ty, depth - 1)),
            TyKind::IfaceObj { args, .. } => args
                .iter()
                .any(|&a| self.mentions_placeholder_depth(a, depth - 1)),
            _ => false,
        }
    }

    /// The id of an imported module's exported trait, if the module used the
    /// name (the import-both gate). A generic trait has no uninstantiated
    /// id (`u32::MAX` sentinel).
    pub(crate) fn find_iface(&self, scope: &PkgScope, build: &Build, name: IdentId) -> Option<u32> {
        // a generic trait has no uninstantiated id (`u32::MAX` sentinel)
        if let Some(t) = build.find_iface(scope, name) {
            let id = self.decl_iface_id(t);
            return (id != u32::MAX).then_some(id);
        }
        // an imported module's exported trait — the name is
        // bound only when the module imported it (the gate)
        scope.find_foreign_trait(name).map(|t| t.id)
    }

    pub(crate) fn decl_ty(&self, entry: &crate::keyed::DeclEntry) -> TypeId {
        self.lookup_key(&crate::keyed::TypeKey::Decl {
            decl: entry.key.clone(),
            type_args: Vec::new(),
        })
        .unwrap_or(TY_ERR)
    }

    /// Substitute a key's placeholder leaves through a placeholder-row
    /// environment (`placeholder TypeId -> concrete TypeId`).
    pub(crate) fn subst_key_env(
        &self,
        key: &TypeKey,
        env: &std::collections::HashMap<TypeId, TypeId>,
    ) -> TypeKey {
        match key {
            TypeKey::GenericParam(_) => {
                if let Some(pid) = self.lookup_key(key) {
                    if let Some(arg) = env.get(&pid) {
                        return self.key_of(*arg);
                    }
                }
                key.clone()
            }
            TypeKey::Decl { decl, type_args } => TypeKey::Decl {
                decl: decl.clone(),
                type_args: type_args
                    .iter()
                    .map(|k| self.subst_key_env(k, env))
                    .collect(),
            },
            TypeKey::Array(e) => TypeKey::Array(Box::new(self.subst_key_env(e, env))),
            TypeKey::Opt(e) => TypeKey::Opt(Box::new(self.subst_key_env(e, env))),
            TypeKey::Map(k, v) => TypeKey::Map(
                Box::new(self.subst_key_env(k, env)),
                Box::new(self.subst_key_env(v, env)),
            ),
            TypeKey::Tuple(ts) => {
                TypeKey::Tuple(ts.iter().map(|k| self.subst_key_env(k, env)).collect())
            }
            TypeKey::Fn { params, ret } => TypeKey::Fn {
                params: params.iter().map(|k| self.subst_key_env(k, env)).collect(),
                ret: Box::new(self.subst_key_env(ret, env)),
            },
            TypeKey::Future(e) => TypeKey::Future(Box::new(self.subst_key_env(e, env))),
            TypeKey::IfaceObj(ik) => TypeKey::IfaceObj(self.subst_iface_key_env(ik, env)),
            TypeKey::Fixed(_)
            | TypeKey::CaptureCell { .. }
            | TypeKey::Derived { .. }
            | TypeKey::Member { .. } => key.clone(),
        }
    }

    pub(crate) fn subst_iface_key_env(
        &self,
        key: &IfaceKey,
        env: &std::collections::HashMap<TypeId, TypeId>,
    ) -> IfaceKey {
        let IfaceKey::Decl { decl, type_args } = key;
        IfaceKey::Decl {
            decl: decl.clone(),
            type_args: type_args
                .iter()
                .map(|k| self.subst_key_env(k, env))
                .collect(),
        }
    }

    /// Resolve an interface key to its local descriptor id, minting a
    /// generic instantiation when needed.
    pub(crate) fn resolve_iface_key_id(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TypeAsker,
        key: &IfaceKey,
    ) -> Option<u32> {
        if let Some(id) = self.lookup_iface_key(key) {
            return Some(id);
        }
        let IfaceKey::Decl { decl, type_args } = key;
        let base_ident =
            self.ifaces()
                .iter()
                .enumerate()
                .find_map(|(i, f)| match self.iface_key(i as u32) {
                    Some(IfaceKey::Decl { decl: d, .. }) if d == decl => Some(f.base),
                    _ => None,
                })?;
        let mut arg_ids = Vec::with_capacity(type_args.len());
        for k in type_args {
            arg_ids.push(self.lookup_key(k)?);
        }
        Some(self.mk_iface_inst(build, scope, names, ask, base_ident, arg_ids))
    }

    pub(crate) fn decl_iface_id(&self, entry: &crate::keyed::DeclEntry) -> u32 {
        self.lookup_iface_key(&crate::keyed::IfaceKey::Decl {
            decl: entry.key.clone(),
            type_args: Vec::new(),
        })
        .unwrap_or(u32::MAX)
    }

    /// The interface descriptor at `id` — the table's row.
    pub(crate) fn iface(&self, id: u32) -> &IfaceDesc {
        &self.ifaces[id as usize]
    }

    /// Resolve a signature type under `env`, with `self_ty` spelling the
    /// method's `Self` (the declaring type inside a type body). Bare
    /// `Self` outside a type body is the caller's diagnostic. The driver's
    /// exports build resolves exported methods' template signatures
    /// through this (the `#<param>` placeholder env).
    ///
    /// The hidden-layout law's one synthesized field: an intrinsic
    /// struct carries exactly one private `opaque` slot at index 0; the
    /// AST and the source show no field (the engine mints by type name +
    /// this slot).
    pub(crate) fn intrinsic_hidden_field(&mut self, names: &mut Interner) -> FieldInfo {
        FieldInfo {
            name: super::mint(names, "h"),
            ty: TY_OPAQUE,
            vis: FieldVis::Private,
            is_const: false,
        }
    }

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
    #[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
    pub(crate) fn resolve(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TypeAsker,
        m: ModuleId,
        node: TyRef,
        env: &[(rut_ir::Name, TypeId)],
        self_ty: Option<TypeId>,
    ) -> TypeId {
        // an annotation that names no env ident is ENV-INDEPENDENT: keyed
        // once, answered once — the partial-env read and the completed-env
        // read are one question
        let key_env: Vec<(rut_ir::Name, TypeId)> = if self.mentions_any(scope, m, node, env) {
            env.to_vec()
        } else {
            Vec::new()
        };
        // the memo key files the annotation node under the package and
        // module it resolves in — the key names the declaration's slot
        // (L7), like every stored shape
        let key = (
            scope.in_pkg(InFile::new(m, node).map(|t| t.any())),
            key_env,
            self_ty,
            m,
        );
        if let Some(&t) = self.sig_memo.get(&key) {
            return t;
        }
        let t = self.resolve_sig_ty_deep(build, scope, names, ask, m, node, env, self_ty);
        self.sig_memo.insert(key, t);
        t
    }

    /// Does the annotation subtree name any of the env's idents? The
    /// env's idents are exactly the names the substitution could
    /// rebind; a leaf that spells none of them resolves identically
    /// under any env. The walk covers the annotation's own names only
    /// (annotation nodes are tiny): path segments, their generic
    /// arguments, and the structural containers.
    fn mentions_any(
        &self,
        scope: &PkgScope,
        m: ModuleId,
        node: TyRef,
        env: &[(rut_ir::Name, TypeId)],
    ) -> bool {
        match node {
            TyRef::Path(h) => h.get(scope.ast(m)).segs.iter().any(|seg| {
                env.iter().any(|(g, _)| g.id == seg.name.ident)
                    || seg
                        .generics
                        .iter()
                        .any(|g| self.mentions_any(scope, m, *g, env))
            }),
            TyRef::Self_(_) | TyRef::Error(_) => false,
            TyRef::Fn(h) => {
                let n = h.get(scope.ast(m));
                n.params
                    .iter()
                    .any(|p| self.mentions_any(scope, m, *p, env))
                    || n.ret.is_some_and(|r| self.mentions_any(scope, m, r, env))
            }
            TyRef::Opt(h) => self.mentions_any(scope, m, h.get(scope.ast(m)).inner, env),
            TyRef::Array(h) => self.mentions_any(scope, m, h.get(scope.ast(m)).elem, env),
            TyRef::Tuple(h) => h
                .get(scope.ast(m))
                .elems
                .iter()
                .any(|e| self.mentions_any(scope, m, *e, env)),
            TyRef::Union(h) => h
                .get(scope.ast(m))
                .elems
                .iter()
                .any(|e| self.mentions_any(scope, m, *e, env)),
        }
    }

    /// Signature resolution with `Self` handled at ANY structural depth —
    /// `fn decode(r) -> (?Self, ?E)` spells Self inside a PAIR (the
    /// rut-json batch phase 1, gap 2's signature half). Bare `Self`
    /// binds `self_ty`; structure (`?`, tuples, arrays) recurses; leaves
    /// fall through to the leaf match below — the private half of
    /// [`Types::resolve`].
    #[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
    pub(crate) fn resolve_sig_ty_deep(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TypeAsker,
        m: ModuleId,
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
            TyRef::Path(h) if is_self(&h.get(scope.ast(m)).segs) => {
                if let Some(t) = self_ty {
                    return t;
                }
            }
            TyRef::Opt(h) => {
                let inner = h.get(scope.ast(m)).inner;
                let inner_self = match inner {
                    TyRef::Self_(_) => true,
                    TyRef::Path(ih) => is_self(&ih.get(scope.ast(m)).segs),
                    _ => false,
                };
                if inner_self {
                    if let Some(t) = self_ty {
                        let elem = t;
                        return TypeComposing::opt(elem).intern(self, names);
                    }
                }
                let elem =
                    self.resolve_sig_ty_deep(build, scope, names, ask, m, inner, env, self_ty);
                return TypeComposing::opt(elem).intern(self, names);
            }
            TyRef::Tuple(h) => {
                let mut etys = Vec::new();
                for e in h.get(scope.ast(m)).elems.clone() {
                    etys.push(
                        self.resolve_sig_ty_deep(build, scope, names, ask, m, e, env, self_ty),
                    );
                }
                return TypeComposing::tuple(etys).intern(self, names);
            }
            TyRef::Array(h) => {
                let et = self.resolve_sig_ty_deep(
                    build,
                    scope,
                    names,
                    ask,
                    m,
                    h.get(scope.ast(m)).elem,
                    env,
                    self_ty,
                );
                return TypeComposing::array(et).intern(self, names);
            }
            _ => {}
        }
        self.resolve_leaf(build, scope, names, ask, m, node, env)
    }

    /// The LEAF resolver — the deep walk's fallthrough (the private
    /// half's plain arm): primitives, builtins, user types (including
    /// generic structs), interface objects, fn types; naming-position
    /// resolution.
    #[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
    fn resolve_leaf(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TypeAsker,
        m: ModuleId,
        node: TyRef,
        env: &[(rut_ir::Name, TypeId)],
    ) -> TypeId {
        let sp = scope.at_any(m, node.any());
        match node {
            TyRef::Fn(h) => {
                let (params, ret) = {
                    let n = h.get(scope.ast(m));
                    (n.params.clone(), n.ret)
                };
                let mut ptys = Vec::new();
                for p in params {
                    ptys.push(self.resolve_sig_ty_deep(build, scope, names, ask, m, p, env, None));
                }
                // an omitted return is STRUCTURE (`None`) — the nil row,
                // exactly what the parse's synthesized path spelled
                let rty = match ret {
                    Some(r) => self.resolve_sig_ty_deep(build, scope, names, ask, m, r, env, None),
                    None => TY_NIL,
                };
                TypeComposing::fn_(ptys, rty).intern(self, names)
            }
            TyRef::Opt(h) => {
                let elem = self.resolve_sig_ty_deep(
                    build,
                    scope,
                    names,
                    ask,
                    m,
                    h.get(scope.ast(m)).inner,
                    env,
                    None,
                );
                TypeComposing::opt(elem).intern(self, names)
            }
            TyRef::Array(h) => {
                // `[T]` — the array type: grammar-spelled,
                // resolved directly, no export row behind it
                let elem = self.resolve_sig_ty_deep(
                    build,
                    scope,
                    names,
                    ask,
                    m,
                    h.get(scope.ast(m)).elem,
                    env,
                    None,
                );
                TypeComposing::array(elem).intern(self, names)
            }
            TyRef::Tuple(h) => {
                let mut etys = Vec::new();
                for e in h.get(scope.ast(m)).elems.clone() {
                    etys.push(self.resolve_sig_ty_deep(build, scope, names, ask, m, e, env, None));
                }
                TypeComposing::tuple(etys).intern(self, names)
            }
            TyRef::Union { .. } => {
                // a union in a value position (bound-only)
                build.err(
                    sp,
                    "a union type is bound-only — unions are legal only in `requires` bounds and union aliases",
                );
                // the poison law: TY_ERR beside its diag — quiet in
                // every lane, never checked as a real type (the
                // TcResult law's in-table half)
                TY_ERR
            }
            TyRef::Self_(_) => {
                // the sig lane binds `Self` (resolve_sig_ty_deep); reaching
                // the ordinary resolver means no enclosing type — the
                // old SELF_TY-path diagnostic stands
                build.err(sp, "`Self` is only valid inside a type body");
                TY_ERR
            }
            TyRef::Error(_) => {
                // a broken tree never lowers — the compile lanes refuse
                // on !ast.is_clean() first; unreachable in practice
                build.err(sp, "malformed type");
                TY_ERR
            }
            TyRef::Path(h) => {
                let segs = h.get(scope.ast(m)).segs.clone();
                if segs.len() > 1 {
                    return self.resolve_qualified_ty(build, scope, names, ask, m, &segs, sp, env);
                }
                let seg = &segs[0];
                let name = seg.name.ident;
                // generic param?
                if seg.generics.is_empty() {
                    if let Some((_, t)) = env.iter().rev().find(|(p, _)| p.id == name) {
                        return *t;
                    }
                }
                // the keyed primitive head — boot vocabulary, never a
                // user type (the key-admission law lands with the map
                // type lane)
                if name == sym::MAP {
                    return match seg.generics.as_slice() {
                        [k, v] => {
                            let key = self
                                .resolve_sig_ty_deep(build, scope, names, ask, m, *k, env, None);
                            let val = self
                                .resolve_sig_ty_deep(build, scope, names, ask, m, *v, env, None);
                            if !self.map_key_ok(key) {
                                if self.map_key_instantiation.is_some() {
                                    // a template field resolving under
                                    // the instantiation's concrete args:
                                    // mint the row and let
                                    // `check_map_field_keys` report at
                                    // the instantiation's own span
                                    return TypeComposing::map(key, val).intern(self, names);
                                }
                                let msg = self.map_key_err(key);
                                build.err(sp, msg);
                                return TY_ERR;
                            }
                            TypeComposing::map(key, val).intern(self, names)
                        }
                        _ => {
                            build.err(sp, "`map` takes two type arguments (`map<K, V>`)");
                            TY_ERR
                        }
                    };
                }
                // primitives & builtins — names compare as symbols
                let prim = sym::primitive_ty(name);
                if let Some(p) = prim {
                    if !seg.generics.is_empty() {
                        build.err(
                            sp,
                            format!("`{}` takes no type arguments", scope.spelling(m, seg.name)),
                        );
                    }
                    return p;
                }
                // `Weak<T>` resolves like every prelude struct now —
                // the pre-weak M5 stub ("not supported in this build") that
                // pre-reserved the name is gone; the gated prelude structs
                // (`Weak`, `StackTrace`, `DisposalContext`, …) bind under
                // the ordinary imported-exports path: only once the unit's
                // `import` bound the name (the primitives — `opaque`, `[T]`'s
                // `TyArray` — bind in every unit without it).
                // An imported prelude struct is action, never ambient: it binds in
                // the file whose import wrote it (the per-file binding law),
                // while the name prelude (the primitive items) binds
                // everywhere.
                // `opaque` is the erasure primitive — ambient by kind,
                // a boot row (a declared/imported type of the same name
                // shadows it, RFC 0005)
                if name == sym::OPAQUE
                    && build.find_data(scope, name).is_none()
                    && scope.find_foreign_type(m, name).is_none()
                {
                    if !seg.generics.is_empty() {
                        build.err(sp, "`opaque` takes no type arguments");
                        return TY_ERR;
                    }
                    return TY_OPAQUE;
                }
                // `Future<T>` is the engine's own type kind (the
                // parked-stack law): wherever the name names the
                // engine's `Future` — a builtin import binding, the
                // carried prelude template, or the engine tree's OWN
                // intrinsic generic struct (local, or reached through
                // an own-package import) — the resolver
                // composes the row structurally at the element —
                // exactly the `map<K, V>` precedent. No generic-struct
                // instantiation, no hidden slot. Exactly one
                // parameter.
                if name == sym::FUTURE && self.engine_future(scope, build, m, name) {
                    return match seg.generics.as_slice() {
                        [g] => {
                            let elem = self
                                .resolve_sig_ty_deep(build, scope, names, ask, m, *g, env, None);
                            TypeComposing::future(elem).intern(self, names)
                        }
                        _ => {
                            build.err(
                                sp,
                                "`Future<T>` takes exactly one type parameter — the answer type",
                            );
                            TY_ERR
                        }
                    };
                }
                {
                    // user types — LOCAL decls resolve in the module
                    // asked from only (a bare name from another module
                    // falls through and diagnoses with the qualified
                    // spelling)
                    if let Some(e) = build.enum_in(scope, m, name).cloned() {
                        if !seg.generics.is_empty() {
                            build.err(
                                sp,
                                format!(
                                    "enum `{}` takes no type arguments",
                                    scope.spelling(m, seg.name)
                                ),
                            );
                        }
                        if matches!(e.kind, DeclSpec::Enum { .. }) {
                            return self.decl_ty(&e);
                        }
                    }
                    if let Some(d) = build.data_in(scope, m, name).cloned() {
                        let DeclSpec::Struct { generics, .. } = &d.kind else {
                            return TY_ERR;
                        };
                        if generics.is_empty() {
                            if !seg.generics.is_empty() {
                                build.err(
                                    sp,
                                    format!(
                                        "`{}` takes no type arguments",
                                        scope.spelling(m, seg.name)
                                    ),
                                );
                            }
                            return self.decl_ty(&d);
                        }
                        if seg.generics.len() != generics.len() {
                            build.err(
                                sp,
                                format!(
                                    "`{}` takes {} type argument(s), {} given",
                                    scope.spelling(m, seg.name),
                                    generics.len(),
                                    seg.generics.len()
                                ),
                            );
                            return TY_ERR;
                        }
                        let args: Vec<TypeId> = seg
                            .generics
                            .iter()
                            .map(|g| {
                                self.resolve_sig_ty_deep(build, scope, names, ask, m, *g, env, None)
                            })
                            .collect();
                        return self.instantiate(scope, build, names, ask, name, args, sp);
                    }
                    // an own-package import binding (the intra-package
                    // import): the name resolves through the TARGET
                    // module's decls — the same rungs the qualified leaf
                    // rides (generics and the crossing predicate included)
                    if let Some(target) = scope.own_import_target(m, name) {
                        let leaf = PathSeg {
                            name: seg.name,
                            generics: seg.generics.clone(),
                        };
                        return self.resolve_qualified_leaf_ty(
                            build, scope, names, ask, m, target, &leaf, sp, env,
                        );
                    }
                    // the removed engine-contract names (v20): a spelled
                    // `Disposal` in type position names its marker; a
                    // spelled `Iterable` reads the sequence hint.
                    // (`Future` resolves through the native-type match
                    // above when bound; unbound it falls to the
                    // use-gate's scope fix like any gated name.)
                    if name == sym::ITERABLE || name == sym::DISPOSAL {
                        if let Some(msg) = self.engine_contract_head_error(name) {
                            build.err(sp, msg);
                            return TY_ERR;
                        }
                    }
                    if let Some(tentry) = build.iface_in(scope, m, name).cloned() {
                        // an interface name in type position IS the
                        // object type — the bare name spells it
                        let DeclSpec::Interface {
                            generics: igeners, ..
                        } = &tentry.kind
                        else {
                            return TY_ERR;
                        };
                        let tid = self.decl_iface_id(&tentry);
                        if seg.generics.is_empty() {
                            if tid == u32::MAX {
                                build.err(sp, format!(
                                        "generic interface `{}` needs type arguments (e.g. `{}<i32>`)",
                                        scope.spelling(m, seg.name),
                                        scope.spelling(m, seg.name)
                                    ));
                                return TY_ERR;
                            }
                            return TypeComposing::iface_obj(tid).intern(self, names);
                        }
                        if seg.generics.len() != igeners.len() {
                            build.err(
                                sp,
                                format!(
                                    "`{}` takes {} type argument(s), {} given",
                                    scope.spelling(m, seg.name),
                                    igeners.len(),
                                    seg.generics.len()
                                ),
                            );
                            return TY_ERR;
                        }
                        let args: Vec<TypeId> = seg
                            .generics
                            .iter()
                            .map(|g| {
                                self.resolve_sig_ty_deep(build, scope, names, ask, m, *g, env, None)
                            })
                            .collect();
                        // the trait's signatures re-resolve from ITS
                        // module's AST — the filed decl's own file
                        let id = self.mk_iface_inst(build, scope, names, ask, name, args);
                        return TypeComposing::iface_obj(id).intern(self, names);
                    }
                    // an imported module's exported interface:
                    // the object type here, exactly like a declared
                    // one. A GENERIC head instantiates the carried
                    // placeholder descriptor — the interface's shape
                    // arrives with the exports, so the spelling dispatches
                    // by the existing law (single concrete origin ⇒
                    // static, merged origins ⇒ vtable). The NAME
                    // gate is per file (the per-file binding law):
                    // the trait table itself stays unit-global (an
                    // implement may live in another file), so the
                    // strict per-file import check arms the rung.
                    if scope.import_bound_in_file(m, name) {
                        if let Some(ext) = scope.find_foreign_trait(name).cloned() {
                            if seg.generics.is_empty() && ext.generics == 0 {
                                return TypeComposing::iface_obj(ext.id).intern(self, names);
                            }
                            if seg.generics.is_empty() {
                                build.err(
                                    sp,
                                    format!(
                                    "generic interface `{}` needs type arguments (e.g. `{}<i32>`)",
                                    scope.spelling(m, seg.name),
                                    scope.spelling(m, seg.name)
                                ),
                                );
                                return TY_ERR;
                            }
                            if seg.generics.len() != ext.generics {
                                build.err(
                                    sp,
                                    format!(
                                        "`{}` takes {} type argument(s), {} given",
                                        scope.spelling(m, seg.name),
                                        ext.generics,
                                        seg.generics.len()
                                    ),
                                );
                                return TY_ERR;
                            }
                            let args: Vec<TypeId> = seg
                                .generics
                                .iter()
                                .map(|g| {
                                    self.resolve_sig_ty_deep(
                                        build, scope, names, ask, m, *g, env, None,
                                    )
                                })
                                .collect();
                            let id =
                                self.mint_foreign_iface_inst(build, scope, names, ask, name, args);
                            return TypeComposing::iface_obj(id).intern(self, names);
                        }
                    }
                    // imported type: the exporter's
                    // scope-qualified id; link rebases it
                    // imported generic template: unit-global by law
                    // (the impl/inst machinery reads it across
                    // files), so the strict per-file import check
                    // arms the rung — the template binds for the
                    // files whose `import` named it.
                    if scope.import_bound_in_file(m, name) {
                        if let Some(g) = scope.foreign_generics_of().get(&name).cloned() {
                            // a linked generic: the consumer spells the
                            // instantiation, the declaring package owns
                            // it — ask the package's placement door for the row
                            // and its bodies
                            if seg.generics.len() != g.params.len() {
                                build.err(
                                    sp,
                                    format!(
                                        "`{}` takes {} type argument(s), {} given",
                                        scope.spelling(m, seg.name),
                                        g.params.len(),
                                        seg.generics.len()
                                    ),
                                );
                                return TY_ERR;
                            }
                            let args: Vec<TypeId> = seg
                                .generics
                                .iter()
                                .map(|g| {
                                    self.resolve_sig_ty_deep(
                                        build, scope, names, ask, m, *g, env, None,
                                    )
                                })
                                .collect();
                            return self.instantiate(scope, build, names, ask, name, args, sp);
                        }
                    }
                    // imported type: the exporter's scope-qualified id;
                    // link rebases it. The per-file key IS the gate —
                    // a file that wrote no `import` of the name misses
                    // here and falls through.
                    if let Some(t) = scope.find_foreign_type(m, name) {
                        if !seg.generics.is_empty() {
                            build.err(
                                sp,
                                format!(
                                    "imported type `{}` takes no type arguments",
                                    scope.spelling(m, seg.name)
                                ),
                            );
                        }
                        return t;
                    }
                    // a local type alias: transparent — the
                    // name binds the target's id. A union alias errors
                    // here: unions are bound-only. The verdict settles
                    // in pass 1b; a later reader reads the memo.
                    if build.alias_in(scope, m, name).is_some() {
                        self.validate_alias(build, scope, names, ask, name);
                        let aentry = build.alias_in(scope, m, name).cloned();
                        if !seg.generics.is_empty() {
                            build.err(
                                sp,
                                format!(
                                    "alias `{}` takes no type arguments — aliases are non-generic",
                                    scope.spelling(m, seg.name)
                                ),
                            );
                        }
                        return match aentry.as_ref().map(|a| &a.kind) {
                            Some(DeclSpec::Alias {
                                target: crate::keyed::AliasTarget::Type(k),
                            }) => self.lookup_key(k).unwrap_or_else(|| {
                                build.err(
                                    sp,
                                    format!(
                                        "alias `{}` did not resolve to a placed type",
                                        scope.spelling(m, seg.name)
                                    ),
                                );
                                TY_ERR
                            }),
                            Some(DeclSpec::Alias { .. }) => {
                                build.err(
                                    sp,
                                    format!(
                                        "`{}` is a union alias — unions are bound-only, legal only in `requires` bounds",
                                        scope.spelling(m, seg.name)
                                    ),
                                );
                                TY_ERR
                            }
                            _ => TY_ERR,
                        };
                    }
                    if name == sym::SELF_TY {
                        build.err(sp, "`Self` is only valid inside a type body");
                        return TY_ERR;
                    }
                    let msg = scope
                        .builtin_spelling_err(m, seg.name)
                        .or_else(|| scope.not_in_prelude_scope(m, seg.name))
                        .or_else(|| scope.use_elsewhere_hint(m, seg.name))
                        .or_else(|| scope.elsewhere_hint(m, seg.name))
                        .unwrap_or_else(|| {
                            format!("unknown type `{}`", scope.spelling(m, seg.name))
                        });
                    build.err(sp, msg);
                    TY_ERR
                }
            }
        }
    }

    // ---- qualified type paths (file modules, phase 3) ----

    /// A multi-seg type path (`layout::Column`): the namespace walk
    /// first — the head names a namespace this file imported, the
    /// interior segments walk namespace re-export children (each step
    /// gated by the crossing predicate), and the leaf must be a decl
    /// of the resolved module, visible under the crossing predicate.
    /// The fallbacks keep today's order AFTER the walk: a head naming
    /// a package is the spelling positions refuse (S7 — the diagnostic
    /// names the import fix); anything else is the plain unknown type.
    #[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
    fn resolve_qualified_ty(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TypeAsker,
        m: ModuleId,
        segs: &[PathSeg],
        sp: ModuleFileSpan,
        env: &[(rut_ir::Name, TypeId)],
    ) -> TypeId {
        let head_sp = segs[0].name;
        if segs[..segs.len() - 1]
            .iter()
            .any(|s| !s.generics.is_empty())
        {
            build.err(sp, "type arguments are not valid on a namespace segment");
            return TY_ERR;
        }
        if let Some(head_mod) = scope.resolve_ns_head(m, head_sp) {
            let leaf = segs.last().expect("path has segments");
            let interior = &segs[1..segs.len() - 1];
            match scope.walk_ns_path(m, head_mod, interior) {
                Ok(walked) => {
                    return self.resolve_qualified_leaf_ty(
                        build, scope, names, ask, m, walked, leaf, sp, env,
                    )
                }
                Err((bad, walked)) => {
                    let at = if walked == ModuleId::ROOT {
                        scope.spelling(m, head_sp).to_string()
                    } else {
                        scope.modules().name(walked)
                    };
                    let bad_label = scope.spelling(m, bad).to_string();
                    build.err(
                        sp,
                        format!(
                            "`{bad_label}` is not a namespace under `{at}` — only namespace re-exports extend a qualified path"
                        ),
                    );
                    return TY_ERR;
                }
            }
        }
        // the dep-namespace lane: a namespace a dep `import` bound
        // (`import { reflect } from "builtin"; let v: reflect::Value`)
        // — the binding's DepMod tree carries the surface's type rows;
        // the walk descends namespace children exactly like the call
        // lane's
        if let Some(mut dm) = scope.find_foreign_mod(m, head_sp.ident) {
            // the gated tombstone on the HEAD surface: the namespace is
            // a capability this unit never declared
            if let Some(key) = dm.gated {
                build.err(sp, crate::pkg::scope::gate_msg(key));
                return TY_ERR;
            }
            let walked = |up_to: usize| -> String {
                segs[..up_to]
                    .iter()
                    .map(|sg| scope.spelling(m, sg.name).to_string())
                    .collect::<Vec<_>>()
                    .join("::")
            };
            let mut bad: Option<(&rut_ast::PathSeg, String)> = None;
            // the INTERIOR segments walk namespace children; the leaf
            // is the member (`ns::inner::Type`) — the last segment
            // never walks (fn_value.rs's `take(segs.len() - 2)` twin)
            for (i, seg) in segs
                .iter()
                .enumerate()
                .skip(1)
                .take(segs.len().saturating_sub(2))
            {
                match dm.children.get(&seg.name.ident).cloned() {
                    Some(child) => {
                        // the gated tombstone: the child is a capability
                        // surface this unit never declared — the gate
                        // message renders from the row's key
                        if let Some(key) = child.gated {
                            build.err(sp, crate::pkg::scope::gate_msg(key));
                            return TY_ERR;
                        }
                        dm = child;
                    }
                    None => {
                        bad = Some((seg, walked(i)));
                        break;
                    }
                }
            }
            if let Some((seg, at)) = bad {
                build.err(
                    sp,
                    format!(
                        "`{}` is not a namespace of `{at}` — only namespace re-exports extend a namespace path",
                        scope.spelling(m, seg.name)
                    ),
                );
                return TY_ERR;
            }
            let leaf = segs.last().expect("path has segments");
            let path = walked(segs.len());
            if let Some(&t) = dm.types.get(&leaf.name.ident) {
                if !leaf.generics.is_empty() {
                    build.err(sp, format!("`{}` takes no type arguments", path));
                    return TY_ERR;
                }
                return t;
            }
            if let Some(g) = dm.generic_types.get(&leaf.name.ident).cloned() {
                if leaf.generics.is_empty() {
                    build.err(
                        sp,
                        format!(
                            "`{path}` is a generic type — spell the type arguments (`{}<…>`)",
                            path
                        ),
                    );
                    return TY_ERR;
                }
                if leaf.generics.len() != g.params.len() {
                    build.err(
                        sp,
                        format!(
                            "`{path}` takes {} type argument(s), {} given",
                            g.params.len(),
                            leaf.generics.len()
                        ),
                    );
                    return TY_ERR;
                }
                let args: Vec<TypeId> = leaf
                    .generics
                    .iter()
                    .map(|gt| self.resolve_sig_ty_deep(build, scope, names, ask, m, *gt, env, None))
                    .collect();
                return self.instantiate_foreign_template(
                    scope,
                    build,
                    names,
                    ask,
                    &g,
                    leaf.name.ident,
                    args,
                    sp,
                );
            }
            build.err(sp, format!("unknown type `{path}`"));
            return TY_ERR;
        }
        // a package's name as the head: packages are imported, never
        // spelled as heads — the S7 refusal names the fix
        if let Some(msg) = scope.pkg_head_refusal(m, head_sp) {
            build.err(sp, msg);
            return TY_ERR;
        }
        build.err(sp, format!("unknown type `{}`", seg_str(scope, m, segs)));
        TY_ERR
    }

    /// The leaf of a qualified type path: a decl of module `m` (the
    /// path the segments walked), visible from `from` under the
    /// crossing predicate. Resolves exactly like the same decl would
    /// bare in its own module — generics and aliases included.
    #[allow(clippy::too_many_arguments)] // the arity IS the walk's shape — plumbing, not an API to nest
    fn resolve_qualified_leaf_ty(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TypeAsker,
        from: ModuleId,
        m: ModuleId,
        leaf: &PathSeg,
        sp: ModuleFileSpan,
        env: &[(rut_ir::Name, TypeId)],
    ) -> TypeId {
        let name = leaf.name.ident;
        let name_sp = leaf.name;
        let generics = &leaf.generics;
        let m_key = scope.modules().name(m);
        // the decl must live in `m` — else the leaf-not-found error
        // naming the namespace (and where the name does live, with the
        // import that binds it, if anywhere)
        let e_entry = build.enum_in(scope, m, name).cloned();
        let d_entry = build.data_in(scope, m, name).cloned();
        let i_entry = build.iface_in(scope, m, name).cloned();
        let a_entry = build.alias_in(scope, m, name).cloned();
        let found =
            e_entry.is_some() || d_entry.is_some() || i_entry.is_some() || a_entry.is_some();
        if !found {
            let msg = match scope.type_home(name) {
                Some(home) => {
                    let home_key = scope.modules().name(home);
                    let spec = if home_key.is_empty() {
                        "@".to_string()
                    } else {
                        format!("@/{home_key}")
                    };
                    format!(
                        "`{}` is not declared in `{m_key}` — it lives in `{}` — import it: `import {{ {} }} from \"{spec}\"`",
                        scope.spelling(from, name_sp),
                        scope.modules().module_path(home),
                        scope.spelling(from, name_sp)
                    )
                }
                None => format!(
                    "`{}` is not declared in `{m_key}`",
                    scope.spelling(from, name_sp)
                ),
            };
            build.err(sp, msg);
            return TY_ERR;
        }
        // the crossing predicate: the decl's tier vs the caller
        let vis = e_entry
            .as_ref()
            .or(d_entry.as_ref())
            .or(i_entry.as_ref())
            .or(a_entry.as_ref())
            .map(|e| e.vis)
            .unwrap_or(Vis::Self_);
        let home = m;
        if !scope.vis_crosses(from, home, vis) {
            let n = scope.spelling(from, name_sp);
            let hint = scope.vis_hint(n, from, home, vis);
            build.err(sp, format!("`{m_key}::{n}` — {hint}"));
            return TY_ERR;
        }
        // resolve per kind — the same arms the bare ladder runs
        if let Some(e) = e_entry {
            if !generics.is_empty() {
                build.err(
                    sp,
                    format!(
                        "enum `{}` takes no type arguments",
                        scope.spelling(from, name_sp)
                    ),
                );
            }
            return self.decl_ty(&e);
        }
        if let Some(d) = d_entry {
            let DeclSpec::Struct { generics: sgen, .. } = &d.kind else {
                return TY_ERR;
            };
            if sgen.is_empty() {
                if !generics.is_empty() {
                    build.err(
                        sp,
                        format!(
                            "`{}` takes no type arguments",
                            scope.spelling(from, name_sp)
                        ),
                    );
                }
                return self.decl_ty(&d);
            }
            if generics.len() != sgen.len() {
                build.err(
                    sp,
                    format!(
                        "`{}` takes {} type argument(s), {} given",
                        scope.spelling(from, name_sp),
                        sgen.len(),
                        generics.len()
                    ),
                );
                return TY_ERR;
            }
            let args: Vec<TypeId> = generics
                .iter()
                .map(|g| self.resolve_sig_ty_deep(build, scope, names, ask, from, *g, env, None))
                .collect();
            return self.instantiate(scope, build, names, ask, name, args, sp);
        }
        if let Some(tentry) = i_entry {
            let DeclSpec::Interface {
                generics: igeners, ..
            } = &tentry.kind
            else {
                return TY_ERR;
            };
            let tid = self.decl_iface_id(&tentry);
            if generics.is_empty() {
                if tid == u32::MAX {
                    build.err(
                        sp,
                        format!(
                            "generic interface `{}` needs type arguments (e.g. `{}<i32>`)",
                            scope.spelling(from, name_sp),
                            scope.spelling(from, name_sp)
                        ),
                    );
                    return TY_ERR;
                }
                return TypeComposing::iface_obj(tid).intern(self, names);
            }
            if generics.len() != igeners.len() {
                build.err(
                    sp,
                    format!(
                        "`{}` takes {} type argument(s), {} given",
                        scope.spelling(from, name_sp),
                        igeners.len(),
                        generics.len()
                    ),
                );
                return TY_ERR;
            }
            let args: Vec<TypeId> = generics
                .iter()
                .map(|g| self.resolve_sig_ty_deep(build, scope, names, ask, from, *g, env, None))
                .collect();
            let id = self.mk_iface_inst(build, scope, names, ask, name, args);
            return TypeComposing::iface_obj(id).intern(self, names);
        }
        if a_entry.is_some() {
            self.validate_alias(build, scope, names, ask, name);
            if !generics.is_empty() {
                build.err(
                    sp,
                    format!(
                        "alias `{}` takes no type arguments — aliases are non-generic",
                        scope.spelling(from, name_sp)
                    ),
                );
            }
            let target = build.alias_in(scope, m, name).map(|a| a.kind.clone());
            return match target {
                Some(DeclSpec::Alias {
                    target: crate::keyed::AliasTarget::Type(k),
                }) => self.lookup_key(&k).unwrap_or_else(|| {
                    build.err(
                        sp,
                        format!(
                            "alias `{}` did not resolve to a placed type",
                            scope.spelling(from, name_sp)
                        ),
                    );
                    TY_ERR
                }),
                Some(DeclSpec::Alias { .. }) => {
                    build.err(
                        sp,
                        format!(
                            "`{}` is a union alias — unions are bound-only, legal only in `requires` bounds",
                            scope.spelling(from, name_sp)
                        ),
                    );
                    TY_ERR
                }
                _ => TY_ERR,
            };
        }
        unreachable!("leaf found above but no arm took it")
    }

    /// Settle an alias's target (pass 1b): each member must
    /// resolve as a type or trait — located early errors; forward refs
    /// are legal, a cycle (`type A = B; type B = A;`) diagnoses at the
    /// re-entered alias. The target resolves HERE, at the declaration —
    /// used or not (`type Foo = NotAType;` diagnoses even in a dead
    /// program); there is no deferring alias path. The verdict is the
    /// one-resolution law's memo (beside `sig_memo`): every alias
    /// validates before any field resolves, and a later reader — a
    /// body's type spelling included — reads the remembered answer;
    /// the scope stays a shared borrow here, so this door answers the
    /// body's lanes too.
    pub(crate) fn validate_alias(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TypeAsker,
        name: IdentId,
    ) {
        if scope.alias_done(name) {
            return;
        }
        let Some(entry) = build.find_alias(scope, name).cloned() else {
            return;
        };
        if scope.alias_visiting(name) {
            let sp = scope.files().module_file_span(entry.key.module);
            build.err(
                sp,
                format!(
                    "recursive type alias `{}` — an alias chain must end at a real type",
                    entry.name.text
                ),
            );
            scope.finish_alias(name);
            return;
        }
        scope.begin_alias(name);
        let any = rut_ast::AnyHandle {
            kind: entry.key.node.kind,
            idx: entry.key.node.idx,
        };
        let Some(h) = any.downcast::<rut_ast::AliasNode>() else {
            scope.finish_alias(name);
            return;
        };
        let ast = scope.ast(entry.key.module);
        let target = InFile::new(entry.key.module, h.get(ast).target);
        let resolved = match target.value {
            TyRef::Union(uh) => {
                let elems = uh.get(scope.ast(target.file)).elems.clone();
                let mut keys = Vec::new();
                for e in elems {
                    let t = self.resolve_sig_ty_deep(
                        build,
                        scope,
                        names,
                        ask,
                        target.file,
                        e,
                        &[],
                        None,
                    );
                    keys.push(self.key_of(t));
                }
                crate::keyed::AliasTarget::Union(keys)
            }
            _ => {
                let t = self.resolve_sig_ty_deep(
                    build,
                    scope,
                    names,
                    ask,
                    target.file,
                    target.value,
                    &[],
                    None,
                );
                crate::keyed::AliasTarget::Type(self.key_of(t))
            }
        };
        if let Some(e) = build.decl_mut(&entry.key) {
            e.kind = DeclSpec::Alias { target: resolved };
        }
        scope.finish_alias(name);
    }

    /// global trait-method slot id (assigned per trait
    /// instantiation; v1 non-generic ifaces only)
    pub(crate) fn iface_slot(&self, iface_id: u32, method: u32) -> Option<u32> {
        let mut slot = 0;
        for (i, t) in self.ifaces.iter().enumerate() {
            let open = self
                .iface_key(i as u32)
                .is_some_and(|k| k.mentions_generic_param());
            if open {
                continue;
            }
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
    // synthesized type names intern into the session's interner —
    // structural dedup keys on (name id, kind), and equal shapes always
    // intern equal name text, so the id compare in `TypeTable::intern`
    // stays sound. A shape is DESCRIBED (`TypeComposing`), then interned.

    /// The map's one key-admission predicate: the integer primitives,
    /// `bool`, `str`, and `bytes` have a stable equality contract; a
    /// float, record, or any other kind does not. The poison type and
    /// a placeholder pass silently (their own lane already diagnosed /
    /// has not yet substituted) — the placeholder rides the one
    /// kind-law door `is_placeholder`, whose doc carries the frame-row
    /// rationale this arm once re-spelled inline.
    pub(crate) fn map_key_ok(&self, key: TypeId) -> bool {
        if self.is_err(key) || self.is_placeholder(key) {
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
            self.table().type_at(key).name.text
        )
    }

    /// A host row's SHAPES → the type ids the program carries (L5c):
    /// the compile lane resolves each row's shape ONCE through here —
    /// `Elem(ty)` is its boot id, `Opt` the elem's row through the
    /// boot-row door (the one-lane table), `Tuple(n)` the next *n*
    /// nodes. The row lowering already refused every non-crossing
    /// shape, so a walk that cannot read its node is a miscompile,
    /// never a diagnostic.
    pub(crate) fn shape_ty(&mut self, s: &Shape, names: &mut Interner) -> TypeId {
        crate::pkg::state::composing::shape(s, &mut 0).intern(self, names)
    }
}

pub(crate) fn seg_str(scope: &PkgScope, m: ModuleId, segs: &[PathSeg]) -> String {
    segs.iter()
        .map(|s| scope.spelling(m, s.name).to_string())
        .collect::<Vec<_>>()
        .join("::")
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

// ---- the foreign rows on the type side (from state/foreigns.rs) ----

impl Types {
    /// The used struct whose inherent surface answers `name` on
    /// receiver `rt`, with the receiver's struct substitution: the
    /// row's target matches either the receiver's own id (a plain
    /// struct's foreign row) or the receiver's instantiation's TEMPLATE
    /// (a mirror instantiation of an imported generic — `inst_data` names
    /// the struct, `foreign_generics` its template). The substitution
    /// pairs the template's parameter names with the receiver's
    /// concrete arguments, in the row's own order.
    pub(crate) fn find_foreign_method(
        &self,
        scope: &PkgScope,
        rt: TypeId,
        name: IdentId,
    ) -> Option<InherentRow> {
        for (i, ih) in scope.foreign_inherents().iter().enumerate() {
            // the receiver names the struct: either directly (the plain
            // foreign row) or through its instantiation's decl name
            let (dname, cargs) = match self.inst_data.get(&rt) {
                Some((d, args)) => (Some(*d), args.clone()),
                None => (None, vec![]),
            };
            let template = dname
                .and_then(|d| scope.foreign_generic_template(d))
                .or_else(|| {
                    dname
                        .and_then(|d| scope.foreign_generics_of().get(&d))
                        .map(|g| g.template)
                });
            let hit = ih.target == rt || template.is_some_and(|t| t == ih.target);
            if !hit {
                continue;
            }
            if let Some(midx) = ih.methods.iter().position(|m| m.name.id == name) {
                let params = dname.and_then(|d| {
                    scope
                        .foreign_generics_of()
                        .get(&d)
                        .map(|g| g.params.clone())
                        .or_else(|| scope.foreign_generic_impl_params_of(d))
                });
                let subst = params
                    .unwrap_or_default()
                    .iter()
                    .cloned()
                    .zip(cargs.iter().cloned())
                    .collect();
                return Some((i, midx, subst));
            }
        }
        None
    }

    /// Does the imported struct surface provide `name` at all (the
    /// capability probe for union bounds and diagnostics)?
    pub(crate) fn has_foreign_method(&self, scope: &PkgScope, rt: TypeId, name: IdentId) -> bool {
        self.find_foreign_method(scope, rt, name).is_some()
    }

    /// Mark a type id bound from a used surface as intrinsic (v36) — the
    /// literal ban and the hidden-slot law read it. A generic template
    /// propagates the mark to its instantiations.
    pub(crate) fn record_intrinsic(&mut self, ty: TypeId) {
        self.intrinsic_types.insert(ty);
    }

    /// Is `ty` an intrinsic (engine-minted) type? A local decl answers
    /// through its `DeclSpec::Struct` linkage; an imported type answers through the
    /// bound export row's flag (generic instantiations inherit the
    /// template's mark).
    pub(crate) fn type_is_intrinsic(&self, scope: &PkgScope, build: &Build, ty: TypeId) -> bool {
        if self.intrinsic_types.contains(&ty) {
            return true;
        }
        if let Some((data, _)) = self.inst_data.get(&ty) {
            if let Some(entry) = build.find_data(scope, *data) {
                if matches!(
                    &entry.kind,
                    DeclSpec::Struct {
                        linkage: rut_ir::program::Linkage::Intrinsic,
                        ..
                    }
                ) {
                    return true;
                }
            }
        }
        build.decls().iter().any(|d| {
            matches!(
                &d.kind,
                DeclSpec::Struct {
                    linkage: rut_ir::program::Linkage::Intrinsic,
                    ..
                }
            ) && self.decl_ty(d) == ty
        })
    }

    /// Does the name `Future` name the engine's own future here?
    fn engine_future(&self, scope: &PkgScope, build: &Build, m: ModuleId, name: IdentId) -> bool {
        let intrinsic_generic = |d: &crate::keyed::DeclEntry| {
            matches!(
                &d.kind,
                DeclSpec::Struct {
                    generics,
                    linkage: rut_ir::program::Linkage::Intrinsic,
                    ..
                } if !generics.is_empty()
            )
        };
        scope.find_foreign_type(m, name).is_some()
            || build.data_in(scope, m, name).is_some_and(intrinsic_generic)
            || scope
                .own_import_target(m, name)
                .and_then(|target| build.data_in(scope, target, name))
                .is_some_and(intrinsic_generic)
    }

    /// The element of a `Future<E>` cell — the kind IS the element:
    /// the row is composed structurally (`TyKind::Future { elem }`),
    /// so the read is one match, never a map.
    pub(crate) fn future_elem(&self, ty: TypeId) -> Option<TypeId> {
        match self.types.kind(ty) {
            TyKind::Future { elem } => Some(*elem),
            _ => None,
        }
    }

    /// Does an exported inherent row's `params[0]` spell the receiver?
    /// The one-signature law: the wire carries no flag — a receiver
    /// member's first parameter IS the receiver, spelled as the
    /// struct's self row (the struct's own row, or the `#Self`
    /// placeholder for a generic). A static member spells a plain
    /// parameter there.
    pub(crate) fn exported_method_takes_self(
        &self,
        target: TypeId,
        m: &crate::pkg::scope::GenMethodRow,
    ) -> bool {
        let Some(&p0) = m.params.first() else {
            return false;
        };
        if p0 == target {
            return true;
        }
        // the generic struct's `#Self` placeholder row
        matches!(
            self.types.kind(p0),
            TyKind::Param { name } if name.id == sym::SELF_TY
        )
    }
}
