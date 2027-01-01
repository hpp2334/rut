//! The interpolation reference grammar — `Interpolation := '{' Trivia*
//! Reference Trivia* '}'`, `Reference := 'self' | Path`, comments as
//! trivia, one parser diagnostic for non-quote invalid interpolations,
//! quote-recovery cascades under plan B, and the level-0 vs level-1 line
//! law. `InterpolationExpr` is not an expression slot: its target is a
//! `Path`/`Self_`/`Error`, never an arbitrary expression node.

mod common;

use common::{first_fn_body, parse};

use rut_ast::lexer::token::{FPart, Tok};
use rut_ast::parser::parse_with_recover;
use rut_ast::{AstPrinter, Doc, ExprRef, FPartAst, Interner, InterpolationRef, StmtRef};

const HOLDS_ONE: &str = "an interpolation holds one reference — write {name}";
const NEEDS_REF: &str = "an interpolation needs a reference";
const MISSING_CLOSE: &str = "expected '}' to close interpolation";

fn body_and_let(src: &str) -> (Doc, rut_ast::ExprRef) {
    let (doc, diags) = parse(src);
    assert!(
        diags.is_empty(),
        "expected a clean parse: {src:?} -> {diags:?}"
    );
    let ast = doc.ast();
    let init = common::let_init(ast, first_fn_body(ast));
    (doc, init)
}

fn fstr_of(_doc: &Doc, init: ExprRef) -> rut_ast::Handle<rut_ast::FStrNode> {
    let ExprRef::FStr(h) = init else {
        panic!("f-string initializer expected, got {init:?}");
    };
    h
}

fn assert_after_parses(doc: &Doc) {
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let found = body.get(ast).stmts.iter().any(|s| match s {
        StmtRef::Let(h) => doc.text(h.get(ast).name.span) == "after",
        _ => false,
    });
    assert!(
        found,
        "the following `let after = 1;` statement parses clean: {:?}",
        body.get(ast).stmts
    );
}

#[test]
fn valid_references_parse_with_interpolation_nodes() {
    let src = "function f() -> nil {\n    let s = f\"{x} {self} {a::B} {a::B::C} { /* lead */ a /* trail */ }\";\n}";
    let (doc, init) = body_and_let(src);
    let ast = doc.ast();
    let fh = fstr_of(&doc, init);
    let parts = &fh.get(ast).parts;
    let interps: Vec<_> = parts
        .iter()
        .filter_map(|p| match p {
            FPartAst::Lit(_) => None,
            FPartAst::Interpolation(h) => Some(*h),
        })
        .collect();
    assert_eq!(interps.len(), 5, "five references");
    let targets: Vec<_> = interps.iter().map(|h| h.get(ast).target).collect();

    // `{x}` — a one-segment path
    let InterpolationRef::Path(p) = targets[0] else {
        panic!("path expected, got {:?}", targets[0]);
    };
    let pd = p.get(ast);
    assert_eq!(pd.segs.len(), 1);
    assert_eq!(doc.text(pd.segs[0].name.span), "x");
    assert!(pd.segs[0].generics.is_empty());
    let iv = interps[0].get(ast);
    assert_eq!(doc.text(iv.span), "{x}", "brace-inclusive span");

    // `{self}` — the receiver
    let InterpolationRef::Self_(s) = targets[1] else {
        panic!("self expected, got {:?}", targets[1]);
    };
    assert_eq!(doc.text(s.get(ast).span), "self");

    // `{a::B}` / `{a::B::C}` — `::`-separated paths
    let InterpolationRef::Path(p2) = targets[2] else {
        panic!("path expected");
    };
    let names2: Vec<String> = p2
        .get(ast)
        .segs
        .iter()
        .map(|seg| doc.text(seg.name.span).to_string())
        .collect();
    assert_eq!(names2, ["a", "B"]);
    let InterpolationRef::Path(p3) = targets[3] else {
        panic!("path expected");
    };
    assert_eq!(p3.get(ast).segs.len(), 3);
    assert!(p3.get(ast).segs.iter().all(|seg| seg.generics.is_empty()));

    // comments/whitespace are trivia; the interpolation span keeps them
    let InterpolationRef::Path(p4) = targets[4] else {
        panic!("path expected");
    };
    assert_eq!(doc.text(p4.get(ast).segs[0].name.span), "a");
    let raw = doc.text(interps[4].get(ast).span);
    assert_eq!(raw, "{ /* lead */ a /* trail */ }");
    assert_eq!(
        p4.get(ast).segs[0].name.span.lo,
        interps[4].get(ast).span.lo + raw.find(" a ").unwrap() as u32 + 1
    );

    // AST dump/json names the interpolation node and its reference only
    let json = AstPrinter::json_of(&doc);
    assert!(json.contains("Interpolation"), "{json}");
    assert!(json.contains("Path"), "{json}");
    assert!(json.contains("Self"), "{json}");
}

#[test]
fn level1_comments_and_newlines_are_trivia() {
    for (lit, want_raw) in [
        (
            "f#\"a={x /* one\n    two */} b\"#",
            "{x /* one\n    two */}",
        ),
        (
            "f#\"a={ /* lead\n    comment */ x } b\"#",
            "{ /* lead\n    comment */ x }",
        ),
    ] {
        let src = format!("function f() -> nil {{\n    let s = {lit};\n    let after = 1;\n}}");
        let (doc, diags) = parse(&src);
        assert!(
            diags.is_empty(),
            "level >= 1 comment newline is valid: {lit}: {diags:?}"
        );
        let ast = doc.ast();
        let body = first_fn_body(ast);
        assert_after_parses(&doc);
        let init = common::let_init(ast, body);
        let fh = fstr_of(&doc, init);
        let parts = &fh.get(ast).parts;
        let FPartAst::Interpolation(ih) = parts
            .iter()
            .find(|p| matches!(p, FPartAst::Interpolation(_)))
            .expect("one interpolation")
        else {
            unreachable!()
        };
        let iv = ih.get(ast);
        assert_eq!(doc.text(iv.span), want_raw, "{lit}");
        let InterpolationRef::Path(p) = iv.target else {
            panic!("path expected");
        };
        assert_eq!(doc.text(p.get(ast).segs[0].name.span), "x");
        let json = AstPrinter::json_of(&doc);
        assert!(json.contains("Interpolation"), "{json}");
        assert!(json.contains("Path"), "{json}");
    }
}

#[test]
fn invalid_interpolations_emit_exactly_one_located_row() {
    // (interpolation source, expected message, needle in the literal)
    let cases = [
        ("f\"{x + 1}\"", HOLDS_ONE, "+"),
        ("f\"{f()}\"", HOLDS_ONE, "("),
        ("f\"{a.b}\"", HOLDS_ONE, "."),
        ("f\"{a[0]}\"", HOLDS_ONE, "["),
        ("f\"{1}\"", HOLDS_ONE, "1"),
        ("f\"{}\"", NEEDS_REF, "{}"),
        ("f\"{ }\"", NEEDS_REF, "{ }"),
        ("f\"{x\"", MISSING_CLOSE, "{"),
        ("f\"{\"", MISSING_CLOSE, "{"),
        ("f\"{ \"", MISSING_CLOSE, "{"),
        ("f\"{ /* c */ \"", MISSING_CLOSE, "{"),
        ("f#\"{\"#", MISSING_CLOSE, "{"),
        ("f\"{x y}\"", HOLDS_ONE, "y"),
        ("f\"{Self}\"", HOLDS_ONE, "Self"),
        ("f\"{x::Self}\"", HOLDS_ONE, "Self"),
    ];
    for (lit, want_msg, needle) in cases {
        let src = format!("function f() -> nil {{\n    let s = {lit};\n    let after = 1;\n}}");
        let (doc, diags) = parse(&src);
        assert_eq!(diags.len(), 1, "{lit}: exactly one row: {diags:?}");
        assert_eq!(diags[0].message, want_msg, "{lit}: {diags:?}");
        let lit_pos = src.find(lit).expect("literal in source") as u32;
        let in_lit = lit.find(needle).expect("needle in literal") as u32;
        let want_lo = lit_pos + in_lit;
        let want_hi = want_lo + needle.len() as u32;
        assert_eq!(
            (diags[0].span.lo, diags[0].span.hi),
            (want_lo, want_hi),
            "{lit}: anchored at the offending span: {diags:?}"
        );
        assert_after_parses(&doc);
        let ast = doc.ast();
        let body = first_fn_body(ast);
        let init = common::let_init(ast, body);
        if let ExprRef::FStr(fh) = init {
            let parts = &fh.get(ast).parts;
            assert!(
                parts
                    .iter()
                    .any(|p| matches!(p, FPartAst::Interpolation(_))),
                "{lit}: a failed interpolation still holds an InterpolationExpr"
            );
            for p in parts {
                if let FPartAst::Interpolation(ih) = p {
                    assert!(
                        matches!(ih.get(ast).target, InterpolationRef::Error(_)),
                        "{lit}: failed interpolation carries the Error target"
                    );
                }
            }
        }
    }
}

#[test]
fn nested_quote_inputs_close_interpolation_and_cascade() {
    // Plan B: a quote inside an interpolation ends the interpolation
    // window without consuming the quote; the level-0 format closes at
    // that quote and the remainder lexes at root, so the parser reports
    // the missing `}` at `{` followed by root-level recovery rows rather
    // than one holds-one row for a nested string.
    for lit in ["f\"{\"a\"}\"", "f\"{f\"{x}\"}\""] {
        let src = format!("function f() -> nil {{ let s = {lit}; let after = 1; }}");
        let (doc, diags) = parse(&src);
        assert!(diags.len() > 1, "{lit}: quote recovery cascades: {diags:?}");
        assert_eq!(diags[0].message, MISSING_CLOSE, "{lit}: {diags:?}");
        let lit_pos = src.find(lit).unwrap() as u32;
        let brace = lit.find('{').unwrap() as u32;
        assert_eq!(
            (diags[0].span.lo, diags[0].span.hi),
            (lit_pos + brace, lit_pos + brace + 1),
            "{lit}: anchored at the opening `{{`: {diags:?}"
        );
        assert!(
            !diags
                .iter()
                .any(|d| d.message == HOLDS_ONE && d.span.lo == lit_pos + brace + 1),
            "{lit}: no nested-string token row: {diags:?}"
        );
        let _ = doc;
    }
}

#[test]
fn invalid_interpolation_never_parses_an_expression_node() {
    for (lit, src_body) in [
        (
            "f\"{x + 1}\"",
            "function f() -> nil { let s = f\"{x + 1}\"; }",
        ),
        ("f\"{f()}\"", "function f() -> nil { let s = f\"{f()}\"; }"),
    ] {
        let (doc, diags) = parse(src_body);
        assert_eq!(diags.len(), 1, "{lit}: {diags:?}");
        let json = AstPrinter::json_of(&doc);
        assert!(json.contains("Interpolation"), "{lit}: {json}");
        assert!(json.contains("Error"), "{lit}: {json}");
        assert!(!json.contains("Binary"), "{lit}: no Binary node: {json}");
        assert!(!json.contains("Call"), "{lit}: no Call node: {json}");
    }
}

#[test]
fn level0_newline_in_interpolation_or_comment_is_lexer_rows() {
    let plain = "function f() {\n    let s = f\"a {x\n; let after = 1;\n}\n";
    let (doc, diags) = parse(plain);
    assert_eq!(diags.len(), 1, "one row: {diags:?}");
    assert_eq!(diags[0].message, "unterminated format string", "{diags:?}");
    let opener = plain.find("f\"").unwrap() as u32;
    assert_eq!(diags[0].span.lo, opener, "anchored at the literal opener");
    assert_after_parses(&doc);

    // a level-0 block comment cut by a newline records its partial row
    // AND the outer format's unterminated row (block comment emitted first)
    let commented = "function f() {\n    let s = f\"a {x /* c\n; let after = 1;\n}\n";
    let (doc, diags) = parse(commented);
    assert_eq!(diags.len(), 2, "comment + outer row: {diags:?}");
    let comment_lo = commented.find("/* c").unwrap() as u32;
    assert_eq!(diags[0].message, "unterminated block comment", "{diags:?}");
    assert_eq!(
        (diags[0].span.lo, diags[0].span.hi),
        (comment_lo, comment_lo + 4),
        "the partial comment row stops before the newline"
    );
    assert_eq!(diags[1].message, "unterminated format string", "{diags:?}");
    assert_eq!(
        diags[1].span.lo,
        commented.find("f\"").unwrap() as u32,
        "anchored at the literal opener"
    );
    assert_after_parses(&doc);
}

#[test]
fn multiline_interpolation_keeps_spans_and_tokens() {
    let src = "function f() -> nil {\n    let s = f\"{x}\";\n}\n";
    let doc = parse_with_recover(src.to_string(), &mut Interner::new());
    assert!(
        doc.ast().is_clean(),
        "the multiline interpolation parses clean: {:?}",
        doc.ast().errors()
    );

    let toks = doc.tokens_in(doc.span());
    let mut found = None;
    for t in toks {
        if let Tok::FormattedString(f) = &t.tok {
            for p in &f.parts {
                if let FPart::Interpolation(it) = p {
                    found = Some((it.span, it.tokens.clone()));
                }
            }
        }
    }
    let (span, itoks) = found.expect("the interpolation token is present");
    assert_eq!(doc.text(span), "{x}");
    assert_eq!(itoks.len(), 1, "ordinary token stream, no synthetic EOF");
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let init = common::let_init(ast, body);
    let ExprRef::FStr(fh) = init else {
        panic!("f-string initializer expected");
    };
    let FPartAst::Interpolation(ih) = fh
        .get(ast)
        .parts
        .iter()
        .find(|p| matches!(p, FPartAst::Interpolation(_)))
        .expect("interpolation part")
    else {
        unreachable!()
    };
    assert_eq!(ih.get(ast).span, span);
}
