//! Own declarations: types, fns, offers, consts, aliases (+ disposal_set).

use super::*;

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
/// target validated in pass 1b. Aliases are non-generic: one name, one
/// decl (the row form is repealed).
#[derive(Clone, Debug)]
pub(crate) struct AliasDecl {
    pub(crate) name: rut_ir::Name,
    /// the `type` item's slot, FILED
    pub(crate) node: InFile<ItemRef>,
    /// the target as written, FILED
    pub(crate) target: InFile<TyRef>,
    pub(crate) resolved: Option<AliasTarget>,
    /// the declared visibility — the crossing predicate's input
    pub(crate) vis: Vis,
}

impl<'a> Ctx<'a> {
    pub(crate) fn find_enum(&self, name: IdentId) -> Option<&EnumDecl> {
        self.enums.iter().find(|(n, _)| *n == name).map(|(_, d)| d)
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
    /// module-local, never exported.
    pub(crate) fn alias_exports(&self) -> Vec<(IdentId, TypeId)> {
        self.aliases
            .iter()
            .filter_map(|a| match a.resolved {
                Some(AliasTarget::Ty(t)) => Some((a.name.id, t)),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn find_module_const(&self, name: IdentId) -> Option<&ModuleConstRow> {
        self.module_consts.iter().find(|(n, ..)| n.id == name)
    }

    pub(crate) fn find_free_fn(&self, name: IdentId) -> bool {
        self.fn_index.iter().any(|n| n.id == name)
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
                .any(|(_, m)| m.get(self.files).marker().map(|w| w.ident) == Some(disposal))
            {
                set.insert(d.ty);
            }
        }
        set
    }
}
