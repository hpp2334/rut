//! Program-graph compilation — the graph compiler.
//!
//! The graph is the manifests' package order and each package's
//! compiled data: `ProgramGraph` collects and topologically orders the
//! program, `Walk` gates it and walks every package once. Import
//! resolution and compile inputs belong to the package compile
//! (`pkg::imports`, `pkg::inputs`); the graph hands each compile only
//! its compiled dependency data (`CompiledDeps`).

// crate-internal (never public — the graph stages are sealed)
mod program;
mod walk;

pub(crate) use program::{CompiledDeps, ProgramGraph, ReachedDep};
pub(crate) use walk::diag_file;
pub(crate) use walk::Walk;

use rut_ast::lexer::diag::Diag;

use crate::identity::Spec;
use crate::link::Linked;
use crate::session::PackageTable;

/// The compiler-internal result of a graph walk: diagnostics beside the
/// private linked program (present only when the diagnostic list is empty).
pub(crate) struct CompileOutcome {
    pub(crate) diags: Vec<Diag>,
    pub(crate) linked: Option<Linked>,
}

/// One compile diagnostic beside the package key it belongs to.
pub(crate) struct OwnedDiag {
    pub(crate) pkg: Spec,
    pub(crate) diag: Diag,
}

/// The session's package-label rule, built once for a compile or a link.
pub(crate) struct DiagLabels {
    labels: std::collections::HashMap<Spec, String>,
}

impl DiagLabels {
    pub(crate) fn of(table: &PackageTable) -> Self {
        let labels = table
            .specs()
            .into_iter()
            .map(|spec| {
                let label = table.label(&spec).into_owned();
                (spec, label)
            })
            .collect();
        DiagLabels { labels }
    }

    pub(crate) fn package_label(&self, spec: &Spec) -> &str {
        self.labels.get(spec).map(String::as_str).unwrap_or("")
    }
}

/// Spell each owned diagnostic's file key through the label rule.
pub(crate) fn label_owned(diags: Vec<OwnedDiag>, labels: &DiagLabels) -> Vec<Diag> {
    diags
        .into_iter()
        .map(|d| match d.diag.file.clone() {
            Some(key) => d
                .diag
                .in_file(diag_file(labels.package_label(&d.pkg), &key)),
            None => d.diag,
        })
        .collect()
}
