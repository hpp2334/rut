//! The package's own declaration name bindings — levels 2–3 of the
//! scope chain. The declaration rows themselves live in `Build::decls`;
//! the scope keeps only `(module, name) -> NodeKey` bindings and the
//! source-node helpers the declare pass reads.

use rut_ast::IdentId;
use rut_ast::*;

use super::names::OneNameRow;
use super::PkgScope;
use crate::filed::InFile;
use crate::keyed::{NodeId, NodeKey};
use crate::module_tree::{ModuleId, ReexportEdge};

impl<'a> PkgScope<'a> {
    pub(crate) fn record_binding(
        &mut self,
        m: ModuleId,
        name: IdentId,
        key: NodeKey,
        label: crate::vocab::Name,
        kind: crate::pkg::scope::DeclKind,
    ) {
        self.bindings.insert(
            (m, name),
            crate::pkg::scope::DeclBinding {
                key,
                name: label,
                kind,
            },
        );
    }

    pub(crate) fn key_in(
        &self,
        m: ModuleId,
        name: IdentId,
        kind: crate::pkg::scope::DeclKind,
    ) -> Option<NodeKey> {
        let find = |m: ModuleId| {
            self.bindings
                .get(&(m, name))
                .filter(|b| b.kind == kind)
                .map(|b| b.key.clone())
        };
        find(m).or_else(|| find(self.reexport_declaring(m, name)?))
    }

    /// Is a free function declared in module `m`? (the binding's kind
    /// and its key's module name it; imports are not declarations)
    pub(crate) fn fn_is_here(&self, m: ModuleId, name: IdentId) -> bool {
        self.bindings
            .get(&(m, name))
            .is_some_and(|b| b.kind == crate::pkg::scope::DeclKind::Fn)
    }

    pub(crate) fn key_global(
        &self,
        name: IdentId,
        kind: crate::pkg::scope::DeclKind,
    ) -> Option<NodeKey> {
        self.bindings
            .iter()
            .filter(|((m, n), b)| *n == name && b.kind == kind && b.key.module == *m)
            .map(|(_, b)| b.key.clone())
            .next()
    }

    /// The `PkgFiled` address of a declaration key (the owner anchor
    /// generic placeholder rows key by).
    pub(crate) fn pkg_filed_key(
        &self,
        key: &NodeKey,
    ) -> crate::filed::PkgFiled<rut_ast::AnyHandle> {
        crate::filed::PkgFiled {
            pkg: key.pkg.clone(),
            at: InFile::new(
                key.module,
                rut_ast::AnyHandle {
                    kind: key.node.kind,
                    idx: key.node.idx,
                },
            ),
        }
    }

    /// A source node's program-wide key: filed under this package and
    /// its module row.
    pub(crate) fn node_key(&self, m: ModuleId, h: rut_ast::AnyHandle) -> NodeKey {
        NodeKey {
            pkg: self.own_spec().clone(),
            module: m,
            node: NodeId {
                kind: h.kind,
                idx: h.idx,
            },
        }
    }

    /// The module const item node for a key (the source read for the
    /// const row's type/value at declare).
    pub(crate) fn const_item(
        &self,
        key: &NodeKey,
    ) -> Option<InFile<Handle<rut_ast::ModuleConstNode>>> {
        let h = rut_ast::AnyHandle {
            kind: key.node.kind,
            idx: key.node.idx,
        }
        .downcast::<rut_ast::ModuleConstNode>()?;
        Some(InFile::new(key.module, h))
    }

    /// The one-name registry's read: the FIRST binding of `(module,
    /// name)`, with its kind, span and citation text (the import
    /// leaf's specifier, when the binder is an import).
    pub(crate) fn one_name_at(&self, key: (ModuleId, IdentId)) -> Option<OneNameRow> {
        self.one_name.get(&key).cloned()
    }

    /// The one-name registry's has-half.
    pub(crate) fn one_name_has(&self, key: (ModuleId, IdentId)) -> bool {
        self.one_name.contains_key(&key)
    }

    /// The one-name registry's write: the FIRST spelling claims the
    /// name; the second registration errors (the caller cites this
    /// row).
    pub(crate) fn record_one_name(&mut self, key: (ModuleId, IdentId), val: OneNameRow) {
        self.one_name.insert(key, val);
    }

    /// a file's import-bound name — the binding gate's per-file ledger
    pub(crate) fn record_import_site(&mut self, id: IdentId, m: ModuleId) {
        self.import_sites.entry(id).or_default().push(m);
    }

    /// Alias validation's recursion guard: true while `name` is being
    /// resolved.
    pub(crate) fn alias_visiting(&self, name: IdentId) -> bool {
        self.alias_visiting.borrow().contains(&name)
    }

    pub(crate) fn begin_alias(&self, name: IdentId) {
        self.alias_visiting.borrow_mut().insert(name);
    }

    pub(crate) fn alias_done(&self, name: IdentId) -> bool {
        self.alias_done.borrow().contains(&name)
    }

    pub(crate) fn finish_alias(&self, name: IdentId) {
        self.alias_visiting.borrow_mut().remove(&name);
        self.alias_done.borrow_mut().insert(name);
    }

    /// A declared row's label, through its name binding (the re-export
    /// walk's id→text join — no type-table fallback).
    pub(crate) fn declared_label(&self, id: IdentId) -> Option<crate::vocab::Name> {
        self.bindings
            .values()
            .find(|b| b.name.id == id)
            .map(|b| b.name.clone())
    }

    /// The DECLARING module when `m` re-exports `name` — law 5's one
    /// walk, the rows are the tree's own. A namespace row answers the
    /// namespace's module. `None` = `m` has no row for the name (it is
    /// the module's own business) or the edge cycles / leaves the
    /// package.
    pub(crate) fn reexport_declaring(&self, m: ModuleId, name: IdentId) -> Option<ModuleId> {
        let name_text = self
            .declared_label(name)
            .map(|n| n.text.to_string())
            .unwrap_or_default();
        match self.modules().reexport_edge(m, &name_text) {
            ReexportEdge::Declaring { module: d, .. } if d != m => Some(d),
            ReexportEdge::Namespace(d) => Some(d),
            _ => None,
        }
    }
}

// ---- row aliases: the recurring ledger shapes, named once ----
