//! The type rows: rows, ifaces, placeholders, the sig memo — the
//! questions and mints the type system answers. A shape is described,
//! then interned ([`TypeComposing`], Law 6); the label and identity
//! questions answer through the table's own doors.

use super::*;
use crate::pkg::scope::{AliasTarget, PkgScope};
use crate::pkg::state::TyEmitter;
use crate::pkg::state::TypeComposing;

/// A signature-resolution memo key: the annotation node FILED under its
/// module file (two files can mint the same arena index), its
/// substitution env, the `Self` binding, and the module it resolves
/// in. An annotation that names none of the env's idents is
/// ENV-INDEPENDENT — its key carries the EMPTY env, so a read under a
/// partial substitution and a read under the completed one are ONE
/// question. See [`Types::resolve`].
pub(crate) type SigKey = (
    InFile<AnyHandle>,
    Vec<(rut_ir::Name, TypeId)>,
    Option<TypeId>,
    ModuleId,
);

impl<'a> Types<'a> {
    /// A unit's `Types`: the owner's blocks placed under the owner's
    /// scope, read off its program; one fresh block of its own under
    /// `unit_scope`; whatever of the owner's `Types` an instantiated
    /// body reads is parked here too. The consumer's rows arrive through
    /// the crossing door (`take_in`). The interner stays a parameter.
    pub(crate) fn for_unit(
        pkg: &'a Pkg,
        owner: &rut_ir::program::Program,
        park: &Types<'a>,
        unit_scope: rut_ir::ScopeId,
        names: &mut Interner,
    ) -> Types<'a> {
        let mut types = Types::new(pkg, unit_scope);
        let blocks: Vec<(rut_ir::ScopeId, Vec<RutType>)> = owner
            .types
            .blocks
            .iter()
            .enumerate()
            .filter(|&(s, _)| s != rut_ir::BOOT_SCOPE as usize)
            .filter_map(|(s, b)| b.as_ref().map(|b| (s as rut_ir::ScopeId, b.rows.clone())))
            .collect();
        types.types.use_block(blocks);
        types.ifaces = owner.ifaces.clone();
        types.type_impls = owner.type_impls.clone();
        types.sig_memo = park.sig_memo.clone();
        types.inst_data = park.inst_data.clone();
        types.foreign_inherents = park.foreign_inherents.clone();
        // the owner's async mint registry keys layouts and vtable fills
        // by the owner build's fids — a unit starts a fresh registry
        // (the type rows it reads live in the blocks placed above)
        types.mint = AsyncMint::new();
        types.intrinsic_types = park.intrinsic_types.clone();
        types.foreign_type_impls = park.foreign_type_impls.clone();
        types.type_inst = park.type_inst.clone();
        types.iface_inst = park.iface_inst.clone();
        types.decl_impls_cache = park.decl_impls_cache.clone();
        types.carried_names = park.carried_names.clone();
        types.carried_impls = park.carried_impls.clone();
        types.future_elems = park.future_elems.clone();
        types.future_frames = park.future_frames.clone();
        types.param_rows = park.param_rows.clone();
        types.alias_targets = park.alias_targets.clone();
        let _ = names;
        types
    }

    /// Every local generic instantiation minted in this compile:
    /// `(decl, args, ty)` — read by the graph to absorb the owner's own
    /// rows into its emitted-type ledger.
    pub(crate) fn local_insts(&self) -> Vec<(IdentId, Vec<TypeId>, TypeId)> {
        self.type_inst
            .iter()
            .map(|((decl, args), &ty)| (*decl, args.clone(), ty))
            .collect()
    }

    /// The package this table belongs to (the unit's owner pkg).
    pub(crate) fn spec(&self) -> &Spec {
        &self.pkg.spec
    }

    /// A type's display name — the row's own label (the span×src join
    /// is the unit's; synthesized rows carry their rendered text).
    pub(crate) fn name(&self, id: TypeId) -> &str {
        &self.types.type_at(id).name.text
    }

    /// Build the placeholder environment keyed by the `Param` row's
    /// `TypeId`: parameter ident → its placeholder row → the concrete
    /// argument. Missing placeholder rows mint through
    /// [`Types::param_placeholder`] (under `decl` — the generic
    /// declaration that names the parameters).
    pub(crate) fn placeholder_env(
        &mut self,
        decl: InFile<AnyHandle>,
        params: &[rut_ir::Name],
        args: &[TypeId],
    ) -> std::collections::HashMap<TypeId, TypeId> {
        params
            .iter()
            .cloned()
            .zip(args.iter().copied())
            .map(|(p, a)| (self.param_placeholder(decl, p), a))
            .collect()
    }
    /// A template-level placeholder type for a generic target's parameter
    /// (the `impl Readable<T> for Source<T>` form): a synthetic interned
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
    pub(crate) fn param_placeholder(&mut self, decl: InFile<AnyHandle>, p: rut_ir::Name) -> TypeId {
        // laid once per (declaration, parameter): every later ask of the
        // same declaration reads the same row — the export row's
        // spelling and the body check's substitution are one row
        let key = (decl, p.id);
        if let Some(&row) = self.param_rows.get(&key) {
            return row;
        }
        let spelling: Box<str> = format!("#{}", p.text).into();
        let name = rut_ir::Name::new(p.id, spelling);
        let kind_name = p;
        let row = self.intern_own_row(RutType {
            name,
            inst: None,
            kind: TyKind::Param { name: kind_name },
        });
        self.param_rows.insert(key, row);
        row
    }

    /// Is `t` a placeholder row THIS unit laid — its own block's `Param`
    /// row (the generic-body check's `#<param>` world)? A carried
    /// row's placeholder is another unit's spelling, never this one's.
    pub(crate) fn is_own_placeholder(&self, t: TypeId) -> bool {
        self.is_placeholder(t)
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
        if let Some(inst) = &row.inst {
            for &a in &inst.args {
                Self::collect_param_rows(table, a, depth + 1, out, seen);
            }
        }
        match &row.kind {
            TyKind::Param { .. } => out.push(t),
            TyKind::Array { elem } | TyKind::Opt { elem } => {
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
            TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => {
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
    pub(crate) fn iface_display(&self, scope: &PkgScope, iface_id: u32) -> String {
        let base = self.iface_base(iface_id);
        self.iface_base_label(scope, base).unwrap_or_else(|| {
            self.ifaces
                .get(iface_id as usize)
                .map(|f| f.name.text.to_string())
                .unwrap_or_default()
        })
    }

    /// The base spelling of a trait row, from its declared or carried
    /// label (never a reverse interner read).
    pub(crate) fn iface_base_label(&self, scope: &PkgScope, base: IdentId) -> Option<String> {
        if let Some((_, info)) = scope.iface_decls_of().iter().find(|(n, _)| *n == base) {
            return Some(info.name.text.to_string());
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
        if let Some(inst) = &row.inst {
            if inst
                .args
                .iter()
                .any(|&a| self.mentions_depth(a, params, depth - 1))
            {
                return true;
            }
        }
        match &row.kind {
            TyKind::Param { name } => params.iter().any(|p| p.id == name.id),
            TyKind::Array { elem } | TyKind::Opt { elem } => {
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
            TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => fields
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
        if let Some(inst) = &row.inst {
            if inst
                .args
                .iter()
                .any(|&a| self.mentions_placeholder_depth(a, depth - 1))
            {
                return true;
            }
        }
        match &row.kind {
            TyKind::Param { .. } => true,
            TyKind::Array { elem } | TyKind::Opt { elem } => {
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
            TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => fields
                .iter()
                .any(|f| self.mentions_placeholder_depth(f.ty, depth - 1)),
            TyKind::IfaceObj { args, .. } => args
                .iter()
                .any(|&a| self.mentions_placeholder_depth(a, depth - 1)),
            _ => false,
        }
    }

    /// The id of a used module's exported trait, if the module used the
    /// name (the use-both gate). A generic trait has no uninstantiated
    /// id (`u32::MAX` sentinel).
    pub(crate) fn find_iface(&self, scope: &PkgScope, name: IdentId) -> Option<u32> {
        // a generic trait has no uninstantiated id (`u32::MAX` sentinel)
        if let Some(t) = scope.find_iface(name) {
            return (t.id != u32::MAX).then_some(t.id);
        }
        // a used module's exported trait — the name is
        // bound only when the module used it (the gate)
        scope.find_foreign_trait(name).map(|t| t.id)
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
        ask: &mut dyn TyEmitter,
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
        // the memo key files the annotation node under the module it
        // resolves in (two files can mint the same arena index — the
        // key carries the file, like every stored shape)
        let key = (InFile::new(m, node).map(|t| t.any()), key_env, self_ty, m);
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
        ask: &mut dyn TyEmitter,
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
        ask: &mut dyn TyEmitter,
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
                    if let Some((_, t)) = env.iter().find(|(p, _)| p.id == name) {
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
                // the ordinary used-exports path: only once the unit's
                // `use` bound the name (the primitives — `opaque`, `[T]`'s
                // `TyArray` — bind in every unit without it).
                // A used prelude struct is action, never ambient: it binds in
                // the module whose file used it (the per-file binding law),
                // while the name prelude (the primitive items) binds
                // everywhere.
                // `opaque` is the erasure primitive — ambient by kind,
                // a boot row (a declared/used type of the same name
                // shadows it, RFC 0005)
                if name == sym::OPAQUE
                    && scope.find_data(name).is_none()
                    && scope.find_foreign_type(m, name).is_none()
                {
                    if !seg.generics.is_empty() {
                        build.err(sp, "`opaque` takes no type arguments");
                        return TY_ERR;
                    }
                    return TY_OPAQUE;
                }
                // `Future<T>` is the prelude's intrinsic struct for the
                // engine's
                // async handle: bound through `use builtin::{ Future }`, the
                // resolver instantiates the struct at the element (the
                // weave's ABI). Exactly one parameter.
                if name == sym::FUTURE
                    && (scope.find_foreign_type(m, name).is_some()
                        || scope.foreign_generics_of().contains_key(&name))
                {
                    return match seg.generics.as_slice() {
                        [g] => {
                            let elem = self
                                .resolve_sig_ty_deep(build, scope, names, ask, m, *g, env, None);
                            self.mk_future(build, scope, names, ask, elem)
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
                    if let Some(e) = scope.enum_in(m, name) {
                        if !seg.generics.is_empty() {
                            build.err(
                                sp,
                                format!(
                                    "enum `{}` takes no type arguments",
                                    scope.spelling(m, seg.name)
                                ),
                            );
                        }
                        return e.ty;
                    }
                    if let Some(d) = scope.data_in(m, name) {
                        if d.generics.is_empty() {
                            if !seg.generics.is_empty() {
                                build.err(
                                    sp,
                                    format!(
                                        "`{}` takes no type arguments",
                                        scope.spelling(m, seg.name)
                                    ),
                                );
                            }
                            return d.ty;
                        }
                        if seg.generics.len() != d.generics.len() {
                            build.err(
                                sp,
                                format!(
                                    "`{}` takes {} type argument(s), {} given",
                                    scope.spelling(m, seg.name),
                                    d.generics.len(),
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
                    // an own-package use binding (the intra-package import):
                    // the name resolves through the TARGET module's decls —
                    // the same rungs the qualified leaf rides (generics and
                    // the crossing predicate included)
                    if let Some(target) = scope.own_use_target(m, name) {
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
                    if let Some(t) = scope.iface_in(m, name) {
                        // an interface name in type position IS the
                        // object type — the bare name spells it
                        if seg.generics.is_empty() {
                            if t.id == u32::MAX {
                                build.err(sp, format!(
                                        "generic interface `{}` needs type arguments (e.g. `{}<i32>`)",
                                        scope.spelling(m, seg.name),
                                        scope.spelling(m, seg.name)
                                    ));
                                return TY_ERR;
                            }
                            return TypeComposing::iface_obj(t.id).intern(self, names);
                        }
                        if seg.generics.len() != t.generics.len() {
                            build.err(
                                sp,
                                format!(
                                    "`{}` takes {} type argument(s), {} given",
                                    scope.spelling(m, seg.name),
                                    t.generics.len(),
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
                    // a used module's exported interface:
                    // the object type here, exactly like a declared
                    // one. A GENERIC head instantiates the carried
                    // placeholder descriptor — the interface's shape
                    // arrives with the exports, so the spelling dispatches
                    // by the existing law (single concrete origin ⇒
                    // static, merged origins ⇒ vtable). The NAME
                    // gate is per file (the per-file binding law):
                    // the trait table itself stays unit-global (an
                    // impl may live in another module), so the
                    // strict per-file use check arms the rung.
                    if scope.use_bound_in_file(m, name) {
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
                    // used type: the exporter's
                    // scope-qualified id; link rebases it
                    // used generic template: unit-global by law
                    // (the impl/inst machinery reads it across
                    // modules), so the strict per-file use check
                    // arms the rung — the template binds for the
                    // files whose `use` named it.
                    if scope.use_bound_in_file(m, name) {
                        if let Some(g) = scope.foreign_generics_of().get(&name).cloned() {
                            // a linked generic: the consumer spells the
                            // instantiation, the declaring package owns
                            // it — ask the graph's emitter for the row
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
                    // used type: the exporter's scope-qualified id;
                    // link rebases it. The per-file key IS the gate —
                    // a file that wrote no `use` of the name misses
                    // here and falls through.
                    if let Some(t) = scope.find_foreign_type(m, name) {
                        if !seg.generics.is_empty() {
                            build.err(
                                sp,
                                format!(
                                    "used type `{}` takes no type arguments",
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
                    if scope.alias_in(m, name).is_some() {
                        self.validate_alias(build, scope, names, ask, name);
                        if !seg.generics.is_empty() {
                            build.err(
                                sp,
                                format!(
                                    "alias `{}` takes no type arguments — aliases are non-generic",
                                    scope.spelling(m, seg.name)
                                ),
                            );
                        }
                        return match self.alias_verdict(name) {
                            Some(AliasTarget::Ty(t)) => t,
                            Some(AliasTarget::Union) => {
                                build.err(sp, format!(
                                        "`{}` is a union alias — unions are bound-only, legal only in `requires` bounds",
                                        scope.spelling(m, seg.name)
                                    ));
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

    /// A multi-seg type path (`layout::Column`, `pkg::grid::Cell`):
    /// the mod walk first — the head names a child `mod` of the
    /// current module or of an ancestor (nearest scope wins; the
    /// unit's OWN pkg name names the root module), the interior
    /// segments walk child mods, and the leaf must be a decl of the
    /// resolved module, visible under the crossing predicate. The
    /// fallbacks keep today's order AFTER the walk: a head naming a
    /// used package is the cross-package spelling positions refuse
    /// (the diagnostic names the use fix); anything else is the plain
    /// unknown type.
    #[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
    fn resolve_qualified_ty(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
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
            build.err(sp, "type arguments are not valid on a module segment");
            return TY_ERR;
        }
        if let Some(head_mod) = scope.resolve_mod_head(m, head_sp) {
            let leaf = segs.last().expect("path has segments");
            let interior = &segs[1..segs.len() - 1];
            match scope.walk_mod_path(m, head_mod, interior) {
                Ok(walked) => {
                    return self.resolve_qualified_leaf_ty(
                        build, scope, names, ask, m, walked, leaf, sp, env,
                    )
                }
                Err((bad, walked)) => {
                    let at = if walked == ModuleId::ROOT {
                        scope.spelling(m, head_sp).to_string()
                    } else {
                        scope.modules().key(walked)
                    };
                    let bad_label = scope.spelling(m, bad).to_string();
                    build.err(
                        sp,
                        format!(
                            "`{bad_label}` is not a module under `{at}` — only `mod` children extend a qualified path"
                        ),
                    );
                    return TY_ERR;
                }
            }
        }
        // a used package's name as the head: the cross-package spelling
        // positions refuse — uses are the only cross-package door
        if scope.used_pkg_head(head_sp.ident) {
            let mut fix = String::new();
            for s in &segs[..segs.len() - 1] {
                fix.push_str(scope.spelling(m, s.name));
                fix.push_str("::");
            }
            let leaf = scope
                .spelling(m, segs.last().expect("path has segments").name)
                .to_string();
            let head_label = scope.spelling(m, head_sp).to_string();
            build.err(
                sp,
                format!(
                    "`{head_label}` is a package, not a module — uses are the only cross-package door: `use {fix}{{ {leaf} }}` first"
                ),
            );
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
        ask: &mut dyn TyEmitter,
        from: ModuleId,
        m: ModuleId,
        leaf: &PathSeg,
        sp: ModuleFileSpan,
        env: &[(rut_ir::Name, TypeId)],
    ) -> TypeId {
        let name = leaf.name.ident;
        let name_sp = leaf.name;
        let generics = &leaf.generics;
        let m_key = scope.modules().key(m);
        // the decl must live in `m` — else the leaf-not-found error
        // naming the module (and where the name does live, if anywhere)
        let found = scope.enum_in(m, name).is_some()
            || scope.data_in(m, name).is_some()
            || scope.iface_in(m, name).is_some()
            || scope.alias_in(m, name).is_some();
        if !found {
            let msg = match scope.type_home(name) {
                Some(home) => {
                    let home_key = scope.modules().key(home);
                    let q = home_key.replace('/', "::");
                    format!(
                        "`{}` is not declared in module `{}` ({}) — it lives in module `{}` — bind it with `use {q}::{{ {} }}`",
                        scope.spelling(from, name_sp),
                        m_key,
                        scope.modules().display(m),
                        home_key,
                        scope.spelling(from, name_sp)
                    )
                }
                None => format!(
                    "`{}` is not declared in module `{}` ({})",
                    scope.spelling(from, name_sp),
                    m_key,
                    scope.modules().display(m)
                ),
            };
            build.err(sp, msg);
            return TY_ERR;
        }
        // the crossing predicate: the decl's tier vs the caller
        let (vis, home) = if let Some(e) = scope.enum_in(m, name) {
            (e.vis, m)
        } else if let Some(d) = scope.data_in(m, name) {
            (d.vis, m)
        } else if let Some(i) = scope.iface_in(m, name) {
            (i.vis, m)
        } else {
            (scope.alias_in(m, name).expect("found above").vis, m)
        };
        if !scope.vis_crosses(from, home, vis) {
            let n = scope.spelling(from, name_sp);
            let hint = scope.vis_hint(n, from, home, vis);
            build.err(sp, format!("`{m_key}::{n}` — {hint}"));
            return TY_ERR;
        }
        // resolve per kind — the same arms the bare ladder runs
        if let Some(e) = scope.enum_in(m, name) {
            if !generics.is_empty() {
                build.err(
                    sp,
                    format!(
                        "enum `{}` takes no type arguments",
                        scope.spelling(from, name_sp)
                    ),
                );
            }
            return e.ty;
        }
        if let Some(d) = scope.data_in(m, name) {
            if d.generics.is_empty() {
                if !generics.is_empty() {
                    build.err(
                        sp,
                        format!(
                            "`{}` takes no type arguments",
                            scope.spelling(from, name_sp)
                        ),
                    );
                }
                return d.ty;
            }
            if generics.len() != d.generics.len() {
                build.err(
                    sp,
                    format!(
                        "`{}` takes {} type argument(s), {} given",
                        scope.spelling(from, name_sp),
                        d.generics.len(),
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
        if let Some(t) = scope.iface_in(m, name) {
            // an interface name in type position IS the object type
            if generics.is_empty() {
                if t.id == u32::MAX {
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
                return TypeComposing::iface_obj(t.id).intern(self, names);
            }
            if generics.len() != t.generics.len() {
                build.err(
                    sp,
                    format!(
                        "`{}` takes {} type argument(s), {} given",
                        scope.spelling(from, name_sp),
                        t.generics.len(),
                        generics.len()
                    ),
                );
                return TY_ERR;
            }
            let args: Vec<TypeId> = generics
                .iter()
                .map(|g| self.resolve_sig_ty_deep(build, scope, names, ask, from, *g, env, None))
                .collect();
            // the trait's signatures re-resolve from ITS module's AST —
            // the mint derives the file from the filed decl itself
            let id = self.mk_iface_inst(build, scope, names, ask, name, args);
            return TypeComposing::iface_obj(id).intern(self, names);
        }
        if scope.alias_in(m, name).is_some() {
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
            return match self.alias_verdict(name) {
                Some(AliasTarget::Ty(t)) => t,
                Some(AliasTarget::Union) => {
                    build.err(sp, format!(
                        "`{}` is a union alias — unions are bound-only, legal only in `requires` bounds",
                        scope.spelling(from, name_sp)
                    ));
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
        ask: &mut dyn TyEmitter,
        name: IdentId,
    ) {
        let Some(a) = scope.alias_row(name) else {
            return;
        };
        match self.alias_verdict(name) {
            Some(AliasTarget::Pending) => {
                let sp = a.node.span(scope.files());
                let n = a.name.text.clone();
                build.err(
                    sp,
                    format!("recursive type alias `{n}` — an alias chain must end at a real type"),
                );
                self.settle_alias(name, AliasTarget::Error);
                return;
            }
            Some(_) => return,
            None => {}
        }
        self.settle_alias(name, AliasTarget::Pending);
        let target = a.target;
        // the target resolves in the ALIAS's own file — the declaration's
        // own scope (a qualified leaf may validate an alias of another
        // module; the filed target never rides the asker's tree)
        match target.value {
            TyRef::Union(h) => {
                // a union alias: every member must resolve (as a type or
                // trait); the union itself never becomes a value type
                for e in h.get(scope.ast(target.file)).elems.clone() {
                    self.resolve_sig_ty_deep(build, scope, names, ask, target.file, e, &[], None);
                }
                if matches!(self.alias_verdict(name), Some(AliasTarget::Pending)) {
                    self.settle_alias(name, AliasTarget::Union);
                }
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
                if matches!(self.alias_verdict(name), Some(AliasTarget::Pending)) {
                    self.settle_alias(name, AliasTarget::Ty(t));
                }
            }
        }
    }

    /// An alias's settled verdict — the memo read.
    pub(crate) fn alias_verdict(&self, name: IdentId) -> Option<AliasTarget> {
        self.alias_targets.get(&name).copied()
    }

    /// Settle an alias's verdict (the memo write — `validate_alias`'s
    /// half).
    fn settle_alias(&mut self, name: IdentId, verdict: AliasTarget) {
        self.alias_targets.insert(name, verdict);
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
            self.name(key)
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

impl Types<'_> {
    /// Bind a trait from a used module's exports: the
    /// descriptor joins THIS module's trait table (so slot numbering,
    /// widening and vtables treat it like a declared trait) and the
    /// name binds in the scope — the use-both gate's enforcement
    /// point. The rows arrive with their ids — one session
    /// interner interned every unit, nothing re-interns. Parameter/ret
    /// ids pass through verbatim — they are packed with the scopes the
    /// exports' type blocks were registered under (`place_blocks`).
    ///
    /// `name` is the consumer-side name (already looked up); `None`
    /// registers the descriptor without a name binding (an impl's trait
    /// the module never named — visible to the use-gate diagnostic,
    /// invisible to resolution).
    pub(crate) fn record_foreign_iface_decl(
        &mut self,
        scope: &mut PkgScope,
        name: Option<IdentId>,
        desc: &rut_ir::program::ExportedIface,
    ) -> u32 {
        let tname = desc.name.clone();
        let mut methods = Vec::with_capacity(desc.methods.len());
        for m in &desc.methods {
            methods.push(rut_ir::program::IfaceMethod {
                name: m.name.clone(),
                params: m.params.clone(),
                ret: m.ret,
                is_async: m.is_async,
            });
        }
        let id = self.ifaces.len() as u32;
        self.push_iface(IfaceDesc {
            name: tname,
            base: desc.base,
            args: desc.args.clone(),
            generics: desc.generics,
            methods,
        });
        self.iface_inst.insert((desc.base, desc.args.clone()), id);
        scope.record_foreign_iface_decl(name, id, desc.generics);
        id
    }

    /// Bind a used struct's inherent-method rows: `methods` ride the
    /// exports verbatim,
    /// each fn id scope-qualified with the exporter's scope. (The
    /// rows' marker byte rides along for the consumer's own reads;
    /// since v31 the closed set is `{none, [disposal]}`.)
    pub(crate) fn record_members(
        &mut self,
        target: TypeId,
        methods: Vec<rut_ir::program::ExportedMethod>,
        is_intrinsic: bool,
    ) {
        if methods.is_empty() {
            return;
        }
        self.foreign_inherents.push(ForeignInherent {
            target,
            methods,
            is_intrinsic,
        });
    }

    /// The used struct whose inherent surface answers `name` on
    /// receiver `rt`, with the receiver's struct substitution: the
    /// row's target matches either the receiver's own id (a plain
    /// struct's foreign row) or the receiver's instantiation's TEMPLATE
    /// (a mirror instantiation of a used generic — `inst_data` names
    /// the struct, `foreign_generics` its template). The substitution
    /// pairs the template's parameter names with the receiver's
    /// concrete arguments, in the row's own order.
    pub(crate) fn find_foreign_method(
        &self,
        scope: &PkgScope,
        rt: TypeId,
        name: IdentId,
    ) -> Option<InherentRow> {
        for (i, ih) in self.foreign_inherents.iter().enumerate() {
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

    /// Does the used struct surface provide `name` at all (the
    /// capability probe for union bounds and diagnostics)?
    pub(crate) fn has_foreign_method(&self, scope: &PkgScope, rt: TypeId, name: IdentId) -> bool {
        self.find_foreign_method(scope, rt, name).is_some()
    }

    /// The carried type's HOME unit spec — recorded per carried row
    /// canonical key when the rows cross.
    pub(crate) fn carried_home(&self, concrete: TypeId) -> Option<Spec> {
        self.carried_names
            .get(&canon(&self.types, concrete))
            .cloned()
    }

    /// Mark a type id bound from a used surface as intrinsic (v36) — the
    /// literal ban and the hidden-slot law read it. A generic template
    /// propagates the mark to its instantiations.
    pub(crate) fn record_intrinsic(&mut self, ty: TypeId) {
        self.intrinsic_types.insert(ty);
    }

    /// Is `ty` an intrinsic (engine-minted) type? A local decl answers
    /// through its `DataDecl::linkage`; a used type answers through the
    /// bound export row's flag (generic instantiations inherit the
    /// template's mark).
    pub(crate) fn type_is_intrinsic(&self, scope: &PkgScope, ty: TypeId) -> bool {
        if self.intrinsic_types.contains(&ty) {
            return true;
        }
        if let Some((data, _)) = self.inst_data.get(&ty) {
            if let Some((_, d)) = scope.datas_of().iter().find(|(n, _)| n == data) {
                if d.linkage == Linkage::Intrinsic {
                    return true;
                }
            }
        }
        scope
            .datas_of()
            .iter()
            .any(|(_, d)| d.ty == ty && d.linkage == Linkage::Intrinsic)
    }

    /// The element of a `Future<E>` handle: the core struct
    /// instantiation's closed-vocabulary map, with the generic
    /// instantiation ledger as the structural fallback (a foreign row).
    pub(crate) fn future_elem(&self, ty: TypeId) -> Option<TypeId> {
        if let Some(e) = self.future_elems.get(&ty) {
            return Some(*e);
        }
        if let Some((decl, args)) = self.inst_data.get(&ty) {
            if *decl == sym::FUTURE && args.len() == 1 {
                return Some(args[0]);
            }
        }
        let row = self.types.try_type_at(ty)?;
        if row.name.id != sym::FUTURE {
            return None;
        }
        let inst = row.inst.as_ref()?;
        (inst.args.len() == 1).then(|| inst.args[0])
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
        m: &rut_ir::program::ExportedMethod,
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
