//! Function label lookup (the declared row or the imported binding's
//! row — compiler labels, never a reverse interner read). Type labels
//! route through `LabelNames`/`label` (`pkg/label.rs`).

use rut_ast::IdentId;

use super::PkgScope;
use crate::keyed::DeclSpec;
use crate::pkg::build::Build;

impl<'a> PkgScope<'a> {
    /// A free function's label: the declared row, or the imported row that
    /// bound the name.
    pub(crate) fn fn_label(&self, build: &Build<'_>, id: IdentId) -> Option<crate::vocab::Name> {
        build
            .decls()
            .iter()
            .find(|d| d.name.id == id && matches!(&d.kind, DeclSpec::Function { .. }))
            .map(|d| d.name.clone())
            .or_else(|| {
                self.foreign_generic_fns
                    .values()
                    .find(|g| g.name.id == id)
                    .map(|g| g.name.clone())
            })
            .or_else(|| {
                self.foreign_fns
                    .values()
                    .find(|f| f.name.id == id)
                    .map(|f| f.name.clone())
            })
    }

    /// A free function's display text (its row label).
    pub(crate) fn fn_text(&self, build: &Build<'_>, id: IdentId) -> String {
        self.fn_label(build, id)
            .map(|n| n.text.to_string())
            .unwrap_or_default()
    }
}
