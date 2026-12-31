//! The interpolation reference grammar — `Interpolation := '{' Trivia*
//! Reference Trivia* '}'`, `Reference := 'self' | Path`, comments as
//! trivia, one parser diagnostic per invalid interpolation, and the
//! level-0 vs level-1 line law. `InterpolationExpr` is not an
//! expression slot: its target is a `Path`/`Self_`/`Error`, never an
//! arbitrary expression node.

mod common;

use common::{first_fn_body, parse};

use rut_ast::lexer::source::Edit;
use rut_ast::lexer::token::{FPart, Tok};
use rut_ast::parser::parse_with_recover;
use rut_ast::{AstPrinter, Doc, ExprRef, FPartAst, Interner, InterpolationRef, StmtRef};

const HOLDS_ONE: &str = "an interpolation holds one reference — write {name}";
const NEEDS_REF: &str = "an interpolation needs a reference";
const MISSING_CLOSE: &str = "expected '}' to close interpolation";
const SELF_TYPE_ONLY: &str = "`Self` is a type name, not a value — spell the struct's own name (`C::new(..)`, not `Self::new(..)`) or use `self`";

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
        ("f\"{\"a\"}\"", HOLDS_ONE, "\"a\""),
        ("f\"{f\"{x}\"}\"", HOLDS_ONE, "\"{x}\""),
        ("f\"{}\"", NEEDS_REF, "{}"),
        ("f\"{ }\"", NEEDS_REF, "{ }"),
        ("f\"{x\"", MISSING_CLOSE, "{"),
        ("f\"{x y}\"", HOLDS_ONE, "y"),
        ("f\"{Self}\"", SELF_TYPE_ONLY, "Self"),
        ("f\"{x Self}\"", HOLDS_ONE, "Self"),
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
fn level0_newline_in_interpolation_or_comment_is_one_lexer_row() {
    for src in [
        "function f() {\n    let s = f\"a {x\n; let after = 1;\n}\n",
        "function f() {\n    let s = f\"a {x /* c\n; let after = 1;\n}\n",
    ] {
        let (doc, diags) = parse(src);
        assert_eq!(diags.len(), 1, "one row: {diags:?}");
        assert_eq!(diags[0].message, "unterminated format string", "{diags:?}");
        let opener = src.find("f\"").unwrap() as u32;
        assert_eq!(diags[0].span.lo, opener, "anchored at the literal opener");
        assert_after_parses(&doc);
    }
}

#[test]
fn doc_edit_keeps_interpolation_spans_and_tokens() {
    let old = "function f() -> nil { let s = f\"{x}\"; }\n";
    let new = "function f() -> nil {\n    let s = f\"{x}\";\n}\n";
    let mut doc = Doc::parse(old.to_string(), &mut Interner::new());
    doc.edit(Edit::between(old, new), &mut Interner::new());
    let cold = parse_with_recover(new.to_string(), &mut Interner::new());
    assert_eq!(AstPrinter::json_of(&doc), AstPrinter::json_of(&cold));

    let toks = doc.tokens_in(doc.span());
    let mut found = None;
    for t in toks {
        if let Tok::FStr(f) = &t.tok {
            for p in &f.parts {
                if let FPart::Interpolation(it) = p {
                    found = Some((it.span, it.tokens.clone()));
                }
            }
        }
    }
    let (span, itoks) = found.expect("the interpolation survives the edit");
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
