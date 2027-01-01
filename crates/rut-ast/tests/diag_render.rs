//! The bounded renderer law: snippets clamp to 160 display columns,
//! messages truncate to 200 characters, tabs expand to 4-column stops,
//! controls never leak and BOMs render escaped at their raw positions,
//! exact duplicates render once, rows cap at 32 plus one summary row, and
//! total output never passes 64 KiB.

use std::collections::BTreeMap;

use rut_ast::lexer::diag::{
    render_diags, render_diags_grouped, Diag, DIAG_MAX, DIAG_MSG_MAX_CHARS, DIAG_RENDER_MAX_BYTES,
    DIAG_SUMMARY, DIAG_TAB_WIDTH,
};
use rut_ast::lexer::span::Span;

fn snippet_and_caret(out: &str) -> (String, String) {
    let lines: Vec<&str> = out.lines().collect();
    let snippet = lines
        .iter()
        .find(|l| l.contains(" | "))
        .and_then(|l| l.split_once(" | "))
        .map(|(_, s)| s.to_string())
        .unwrap_or_default();
    let caret = lines
        .iter()
        .filter(|l| l.contains(" | "))
        .nth(1)
        .and_then(|l| l.split_once(" | "))
        .map(|(_, s)| s.to_string())
        .unwrap_or_default();
    (snippet, caret)
}

#[test]
fn a_long_line_renders_a_bounded_snippet_and_caret() {
    let src = format!("{}bad{}", "a".repeat(150_000), "b".repeat(149_997));
    let lo = 150_000u32;
    let out = render_diags(&src, &[Diag::new(Span::new(lo, lo + 3), "boom")]);
    assert!(
        out.len() <= DIAG_RENDER_MAX_BYTES,
        "render is capped: {}",
        out.len()
    );
    assert!(out.len() < 10_000, "long line stays tiny: {}", out.len());
    assert!(out.contains('…'), "window marks the clipped edges: {out}");
    let (snippet, caret) = snippet_and_caret(&out);
    assert!(
        snippet.chars().count() <= 160,
        "snippet is bounded: {snippet:?}"
    );
    assert!(caret.chars().count() <= 160, "caret is bounded: {caret:?}");
    assert!(
        caret.contains("^^^"),
        "the caret covers the span: {caret:?}"
    );
}

#[test]
fn a_long_message_and_identifier_truncate_with_an_ellipsis() {
    let msg = "x".repeat(300);
    let out = render_diags("let a = 1;\n", &[Diag::new(Span::new(0, 3), msg)]);
    let expected = format!("error: {}…\n", "x".repeat(DIAG_MSG_MAX_CHARS));
    assert!(out.starts_with(&expected), "{out:?}");
    assert!(
        !out.contains(&"x".repeat(DIAG_MSG_MAX_CHARS + 1)),
        "message truncates at 200 chars: {out:?}"
    );

    let ident = "i".repeat(300);
    let src = format!("let {ident} = 1;\n");
    let out = render_diags(&src, &[Diag::new(Span::new(4, 4 + 300), "unknown name")]);
    let (snippet, caret) = snippet_and_caret(&out);
    assert!(
        snippet.contains('…'),
        "long identifier line clamps: {snippet:?}"
    );
    assert!(snippet.chars().count() <= 160, "{snippet:?}");
    assert!(caret.chars().count() <= 160, "{caret:?}");
}

#[test]
fn tab_indented_lines_align_the_caret_under_the_token() {
    let src = "\tlet x = bad;\n";
    let lo = src.find("bad").unwrap() as u32;
    let out = render_diags(src, &[Diag::new(Span::new(lo, lo + 3), "unknown name")]);
    assert!(!out.contains('\t'), "tabs expand in the snippet: {out:?}");
    let (snippet, caret) = snippet_and_caret(&out);
    let indent = " ".repeat(DIAG_TAB_WIDTH);
    assert_eq!(snippet, format!("{indent}let x = bad;"));
    assert_eq!(
        caret.find('^'),
        snippet.find("bad"),
        "the caret aligns under the token:\n{snippet}\n{caret}"
    );
    assert_eq!(caret.trim_start(), "^^^");
}

#[test]
fn control_characters_are_escaped_in_source_and_message() {
    let src = "let a = \u{7};\n";
    let lo = src.find('\u{7}').unwrap() as u32;
    let out = render_diags(
        src,
        &[Diag::new(Span::new(lo, lo + 1), "bad\u{1b}msg\nline")],
    );
    assert!(!out.contains('\u{7}'), "BEL is escaped: {out:?}");
    assert!(!out.contains('\u{1b}'), "ESC is escaped: {out:?}");
    assert!(out.contains("\\u{7}"), "BEL escape spelling: {out:?}");
    assert!(
        out.contains("bad\\u{1b}msg\\nline"),
        "message stays single-line: {out:?}"
    );
}

#[test]
fn a_leading_bom_renders_escaped_at_its_raw_position() {
    // raw source keeps its BOM: the span offsets and column count the
    // raw bytes, and the snippet displays the BOM escaped rather than
    // stripping it and shifting the span
    let src = "\u{FEFF}let x = bad;\n";
    let lo = src.find("bad").unwrap() as u32;
    let out = render_diags(src, &[Diag::new(Span::new(lo, lo + 3), "unknown")]);
    assert!(
        !out.contains('\u{FEFF}'),
        "the raw BOM never leaks: {out:?}"
    );
    let escaped_indent = " ".repeat("\\u{feff}let x = ".len());
    let expected = format!(
        "error: unknown\n  --> line 1, column 10\n   1 | \\u{{feff}}let x = bad;\n     | {escaped_indent}^^^\n"
    );
    assert_eq!(out, expected, "exact raw BOM snapshot");
}

#[test]
fn raw_crlf_and_lone_cr_lines_render_exactly() {
    // CRLF is one raw line break: line 2 starts at its raw offset, the
    // snippet excludes both CR and LF, and the caret is raw-column based
    let crlf = "let a = 1;\r\nlet = 2;\r\n";
    let lo = crlf.find("let =").unwrap() as u32;
    let out = render_diags(crlf, &[Diag::new(Span::new(lo, lo + 3), "bad")]);
    assert_eq!(
        out, "error: bad\n  --> line 2, column 1\n   2 | let = 2;\n     | ^^^\n",
        "exact raw CRLF snapshot: {out:?}"
    );

    // lone CR is one raw line break too
    let lone = "let a = 1;\rlet = 2;\r";
    let lo = lone.find("let =").unwrap() as u32;
    let out = render_diags(lone, &[Diag::new(Span::new(lo, lo + 3), "bad")]);
    assert_eq!(
        out, "error: bad\n  --> line 2, column 1\n   2 | let = 2;\n     | ^^^\n",
        "exact raw lone-CR snapshot: {out:?}"
    );

    // a span after CRLF starts at its raw byte offset
    let tail = "let a = 1;\r\nlet bad = 2;\r\n";
    let lo = tail.find("bad").unwrap() as u32;
    let out = render_diags(tail, &[Diag::new(Span::new(lo, lo + 3), "bad")]);
    assert_eq!(
        out, "error: bad\n  --> line 2, column 5\n   2 | let bad = 2;\n     |     ^^^\n",
        "exact raw CRLF caret snapshot: {out:?}"
    );
}

#[test]
fn duplicate_rows_render_once() {
    let d = Diag::new(Span::new(4, 7), "same");
    let out = render_diags("let a = 1;\n", &[d.clone(), d]);
    assert_eq!(out.matches("error: ").count(), 1, "{out}");
    assert_eq!(out.matches("--> ").count(), 1, "{out}");
}

#[test]
fn one_hundred_rows_render_thirty_two_plus_the_summary_last() {
    let src: String = (0..100).map(|_| "x\n").collect();
    let mut diags: Vec<Diag> = (0..100)
        .map(|i| Diag::new(Span::new(i * 2, i * 2 + 1), format!("err {i}")))
        .collect();
    diags.reverse();
    let out = render_diags(&src, &diags);
    assert!(out.len() <= DIAG_RENDER_MAX_BYTES, "{}", out.len());
    assert_eq!(
        out.matches("error: ").count(),
        DIAG_MAX + 1,
        "32 rows plus one summary: {out}"
    );
    assert_eq!(out.matches("--> ").count(), DIAG_MAX, "{out}");
    let last = out.lines().last().unwrap();
    assert_eq!(last, format!("error: {DIAG_SUMMARY}"), "{out}");
    assert_eq!(out.matches(DIAG_SUMMARY).count(), 1, "{out}");
    // stable sort renders rows in ascending span order despite reversed input
    assert!(out.find("error: err 0\n").unwrap() < out.find("error: err 1\n").unwrap());
    assert!(
        out.find("error: err 31\n").unwrap() < out.find(DIAG_SUMMARY).unwrap(),
        "{out}"
    );
}

#[test]
fn the_rendered_output_never_exceeds_sixty_four_kib() {
    let label = "d".repeat(5000);
    let mut sources = BTreeMap::new();
    sources.insert(label.clone(), "x\n");
    let diags: Vec<Diag> = (0..100)
        .map(|i| Diag::new(Span::new(0, 1), format!("m{i}")).in_file(label.clone()))
        .collect();
    let out = render_diags_grouped(&diags, &sources, None);
    assert!(
        out.len() <= DIAG_RENDER_MAX_BYTES,
        "output is {} bytes",
        out.len()
    );
    assert!(out.contains("… output truncated"), "{out}");
    assert!(
        out.trim_end().ends_with(DIAG_SUMMARY),
        "the summary stays last"
    );
}

#[test]
fn a_canonical_panel_summary_row_renders_once_and_last() {
    let src = "let x = 1;\n";
    let mut sources = BTreeMap::new();
    sources.insert("f".to_string(), src);
    let mut diags: Vec<Diag> = (0..DIAG_MAX)
        .map(|i| Diag::new(Span::new(0, 1), format!("err {i}")).in_file("f"))
        .collect();
    diags.push(Diag::new(Span::new(0, 0), DIAG_SUMMARY));
    let out = render_diags_grouped(&diags, &sources, Some("f"));
    assert_eq!(out.matches(DIAG_SUMMARY).count(), 1, "{out}");
    assert_eq!(out.matches("error: ").count(), DIAG_MAX + 1, "{out}");
    assert_eq!(out.matches("--> ").count(), DIAG_MAX, "{out}");
    let expected = format!("error: {DIAG_SUMMARY}");
    assert_eq!(out.lines().last(), Some(expected.as_str()), "{out}");
    // even a summary row that carries a file label is the overflow
    // marker — never an ordinary row with an arrow/snippet
    diags.last_mut().unwrap().file = Some("f".to_string());
    let out = render_diags_grouped(&diags, &sources, Some("f"));
    assert_eq!(out.matches(DIAG_SUMMARY).count(), 1, "{out}");
    assert_eq!(out.matches("--> ").count(), DIAG_MAX, "{out}");
    assert_eq!(out.lines().last(), Some(expected.as_str()), "{out}");
}
