//! The one name gate: `host` is a true reserved word at every naming
//! and identifier-reading position, the deduction is the existing
//! `expected {what}, found `host`` shape at the `host` token with no
//! statement-level `;` cascade, and the dedicated linkage heads own
//! the keyword. Contextual non-reserved words stay ordinary names.

mod common;

use common::parse;

use rut_ast::lexer::span::Span;
use rut_ast::{AstPrinter, FieldRef, ItemRef, Linkage, Vis};

fn host_diag(src: &str) -> (Vec<rut_ast::lexer::diag::Diag>, u32) {
    let (_, diags) = parse(src);
    let off = src.find("host").expect("source spells host") as u32;
    (diags, off)
}

fn assert_refused(src: &str) {
    let (diags, off) = host_diag(src);
    let at = diags
        .iter()
        .find(|d| d.span == Span::new(off, off + 4) && d.message.contains("found `host`"));
    assert!(
        at.is_some(),
        "`{src}` must refuse `host` at its token: {diags:?}"
    );
    assert!(
        !diags
            .iter()
            .any(|d| d.message == "expected `;`, found `host`"),
        "`{src}` must not cascade `expected `;`, found `host``: {diags:?}"
    );
}

fn assert_kind(src: &str, what: &str) {
    let (diags, off) = host_diag(src);
    let want = format!("expected {what}, found `host`");
    let hit = diags
        .iter()
        .find(|d| d.span == Span::new(off, off + 4) && d.message == want);
    assert!(
        hit.is_some(),
        "`{src}` must spell `{want}` at the host token: {diags:?}"
    );
    assert!(
        !diags
            .iter()
            .any(|d| d.message == "expected `;`, found `host`"),
        "`{src}` must not cascade `expected `;`, found `host``: {diags:?}"
    );
}

#[test]
fn host_is_refused_at_every_name_position() {
    for src in [
        "function f() -> nil { let host = 1; }",
        "function f() -> nil { let (host, y) = (1, 2); }",
        "function host() -> nil { }",
        "function f(host: int32) -> int32 { return 0; }",
        "struct S { public host: int32; }",
        "struct S { function host(self) -> int32 { return 0; } }",
        "enum host { A }",
        "enum E { host }",
        "struct host { }",
        "interface host { }",
        "type host = int32;",
        "function f<host>(x: int32) -> int32 { return 0; }",
        "import { host } from \"x\";",
        "import { a as host } from \"x\";",
        "import * as host from \"x\";",
        "function f() -> int32 { let s = S { host: 1 }; return 0; }",
        "function f() -> int32 { return host::x; }",
        "function f() -> int32 { return S::host; }",
        "function f(s: S) -> int32 { return s.host; }",
        "function f(s: S) -> int32 { return s.host(); }",
        "function f(x: int32) -> int32 { return when (x) { host -> 1, else -> 0 }; }",
        "function f(x: host) -> int32 { return 0; }",
    ] {
        assert_refused(src);
    }
}

#[test]
fn host_refusals_carry_the_exact_kind_word() {
    for (src, what) in [
        ("function f() -> nil { let host = 1; }", "a binding name"),
        (
            "function f(s: S) -> int32 { return s.host; }",
            "a member name",
        ),
        ("struct S { public host: int32; }", "a field name"),
        (
            "function f(host: int32) -> int32 { return 0; }",
            "a parameter name",
        ),
        ("function host() -> nil { }", "a function name"),
        (
            "struct S { function host(self) -> int32 { return 0; } }",
            "a method name",
        ),
        ("enum E { host }", "an enum member"),
        ("import { host } from \"x\";", "an imported name"),
        ("function f(x: host) -> int32 { return 0; }", "a type name"),
        (
            "function f() -> int32 { return S::host; }",
            "a path segment",
        ),
    ] {
        assert_kind(src, what);
    }
}

#[test]
fn host_linkage_heads_stay_legal_and_own_the_keyword() {
    for src in [
        "host function f(x: int32) -> int32;",
        "export host function f(x: int32) -> int32;",
        "export host async function f(x: int32) -> int32;",
    ] {
        let (doc, diags) = parse(src);
        assert!(
            diags.is_empty(),
            "`{src}` is a legal linkage head: {diags:?}"
        );
        let ast = doc.ast();
        let items = ast.root().items(ast);
        let ItemRef::Fn(h) = items[0] else {
            panic!("expected a Fn row for `{src}`, got {:?}", items[0]);
        };
        let f = h.get(ast);
        assert_eq!(f.linkage(), Linkage::Host, "`{src}` keeps Linkage::Host");
        assert_eq!(doc.text(f.name.span), "f");
        if src.starts_with("export") {
            assert_eq!(f.vis(), Vis::Pub, "`{src}` keeps its export");
        }
        if src.contains("async") {
            assert!(f.is_async(), "`{src}` keeps its async modifier");
        }
    }
}

#[test]
fn function_host_is_refused_and_export_host_function_still_exports() {
    let src = "function host() -> nil { }";
    let (diags, off) = host_diag(src);
    assert!(
        diags
            .iter()
            .any(|d| d.span == Span::new(off, off + 4) && d.message.contains("found `host`")),
        "`function host` is refused at the host token: {diags:?}"
    );

    let src = "export host function f() -> int32;";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "`export host function` parses: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Fn(h) = items[0] else {
        panic!("expected the export row, got {:?}", items[0]);
    };
    let f = h.get(ast);
    assert_eq!(f.linkage(), Linkage::Host);
    assert_eq!(f.vis(), Vis::Pub);
    assert_eq!(doc.text(f.name.span), "f");
    let json = AstPrinter::json_of(&doc);
    assert!(
        json.contains("\"linkage\":\"host\""),
        "the linkage dump: {json}"
    );
}

#[test]
fn contextual_words_remain_ordinary_identifiers() {
    for w in [
        "from",
        "as",
        "type",
        "intrinsic",
        "primitive",
        "implement",
        "offer",
        "self",
        "private",
        "in",
    ] {
        for src in [
            format!("function f() -> nil {{ let {w} = 1; }}"),
            format!("struct S {{ public {w}: int32; }}"),
            format!("function {w}() -> nil {{ }}"),
        ] {
            let (doc, diags) = parse(&src);
            assert!(
                diags.is_empty(),
                "`{w}` must stay an ordinary identifier in `{src}`: {diags:?}"
            );
            let ast = doc.ast();
            let _ = ast.root().items(ast).len();
        }
    }
}

#[test]
fn self_is_refused_by_the_name_gate_outside_its_positions() {
    for (src, what) in [
        ("function f() -> nil { let Self = 1; }", "a binding name"),
        ("struct S { public Self: int32; }", "a field name"),
        ("function Self() -> nil { }", "a function name"),
        (
            "function f() -> int32 { return Self::x; }",
            "a path segment",
        ),
    ] {
        let (_, diags) = parse(src);
        let off = src.find("Self").expect("source spells Self") as u32;
        let want = format!("expected {what}, found `Self`");
        assert!(
            diags
                .iter()
                .any(|d| d.span == Span::new(off, off + 4) && d.message == want),
            "`{src}` must spell `{want}` at the Self token: {diags:?}"
        );
        assert!(
            !diags
                .iter()
                .any(|d| d.message.contains("`Self` is a type name")),
            "`{src}` must not use the retired Self hint: {diags:?}"
        );
    }
}

#[test]
fn bare_host_field_and_function_are_exactly_one_row_each() {
    for (src, what) in [
        ("struct S { public host: int32; }", "a field name"),
        ("struct S { host: int32; next: int32; }", "a field name"),
        ("function host() -> nil { }", "a function name"),
        (
            "struct S { function host(self) -> int32 { return 0; } }",
            "a method name",
        ),
    ] {
        let (diags, _) = host_diag(src);
        assert_eq!(diags.len(), 1, "`{src}` must be exactly one row: {diags:?}");
        let off = src.find("host").unwrap() as u32;
        assert_eq!(
            diags[0].message,
            format!("expected {what}, found `host`"),
            "`{src}` keeps the exact kind wording"
        );
        assert_eq!(diags[0].span, Span::new(off, off + 4));
        assert!(
            !diags
                .iter()
                .any(|d| d.message.contains("expected `function` after `host`")),
            "`{src}` must not re-dispatch as a host linkage head: {diags:?}"
        );
        assert!(
            !diags
                .iter()
                .any(|d| d.message.contains("expected a declaration")),
            "`{src}` must not trail a declaration cascade: {diags:?}"
        );
    }
    // the malformed field is fenced and the next field survives
    let (doc, diags) = parse("struct S { host: int32; next: int32; }");
    assert_eq!(diags.len(), 1, "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
        panic!("expected the struct survivor");
    };
    let d = h.get(ast);
    assert_eq!(
        d.fields.len(),
        2,
        "one error field + one survivor: {:?}",
        d.fields
    );
    assert!(matches!(d.fields[0], FieldRef::Error(_)));
    assert!(
        matches!(d.fields[1], FieldRef::Field(_)),
        "the next field parses"
    );
}
