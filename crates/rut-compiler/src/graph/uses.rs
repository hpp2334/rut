//! The use index: every `use` leaf of one package, resolved to what it
//! denotes. The graph's `resolve_uses` produces it once — the ONE
//! classification of a `use`, asked of the package table and each
//! dependency's own tree in the graph — and the package compile reads
//! the answers: the binder, `declare`'s pass 0 and the export lay walk
//! the same rows. Nothing re-resolves a leaf.

use rut_ast::{Handle, Name, UseNode, Vis};
use rut_ir::IdentId;

use crate::filed::InFile;
use crate::module_tree::ModuleId;
use crate::session::files::{ModuleFileSpan, PkgFiles};

/// One imported name of one `use` item, as its file bound it — the
/// classification complete: the graph answered what the leaf denotes
/// ([`UseTarget`]), so no reader re-resolves it.
#[derive(Clone)]
pub(crate) struct UseLeaf {
    /// the `use` item — a root item, the only place a `use` can be
    /// (Law 1); path, names and vis read through it, nothing re-described
    pub(crate) node: InFile<Handle<UseNode>>,
    /// which imported name of the item this leaf is
    pub(crate) index: u32,
    /// the module whose `use` wrote it
    pub(crate) file: ModuleId,
    /// the use ITEM's span — the error site
    pub(crate) span: ModuleFileSpan,
    /// the classification, complete
    pub(crate) target: UseTarget,
}

/// What the leaf denotes — the graph's answer, complete.
#[derive(Clone)]
pub(crate) enum UseTarget {
    /// the own-package lane: `use imp::{ Task }` beside `mod imp;` — the
    /// leaf binds through the target module
    Own { target: ModuleId },
    /// law 3's cross-package hand-off: an own module's `pub use` of a
    /// dependency's name — the consumer binds it from the dependency's
    /// exports, the row's path naming the target's exporting spelling
    /// (head, interior, leaf — as ids), never a path chased across the
    /// boundary.
    HandOff { path: Vec<IdentId> },
    /// a dependency's declaration; `module` is the dependency module a
    /// qualified use walked to (`None` = its root); `decl` is what the
    /// dependency's own tree says of the leaf — asked once, in the graph,
    /// through `Pkg::decl_named`
    Dep {
        module: Option<ModuleId>,
        decl: DepDecl,
    },
}

/// What the dependency's own tree says of a leaf — the must-bind
/// message's four arms in their order (a non-`pub` decl the `pub` fix,
/// a `pub async fn` the async gap, a `pub` module const the
/// module-const refusal, anything else the bare law), beside the module
/// lane's fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DepDecl {
    /// an ordinary pub declaration — the exports decide whether it crosses
    Item,
    /// a `mod` row of the dependency — `use calc::{ math }` binds the
    /// MODULE (any vis: the module lane reads the row before any message)
    Module,
    /// declared, not `pub` — "mark it `pub` there"
    Private,
    /// a `pub async fn` — the exports carry no row (the async gap's one
    /// spelling)
    AsyncFn,
    /// a `pub` module const — it does not cross packages
    ModuleConst,
}

impl UseLeaf {
    /// the leaf's own name — the imported `Name` of the item
    pub(crate) fn name(&self, files: &PkgFiles) -> Name {
        self.node.get(files).names[self.index as usize]
    }

    /// the leaf's own spelling — sliced from ITS file's text (ids
    /// compare; text renders)
    pub(crate) fn text<'a>(&self, files: &'a PkgFiles) -> &'a str {
        files.text(InFile::new(self.file, self.name(files).span))
    }

    /// the dep head the leaf binds under: a hand-off binds under the
    /// re-exporting item's spelled head, any other leaf under its own
    /// item's
    pub(crate) fn dep_head(&self, files: &PkgFiles) -> IdentId {
        match &self.target {
            UseTarget::HandOff { path } => path[0],
            _ => self.node.get(files).path[0].ident,
        }
    }

    /// is the leaf a qualified binding — an interior walked between the
    /// head and the name? The classification answers: a hand-off's
    /// interior is its row path's, a dep leaf's is its walked module,
    /// an own leaf's its item's spelled path.
    pub(crate) fn is_qualified(&self, files: &PkgFiles) -> bool {
        match &self.target {
            UseTarget::HandOff { path } => path.len() > 2,
            UseTarget::Dep { module, .. } => module.is_some(),
            UseTarget::Own { .. } => self.node.get(files).path.len() >= 2,
        }
    }

    /// does the leaf bind a row of dep `head` at the prefix `module`
    /// (empty = the flat lane)? The leaf's own name must be `id`; one
    /// session interner interned the use and the export, so the ids
    /// compare. The flat lane takes any binding of the head and name (a
    /// flat row binds in every file whose use leaf matches, flat or
    /// qualified); the qualified lane matches the walked prefix.
    fn binds_under(
        &self,
        files: &PkgFiles,
        head: IdentId,
        module: &[IdentId],
        id: IdentId,
    ) -> bool {
        if self.name(files).ident != id || self.dep_head(files) != head {
            return false;
        }
        if module.is_empty() {
            return true;
        }
        match &self.target {
            UseTarget::HandOff { path } => path[1..path.len() - 1] == *module,
            _ => {
                let un = self.node.get(files);
                un.path.len() >= 2
                    && un.path[1..]
                        .iter()
                        .map(|n| n.ident)
                        .eq(module.iter().copied())
            }
        }
    }

    /// does the leaf carry a `pub` `use` — the only vis that lays a
    /// cross-package re-export row (a `pub(pkg)`/`pub(super)` re-export
    /// is the package-private edge and crosses nothing)?
    fn is_pub_use(&self, files: &PkgFiles) -> bool {
        self.node.get(files).vis() == Vis::Pub
    }
}

/// The package's `use` leaves, indexed once. The rows are private: a
/// reader asks a question, never walks the vectors.
#[derive(Clone)]
pub(crate) struct UseIndex {
    rows: Vec<UseLeaf>,
    /// every `use` ITEM's head, in source order — the item-level fact
    /// the leaves cannot carry (a names-empty item — `use dep::{};` —
    /// has no leaf, and its head still names a package)
    heads: Vec<IdentId>,
}

impl UseIndex {
    pub(crate) fn new(rows: Vec<UseLeaf>, heads: Vec<IdentId>) -> UseIndex {
        UseIndex { rows, heads }
    }

    /// every `use` item's head, in source order — the cross-package
    /// spelling gate's set (a qualified head spelling one of these is
    /// the position grammar's refusal, and the diagnostic names the use
    /// fix)
    pub(crate) fn head_ids(&self) -> impl Iterator<Item = IdentId> + '_ {
        self.heads.iter().copied()
    }

    /// every leaf, in source order (file order, item order, leaf order)
    /// — `declare` pass 0's read
    pub(crate) fn source_leaves(&self) -> impl Iterator<Item = &UseLeaf> {
        self.rows.iter()
    }

    /// every leaf a dependency's export may bind through: the rows
    /// without an own target (an own-package claim binds no dep row) —
    /// the binder's row order
    pub(crate) fn bindings(&self) -> impl Iterator<Item = &UseLeaf> {
        self.rows
            .iter()
            .filter(|b| !matches!(b.target, UseTarget::Own { .. }))
    }

    /// the `(file, leaf)` sites binding one export row: a host mod row
    /// binds under the LEAF of the qualified use that spelled its
    /// prefix; a bare row binds in every file whose use leaf (flat
    /// or qualified) matches — one session interner interned the use
    /// and the export, so the leaf's id IS the row's id.
    pub(crate) fn binding_sites(
        &self,
        files: &PkgFiles,
        head: IdentId,
        id: IdentId,
        module: &[IdentId],
    ) -> Vec<(ModuleId, IdentId)> {
        self.bindings()
            .filter(|b| b.binds_under(files, head, module, id))
            .map(|b| (b.file, b.name(files).ident))
            .collect()
    }

    /// the binding's own span: the use item that bound the `(file,
    /// leaf)` pair — the gate diagnostics' attribution site (a
    /// binding-gate error names the use line, not span 0). The
    /// no-position fallback covers a site no use leaf carries (never
    /// fires for the real bindings).
    pub(crate) fn bind_span(
        &self,
        files: &PkgFiles,
        site: ModuleId,
        id: IdentId,
    ) -> ModuleFileSpan {
        self.bindings()
            .find(|b| b.file == site && b.name(files).ident == id)
            .map(|b| b.span)
            .unwrap_or(ModuleFileSpan::NONE)
    }

    /// the first `pub use` of `id` from `head` — the re-export site an
    /// export row is spelled by (one name, one row)
    pub(crate) fn reexport_site(
        &self,
        files: &PkgFiles,
        head: IdentId,
        id: IdentId,
    ) -> Option<ModuleId> {
        self.bindings()
            .find(|b| b.dep_head(files) == head && b.name(files).ident == id && b.is_pub_use(files))
            .map(|b| b.file)
    }

    /// every `pub use` file of `id` from `head` (the consts lane — a
    /// `pub use` const binding is a re-export edge per file)
    pub(crate) fn pub_uses_from(
        &self,
        files: &PkgFiles,
        head: IdentId,
        id: IdentId,
    ) -> impl Iterator<Item = ModuleId> + '_ {
        let rows: Vec<ModuleId> = self
            .bindings()
            .filter(|b| {
                b.dep_head(files) == head && b.name(files).ident == id && b.is_pub_use(files)
            })
            .map(|b| b.file)
            .collect();
        rows.into_iter()
    }

    /// the own-package `pub use` bindings as `(file, leaf, target)`,
    /// source order — the own re-exports' input (the rows the unit's
    /// own exports re-spell)
    pub(crate) fn own_pub_uses(
        &self,
        files: &PkgFiles,
    ) -> impl Iterator<Item = (ModuleId, IdentId, ModuleId)> + '_ {
        let rows: Vec<(ModuleId, IdentId, ModuleId)> = self
            .rows
            .iter()
            .filter(|b| b.is_pub_use(files))
            .filter_map(|b| match b.target {
                UseTarget::Own { target } => Some((b.file, b.name(files).ident, target)),
                _ => None,
            })
            .collect();
        rows.into_iter()
    }
}
