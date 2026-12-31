//! Driver-side compile-diagnostic rendering: the compiler answers
//! structured `PackageDiag` rows; the driver owns the source map and renders
//! them through the one caret renderer.

use std::collections::BTreeMap;

use rut_ast::lexer::diag::{render_diags_grouped, Diag as AstDiag};
use rut_ast::lexer::span::Span;
use rut_compiler::PackageDiag;

/// Render structured compile diagnostics against the driver's loaded
/// source map (keyed by the same package/module labels the compiler used).
pub(crate) fn render(diags: &[PackageDiag], sources: &BTreeMap<String, String>) -> String {
    let ast_diags: Vec<AstDiag> = diags
        .iter()
        .map(|d| {
            let diag = AstDiag::new(Span::new(d.start, d.end), d.message.clone());
            if d.file.is_empty() {
                diag
            } else {
                diag.in_file(d.file.clone())
            }
        })
        .collect();
    let source_refs: BTreeMap<String, &str> = sources
        .iter()
        .map(|(k, v)| (k.clone(), v.as_str()))
        .collect();
    render_diags_grouped(&ast_diags, &source_refs, None)
}
