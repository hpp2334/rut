//! The package's own declarations — levels 2–3 of the scope chain:
//! the write doors the declare pass fills the tables through, the
//! id-keyed and per-module read doors every later lane asks, and the
//! ledger rows those tables carry.

use rut_ast::*;
use rut_ir::types::TypeId;
use rut_ir::{sym, IdentId};

use super::names::NameKind;
use super::PkgScope;
use crate::filed::InFile;
use crate::module_tree::{ModuleId, ReexportEdge};
use crate::session::files::ModuleFileSpan;

impl<'a> PkgScope<'a> {
    /// record a declared struct
    pub(crate) fn record_data(&mut self, name: IdentId, d: DataDecl) {
        self.datas.push((name, d));
    }

    /// Fill a declared struct's resolved field rows (pass 1b's write:
    /// the placeholder row's layout is stamped by the same pass).
    pub(crate) fn set_data_fields(&mut self, idx: usize, fields: Vec<FieldRow>) {
        self.datas[idx].1.fields = fields;
    }

    /// Publish a declared struct's resolved `impl` list (the head's
    /// contracts, proven by the member walk) — the plain rows and the
    /// exportable ones.
    pub(crate) fn set_data_impls(
        &mut self,
        name: IdentId,
        impls: Vec<TypeId>,
        impls_cross: Vec<TypeId>,
    ) {
        if let Some((_, row)) = self.datas.iter_mut().find(|(n, _)| *n == name) {
            row.impls = impls;
            row.impls_cross = impls_cross;
        }
    }

    /// record a declared enum
    pub(crate) fn record_enum(&mut self, name: IdentId, e: EnumDecl) {
        self.enums.push((name, e));
    }

    /// record a declared type alias
    pub(crate) fn record_alias(&mut self, a: AliasDecl) {
        self.aliases.push(a);
    }

    /// record a declared interface
    pub(crate) fn record_iface_decl(&mut self, name: IdentId, info: IfaceDeclInfo) {
        self.iface_decls.push((name, info));
    }

    /// record a declared module const
    pub(crate) fn record_module_const(&mut self, row: ModuleConstRow) {
        self.module_consts.push(row);
    }

    /// record a declared free fn
    pub(crate) fn record_fn(&mut self, name: rut_ir::Name, node: InFile<Handle<FnNode>>) {
        self.fn_nodes.push((name, node));
    }

    /// record an `offer fn`
    pub(crate) fn record_offer(&mut self, name: rut_ir::Name, node: InFile<Handle<FnNode>>) {
        self.offers.push(name.clone());
        self.offer_nodes.push((name, node));
    }

    /// the `offer fn` decl nodes, read (the uniqueness gate cites the
    /// first offer's module from these)
    pub(crate) fn offer_nodes_of(&self) -> &[(rut_ir::Name, InFile<Handle<FnNode>>)] {
        &self.offer_nodes
    }

    /// An offer leaves the surface (the generic-offer refusal poisons
    /// its own name: the body can never bind at root time).
    pub(crate) fn remove_offer(&mut self, id: IdentId) {
        self.offers.retain(|n| n.id != id);
    }

    /// The one-name registry's read: the FIRST binding of `(module,
    /// name)`, with its kind, span and use head.
    pub(crate) fn one_name_at(
        &self,
        key: (ModuleId, IdentId),
    ) -> Option<(NameKind, ModuleFileSpan, Option<rut_ast::Name>)> {
        self.one_name.get(&key).cloned()
    }

    /// The one-name registry's has-half.
    pub(crate) fn one_name_has(&self, key: (ModuleId, IdentId)) -> bool {
        self.one_name.contains_key(&key)
    }

    /// The one-name registry's write: the FIRST spelling claims the
    /// name; the second registration errors (the caller cites this
    /// row).
    pub(crate) fn record_one_name(
        &mut self,
        key: (ModuleId, IdentId),
        val: (NameKind, ModuleFileSpan, Option<rut_ast::Name>),
    ) {
        self.one_name.insert(key, val);
    }

    /// a file's `use`-bound name — the binding gate's per-file ledger
    pub(crate) fn record_use_site(&mut self, id: IdentId, m: ModuleId) {
        self.use_sites.entry(id).or_default().push(m);
    }

    /// An alias's row by name (cloned — the row's verdict memo lives
    /// here beside it, read through `alias_verdict`).
    pub(crate) fn alias_row(&self, name: IdentId) -> Option<AliasDecl> {
        self.aliases.iter().find(|a| a.name.id == name).cloned()
    }

    /// the declared interfaces, read (the descriptor mint's name table)
    pub(crate) fn iface_decls_of(&self) -> &[(IdentId, IfaceDeclInfo)] {
        &self.iface_decls
    }

    /// the declared module consts, read
    pub(crate) fn module_consts_of(&self) -> &[ModuleConstRow] {
        &self.module_consts
    }

    /// A free fn's FILED decl node, by name id — the id-keyed table the
    /// reads the pub-ness question through (`exports` and `fn_index`
    /// died: pub-ness is the decl node's own `vis()`).
    pub(crate) fn fn_decl(&self, id: IdentId) -> Option<InFile<Handle<FnNode>>> {
        self.fn_nodes
            .iter()
            .find(|(n, _)| n.id == id)
            .map(|(_, node)| *node)
    }

    /// every free fn decl, in declaration order
    pub(crate) fn fn_nodes_iter(
        &self,
    ) -> impl Iterator<Item = (rut_ir::Name, InFile<Handle<FnNode>>)> + '_ {
        self.fn_nodes.iter().map(|(n, node)| (n.clone(), *node))
    }

    /// every declared struct, in declaration order
    pub(crate) fn datas_iter(&self) -> impl Iterator<Item = (IdentId, DataDecl)> + '_ {
        self.datas.iter().map(|(n, d)| (*n, d.clone()))
    }

    /// the declared structs, read (the conformance reader's scans)
    pub(crate) fn datas_of(&self) -> &[(IdentId, DataDecl)] {
        &self.datas
    }

    /// the declared enums, read
    pub(crate) fn enums_of(&self) -> &[(IdentId, EnumDecl)] {
        &self.enums
    }

    /// the type aliases, read
    pub(crate) fn aliases_of(&self) -> &[AliasDecl] {
        &self.aliases
    }

    /// every declared enum, in declaration order
    pub(crate) fn enums_iter(&self) -> impl Iterator<Item = (IdentId, EnumDecl)> + '_ {
        self.enums.iter().map(|(n, d)| (*n, d.clone()))
    }

    /// the `offer fn` names, in declaration order
    pub(crate) fn offers(&self) -> &[rut_ir::Name] {
        &self.offers
    }

    /// An export row's fn decl, resolved back to the unit-local spelling:
    /// the export spells a module-resident fn MOD-QUALIFIED while the
    /// unit's fn table spells the BARE leaf — matched on the leaf id and
    /// the row's module path.
    pub(crate) fn fn_decl_at_path(
        &self,
        leaf: IdentId,
        module: &[Box<str>],
    ) -> Option<(rut_ir::Name, InFile<Handle<FnNode>>)> {
        self.fn_nodes
            .iter()
            .find(|(n, node)| {
                let segs = self
                    .modules()
                    .segments(self.mod_of(node.span(self.files())));
                n.id == leaf
                    && segs.len() == module.len()
                    && segs
                        .iter()
                        .zip(module.iter())
                        .all(|(a, b)| *a == b.as_ref())
            })
            .map(|(n, node)| (n.clone(), *node))
    }

    /// A free fn declared in module `m` (single-seg call /
    /// fn-value resolution) — `false` = the fn lives in another
    /// module. The flat path is unchanged: no layout, every fn answers.
    pub(crate) fn fn_is_here(&self, m: ModuleId, name: IdentId) -> bool {
        match self.fn_nodes.iter().find(|(n, _)| n.id == name) {
            Some((_, node)) => self.mod_of(node.span(self.files())) == m,
            None => false,
        }
    }

    /// An enum declared in module `m` (the mod-gated lookup family the
    /// resolution ladders read — `m` is the module a qualified path
    /// resolved to, or the current module for single-seg names).
    pub(crate) fn enum_in(&self, m: ModuleId, name: IdentId) -> Option<EnumDecl> {
        let find = |m: ModuleId| {
            self.enums
                .iter()
                .find(|(n, d)| *n == name && self.mod_of(d.node.span(self.files())) == m)
                .map(|(_, d)| d.clone())
        };
        find(m).or_else(|| find(self.reexport_declaring(m, name)?))
    }

    /// A declared row's label, from the scope's own tables (the
    /// re-export walk's id→text join — the declared rows answer it;
    /// no type-table fallback).
    pub(crate) fn declared_label(&self, id: IdentId) -> Option<rut_ir::Name> {
        if let Some((n, _)) = self.fn_nodes.iter().find(|(n, _)| n.id == id) {
            return Some(n.clone());
        }
        if let Some((_, d)) = self.datas.iter().find(|(n, _)| *n == id) {
            return Some(d.name.clone());
        }
        if let Some((_, d)) = self.enums.iter().find(|(n, _)| *n == id) {
            return Some(d.name.clone());
        }
        if let Some((_, info)) = self.iface_decls.iter().find(|(n, _)| *n == id) {
            return Some(info.name.clone());
        }
        if let Some(a) = self.aliases.iter().find(|a| a.name.id == id) {
            return Some(a.name.clone());
        }
        if let Some((n, _, _, _)) = self.module_consts.iter().find(|(n, _, _, _)| n.id == id) {
            return Some(n.clone());
        }
        None
    }

    /// The DECLARING module when `m` re-exports `name` — law 5's one
    /// walk, the rows are the tree's own. `None` = `m` has no row for
    /// the name (it is the module's own business) or the edge cycles /
    /// leaves the package.
    pub(crate) fn reexport_declaring(&self, m: ModuleId, name: IdentId) -> Option<ModuleId> {
        let name_text = self
            .declared_label(name)
            .map(|n| n.text.to_string())
            .unwrap_or_default();
        match self.modules().reexport_edge(m, &name_text) {
            ReexportEdge::Declaring(d) if d != m => Some(d),
            _ => None,
        }
    }

    /// A struct declared in module `m`.
    pub(crate) fn data_in(&self, m: ModuleId, name: IdentId) -> Option<DataDecl> {
        let find = |m: ModuleId| {
            self.datas
                .iter()
                .find(|(n, d)| *n == name && self.mod_of(d.node.span(self.files())) == m)
                .map(|(_, d)| d.clone())
        };
        find(m).or_else(|| find(self.reexport_declaring(m, name)?))
    }

    /// An interface declared in module `m`.
    pub(crate) fn iface_in(&self, m: ModuleId, name: IdentId) -> Option<IfaceDeclInfo> {
        let find = |m: ModuleId| {
            self.iface_decls
                .iter()
                .find(|(n, d)| *n == name && self.mod_of(d.node.span(self.files())) == m)
                .map(|(_, d)| d.clone())
        };
        find(m).or_else(|| find(self.reexport_declaring(m, name)?))
    }

    /// A type alias declared in module `m`.
    pub(crate) fn alias_in(&self, m: ModuleId, name: IdentId) -> Option<AliasDecl> {
        let find = |m: ModuleId| {
            self.aliases
                .iter()
                .find(|a| a.name.id == name && self.mod_of(a.node.span(self.files())) == m)
                .cloned()
        };
        find(m).or_else(|| find(self.reexport_declaring(m, name)?))
    }

    /// A free fn declared in module `m` — the node FILED.
    pub(crate) fn fn_in(&self, m: ModuleId, name: IdentId) -> Option<InFile<Handle<FnNode>>> {
        let find = |m: ModuleId| {
            self.fn_nodes
                .iter()
                .find(|(n, node)| n.id == name && self.mod_of(node.span(self.files())) == m)
                .map(|(_, node)| *node)
        };
        find(m).or_else(|| find(self.reexport_declaring(m, name)?))
    }

    /// A module `let` declared in module `m`.
    pub(crate) fn const_in(&self, m: ModuleId, name: IdentId) -> Option<ModuleConstRow> {
        let find = |m: ModuleId| {
            self.module_consts
                .iter()
                .find(|(n, _, init, _)| n.id == name && self.mod_of(init.span(self.files())) == m)
                .cloned()
        };
        find(m).or_else(|| find(self.reexport_declaring(m, name)?))
    }

    pub(crate) fn find_enum(&self, name: IdentId) -> Option<&EnumDecl> {
        self.enums.iter().find(|(n, _)| *n == name).map(|(_, d)| d)
    }

    /// The struct a method NODE belongs to, found by the node — never
    /// by its name: the method's decl lives in exactly one body, and
    /// the body's `DataDecl` is the one whose `methods` carry it. The
    /// body compile asks this of the key's own node (the key carries
    /// the declaration; nothing looks a declaration up by spelling).
    pub(crate) fn data_of(&self, m: InFile<Handle<MethodDeclNode>>) -> Option<&DataDecl> {
        self.datas
            .iter()
            .find(|(_, d)| d.methods.iter().any(|(_, n)| *n == m))
            .map(|(_, d)| d)
    }

    pub(crate) fn find_data(&self, name: IdentId) -> Option<&DataDecl> {
        self.datas.iter().find(|(n, _)| *n == name).map(|(_, d)| d)
    }

    pub(crate) fn find_iface(&self, name: IdentId) -> Option<&IfaceDeclInfo> {
        self.iface_decls
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, d)| d)
    }

    pub(crate) fn find_alias(&self, name: IdentId) -> Option<&AliasDecl> {
        self.aliases.iter().find(|a| a.name.id == name)
    }

    /// Single-target aliases as export rows: the alias name
    /// binds the TARGET's id, so importers need zero changes —
    /// cross-module transparency by construction. Union aliases are
    /// module-local, never exported. The verdict memo is this scope's
    /// own (`alias_verdict`).
    pub(crate) fn alias_exports(&self) -> Vec<(IdentId, TypeId)> {
        self.aliases
            .iter()
            .filter_map(|a| match self.alias_verdict(a.name.id) {
                Some(AliasTarget::Ty(t)) => Some((a.name.id, t)),
                _ => None,
            })
            .collect()
    }

    /// An alias's settled verdict — the memo read (a name keys it, so
    /// the memo lives in the name world; the settling lane may re-enter
    /// mid-resolution — a shared borrow settles through the memo's own
    /// cell).
    pub(crate) fn alias_verdict(&self, name: IdentId) -> Option<AliasTarget> {
        self.alias_targets.borrow().get(&name).copied()
    }

    /// Settle an alias's verdict (the memo write — `validate_alias`'s
    /// half).
    pub(crate) fn settle_alias(&self, name: IdentId, verdict: AliasTarget) {
        self.alias_targets.borrow_mut().insert(name, verdict);
    }

    /// The set of types carrying a `[disposal]` member (the SROA
    /// guard): a record of one of these types observes its own lifetime
    /// — the marked member runs at refcount zero — so the optimizer must
    /// not delete its mint. Derived from the DECLARATIONS, so it is
    /// stable at every point of the monomorphization queue.
    pub(crate) fn disposal_set(&self) -> std::collections::HashSet<TypeId> {
        let mut set = std::collections::HashSet::new();
        let disposal = sym::DISPOSAL_MARKER;
        for (_, d) in &self.datas {
            if d.methods
                .iter()
                .any(|(_, m)| m.get(self.files()).marker().map(|w| w.ident) == Some(disposal))
            {
                set.insert(d.ty);
            }
        }
        set
    }
}

// ---- the tables' rows ----

// ---- row aliases: the recurring ledger shapes, named once ----

/// A let-decl ledger row: `(name, declared ty, init, visibility)` —
/// the declared ty and init are FILED (they ride their file's tree).
pub(crate) type ModuleConstRow = (rut_ir::Name, Option<InFile<TyRef>>, InFile<ExprRef>, Vis);

/// A data-decl field row: `(name, ty, default expr, visibility)` — the
/// default expr is FILED (it rides its file's tree).
pub(crate) type FieldRow = (rut_ir::Name, TypeId, Option<InFile<ExprRef>>, Option<Vis>);

// ---- decl indices ----

#[derive(Clone, Debug)]
pub(crate) struct EnumDecl {
    pub(crate) name: rut_ir::Name,
    pub(crate) ty: TypeId,
    /// member name → index
    pub(crate) members: Vec<rut_ir::Name>,
    /// the `enum` item's slot, FILED — read through its own file's tree
    pub(crate) node: InFile<ItemRef>,
    /// the declared visibility — the crossing predicate's input
    pub(crate) vis: Vis,
}

#[derive(Clone, Debug)]
pub(crate) struct DataDecl {
    pub(crate) name: rut_ir::Name,
    pub(crate) ty: TypeId,
    /// the declaration's AST slot, FILED — re-read to instantiate
    /// generics through its own file's tree
    pub(crate) node: InFile<ItemRef>,
    /// (name, ty, initializer, member vis — None = the module-private
    /// default; checked when modules load, M2) in decl order. The
    /// initializer is FILED.
    pub(crate) fields: Vec<FieldRow>,
    /// body methods (name → MethodDecl node, FILED)
    pub(crate) methods: Vec<(rut_ir::Name, InFile<Handle<MethodDeclNode>>)>,
    pub(crate) generics: Vec<rut_ir::Name>,
    /// The type head's admission bounds
    /// (`struct Pair<K requires i8 | … | bytes, V>`); checked at every
    /// `mk_data_inst`. Empty without bounds. Each bound is FILED.
    pub(crate) requires: Vec<(rut_ir::Name, InFile<TyRef>)>,
    /// the head's declared interface-object rows, resolved (template rows
    /// carry `#<param>` leaves for a generic type)
    pub(crate) impls: Vec<TypeId>,
    /// the subset whose interface and required members are fully `pub`
    /// (the export-crossable rows)
    pub(crate) impls_cross: Vec<TypeId>,
    /// the head's impl list as written, FILED — resolved in pass 2, when
    /// every interface name and signature is in scope
    pub(crate) impl_nodes: Vec<InFile<TyRef>>,
    /// the declared visibility — the crossing predicate's input
    pub(crate) vis: Vis,
    /// the declaration's linkage (`Plain`/`Host`/`Intrinsic`) — the
    /// hidden-slot, field-visibility and export laws read it
    pub(crate) linkage: Linkage,
}

#[derive(Clone, Debug)]
pub(crate) struct IfaceDeclInfo {
    pub(crate) name: rut_ir::Name,
    pub(crate) id: u32,
    /// the `interface` item's slot, FILED
    pub(crate) node: InFile<ItemRef>,
    /// generic parameters (`trait Foo<T>`) — empty for non-generic ones
    pub(crate) generics: Vec<rut_ir::Name>,
    /// the declared visibility — the crossing predicate's input
    pub(crate) vis: Vis,
}

/// What a validated type alias resolves to. A single target
/// binds the target's `TypeId`; a union alias is bound-only and never
/// becomes a value type. `Pending` marks an alias
/// mid-validation — re-entering it is a cycle.
#[derive(Clone, Copy, Debug)]
pub(crate) enum AliasTarget {
    Ty(TypeId),
    Union,
    Pending,
    Error,
}

/// `type X = A;` / `type X = A | B;` — declared in pass 1a,
/// target validated in pass 1b (the verdict memo in
/// [`Types`](crate::pkg::state::Types)). Aliases are non-generic: one
/// name, one decl (the row form is repealed).
#[derive(Clone, Debug)]
pub(crate) struct AliasDecl {
    pub(crate) name: rut_ir::Name,
    /// the `type` item's slot, FILED
    pub(crate) node: InFile<ItemRef>,
    /// the target as written, FILED
    pub(crate) target: InFile<TyRef>,
    /// the declared visibility — the crossing predicate's input
    pub(crate) vis: Vis,
}
