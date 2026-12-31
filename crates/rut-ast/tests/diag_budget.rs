//! The bounded diagnostic panel law: one `DIAG_MAX` budget, exact-row
//! dedup, the root-cause `nesting too deep` row always retained, one
//! summary row appended when rows are dropped, and edit ≡ cold over a
//! budget-fenced document.

use rut_ast::lexer::diag::{Diag, DIAG_MAX, DIAG_SUMMARY};
use rut_ast::lexer::source::Edit;
use rut_ast::lexer::span::Span;
use rut_ast::Doc;
use rut_ast::Interner;

fn parse(src: &str) -> Doc {
    Doc::parse(src.to_string(), &mut Interner::new())
}

fn is_summary(d: &Diag) -> bool {
    d.message == DIAG_SUMMARY
}

fn assert_capped(doc: &Doc) {
    let errors = doc.ast().errors();
    assert_eq!(
        errors.len(),
        DIAG_MAX + 1,
        "want 32 rows plus the summary, got {}: {errors:?}",
        errors.len()
    );
    let real = errors.iter().filter(|d| !is_summary(d)).count();
    assert_eq!(real, DIAG_MAX, "32 real rows: {errors:?}");
    assert_eq!(
        errors.iter().filter(|d| is_summary(d)).count(),
        1,
        "exactly one summary row: {errors:?}"
    );
    let last = errors.last().expect("a panel row");
    assert!(is_summary(last), "summary is last: {errors:?}");
    assert_eq!(last.file, None, "summary has no file");
    assert_eq!(last.span, Span::new(0, 0), "summary has the zero span");
    // exact duplicate (file, span, message) keys never repeat
    for (i, a) in errors.iter().enumerate() {
        for b in &errors[i + 1..] {
            assert!(
                a.file != b.file || a.span != b.span || a.message != b.message,
                "duplicate panel rows: {a:?} == {b:?}"
            );
        }
    }
}

#[test]
fn a_hundred_lex_errors_cap_to_32_plus_summary() {
    let src = "@\n".repeat(100);
    let doc = parse(&src);
    assert_capped(&doc);
    assert!(
        doc.ast()
            .errors()
            .iter()
            .all(|d| is_summary(d) || d.message.starts_with("unexpected character")),
        "the kept rows are the first lex errors: {:?}",
        doc.ast().errors()
    );
}

#[test]
fn five_thousand_lex_error_lines_stay_bounded() {
    let src = "@@@\n".repeat(5000);
    let doc = parse(&src);
    assert_capped(&doc);
}

#[test]
fn a_hundred_parse_errors_cap_to_32_plus_summary() {
    let mut src = String::from("offer function main() -> nil {\n");
    for _ in 0..100 {
        src.push_str("    let = ;\n");
    }
    src.push_str("}\n");
    let doc = parse(&src);
    assert_capped(&doc);
}

#[test]
fn exact_duplicates_dedup_and_no_summary_when_under_budget() {
    let dup = Diag::new(Span::new(4, 5), "expected `)`");
    let other = Diag::new(Span::new(8, 9), "missing `)`");
    let rows = Doc::canonical_panel(vec![dup.clone(), dup.clone(), other.clone()]);
    assert_eq!(rows, vec![dup.clone(), other]);
    // the exact duplicate missing-`)` row is kept once
    assert_eq!(
        rows.iter().filter(|d| d.message == "expected `)`").count(),
        1
    );
}

#[test]
fn a_duplicate_missing_paren_row_appears_once_in_a_parse_panel() {
    let src = "function f() -> nil {\n    let x = foo(1;\n}\n";
    let doc = parse(src);
    let rows = doc.ast().errors();
    assert!(
        rows.iter().any(|d| d.message.contains("expected `)`")),
        "the missing-`)` row exists: {rows:?}"
    );
    for (i, a) in rows.iter().enumerate() {
        for b in &rows[i + 1..] {
            assert!(
                a.file != b.file || a.span != b.span || a.message != b.message,
                "exact duplicate row: {a:?} == {b:?}"
            );
        }
    }
}

#[test]
fn nesting_too_deep_is_retained_even_as_the_33rd_row() {
    let mut rows: Vec<Diag> = (0..DIAG_MAX)
        .map(|i| Diag::new(Span::new(i as u32, i as u32 + 1), format!("err {i}")))
        .collect();
    rows.push(Diag::new(Span::new(999, 1000), "nesting too deep"));
    let out = Doc::canonical_panel(rows);
    assert_eq!(out.len(), DIAG_MAX + 1, "{out:?}");
    assert_eq!(
        out.iter()
            .filter(|d| d.message == "nesting too deep")
            .count(),
        1,
        "the root cause survives: {out:?}"
    );
    assert!(is_summary(out.last().unwrap()), "summary last: {out:?}");
}

#[test]
fn a_parse_depth_row_survives_past_a_full_lex_panel() {
    let mut src = "@\n".repeat(40);
    src.push_str("const deep = 1");
    for _ in 0..100 {
        src.push_str(" + 1");
    }
    src.push_str(";\n");
    let doc = parse(&src);
    let errors = doc.ast().errors();
    assert!(
        errors.iter().any(|d| d.message == "nesting too deep"),
        "the depth row survives the budget: {errors:?}"
    );
    assert!(
        errors.last().is_some_and(is_summary),
        "summary last: {errors:?}"
    );
    assert!(errors.len() <= DIAG_MAX + 1, "bounded: {}", errors.len());
}

fn assert_edit_cold(old: &str, new: &str) {
    let mut names = Interner::new();
    let mut doc = Doc::parse(old.to_string(), &mut names);
    doc.edit(Edit::between(old, new), &mut names);
    let cold = parse(new);
    assert_eq!(
        doc.ast().errors(),
        cold.ast().errors(),
        "edit panel ≡ cold: {old:?} -> {new:?}"
    );
    let errors = doc.ast().errors();
    assert!(
        errors.iter().filter(|d| is_summary(d)).count() <= 1,
        "summary never duplicates on edit: {errors:?}"
    );
}

#[test]
fn edit_equals_cold_on_a_lex_budget_fenced_file() {
    let old = format!("{}const tail = 1;\n", "@\n".repeat(80));
    let new = old.replace("const tail = 1;", "const tail = 2;");
    assert_edit_cold(&old, &new);
    // and editing inside the lex-error region itself
    let changed = old.replacen("@\n", "#\n", 1);
    assert_edit_cold(&old, &changed);
}

#[test]
fn edit_equals_cold_on_a_parse_budget_fenced_file() {
    let mut old = String::from("offer function main() -> nil {\n");
    for _ in 0..60 {
        old.push_str("    let = ;\n");
    }
    old.push_str("    let ok = 1;\n}\n");
    let doc = parse(&old);
    assert_capped(&doc);
    let new = old.replace("let ok = 1;", "let ok = 2;");
    assert_edit_cold(&old, &new);
    // the overflowing prefix keeps its summary when the tail changes
    let mut names = Interner::new();
    let mut edited = Doc::parse(old.clone(), &mut names);
    edited.edit(Edit::between(&old, &new), &mut names);
    assert_eq!(
        edited
            .ast()
            .errors()
            .iter()
            .filter(|d| is_summary(d))
            .count(),
        1,
        "exactly one summary after edit: {:?}",
        edited.ast().errors()
    );
    // an edit that repairs one early error still equals cold
    let repaired = old.replacen("    let = ;\n", "    let a = 1;\n", 1);
    assert_edit_cold(&old, &repaired);
}
