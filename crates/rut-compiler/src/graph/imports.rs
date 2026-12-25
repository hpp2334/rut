//! The import index: every import leaf of one package, resolved to
//! what it denotes. The graph's `resolve_imports` produces it once —
//! the ONE classification of an import, asked of the package table and
//! each dependency's own tree in the graph — and the package compile
//! reads the answers: the binder, `declare`'s pass 0 and the export
//! lay walk the same rows. Nothing re-resolves a leaf.

use rut_ast::{Handle, ImportNode, Name};
use rut_ir::IdentId;

use crate::filed::InFile;
use crate::module_tree::ModuleId;
use crate::session::files::{ModuleFileSpan, PkgFiles};

/// One imported name of one import item, as its file bound it — the
/// classification complete: the graph answered what the leaf denotes
/// ([`ImportTarget`]), so no reader re-resolves it.
#[derive(Clone)]
pub(crate) struct ImportLeaf {
    /// the import item — a root item, the only place an import can be
    /// (Law 1); clause and vis read through it, nothing re-described
    pub(crate) node: InFile<Handle<ImportNode>>,
    /// which imported name of the item this leaf is (a namespace
    /// clause has the one)
    pub(crate) index: u32,
    /// the module whose import wrote it
    pub(crate) file: ModuleId,
    /// the import ITEM's span — the error site
    pub(crate) span: ModuleFileSpan,
    /// what the leaf binds: a declaration's name, or a namespace
    pub(crate) kind: LeafKind,
    /// the classification, complete
    pub(crate) target: ImportTarget,
}

/// What the leaf binds: a declaration's name, or a module's export
/// surface (reached only as a path head).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LeafKind {
    Decl,
    Namespace,
}

/// What the leaf denotes — the graph's answer, complete.
#[derive(Clone)]
pub(crate) enum ImportTarget {
    /// the own-package lane: the specifier named a row of this
    /// package — the leaf binds through the target module
    Own { target: ModuleId },
    /// a dependency's declaration; `node` is the dep's node index in
    /// the collected graph (the binding key — the leaf matches the
    /// [`BoundDep`](super::BoundDep) that carries it), `module` the
    /// dependency module a re-export chain walked to (`[]` = its
    /// root), `decl` what the dependency's own tree says of the leaf
    /// — asked once, in the graph, through `Pkg::decl_named`
    Dep {
        node: usize,
        module: Vec<IdentId>,
        decl: DepDecl,
    },
}

/// What the dependency's own tree says of a leaf — the must-bind
/// message's arms in their order (a non-exported decl the fix, an
/// exported async function the async gap, an exported module const
/// the module-const refusal, anything else the bare law).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DepDecl {
    /// an ordinary exported declaration — the exports decide whether
    /// it crosses
    Item,
    /// declared, not exported — "mark it `export` there"
    Private,
    /// an exported async function — the exports carry no row (the
    /// async gap's one spelling: a generic one)
    AsyncFn,
    /// an exported module const — it does not cross packages
    ModuleConst,
}

impl ImportLeaf {
    /// the leaf's own name — the imported `Name` of the item (each
    /// alias, else each name; a namespace clause its one name)
    pub(crate) fn name(&self, files: &PkgFiles) -> Name {
        let d = self.node.get(files);
        d.local_names()
            .nth(self.index as usize)
            .expect("the leaf's index is in range")
    }

    /// the leaf's own spelling — sliced from ITS file's text (ids
    /// compare; text renders)
    pub(crate) fn text<'a>(&self, files: &'a PkgFiles) -> &'a str {
        files.text(InFile::new(self.file, self.name(files).span))
    }

    /// does the leaf carry the re-export edge (`export`/`export(pkg)
    /// … from`) — the only vis that lays a cross-package re-export
    /// row (an `export(pkg)` re-export is the package-private edge
    /// and crosses nothing)?
    pub(crate) fn is_reexport(&self, files: &PkgFiles) -> bool {
        self.node.get(files).vis() == rut_ast::Vis::Pub
    }
}

/// The package's import leaves, indexed once. The rows are private: a
/// reader asks a question, never walks the vectors.
#[derive(Clone)]
pub(crate) struct ImportIndex {
    rows: Vec<ImportLeaf>,
}

impl ImportIndex {
    pub(crate) fn new(rows: Vec<ImportLeaf>) -> ImportIndex {
        ImportIndex { rows }
    }

    /// an empty index — the parked scope's placeholder
    pub(crate) fn empty() -> ImportIndex {
        ImportIndex { rows: Vec::new() }
    }

    /// every leaf, in source order (file order, item order, leaf
    /// order) — `declare` pass 0's read
    pub(crate) fn source_leaves(&self) -> impl Iterator<Item = &ImportLeaf> {
        self.rows.iter()
    }

    /// every leaf a dependency's export may bind through: the rows
    /// with a dep target (an own claim binds no dep row) — the
    /// binder's row order
    pub(crate) fn bindings(&self) -> impl Iterator<Item = &ImportLeaf> {
        self.rows
            .iter()
            .filter(|b| matches!(b.target, ImportTarget::Dep { .. }))
    }

    /// every namespace leaf, in source order — the binder's namespace
    /// tree roots (a namespace is reached only as a path head)
    pub(crate) fn namespaces(&self) -> impl Iterator<Item = &ImportLeaf> {
        self.rows.iter().filter(|b| b.kind == LeafKind::Namespace)
    }

    /// the own-package namespace leaf binding `name` in `file` — the
    /// target module the name's path head denotes
    pub(crate) fn own_namespace_target(
        &self,
        files: &PkgFiles,
        file: ModuleId,
        name: IdentId,
    ) -> Option<ModuleId> {
        self.rows.iter().find_map(|b| {
            if b.file != file || b.kind != LeafKind::Namespace || b.name(files).ident != name {
                return None;
            }
            match &b.target {
                ImportTarget::Own { target } => Some(*target),
                ImportTarget::Dep { .. } => None,
            }
        })
    }

    /// the `(file, leaf)` sites binding one export row of dep `node`
    /// at the module prefix `module` (empty = the root): a re-export
    /// chain's walked module is the leaf's own walked module. The
    /// leaf's own name must be `id`; one session interner interned
    /// the import and the export, so the ids compare.
    pub(crate) fn binding_sites(
        &self,
        files: &PkgFiles,
        node: usize,
        id: IdentId,
        module: &[IdentId],
    ) -> Vec<(ModuleId, IdentId)> {
        self.bindings()
            .filter(|b| b.binds_row(files, node, module, id))
            .map(|b| (b.file, b.name(files).ident))
            .collect()
    }

    /// the binding's own span: the import item that bound the `(file,
    /// leaf)` pair — the gate diagnostics' attribution site (a
    /// binding-gate error names the import line, not span 0). The
    /// no-position fallback covers a site no import leaf carries
    /// (never fires for the real bindings).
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

    /// the first re-export file of `id` from dep `node` — the file an
    /// export row is re-spelled by (one name, one row)
    pub(crate) fn reexport_file(
        &self,
        files: &PkgFiles,
        node: usize,
        id: IdentId,
    ) -> Option<ModuleId> {
        self.bindings()
            .find(|b| b.matches_dep(files, node, id) && b.is_reexport(files))
            .map(|b| b.file)
    }

    /// every re-export file of `id` from dep `node` (the consts lane —
    /// an exported const binding is a re-export edge per file)
    pub(crate) fn pub_files(
        &self,
        files: &PkgFiles,
        node: usize,
        id: IdentId,
    ) -> impl Iterator<Item = ModuleId> + '_ {
        let rows: Vec<ModuleId> = self
            .bindings()
            .filter(|b| b.matches_dep(files, node, id) && b.is_reexport(files))
            .map(|b| b.file)
            .collect();
        rows.into_iter()
    }

    /// the re-export bindings of dep `node` as `(file, leaf, target)`,
    /// source order — the own re-exports' input (the rows the unit's
    /// own exports re-spell)
    pub(crate) fn own_reexports(
        &self,
        files: &PkgFiles,
    ) -> impl Iterator<Item = (ModuleId, IdentId, ModuleId)> + '_ {
        let rows: Vec<(ModuleId, IdentId, ModuleId)> = self
            .rows
            .iter()
            .filter(|b| b.is_reexport(files))
            .filter_map(|b| match b.target {
                ImportTarget::Own { target } => Some((b.file, b.name(files).ident, target)),
                _ => None,
            })
            .collect();
        rows.into_iter()
    }
}

impl ImportLeaf {
    /// does the leaf bind a row of dep `node` at the prefix `module`
    /// (empty = the root lane)? The leaf's own name must be `id`; one
    /// session interner interned the import and the export, so the
    /// ids compare. The root lane takes any binding of the dep and
    /// name (a root row binds in every file whose leaf matches,
    /// walked or not); the walked lane matches its own prefix.
    /// does the leaf bind the row `(dep node, module prefix, name
    /// id)`? The root lane takes any walked prefix; the walked lane
    /// matches its own.
    fn binds_row(&self, files: &PkgFiles, node: usize, module: &[IdentId], id: IdentId) -> bool {
        self.name(files).ident == id && self.matches_dep_prefix(files, node, module)
    }

    /// does the leaf bind dep `node`'s root at name `id`?
    fn matches_dep(&self, files: &PkgFiles, node: usize, id: IdentId) -> bool {
        self.name(files).ident == id && self.matches_dep_prefix(files, node, &[])
    }

    /// the dep target's node + walked prefix test (the root lane takes
    /// any walked prefix)
    fn matches_dep_prefix(&self, _files: &PkgFiles, node: usize, module: &[IdentId]) -> bool {
        match &self.target {
            ImportTarget::Dep {
                node: n, module: m, ..
            } => {
                *n == node
                    && (module.is_empty()
                        || (m.len() == module.len() && m.iter().eq(module.iter())))
            }
            ImportTarget::Own { .. } => false,
        }
    }
}
