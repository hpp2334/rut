//! The bounded diagnostic panel law: one `DIAG_MAX` budget, exact-row
//! dedup, the root-cause `nesting too deep` row always retained, and one
//! summary row appended when rows are dropped — over a cold parse of a
//! budget-fenced document.

mod common;

use rut_ast::lexer::diag::{Diag, DiagBudget, DIAG_MAX, DIAG_SUMMARY};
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

#[test]
fn a_lex_budget_fenced_file_caps_to_32_plus_summary() {
    let old = format!("{}const tail = 1;\n", "@\n".repeat(80));
    let doc = parse(&old);
    assert_capped(&doc);
}

#[test]
fn a_parse_budget_fenced_file_keeps_one_summary() {
    let mut old = String::from("offer function main() -> nil {\n");
    for _ in 0..60 {
        old.push_str("    let = ;\n");
    }
    old.push_str("    let ok = 1;\n}\n");
    let doc = parse(&old);
    assert_capped(&doc);
    assert_eq!(
        doc.ast().errors().iter().filter(|d| is_summary(d)).count(),
        1,
        "exactly one summary: {:?}",
        doc.ast().errors()
    );
    // repairing one early error still leaves the overflowing prefix capped
    let repaired = old.replacen("    let = ;\n", "    let a = 1;\n", 1);
    let doc = parse(&repaired);
    assert_capped(&doc);
}

#[test]
fn lexer_retains_32_rows_and_sets_overflow_on_the_33rd_unique_row() {
    let (_, diags) = common::lex(&"@".repeat(33));
    assert_eq!(diags.rows().len(), DIAG_MAX, "{:?}", diags.rows().len());
    assert!(
        diags.overflow(),
        "the first unique row past the cap sets overflow"
    );
    assert!(diags
        .rows()
        .iter()
        .all(|d| d.message == "unexpected character `@`"));
    let (_, diags) = common::lex(&"@".repeat(32));
    assert_eq!(diags.rows().len(), DIAG_MAX);
    assert!(
        !diags.overflow(),
        "exactly 32 retained rows is not overflow"
    );
}

#[test]
fn one_budget_across_producers_lex_rows_first_then_parse_rows() {
    // 20 lex errors + 20 parse errors = 40 unique rows: exactly 32 are
    // retained (lex rows first, the first 12 parse rows after them) and
    // one summary closes the panel.
    let src = format!(
        "offer function main() -> nil {{\n{}{}\n}}\n",
        "@\n".repeat(20),
        "    let = ;\n".repeat(20)
    );
    let doc = parse(&src);
    let errors = doc.ast().errors();
    assert_eq!(errors.len(), DIAG_MAX + 1, "{errors:?}");
    let real = &errors[..DIAG_MAX];
    let lex_rows = real
        .iter()
        .filter(|d| d.message.starts_with("unexpected character"))
        .count();
    assert_eq!(lex_rows, 20, "the 20 lex rows come first: {errors:?}");
    assert!(
        real[20..]
            .iter()
            .all(|d| !d.message.starts_with("unexpected character")),
        "parse rows follow the lex rows: {errors:?}"
    );
    assert!(
        is_summary(errors.last().unwrap()),
        "summary last: {errors:?}"
    );
}

#[test]
fn a_depth_row_past_the_cap_evicts_the_last_retained_row() {
    // 33 lex errors fill the budget (the 33rd sets overflow), then a deep
    // parse fires the one exempt `nesting too deep` row: it evicts the
    // last retained row and stays last, ahead of the summary.
    let mut src = "@\n".repeat(33);
    src.push_str("const deep = 1");
    for _ in 0..100 {
        src.push_str(" + 1");
    }
    src.push_str(";\n");
    let doc = parse(&src);
    let errors = doc.ast().errors();
    assert_eq!(errors.len(), DIAG_MAX + 1, "{errors:?}");
    let real = &errors[..DIAG_MAX];
    assert_eq!(
        real.last().map(|d| d.message.as_str()),
        Some("nesting too deep"),
        "the exempt row is retained LAST (the last retained row was evicted): {errors:?}"
    );
    let lex_rows = real
        .iter()
        .filter(|d| d.message.starts_with("unexpected character"))
        .count();
    assert_eq!(
        lex_rows,
        DIAG_MAX - 1,
        "one lex row was evicted: {errors:?}"
    );
    assert!(
        is_summary(errors.last().unwrap()),
        "summary last: {errors:?}"
    );
}

// ---- the budget's own doors: the three facts ----

#[test]
fn the_budget_never_retains_more_than_diag_max_rows() {
    // past the cap: every unique row beyond DIAG_MAX is dropped
    let mut budget = DiagBudget::new();
    for i in 0..(DIAG_MAX + 10) as u32 {
        budget.push(Diag::new(Span::new(i, i + 1), format!("err {i}")));
    }
    assert_eq!(
        budget.rows().len(),
        DIAG_MAX,
        "the cap holds: {:?}",
        budget.rows()
    );
    assert!(budget.overflow(), "a dropped row sets overflow");
    // exactly at the cap: every row retained, nothing dropped
    let mut budget = DiagBudget::new();
    for i in 0..DIAG_MAX as u32 {
        budget.push(Diag::new(Span::new(i, i + 1), format!("err {i}")));
    }
    assert_eq!(budget.rows().len(), DIAG_MAX);
    assert!(
        !budget.overflow(),
        "exactly DIAG_MAX retained rows is not overflow"
    );
}

#[test]
fn budget_rows_are_distinct_by_file_span_message() {
    let mut budget = DiagBudget::new();
    let dup = || Diag::new(Span::new(4, 5), "expected `)`");
    assert!(budget.push(dup()), "the first row is retained");
    for _ in 0..3 {
        assert!(
            !budget.push(dup()),
            "an exact duplicate is never retained twice"
        );
    }
    // the same span and message under another file is a distinct row,
    // and so is another span under the same message
    assert!(budget.push(dup().in_file("pkg/other")));
    assert!(budget.push(Diag::new(Span::new(6, 7), "expected `)`")));
    let rows = budget.rows();
    assert_eq!(rows.len(), 3, "{rows:?}");
    for (i, a) in rows.iter().enumerate() {
        for b in &rows[i + 1..] {
            assert!(
                a.file != b.file || a.span != b.span || a.message != b.message,
                "duplicate budget rows: {a:?} == {b:?}"
            );
        }
    }
}

#[test]
fn a_dropped_row_leaves_exactly_one_summary_row_at_the_panels_end() {
    // past the cap: the finished panel is DIAG_MAX real rows plus one
    // summary row, last
    let mut budget = DiagBudget::new();
    for i in 0..(DIAG_MAX + 1) as u32 {
        budget.push(Diag::new(Span::new(i, i + 1), format!("err {i}")));
    }
    assert!(budget.overflow());
    let out = budget.finish();
    assert_eq!(out.len(), DIAG_MAX + 1, "{out:?}");
    assert!(
        out.last().is_some_and(|d| d.message == DIAG_SUMMARY),
        "the summary is last: {out:?}"
    );
    assert!(
        out[..out.len() - 1]
            .iter()
            .all(|d| d.message != DIAG_SUMMARY),
        "exactly one summary row: {out:?}"
    );
}

#[test]
fn nothing_dropped_finishes_with_no_summary_row() {
    let mut budget = DiagBudget::new();
    for i in 0..DIAG_MAX as u32 {
        budget.push(Diag::new(Span::new(i, i + 1), format!("err {i}")));
    }
    assert!(!budget.overflow());
    let out = budget.finish();
    assert_eq!(out.len(), DIAG_MAX);
    assert!(
        out.iter().all(|d| d.message != DIAG_SUMMARY),
        "no dropped rows, no summary: {out:?}"
    );
}

#[test]
fn a_summary_row_in_the_input_sets_overflow_and_is_never_retained() {
    // the fold's contract (a canonical panel re-folded, as the
    // compiler's walk does): the input's summary row sets overflow,
    // rides past the retained rows, and `finish` answers exactly one
    // summary row at the end — however short the panel is
    let mut budget = DiagBudget::new();
    let real = Diag::new(Span::new(1, 2), "err");
    assert!(budget.push(real.clone()));
    assert!(!budget.push(Diag::new(Span::new(0, 0), DIAG_SUMMARY)));
    assert!(budget.overflow(), "the input's summary row sets overflow");
    assert!(
        budget.rows().iter().all(|d| d.message != DIAG_SUMMARY),
        "the summary row is not retained: {:?}",
        budget.rows()
    );
    let out = budget.finish();
    assert_eq!(
        out,
        vec![real, Diag::new(Span::new(0, 0), DIAG_SUMMARY)],
        "one summary row, last: {out:?}"
    );
}
