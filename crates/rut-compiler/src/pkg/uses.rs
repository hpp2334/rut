//! The checker's record of the unit's `use` statements: one leaf of one
//! `use` item, as its importing file bound it, indexed once — the
//! binder and `collect` pass 0 read the SAME rows.

use rut_ast::Name;

use crate::session::files::ModuleFileSpan;
use rut_ir::IdentId;

use crate::module_tree::ModuleId;

/// One leaf of one `use` item, as the importing file bound it.
pub(crate) struct UseLeaf {
    /// the leaf's id AND its own spelling (`Ctx::spelling`)
    pub(crate) name: Name,
    /// the importing file's module
    pub(crate) file: ModuleId,
    /// `path[0]` — a dep's rows key on it
    pub(crate) head: String,
    /// `path.len() >= 2`
    pub(crate) qualified: bool,
    /// `head::path[1..]::{leaf}` when qualified
    pub(crate) composed: String,
    /// the dep tree node the prefix walks to
    pub(crate) dep_module: Option<ModuleId>,
    /// the only vis that lays a cross-package row — a full `pub use`
    /// (a `pub(pkg)`/`pub(super)` re-export is the package-private edge
    /// and crosses nothing, so its bindings ride no exports)
    pub(crate) pub_use: bool,
    /// the use ITEM's span — the error site
    pub(crate) span: ModuleFileSpan,
    /// `Some(target)` — an own-package claim (the intra-package lane,
    /// never a dep row)
    pub(crate) own_target: Option<ModuleId>,
}

/// The unit's `use` statements, indexed once. The rows are private: a
/// reader asks a question, never walks the vectors.
pub(crate) struct UseIndex {
    /// every SOURCE leaf, item order then leaf order
    rows: Vec<UseLeaf>,
    /// the cross-package hand-offs, `foreign_uses` order — law 3's
    /// synthetic rows sharing their origin's `(file, leaf)` site
    hand_offs: Vec<UseLeaf>,
}

impl UseIndex {
    pub(crate) fn new(rows: Vec<UseLeaf>, hand_offs: Vec<UseLeaf>) -> UseIndex {
        UseIndex { rows, hand_offs }
    }

    /// every source row in item order — `collect` pass 0's read
    pub(crate) fn source_leaves(&self) -> impl Iterator<Item = &UseLeaf> {
        self.rows.iter()
    }

    /// every row a dep's export may bind through: the rows without an
    /// own target, then the hand-offs — the binder's row order
    pub(crate) fn bindings(&self) -> impl Iterator<Item = &UseLeaf> {
        self.rows
            .iter()
            .filter(|r| r.own_target.is_none())
            .chain(self.hand_offs.iter())
    }

    /// the `(file, leaf)` sites binding one export row: a host mod row
    /// binds under the LEAF of the qualified use that composed its
    /// spelling; a bare row binds in every file whose use leaf (flat
    /// or qualified) matches — one session interner interned the use
    /// and the export, so the leaf's id IS the row's id. Own-package
    /// claims are not sites (the rows without an own target carry no
    /// dep binding).
    pub(crate) fn binding_sites(
        &self,
        head: &str,
        id: IdentId,
        module: &[Box<str>],
        text: &str,
    ) -> Vec<(ModuleId, IdentId)> {
        if !module.is_empty() {
            self.bindings()
                .filter(|b| b.qualified && b.head == head && b.composed == text)
                .map(|b| (b.file, b.name.ident))
                .collect()
        } else {
            self.bindings()
                .filter(|b| b.head == head && b.name.ident == id)
                .map(|b| (b.file, b.name.ident))
                .collect()
        }
    }

    /// the binding's own span: the use item that bound the `(file,
    /// leaf)` pair — the gate diagnostics' attribution site (a
    /// binding-gate error names the use line, not span 0). The
    /// no-position fallback covers a site no use row carries (never
    /// fires for the real bindings; the hand-off rows share their
    /// origin's span).
    pub(crate) fn bind_span(&self, site: ModuleId, id: IdentId) -> ModuleFileSpan {
        self.bindings()
            .find(|b| b.file == site && b.name.ident == id)
            .map(|b| b.span)
            .unwrap_or(ModuleFileSpan::NONE)
    }

    /// the first `pub use` of `id` from `head` — the re-export site an
    /// export row is spelled by (one name, one row)
    pub(crate) fn reexport_site(&self, head: &str, id: IdentId) -> Option<ModuleId> {
        self.bindings()
            .find(|b| b.head == head && b.name.ident == id && b.pub_use)
            .map(|b| b.file)
    }

    /// every `pub use` file of `id` from `head` (the consts lane — a
    /// `pub use` const binding is a re-export edge per file)
    pub(crate) fn pub_uses_from(
        &self,
        head: &str,
        id: IdentId,
    ) -> impl Iterator<Item = ModuleId> + '_ {
        let mut files = Vec::new();
        for b in self.bindings() {
            if b.head == head && b.name.ident == id && b.pub_use {
                files.push(b.file);
            }
        }
        files.into_iter()
    }

    /// the own-package `pub use` bindings as `(file, leaf, target)`,
    /// item order then leaf order — the own re-exports' input (the
    /// rows the unit's own exports re-spell)
    pub(crate) fn own_pub_uses(&self) -> impl Iterator<Item = (ModuleId, IdentId, ModuleId)> + '_ {
        self.rows
            .iter()
            .filter(|r| r.pub_use)
            .filter_map(|r| r.own_target.map(|target| (r.file, r.name.ident, target)))
    }
}
