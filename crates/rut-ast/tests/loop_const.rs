//! `const` in loop headers — the syntax surface: `for (const x of xs)`
//! parses (a fresh per-iteration binding), a for-c header refuses it
//! (the induction variable is genuinely reassigned — the one dedicated
//! diag), the flag rides the AST (`ForOf` `is_const`), the dump shows
//! it, the span stays the whole statement. (The reassign LAW itself is
//! rut-compiler's — here the flag only flows.)

mod common;

use common::{last_fn_body, parse};

use rut_ast::{AstPrinter, Doc, StmtRef};

/// the first `for` statement of the last fn's body
fn first_for(src: &str) -> (Doc, StmtRef) {
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let s = last_fn_body(ast).get(ast).stmts[0];
    assert!(
        matches!(s, StmtRef::ForOf(_) | StmtRef::ForC(_)),
        "expected a for statement, got {s:?}"
    );
    (doc, s)
}

#[test]
fn for_of_takes_const() {
    let src = "function f(xs: Vec<int32>) -> nil { for (const t of xs) { } }";
    let (doc, s) = first_for(src);
    let ast = doc.ast();
    let StmtRef::ForOf(fh) = s else {
        panic!("expected a for-of, got {s:?}");
    };
    let d = fh.get(ast);
    assert!(d.is_const, "`const` must set the flag");
    assert_eq!(doc.text(d.var.span), "t");
    // the span covers the whole statement
    assert_eq!(
        d.span.text(src),
        "for (const t of xs) { }",
        "the exact span law"
    );
}

#[test]
fn for_of_without_const_is_the_default() {
    // mutability is the DEFAULT — a plain `let` header binds mutable
    let src = "function f(xs: Vec<int32>) -> nil { for (let t of xs) { } }";
    let (doc, s) = first_for(src);
    let ast = doc.ast();
    let StmtRef::ForOf(fh) = s else {
        panic!("expected a for-of, got {s:?}");
    };
    let d = fh.get(ast);
    assert!(!d.is_const, "no `const`, no flag");
    assert_eq!(doc.text(d.var.span), "t");
}

#[test]
fn for_c_refuses_const() {
    // the induction variable is reassigned by the loop — the one
    // dedicated parse diag
    let src = "function f(n: int32) -> nil { for (const i = 0; i < n; i += 1) { } }";
    let (_, diags) = parse(src);
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("reassigned by the loop")),
        "the dedicated diag must fire: {diags:?}"
    );
}

#[test]
fn for_c_plain_header_is_unchanged() {
    let src = "function f(n: int32) -> nil { for (let i = 0; i < n; i += 1) { } }";
    let (doc, s) = first_for(src);
    let ast = doc.ast();
    let StmtRef::ForC(fh) = s else {
        panic!("expected a for-c, got {s:?}");
    };
    let d = fh.get(ast);
    assert_eq!(doc.text(d.var.span), "i");
    // exact spans: the statement ends at its own `}`
    assert_eq!(
        d.span.text(src),
        "for (let i = 0; i < n; i += 1) { }",
        "the exact span law"
    );
}

#[test]
fn dump_shows_the_const_flag_only_when_spelled() {
    let with = "function f(xs: Vec<int32>) -> nil { for (const t of xs) { } }";
    let (doc, _) = first_for(with);
    let json = AstPrinter::json_of(&doc);
    assert!(json.contains("\"ForOf\""), "{json}");
    assert!(
        json.contains("\"const\""),
        "the dump must carry the flag: {json}"
    );

    let without = "function f(xs: Vec<int32>) -> nil { for (let t of xs) { } }";
    let (doc, _) = first_for(without);
    let json = AstPrinter::json_of(&doc);
    assert!(json.contains("\"ForOf\""), "{json}");
    assert!(
        !json.contains("\"const\""),
        "no flag without `const`: {json}"
    );
}

#[test]
fn malformed_headers_still_diagnose() {
    // `of` / `=` where the loop variable belongs
    for src in [
        "function f(xs: Vec<int32>) -> nil { for (let of xs) { } }",
        "function f(xs: Vec<int32>) -> nil { for (let) { } }",
        "function f(n: int32) -> nil { for (const = 0; n < 3; n += 1) { } }",
    ] {
        let (_, diags) = parse(src);
        assert!(!diags.is_empty(), "`{src}` must diagnose");
    }
}
