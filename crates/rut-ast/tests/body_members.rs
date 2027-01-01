//! The member-home law in the grammar: a type declares its members in
//! its own body. Fields come first, then methods; `impl` is not an
//! item; an enum is variants only.

mod common;

use common::parse;

use rut_ast::{AstPrinter, ItemRef, MemberRef};

#[test]
fn struct_body_methods_attach() {
    let src = "struct C { n: int32; function bump(self) -> int32 { self.n += 1; return self.n; } }";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
        panic!("expected a struct")
    };
    assert_eq!(h.get(ast).fields.len(), 1);
    assert_eq!(h.get(ast).methods.len(), 1);
}

#[test]
fn struct_body_methods_attach_and_pub_is_legal_on_them() {
    let src = "struct S { public x: int32; public function get(self) -> int32 { return self.x; } }";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
        panic!("expected a struct")
    };
    assert_eq!(h.get(ast).fields.len(), 1);
    assert_eq!(h.get(ast).methods.len(), 1);
}

#[test]
fn pub_on_a_struct_field_is_legal() {
    let (_, diags) = parse("struct S { public x: int32; }");
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn fields_after_methods_diagnose() {
    let (_, diags) = parse("struct C { function m(self) { } n: int32; }");
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("fields come first")),
        "{diags:?}"
    );
}

#[test]
fn bracket_marker_syntax_is_not_grammar() {
    for src in [
        "struct C { public [disposal] function m(self) { } }",
        "struct C { [disposal] public function m(self) { } }",
    ] {
        let (_, diags) = parse(src);
        assert!(!diags.is_empty(), "`{src}` must not parse: {diags:?}");
        assert!(
            diags
                .iter()
                .all(|d| !d.message.contains("bracket marker comes first")),
            "the retired marker diagnostic must not appear: {diags:?}"
        );
    }
}

#[test]
fn all_bracket_markers_fail_at_the_parser_with_no_marker_node() {
    for word in ["fragile", "constructor", "iterable", "disposal"] {
        let src = format!("struct C {{ [{word}] function m(self) {{ }} }}");
        let (doc, diags) = parse(&src);
        assert!(!diags.is_empty(), "`[{word}]` must fail: {diags:?}");
        let json = AstPrinter::json_of(&doc);
        assert!(
            !json.contains("\"marker\""),
            "no AST node may carry a marker field for `[{word}]`: {json}"
        );
    }
}

#[test]
fn one_field_body_takes_fields_then_methods_and_impl_does_not() {
    // a one-field braced body is an ordinary struct body: fields
    // first, then methods (the "methods only" mode is gone)
    let (doc, diags) =
        parse("struct M { inner: int64; function get(self) -> int64 { return self.inner; } }");
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
        panic!("expected a struct")
    };
    assert_eq!(h.get(ast).fields.len(), 1);
    assert_eq!(h.get(ast).methods.len(), 1);

    let (_, diags) = parse("impl M { fn get(self) -> int64 { return 0; } }");
    assert!(!diags.is_empty(), "`impl` is not an item any more");
}

#[test]
fn the_positional_spelling_refuses() {
    let (_, diags) = parse("struct M(int64) { n: int32; }");
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("declares its fields in a braced body")),
        "{diags:?}"
    );
}

#[test]
fn an_enum_body_is_variants_only() {
    let (_, diags) = parse("enum E { A, function m() { } }");
    assert_eq!(diags.len(), 1, "one enum-member row: {diags:?}");
    assert!(!diags.is_empty(), "enum methods are not grammar: {diags:?}");
}

#[test]
fn enum_payloads_are_one_focused_row_and_balanced() {
    for (src, opener) in [
        ("enum E { A, Move { x: int32, y: int32 }, Quit }\n", '{'),
        ("enum E { A, Move(int32, int32), Quit }\n", '('),
    ] {
        let (doc, diags) = parse(src);
        assert_eq!(diags.len(), 1, "{src:?}: one payload row: {diags:?}");
        assert_eq!(
            diags[0].message, "enums declare variants only — no data payloads",
            "the focused payload sentence"
        );
        let move_at = src.find("Move").unwrap() as u32;
        let op_at = src[src.find("Move").unwrap()..].find(opener).unwrap() as u32 + move_at;
        assert_eq!(
            diags[0].span.lo, op_at,
            "the row sits at the payload opener"
        );
        let ast = doc.ast();
        let ItemRef::Enum(h) = ast.root().items(ast)[0] else {
            panic!("expected the enum survivor");
        };
        let live: Vec<&str> = h
            .get(ast)
            .members
            .iter()
            .filter_map(|m| match *m {
                MemberRef::Member(mh) => Some(mh),
                MemberRef::Error(_) => None,
            })
            .map(|m| doc.text(m.get(ast).name.span))
            .collect();
        assert_eq!(
            live,
            vec!["A", "Move", "Quit"],
            "balanced payload keeps the variants"
        );
    }
}

#[test]
fn empty_enum_is_one_row_and_closes() {
    let src = "enum E { }\nfunction after() -> int32 { return 1; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one empty-enum row: {diags:?}");
    assert_eq!(diags[0].message, "an enum needs at least one member");
    let close = src.find('}').unwrap() as u32;
    assert_eq!(diags[0].span.lo, close);
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "enum + following fn: {items:?}");
    let ItemRef::Enum(h) = items[0] else {
        panic!("expected the enum survivor");
    };
    assert!(h.get(ast).closed, "the enum closes at its own `}}`");
    assert!(matches!(items[1], ItemRef::Fn(_)));
}
