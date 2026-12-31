//! The interpolation formatting gate — the formatter prints each
//! interpolation VERBATIM from its brace-inclusive source span (braces,
//! spacing, comments and multiline trivia preserved), never scans for
//! braces, never inserts a layout newline inside it, and reproduces the
//! same tree (`span_free(AST(in)) == span_free(AST(out))`) with
//! `fmt(fmt(x)) == fmt(x)`. Invalid interpolations are rejected by parse
//! and refused by the formatter.

mod common;

use common::span_free;
use rut_ast::parser::parse_with_recover;
use rut_ast::{AstPrinter, Doc, Interner};
use rut_fmt::{format, Style};

fn parse_clean(src: &str) -> Doc {
    let doc = parse_with_recover(src.to_string(), &mut Interner::new());
    assert!(
        doc.ast().is_clean(),
        "source must parse clean: {src:?}\n{:?}",
        doc.ast().errors()
    );
    doc
}

fn fmt(src: &str) -> String {
    let out = format(src, &Style::default()).unwrap_or_else(|ds| {
        panic!(
            "fmt refused {src:?}: {}",
            ds.first().map(|d| d.message.as_str()).unwrap_or("")
        )
    });
    let in_doc = parse_clean(src);
    let out_doc = parse_clean(&out);
    let want = span_free(&AstPrinter::text_of(&in_doc));
    let got = span_free(&AstPrinter::text_of(&out_doc));
    assert_eq!(
        got, want,
        "tree changed under formatting: {src:?} -> {out:?}"
    );
    let again = format(&out, &Style::default())
        .unwrap_or_else(|ds| panic!("fmt(fmt) refused: {}", ds[0].message));
    assert_eq!(again, out, "not idempotent: {src:?}");
    out
}

#[test]
fn reference_interpolations_reprint_verbatim() {
    // spacing inside the braces is source bytes, not reformatted
    assert_eq!(
        fmt("function f() {\n    let t = f\"{ x }\";\n}"),
        "function f() {\n    let t = f\"{ x }\";\n}\n"
    );
    // all reference shapes survive byte-for-byte
    for part in [
        "{x}",
        "{self}",
        "{a::B}",
        "{a::B::C}",
        "{ x }",
        "{ a /* comment */ }",
    ] {
        let src = format!("function f() {{\n    let t = f\"{part}\";\n}}");
        let out = fmt(&src);
        assert!(
            out.contains(&format!("f\"{part}\"")),
            "interpolation {part:?} not preserved verbatim: {out}"
        );
    }
}

#[test]
fn comments_inside_interpolation_survive_formatting() {
    // block comments are trivia: a `}` or `{` inside the comment must
    // not confuse the formatter (it slices the span, never scans braces)
    let src = "function f() {\n    let t = f\"{ x /* } { */ }\";\n}";
    let out = fmt(src);
    assert!(out.contains("f\"{ x /* } { */ }\""), "{out}");
    // multiline block comment at level >= 1 stays byte-for-byte
    let src = "function f() {\n    let t = f#\"{a /* one\n two { } */}\"#;\n}";
    let out = fmt(src);
    assert!(
        out.contains("f#\"{a /* one\n two { } */}\"#"),
        "multiline comment interpolation lost: {out}"
    );
}

#[test]
fn no_layout_newline_inserted_inside_interpolation() {
    // an interpolation wider than the line keeps its source bytes; the
    // enclosing statement breaks instead
    let comment = "c".repeat(90);
    let src = format!("function f(a: int32) -> int32 {{ let s = f\"{{a /* {comment} */}}\"; s }}");
    let out = fmt(&src);
    assert!(
        out.contains(&format!("f\"{{a /* {comment} */}}\"")),
        "layout broke the interpolation: {out}"
    );
}

#[test]
fn invalid_interpolations_are_rejected_by_parse_and_fmt() {
    for bad in ["x + 1", "f()", "a.b", "a[0]", "1", " ", "Self"] {
        let src = format!("function f() {{\n    let t = f\"{{{bad}}}\";\n}}");
        let doc = parse_with_recover(src.clone(), &mut Interner::new());
        assert!(
            !doc.ast().is_clean(),
            "invalid interpolation {bad:?} must not parse"
        );
        assert!(
            format(&src, &Style::default()).is_err(),
            "fmt must refuse invalid interpolation {bad:?}"
        );
    }
    // missing closer is refused too
    let src = "function f() {\n    let t = f\"{x\";\n}";
    let doc = parse_with_recover(src.to_string(), &mut Interner::new());
    assert!(!doc.ast().is_clean());
    assert!(format(src, &Style::default()).is_err());
}
