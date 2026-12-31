//! The compile-side panel budget: one package's diagnostics dedup,
//! cap at `DIAG_MAX`, append exactly one summary row, and render that
//! panel with the summary printed once at the end.

use rut_ast::lexer::diag::{DIAG_MAX, DIAG_SUMMARY};
mod common;
use common::TestPkg;
use rut_compiler::{Compilation, Spec};

fn compile(src: &str) -> Compilation {
    let spec = Spec::new("test", 0);
    let pkg = TestPkg::new("test", 0, src);
    common::compile(&[pkg], &spec)
}

#[test]
fn a_hundred_compile_errors_cap_to_32_plus_summary() {
    let mut src = String::from("offer function main() -> nil {\n");
    for i in 0..100 {
        src.push_str(&format!("    let x{i} = nope{i}();\n"));
    }
    src.push_str("    return;\n}\n");
    let out = compile(&src);
    let diags = out.diags();
    assert_eq!(
        diags.len(),
        DIAG_MAX + 1,
        "want 32 rows plus the summary, got {}: {diags:?}",
        diags.len()
    );
    let summary = diags.iter().filter(|d| d.message == DIAG_SUMMARY).count();
    assert_eq!(summary, 1, "exactly one summary row: {diags:?}");
    assert_eq!(
        diags.iter().filter(|d| d.message != DIAG_SUMMARY).count(),
        DIAG_MAX,
        "32 real rows: {diags:?}"
    );
    let last = diags.last().expect("a diag row");
    assert_eq!(last.message, DIAG_SUMMARY, "summary is last: {diags:?}");
    assert!(last.file.is_empty(), "summary has no file: {diags:?}");
    // exact duplicate rows were dropped
    for (i, a) in diags.iter().enumerate() {
        for b in &diags[i + 1..] {
            assert!(
                a.file != b.file || a.start != b.start || a.end != b.end || a.message != b.message,
                "duplicate package diag: {a:?} == {b:?}"
            );
        }
    }
    assert!(
        out.emit_wasm().is_err(),
        "the broken package refuses emission"
    );
}

#[test]
fn a_hundred_parse_errors_through_the_compiler_are_capped_and_render_once() {
    let mut src = String::from("offer function main() -> nil {\n");
    for _ in 0..100 {
        src.push_str("    let = ;\n");
    }
    src.push_str("}\n");
    let out = compile(&src);
    let diags = out.diags();
    assert_eq!(
        diags.len(),
        DIAG_MAX + 1,
        "at most 32 rows plus one summary: {}",
        diags.len()
    );
    assert_eq!(
        diags.iter().filter(|d| d.message == DIAG_SUMMARY).count(),
        1,
        "one summary row: {diags:?}"
    );
    assert_eq!(diags.last().unwrap().message, DIAG_SUMMARY);

    let text = common::render_diags(&out, &[]);
    assert!(
        text.len() <= 64 * 1024,
        "bounded render: {} bytes",
        text.len()
    );
    assert_eq!(
        text.matches(&format!("error: {DIAG_SUMMARY}")).count(),
        1,
        "summary renders exactly once:\n{text}"
    );
    assert_eq!(
        text.matches("error: ").count(),
        DIAG_MAX + 1,
        "32 rows plus one summary:\n{text}"
    );
    assert_eq!(
        text.matches("  --> ").count(),
        DIAG_MAX,
        "32 position lines:\n{text}"
    );
    let last = text.lines().last().unwrap_or("");
    assert_eq!(
        last,
        format!("error: {DIAG_SUMMARY}"),
        "summary renders last:\n{text}"
    );
}
