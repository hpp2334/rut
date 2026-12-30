//! Snapshot pins for the one diagnostic renderer's exact output:
//! the file-less single-file fallback, a file-labeled arrow, a
//! multi-byte caret span, multi-file stable ordering, and the
//! position-only/absent-source edge shapes.

use std::collections::BTreeMap;

use rut_ast::lexer::diag::{render_diags, render_diags_grouped, Diag};
use rut_ast::lexer::span::Span;

#[test]
fn fileless_single_file_fallback_uses_line_column_and_caret() {
    let src = "let x = 1;\nx = 2;\n";
    let lo = src.find("x = 2").unwrap() as u32;
    let out = render_diags(
        src,
        &[Diag::new(Span::new(lo, lo + 5), "cannot reassign `x`")],
    );
    assert_eq!(
        out,
        "error: cannot reassign `x`\n  --> line 2, column 1\n   2 | x = 2;\n     | ^^^^^\n"
    );
}

#[test]
fn file_labeled_arrow_spells_label_line_col() {
    let src = "line one\nline two\n";
    let mut sources = BTreeMap::new();
    sources.insert("app/src/index.rut".to_string(), src);
    let diag = Diag::new(Span::new(5, 8), "bad name").in_file("app/src/index.rut");
    let out = render_diags_grouped(&[diag], &sources, None);
    assert_eq!(
        out,
        "error: bad name\n  --> app/src/index.rut:1:6\n   1 | line one\n     |      ^^^\n"
    );
}

#[test]
fn multi_byte_span_uses_char_columns_and_char_carets() {
    // the span covers the second `café` on line 2; both the leading
    // first `café` and the spanned word are multi-byte, so byte columns
    // would disagree with the char column and caret width
    let src = "let café = 1;\nlet café = café;\n";
    let lo = src.rfind("café").unwrap() as u32;
    let hi = lo + "café".len() as u32;
    let out = render_diags(src, &[Diag::new(Span::new(lo, hi), "`café` is const")]);
    assert_eq!(
        out,
        "error: `café` is const\n  --> line 2, column 12\n   2 | let café = café;\n     |            ^^^^\n"
    );
}

#[test]
fn multi_file_output_sorts_stably_by_file_then_span_start() {
    let mut sources = BTreeMap::new();
    sources.insert("a.rut".to_string(), "aaa bbb\n");
    sources.insert("b.rut".to_string(), "ccc ddd\n");
    let diags = vec![
        Diag::new(Span::new(4, 7), "b second").in_file("b.rut"),
        Diag::new(Span::new(4, 7), "a second").in_file("a.rut"),
        Diag::new(Span::new(0, 3), "b first").in_file("b.rut"),
        Diag::new(Span::new(0, 3), "a first").in_file("a.rut"),
    ];
    let out = render_diags_grouped(&diags, &sources, None);
    let expected = concat!(
        "error: a first\n  --> a.rut:1:1\n   1 | aaa bbb\n     | ^^^\n",
        "error: a second\n  --> a.rut:1:5\n   1 | aaa bbb\n     |     ^^^\n",
        "error: b first\n  --> b.rut:1:1\n   1 | ccc ddd\n     | ^^^\n",
        "error: b second\n  --> b.rut:1:5\n   1 | ccc ddd\n     |     ^^^\n",
    );
    assert_eq!(out, expected);
}

#[test]
fn absent_source_renders_position_only_and_fileless_span_zero_is_bare() {
    let mut sources = BTreeMap::new();
    sources.insert("loaded.rut".to_string(), "loaded\n");
    let diags = vec![
        Diag::new(Span::new(0, 3), "missing source").in_file("absent.rut"),
        Diag::new(Span::new(0, 0), "graph level refusal"),
    ];
    let out = render_diags_grouped(&diags, &sources, None);
    assert_eq!(
        out,
        "error: graph level refusal\nerror: missing source\n  --> absent.rut\n"
    );
}
